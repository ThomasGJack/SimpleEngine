//! Outils MCP de Sillage (phase 85) : `trail_create`, `trail_record_start`,
//! `trail_record_stop`, `trail_play`, `trail_stop`, `trail_info`.
//!
//! Fichiers écrits par `Command::WriteFile`, relectures et enregistrements posés par
//! `Command::SetComponent` / `RemoveComponent` : tout est annulable. Le système de
//! `se_trail` (installé au premier appel) rejoue au pas fixe, dans l'éditeur comme au
//! serveur.

use se_command::{Command, EntityId, entity_by_id};
use se_trail::{
    TRAIL_EXTENSION, TrailFile, TrailKind, TrailLibrary, TrailMode, TrailPlayback, TrailRecorder,
    finish_recording,
};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, arg_str, confirmed, json_text, safe_path};
use crate::tools::{ToolDef, object};
use crate::{Permission, ToolContext, ToolHints};

/// Définitions des outils de trajets.
#[must_use]
pub fn trail_tool_defs() -> Vec<ToolDef> {
    use Permission::{Read, Run, Scenes};
    let kinds: Vec<&str> = TrailKind::ALL.map(TrailKind::name).to_vec();
    let modes: Vec<&str> = TrailMode::ALL.map(TrailMode::name).to_vec();
    vec![
        ToolDef {
            name: "trail_create",
            description: "Génère un trajet .setrail (relatif aux assets, ex. trails/poursuite.setrail) par points de passage : `points` [[x, y, z], …] (au moins 2, courbe lissée), `speed` (m/s) ou `speeds` (une par point), `kind` (vehicle, npc, helicopter, camera, other : règle la rotation ; l'hélicoptère s'incline dans les virages). Un échantillon par tick. Dans le jeu : `trail.play(id, chemin)` en Luau, ou le composant `TrailPlayback`. Écraser demande `confirm: true`. Annulable.",
            schema: object(
                json!({
                    "path": { "type": "string" },
                    "name": { "type": "string" },
                    "kind": { "type": "string", "enum": kinds },
                    "points": { "type": "array", "items": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 }, "minItems": 2 },
                    "speed": { "type": "number", "exclusiveMinimum": 0 },
                    "speeds": { "type": "array", "items": { "type": "number" } },
                    "confirm": { "type": "boolean" }
                }),
                &["path", "points"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "trail_record_start",
            description: "Commence à enregistrer la trajectoire de l'entité `id` (véhicule conduit, PNJ, caméra…) : un échantillon par tick (position, rotation, vitesse, entrées de conduite). `path` = fichier .setrail à écrire à l'arrêt, `kind`, `name`. Lancer le jeu (run) pendant l'enregistrement. Annulable.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "path": { "type": "string" },
                    "name": { "type": "string" },
                    "kind": { "type": "string", "enum": TrailKind::ALL.map(TrailKind::name).to_vec() }
                }),
                &["id", "path"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "trail_record_stop",
            description: "Arrête l'enregistrement de l'entité `id` et écrit le .setrail (nombre d'échantillons, durée, longueur renvoyés). Écraser un fichier existant demande `confirm: true`. Annulable.",
            schema: object(
                json!({ "id": { "type": "integer", "minimum": 1 }, "confirm": { "type": "boolean" } }),
                &["id"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "trail_play",
            description: "Rejoue le trajet `path` sur l'entité `id` au pas fixe (serveur autoritaire : tous les clients voient la même chose). `mode` : exact (pose de chaque tick à l'identique, toute entité), inputs (véhicule : état de départ puis entrées enregistrées dans la physique), mixed (suit le trajet, contourne les entités TrailObstacle puis rejoint le trajet). `loop`, `clearance` (demi-largeur, m). Annulable.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "path": { "type": "string" },
                    "mode": { "type": "string", "enum": modes },
                    "loop": { "type": "boolean" },
                    "clearance": { "type": "number", "minimum": 0 }
                }),
                &["id", "path"],
            ),
            permission: Run,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "trail_stop",
            description: "Arrête la relecture d'un trajet sur l'entité `id` (elle reste où elle est ; un véhicule repart avec sa physique). Annulable.",
            schema: object(
                json!({ "id": { "type": "integer", "minimum": 1 } }),
                &["id"],
            ),
            permission: Run,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "trail_info",
            description: "Infos d'un trajet `path` (sorte, origine, échantillons, durée, longueur, vitesse max, départ, arrivée) ou état de la relecture / de l'enregistrement de l'entité `id` (mode, tick, statut following / avoiding / rejoining / finished, obstacles évités, erreur).",
            schema: object(
                json!({ "path": { "type": "string" }, "id": { "type": "integer", "minimum": 1 } }),
                &[],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
    ]
}

fn arg_id(args: &Map<String, Value>) -> Result<EntityId, String> {
    args.get("id")
        .and_then(Value::as_u64)
        .filter(|id| *id >= 1)
        .map(EntityId)
        .ok_or_else(|| "argument « id » manquant ou invalide (ID d'entité ≥ 1)".to_owned())
}

fn centimetres(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn round2(v: f32) -> f64 {
    (f64::from(v) * 100.0).round() / 100.0
}

fn summary_of(rel: &str, file: &TrailFile) -> Value {
    let first = file.samples.first().map(|s| s.position.map(centimetres));
    let last = file.samples.last().map(|s| s.position.map(centimetres));
    let max_speed = file.samples.iter().map(|s| s.speed).fold(0.0, f32::max);
    json!({
        "path": rel,
        "name": file.name,
        "kind": file.kind.name(),
        "source": file.source,
        "samples": file.samples.len(),
        "tick_rate": file.tick_rate,
        "duration_s": round2(file.duration()),
        "length_m": round2(file.length()),
        "max_speed_ms": round2(max_speed),
        "start": first,
        "end": last,
        "has_start_state": file.start_state.is_some(),
    })
}

fn to_value<T: serde::Serialize>(v: &T) -> Result<Value, String> {
    serde_json::to_value(v).map_err(|e| e.to_string())
}

impl ToolContext<'_> {
    pub(crate) fn call_trail(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        if !tool.starts_with("trail_") {
            return None;
        }
        if let Err(e) = se_trail::install(self.engine, self.assets_root) {
            return Some(Err(format!("installation de Sillage impossible : {e}")));
        }
        Some(match tool {
            "trail_create" => self.trail_create(client, args),
            "trail_record_start" => self.trail_record_start(client, args),
            "trail_record_stop" => self.trail_record_stop(client, args),
            "trail_play" => self.trail_play(client, args),
            "trail_stop" => self.trail_stop(client, args),
            "trail_info" => self.trail_info(args),
            _ => return None,
        })
    }

    /// Écrit `file` dans `rel` (confirmation si le fichier existe) et le met en mémoire.
    fn write_trail(
        &mut self,
        client: &str,
        tool: &str,
        rel: &str,
        file: TrailFile,
        args: &Map<String, Value>,
        extra: Vec<Command>,
    ) -> Result<Value, String> {
        let path = safe_path(self.assets_root, rel, TRAIL_EXTENSION)?;
        if path.exists() && !confirmed(args) {
            return Err(format!(
                "le trajet « {rel} » existe déjà : relancer avec `confirm: true` pour l'écraser"
            ));
        }
        let mut commands = vec![Command::WriteFile {
            path: path.display().to_string(),
            contents: Some(file.to_json().into_bytes()),
        }];
        commands.extend(extra);
        let out = self.execute(
            client,
            tool,
            Command::Batch {
                label: format!("trajet « {rel} » écrit"),
                commands,
            },
        )?;
        let mut value = summary_of(rel, &file);
        value["summary"] = out["summary"].clone();
        self.engine
            .world
            .resource_mut::<TrailLibrary>()
            .insert(rel, file);
        Ok(value)
    }

    fn trail_create(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?.to_owned();
        let kind = match args.get("kind").and_then(Value::as_str) {
            Some(k) => TrailKind::parse(k)?,
            None => TrailKind::Vehicle,
        };
        let points: Vec<glam::DVec3> = args
            .get("points")
            .and_then(Value::as_array)
            .ok_or("argument « points » manquant : [[x, y, z], …] (au moins 2)")?
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let c: Vec<f64> = p
                    .as_array()
                    .map(|a| a.iter().filter_map(Value::as_f64).collect())
                    .unwrap_or_default();
                match c.as_slice() {
                    [x, y, z] => Ok(glam::DVec3::new(*x, *y, *z)),
                    _ => Err(format!("point {i} invalide : [x, y, z] attendu")),
                }
            })
            .collect::<Result<_, _>>()?;
        let speeds: Vec<f32> = match (args.get("speeds"), args.get("speed")) {
            (Some(list), _) => list
                .as_array()
                .ok_or("argument « speeds » invalide : liste de nombres attendue")?
                .iter()
                .map(|v| v.as_f64().map(|v| v as f32))
                .collect::<Option<_>>()
                .ok_or("argument « speeds » invalide : liste de nombres attendue")?,
            (None, Some(v)) => vec![
                v.as_f64()
                    .ok_or("argument « speed » invalide : nombre attendu (m/s)")?
                    as f32,
            ],
            (None, None) => vec![10.0],
        };
        let name = args
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or(&rel)
            .to_owned();
        let tick_rate = (1.0 / self.engine.step().as_secs_f32()).round();
        let file = TrailFile::from_waypoints(&name, kind, tick_rate, &points, &speeds)
            .map_err(|e| e.to_string())?;
        let value = self.write_trail(client, "trail_create", &rel, file, args, Vec::new())?;
        let summary = format!(
            "trajet « {rel} » généré : {} échantillons, {} s, {} m",
            value["samples"], value["duration_s"], value["length_m"]
        );
        Ok((vec![json_text(&value)], summary))
    }

    fn trail_record_start(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = arg_id(args)?;
        let rel = arg_str(args, "path")?.to_owned();
        safe_path(self.assets_root, &rel, TRAIL_EXTENSION)?;
        entity_by_id(&mut self.engine.world, id).map_err(|e| e.to_string())?;
        let kind = match args.get("kind").and_then(Value::as_str) {
            Some(k) => TrailKind::parse(k)?,
            None => TrailKind::Vehicle,
        };
        let recorder = TrailRecorder {
            trail: rel.clone(),
            name: args
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or(&rel)
                .to_owned(),
            kind,
            ..TrailRecorder::default()
        };
        let out = self.execute(
            client,
            "trail_record_start",
            Command::SetComponent {
                id,
                name: "TrailRecorder".into(),
                value: to_value(&recorder)?,
            },
        )?;
        let value =
            json!({ "id": id.0, "path": rel, "kind": kind.name(), "summary": out["summary"] });
        Ok((
            vec![json_text(&value)],
            format!("enregistrement du trajet de l'entité {id} commencé → {rel}"),
        ))
    }

    fn trail_record_stop(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = arg_id(args)?;
        let entity = entity_by_id(&mut self.engine.world, id).map_err(|e| e.to_string())?;
        let Some(recorder) = self.engine.world.get::<TrailRecorder>(entity).cloned() else {
            return Err(format!(
                "aucun enregistrement en cours sur l'entité {id} (trail_record_start d'abord)"
            ));
        };
        let path = safe_path(self.assets_root, &recorder.trail, TRAIL_EXTENSION)?;
        if path.exists() && !confirmed(args) {
            return Err(format!(
                "le trajet « {} » existe déjà : relancer avec `confirm: true` pour l'écraser",
                recorder.trail
            ));
        }
        let (rel, file) = finish_recording(&mut self.engine.world, entity)?;
        // Remis en place le temps de passer par la commande (qui le retire, annulable).
        self.engine.world.entity_mut(entity).insert(recorder);
        let remove = Command::RemoveComponent {
            id,
            name: "TrailRecorder".into(),
        };
        let value =
            self.write_trail(client, "trail_record_stop", &rel, file, args, vec![remove])?;
        let summary = format!(
            "trajet « {rel} » enregistré : {} échantillons, {} s",
            value["samples"], value["duration_s"]
        );
        Ok((vec![json_text(&value)], summary))
    }

    fn trail_play(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = arg_id(args)?;
        let rel = arg_str(args, "path")?.to_owned();
        entity_by_id(&mut self.engine.world, id).map_err(|e| e.to_string())?;
        let mode = match args.get("mode").and_then(Value::as_str) {
            Some(m) => TrailMode::parse(m)?,
            None => TrailMode::Exact,
        };
        // Vérifié tout de suite : erreur lisible plutôt qu'un statut « error » plus tard.
        let loaded = self
            .engine
            .world
            .resource_mut::<TrailLibrary>()
            .get(&rel)
            .map_err(|e| e.to_string())?;
        let mut play = TrailPlayback::new(&rel, mode);
        play.looped = args.get("loop").and_then(Value::as_bool) == Some(true);
        if let Some(c) = args.get("clearance").and_then(Value::as_f64) {
            play.clearance = (c as f32).max(0.0);
        }
        let out = self.execute(
            client,
            "trail_play",
            Command::SetComponent {
                id,
                name: "TrailPlayback".into(),
                value: to_value(&play)?,
            },
        )?;
        let mut value = summary_of(&rel, &loaded.file);
        value["id"] = json!(id.0);
        value["mode"] = json!(mode.name());
        value["summary"] = out["summary"].clone();
        Ok((
            vec![json_text(&value)],
            format!("entité {id} : relecture de « {rel} » ({})", mode.name()),
        ))
    }

    fn trail_stop(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = arg_id(args)?;
        let entity = entity_by_id(&mut self.engine.world, id).map_err(|e| e.to_string())?;
        if self.engine.world.get::<TrailPlayback>(entity).is_none() {
            return Err(format!("l'entité {id} ne rejoue aucun trajet"));
        }
        let out = self.execute(
            client,
            "trail_stop",
            Command::RemoveComponent {
                id,
                name: "TrailPlayback".into(),
            },
        )?;
        self.engine
            .world
            .entity_mut(entity)
            .remove::<se_vehicle::ScriptedMotion>();
        let value = json!({ "id": id.0, "summary": out["summary"] });
        Ok((
            vec![json_text(&value)],
            format!("relecture arrêtée sur l'entité {id}"),
        ))
    }

    fn trail_info(&mut self, args: &Map<String, Value>) -> Out {
        if let Some(rel) = args.get("path").and_then(Value::as_str) {
            let loaded = self
                .engine
                .world
                .resource_mut::<TrailLibrary>()
                .get(rel)
                .map_err(|e| e.to_string())?;
            let value = summary_of(rel, &loaded.file);
            return Ok((vec![json_text(&value)], format!("trajet « {rel} »")));
        }
        if args.get("id").is_none() {
            let loaded = self.engine.world.resource::<TrailLibrary>().loaded();
            let value = json!({ "loaded": loaded, "hint": "donner `path` (fichier .setrail) ou `id` (entité)" });
            return Ok((vec![json_text(&value)], "trajets en mémoire".into()));
        }
        let id = arg_id(args)?;
        let entity = entity_by_id(&mut self.engine.world, id).map_err(|e| e.to_string())?;
        let play = self.engine.world.get::<TrailPlayback>(entity).cloned();
        let rec = self.engine.world.get::<TrailRecorder>(entity).cloned();
        if play.is_none() && rec.is_none() {
            return Err(format!(
                "l'entité {id} ne rejoue ni n'enregistre de trajet (trail_play / trail_record_start)"
            ));
        }
        let value = json!({
            "id": id.0,
            "playback": play.map(|p| json!({
                "path": p.trail,
                "mode": p.mode.name(),
                "tick": p.tick,
                "distance_m": round2(p.distance),
                "lateral_m": round2(p.lateral),
                "status": p.status,
                "avoided": p.avoided,
                "loop": p.looped,
                "error": (!p.message.is_empty()).then_some(p.message),
            })),
            "recording": rec.map(|r| json!({
                "path": r.trail,
                "samples": r.samples.len(),
                "kind": r.kind.name(),
            })),
        });
        Ok((vec![json_text(&value)], format!("trajet de l'entité {id}")))
    }
}
