//! Côté moteur : exécution des outils MCP sur le monde (fil du moteur uniquement).

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use se_command::{
    Command, CommandHistory, CommandSource, EntityId, IdAllocator, assign_ids, entity_by_id,
    existing_ids,
};
use se_core::{Engine, SceneFile};
use se_ecs::{Name, PARENT, Parent, RealMaterial, SerializedComponents, children_of};
use se_ecs::{entity::Entity, world::World};
use se_physics::Collider3d;
use se_resources::{ResourceManager, ResourceManifest, Side};
use se_script::{ScriptError, ScriptHost};
use serde_json::{Map, Value, json};

use crate::{McpLog, McpRequest, ToolContent, ToolReply};

/// Entités par page de `query_entities`, par défaut et au plus.
const QUERY_ROWS: usize = 200;
const QUERY_ROWS_MAX: usize = 1000;

/// État d'exécution piloté par `run` / `pause` / `step`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RunState {
    /// `true` : la logique ne tourne pas (seul `step` avance).
    pub paused: bool,
}

/// Paramètres d'une capture d'écran (défini dans `se_render`, phase 103).
pub use se_render::ScreenshotRequest;

/// Fonction de capture fournie par l'application (elle seule a le GPU). Renvoie un PNG.
pub type ScreenshotFn<'a> =
    &'a mut dyn FnMut(&mut Engine, &ScreenshotRequest) -> Result<Vec<u8>, String>;

/// Fichier préparé par un outil, écrit ensuite par une commande annulable.
pub(crate) struct FileChange {
    pub path: PathBuf,
    pub contents: Vec<u8>,
    pub answer: (Vec<ToolContent>, String),
}

#[cfg(test)]
impl FileChange {
    /// Écrit le fichier sans historique, pour les essais d'un module seul.
    pub fn write(self) -> Out {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        std::fs::write(&self.path, &self.contents).map_err(|e| e.to_string())?;
        Ok(self.answer)
    }
}

/// Changement de fichier demandé par `tool` ; `None` si l'outil n'en prépare pas.
fn file_change(
    assets: &Path,
    tool: &str,
    args: &Map<String, Value>,
) -> Option<Result<FileChange, String>> {
    Some(match tool {
        "set_translation" => crate::game_data::set_translation(assets, args),
        "set_translations" => crate::locale::set_translations(assets, args),
        "loading_screen_set" => crate::loading::set(assets, args),
        "loading_screen_export" => crate::loading::export(assets, args),
        "set_style_guide" => crate::generation::set_style_guide(assets, args),
        _ => return None,
    })
}

/// Ce dont les outils ont besoin, emprunté au moteur le temps d'un appel.
pub struct ToolContext<'a> {
    /// Moteur (monde, registre, ticks).
    pub engine: &'a mut Engine,
    /// Historique des commandes (undo/redo partagé avec l'éditeur).
    pub history: &'a mut CommandHistory,
    /// Lecture / pause.
    pub run: &'a mut RunState,
    /// Journal IA.
    pub log: &'a mut McpLog,
    /// Dossier des assets (scènes, images).
    pub assets_root: &'a Path,
    /// Capture d'écran, si un GPU est disponible.
    pub screenshot: Option<ScreenshotFn<'a>>,
    /// Serveur d'assets (streaming vers les clients), s'il est lancé.
    pub asset_server: Option<&'a se_assets::AssetServer>,
}

pub(crate) type Out = Result<(Vec<ToolContent>, String), String>;

pub(crate) fn arg_id(args: &Map<String, Value>) -> Result<EntityId, String> {
    args.get("id")
        .and_then(Value::as_u64)
        .filter(|id| *id >= 1)
        .map(EntityId)
        .ok_or_else(|| "argument « id » manquant ou invalide (entier ≥ 1 attendu)".to_owned())
}

pub(crate) fn arg_str<'a>(args: &'a Map<String, Value>, name: &str) -> Result<&'a str, String> {
    args.get(name)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("argument « {name} » manquant (texte attendu)"))
}

pub(crate) fn confirmed(args: &Map<String, Value>) -> bool {
    args.get("confirm").and_then(Value::as_bool) == Some(true)
}

/// Chemin relatif sûr sous `root`, avec l'extension `ext`.
pub(crate) fn safe_path(root: &Path, rel: &str, ext: &str) -> Result<PathBuf, String> {
    let rel_path = Path::new(rel);
    let ok = !rel.is_empty()
        && rel_path
            .components()
            .all(|c| matches!(c, Component::Normal(_)));
    if !ok {
        return Err(format!(
            "chemin « {rel} » refusé : il doit être relatif à « {} », sans « .. » ni racine",
            root.display()
        ));
    }
    if rel_path.extension().is_none_or(|e| e != ext) {
        return Err(format!(
            "chemin « {rel} » refusé : extension .{ext} attendue"
        ));
    }
    Ok(root.join(rel_path))
}

pub(crate) fn json_text(value: &Value) -> ToolContent {
    ToolContent::Text(serde_json::to_string_pretty(value).unwrap_or_default())
}

/// Paramètres de capture lus dans les arguments d'un outil (`width`, `height`, `center`,
/// `view_height`, `eye`, `look_at`).
pub(crate) fn screenshot_request(args: &Map<String, Value>) -> Result<ScreenshotRequest, String> {
    let dim = |name: &str, default: u32| -> Result<u32, String> {
        match args.get(name) {
            None => Ok(default),
            Some(v) => v
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .filter(|n| (16..=4096).contains(n))
                .ok_or_else(|| format!("« {name} » doit être un entier entre 16 et 4096")),
        }
    };
    #[allow(clippy::cast_possible_truncation)]
    let center = args
        .get("center")
        .and_then(Value::as_array)
        .and_then(|a| Some([a.first()?.as_f64()? as f32, a.get(1)?.as_f64()? as f32]));
    #[allow(clippy::cast_possible_truncation)]
    let vec3 = |name: &str| -> Result<Option<[f32; 3]>, String> {
        match args.get(name) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => v
                .as_array()
                .filter(|a| a.len() == 3)
                .and_then(|a| {
                    Some([
                        a[0].as_f64()? as f32,
                        a[1].as_f64()? as f32,
                        a[2].as_f64()? as f32,
                    ])
                })
                .map(Some)
                .ok_or_else(|| format!("« {name} » doit être un tableau de 3 nombres [x, y, z]")),
        }
    };
    #[allow(clippy::cast_possible_truncation)]
    let request = ScreenshotRequest {
        eye: vec3("eye")?,
        look_at: vec3("look_at")?,
        width: dim("width", 960)?,
        height: dim("height", 540)?,
        center,
        view_height: args
            .get("view_height")
            .and_then(Value::as_f64)
            .map(|v| v as f32),
    };
    Ok(request)
}

/// Assets de la scène remplacés à l'écran, à la suite du compte rendu d'une capture.
fn missing_in_scene(world: &mut World) -> String {
    let Some(list) = world.get_resource::<se_core::MissingAssets>().cloned() else {
        return String::new();
    };
    if list.0.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    let mut query = world.query::<(
        Option<&se_ecs::Name>,
        se_ecs::query::AnyOf<(&se_ecs::Sprite, &se_ecs::Model3d)>,
    )>();
    let mut users: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for (name, (sprite, model)) in query.iter(world) {
        let paths = [
            sprite.map(|s| s.image.as_str()),
            model.map(|m| m.model.as_str()),
        ];
        for path in paths.into_iter().flatten() {
            if let Some((path, _)) = list.0.get_key_value(path) {
                let name = name.map_or("sans nom", |n| n.0.as_str());
                users.entry(path).or_default().push(format!("« {name} »"));
            }
        }
    }
    for (path, mut names) in users {
        let more = names.len().saturating_sub(3);
        names.truncate(3);
        let more = if more > 0 {
            format!(" et {more} autre(s)")
        } else {
            String::new()
        };
        out.push_str(&format!(
            "\nATTENTION, en rose vif à l'écran : {} (utilisé par {}{more})",
            list.0[path],
            names.join(", ")
        ));
    }
    out
}

/// Scène 2D sans caméra.
fn no_camera_2d(world: &mut World) -> bool {
    use se_ecs::prelude::With;
    let mut sprites = world.query_filtered::<(), With<se_ecs::Sprite>>();
    let mut models = world.query_filtered::<(), With<se_ecs::Model3d>>();
    sprites.iter(world).next().is_some()
        && models.iter(world).next().is_none()
        && se_script_api::camera::view_2d(world, 1.0).is_none()
}

impl ToolContext<'_> {
    pub(crate) fn execute(
        &mut self,
        client: &str,
        tool: &str,
        command: Command,
    ) -> Result<Value, String> {
        let source = CommandSource::Mcp {
            client: client.to_owned(),
            tool: tool.to_owned(),
        };
        let out = self
            .history
            .execute(
                &mut self.engine.world,
                &self.engine.registry,
                source,
                command,
            )
            .map_err(|e| e.to_string())?;
        Ok(json!({ "id": out.entity.map(|i| i.0), "summary": out.summary }))
    }

    /// Écrit le fichier préparé par un outil : annulable, comme un changement de la scène.
    fn write_change(&mut self, client: &str, tool: &str, change: FileChange) -> Out {
        self.execute(
            client,
            tool,
            Command::WriteFile {
                path: change.path.to_string_lossy().into_owned(),
                contents: Some(change.contents),
            },
        )?;
        Ok(change.answer)
    }

    fn create_entity(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let mut components: SerializedComponents = match args.get("components") {
            Some(Value::Object(map)) => map.clone().into_iter().collect(),
            None if args.contains_key("name") => SerializedComponents::default(),
            _ => {
                return Err(format!(
                    "argument « components » manquant (objet attendu) ; composants connus : {}",
                    self.engine.registry.names().join(", ")
                ));
            }
        };
        if let Some(name) = args.get("name") {
            components
                .entry("Name".to_owned())
                .or_insert_with(|| name.clone());
        }
        let material = components
            .get("RealMaterial")
            .and_then(|m| m["material"].as_str().map(str::to_owned));
        if let Some(collider) = components.get_mut("Collider3d") {
            self.weigh(collider, material.as_deref(), None);
        }
        let out = self.execute(
            client,
            "create_entity",
            Command::CreateEntity {
                id: None,
                components,
                scene_order: None,
            },
        )?;
        let summary = out["summary"].as_str().unwrap_or_default().to_owned();
        Ok((vec![json_text(&out)], summary))
    }

    fn delete_entity(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = arg_id(args)?;
        entity_by_id(&mut self.engine.world, id).map_err(|e| e.to_string())?;
        if !confirmed(args) {
            return Err(format!(
                "confirmation requise : supprimer l'entité {id} ? Rappelez delete_entity avec \"confirm\": true"
            ));
        }
        let command = if args.get("keep_children").and_then(Value::as_bool) == Some(true) {
            let world = &mut self.engine.world;
            let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
            let mut commands: Vec<Command> = children_of(world, entity)
                .into_iter()
                .filter_map(|c| se_ecs::ensure_id(world, c))
                .map(|id| Command::RemoveComponent {
                    id,
                    name: PARENT.to_owned(),
                })
                .collect();
            commands.push(Command::DeleteEntity { id });
            Command::Batch {
                label: format!("supprimer l'entité {id} en gardant ses enfants"),
                commands,
            }
        } else {
            Command::DeleteEntity { id }
        };
        let out = self.execute(client, "delete_entity", command)?;
        let summary = out["summary"].as_str().unwrap_or_default().to_owned();
        Ok((vec![json_text(&out)], summary))
    }

    /// Attache une entité à une autre (phase 110). Le lien est le composant `Parent`.
    fn attach_entity(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = arg_id(args)?;
        let parent = args
            .get("parent")
            .and_then(Value::as_u64)
            .filter(|p| *p >= 1)
            .ok_or("argument « parent » manquant ou invalide (ID de l'entité à suivre)")?;
        let mut value = json!({ "id": parent });
        if let Some(local) = args.get("local") {
            value["local"] = local.clone();
        }
        let mut out = self.execute(
            client,
            "attach_entity",
            Command::SetComponent {
                id,
                name: PARENT.to_owned(),
                value,
            },
        )?;
        let world = &mut self.engine.world;
        let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
        out["local"] = json!(world.get::<Parent>(entity).and_then(|p| p.local));
        let summary = format!("entité {id} attachée à l'entité {parent}");
        out["summary"] = json!(summary);
        Ok((vec![json_text(&out)], summary))
    }

    fn detach_entity(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = arg_id(args)?;
        let world = &mut self.engine.world;
        let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
        if world.get::<Parent>(entity).is_none() {
            return Err(format!(
                "l'entité {id} n'est attachée à rien (get_hierarchy liste les liens)"
            ));
        }
        let mut out = self.execute(
            client,
            "detach_entity",
            Command::RemoveComponent {
                id,
                name: PARENT.to_owned(),
            },
        )?;
        let summary = format!("entité {id} détachée, laissée en place");
        out["summary"] = json!(summary);
        Ok((vec![json_text(&out)], summary))
    }

    fn get_hierarchy(&mut self, args: &Map<String, Value>) -> Out {
        fn node(world: &World, entity: Entity) -> Value {
            let children: Vec<Value> = children_of(world, entity)
                .into_iter()
                .map(|c| node(world, c))
                .collect();
            let mut out = json!({
                "id": world.get::<EntityId>(entity).map(|i| i.0),
                "name": world.get::<Name>(entity).map(|n| n.0.clone()),
                "children": children,
            });
            if let Some(parent) = world.get::<Parent>(entity) {
                out["local"] = json!(parent.local);
            }
            out
        }
        const MAX_ROOTS: usize = 200;
        assign_ids(&mut self.engine.world, &self.engine.registry);
        let world = &mut self.engine.world;
        se_ecs::propagate_attachments(world);
        if args.contains_key("id") {
            let id = arg_id(args)?;
            let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
            let count = se_ecs::descendants_of(world, entity).len();
            let summary = format!("entité {id} : {count} entité(s) attachée(s)");
            return Ok((vec![json_text(&node(world, entity))], summary));
        }
        let roots: Vec<Entity> = existing_ids(world)
            .into_iter()
            .filter_map(|id| entity_by_id(world, id).ok())
            .collect::<Vec<_>>()
            .into_iter()
            .filter(|e| se_ecs::parent_of(world, *e).is_none())
            .filter(|e| !children_of(world, *e).is_empty())
            .collect();
        let shown: Vec<Value> = roots
            .iter()
            .take(MAX_ROOTS)
            .map(|e| node(world, *e))
            .collect();
        let summary = format!("{} entité(s) avec des enfants", roots.len());
        Ok((
            vec![json_text(&json!({ "total": roots.len(), "roots": shown }))],
            summary,
        ))
    }

    fn set_component(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = arg_id(args)?;
        let name = arg_str(args, "name")?.to_owned();
        let mut value = args
            .get("value")
            .cloned()
            .ok_or("argument « value » manquant (valeur JSON du composant)")?;
        if name == "Collider3d" {
            let entity = entity_by_id(&mut self.engine.world, id).ok();
            let world = &self.engine.world;
            let material = entity.and_then(|e| world.get::<RealMaterial>(e));
            let before = entity.and_then(|e| world.get::<Collider3d>(e));
            let (material, before) = (material.map(|m| &*m.material), before.map(|c| c.density));
            self.weigh(&mut value, material, before);
        }
        let out = self.execute(
            client,
            "set_component",
            Command::SetComponent { id, name, value },
        )?;
        let summary = out["summary"].as_str().unwrap_or_default().to_owned();
        Ok((vec![json_text(&out)], summary))
    }

    fn get_component(&mut self, args: &Map<String, Value>) -> Out {
        let id = arg_id(args)?;
        let world = &mut self.engine.world;
        let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
        let registry = &self.engine.registry;
        let value = match args.get("name").and_then(Value::as_str) {
            Some(name) => registry
                .get(world, entity, name)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| {
                    let present: Vec<String> = registry
                        .serialize_entity(world, entity)
                        .map(|c| c.into_keys().collect())
                        .unwrap_or_default();
                    format!(
                        "l'entité {id} n'a pas de composant « {name} » ; composants présents : {}",
                        if present.is_empty() {
                            "aucun".into()
                        } else {
                            present.join(", ")
                        }
                    )
                })?,
            None => {
                let all = registry
                    .serialize_entity(world, entity)
                    .map_err(|e| e.to_string())?;
                Value::Object(all.into_iter().collect())
            }
        };
        Ok((vec![json_text(&value)], format!("entité {id} lue")))
    }

    fn query_entities(&mut self, args: &Map<String, Value>) -> Out {
        // Une scène chargée par le serveur n'a pas encore d'identifiants.
        assign_ids(&mut self.engine.world, &self.engine.registry);
        let with: Vec<String> = args
            .get("with")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        for name in &with {
            if !self.engine.registry.contains(name) {
                return Err(self.engine.registry.unknown(name).to_string());
            }
        }
        let needle = args
            .get("name_contains")
            .and_then(Value::as_str)
            .map(str::to_lowercase);
        let after = match args.get("after") {
            None | Some(Value::Null) => 0,
            Some(v) => v
                .as_u64()
                .ok_or_else(|| format!("`after` = {v} : attendu, un ID d'entité (entier)"))?,
        };
        let limit = match args.get("limit") {
            None | Some(Value::Null) => QUERY_ROWS,
            Some(v) => v
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .filter(|n| (1..=QUERY_ROWS_MAX).contains(n))
                .ok_or_else(|| {
                    format!("`limit` = {v} : attendu, un entier de 1 à {QUERY_ROWS_MAX}")
                })?,
        };
        let world = &mut self.engine.world;
        let mut rows = Vec::new();
        let (mut total, mut left, mut last) = (0, 0, 0);
        for id in existing_ids(world) {
            let Ok(entity) = entity_by_id(world, id) else {
                continue;
            };
            let components = self
                .engine
                .registry
                .serialize_entity(world, entity)
                .map_err(|e| e.to_string())?;
            if !with.iter().all(|n| components.contains_key(n)) {
                continue;
            }
            let name = world.get::<Name>(entity).map(|n| n.0.clone());
            if let Some(needle) = &needle
                && !name
                    .as_deref()
                    .is_some_and(|n| n.to_lowercase().contains(needle))
            {
                continue;
            }
            total += 1;
            if id.0 <= after {
                continue;
            }
            if rows.len() == limit {
                left += 1;
            } else {
                last = id.0;
                rows.push(json!({
                    "id": id.0,
                    "name": name,
                    "components": components.keys().collect::<Vec<_>>(),
                }));
            }
        }
        let summary = format!("{total} entité(s)");
        let mut out = json!({ "total": total, "entities": rows });
        if left > 0 {
            out["next"] = json!({
                "after": last,
                "left": left,
                "hint": format!("encore {left} entité(s) : rappeler query_entities avec les mêmes filtres et `after: {last}`"),
            });
        }
        Ok((vec![json_text(&out)], summary))
    }

    fn load_scene(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?;
        safe_path(self.assets_root, rel, "sescene")?;
        let path = se_core::asset_path(self.assets_root, rel);
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("scène « {rel} » illisible : {e}"))?;
        let origin = format!("« {rel} »");
        let scene = SceneFile::from_json(&text, &origin).map_err(|e| e.to_string())?;
        let count = self.replace_scene(client, "load_scene", &origin, scene, false)?;
        se_script_api::scene_opened(&mut self.engine.world, rel);
        let summary = format!(
            "scène « {rel} » chargée : {}",
            se_command::count(count, "entité")
        );
        Ok((vec![ToolContent::Text(summary.clone())], summary))
    }

    /// Remplace les entités du monde par celles de `scene`, en une commande annulable. `exact` :
    /// partie enregistrée, dont les entités retrouvent leur identifiant.
    pub(crate) fn replace_scene(
        &mut self,
        client: &str,
        tool: &str,
        origin: &str,
        mut scene: SceneFile,
        exact: bool,
    ) -> Result<usize, String> {
        assign_ids(&mut self.engine.world, &self.engine.registry);
        let mut commands: Vec<Command> = existing_ids(&mut self.engine.world)
            .into_iter()
            .map(|id| Command::DeleteEntity { id })
            .collect();
        let count = scene.entities.len();
        // Objets attachés : IDs réservés pour les parents, créés avant leurs enfants.
        let mut alloc = self
            .engine
            .world
            .get_resource::<IdAllocator>()
            .copied()
            .unwrap_or_default();
        if exact {
            for id in scene.entities.iter().filter_map(|e| e.id) {
                alloc.reserve(EntityId(id));
            }
        } else {
            se_core::resolve_scene_links(
                &mut scene.entities,
                &self.engine.registry,
                origin,
                || alloc.allocate().0,
            )
            .map_err(|e| e.to_string())?;
        }
        self.engine.world.insert_resource(alloc);
        let ordered = se_ecs::parents_first(
            scene.entities.into_iter().enumerate().collect::<Vec<_>>(),
            |(_, e)| (e.id, se_core::parent_id(&e.components)),
        );
        commands.extend(ordered.into_iter().map(|(i, e)| Command::CreateEntity {
            id: e.id.map(EntityId),
            components: e.components,
            scene_order: Some(i as u64),
        }));
        self.execute(
            client,
            tool,
            Command::Batch {
                label: format!("charger {origin}"),
                commands,
            },
        )?;
        Ok(count)
    }

    fn save_scene(&mut self, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?;
        let path = safe_path(self.assets_root, rel, "sescene")?;
        if path.exists() && !confirmed(args) {
            return Err(format!(
                "confirmation requise : « {rel} » existe déjà. Rappelez save_scene avec \"confirm\": true pour l'écraser"
            ));
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("dossier impossible à créer : {e}"))?;
        }
        self.engine.save_scene(&path).map_err(|e| e.to_string())?;
        let summary = format!("scène sauvegardée dans « {rel} »");
        Ok((vec![ToolContent::Text(summary.clone())], summary))
    }

    fn undo_redo(&mut self, client: &str, redo: bool) -> Out {
        let source = CommandSource::Mcp {
            client: client.to_owned(),
            tool: if redo { "redo" } else { "undo" }.to_owned(),
        };
        let world = &mut self.engine.world;
        let registry = &self.engine.registry;
        let out = if redo {
            self.history.redo(world, registry, source)
        } else {
            self.history.undo(world, registry, source)
        }
        .map_err(|e| e.to_string())?;
        Ok((vec![ToolContent::Text(out.summary.clone())], out.summary))
    }

    fn step(&mut self, args: &Map<String, Value>) -> Out {
        if !self.run.paused {
            return Err("step n'est possible qu'en pause : appelez d'abord pause".to_owned());
        }
        let n = args.get("n").and_then(Value::as_u64).unwrap_or(1);
        if !(1..=10_000).contains(&n) {
            return Err(format!("n = {n} hors limites (1 à 10000)"));
        }
        self.engine.run_ticks(n);
        let summary = format!(
            "{n} tick(s) exécuté(s), tick actuel : {}",
            self.engine.tick_count()
        );
        Ok((vec![ToolContent::Text(summary.clone())], summary))
    }

    /// Image de l'application, sans rien vérifier de la scène.
    pub(crate) fn capture_png(&mut self, args: &Map<String, Value>) -> Result<Vec<u8>, String> {
        let request = screenshot_request(args)?;
        let capture = self.screenshot.as_mut().ok_or_else(|| {
            "capture indisponible : ce moteur tourne sans rendu (pas de GPU)".to_owned()
        })?;
        capture(self.engine, &request)
    }

    /// Capture (aussi utilisée par `screenshot_path_traced`, phase 24).
    pub(crate) fn call_screenshot(&mut self, args: &Map<String, Value>) -> Out {
        self.screenshot(args)
    }

    pub(crate) fn screenshot(&mut self, args: &Map<String, Value>) -> Out {
        let request = screenshot_request(args)?;
        let Some(capture) = self.screenshot.as_mut() else {
            return Err(
                "capture indisponible : ce moteur tourne sans rendu (pas de GPU)".to_owned(),
            );
        };
        let mut png = capture(self.engine, &request)?;
        // Phase 64 : simulation d'une vision daltonienne sur l'image capturée.
        let vision = match args.get("color_vision").and_then(Value::as_str) {
            None | Some("none") => None,
            Some(name) => Some(se_render::ColorFilter::from_name(name)?),
        };
        if let Some(filter) = vision {
            let image =
                se_render::ImageData::from_png_bytes(&png, "capture").map_err(|e| e.to_string())?;
            let matrix = filter.matrix(se_render::ColorFilterMode::Simulation, 1.0);
            png = se_render::filter_image(&image, &matrix)
                .to_png()
                .map_err(|e| e.to_string())?;
        }
        let mut missing = missing_in_scene(&mut self.engine.world);
        if request.center.is_none()
            && request.view_height.is_none()
            && no_camera_2d(&mut self.engine.world)
        {
            missing.push_str(
                "\nAucune Camera2d dans la scène : le jeu montrera cette vue (10 m de haut autour du \
                 centre, ou tout le décor de départ). Pour la choisir : une entité avec Transform et \
                 Camera2d",
            );
        }
        let summary = format!(
            "capture {}×{} ({} octets), tick {}{}{missing}",
            request.width,
            request.height,
            png.len(),
            self.engine.tick_count(),
            vision.map_or(String::new(), |f| format!(
                ", vision simulée : {}",
                f.name()
            ))
        );
        Ok((
            vec![ToolContent::Png(png), ToolContent::Text(summary.clone())],
            summary,
        ))
    }

    fn get_tick_profile(&mut self, args: &Map<String, Value>) -> Out {
        let profile = self.engine.tick_profile();
        let mut report = profile.report();
        if let Some(top) = args.get("top").and_then(Value::as_u64) {
            report.stages = profile.hottest(usize::try_from(top).unwrap_or(usize::MAX));
        }
        if report.ticks == 0 {
            let s = "aucun tick exécuté : lancer la simulation (run) ou step, puis rappeler \
                     get_tick_profile"
                .to_owned();
            return Ok((vec![ToolContent::Text(s.clone())], s));
        }
        let mut lines = vec![format!(
            "tick : moyenne {:.2} ms, p95 {:.2} ms, max {:.2} ms sur {} ticks (budget {:.1} ms)",
            report.total.mean_ms,
            report.total.p95_ms,
            report.total.max_ms,
            report.window,
            report.budget_ms
        )];
        lines.push(format!(
            "ECS, autour des systèmes (lancement, conditions, commandes) : {:.3} ms, {:.1} % du tick",
            report.ecs_ms,
            report.ecs_share * 100.0
        ));
        if let Some(lod) = self.engine.world.get_resource::<se_core::SimLodStats>()
            && lod.entities > 0
        {
            lines.push(format!(
                "LOD de simulation : {} entités, {} simulées ce tick, {} gelées \
                 (20/10/5/1 Hz : {:?})",
                lod.entities, lod.simulated, lod.frozen, lod.by_period
            ));
        }
        for stage in &report.stages {
            lines.push(format!(
                "{:>7.2} ms ({:>4.1} %)  {}",
                stage.mean_ms,
                stage.share * 100.0,
                stage.name
            ));
        }
        let text = format!(
            "{}\n{}",
            lines.join("\n"),
            serde_json::to_string(&report).unwrap_or_default()
        );
        let summary = lines.first().cloned().unwrap_or_default();
        Ok((vec![ToolContent::Text(text)], summary))
    }

    fn sim_lod_config(&mut self, args: &Map<String, Value>) -> Out {
        let world = &mut self.engine.world;
        let current = world
            .get_resource::<se_core::SimLodConfig>()
            .copied()
            .unwrap_or(se_core::SimLodConfig {
                enabled: false,
                ..se_core::SimLodConfig::default()
            });
        let config = if args.is_empty() {
            current
        } else {
            let mut merged = serde_json::to_value(current).map_err(|e| e.to_string())?;
            if let Value::Object(fields) = &mut merged {
                for (k, v) in args {
                    fields.insert(k.clone(), v.clone());
                }
            }
            let config: se_core::SimLodConfig = serde_json::from_value(merged).map_err(|e| {
                format!(
                    "réglages invalides : {e} ; champs : enabled, near, mid, far, freeze, \
                     slow_period, reassign_every, max_catch_up, freeze_without_viewers, cell"
                )
            })?;
            if !(config.near <= config.mid
                && config.mid <= config.far
                && config.far <= config.freeze)
            {
                return Err(format!(
                    "distances non croissantes : near {} ≤ mid {} ≤ far {} ≤ freeze {} attendu",
                    config.near, config.mid, config.far, config.freeze
                ));
            }
            world.insert_resource(config);
            config
        };
        let stats = world
            .get_resource::<se_core::SimLodStats>()
            .copied()
            .unwrap_or_default();
        let summary = format!(
            "LOD de simulation {} : 20 Hz < {} m, 10 Hz < {} m, 5 Hz < {} m, 1 Hz < {} m, gel au-delà",
            if config.enabled { "actif" } else { "inactif" },
            config.near,
            config.mid,
            config.far,
            config.freeze
        );
        let text = format!(
            "{summary}\ndernier tick : {} entités, {} simulées, {} gelées, {} joueurs\n{}",
            stats.entities,
            stats.simulated,
            stats.frozen,
            stats.viewers,
            json!({ "config": config, "stats": stats })
        );
        Ok((vec![ToolContent::Text(text)], summary))
    }

    fn get_memory_report(&mut self, args: &Map<String, Value>) -> Out {
        let mut report = se_core::memory_report(&self.engine.world);
        if let Some(top) = args.get("top").and_then(Value::as_u64) {
            report
                .components
                .truncate(usize::try_from(top).unwrap_or(usize::MAX));
        }
        let mo = |b: u64| b as f64 / (1024.0 * 1024.0);
        let mut lines = vec![format!(
            "mémoire de l'ECS : {:.2} Mo de composants pour {} entités ({} archétypes, {} \
             ressources)",
            mo(report.component_bytes),
            report.entities,
            report.archetypes,
            report.resources
        )];
        for c in &report.components {
            lines.push(format!(
                "{:>9.2} Mo  {:>9} × {:>4} o  {}",
                mo(c.bytes),
                c.entities,
                c.size,
                c.name
            ));
        }
        // Allocations du dernier tick (si un allocateur compteur est branché).
        let tick = self.engine.tick_profile().report();
        if se_core::alloc_probe_installed() && tick.ticks > 0 {
            lines.push(format!(
                "allocations : {} au dernier tick ({} octets), {:.1} en moyenne",
                tick.total.allocs_last, tick.total.alloc_bytes_last, tick.total.allocs_mean
            ));
        }
        let text = format!(
            "{}\n{}",
            lines.join("\n"),
            serde_json::to_string(&report).unwrap_or_default()
        );
        let summary = lines.first().cloned().unwrap_or_default();
        Ok((vec![ToolContent::Text(text)], summary))
    }

    fn script_budget(&mut self) -> Out {
        let Some(host) = self.engine.world.get_non_send::<ScriptHost>() else {
            return Err(
                "aucun hôte de scripts dans ce moteur : rien n'est mesuré (le jeu n'a pas de scripts Luau)"
                    .to_owned(),
            );
        };
        let report = host.script_report();
        let value = json!({
            "report": report,
            "bytecode_cache": host.bytecode_stats(),
        });
        let summary = format!(
            "{} appels au dernier tick, {:.0} µs (moyenne {:.0} µs, budget {:.0} µs) ; natif : {}",
            report.calls,
            report.last_tick_us,
            report.avg_tick_us,
            report.budget_tick_us,
            if report.native { "oui" } else { "non" }
        );
        Ok((vec![ToolContent::Text(value.to_string())], summary))
    }

    fn get_logs(&mut self, args: &Map<String, Value>) -> Out {
        let since = args.get("since").and_then(Value::as_u64).unwrap_or(0);
        let limit = args
            .get("limit")
            .and_then(Value::as_u64)
            .map_or(100, |l| usize::try_from(l).unwrap_or(100));
        let (scripts, next) = match self.engine.world.get_non_send::<ScriptHost>() {
            Some(host) => {
                let logs: Vec<_> = host.logs.since(since).collect();
                let next = logs.last().map_or(since, |l| l.seq);
                let start = logs.len().saturating_sub(limit);
                (
                    serde_json::to_value(&logs[start..]).unwrap_or_default(),
                    next,
                )
            }
            None => (json!([]), since),
        };
        let commands: Vec<_> = self.history.journal.entries().rev().take(limit).collect();
        let commands: Vec<Value> = commands
            .into_iter()
            .rev()
            .map(|e| {
                json!({
                    "seq": e.seq,
                    "source": e.source.to_string(),
                    "action": e.action,
                    "command": e.command.kind(),
                    "result": match &e.result { Ok(s) => json!({"ok": s}), Err(s) => json!({"error": s}) },
                })
            })
            .collect();
        let value = json!({
            "scripts": scripts,
            "next_since": next,
            "commands": commands,
            // Phase 111 : paniques attrapées (détail : system_list).
            "faults": self.faults_json(limit),
        });
        Ok((vec![json_text(&value)], "logs lus".to_owned()))
    }

    fn with_host<R>(
        &mut self,
        f: impl FnOnce(&mut ScriptHost) -> Result<R, String>,
    ) -> Result<R, String> {
        let mut host = self
            .engine
            .world
            .get_non_send_mut::<ScriptHost>()
            .ok_or("scripts désactivés : le moteur a été lancé sans dossier de scripts")?;
        f(&mut host)
    }

    fn write_script(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?.to_owned();
        let source = arg_str(args, "source")?.to_owned();
        let confirm = confirmed(args);
        let (path, elsewhere) = self.script_file(&rel)?;
        let unknown = se_script::KnownNames::of(&self.engine.world).unknown_in(&source);
        self.with_host(|host| {
            host.check(&rel, &source)
                .map_err(|e| format!("script non écrit : {e}"))
        })?;
        if path.exists() && !confirm {
            return Err(format!(
                "confirmation requise : « {rel} » existe déjà. Rappelez write_script avec \"confirm\": true pour l'écraser (annulable avec undo)"
            ));
        }
        self.execute(
            client,
            "write_script",
            Command::WriteFile {
                path: path.to_string_lossy().into_owned(),
                contents: Some(source.into_bytes()),
            },
        )?;
        let mut reply = self.with_host(|host| {
            if elsewhere {
                let summary = format!(
                    "script « {rel} » écrit : il tourne sur le serveur du jeu, qui le recharge aussitôt s'il est lancé (play_multiplayer)"
                );
                return Ok((vec![ToolContent::Text(summary.clone())], summary));
            }
            // Le serveur a pour dossier de scripts celui des ressources.
            let rel = path.strip_prefix(host.root()).map_or_else(
                |_| rel.clone(),
                |p| p.to_string_lossy().replace('\\', "/"),
            );
            let summary = match host.reload(&rel) {
                Ok(()) => format!("script « {rel} » écrit et chargé"),
                // Script d'une ressource arrêtée (ou d'un autre côté) : écrit, chargé plus tard.
                Err(ScriptError::Denied { reason, .. }) => {
                    format!("script « {rel} » écrit, pas encore chargé : {reason}")
                }
                Err(e) => return Err(e.to_string()),
            };
            Ok((vec![ToolContent::Text(summary.clone())], summary))
        })?;
        if !unknown.is_empty() {
            let lines: Vec<String> = unknown
                .iter()
                .map(|u| format!("ligne {} : {}", u.line, u.message))
                .collect();
            reply.0.push(ToolContent::Text(format!(
                "À corriger, ces noms n'existent pas :\n{}",
                lines.join("\n")
            )));
        }
        Ok(reply)
    }

    fn reload_script(&mut self, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?.to_owned();
        self.with_host(|host| {
            safe_path(host.folder_of(&rel), &rel, "luau")?;
            host.reload(&rel).map_err(|e| e.to_string())?;
            let summary = format!("script « {rel} » rechargé");
            Ok((vec![ToolContent::Text(summary.clone())], summary))
        })
    }

    fn push_assets(&mut self) -> Out {
        let server = self
            .asset_server
            .ok_or("serveur d'assets arrêté : lancez le moteur avec --serve-assets ADRESSE:PORT")?;
        let report = server.republish().map_err(|e| e.to_string())?;
        let c = &report.changes;
        let summary = if c.is_empty() {
            format!(
                "aucun changement : révision {} inchangée ({} fichiers)",
                report.revision, report.files
            )
        } else {
            format!(
                "révision {} publiée : {} ajouté(s), {} modifié(s), {} supprimé(s) ; clients notifiés",
                report.revision,
                c.added.len(),
                c.changed.len(),
                c.removed.len()
            )
        };
        let value = json!({
            "revision": report.revision,
            "files": report.files,
            "added": c.added,
            "changed": c.changed,
            "removed": c.removed,
            "url": server.url(),
        });
        Ok((
            vec![json_text(&value), ToolContent::Text(summary.clone())],
            summary,
        ))
    }

    /// Prête le gestionnaire de ressources et l'hôte de scripts le temps d'un appel.
    fn with_resources<R>(
        &mut self,
        f: impl FnOnce(&mut ResourceManager, &mut ScriptHost) -> Result<R, String>,
    ) -> Result<R, String> {
        let world = &mut self.engine.world;
        let mut manager = world.remove_non_send::<ResourceManager>().ok_or(
            "les ressources tournent sur le serveur du jeu, pas ici : play_multiplayer le lance et \
             il recharge leurs scripts dès que write_script les change (moteur seul : option \
             --resources DOSSIER)",
        )?;
        let Some(mut host) = world.remove_non_send::<ScriptHost>() else {
            world.insert_non_send(manager);
            return Err(
                "scripts désactivés : le moteur a été lancé sans dossier de scripts".into(),
            );
        };
        let result = f(&mut manager, &mut host);
        world.insert_non_send(host);
        world.insert_non_send(manager);
        result
    }

    /// Comme [`Self::with_resources`] ; sans serveur ici (éditeur), sur le dossier
    /// `resources/` du projet.
    fn with_resource_files<R>(
        &mut self,
        f: impl FnOnce(&mut ResourceManager) -> Result<R, String>,
    ) -> Result<R, String> {
        if self
            .engine
            .world
            .get_non_send::<ResourceManager>()
            .is_some()
        {
            return self.with_resources(|manager, _| f(manager));
        }
        let mut manager = ResourceManager::scan(self.assets_root.join("resources"), Side::Server)
            .map_err(|e| e.to_string())?;
        f(&mut manager)
    }

    fn list_resources(&mut self) -> Out {
        let none = self
            .engine
            .world
            .get_non_send::<ResourceManager>()
            .is_none()
            && !self.assets_root.join("resources").is_dir();
        if none {
            let value = json!({ "resources": [] });
            return Ok((vec![json_text(&value)], "aucune ressource".to_owned()));
        }
        self.with_resource_files(|manager| {
            manager.refresh().map_err(|e| e.to_string())?;
            let list = manager.list();
            let value = json!({
                "root": manager.root().display().to_string(),
                "side": manager.side(),
                "resources": list,
            });
            let summary = format!("{} ressource(s)", list.len());
            Ok((vec![json_text(&value)], summary))
        })
    }

    fn resource_action(&mut self, args: &Map<String, Value>, action: &str) -> Out {
        let name = arg_str(args, "name")?.to_owned();
        self.with_resources(|manager, host| {
            let report = match action {
                "start" => manager.start(&name, host).map(|r| (r, "démarrée")),
                "stop" => {
                    let stopped = manager.stop(&name, host).map_err(|e| e.to_string())?;
                    let summary = if stopped.is_empty() {
                        format!("ressource « {name} » déjà arrêtée")
                    } else {
                        format!("ressource(s) arrêtée(s) : {}", stopped.join(", "))
                    };
                    let value = json!({ "stopped": stopped });
                    return Ok((
                        vec![json_text(&value), ToolContent::Text(summary.clone())],
                        summary,
                    ));
                }
                _ => manager.restart(&name, host).map(|r| (r, "redémarrée")),
            };
            let (report, verb) = report.map_err(|e| e.to_string())?;
            let summary = report.summary(verb);
            let value = serde_json::to_value(&report).unwrap_or_default();
            Ok((
                vec![json_text(&value), ToolContent::Text(summary.clone())],
                summary,
            ))
        })
    }

    fn create_resource(&mut self, args: &Map<String, Value>) -> Out {
        let mut manifest = ResourceManifest::new(arg_str(args, "name")?);
        let list = |key: &str| -> Result<Vec<String>, String> {
            match args.get(key) {
                None | Some(Value::Null) => Ok(Vec::new()),
                Some(v) => serde_json::from_value(v.clone())
                    .map_err(|_| format!("argument « {key} » : liste de textes attendue")),
            }
        };
        if let Some(d) = args.get("description").and_then(Value::as_str) {
            d.clone_into(&mut manifest.description);
        }
        manifest.dependencies = list("dependencies")?;
        manifest.server_scripts = list("server_scripts")?;
        manifest.client_scripts = list("client_scripts")?;
        manifest.shared_scripts = list("shared_scripts")?;
        self.with_resource_files(|manager| {
            let dir = manager.create(&manifest).map_err(|e| e.to_string())?;
            let name = &manifest.name;
            let summary = format!(
                "ressource « {name} » créée dans « {} » (arrêtée). Écrivez ses scripts avec write_script (ex. « {name}/server/main.luau »), puis restart_resource",
                dir.display()
            );
            Ok((vec![ToolContent::Text(summary.clone())], summary))
        })
    }

    /// Exécute l'outil `tool` pour `client`.
    fn call(&mut self, client: &str, tool: &str, args: &Map<String, Value>) -> Out {
        match tool {
            "create_entity" => self.create_entity(client, args),
            "attach_entity" => self.attach_entity(client, args),
            "detach_entity" => self.detach_entity(client, args),
            "get_hierarchy" => self.get_hierarchy(args),
            "delete_entity" => self.delete_entity(client, args),
            "set_component" => self.set_component(client, args),
            "get_component" => self.get_component(args),
            "query_entities" => self.query_entities(args),
            "load_scene" => self.load_scene(client, args),
            "save_scene" => self.save_scene(args),
            "undo" => self.undo_redo(client, false),
            "redo" => self.undo_redo(client, true),
            "run" => {
                if let Some(v) = args.get("speed").filter(|v| !v.is_null()) {
                    let speed = v
                        .as_f64()
                        .ok_or_else(|| format!("« speed » : nombre attendu, reçu {v}"))?;
                    #[allow(clippy::cast_possible_truncation)]
                    se_core::GameSpeed::set(&mut self.engine.world, speed as f32)?;
                }
                self.run.paused = false;
                Ok((
                    vec![ToolContent::Text("simulation lancée".into())],
                    "lancé".into(),
                ))
            }
            "pause" => {
                self.run.paused = true;
                let s = format!("simulation en pause au tick {}", self.engine.tick_count());
                Ok((vec![ToolContent::Text(s.clone())], s))
            }
            "step" => self.step(args),
            "screenshot" => self.screenshot(args),
            "get_logs" => self.get_logs(args),
            "get_tick_profile" => self.get_tick_profile(args),
            "sim_lod_config" => self.sim_lod_config(args),
            "get_memory_report" => self.get_memory_report(args),
            "script_budget" => self.script_budget(),
            "write_script" => self.write_script(client, args),
            "reload_script" => self.reload_script(args),
            "list_resources" => self.list_resources(),
            "create_resource" => self.create_resource(args),
            "start_resource" => self.resource_action(args, "start"),
            "stop_resource" => self.resource_action(args, "stop"),
            "restart_resource" => self.resource_action(args, "restart"),
            "push_assets" => self.push_assets(),
            "inspect_model" => {
                let rel = arg_str(args, "path")?;
                let path = safe_path(self.assets_root, rel, "glb")?;
                let info = crate::model_info::inspect_glb(&path, rel)?;
                let summary = format!("modèle « {rel} » inspecté");
                Ok((vec![json_text(&info)], summary))
            }
            "model_relief" => self.model_relief(client, args),
            "build_game" => crate::build::start(&mut self.engine.world, self.assets_root, args),
            "build_status" => crate::build::status(&mut self.engine.world),
            other if let Some(change) = file_change(self.assets_root, other, args) => {
                self.write_change(client, other, change?)
            }
            other if let Some(out) = self.call_pixel(client, other, args) => out,
            other if let Some(out) = self.call_ui(client, other, args) => out,
            other if let Some(out) = self.call_ui_world(client, other, args) => out,
            other if let Some(out) = self.call_access(client, other, args) => out,
            other if let Some(out) = self.call_render(client, other, args) => out,
            other if let Some(out) = crate::crowd::call(self, client, other, args) => out,
            other if let Some(out) = crate::evacuation::call(self, client, other, args) => out,
            other if let Some(out) = crate::pantin::call(self, client, other, args) => out,
            other if let Some(out) = crate::tree::call(self, client, other, args) => out,
            other if let Some(out) = self.call_character(client, other, args) => out,
            other if let Some(out) = self.call_anim(client, other, args) => out,
            other if let Some(out) = self.call_body(client, other, args) => out,
            other if let Some(out) = self.call_gait(client, other, args) => out,
            other if let Some(out) = self.call_flesh(client, other, args) => out,
            other if let Some(out) = self.call_twod(client, other, args) => out,
            other if let Some(out) = self.call_code(other, args) => out,
            other if let Some(out) = self.call_debugger(other, args) => out,
            other if let Some(out) = self.call_script_events(other, args) => out,
            other if let Some(out) = self.call_physics(other, args) => out,
            other if let Some(out) = self.call_joints(client, other, args) => out,
            other if let Some(out) = self.call_audio(client, other, args) => out,
            other if let Some(out) = self.call_mixer(client, other, args) => out,
            other if let Some(out) = self.call_audio_space(other, args) => out,
            other if let Some(out) = self.call_horn(client, other, args) => out,
            other if let Some(out) = self.call_sound_reference(other, args) => out,
            other if let Some(out) = crate::generation::call(self.assets_root, other, args) => out,
            other if let Some(out) = self.call_photo(client, other, args) => out,
            other if let Some(out) = crate::gamegen::call(self.assets_root, other, args) => out,
            other if let Some(out) = self.call_world(client, other, args) => out,
            other if let Some(out) = self.call_terrain(client, other, args) => out,
            other if let Some(out) = self.call_river(client, other, args) => out,
            other if let Some(out) = self.call_rock(client, other, args) => out,
            other if let Some(out) = self.call_vehicle(client, other, args) => out,
            other if let Some(out) = self.call_race(client, other, args) => out,
            other if let Some(out) = self.call_trail(client, other, args) => out,
            other if let Some(out) = self.call_editing(client, other, args) => out,
            other if let Some(out) = self.call_gameplay(client, other, args) => out,
            other if let Some(out) = self.call_play(client, other, args) => out,
            other
                if let Some(out) =
                    crate::deploy::call(&mut self.engine.world, self.assets_root, other, args) =>
            {
                out
            }
            other
                if let Some(out) = crate::fidelity::call(
                    &mut self.engine.world,
                    self.assets_root,
                    other,
                    args,
                ) =>
            {
                out
            }
            other if let Some(out) = self.call_cine(client, other, args) => out,
            other if let Some(out) = self.call_building(client, other, args) => out,
            other if let Some(out) = self.call_reliability(client, other, args) => out,
            other if let Some(out) = self.call_assetpipe(client, other, args) => out,
            other if let Some(out) = self.call_prefab(client, other, args) => out,
            other if let Some(out) = self.call_asset_links(client, other, args) => out,
            other if let Some(out) = self.call_upgrade(client, other, args) => out,
            other if let Some(out) = self.call_flow(client, other, args) => out,
            other if let Some(out) = self.call_proc(client, other, args) => out,
            other if let Some(out) = self.call_figure(client, other, args) => out,
            other if let Some(out) = self.call_face(client, other, args) => out,
            other if let Some(out) = self.call_mirror(client, other, args) => out,
            other if let Some(out) = self.call_populate(client, other, args) => out,
            other if let Some(out) = self.call_senses(client, other, args) => out,
            other if let Some(out) = self.call_environment(client, other, args) => out,
            other if let Some(out) = self.call_brain(client, other, args) => out,
            other if let Some(out) = self.call_brain_live(other, args) => out,
            other if let Some(out) = self.call_brain_train(client, other, args) => out,
            other if let Some(out) = self.call_talk(client, other, args) => out,
            other if let Some(out) = self.call_materials(client, other, args) => out,
            other if let Some(out) = self.call_patine(client, other, args) => out,
            other if let Some(out) = self.call_matter(client, other, args) => out,
            other if let Some(out) = self.call_fire(client, other, args) => out,
            other if let Some(out) = self.call_living_sky(client, other, args) => out,
            other if let Some(out) = self.call_rain(client, other, args) => out,
            "tyre_bench" => self.tyre_bench(args),
            other if let Some(out) = self.call_heavens(client, other, args) => out,
            other if let Some(out) = self.call_liquid(client, other, args) => out,
            other if let Some(out) = self.call_loose(client, other, args) => out,
            other if let Some(out) = self.call_gas(client, other, args) => out,
            other if let Some(out) = self.call_heat(client, other, args) => out,
            other if let Some(out) = self.call_wear(client, other, args) => out,
            other if let Some(out) = self.call_electric(client, other, args) => out,
            other if let Some(out) = self.call_hands(client, other, args) => out,
            other if let Some(out) = self.call_gestures(client, other, args) => out,
            other if let Some(out) = self.call_ropes(client, other, args) => out,
            other if let Some(out) = self.call_creatures(client, other, args) => out,
            other if let Some(out) = self.call_machines(client, other, args) => out,
            other if let Some(out) = self.call_destruction(client, other, args) => out,
            other if let Some(out) = self.call_lab(client, other, args) => out,
            other if let Some(out) = self.call_detail(client, other, args) => out,
            other if let Some(out) = self.call_blackbox(other, args) => out,
            other if let Some(out) = self.call_structure(client, other, args) => out,
            other if let Some(out) = self.call_wind(client, other, args) => out,
            other if let Some(out) = self.call_clothes(client, other, args) => out,
            other if let Some(out) = self.call_space(client, other, args) => out,
            other if let Some(out) = self.call_lights(client, other, args) => out,
            other if let Some(out) = self.call_quality(client, other, args) => out,
            other if let Some(out) = self.call_auto_tune(other, args) => out,
            other if let Some(out) = self.call_community(client, other, args) => out,
            other if let Some(out) = self.call_debug(client, other, args) => out,
            other if let Some(out) = self.call_inputs(client, other, args) => out,
            other if let Some(out) = self.call_creator(client, other, args) => out,
            other if let Some(out) = self.call_publish(other, args) => out,
            other if let Some(out) = self.call_mobile(client, other, args) => out,
            other if let Some(out) = self.call_loading(other, args) => out,
            other
                if let Some(out) =
                    crate::locale::call(&mut self.engine.world, self.assets_root, other, args) =>
            {
                out
            }
            other
                if let Some(out) = crate::platform::call(
                    &mut self.engine.world,
                    self.assets_root,
                    other,
                    args,
                ) =>
            {
                out
            }
            other if let Some(out) = crate::mods::call(self.assets_root, other, args) => out,
            other if let Some(out) = crate::mod_tools::call(self.assets_root, other, args) => out,
            other => crate::game_data::call(self.assets_root, other, args).unwrap_or_else(|| {
                Err(crate::catalog::unknown_tool(
                    crate::all_tools(&self.engine.world),
                    other,
                ))
            }),
        }
    }
}

fn logged_params(args: &Map<String, Value>) -> Value {
    let mut params = args.clone();
    if let Some(token) = params.get_mut("token") {
        // Le journal est lisible et partageable : aucun secret n'y entre.
        *token = Value::String("(secret)".to_owned());
    }
    if let Some(Value::String(source)) = params.get_mut("source")
        && source.len() > 200
    {
        let cut: String = source.chars().take(200).collect();
        *source = format!("{cut}… ({} caractères)", source.chars().count());
    }
    Value::Object(params)
}

/// Met dans le projet les fichiers fournis avec le moteur dont un outil a besoin : un projet neuf
/// n'a pas les personnages ni les modèles de foule.
pub(crate) fn bring(assets: &Path, rel: &str) -> Result<(), String> {
    se_starter::bring_engine_asset(assets, rel)
        .map(|_| ())
        .map_err(|e| format!("copie de « {rel} » dans le projet impossible : {e}"))
}

/// Exécute une requête MCP, la note dans le journal IA et envoie la réponse.
pub fn handle_request(ctx: &mut ToolContext<'_>, request: McpRequest) {
    let McpRequest {
        client,
        tool,
        mut args,
        reply,
    } = request;
    let understood = crate::wording::understand(&mut ctx.engine.world, &tool, &mut args);
    let app = ctx.engine.world.get_resource::<crate::AppTools>();
    let ignored = crate::bounds::schema_of(&tool)
        .or_else(|| app?.0.iter().find(|d| d.name == tool).map(|d| &d.schema))
        .and_then(|schema| crate::bounds::unknown_args(&tool, schema, &args));
    let result: ToolReply = match understood
        .and_then(|()| crate::bounds::check_tool(&tool, &args))
        .and_then(|()| ctx.call(&client, &tool, &args))
    {
        Ok((mut content, summary)) => {
            crate::blackbox::note_tool(&ctx.engine.world, &tool, &summary);
            ctx.log
                .push(&client, &tool, logged_params(&args), Ok(summary));
            content.extend(ignored.map(ToolContent::Text));
            Ok(content)
        }
        Err(message) => {
            let mut message = crate::components::with_example(message);
            if let Some(ignored) = ignored {
                message = format!("{message}. {ignored}");
            }
            ctx.log
                .push(&client, &tool, logged_params(&args), Err(message.clone()));
            Err(message)
        }
    };
    // Le client a pu abandonner l'appel (délai dépassé) : rien à faire.
    let _ = reply.send(result);
}
