//! Outils MCP du streaming de monde (phase 27) : `world_partition`, `world_open_map`,
//! `world_status`, `world_set_source`, `world_add_interior`, `world_create_instance`,
//! `world_list_maps`.
//!
//! Le streamer ([`WorldStreamer`]) est une ressource du monde, créée au premier besoin avec
//! le système [`stream_world`] ajouté au pas fixe : `step` / `run` font avancer le streaming.
//! Ce qui modifie le projet ou le monde passe par `Command` (annulable) :
//! - fichiers (`.seworld`, tuiles, intérieurs) : `Command::WriteFile` en lot ;
//! - sources : entités `StreamingSource` + `Transform3d` (+ `MapId` / `InstanceId`) ;
//! - instances : entités poignées `WorldInstance` (supprimer l'entité détruit l'instance).
//!
//! Après une annulation de fichier, les `.seworld` ouverts sont relus au prochain appel d'un
//! outil `world_*`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use bevy_ecs::world::{Mut, World};
use se_command::{Command, EntityId, entity_by_id, id_of};
use se_core::SceneFile;
use se_ecs::Name;
use se_world::{
    InstanceId, InstanceTemplate, InteriorDef, PartitionOptions, StreamingConfig, StreamingSource,
    WORLD_EXTENSION, WorldFile, WorldStreamer, parse_tile_scene, partition_scene,
    register_world_components, render_preview, stream_world,
};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, arg_str, confirmed, json_text, safe_path};
use crate::tools::{ToolDef, object};
use crate::{Permission, ToolContent, ToolContext, ToolHints};

/// Définitions des outils du streaming de monde.
#[must_use]
pub fn world_tool_defs() -> Vec<ToolDef> {
    use Permission::{Read, Scenes};
    vec![
        ToolDef {
            name: "world_partition",
            description: "Découpe une grande scène (.sescene) en carte streamée : écrit `<out_dir>/<name>.seworld` (JSON versionné : grille, intérieurs, modèles d'instance) et un fichier .sescene par tuile non vide (tiles/x_z.sescene), plus global.sescene pour les entités sans position. Chaque entité reçoit un WorldId stable. `tile_size` en m (défaut 128), `map_id` ≥ 1 (défaut 1), `out_dir` relatif aux assets (défaut worlds/<name>). Écraser des fichiers existants demande `confirm: true`. Annulable (undo supprime / restaure les fichiers). `open` (défaut true) ouvre la carte dans le streamer.",
            schema: object(
                json!({
                    "scene": { "type": "string", "description": "Scène source .sescene relative aux assets" },
                    "name": { "type": "string", "description": "Nom de la carte (lettres, chiffres, _ ou -)" },
                    "tile_size": { "type": "number", "minimum": 1 },
                    "map_id": { "type": "integer", "minimum": 1 },
                    "first_id": { "type": "integer", "minimum": 1, "description": "Premier WorldId (défaut : après les cartes ouvertes)" },
                    "out_dir": { "type": "string" },
                    "open": { "type": "boolean" },
                    "confirm": { "type": "boolean" }
                }),
                &["scene", "name"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "world_open_map",
            description: "Ouvre une carte streamée (.seworld relatif aux assets) dans le streamer de monde : ses tuiles se chargeront en arrière-plan autour des sources (world_set_source). Plusieurs cartes peuvent être ouvertes (MapId différents) ; la première est la carte par défaut. Rouvrir une carte déjà ouverte la relit.",
            schema: object(json!({ "path": { "type": "string" } }), &["path"]),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "world_status",
            description: "État du streaming : cartes, espaces (carte + instance) avec tuiles chargées / en lecture / en création / en déchargement, intérieurs chargés, sources (position, vitesse), entités chargées et plafond, coût du fil principal (dernière image, p99, max en ms), « trous » (images où la tuile sous une source manquait), erreurs. `settle_secs` charge d'abord sans limite de temps (≤ 30 s) jusqu'à ce que tout soit prêt. `preview: true` ajoute une image PNG vue de dessus de la carte `map` (instance `instance`) : vert = chargée, jaune = en lecture, orange = en création, rouge = en déchargement, gris = déchargée, cercles = sources, trait = trajectoire.",
            schema: object(
                json!({
                    "map": { "type": "string", "description": "Nom ou ID de carte (défaut : carte par défaut)" },
                    "instance": { "type": "integer", "minimum": 0 },
                    "preview": { "type": "boolean" },
                    "preview_size": { "type": "integer", "minimum": 64, "maximum": 2048 },
                    "settle_secs": { "type": "number", "minimum": 0, "maximum": 30 }
                }),
                &[],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "world_set_source",
            description: "Place (ou crée) une source de streaming nommée — joueur, caméra, test de l'IA — : les tuiles autour d'elle sont chargées, celles devant elle préchargées selon sa vitesse. C'est une entité {Name, StreamingSource, Transform3d, MapId, InstanceId} : la déplacer avec set_component marche aussi. `position` [x, z] ou [x, y, z] (m), `map` nom ou ID (défaut : carte par défaut), `instance` (0 = monde ouvert, voir world_create_instance), `radius_scale` (1 = rayon normal, 1.5 pour un véhicule). `remove: true` supprime la source. Annulable.",
            schema: object(
                json!({
                    "name": { "type": "string" },
                    "position": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 3 },
                    "map": { "type": "string" },
                    "instance": { "type": "integer", "minimum": 0 },
                    "radius_scale": { "type": "number", "exclusiveMinimum": 0 },
                    "remove": { "type": "boolean" }
                }),
                &["name"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "world_add_interior",
            description: "Ajoute à une carte un intérieur (maison, magasin) lié à une porte : copie la scène `scene` (.sescene relative aux assets, coordonnées de l'intérieur) dans interiors/<name>.sescene à côté du .seworld et le déclare dans le .seworld. L'intérieur est préchargé en arrière-plan quand une source s'approche à moins de `preload_radius` m (défaut 40) de `door` [x, z], puis activé sans chargement à l'entrée. `spawn` [x, y, z] = point d'arrivée dedans. Remplacer un intérieur du même nom demande `confirm: true`. Annulable.",
            schema: object(
                json!({
                    "map": { "type": "string" },
                    "name": { "type": "string" },
                    "scene": { "type": "string" },
                    "door": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 },
                    "spawn": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                    "preload_radius": { "type": "number", "minimum": 1 },
                    "confirm": { "type": "boolean" }
                }),
                &["name", "scene", "door"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "world_create_instance",
            description: "Crée une instance (copie isolée : donjon, appartement) du modèle `template` déclaré par la carte `map` (instance_templates du .seworld). Ses entités ont des IDs neufs et un état séparé des autres copies. Crée une entité poignée {Name, WorldInstance} : la supprimer (ou undo) détruit l'instance. Renvoie l'InstanceId ; y envoyer une source avec world_set_source {instance}. Si le modèle n'est pas encore déclaré, `template_world` (.seworld relatif aux assets, ex. créé par world_partition avec open: false) et `entrance` [x, z] le déclarent dans le .seworld de la carte (même annulation). Annulable.",
            schema: object(
                json!({
                    "template": { "type": "string" },
                    "map": { "type": "string" },
                    "name": { "type": "string", "description": "Nom de la poignée (défaut instance_<modèle>)" },
                    "template_world": { "type": "string" },
                    "entrance": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 }
                }),
                &["template"],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "world_list_maps",
            description: "Liste les cartes ouvertes sur ce serveur (ID, nom, fichier, taille en m, côté de tuile, tuiles, entités, intérieurs, modèles d'instance, instances ouvertes) et les fichiers .seworld trouvés dans les assets (dossier worlds/).",
            schema: object(json!({}), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
    ]
}

fn f32_array<const N: usize>(
    args: &Map<String, Value>,
    name: &str,
) -> Result<Option<[f32; N]>, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => serde_json::from_value::<Vec<f32>>(v.clone())
            .ok()
            .and_then(|a| <[f32; N]>::try_from(a).ok())
            .map(Some)
            .ok_or_else(|| format!("argument « {name} » : tableau de {N} nombres attendu")),
    }
}

fn u32_arg(args: &Map<String, Value>, name: &str) -> Result<Option<u32>, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .map(Some)
            .ok_or_else(|| format!("argument « {name} » : entier ≥ 0 attendu")),
    }
}

/// Résout une carte par nom ou ID ; absente = carte par défaut.
fn resolve_map(streamer: &WorldStreamer, args: &Map<String, Value>) -> Result<u32, String> {
    match args.get("map") {
        None | Some(Value::Null) => streamer.default_map().ok_or_else(|| {
            "aucune carte ouverte : ouvrir une carte avec world_open_map ou world_partition"
                .to_owned()
        }),
        Some(Value::Number(n)) => streamer.map_id(&n.to_string()).map_err(|e| e.to_string()),
        Some(Value::String(s)) => streamer.map_id(s).map_err(|e| e.to_string()),
        Some(_) => Err("argument « map » : nom ou ID de carte attendu".to_owned()),
    }
}

/// Crée le streamer s'il manque (composants du monde enregistrés, système au pas fixe).
fn ensure_streamer(ctx: &mut ToolContext<'_>) -> Result<(), String> {
    if ctx.engine.world.contains_resource::<WorldStreamer>() {
        return Ok(());
    }
    register_world_components(&mut ctx.engine.registry).map_err(|e| e.to_string())?;
    let streamer = WorldStreamer::new(&ctx.engine.registry, StreamingConfig::default());
    ctx.engine.world.insert_resource(streamer);
    ctx.engine.add_fixed_systems(stream_world);
    Ok(())
}

/// Relit les `.seworld` ouverts (après une annulation qui les a modifiés).
fn refresh_maps(world: &mut World) {
    if let Some(mut streamer) = world.get_resource_mut::<WorldStreamer>() {
        let ids: Vec<u32> = streamer.status().maps.iter().map(|m| m.id).collect();
        for id in ids {
            let _ = streamer.reload_map_file(id);
        }
    }
}

fn with_streamer<R>(
    world: &mut World,
    f: impl FnOnce(&mut World, &mut WorldStreamer) -> Result<R, String>,
) -> Result<R, String> {
    if !world.contains_resource::<WorldStreamer>() {
        return Err(
            "streaming de monde inactif : ouvrir une carte avec world_open_map ou world_partition"
                .to_owned(),
        );
    }
    world.resource_scope(|world, mut streamer: Mut<WorldStreamer>| f(world, &mut streamer))
}

/// Chemin de `to` relatif au dossier `from` (avec « .. » si besoin), séparateurs « / ».
fn relative_path(from: &Path, to: &Path) -> String {
    let from: Vec<_> = from.components().collect();
    let to_parts: Vec<_> = to.components().collect();
    let common = from
        .iter()
        .zip(&to_parts)
        .take_while(|(a, b)| a == b)
        .count();
    let mut parts: Vec<String> = vec!["..".to_owned(); from.len() - common];
    parts.extend(
        to_parts[common..]
            .iter()
            .map(|c| c.as_os_str().to_string_lossy().into_owned()),
    );
    parts.join("/")
}

fn rel_display(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// Fichiers `.seworld` sous `assets/worlds/` (2 niveaux).
fn world_files(root: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut stack = vec![(root.join("worlds"), 0)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() && depth < 2 {
                stack.push((path, depth + 1));
            } else if path.extension().is_some_and(|e| e == WORLD_EXTENSION) {
                found.push(rel_display(root, &path));
            }
        }
    }
    found.sort();
    found
}

impl ToolContext<'_> {
    pub(crate) fn call_world(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        if !tool.starts_with("world_") {
            return None;
        }
        refresh_maps(&mut self.engine.world);
        Some(match tool {
            "world_partition" => self.world_partition(client, args),
            "world_open_map" => self.world_open_map(args),
            "world_status" => self.world_status(args),
            "world_set_source" => self.world_set_source(client, args),
            "world_add_interior" => self.world_add_interior(client, args),
            "world_create_instance" => self.world_create_instance(client, args),
            "world_list_maps" => self.world_list_maps(),
            _ => return None,
        })
    }

    fn open_map_path(&mut self, path: &Path) -> Result<u32, String> {
        ensure_streamer(self)?;
        with_streamer(&mut self.engine.world, |world, streamer| {
            streamer.open_map(world, path).map_err(|e| e.to_string())
        })
    }

    fn world_partition(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let scene_rel = arg_str(args, "scene")?;
        let scene_path = safe_path(self.assets_root, scene_rel, "sescene")?;
        let text = std::fs::read_to_string(&scene_path)
            .map_err(|e| format!("impossible de lire la scène « {scene_rel} » : {e}"))?;
        let scene =
            SceneFile::from_json(&text, &format!("« {scene_rel} »")).map_err(|e| e.to_string())?;
        let name = arg_str(args, "name")?.to_owned();
        let defaults = PartitionOptions::default();
        // Plage de WorldId libre : après celles des cartes ouvertes (plusieurs cartes par
        // serveur sans chevauchement).
        let first_id = match args.get("first_id").and_then(Value::as_u64) {
            Some(id) => id.max(1),
            None => self
                .engine
                .world
                .get_resource::<WorldStreamer>()
                .and_then(|s| {
                    s.status()
                        .maps
                        .iter()
                        .filter_map(|m| s.map_file(m.id).map(|f| f.id_range[1]))
                        .max()
                })
                .map_or(defaults.first_id, |last| (last / 1_000_000 + 1) * 1_000_000),
        };
        #[allow(clippy::cast_possible_truncation)]
        let options = PartitionOptions {
            tile_size: args
                .get("tile_size")
                .and_then(Value::as_f64)
                .map_or(defaults.tile_size, |v| v as f32),
            map_id: u32_arg(args, "map_id")?.unwrap_or(defaults.map_id),
            name: name.clone(),
            first_id,
        };
        let partition = partition_scene(&scene, &options).map_err(|e| e.to_string())?;
        let out_rel = args
            .get("out_dir")
            .and_then(Value::as_str)
            .map_or_else(|| format!("worlds/{name}"), str::to_owned);
        // Valide le dossier (relatif, sans « .. ») via le chemin du .seworld.
        let world_rel = format!("{out_rel}/{}", partition.world_file_name());
        let world_path = safe_path(self.assets_root, &world_rel, WORLD_EXTENSION)?;
        let out_dir = world_path
            .parent()
            .map_or_else(|| self.assets_root.to_path_buf(), Path::to_path_buf);
        let existing: Vec<&str> = partition
            .files
            .iter()
            .filter(|(rel, _)| out_dir.join(rel).exists())
            .map(|(rel, _)| rel.as_str())
            .collect();
        if !existing.is_empty() && !confirmed(args) {
            return Err(format!(
                "{} fichier(s) existent déjà dans « {out_rel} » (ex. « {} ») : relancer avec confirm: true pour les écraser",
                existing.len(),
                existing[0]
            ));
        }
        let commands = partition
            .files
            .iter()
            .map(|(rel, text)| Command::WriteFile {
                path: out_dir.join(rel).to_string_lossy().into_owned(),
                contents: Some(text.clone().into_bytes()),
            })
            .collect();
        self.execute(
            client,
            "world_partition",
            Command::Batch {
                label: format!("découpage de « {scene_rel} » en carte « {name} »"),
                commands,
            },
        )?;
        let map = if args.get("open").and_then(Value::as_bool) != Some(false) {
            Some(self.open_map_path(&world_path)?)
        } else {
            None
        };
        let file = &partition.world;
        let entities: u64 = file.tiles.iter().map(|t| u64::from(t.entities)).sum();
        let value = json!({
            "world": world_rel,
            "map_id": file.id,
            "opened_as": map,
            "tile_size": file.tile_size,
            "size_m": file.size_m().to_array(),
            "tiles": file.tiles.len(),
            "streamed_entities": entities,
            "global_entities": partition.global_entities,
            "files_written": partition.files.len(),
            "id_range": file.id_range,
        });
        let summary = format!(
            "carte « {name} » : {} tuiles de {} m, {entities} entités streamées, {} globales, écrite dans « {out_rel} »{}",
            file.tiles.len(),
            file.tile_size,
            partition.global_entities,
            if map.is_some() { " et ouverte" } else { "" }
        );
        Ok((
            vec![json_text(&value), ToolContent::Text(summary.clone())],
            summary,
        ))
    }

    fn world_open_map(&mut self, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?;
        let path = safe_path(self.assets_root, rel, WORLD_EXTENSION)?;
        if !path.exists() {
            let known = world_files(self.assets_root);
            return Err(format!(
                "carte « {rel} » introuvable ; cartes dans worlds/ : {}",
                if known.is_empty() {
                    "aucune (créer avec world_partition)".to_owned()
                } else {
                    known.join(", ")
                }
            ));
        }
        let id = self.open_map_path(&path)?;
        let summary = format!("carte « {rel} » ouverte (MapId {id})");
        Ok((
            vec![
                json_text(&json!({ "map_id": id, "path": rel })),
                ToolContent::Text(summary.clone()),
            ],
            summary,
        ))
    }

    fn world_status(&mut self, args: &Map<String, Value>) -> Out {
        let settle = args
            .get("settle_secs")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let preview = args.get("preview").and_then(Value::as_bool) == Some(true);
        let size = u32_arg(args, "preview_size")?
            .unwrap_or(768)
            .clamp(64, 2048);
        let instance = u32_arg(args, "instance")?.unwrap_or(0);
        with_streamer(&mut self.engine.world, |world, streamer| {
            let settled = if settle > 0.0 {
                Some(streamer.flush(world, Duration::from_secs_f64(settle.min(30.0))))
            } else {
                None
            };
            let status = streamer.status();
            let mut value = serde_json::to_value(&status).unwrap_or_default();
            if let (Some(s), Some(obj)) = (settled, value.as_object_mut()) {
                obj.insert("settled".to_owned(), json!(s));
            }
            let loaded: usize = status.spaces.iter().map(|s| s.tiles_loaded).sum();
            let summary = format!(
                "{} carte(s), {} source(s), {loaded} tuile(s) chargée(s), {} entités chargées (plafond {}), image max {:.2} ms, p99 {:.2} ms, {} trou(s), {} erreur(s)",
                status.maps.len(),
                status.sources.len(),
                status.entities_loaded,
                status.max_loaded_entities,
                status.max_frame_ms,
                status.p99_frame_ms,
                status.holes,
                status.errors.len()
            );
            let mut content = vec![json_text(&value), ToolContent::Text(summary.clone())];
            if preview {
                let map = resolve_map(streamer, args)?;
                let png =
                    render_preview(streamer, map, instance, size).map_err(|e| e.to_string())?;
                content.push(ToolContent::Png(png));
            }
            Ok((content, summary))
        })
    }

    fn find_named(&mut self, name: &str, source_only: bool) -> Option<EntityId> {
        let world = &mut self.engine.world;
        let mut query =
            world.query::<(bevy_ecs::entity::Entity, &Name, Option<&StreamingSource>)>();
        let entity = query
            .iter(world)
            .find(|(_, n, s)| n.0 == name && (!source_only || s.is_some()))
            .map(|(e, ..)| e)?;
        id_of(world, entity)
    }

    fn world_set_source(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let name = arg_str(args, "name")?.trim().to_owned();
        if name.is_empty() {
            return Err(
                "argument « name » vide : donner un nom de source (ex. « camera_ia »)".to_owned(),
            );
        }
        let existing = self.find_named(&name, true);
        if args.get("remove").and_then(Value::as_bool) == Some(true) {
            let Some(id) = existing else {
                return Err(format!(
                    "source « {name} » introuvable ; sources : {}",
                    self.source_names()
                ));
            };
            self.execute(client, "world_set_source", Command::DeleteEntity { id })?;
            let summary = format!("source « {name} » (entité {}) supprimée", id.0);
            return Ok((vec![ToolContent::Text(summary.clone())], summary));
        }
        ensure_streamer(self)?;
        let position = match args.get("position") {
            None | Some(Value::Null) => None,
            Some(v) => {
                let a: Vec<f32> = serde_json::from_value(v.clone()).map_err(|_| {
                    "argument « position » : [x, z] ou [x, y, z] attendu".to_owned()
                })?;
                match a.as_slice() {
                    [x, z] => Some([*x, 0.0, *z]),
                    [x, y, z] => Some([*x, *y, *z]),
                    _ => {
                        return Err(
                            "argument « position » : [x, z] ou [x, y, z] attendu".to_owned()
                        );
                    }
                }
            }
        };
        let map = with_streamer(&mut self.engine.world, |_, s| resolve_map(s, args))?;
        let instance = u32_arg(args, "instance")?;
        if let Some(i) = instance.filter(|i| *i != 0) {
            let known = with_streamer(&mut self.engine.world, |_, s| Ok(s.instances()))?;
            if !known.iter().any(|(id, ..)| *id == i) {
                return Err(format!(
                    "instance {i} introuvable ; instances ouvertes : {}",
                    if known.is_empty() {
                        "aucune (world_create_instance)".to_owned()
                    } else {
                        known
                            .iter()
                            .map(|(id, _, t)| format!("{id} ({t})"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    }
                ));
            }
        }
        let radius = args.get("radius_scale").and_then(Value::as_f64);
        let transform = |p: [f32; 3]| json!({ "translation": p, "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0] });
        let (command, verb) = if let Some(id) = existing {
            let mut commands = Vec::new();
            if let Some(p) = position {
                commands.push(Command::SetComponent {
                    id,
                    name: "Transform3d".into(),
                    value: transform(p),
                });
            }
            commands.push(Command::SetComponent {
                id,
                name: "MapId".into(),
                value: json!(map),
            });
            if let Some(i) = instance {
                commands.push(Command::SetComponent {
                    id,
                    name: "InstanceId".into(),
                    value: json!(i),
                });
            }
            if let Some(r) = radius {
                commands.push(Command::SetComponent {
                    id,
                    name: "StreamingSource".into(),
                    value: json!({ "radius_scale": r }),
                });
            }
            (
                Command::Batch {
                    label: format!("source « {name} » déplacée"),
                    commands,
                },
                "déplacée",
            )
        } else {
            let p = position.ok_or_else(|| {
                format!("source « {name} » nouvelle : argument « position » [x, z] requis")
            })?;
            let mut components = se_ecs::SerializedComponents::new();
            components.insert("Name".into(), json!(name));
            components.insert(
                "StreamingSource".into(),
                json!({ "radius_scale": radius.unwrap_or(1.0) }),
            );
            components.insert("Transform3d".into(), transform(p));
            components.insert("MapId".into(), json!(map));
            if let Some(i) = instance {
                components.insert("InstanceId".into(), json!(i));
            }
            (
                Command::CreateEntity {
                    id: None,
                    components,
                    scene_order: None,
                },
                "créée",
            )
        };
        let out = self.execute(client, "world_set_source", command)?;
        let id = existing
            .map(|i| i.0)
            .or_else(|| out.get("id").and_then(Value::as_u64));
        let summary = format!(
            "source « {name} » {verb} (entité {}) sur la carte {map}{}",
            id.unwrap_or(0),
            instance
                .filter(|i| *i != 0)
                .map_or_else(String::new, |i| format!(", instance {i}"))
        );
        Ok((
            vec![
                json_text(
                    &json!({ "entity": id, "map": map, "instance": instance.unwrap_or(0), "position": position }),
                ),
                ToolContent::Text(summary.clone()),
            ],
            summary,
        ))
    }

    fn source_names(&mut self) -> String {
        let world = &mut self.engine.world;
        let mut query = world.query::<(&Name, &StreamingSource)>();
        let names: Vec<String> = query.iter(world).map(|(n, _)| n.0.clone()).collect();
        if names.is_empty() {
            "aucune".to_owned()
        } else {
            names.join(", ")
        }
    }

    fn world_add_interior(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let name = arg_str(args, "name")?.trim().to_owned();
        let valid = !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '-');
        if !valid {
            return Err(format!(
                "nom d'intérieur « {name} » refusé : lettres, chiffres, « _ » ou « - »"
            ));
        }
        let scene_rel = arg_str(args, "scene")?;
        let scene_path = safe_path(self.assets_root, scene_rel, "sescene")?;
        let scene_text = std::fs::read_to_string(&scene_path)
            .map_err(|e| format!("impossible de lire la scène « {scene_rel} » : {e}"))?;
        let scene = parse_tile_scene(&scene_text, scene_rel).map_err(|e| e.to_string())?;
        let door = f32_array::<2>(args, "door")?.ok_or("argument « door » [x, z] manquant")?;
        let spawn = f32_array::<3>(args, "spawn")?.unwrap_or([0.0; 3]);
        #[allow(clippy::cast_possible_truncation)]
        let preload = args
            .get("preload_radius")
            .and_then(Value::as_f64)
            .map_or(40.0, |v| v as f32);
        let (map, world_path): (u32, PathBuf) = with_streamer(&mut self.engine.world, |_, s| {
            let map = resolve_map(s, args)?;
            let path = s
                .map_path(map)
                .ok_or_else(|| format!("fichier de la carte {map} inconnu"))?;
            Ok((map, path.to_path_buf()))
        })?;
        let mut file = WorldFile::load(&world_path).map_err(|e| e.to_string())?;
        let replaced = file.interiors.iter().position(|i| i.name == name);
        if replaced.is_some() && !confirmed(args) {
            return Err(format!(
                "l'intérieur « {name} » existe déjà sur la carte « {} » : relancer avec confirm: true pour le remplacer",
                file.name
            ));
        }
        let id = replaced.map_or_else(
            || file.interiors.iter().map(|i| i.id).max().unwrap_or(0) + 1,
            |i| file.interiors[i].id,
        );
        let rel_file = format!("interiors/{name}.sescene");
        let def = InteriorDef {
            id,
            name: name.clone(),
            door,
            preload_radius: preload,
            spawn,
            file: rel_file.clone(),
            entities: u32::try_from(scene.entities.len()).unwrap_or(u32::MAX),
        };
        match replaced {
            Some(i) => file.interiors[i] = def,
            None => file.interiors.push(def),
        }
        let dir = world_path
            .parent()
            .map_or_else(|| self.assets_root.to_path_buf(), Path::to_path_buf);
        let commands = vec![
            Command::WriteFile {
                path: dir.join(&rel_file).to_string_lossy().into_owned(),
                contents: Some(scene_text.into_bytes()),
            },
            Command::WriteFile {
                path: world_path.to_string_lossy().into_owned(),
                contents: Some(file.to_json().into_bytes()),
            },
        ];
        self.execute(
            client,
            "world_add_interior",
            Command::Batch {
                label: format!("intérieur « {name} » ajouté à la carte « {} »", file.name),
                commands,
            },
        )?;
        with_streamer(&mut self.engine.world, |_, s| {
            s.reload_map_file(map).map_err(|e| e.to_string())
        })?;
        let summary = format!(
            "intérieur « {name} » (InteriorId {id}, {} entités) {} sur la carte « {} », porte en [{}, {}], préchargé à {preload} m",
            scene.entities.len(),
            if replaced.is_some() {
                "remplacé"
            } else {
                "ajouté"
            },
            file.name,
            door[0],
            door[1]
        );
        Ok((
            vec![
                json_text(
                    &json!({ "interior_id": id, "map": map, "file": rel_file, "entities": scene.entities.len() }),
                ),
                ToolContent::Text(summary.clone()),
            ],
            summary,
        ))
    }

    fn world_create_instance(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let template = arg_str(args, "template")?.to_owned();
        let template_world = match args.get("template_world").and_then(Value::as_str) {
            Some(rel) => {
                let path = safe_path(self.assets_root, rel, WORLD_EXTENSION)?;
                WorldFile::load(&path).map_err(|e| e.to_string())?;
                Some(path.canonicalize().unwrap_or(path))
            }
            None => None,
        };
        let entrance = f32_array::<2>(args, "entrance")?.unwrap_or([0.0; 2]);
        let (map, declare) = with_streamer(&mut self.engine.world, |_, s| {
            let map = resolve_map(s, args)?;
            let file = s
                .map_file(map)
                .ok_or_else(|| format!("carte {map} inconnue"))?;
            if file.instance_templates.iter().any(|t| t.name == template) {
                return Ok((map, None));
            }
            let Some(template_path) = &template_world else {
                let known: Vec<&str> = file
                    .instance_templates
                    .iter()
                    .map(|t| t.name.as_str())
                    .collect();
                return Err(format!(
                    "modèle d'instance « {template} » absent de la carte « {} » ; modèles : {} ; ou le déclarer avec template_world + entrance",
                    file.name,
                    if known.is_empty() {
                        "aucun".to_owned()
                    } else {
                        known.join(", ")
                    }
                ));
            };
            let world_path = s
                .map_path(map)
                .ok_or_else(|| format!("fichier de la carte {map} inconnu"))?;
            let dir = world_path.parent().unwrap_or(Path::new(""));
            let mut file = file.clone();
            file.instance_templates.push(InstanceTemplate {
                name: template.clone(),
                world: relative_path(dir, template_path),
                entrance,
            });
            Ok((map, Some((world_path.to_path_buf(), file))))
        })?;
        let handle = args
            .get("name")
            .and_then(Value::as_str)
            .map_or_else(|| format!("instance_{template}"), str::to_owned);
        let mut components = se_ecs::SerializedComponents::new();
        components.insert("Name".into(), json!(handle));
        components.insert(
            "WorldInstance".into(),
            json!({ "map": map, "template": template }),
        );
        let create = Command::CreateEntity {
            id: None,
            components,
            scene_order: None,
        };
        let command = match &declare {
            None => create,
            Some((path, file)) => Command::Batch {
                label: format!("modèle « {template} » déclaré et instancié"),
                commands: vec![
                    Command::WriteFile {
                        path: path.to_string_lossy().into_owned(),
                        contents: Some(file.to_json().into_bytes()),
                    },
                    create,
                ],
            },
        };
        let out = self.execute(client, "world_create_instance", command)?;
        if declare.is_some() {
            with_streamer(&mut self.engine.world, |_, s| {
                s.reload_map_file(map).map_err(|e| e.to_string())
            })?;
        }
        let entity_id = out
            .get("id")
            .and_then(Value::as_u64)
            .ok_or("entité poignée non créée")?;
        let instance = with_streamer(&mut self.engine.world, |world, s| {
            s.sync_instances(world);
            let entity = entity_by_id(world, EntityId(entity_id)).map_err(|e| e.to_string())?;
            world.get::<InstanceId>(entity).map(|i| i.0).ok_or_else(|| {
                format!(
                    "instance « {template} » non créée : {}",
                    s.errors().last().cloned().unwrap_or_default()
                )
            })
        })?;
        let summary = format!(
            "instance {instance} du modèle « {template} » créée (poignée : entité {entity_id} « {handle} ») ; y envoyer une source avec world_set_source {{\"instance\": {instance}}}"
        );
        Ok((
            vec![
                json_text(
                    &json!({ "instance": instance, "map": map, "template": template, "handle": entity_id }),
                ),
                ToolContent::Text(summary.clone()),
            ],
            summary,
        ))
    }

    fn world_list_maps(&mut self) -> Out {
        let files = world_files(self.assets_root);
        let maps = if self.engine.world.contains_resource::<WorldStreamer>() {
            with_streamer(&mut self.engine.world, |_, s| Ok(s.status().maps))?
        } else {
            Vec::new()
        };
        let value = json!({ "open": maps, "files": files });
        let summary = format!(
            "{} carte(s) ouverte(s), {} fichier(s) .seworld dans worlds/",
            maps.len(),
            files.len()
        );
        Ok((
            vec![json_text(&value), ToolContent::Text(summary.clone())],
            summary,
        ))
    }
}
