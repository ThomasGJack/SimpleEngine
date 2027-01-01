//! Outils MCP des liens entre assets (phase 133) : `asset_info`, `asset_sync`, `asset_move`,
//! `asset_import_settings`, `asset_reimport`, et des dossiers : `asset_folders`,
//! `asset_folder_create`, `asset_folder_delete`, `asset_organize`.
//!
//! Les fichiers et la scène ouverte changent dans un même lot de commandes : un seul
//! `undo` remet tout en place.

use std::path::Path;

use se_assetpipe::folders::{list_folders, plan_create_folders, plan_remove_folder, plan_tidy};
use se_assetpipe::ids::{
    FileOp, FilePlan, broken_links, outdated_sources, plan_import, plan_move, plan_settings,
    plan_sync, relink_value, sheet_of,
};
use se_assetpipe::refs::list_files;
use se_command::{Command, EntityId, assign_ids, entity_by_id, existing_ids};
use se_core::{Engine, forget_asset_index};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, arg_str, confirmed, json_text};
use crate::tools::{ToolDef, object};
use crate::{Permission, ToolContext, ToolHints};

/// Définitions des outils de ce module.
#[must_use]
pub(crate) fn asset_link_tool_defs() -> Vec<ToolDef> {
    use Permission::{Read, Scenes};
    vec![
        ToolDef {
            name: "asset_info",
            description: "Fiche d'un asset (`path`) : identifiant stable, anciens chemins, réglages d'import, dernier import. Sans `path` : état des liens du projet (fichiers déplacés à suivre, liens cassés avec des fichiers du même nom, sources à réimporter). Lecture seule.",
            schema: object(
                json!({ "path": { "type": "string", "description": "relatif aux assets, ancien chemin ou id:<identifiant> accepté" } }),
                &[],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "asset_sync",
            description: "À appeler après avoir déplacé, renommé ou ajouté des fichiers à la main : crée les fiches .semeta manquantes, retrouve les fichiers déplacés et réécrit tous les liens (scènes, prefabs, scripts, .seproj, scène ouverte). `dry_run: true` montre ce qui changerait. `clean: true` retire les fiches des fichiers supprimés. Annulable.",
            schema: object(
                json!({ "dry_run": { "type": "boolean" }, "clean": { "type": "boolean" } }),
                &[],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "asset_folders",
            description: "Dossiers du projet (images, sons, scripts, scènes, modèles…) avec leur nombre de fichiers, vides compris. `folder` : montre aussi les fichiers de ce dossier (« / » : la racine des assets). À lire avant de ranger avec asset_folder_create, asset_move ou asset_organize. Lecture seule.",
            schema: object(
                json!({ "folder": { "type": "string", "description": "Dossier dont lister les fichiers, relatif aux assets ; « / » pour la racine (défaut : aucun, seulement les dossiers)" } }),
                &[],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "asset_folder_create",
            description: "Crée un ou plusieurs dossiers dans les assets, parents compris : images, sons, scripts, scènes, modèles… `paths: [\"images/ennemis\", \"scripts/pnj\"]`. Un dossier qui existe déjà reste tel quel. Les scripts se rangent sous `scripts/`, les scènes sous `scenes/`. Remplir ensuite avec asset_move. Annulable.",
            schema: object(
                json!({ "paths": { "type": "array", "minItems": 1, "maxItems": 200, "items": { "type": "string" }, "description": "Dossiers à créer, relatifs aux assets" } }),
                &["paths"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "asset_folder_delete",
            description: "Supprime un dossier d'assets vide (`path`), avec ses sous-dossiers vides. Refusé s'il contient encore un fichier : aucun fichier n'est jamais perdu. Annulable.",
            schema: object(
                json!({ "path": { "type": "string", "description": "Dossier vide, relatif aux assets" } }),
                &["path"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "asset_organize",
            description: "Range le projet tout seul, sans casser de lien : les fichiers laissés à la racine des assets vont dans le dossier de leur genre (images, audio, models, scripts, scenes, prefabs), et un dossier de plus de 12 fichiers reçoit un sous-dossier par famille de noms (joueur_bleu, joueur_rouge → joueur/). Ce qui est déjà rangé ne bouge pas. `dry_run: true` montre le rangement d'abord. Pour un classement à soi (par niveau, par personnage), lire asset_folders puis appeler asset_move. Annulable en un seul undo.",
            schema: object(
                json!({
                    "folder": { "type": "string", "description": "Ce dossier seul, sous-dossiers compris (défaut : tout le projet)" },
                    "dry_run": { "type": "boolean", "description": "true : montre ce qui changerait sans rien déplacer (défaut : false)" }
                }),
                &[],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "asset_move",
            description: "Déplace ou renomme un fichier ou un dossier d'assets sans casser de lien : `from` → `to` (finir `to` par « / » pour garder le nom ; « / » seul : la racine), ou plusieurs d'un coup avec `moves: [{\"from\", \"to\"}]`, pour ranger par dossiers. Les dossiers d'arrivée sont créés. Les scènes, prefabs, scripts et la scène ouverte sont réécrits. N'écrase jamais un fichier. Annulable en un seul undo.",
            schema: object(
                json!({
                    "from": { "type": "string" },
                    "to": { "type": "string" },
                    "moves": { "type": "array", "items": { "type": "object" } },
                    "dry_run": { "type": "boolean" }
                }),
                &[],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "asset_import_settings",
            description: "Règle l'import d'un asset, dans sa fiche : `compress` (auto, compressed, png ; le format suit la machine visée ; aussi pour les textures d'un .glb) et `max_size` (plus grand côté en pixels) appliqués au build, `filter` (nearest pour le pixel art, linear) appliqué tout de suite aux sprites, `layers` (un PNG par calque d'un .psd). null remet la valeur du projet. Annulable.",
            schema: object(
                json!({
                    "path": { "type": "string" },
                    "compress": { "type": ["string", "null"], "enum": ["auto", "compressed", "bc7", "png", null] },
                    "max_size": { "type": ["integer", "null"], "minimum": 4, "maximum": 16384 },
                    "filter": { "type": ["string", "null"], "enum": ["nearest", "linear", null] },
                    "layers": { "type": "boolean" }
                }),
                &["path"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "asset_reimport",
            description: "Réimporte les sources (.psd, .ase, .aseprite, .fbx) modifiées depuis leur dernier import, et elles seules ; `path` : cette source précise. Les fichiers produits gardent leur place même s'ils ont été déplacés. Un fichier retouché à la main n'est écrasé qu'avec `confirm: true`. Annulable.",
            schema: object(
                json!({ "path": { "type": "string" }, "confirm": { "type": "boolean" } }),
                &[],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
    ]
}

/// Lot de commandes annulable d'un plan : fichiers, puis liens de la scène ouverte.
#[must_use]
pub fn plan_command(engine: &mut Engine, label: &str, plan: FilePlan) -> Command {
    let mut commands: Vec<Command> = plan
        .ops
        .into_iter()
        .map(|op| match op {
            FileOp::Write(path, contents) => Command::WriteFile {
                path: path.display().to_string(),
                contents,
            },
            FileOp::Move(from, to) => Command::MoveFile {
                from: from.display().to_string(),
                to: to.display().to_string(),
            },
            FileOp::MakeDir(path) => Command::MakeFolder {
                path: path.display().to_string(),
            },
            FileOp::RemoveDir(path) => Command::RemoveFolder {
                path: path.display().to_string(),
            },
        })
        .collect();
    if !plan.links_map.is_empty() {
        assign_ids(&mut engine.world, &engine.registry);
        let ids: Vec<EntityId> = existing_ids(&mut engine.world).into_iter().collect();
        for id in ids {
            let Ok(entity) = entity_by_id(&mut engine.world, id) else {
                continue;
            };
            let Ok(components) = engine.registry.serialize_entity(&engine.world, entity) else {
                continue;
            };
            for (name, mut value) in components {
                if relink_value(&mut value, &plan.links_map) {
                    commands.push(Command::SetComponent { id, name, value });
                }
            }
        }
    }
    Command::Batch {
        label: label.to_owned(),
        commands,
    }
}

/// `path` sans danger, suivi jusqu'à sa place actuelle (ancien chemin, `id:…`).
fn current_path(root: &Path, path: &str) -> String {
    se_core::asset_path(root, path)
        .strip_prefix(root)
        .map_or_else(
            |_| path.to_owned(),
            |p| p.to_string_lossy().replace('\\', "/"),
        )
}

impl ToolContext<'_> {
    pub(crate) fn call_asset_links(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "asset_info" => self.asset_info(args),
            "asset_sync" => self.asset_sync(client, args),
            "asset_move" => self.asset_move(client, args),
            "asset_folders" => self.asset_folders(args),
            "asset_folder_create" => self.asset_folder_create(client, args),
            "asset_folder_delete" => self.asset_folder_delete(client, args),
            "asset_organize" => self.asset_organize(client, args),
            "asset_import_settings" => self.asset_import_settings(client, args),
            "asset_reimport" => self.asset_reimport(client, args),
            _ => return None,
        })
    }

    fn run_plan(&mut self, client: &str, tool: &str, plan: FilePlan) -> Result<(), String> {
        if plan.ops.is_empty() {
            return Ok(());
        }
        let command = plan_command(self.engine, tool, plan);
        let result = self.execute(client, tool, command);
        forget_asset_index(self.assets_root);
        result.map(|_| ())
    }

    fn asset_info(&mut self, args: &Map<String, Value>) -> Out {
        let root = self.assets_root;
        if let Some(path) = args.get("path").and_then(Value::as_str) {
            let rel = current_path(root, path);
            let sheet = sheet_of(root, &rel).map_err(|e| e.to_string())?;
            let summary = format!("« {rel} » : id:{}", sheet.id);
            return Ok((vec![json_text(&json!(sheet))], summary));
        }
        let report = plan_sync(root, false).map_err(|e| e.to_string())?;
        let broken = broken_links(root).map_err(|e| e.to_string())?;
        let outdated = outdated_sources(root).map_err(|e| e.to_string())?;
        let summary = format!(
            "{} asset(s), {} déplacement(s) à suivre, {} lien(s) cassé(s), {} source(s) à réimporter",
            report.assets,
            report.plan.moves.len(),
            broken.len(),
            outdated.len()
        );
        let value = json!({
            "summary": summary,
            "assets": report.assets,
            "without_sheet": report.created.len(),
            "moved": report.plan.moves,
            "files_gone": report.lost,
            "sheet_errors": report.errors,
            "broken_links": broken,
            "sources_to_reimport": outdated,
        });
        Ok((vec![json_text(&value)], summary))
    }

    fn asset_sync(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let flag = |n: &str| args.get(n).and_then(Value::as_bool) == Some(true);
        let report = plan_sync(self.assets_root, flag("clean")).map_err(|e| e.to_string())?;
        let mut summary = report.summary();
        let mut value = json!({
            "created": report.created,
            "moved": report.plan.moves,
            "relinked": report.plan.relinked,
            "files_gone": report.lost,
            "sheet_errors": report.errors,
        });
        if flag("dry_run") {
            summary = format!("simulation, rien n'est écrit : {summary}");
        } else {
            self.run_plan(client, "asset_sync", report.plan)?;
            value["broken_links"] =
                json!(broken_links(self.assets_root).map_err(|e| e.to_string())?);
        }
        value["summary"] = json!(summary);
        Ok((vec![json_text(&value)], summary))
    }

    fn asset_move(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let mut pairs = Vec::new();
        match args.get("moves") {
            Some(Value::Array(items)) => {
                for item in items {
                    let item = item
                        .as_object()
                        .ok_or("« moves » : liste de {\"from\", \"to\"} attendue")?;
                    pairs.push((
                        arg_str(item, "from")?.to_owned(),
                        arg_str(item, "to")?.to_owned(),
                    ));
                }
            }
            _ => pairs.push((
                arg_str(args, "from")?.to_owned(),
                arg_str(args, "to")?.to_owned(),
            )),
        }
        let plan = plan_move(self.assets_root, &pairs).map_err(|e| e.to_string())?;
        let summary = format!(
            "{} fichier(s) déplacé(s), {} lien(s) réécrit(s) dans {} fichier(s)",
            plan.moves.len(),
            plan.links(),
            plan.relinked.len()
        );
        let dry = args.get("dry_run").and_then(Value::as_bool) == Some(true);
        let value = json!({
            "summary": summary,
            "dry_run": dry,
            "moved": plan.moves,
            "relinked": plan.relinked,
        });
        if !dry {
            self.run_plan(client, "asset_move", plan)?;
        }
        Ok((vec![json_text(&value)], summary))
    }

    fn asset_folders(&mut self, args: &Map<String, Value>) -> Out {
        /// Assez pour décider d'un classement sans noyer la réponse.
        const LIMIT: usize = 500;
        let folders = list_folders(self.assets_root).map_err(|e| e.to_string())?;
        let (root, inside) = folders
            .split_first()
            .ok_or("dossier des assets illisible")?;
        let mut summary = format!(
            "{} dossier(s), {} fichier(s) dont {} à la racine",
            inside.len(),
            root.total,
            root.files
        );
        let mut value = json!({ "folders": inside });
        if let Some(asked) = args.get("folder").and_then(Value::as_str) {
            let asked = asked.trim_matches('/');
            if !folders.iter().any(|f| f.path == asked) {
                let known: Vec<&str> = inside.iter().map(|f| f.path.as_str()).collect();
                return Err(format!(
                    "dossier « {asked} » introuvable ; dossiers existants : {}",
                    known.join(", ")
                ));
            }
            let mut files = list_files(self.assets_root).map_err(|e| e.to_string())?;
            files.retain(|f| f.rsplit_once('/').map_or("", |(dir, _)| dir) == asked);
            summary = format!("« {asked}/ » : {} fichier(s)", files.len());
            files.truncate(LIMIT);
            value["files"] = json!(files);
        }
        value["summary"] = json!(summary);
        Ok((vec![json_text(&value)], summary))
    }

    fn asset_folder_create(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let paths: Vec<String> = args
            .get("paths")
            .and_then(Value::as_array)
            .and_then(|list| {
                let text = |v: &Value| v.as_str().map(str::to_owned);
                list.iter().map(text).collect()
            })
            .filter(|list: &Vec<String>| !list.is_empty())
            .ok_or("« paths » : liste de dossiers attendue, par exemple [\"images/ennemis\"]")?;
        let plan = plan_create_folders(self.assets_root, &paths).map_err(|e| e.to_string())?;
        let summary = format!(
            "{} dossier(s) créé(s), {} déjà là",
            plan.ops.len(),
            paths.len() - plan.ops.len()
        );
        self.run_plan(client, "asset_folder_create", plan)?;
        let value = json!({ "summary": summary, "folders": paths });
        Ok((vec![json_text(&value)], summary))
    }

    fn asset_folder_delete(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let path = arg_str(args, "path")?;
        let plan = plan_remove_folder(self.assets_root, path).map_err(|e| e.to_string())?;
        self.run_plan(client, "asset_folder_delete", plan)?;
        let summary = format!("dossier « {path} » supprimé");
        Ok((vec![json_text(&json!({ "summary": summary }))], summary))
    }

    fn asset_organize(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let folder = args.get("folder").and_then(Value::as_str).unwrap_or("");
        let tidy = plan_tidy(self.assets_root, folder).map_err(|e| e.to_string())?;
        let dry = args.get("dry_run").and_then(Value::as_bool) == Some(true);
        let summary = if tidy.plan.moves.is_empty() {
            "tout est déjà rangé".to_owned()
        } else {
            format!(
                "{}{} fichier(s) rangé(s) dans {} dossier(s), {} lien(s) réécrit(s)",
                if dry {
                    "simulation, rien n'est écrit : "
                } else {
                    ""
                },
                tidy.plan.moves.len(),
                tidy.folders.len(),
                tidy.plan.links()
            )
        };
        let value = json!({
            "summary": summary,
            "dry_run": dry,
            "folders": tidy.folders,
            "moved": tidy.plan.moves,
            "relinked": tidy.plan.relinked,
        });
        if !dry {
            self.run_plan(client, "asset_organize", tidy.plan)?;
        }
        Ok((vec![json_text(&value)], summary))
    }

    fn asset_import_settings(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = current_path(self.assets_root, arg_str(args, "path")?);
        let mut settings = sheet_of(self.assets_root, &rel)
            .map_err(|e| e.to_string())?
            .import;
        let text = |v: &Value, name: &str| match v {
            Value::Null => Ok(None),
            Value::String(s) => Ok(Some(s.clone())),
            _ => Err(format!("« {name} » : texte ou null attendu")),
        };
        if let Some(v) = args.get("compress") {
            settings.compress = text(v, "compress")?;
        }
        if let Some(v) = args.get("filter") {
            settings.filter = text(v, "filter")?;
        }
        if let Some(v) = args.get("max_size") {
            settings.max_size = match v {
                Value::Null => None,
                v => Some(
                    v.as_u64()
                        .and_then(|n| u32::try_from(n).ok())
                        .ok_or("« max_size » : nombre de pixels ou null attendu")?,
                ),
            };
        }
        if let Some(v) = args.get("layers") {
            settings.layers = v.as_bool().ok_or("« layers » : true ou false attendu")?;
        }
        let plan =
            plan_settings(self.assets_root, &rel, settings.clone()).map_err(|e| e.to_string())?;
        self.run_plan(client, "asset_import_settings", plan)?;
        let summary = format!("réglages d'import de « {rel} » enregistrés");
        Ok((
            vec![json_text(&json!({ "path": rel, "import": settings }))],
            summary,
        ))
    }

    fn asset_reimport(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let sources = match args.get("path").and_then(Value::as_str) {
            Some(path) => vec![current_path(self.assets_root, path)],
            None => outdated_sources(self.assets_root).map_err(|e| e.to_string())?,
        };
        let mut plan = FilePlan::default();
        let mut done = Vec::new();
        for rel in &sources {
            let import = plan_import(self.assets_root, rel, None).map_err(|e| e.to_string())?;
            if !import.conflicts.is_empty() && !confirmed(args) {
                return Err(format!(
                    "confirmation requise : {} retouché(s) à la main depuis l'import de « {rel} ». Rappelez asset_reimport avec \"confirm\": true pour écraser",
                    import.conflicts.join(", ")
                ));
            }
            plan.ops.extend(import.plan.ops);
            done.push(json!({
                "source": rel,
                "written": import.written.iter().map(|(p, _)| p).collect::<Vec<_>>(),
            }));
        }
        self.run_plan(client, "asset_reimport", plan)?;
        let summary = if sources.is_empty() {
            let imported = list_files(self.assets_root)
                .map_err(|e| e.to_string())?
                .iter()
                .filter(|f| se_assetpipe::import::SourceKind::from_path(f).is_ok())
                .count();
            format!("rien à réimporter ({imported} source(s) dans le projet)")
        } else {
            format!("{} source(s) réimportée(s)", sources.len())
        };
        Ok((
            vec![json_text(
                &json!({ "summary": summary, "reimported": done }),
            )],
            summary,
        ))
    }
}
