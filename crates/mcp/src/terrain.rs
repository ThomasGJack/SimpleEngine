//! Outils MCP du terrain (phase 26) : `terrain_create`, `terrain_sculpt`, `terrain_paint`,
//! `terrain_add_spline`, `terrain_add_cave`, `terrain_info`, `terrain_height_at`,
//! `terrain_bake`.
//!
//! L'état du terrain vit dans son fichier `.seterrain` (+ PNG voisins) sous le dossier
//! d'assets : chaque modification réécrit ces fichiers par `Command::WriteFile` (un lot par
//! appel, donc un seul undo). Un cache en mémoire ([`TerrainCache`]) évite de relire les
//! PNG à chaque appel ; il est invalidé dès que le JSON sur disque diffère (undo, édition à
//! la main). La cuisson crée les entités `Model3d` des morceaux par `Command` (annulable).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use glam::Vec2;
use se_command::{Command, EntityId, id_of};
use se_ecs::prelude::{Resource, With};
use se_ecs::world::World;
use se_ecs::{Name, Sea, SerializedComponents, Transform3d};
use se_terrain::{
    BakeOptions, Brush, BrushKind, Cave, Falloff, SplineKind, TERRAIN_COMPONENT, Terrain,
    TerrainComponent, TerrainRecipe, TerrainSpline, bake, bake_color, recipe_from_text,
    register_terrain_components, stem_of,
};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, arg_str, confirmed, json_text, safe_path};
use crate::tools::{ToolDef, object};
use crate::{Permission, ToolContent, ToolContext, ToolHints};

/// Terrains déjà chargés : chemin → (JSON du `.seterrain` lu, terrain).
#[derive(Resource, Default)]
pub struct TerrainCache(pub(crate) HashMap<PathBuf, (String, Terrain)>);

/// Modification d'un terrain chargé : (résumé, détails JSON).
type TerrainEdit = fn(&mut Terrain, &Map<String, Value>) -> Result<(String, Value), String>;

const AXES: &str = "Repère : x = est, z = sud (le nord est en -z), y = haut, 1 unité = 1 m ; le terrain est centré sur l'origine.";

fn path_prop() -> Value {
    json!({ "type": "string", "description": "Fichier .seterrain relatif au dossier d'assets, ex. terrains/vallee.seterrain" })
}

fn points2() -> Value {
    json!({ "type": "array", "items": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 }, "description": "Points [x, z] en mètres" })
}

/// Définitions des outils de terrain.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn terrain_tool_defs() -> Vec<ToolDef> {
    use Permission::{Read, Scenes};
    vec![
        ToolDef {
            name: "terrain_create",
            description: "Crée un terrain (.seterrain + PNG des hauteurs 16 bits et des poids de couches) depuis une `description` en texte libre français ou anglais (« vallée verte traversée par une rivière, lac au centre, montagnes enneigées au nord, route ouest-est, grotte dans la falaise, 2 km × 2 km ») OU depuis une `recipe` JSON : {\"size\": [2000, 2000], \"resolution\": 2, \"seed\": 1, \"base_height\": 20, \"roughness\": 8, \"water_level\": 0, \"features\": [{\"type\": \"mountain\", \"center\": [0, -700], \"radius\": 400, \"height\": 350, \"snow\": true, \"sharpness\": 0.6}, {\"type\": \"lake\", \"center\": [0, 0], \"radius\": 150, \"depth\": 10}, {\"type\": \"river\", \"points\": [[0, -900], [0, 900]], \"width\": 14, \"depth\": 3}, {\"type\": \"road\", \"points\": [[-990, 300], [990, 300]], \"width\": 8}, {\"type\": \"cave\", \"near\": [0, -400], \"radius\": 6, \"length\": 120}]} (types : mountain, hill, plateau, valley, lake, island, coast, plain, river, road, cave). Renvoie la recette utilisée (à corriger et renvoyer telle quelle si besoin), ce qui a été compris, un résumé (altitudes, eau, grottes) et une vue de dessus PNG. `dry_run: true` n'écrit rien. Écraser demande `confirm: true`. Annulable.",
            schema: object(
                json!({
                    "path": path_prop(),
                    "description": { "type": "string" },
                    "recipe": { "type": "object" },
                    "dry_run": { "type": "boolean" },
                    "confirm": { "type": "boolean" }
                }),
                &["path"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "terrain_sculpt",
            description: "Sculpte la heightmap avec un pinceau appliqué en chaque point [x, z] : `kind` raise (relever de `strength` m), lower (abaisser), smooth (lisser, strength 0-1), flatten (aplatir vers `target` m ou la hauteur du premier point, strength 0-1), noise (bosses de ± strength m, taille `scale` m, graine `seed`). `radius` en m, `falloff` constant|linear|smooth. Recuire ensuite avec terrain_bake. Annulable.",
            schema: object(
                json!({
                    "path": path_prop(),
                    "kind": { "type": "string", "enum": ["raise", "lower", "smooth", "flatten", "noise"] },
                    "points": points2(),
                    "radius": { "type": "number", "exclusiveMinimum": 0 },
                    "strength": { "type": "number", "minimum": 0 },
                    "falloff": { "type": "string", "enum": ["constant", "linear", "smooth"] },
                    "target": { "type": "number" },
                    "seed": { "type": "integer", "minimum": 0 },
                    "scale": { "type": "number", "exclusiveMinimum": 0 }
                }),
                &["path", "kind", "points", "radius", "strength"],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "terrain_paint",
            description: "Peint une couche de texture (grass, rock, sand, dirt, snow, road) dans un disque de `radius` m autour de chaque point [x, z], force `strength` 0-1. `auto: true` repeint à la place tout le terrain selon les règles (roche sur les pentes, sable près de l'eau, neige en altitude) puis routes et rivières. Annulable.",
            schema: object(
                json!({
                    "path": path_prop(),
                    "layer": { "type": "string" },
                    "points": points2(),
                    "radius": { "type": "number", "exclusiveMinimum": 0 },
                    "strength": { "type": "number", "minimum": 0, "maximum": 1 },
                    "falloff": { "type": "string", "enum": ["constant", "linear", "smooth"] },
                    "auto": { "type": "boolean" }
                }),
                &["path"],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "terrain_add_spline",
            description: "Ajoute une route (`kind: road` : aplatit le sol en pente douce et peint la couche road) ou une rivière (`kind: river` : creuse un lit de `depth` m qui descend toujours, rempli d'eau au rendu) suivant une courbe Catmull-Rom passant par les points [x, z]. `width` en m. Annulable.",
            schema: object(
                json!({
                    "path": path_prop(),
                    "kind": { "type": "string", "enum": ["road", "river"] },
                    "points": points2(),
                    "width": { "type": "number", "exclusiveMinimum": 0 },
                    "depth": { "type": "number", "minimum": 0 }
                }),
                &["path", "kind", "points", "width"],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "terrain_add_cave",
            description: "Ajoute une grotte : tunnel de rayon `radius` m le long des points [x, y, z] (entrée d'abord, l'entrée est percée dans le maillage du terrain), ou placée automatiquement dans la pente la plus raide autour de `near` [x, z] et longue de `length` m. Annulable.",
            schema: object(
                json!({
                    "path": path_prop(),
                    "points": { "type": "array", "items": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 } },
                    "near": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 },
                    "radius": { "type": "number", "minimum": 1, "maximum": 50 },
                    "length": { "type": "number", "exclusiveMinimum": 0 }
                }),
                &["path"],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "terrain_info",
            description: "Résumé d'un terrain : taille, résolution, altitudes min/max, niveau de l'eau, part immergée, ligne de neige, couches, routes, rivières, grottes, recette d'origine. `preview: true` ajoute une vue de dessus PNG des couleurs cuites.",
            schema: object(
                json!({ "path": path_prop(), "preview": { "type": "boolean" } }),
                &["path"],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "terrain_height_at",
            description: "Pour chaque point [x, z] : hauteur du sol (m), normale, pente (°), couche dominante, surface de l'eau au-dessus (lac, rivière, mer), trou (entrée de grotte), sol/plafond d'un tunnel de grotte à cette verticale, et si le point est dans le terrain.",
            schema: object(
                json!({ "path": path_prop(), "points": points2() }),
                &["path", "points"],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "terrain_bake",
            description: "Cuit le terrain pour l'affichage : morceaux .glb de `chunk_size` m (défaut 256) avec texture des couches embarquée (`texture_size` px, défaut 256) et `lods` niveaux de détail (défaut 3), plan d'eau et tubes des grottes, dans `out_dir` (défaut terrains/<nom>_baked). Crée (ou remplace) les entités de la scène : une entité racine {\"Terrain\": {\"path\": …}} et une entité Model3d + Transform3d par morceau au niveau de détail `lod` (défaut 0), plus l'eau et les grottes. `sea` : une vraie mer (`sea_create`) recouvre ce terrain, son plan d'eau n'est pas dessiné (par défaut : vrai si la scène en a une à ce niveau). Ajouter ensuite une lumière (DirectionalLight) et regarder avec screenshot {\"eye\": [x, y, z], \"look_at\": [x, y, z]}. Recuire par-dessus une cuisson existante demande `confirm: true`. Annulable (fichiers et entités).",
            schema: object(
                json!({
                    "path": path_prop(),
                    "out_dir": { "type": "string" },
                    "chunk_size": { "type": "number" },
                    "texture_size": { "type": "integer", "minimum": 16, "maximum": 2048 },
                    "lods": { "type": "integer", "minimum": 1, "maximum": 4 },
                    "lod": { "type": "integer", "minimum": 0, "maximum": 3 },
                    "sea": { "type": "boolean" },
                    "confirm": { "type": "boolean" }
                }),
                &["path"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
    ]
}

fn f32_arg(args: &Map<String, Value>, name: &str) -> Result<Option<f32>, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_f64()
            .map(|f| Some(f as f32))
            .ok_or_else(|| format!("argument « {name} » : nombre attendu, reçu {v}")),
    }
}

fn req_f32(args: &Map<String, Value>, name: &str) -> Result<f32, String> {
    f32_arg(args, name)?.ok_or_else(|| format!("argument « {name} » manquant (nombre attendu)"))
}

fn points_arg<const N: usize>(
    args: &Map<String, Value>,
    name: &str,
) -> Result<Vec<[f32; N]>, String>
where
    [f32; N]: serde::de::DeserializeOwned,
{
    let v = args
        .get(name)
        .ok_or_else(|| format!("argument « {name} » manquant (liste de points attendue)"))?;
    let pts: Vec<[f32; N]> = serde_json::from_value(v.clone()).map_err(|_| {
        format!(
            "argument « {name} » : liste de points à {N} nombres attendue, ex. [[0, 0], [100, 50]]"
        )
    })?;
    if pts.is_empty() {
        return Err(format!("argument « {name} » : au moins un point attendu"));
    }
    Ok(pts)
}

fn falloff_arg(args: &Map<String, Value>) -> Result<Falloff, String> {
    match args.get("falloff").and_then(Value::as_str) {
        None => Ok(Falloff::Smooth),
        Some("constant") => Ok(Falloff::Constant),
        Some("linear") => Ok(Falloff::Linear),
        Some("smooth") => Ok(Falloff::Smooth),
        Some(o) => Err(format!(
            "atténuation « {o} » inconnue ; possibles : constant, linear, smooth"
        )),
    }
}

/// Fichiers (chemin absolu, contenu) d'un terrain sauvegardé dans `path`.
pub(crate) fn terrain_files(
    terrain: &Terrain,
    path: &Path,
) -> Result<Vec<(PathBuf, Vec<u8>)>, String> {
    let stem = stem_of(path).map_err(|e| e.to_string())?;
    let dir = path.parent().unwrap_or(Path::new(""));
    Ok(terrain
        .to_files(&stem)
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|(name, bytes)| (dir.join(name), bytes))
        .collect())
}

pub(crate) fn preview_png(terrain: &Terrain, side: u32) -> Result<Vec<u8>, String> {
    let o = terrain.heights.origin();
    let size = terrain.heights.size();
    let h = ((side as f32 * size.y / size.x.max(1.0)) as u32).max(1);
    let img = bake_color(terrain, o, o + size, side, h);
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut out, image::ImageFormat::Png)
        .map_err(|e| format!("aperçu PNG : {e}"))?;
    Ok(out.into_inner())
}

impl ToolContext<'_> {
    /// Outils de terrain ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_terrain(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "terrain_create" => self.terrain_create(client, args),
            "terrain_sculpt" => self.terrain_edit(client, tool, args, sculpt),
            "terrain_paint" => self.terrain_edit(client, tool, args, paint),
            "terrain_add_spline" => self.terrain_edit(client, tool, args, add_spline),
            "terrain_add_cave" => self.terrain_edit(client, tool, args, add_cave),
            "terrain_info" => self.terrain_info(args),
            "terrain_height_at" => self.terrain_height_at(args),
            "terrain_bake" => self.terrain_bake(client, args),
            _ => return None,
        })
    }

    pub(crate) fn terrain_path(
        &self,
        args: &Map<String, Value>,
    ) -> Result<(String, PathBuf), String> {
        let rel = arg_str(args, "path")?.to_owned();
        let path = safe_path(self.assets_root, &rel, se_terrain::TERRAIN_EXTENSION)?;
        Ok((rel, path))
    }

    /// Terrain du fichier `path` (cache si le JSON sur disque n'a pas changé).
    pub(crate) fn load_terrain(&mut self, rel: &str, path: &Path) -> Result<Terrain, String> {
        let json = std::fs::read_to_string(path).map_err(|e| {
            format!(
                "terrain « {rel} » introuvable ({e}) ; créez-le avec terrain_create. Terrains existants : {}",
                self.existing_terrains()
            )
        })?;
        let world = &mut self.engine.world;
        if let Some(cache) = world.get_resource::<TerrainCache>()
            && let Some((cached_json, terrain)) = cache.0.get(path)
            && *cached_json == json
        {
            return Ok(terrain.clone());
        }
        let terrain = Terrain::load(path).map_err(|e| e.to_string())?;
        world
            .get_resource_or_insert_with(TerrainCache::default)
            .0
            .insert(path.to_path_buf(), (json, terrain.clone()));
        Ok(terrain)
    }

    fn existing_terrains(&self) -> String {
        let mut found = Vec::new();
        let mut stack = vec![self.assets_root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for e in entries.flatten() {
                let p = e.path();
                if p.is_dir() && found.len() < 50 {
                    stack.push(p);
                } else if p
                    .extension()
                    .is_some_and(|x| x == se_terrain::TERRAIN_EXTENSION)
                    && let Ok(r) = p.strip_prefix(self.assets_root)
                {
                    found.push(r.to_string_lossy().replace('\\', "/"));
                }
            }
        }
        found.sort();
        if found.is_empty() {
            "(aucun)".to_owned()
        } else {
            found.join(", ")
        }
    }

    /// Écrit le terrain (lot de `WriteFile`, un seul undo) et met le cache à jour.
    fn save_terrain(
        &mut self,
        client: &str,
        tool: &str,
        path: &Path,
        terrain: &mut Terrain,
        label: String,
    ) -> Result<(), String> {
        terrain.revision += 1;
        let files = terrain_files(terrain, path)?;
        let json = String::from_utf8_lossy(&files[0].1).into_owned();
        let commands = files
            .into_iter()
            .map(|(p, bytes)| Command::WriteFile {
                path: p.to_string_lossy().into_owned(),
                contents: Some(bytes),
            })
            .collect();
        self.execute(client, tool, Command::Batch { label, commands })?;
        self.engine
            .world
            .get_resource_or_insert_with(TerrainCache::default)
            .0
            .insert(path.to_path_buf(), (json, terrain.clone()));
        Ok(())
    }

    pub(crate) fn terrain_create(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let (rel, path) = self.terrain_path(args)?;
        let (recipe, notes, ignored) = match (args.get("recipe"), args.get("description")) {
            (Some(r), _) if !r.is_null() => {
                let recipe: TerrainRecipe = serde_json::from_value(r.clone())
                    .map_err(|e| format!("recette invalide : {e}"))?;
                (recipe, Vec::new(), Vec::new())
            }
            (_, Some(Value::String(text))) if !text.trim().is_empty() => {
                let i = recipe_from_text(text);
                (i.recipe, i.notes, i.ignored)
            }
            _ => {
                return Err(
                    "argument « description » (texte libre) ou « recipe » (objet JSON) attendu"
                        .to_owned(),
                );
            }
        };
        let mut recipe = recipe;
        if recipe.name == "terrain"
            && let Ok(stem) = stem_of(&path)
        {
            recipe.name = stem;
        }
        let area = recipe.size[0] * recipe.size[1] / recipe.resolution.max(0.01).powi(2);
        if area > 4.2e6 {
            return Err(format!(
                "terrain trop fin : {:.0} échantillons (4,2 millions au plus) ; augmentez « resolution » (actuellement {} m) ou réduisez « size » {:?}",
                area, recipe.resolution, recipe.size
            ));
        }
        let mut terrain = recipe.generate().map_err(|e| e.to_string())?;
        let preview = preview_png(&terrain, 512)?;
        let dry = args.get("dry_run").and_then(Value::as_bool) == Some(true);
        if !dry {
            if path.exists() && !confirmed(args) {
                return Err(format!(
                    "confirmation requise : « {rel} » existe déjà. Rappelez terrain_create avec \"confirm\": true pour l'écraser"
                ));
            }
            terrain.revision = 0;
            self.save_terrain(
                client,
                "terrain_create",
                &path,
                &mut terrain,
                format!("terrain_create {rel}"),
            )?;
        }
        let summary = format!(
            "terrain « {rel} » {} : {} × {} m, altitudes {:.0} à {:.0} m, {} relief(s)",
            if dry {
                "simulé (rien écrit)"
            } else {
                "créé"
            },
            recipe.size[0],
            recipe.size[1],
            terrain.heights.min_max().0,
            terrain.heights.min_max().1,
            recipe.features.len()
        );
        let recipe_json = serde_json::to_value(&recipe).map_err(|e| e.to_string())?;
        let value = json!({
            "path": rel,
            "written": !dry,
            "recipe": recipe_json,
            "understood": notes,
            "ignored": ignored,
            "summary": terrain.summary(),
            "axes": AXES,
            "next": "terrain_bake pour l'afficher ; terrain_sculpt / terrain_paint / terrain_add_spline / terrain_add_cave pour retoucher",
        });
        Ok((
            vec![
                json_text(&value),
                ToolContent::Png(preview),
                ToolContent::Text(summary.clone()),
            ],
            summary,
        ))
    }

    fn terrain_edit(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
        edit: TerrainEdit,
    ) -> Out {
        let (rel, path) = self.terrain_path(args)?;
        let mut terrain = self.load_terrain(&rel, &path)?;
        let (what, details) = edit(&mut terrain, args)?;
        self.save_terrain(client, tool, &path, &mut terrain, format!("{tool} {rel}"))?;
        let summary = format!(
            "terrain « {rel} » : {what} (révision {}) ; recuire avec terrain_bake pour voir",
            terrain.revision
        );
        let value = json!({ "path": rel, "result": details, "revision": terrain.revision });
        Ok((
            vec![json_text(&value), ToolContent::Text(summary.clone())],
            summary,
        ))
    }

    fn terrain_info(&mut self, args: &Map<String, Value>) -> Out {
        let (rel, path) = self.terrain_path(args)?;
        let terrain = self.load_terrain(&rel, &path)?;
        let mut value = terrain.summary();
        value["path"] = json!(rel);
        value["recipe"] = serde_json::to_value(&terrain.recipe).unwrap_or_default();
        let mut content = vec![json_text(&value)];
        if args.get("preview").and_then(Value::as_bool) == Some(true) {
            content.push(ToolContent::Png(preview_png(&terrain, 512)?));
        }
        let (lo, hi) = terrain.heights.min_max();
        let size = terrain.heights.size();
        let summary = format!(
            "terrain « {rel} » : {} × {} m, altitudes {lo:.0} à {hi:.0} m",
            size.x, size.y
        );
        Ok((content, summary))
    }

    fn terrain_height_at(&mut self, args: &Map<String, Value>) -> Out {
        let (rel, path) = self.terrain_path(args)?;
        let terrain = self.load_terrain(&rel, &path)?;
        let points = points_arg::<2>(args, "points")?;
        if points.len() > 1000 {
            return Err(format!("{} points demandés (1000 au plus)", points.len()));
        }
        let samples: Vec<Value> = points
            .iter()
            .map(|[x, z]| {
                let mut v = serde_json::to_value(terrain.sample(*x, *z)).unwrap_or_default();
                v["x"] = json!(x);
                v["z"] = json!(z);
                v
            })
            .collect();
        let summary = format!("{} point(s) mesuré(s) sur « {rel} »", samples.len());
        Ok((
            vec![json_text(&json!({ "path": rel, "samples": samples }))],
            summary,
        ))
    }

    #[allow(clippy::too_many_lines)]
    pub(crate) fn terrain_bake(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let (rel, path) = self.terrain_path(args)?;
        let terrain = self.load_terrain(&rel, &path)?;
        let stem = stem_of(&path).map_err(|e| e.to_string())?;
        let rel_dir = Path::new(&rel)
            .parent()
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        let default_dir = if rel_dir.is_empty() {
            format!("{stem}_baked")
        } else {
            format!("{rel_dir}/{stem}_baked")
        };
        let out_dir = args
            .get("out_dir")
            .and_then(Value::as_str)
            .map_or(default_dir, |s| s.trim_end_matches('/').to_owned());
        // Vérifie que le dossier est sûr (relatif, sans « .. »).
        safe_path(self.assets_root, &format!("{out_dir}/x.glb"), "glb")?;
        let mut options = BakeOptions::default();
        if let Some(c) = f32_arg(args, "chunk_size")? {
            options.chunk_size = c;
        }
        if let Some(t) = args.get("texture_size").and_then(Value::as_u64) {
            options.texture_size = t.min(4096) as u32;
        }
        if let Some(l) = args.get("lods").and_then(Value::as_u64) {
            options.lods = l.min(8) as u32;
        }
        options.sea = match args.get("sea").and_then(Value::as_bool) {
            Some(sea) => sea,
            None => sea_at(&mut self.engine.world, terrain.water_level),
        };
        let lod = args.get("lod").and_then(Value::as_u64).unwrap_or(0) as usize;
        if lod >= options.lods as usize {
            return Err(format!(
                "niveau de détail {lod} affiché, mais {} niveau(x) cuit(s) (0 à {})",
                options.lods,
                options.lods - 1
            ));
        }
        let out = bake(&terrain, &out_dir, &options).map_err(|e| e.to_string())?;

        let prefix = format!("terrain {stem}");
        let old = baked_entities(&mut self.engine.world, &prefix);
        let already = out
            .files
            .iter()
            .any(|(p, _)| self.assets_root.join(p).exists());
        if (!old.is_empty() || already) && !confirmed(args) {
            return Err(format!(
                "confirmation requise : une cuisson de « {rel} » existe déjà ({} entité(s) {:?}, fichiers dans « {out_dir} »). Rappelez terrain_bake avec \"confirm\": true pour la remplacer",
                old.len(),
                old
            ));
        }
        register_terrain_components(&mut self.engine.registry).map_err(|e| e.to_string())?;
        let mut commands =
            bake_commands(self.assets_root, &rel, &prefix, &out, &options, lod, &old);
        commands.extend(river_commands(&terrain, &prefix)?);
        let bytes: usize = out.files.iter().map(|(_, b)| b.len()).sum();
        let triangles: usize = out.chunks.iter().map(|c| c.triangles).sum();
        self.execute(
            client,
            "terrain_bake",
            Command::Batch {
                label: format!("terrain_bake {rel}"),
                commands,
            },
        )?;

        let mut created = Vec::new();
        {
            let world: &mut World = &mut self.engine.world;
            for e in world.iter_entities() {
                if let Some(name) = e.get::<Name>()
                    && (name.0 == prefix || name.0.starts_with(&format!("{prefix} /")))
                    && let Some(id) = id_of(world, e.id())
                {
                    created.push(json!({ "id": id.0, "name": name.0 }));
                }
            }
        }
        let (lo, hi) = terrain.heights.min_max();
        let size = terrain.heights.size();
        let center = terrain.heights.origin() + size * 0.5;
        let eye_dist = size.max_element();
        let value = json!({
            "path": rel,
            "out_dir": out_dir,
            "chunks": out.chunks,
            "water": out.water,
            "caves": out.caves,
            "rocks": out.rocks,
            "rock_triangles": out.rock_triangles,
            "overview": out.overview,
            "files": out.files.len(),
            "bytes": bytes,
            "triangles_lod0": triangles,
            "displayed_lod": lod,
            "entities": created,
            "suggested_screenshot": {
                "eye": [center.x, hi + eye_dist * 0.55, center.y + eye_dist * 0.75],
                "look_at": [center.x, (lo + hi) * 0.25, center.y]
            },
            "axes": AXES,
        });
        let summary = format!(
            "terrain « {rel} » cuit : {} morceaux ({} triangles au niveau 0, {} niveaux de détail), {} fichiers ({:.1} Mo) dans « {out_dir} », {} entité(s)",
            out.chunks.len(),
            triangles,
            options.lods,
            out.files.len(),
            bytes as f64 / 1.0e6,
            created.len()
        );
        Ok((
            vec![json_text(&value), ToolContent::Text(summary.clone())],
            summary,
        ))
    }
}

/// Commandes d'une cuisson : suppression des entités `old`, écriture des fichiers cuits,
/// entité racine (composant `Terrain`) et une entité `Model3d` par morceau, eau et grotte.
pub(crate) fn bake_commands(
    assets_root: &Path,
    rel: &str,
    prefix: &str,
    out: &se_terrain::BakeOutput,
    options: &BakeOptions,
    lod: usize,
    old: &[u64],
) -> Vec<Command> {
    let mut commands: Vec<Command> = old
        .iter()
        .map(|id| Command::DeleteEntity {
            id: se_command::EntityId(*id),
        })
        .collect();
    for (p, bytes) in &out.files {
        commands.push(Command::WriteFile {
            path: assets_root.join(p).to_string_lossy().into_owned(),
            contents: Some(bytes.clone()),
        });
    }
    let entity = |name: String, model: &str, at: [f32; 3]| {
        let mut c = SerializedComponents::new();
        c.insert("Name".to_owned(), json!(name));
        c.insert("Transform3d".to_owned(), json!({ "translation": at }));
        c.insert("Model3d".to_owned(), json!({ "model": model }));
        Command::CreateEntity {
            id: None,
            components: c,
            scene_order: None,
        }
    };
    let mut root = SerializedComponents::new();
    root.insert("Name".to_owned(), json!(prefix));
    root.insert(
        TERRAIN_COMPONENT.to_owned(),
        json!({ "path": rel, "chunk_size": options.chunk_size, "lod": lod }),
    );
    commands.push(Command::CreateEntity {
        id: None,
        components: root,
        scene_order: None,
    });
    for c in &out.chunks {
        let model = c
            .lods
            .get(lod)
            .or(c.lods.last())
            .cloned()
            .unwrap_or_default();
        commands.push(entity(
            format!("{prefix} / morceau {},{}", c.coord.x, c.coord.z),
            &model,
            c.origin,
        ));
    }
    if let Some(w) = &out.water {
        commands.push(entity(format!("{prefix} / eau"), w, [0.0; 3]));
    }
    for (k, cave) in out.caves.iter().enumerate() {
        commands.push(entity(format!("{prefix} / grotte {k}"), cave, [0.0; 3]));
    }
    for (k, rocks) in out.rocks.iter().enumerate() {
        commands.push(entity(format!("{prefix} / roches {k}"), rocks, [0.0; 3]));
    }
    commands
}

/// Entités de la rivière calculée en jeu, si le terrain lui en confie une.
pub(crate) fn river_commands(terrain: &Terrain, prefix: &str) -> Result<Vec<Command>, String> {
    if terrain.live.is_none() {
        return Ok(Vec::new());
    }
    let pieces = se_liquid::river_pieces(terrain)?;
    let commands = pieces.into_iter().map(|(name, mut components)| {
        components.insert("Name".to_owned(), json!(format!("{prefix} / {name}")));
        Command::CreateEntity {
            id: None,
            components,
            scene_order: None,
        }
    });
    Ok(commands.collect())
}

/// Écart de niveau (m) sous lequel une mer et l'eau d'un terrain sont la même eau.
const SAME_WATER: f32 = 2.0;

/// Vrai si la scène a une vraie mer au niveau `level`.
pub(crate) fn sea_at(world: &mut World, level: f32) -> bool {
    let mut seas = world.query_filtered::<&Transform3d, With<Sea>>();
    (seas.iter(world)).any(|t| (t.translation.y - level).abs() < SAME_WATER)
}

impl ToolContext<'_> {
    /// Plans d'eau de terrains déjà cuits qu'une mer au niveau `level` remplace, puis terrains
    /// à recuire, dont les rivières sont dans le même maillage.
    pub(crate) fn water_under_sea(&mut self, level: f32) -> (Vec<EntityId>, Vec<String>) {
        let mut terrains = Vec::new();
        for e in self.engine.world.iter_entities() {
            if let (Some(name), Some(terrain)) = (e.get::<Name>(), e.get::<TerrainComponent>()) {
                terrains.push((name.0.clone(), terrain.path.clone()));
            }
        }
        let (mut replaced, mut again) = (Vec::new(), Vec::new());
        for (name, rel) in terrains {
            let water = baked_entities(&mut self.engine.world, &format!("{name} / eau"));
            let known = safe_path(self.assets_root, &rel, se_terrain::TERRAIN_EXTENSION);
            let Some(terrain) = known.ok().and_then(|p| self.load_terrain(&rel, &p).ok()) else {
                continue;
            };
            if water.is_empty() || (terrain.water_level - level).abs() >= SAME_WATER {
                continue;
            }
            if terrain.splines.iter().any(|s| s.kind == SplineKind::River) {
                again.push(rel);
            } else {
                replaced.extend(water.into_iter().map(EntityId));
            }
        }
        (replaced, again)
    }
}

/// Identifiants des entités d'une cuisson (nom `prefix` ou `prefix / …`), triés.
pub(crate) fn baked_entities(world: &mut World, prefix: &str) -> Vec<u64> {
    let mut ids = Vec::new();
    let sub = format!("{prefix} /");
    for e in world.iter_entities() {
        if let Some(name) = e.get::<Name>()
            && (name.0 == prefix || name.0.starts_with(&sub))
            && let Some(id) = id_of(world, e.id())
        {
            ids.push(id.0);
        }
    }
    ids.sort_unstable();
    ids
}

fn sculpt(t: &mut Terrain, args: &Map<String, Value>) -> Result<(String, Value), String> {
    let points = points_arg::<2>(args, "points")?;
    let kind_name = arg_str(args, "kind")?;
    let kind = match kind_name {
        "raise" => BrushKind::Raise,
        "lower" => BrushKind::Lower,
        "smooth" => BrushKind::Smooth,
        "flatten" => BrushKind::Flatten {
            target: Some(match f32_arg(args, "target")? {
                Some(v) => v,
                None => t.height_at(points[0][0], points[0][1]),
            }),
        },
        "noise" => BrushKind::Noise {
            seed: args.get("seed").and_then(Value::as_u64).unwrap_or(1) as u32,
            scale: f32_arg(args, "scale")?.unwrap_or(20.0),
        },
        o => {
            return Err(format!(
                "pinceau « {o} » inconnu ; possibles : raise, lower, smooth, flatten, noise"
            ));
        }
    };
    let brush = Brush {
        kind,
        radius: req_f32(args, "radius")?,
        strength: req_f32(args, "strength")?,
        falloff: falloff_arg(args)?,
    };
    let mut changed = 0;
    for [x, z] in &points {
        changed += t.sculpt(&brush, *x, *z).map_err(|e| e.to_string())?;
    }
    let after: Vec<f32> = points.iter().map(|[x, z]| t.height_at(*x, *z)).collect();
    Ok((
        format!(
            "pinceau {kind_name} appliqué en {} point(s), {changed} échantillons modifiés",
            points.len()
        ),
        json!({ "changed_samples": changed, "heights_after": after }),
    ))
}

fn paint(t: &mut Terrain, args: &Map<String, Value>) -> Result<(String, Value), String> {
    if args.get("auto").and_then(Value::as_bool) == Some(true) {
        t.auto_paint();
        return Ok((
            "repeint selon les règles (pente, altitude, eau)".to_owned(),
            json!({ "auto": true }),
        ));
    }
    let layer = arg_str(args, "layer").map_err(|e| {
        format!(
            "{e} ; couches : {}",
            t.layers
                .defs()
                .iter()
                .map(|d| d.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )
    })?;
    let points = points_arg::<2>(args, "points")?;
    let radius = req_f32(args, "radius")?;
    let strength = f32_arg(args, "strength")?.unwrap_or(1.0);
    let falloff = falloff_arg(args)?;
    let mut changed = 0;
    for [x, z] in &points {
        changed += t
            .paint(layer, *x, *z, radius, strength, falloff)
            .map_err(|e| e.to_string())?;
    }
    let dominant: Vec<String> = points
        .iter()
        .map(|[x, z]| t.layers.dominant_at(&t.heights, *x, *z).to_owned())
        .collect();
    Ok((
        format!(
            "couche « {layer} » peinte en {} point(s), {changed} échantillons",
            points.len()
        ),
        json!({ "changed_samples": changed, "dominant_after": dominant }),
    ))
}

fn add_spline(t: &mut Terrain, args: &Map<String, Value>) -> Result<(String, Value), String> {
    let kind = match arg_str(args, "kind")? {
        "road" => SplineKind::Road,
        "river" => SplineKind::River,
        o => {
            return Err(format!(
                "type de spline « {o} » inconnu ; possibles : road, river"
            ));
        }
    };
    let points = points_arg::<2>(args, "points")?;
    let depth =
        f32_arg(args, "depth")?.unwrap_or(if kind == SplineKind::River { 3.0 } else { 0.0 });
    let spline = TerrainSpline {
        kind,
        points,
        width: req_f32(args, "width")?,
        depth,
        water_levels: Vec::new(),
        bed: None,
    };
    let changed = t.add_spline(spline).map_err(|e| e.to_string())?;
    let name = if kind == SplineKind::Road {
        "route"
    } else {
        "rivière"
    };
    Ok((
        format!("{name} ajoutée, {changed} échantillons modifiés"),
        json!({ "changed_samples": changed, "splines": t.splines.len() }),
    ))
}

fn add_cave(t: &mut Terrain, args: &Map<String, Value>) -> Result<(String, Value), String> {
    let radius = f32_arg(args, "radius")?.unwrap_or(6.0);
    let cave = if args.get("points").is_some_and(|v| !v.is_null()) {
        Cave {
            points: points_arg::<3>(args, "points")?,
            radius,
        }
    } else {
        let near = match args.get("near") {
            Some(v) if !v.is_null() => Vec2::from(
                serde_json::from_value::<[f32; 2]>(v.clone())
                    .map_err(|_| "argument « near » : [x, z] attendu".to_owned())?,
            ),
            _ => terrain_center(t),
        };
        let length = f32_arg(args, "length")?.unwrap_or(120.0);
        let search = t.heights.size().max_element() * 0.3;
        Cave::auto_place(&t.heights, near, search, length, radius).map_err(|e| e.to_string())?
    };
    let holes = t.add_cave(cave.clone()).map_err(|e| e.to_string())?;
    Ok((
        format!(
            "grotte ajoutée (entrée {:?}, {holes} échantillons percés)",
            cave.points.first()
        ),
        json!({ "cave": cave, "holes": holes, "caves": t.caves.len() }),
    ))
}

fn terrain_center(t: &Terrain) -> Vec2 {
    t.heights.origin() + t.heights.size() * 0.5
}
