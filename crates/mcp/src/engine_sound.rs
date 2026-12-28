//! Bruit des moteurs par MCP : `vehicle_sound` choisit un caractère, le règle, le mesure et en
//! enregistre un essai à écouter.

use se_audio::{ENGINE_SOUND_PRESETS, EngineSound, check_engine_sound, demo_drive, write_wav};
use se_command::Command;
use se_race::RaceCar;
use se_vehicle::{engine_sound_of, seats::vehicle_of};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, json_text, safe_path};
use crate::tools::{ToolDef, object};
use crate::vehicle::{arg_entity, rounded, to_value};
use crate::{Permission, ToolContext, ToolHints};

/// « berline (quatre cylindres discret…), … »
fn presets_text() -> String {
    ENGINE_SOUND_PRESETS
        .map(|(name, what)| format!("{name} ({what})"))
        .join(", ")
}

/// Bruit de moteur demandé : un nom, ou un objet de réglages (`preset` et les champs à changer),
/// appliqué sur `base`.
///
/// # Errors
/// Nom ou réglage inconnu.
pub(crate) fn wanted_sound(value: &Value, base: &EngineSound) -> Result<EngineSound, String> {
    match value {
        Value::String(name) => EngineSound::preset(name),
        Value::Object(fields) => {
            let mut fields = fields.clone();
            let base = match fields.remove("preset") {
                Some(Value::String(name)) => EngineSound::preset(&name)?,
                Some(_) => return Err("`preset` : nom attendu".to_owned()),
                None => base.clone(),
            };
            let mut all = to_value(&base)?;
            if let Value::Object(all) = &mut all {
                all.extend(fields);
            }
            let sound: EngineSound =
                serde_json::from_value(all).map_err(|e| format!("bruit de moteur : {e}"))?;
            Ok(sound.safe())
        }
        _ => Err(format!(
            "bruit de moteur : un nom ou un objet de réglages ; noms : {}",
            presets_text()
        )),
    }
}

/// Définitions des outils.
#[must_use]
pub fn engine_sound_tool_defs() -> Vec<ToolDef> {
    vec![ToolDef {
        name: "vehicle_sound",
        description: "Bruit du moteur du véhicule `id`, calculé pendant le jeu cylindre par cylindre (explosions, échappement, admission, turbo, passages de rapports, pneus, vent ; différent dedans et dehors). Chaque véhicule en a déjà un, déduit de sa puissance, de son régime et de son poids. `preset` choisit un caractère ; `settings` règle le détail : cylinders, layout (en_ligne, v, a_plat, electrique), cross_plane (V8 américain), displacement (litres), idle_rpm, redline_rpm, exhaust_length (m), muffler (0 libre à 1 étouffé), intake, mechanical, roughness, turbo, crackle (pétarades), gear_whine, diesel (0 à 1), gears, volume (0 à 2), et ceux de vehicle_engine (bank_angle, firing_order, supercharger, wear, exhaust en pièces : à lui de préférence, il change aussi la puissance et la pièce 3D). `auto: true` revient au bruit déduit. Sans rien changer, renvoie les réglages et les mesures : à chaque régime, fréquence des explosions attendue et trouvée dans le spectre, niveau, clarté, coût. `preview` : fichier .wav (dans les assets, ex. captures/moteur.wav) d'un essai complet : ralenti, coups d'accélérateur, montée des rapports, lever de pied ; `inside: true` l'écoute depuis l'habitacle. audio_record enregistre la scène. Annulable.",
        schema: object(
            json!({
                "id": { "type": "integer", "minimum": 1 },
                "preset": { "type": "string", "enum": ENGINE_SOUND_PRESETS.map(|p| p.0) },
                "settings": { "type": "object" },
                "auto": { "type": "boolean" },
                "preview": { "type": "string" },
                "inside": { "type": "boolean" }
            }),
            &["id"],
        ),
        permission: Permission::Scenes,
        hints: ToolHints::SET,
    }]
}

impl ToolContext<'_> {
    pub(crate) fn vehicle_sound(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = arg_entity(args, "id")?;
        let world = &mut self.engine.world;
        let (entity, vehicle, _, _) = vehicle_of(world, id).map_err(|e| e.to_string())?;
        let own = world.get::<EngineSound>(entity).cloned();
        let car = world.get::<RaceCar>(entity).cloned();
        let deduced = engine_sound_of(&vehicle);
        let mut sound = own
            .clone()
            .or_else(|| deduced.clone())
            .map(|s| s.safe())
            .unwrap_or_default();
        let auto = args.get("auto").and_then(Value::as_bool) == Some(true);
        let mut wanted = match args.get("settings") {
            Some(Value::Object(s)) => s.clone(),
            Some(_) => return Err("`settings` : objet attendu, ex. {\"cylinders\": 8}".into()),
            None => Map::new(),
        };
        if let Some(preset) = args.get("preset") {
            wanted.insert("preset".into(), preset.clone());
        }
        let change = !wanted.is_empty();
        if change && auto {
            return Err("`auto` ne va pas avec `preset` ni `settings`".into());
        }
        if change {
            sound = wanted_sound(&Value::Object(wanted), &sound)?;
        } else if auto {
            sound = deduced
                .clone()
                .ok_or_else(|| format!("le véhicule {id} n'a pas de moteur"))?;
        }
        if (change || auto) && car.as_ref().is_some_and(|c| !c.traffic) {
            // La voiture d'une course est refaite d'après ses réglages : ils portent le bruit.
            let slot = car.map_or(0, |c| c.slot);
            let engine = if auto {
                json!("auto")
            } else {
                to_value(&sound)?
            };
            let mut race = Map::new();
            race.insert("car".into(), json!(slot));
            race.insert("engine".into(), engine);
            self.race_cars(client, &race)?;
        } else if change {
            self.execute(
                client,
                "vehicle_sound",
                Command::SetComponent {
                    id,
                    name: "EngineSound".into(),
                    value: to_value(&sound)?,
                },
            )?;
        } else if auto && own.is_some() {
            self.execute(
                client,
                "vehicle_sound",
                Command::RemoveComponent {
                    id,
                    name: "EngineSound".into(),
                },
            )?;
        }
        if own.is_none() && deduced.is_none() && !change {
            let value = json!({ "id": id.0, "engine": null });
            return Ok((
                vec![json_text(&value)],
                format!(
                    "véhicule {id} ({}) : silencieux ; `preset` lui donne un moteur",
                    vehicle.kind().name()
                ),
            ));
        }
        let (idle, top) = (sound.idle_rpm, sound.redline_rpm);
        let checks = [(idle, 0.0), (0.5 * (idle + top), 0.6), (0.95 * top, 1.0)]
            .map(|(rpm, load)| check_engine_sound(&sound, rpm, load));
        let mut value = json!({
            "id": id.0,
            "deduced": !change && (auto || own.is_none()),
            "sound": rounded(to_value(&sound)?),
            "checks": rounded(to_value(&checks)?),
        });
        let mut summary = format!(
            "véhicule {id} : {} explosions par seconde au ralenti, {} en haut du compte-tours",
            checks[0].firing_hz.round(),
            checks[2].firing_hz.round()
        );
        if let Some(rel) = args.get("preview").and_then(Value::as_str) {
            let path = safe_path(self.assets_root, rel, "wav")?;
            let inside = args.get("inside").and_then(Value::as_bool) == Some(true);
            let samples = demo_drive(&sound, vehicle.params.top_speed().clamp(15.0, 90.0), inside);
            if let Some(folder) = path.parent() {
                std::fs::create_dir_all(folder)
                    .map_err(|e| format!("dossier « {} » : {e}", folder.display()))?;
            }
            write_wav(&path, &[samples.clone(), samples])
                .map_err(|e| format!("écriture de « {rel} » impossible : {e}"))?;
            value["preview"] = json!(rel);
            summary.push_str(&format!(" ; essai dans « {rel} »"));
        }
        Ok((vec![json_text(&value)], summary))
    }
}
