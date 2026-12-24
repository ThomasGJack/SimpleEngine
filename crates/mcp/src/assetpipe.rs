//! Outils MCP du pipeline d'assets (phase 60) : `find_unused_assets`, `asset_report`,
//! `build_atlas`, `compress_textures`, `import_asset`, `prefab_create`, `prefab_variant`,
//! `prefab_instantiate`.
//!
//! Toute écriture de fichier passe par un lot de `Command::WriteFile` et toute création
//! d'entité par `Command::CreateEntity` : annulable, journalisé.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use se_assetpipe::atlas::{AtlasTable, atlas_png, build_atlas_from_files, rewrite_sprites};
use se_assetpipe::ids::plan_import;
use se_assetpipe::refs::{RefKind, list_files};
use se_assetpipe::textures::{describe, encode_source, ktx2_path};
use se_assetpipe::{PipelineOptions, TextureMode, TextureTarget, TextureUsage, analyze, optimize};
use se_command::{Command, EntityId, IdAllocator, assign_ids, entity_by_id, existing_ids};
use se_core::{
    PREFAB_VERSION, Placement, PrefabEntity, PrefabFile, place, resolve_prefab, resolve_prefab_file,
};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, arg_str, confirmed, json_text, safe_path};
use crate::tools::{ToolDef, object};
use crate::{Permission, ToolContent, ToolContext, ToolHints};

/// Définitions des outils du pipeline d'assets.
#[must_use]
#[allow(clippy::too_many_lines)]
pub(crate) fn assetpipe_tool_defs() -> Vec<ToolDef> {
    use Permission::{Read, Scenes};
    let roots = json!({ "type": "array", "items": { "type": "string" }, "description": "Racines (scène de départ…), relatives aux assets ; défaut : start_scene + [pipeline].keep du .seproj" });
    vec![
        ToolDef {
            name: "find_unused_assets",
            description: "Liste les assets jamais référencés depuis les racines (scène de départ et `keep` du .seproj par défaut, ou `roots`) en suivant scènes, prefabs, animations, scripts Luau et ressources ; signale aussi les sources d'édition (.sesprite, .psd, .fbx…) et les références cassées. Lecture seule.",
            schema: object(json!({ "roots": roots }), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "asset_report",
            description: "Simule le pipeline de build sur une copie temporaire (assets inutilisés exclus, atlas, textures KTX2, JSON compactés) et renvoie les tailles avant/après, étape par étape. `textures` : auto (défaut), compressed ou png ; `target` : pc (défaut : BC7, BC5, BC6H), mobile (ASTC) ou mobile_etc2 (ETC2, tout Android). Chaque texture convertie est listée avec son format et sa mémoire vidéo. Ne modifie rien.",
            schema: object(
                json!({ "roots": roots, "textures": { "type": "string", "enum": ["auto", "compressed", "bc7", "png"] }, "target": { "type": "string", "enum": TextureTarget::NAMES }, "atlas": { "type": "boolean" } }),
                &[],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "build_atlas",
            description: "Regroupe des PNG (`images`, relatifs aux assets ; défaut : toutes les petites images utilisées seulement par des Sprite) dans un atlas `output` (ex. atlas/decor.png) + table `<output>.atlas.json`, puis réécrit Sprite.image/Sprite.region des scènes et prefabs (`scenes`, défaut : tous). Recharger la scène ouverte avec load_scene ensuite. Écraser demande `confirm: true`. Annulable.",
            schema: object(
                json!({
                    "images": { "type": "array", "items": { "type": "string" } },
                    "output": { "type": "string" },
                    "scenes": { "type": "array", "items": { "type": "string" } },
                    "confirm": { "type": "boolean" }
                }),
                &["output"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "compress_textures",
            description: "Convertit des images PNG ou .hdr (`images`) en KTX2 + zstd à côté (même nom, .ktx2) : 4× moins de mémoire vidéo, lu directement par le GPU (repli CPU sinon). `target` : pc (défaut : BC7, BC6H pour .hdr), mobile (ASTC) ou mobile_etc2 (ETC2) ; `usage` : color (défaut) ou normal (normal map : BC5, ASTC ou EAC). Le build choisit tout seul le bon format pour chaque machine : cet outil sert à voir le résultat. Côtés multiples de 4 obligatoires. `rewrite: true` remplace aussi les références dans scènes, prefabs et .seanim (sinon le build le fera tout seul). Évitez le pixel art (artefacts). Annulable.",
            schema: object(
                json!({
                    "images": { "type": "array", "items": { "type": "string" } },
                    "target": { "type": "string", "enum": TextureTarget::NAMES },
                    "usage": { "type": "string", "enum": ["color", "normal"] },
                    "rewrite": { "type": "boolean" },
                    "confirm": { "type": "boolean" }
                }),
                &["images"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "import_asset",
            description: "Importe un fichier source placé dans les assets : .psd → PNG aplati (`layers: true` : un PNG par calque visible), .fbx → .glb (via Blender), .ase/.aseprite → .sesprite + spritesheet .png + .seanim. Écrit les fichiers à côté de la source. Écraser demande `confirm: true`. Annulable.",
            schema: object(
                json!({
                    "path": { "type": "string" },
                    "layers": { "type": "boolean" },
                    "confirm": { "type": "boolean" }
                }),
                &["path"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "prefab_create",
            description: "Crée un prefab .seprefab. Soit `entities` : [{\"name\", \"components\"} ou {\"name\", \"prefab\": \"autre.seprefab\", \"transform\": {...}, \"overrides\": {\"enfant\": {\"Composant\": {…}}}}] (imbrication) ; une entité suit une autre entité du prefab avec \"parent\": \"corps\" et \"local\": {\"translation\": [x, y, z]} (place dans le repère du parent), soit `ids` : entités du monde copiées (positions rendues relatives à la première). Écraser demande `confirm: true`. Annulable.",
            schema: object(
                json!({
                    "path": { "type": "string", "description": "ex. prefabs/maison.seprefab" },
                    "entities": { "type": "array", "items": { "type": "object" } },
                    "ids": { "type": "array", "items": { "type": "integer" } },
                    "confirm": { "type": "boolean" }
                }),
                &["path"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "prefab_variant",
            description: "Crée une variante d'un prefab : `base` (prefab d'origine), `overrides` par nom d'entité ({\"toit\": {\"Sprite\": {\"color\": [1,0,0,1]}}} ; null retire un composant ; noms imbriqués « porte/poignee »), `entities` à ajouter. La variante suit les changements de sa base. Annulable.",
            schema: object(
                json!({
                    "path": { "type": "string" },
                    "base": { "type": "string" },
                    "overrides": { "type": "object" },
                    "entities": { "type": "array", "items": { "type": "object" } },
                    "confirm": { "type": "boolean" }
                }),
                &["path", "base"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "prefab_instantiate",
            description: "Crée dans le monde toutes les entités d'un prefab (bases, variantes et imbrications résolues), en un seul lot annulable. `name` : préfixe des noms (« maison_1/porte ») ; `transform` : placement (Transform 2D {\"translation\": [x, y], \"rotation\", \"scale\"} ou 3D {\"translation\": [x, y, z], \"rotation\": [deg…]}). Renvoie les IDs créés.",
            schema: object(
                json!({
                    "path": { "type": "string" },
                    "name": { "type": "string" },
                    "transform": { "type": "object" }
                }),
                &["path"],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
    ]
}

/// Argument `target` : machine visée par les textures (défaut : pc).
fn target_arg(args: &Map<String, Value>) -> Result<TextureTarget, String> {
    args.get("target")
        .and_then(Value::as_str)
        .map_or(Ok(TextureTarget::Pc), |t| {
            TextureTarget::parse(t).map_err(|e| e.to_string())
        })
}

/// Chemin relatif sûr dont l'extension est dans `allowed`.
fn safe_any(root: &Path, rel: &str, allowed: &[&str]) -> Result<PathBuf, String> {
    let ext = Path::new(rel)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if !allowed.contains(&ext.as_str()) {
        return Err(format!(
            "chemin « {rel} » refusé : extensions acceptées : {}",
            allowed
                .iter()
                .map(|e| format!(".{e}"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    safe_path(root, rel, &ext)
}

fn str_list(args: &Map<String, Value>, name: &str) -> Result<Option<Vec<String>>, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(items)) => items
            .iter()
            .map(|v| {
                v.as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| format!("« {name} » : liste de textes attendue"))
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Some),
        Some(_) => Err(format!("« {name} » : liste de textes attendue")),
    }
}

fn write_cmd(path: &Path, bytes: Vec<u8>) -> Command {
    Command::WriteFile {
        path: path.display().to_string(),
        contents: Some(bytes),
    }
}

/// Racines par défaut : `start_scene` + `[pipeline].keep` du `.seproj` du dossier parent.
fn project_roots(assets_root: &Path) -> Result<Vec<String>, String> {
    let parent = assets_root.parent().unwrap_or(assets_root);
    let mut found = Vec::new();
    if let Ok(entries) = std::fs::read_dir(parent) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path
                .extension()
                .is_some_and(|e| e == se_build::PROJECT_EXTENSION)
                && let Ok(project) = se_build::ProjectFile::load(&path)
                && project.assets_dir(parent) == assets_root
            {
                let mut roots = vec![project.start_scene.clone()];
                roots.extend(project.pipeline.keep.iter().cloned());
                found.push(roots);
            }
        }
    }
    match found.len() {
        1 => Ok(found.remove(0)),
        0 => Err(format!(
            "aucun .seproj pour le dossier d'assets « {} » : donner `roots` (ex. [\"scenes/main.sescene\"])",
            assets_root.display()
        )),
        n => Err(format!(
            "{n} fichiers .seproj utilisent ces assets : donner `roots` explicitement"
        )),
    }
}

fn roots_arg(args: &Map<String, Value>, assets_root: &Path) -> Result<Vec<String>, String> {
    match str_list(args, "roots")? {
        Some(r) if !r.is_empty() => Ok(r),
        _ => project_roots(assets_root),
    }
}

impl ToolContext<'_> {
    pub(crate) fn call_assetpipe(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "find_unused_assets" => self.find_unused_assets(args),
            "asset_report" => self.asset_report(args),
            "build_atlas" => self.build_atlas(client, args),
            "compress_textures" => self.compress_textures(client, args),
            "import_asset" => self.import_asset(client, args),
            "prefab_create" => self.prefab_create(client, args),
            "prefab_variant" => self.prefab_variant(client, args),
            "prefab_instantiate" => self.prefab_instantiate(client, args),
            _ => return None,
        })
    }

    fn find_unused_assets(&mut self, args: &Map<String, Value>) -> Out {
        let roots = roots_arg(args, self.assets_root)?;
        let report = analyze(self.assets_root, &roots).map_err(|e| e.to_string())?;
        let summary = report.summary();
        let value = json!({
            "roots": roots,
            "summary": summary,
            "unused": report.unused,
            "missing": report.missing.iter().map(|(f, s)| json!({ "in": f, "reference": s })).collect::<Vec<_>>(),
            "used_bytes": report.used_bytes,
            "unused_bytes": report.unused_bytes,
        });
        Ok((vec![json_text(&value)], summary))
    }

    fn asset_report(&mut self, args: &Map<String, Value>) -> Out {
        let roots = roots_arg(args, self.assets_root)?;
        let mut options = PipelineOptions::for_scene("");
        options.roots = roots;
        if let Some(t) = args.get("textures").and_then(Value::as_str) {
            options.textures = TextureMode::parse(t).map_err(|e| e.to_string())?;
        }
        options.target = target_arg(args)?;
        if let Some(a) = args.get("atlas").and_then(Value::as_bool) {
            options.atlas = a;
        }
        // Un dossier par appel : deux rapports demandés en même temps ne se gênent pas.
        static CALLS: AtomicU32 = AtomicU32::new(0);
        let call = CALLS.fetch_add(1, Ordering::Relaxed);
        let name = format!("se_asset_report_{}_{call}", std::process::id());
        let tmp = std::env::temp_dir().join(name);
        let result = optimize(self.assets_root, &tmp, &options);
        let _ = std::fs::remove_dir_all(&tmp);
        let report = result.map_err(|e| e.to_string())?;
        let summary = report.summary();
        Ok((
            vec![
                ToolContent::Text(summary.clone()),
                json_text(&json!(report)),
            ],
            summary,
        ))
    }

    fn build_atlas(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let output = arg_str(args, "output")?.to_owned();
        let out_path = safe_path(self.assets_root, &output, "png")?;
        let table_rel = format!("{}.atlas.json", output.trim_end_matches(".png"));
        let table_path = self.assets_root.join(&table_rel);
        if (out_path.exists() || table_path.exists()) && !confirmed(args) {
            return Err(format!(
                "confirmation requise : « {output} » existe déjà. Rappelez build_atlas avec \"confirm\": true"
            ));
        }
        let images = match str_list(args, "images")? {
            Some(list) => {
                for rel in &list {
                    safe_path(self.assets_root, rel, "png")?;
                }
                list
            }
            None => {
                let roots = project_roots(self.assets_root)?;
                let usage = analyze(self.assets_root, &roots).map_err(|e| e.to_string())?;
                usage
                    .used
                    .iter()
                    .filter(|(p, refs)| {
                        p.ends_with(".png") && refs.iter().all(|r| r.kind == RefKind::SpriteImage)
                    })
                    .filter(|(p, _)| {
                        image::image_dimensions(self.assets_root.join(p))
                            .is_ok_and(|(w, h)| w <= 512 && h <= 512)
                    })
                    .map(|(p, _)| p.clone())
                    .collect()
            }
        };
        if images.len() < 2 {
            return Err(format!(
                "un atlas demande au moins 2 images ; trouvées : {}",
                if images.is_empty() {
                    "aucune".to_owned()
                } else {
                    images.join(", ")
                }
            ));
        }
        let atlas = build_atlas_from_files(self.assets_root, &images).map_err(|e| e.to_string())?;
        let scenes = match str_list(args, "scenes")? {
            Some(s) => s,
            None => list_files(self.assets_root)
                .map_err(|e| e.to_string())?
                .into_iter()
                .filter(|f| f.ends_with(".sescene") || f.ends_with(".seprefab"))
                .collect(),
        };
        let mut commands = vec![
            write_cmd(&out_path, atlas_png(&atlas).map_err(|e| e.to_string())?),
            write_cmd(
                &table_path,
                serde_json::to_string_pretty(&AtlasTable {
                    version: 1,
                    image: output.clone(),
                    size: [atlas.width, atlas.height],
                    regions: atlas.regions.clone(),
                })
                .map_err(|e| e.to_string())?
                .into_bytes(),
            ),
        ];
        let mut rewritten = Vec::new();
        for rel in &scenes {
            let path = safe_any(self.assets_root, rel, &["sescene", "seprefab"])?;
            let text =
                std::fs::read_to_string(&path).map_err(|e| format!("« {rel} » illisible : {e}"))?;
            let mut value: Value =
                serde_json::from_str(&text).map_err(|e| format!("« {rel} » invalide : {e}"))?;
            let n = rewrite_sprites(&mut value, &output, &atlas.regions);
            if n > 0 {
                let text = serde_json::to_string_pretty(&value).map_err(|e| e.to_string())? + "\n";
                commands.push(write_cmd(&path, text.into_bytes()));
                rewritten.push(json!({ "file": rel, "sprites": n }));
            }
        }
        self.execute(
            client,
            "build_atlas",
            Command::Batch {
                label: format!("atlas {output}"),
                commands,
            },
        )?;
        let summary = format!(
            "atlas « {output} » {}×{} : {} images, {} fichier(s) réécrit(s)",
            atlas.width,
            atlas.height,
            images.len(),
            rewritten.len()
        );
        Ok((
            vec![
                ToolContent::Text(summary.clone()),
                json_text(
                    &json!({ "regions": atlas.regions, "rewritten": rewritten, "table": table_rel }),
                ),
            ],
            summary,
        ))
    }

    fn compress_textures(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let images = str_list(args, "images")?.unwrap_or_default();
        if images.is_empty() {
            return Err(
                "argument « images » manquant (liste de PNG ou de .hdr relatifs aux assets)"
                    .to_owned(),
            );
        }
        let target = target_arg(args)?;
        let usage = match args.get("usage").and_then(Value::as_str) {
            None | Some("color") => TextureUsage::Color,
            Some("normal") => TextureUsage::Normal,
            Some(other) => {
                return Err(format!(
                    "« usage » : « {other} » inconnu ; valeurs acceptées : color, normal"
                ));
            }
        };
        let mut commands = Vec::new();
        let mut results = Vec::new();
        for rel in &images {
            let path = safe_any(self.assets_root, rel, &["png", "hdr"])?;
            let source = std::fs::read(&path).map_err(|e| format!("« {rel} » illisible : {e}"))?;
            let (bytes, _) =
                encode_source(rel, &source, target, usage).map_err(|e| e.to_string())?;
            let out_rel = ktx2_path(rel);
            let out_path = self.assets_root.join(&out_rel);
            if out_path.exists() && !confirmed(args) {
                return Err(format!(
                    "confirmation requise : « {out_rel} » existe déjà. Rappelez compress_textures avec \"confirm\": true"
                ));
            }
            let done = describe(rel, source.len() as u64, &bytes).map_err(|e| e.to_string())?;
            results.push(done);
            commands.push(write_cmd(&out_path, bytes));
        }
        let mut rewritten = 0;
        if args.get("rewrite").and_then(Value::as_bool) == Some(true) {
            for rel in list_files(self.assets_root).map_err(|e| e.to_string())? {
                if ![".sescene", ".seprefab", ".seanim"]
                    .iter()
                    .any(|e| rel.ends_with(e))
                {
                    continue;
                }
                let path = self.assets_root.join(&rel);
                let Ok(text) = std::fs::read_to_string(&path) else {
                    continue;
                };
                let Ok(mut value) = serde_json::from_str::<Value>(&text) else {
                    continue;
                };
                let mut changed = false;
                for img in &images {
                    changed |= replace_all(&mut value, img, &ktx2_path(img));
                }
                if changed {
                    let text =
                        serde_json::to_string_pretty(&value).map_err(|e| e.to_string())? + "\n";
                    commands.push(write_cmd(&path, text.into_bytes()));
                    rewritten += 1;
                }
            }
        }
        self.execute(
            client,
            "compress_textures",
            Command::Batch {
                label: "compress_textures".to_owned(),
                commands,
            },
        )?;
        let summary = format!(
            "{} texture(s) en KTX2 pour {}, {rewritten} fichier(s) réécrit(s)",
            images.len(),
            target.name()
        );
        Ok((
            vec![
                ToolContent::Text(summary.clone()),
                json_text(&json!(results)),
            ],
            summary,
        ))
    }

    fn import_asset(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?;
        safe_any(self.assets_root, rel, &["psd", "fbx", "ase", "aseprite"])?;
        let layers = args.get("layers").and_then(Value::as_bool);
        let import = plan_import(self.assets_root, rel, layers).map_err(|e| e.to_string())?;
        for (path, _) in &import.written {
            if self.assets_root.join(path).exists() && !confirmed(args) {
                return Err(format!(
                    "confirmation requise : « {path} » existe déjà. Rappelez import_asset avec \"confirm\": true (ou asset_reimport pour une source déjà importée)"
                ));
            }
        }
        let command = crate::plan_command(self.engine, &format!("import {rel}"), import.plan);
        self.execute(client, "import_asset", command)?;
        se_core::forget_asset_index(self.assets_root);
        let files = import.written;
        let written: Vec<Value> = files
            .iter()
            .map(|(path, bytes)| json!({ "path": path, "bytes": bytes }))
            .collect();
        let summary = format!("« {rel} » importé : {} fichier(s)", files.len());
        Ok((
            vec![
                ToolContent::Text(summary.clone()),
                json_text(&json!(written)),
            ],
            summary,
        ))
    }

    fn write_prefab(
        &mut self,
        client: &str,
        tool: &str,
        rel: &str,
        prefab: &PrefabFile,
        args: &Map<String, Value>,
    ) -> Out {
        let path = safe_path(self.assets_root, rel, se_core::PREFAB_EXTENSION)?;
        if path.exists() && !confirmed(args) {
            return Err(format!(
                "confirmation requise : « {rel} » existe déjà. Rappelez {tool} avec \"confirm\": true"
            ));
        }
        let text = prefab.to_json().map_err(|e| e.to_string())?;
        // Vérifie le fichier tel qu'il sera écrit (validation + résolution complète).
        let checked = PrefabFile::from_json(&text, rel).map_err(|e| e.to_string())?;
        let resolved =
            resolve_prefab_file(self.assets_root, rel, &checked, "").map_err(|e| e.to_string())?;
        self.execute(client, tool, write_cmd(&path, text.into_bytes()))?;
        let names: Vec<&str> = resolved.iter().map(|e| e.name.as_str()).collect();
        let summary = format!(
            "prefab « {rel} » : {} entité(s) une fois résolu",
            names.len()
        );
        Ok((
            vec![
                ToolContent::Text(summary.clone()),
                json_text(&json!({ "entities": names })),
            ],
            summary,
        ))
    }

    fn prefab_create(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?.to_owned();
        let entities: Vec<PrefabEntity> = if let Some(Value::Array(ids)) = args.get("ids") {
            self.entities_from_ids(ids)?
        } else {
            let list = args
                .get("entities")
                .cloned()
                .ok_or("donner `entities` (liste) ou `ids` (entités du monde)")?;
            serde_json::from_value(list).map_err(|e| format!("« entities » invalide : {e}"))?
        };
        let prefab = PrefabFile {
            version: PREFAB_VERSION,
            entities,
            ..PrefabFile::default()
        };
        self.write_prefab(client, "prefab_create", &rel, &prefab, args)
    }

    fn entities_from_ids(&mut self, ids: &[Value]) -> Result<Vec<PrefabEntity>, String> {
        assign_ids(&mut self.engine.world, &self.engine.registry);
        let mut out: Vec<PrefabEntity> = Vec::new();
        let mut entities = Vec::new();
        let mut origin: Option<Placement> = None;
        for v in ids {
            let id = v
                .as_u64()
                .filter(|i| *i >= 1)
                .map(EntityId)
                .ok_or("« ids » : entiers ≥ 1 attendus")?;
            let entity = entity_by_id(&mut self.engine.world, id).map_err(|e| e.to_string())?;
            let mut components = self
                .engine
                .registry
                .serialize_entity(&self.engine.world, entity)
                .map_err(|e| e.to_string())?;
            let name = components
                .remove("Name")
                .and_then(|n| n.as_str().map(str::to_owned))
                .unwrap_or_else(|| format!("entite_{}", id.0));
            let mut name = name.replace('/', "_");
            while out.iter().any(|e| e.name == name) {
                name.push('_');
            }
            // Positions relatives à la première entité (inverse de sa translation).
            if origin.is_none() {
                origin = if let Some(t) = components.get("Transform3d") {
                    let tr = t.get("translation").cloned().unwrap_or(json!([0, 0, 0]));
                    let neg: Vec<Value> = tr
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .map(|x| json!(-x.as_f64().unwrap_or(0.0)))
                                .collect()
                        })
                        .unwrap_or_default();
                    Placement::from_json(&json!({ "translation": neg })).ok()
                } else if let Some(t) = components.get("Transform") {
                    let tr = t.get("translation").cloned().unwrap_or(json!([0, 0]));
                    let neg: Vec<Value> = tr
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .map(|x| json!(-x.as_f64().unwrap_or(0.0)))
                                .collect()
                        })
                        .unwrap_or_default();
                    Placement::from_json(&json!({ "translation": neg })).ok()
                } else {
                    None
                };
            }
            if let Some(p) = &origin
                && (components.contains_key("Transform") || components.contains_key("Transform3d"))
            {
                place(&mut components, p)?;
            }
            components.remove(se_ecs::PARENT);
            entities.push(entity);
            out.push(PrefabEntity {
                name,
                components,
                ..PrefabEntity::default()
            });
        }
        if out.is_empty() {
            return Err("« ids » est vide".to_owned());
        }
        // Liens entre les entités copiées : par nom, avec la place dans le repère du parent.
        let world = &self.engine.world;
        for (i, entity) in entities.iter().enumerate() {
            let parent = se_ecs::parent_of(world, *entity)
                .and_then(|p| entities.iter().position(|e| *e == p));
            if let Some(parent) = parent {
                out[i].parent = Some(out[parent].name.clone());
                out[i].local = world.get::<se_ecs::Parent>(*entity).and_then(|p| p.local);
            }
        }
        Ok(out)
    }

    fn prefab_variant(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?.to_owned();
        let base = arg_str(args, "base")?.to_owned();
        safe_path(self.assets_root, &base, se_core::PREFAB_EXTENSION)?;
        let overrides = match args.get("overrides") {
            Some(v) => serde_json::from_value(v.clone())
                .map_err(|e| format!("« overrides » invalide : {e}"))?,
            None => Default::default(),
        };
        let entities = match args.get("entities") {
            Some(v) => serde_json::from_value(v.clone())
                .map_err(|e| format!("« entities » invalide : {e}"))?,
            None => Vec::new(),
        };
        let prefab = PrefabFile {
            version: PREFAB_VERSION,
            base: Some(base),
            overrides,
            entities,
        };
        self.write_prefab(client, "prefab_variant", &rel, &prefab, args)
    }

    fn prefab_instantiate(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?.to_owned();
        safe_path(self.assets_root, &rel, se_core::PREFAB_EXTENSION)?;
        let instance = args
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        assign_ids(&mut self.engine.world, &self.engine.registry);
        let before = existing_ids(&mut self.engine.world);
        let mut alloc = self
            .engine
            .world
            .get_resource::<IdAllocator>()
            .copied()
            .unwrap_or_default();
        let mut commands = Vec::new();
        let names = prefab_commands(
            self.assets_root,
            &rel,
            &instance,
            args.get("transform"),
            &mut || alloc.allocate(),
            &mut commands,
        )?;
        self.execute(
            client,
            "prefab_instantiate",
            Command::Batch {
                label: format!("instancier {rel}"),
                commands,
            },
        )?;
        let created: Vec<u64> = existing_ids(&mut self.engine.world)
            .into_iter()
            .filter(|id| !before.contains(id))
            .map(|id| id.0)
            .collect();
        let summary = format!("prefab « {rel} » instancié : {} entité(s)", created.len());
        Ok((
            vec![
                ToolContent::Text(summary.clone()),
                json_text(&json!({ "ids": created, "names": names })),
            ],
            summary,
        ))
    }
}

fn replace_all(value: &mut Value, from: &str, to: &str) -> bool {
    match value {
        Value::String(s) if s == from => {
            to.clone_into(s);
            true
        }
        Value::Array(items) => items
            .iter_mut()
            .fold(false, |acc, v| replace_all(v, from, to) | acc),
        Value::Object(map) => map
            .values_mut()
            .fold(false, |acc, v| replace_all(v, from, to) | acc),
        _ => false,
    }
}

/// Ajoute à `commands` la création de toutes les entités d'un prefab (parents d'abord), placées
/// par `transform`, avec des identifiants pris dans `new_id`. Renvoie leurs noms.
///
/// # Errors
/// Prefab introuvable ou invalide, transformation invalide.
pub fn prefab_commands(
    assets_root: &Path,
    rel: &str,
    instance: &str,
    transform: Option<&Value>,
    new_id: &mut dyn FnMut() -> EntityId,
    commands: &mut Vec<Command>,
) -> Result<Vec<String>, String> {
    let mut entities = resolve_prefab(assets_root, rel, instance).map_err(|e| e.to_string())?;
    if let Some(t) = transform {
        let placement = Placement::from_json(t)?;
        for e in &mut entities {
            place(&mut e.components, &placement)
                .map_err(|err| format!("« {} » : {err}", e.name))?;
        }
    }
    let names: Vec<String> = entities.iter().map(|e| e.name.clone()).collect();
    // Parents d'abord : chaque enfant cite l'ID déjà réservé de son parent.
    let ids: std::collections::BTreeMap<String, EntityId> =
        names.iter().map(|n| (n.clone(), new_id())).collect();
    let id_of = |name: &str| ids.get(name).copied();
    let ordered = se_ecs::parents_first(entities, |e| {
        (
            id_of(&e.name).map(|i| i.0),
            e.parent.as_deref().and_then(id_of).map(|i| i.0),
        )
    });
    for e in ordered {
        let mut components = e.components;
        if let Some(id) = e.parent.as_deref().and_then(id_of) {
            let parent = serde_json::to_value(se_ecs::Parent { id, local: e.local })
                .map_err(|e| e.to_string())?;
            components.insert(se_ecs::PARENT.to_owned(), parent);
        }
        commands.push(Command::CreateEntity {
            id: id_of(&e.name),
            components,
            scene_order: None,
        });
    }
    Ok(names)
}
