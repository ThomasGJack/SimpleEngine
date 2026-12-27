//! Avertisseurs par MCP : `horn_sound` fabrique un klaxon, une trompe ou une sirène de navire
//! d'après une phrase, le règle pièce par pièce, le mesure, le pose et en écrit un essai.

use se_audio::{HORN_PRESETS, Horn, check_horn, demo_horn, describe_horn, write_wav};
use se_command::{Command, entity_by_id};
use se_vehicle::{Vehicle, horn_name, horn_of};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, json_text, safe_path};
use crate::tools::{ToolDef, object};
use crate::vehicle::{arg_entity, to_value};
use crate::{Permission, ToolContext, ToolHints};

/// Définitions des outils.
pub(crate) fn defs() -> Vec<ToolDef> {
    vec![ToolDef {
        name: "horn_sound",
        description: "Fabrique un avertisseur sonore (klaxon, trompe à air, sirène de navire, corne de brume) calculé pièce par pièce pendant le jeu, sans aucun fichier, et le pose sur l'entité `id` : un véhicule (il remplace celui d'usine, que chaque véhicule a déjà) ou n'importe quel objet (port, chantier, porte). `describe` : une phrase suffit, ex. « klaxon de camion très grave », « sirène de paquebot », « klaxon de voiture batterie faible », « corne à air trois notes 220 Hz » ; ou `preset`. `settings` change ensuite les pièces une à une : kind (escargot, disque, air, dents), notes [{hz, length (pavillon, m), mouth (rayon de la bouche, m)}] (1 à 6), voltage (V : faible, la note baisse), disc_hz, disc_ring, air {pressure (bar), mass (membrane, kg), membrane (rayon, m), throat (gorge, m), seat, cavity (m³), inlet (m²), rise (s)}, mounted (rebond sur la carrosserie et le sol), tail (traîne dehors, s), volume (0 à 2). `sounding` : true le fait sonner, false l'arrête ; au volant, touche H, ou vehicle_equip `horn`. `auto: true` rend l'avertisseur d'usine (ou retire celui de l'objet). Renvoie les réglages et les mesures : hauteur demandée et trouvée de chaque note, niveau à deux mètres, distance où il se perd, harmoniques (le timbre). Sans `id` : fabrique et mesure sans toucher à la scène. `preview` : fichier .wav (dans les assets, ex. captures/klaxon.wav) de deux coups brefs et un long. Annulable.",
        schema: object(
            json!({
                "id": { "type": "integer", "minimum": 1, "description": "Véhicule ou objet qui le porte (sans lui : rien ne change dans la scène)" },
                "describe": { "type": "string", "description": "Phrase, ex. « klaxon de camion très grave »" },
                "preset": { "type": "string", "enum": HORN_PRESETS.map(|p| p.0) },
                "settings": { "type": "object", "description": "Pièces à changer : kind, notes, voltage, disc_hz, disc_ring, air, mounted, tail, volume" },
                "sounding": { "type": "boolean", "description": "true : le fait sonner jusqu'à false (par défaut : inchangé)" },
                "auto": { "type": "boolean", "description": "true : rend l'avertisseur d'usine, ou retire celui d'un objet (par défaut : false)" },
                "preview": { "type": "string", "description": "Fichier .wav à écrire dans les assets, ex. captures/klaxon.wav" }
            }),
            &[],
        ),
        permission: Permission::Scenes,
        hints: ToolHints::SET,
    }]
}

/// Quatre chiffres utiles : la chambre d'air se compte en millionièmes de mètre cube.
fn tidy(mut v: Value) -> Value {
    match &mut v {
        Value::Number(n) if n.is_f64() => {
            if let Some(f) = n.as_f64().filter(|f| *f != 0.0) {
                let unit = 10f64.powi(f.abs().log10().floor() as i32 - 3);
                let steps = (f / unit).round();
                // Diviser par l'inverse évite 0.034200000000000001.
                v = json!(if unit < 1.0 {
                    steps / (1.0 / unit).round()
                } else {
                    steps * unit
                });
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|x| *x = tidy(x.take())),
        Value::Object(o) => o.values_mut().for_each(|x| *x = tidy(x.take())),
        _ => {}
    }
    v
}

/// `base` avec les champs de `settings` ; `air` se change pièce par pièce.
fn changed(base: &Horn, settings: &Map<String, Value>) -> Result<Horn, String> {
    let mut all = to_value(base)?;
    for (key, value) in settings {
        match (key.as_str(), value) {
            ("sounding", _) => {
                return Err("`sounding` se donne à côté de `settings`, pas dedans".to_owned());
            }
            ("air", Value::Object(parts)) => {
                for (part, value) in parts {
                    all["air"][part.as_str()] = value.clone();
                }
            }
            _ => all[key.as_str()] = value.clone(),
        }
    }
    let horn: Horn = serde_json::from_value(all).map_err(|e| format!("avertisseur : {e}"))?;
    Ok(horn.safe())
}

impl ToolContext<'_> {
    /// Outil des avertisseurs ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_horn(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        (tool == "horn_sound").then(|| self.horn_sound(client, args))
    }

    fn horn_sound(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let text = |name: &str| args.get(name).and_then(Value::as_str);
        let id = match args.get("id") {
            None | Some(Value::Null) => None,
            Some(_) => Some(arg_entity(args, "id")?),
        };
        se_audio::register_audio_components(&mut self.engine.registry)
            .map_err(|e| e.to_string())?;
        let world = &mut self.engine.world;
        let entity = match id {
            Some(id) => Some(entity_by_id(world, id).map_err(|e| e.to_string())?),
            None => None,
        };
        let own = entity.and_then(|e| world.get::<Horn>(e)).cloned();
        let vehicle = entity.and_then(|e| world.get::<Vehicle>(e));
        let factory = vehicle.and_then(horn_of);
        let factory_name = vehicle.and_then(horn_name);

        let auto = args.get("auto").and_then(Value::as_bool) == Some(true);
        let settings = match args.get("settings") {
            Some(Value::Object(s)) => s.clone(),
            None | Some(Value::Null) => Map::new(),
            Some(_) => return Err("`settings` : objet attendu, ex. {\"voltage\": 9}".into()),
        };
        let sounding = args.get("sounding").and_then(Value::as_bool);
        let mut understood = Vec::new();
        let new = match (text("describe"), text("preset")) {
            (Some(_), Some(_)) => return Err("donner `describe` ou `preset`, pas les deux".into()),
            (Some(phrase), None) => {
                let described = describe_horn(phrase)?;
                understood = described.understood;
                Some(described.horn)
            }
            (None, Some(name)) => Some(Horn::preset(name)?),
            (None, None) => None,
        };
        let designed = new.is_some() || !settings.is_empty();
        if auto && designed {
            return Err("`auto` ne va pas avec `describe`, `preset` ni `settings`".into());
        }
        let Some(mut horn) = (if auto {
            None
        } else {
            new.or_else(|| own.clone())
        })
        .or_else(|| factory.clone())
        .or_else(|| (id.is_none() || designed || sounding == Some(true)).then(Horn::default)) else {
            let value = json!({ "id": id.map(|i| i.0), "horn": null });
            if auto && own.is_some() {
                self.set_horn(client, id, None)?;
            }
            return Ok((
                vec![json_text(&value)],
                "pas d'avertisseur ; `describe` ou `preset` en pose un".to_owned(),
            ));
        };
        horn = changed(&horn, &settings)?;
        horn.sounding = sounding.unwrap_or_else(|| own.as_ref().is_some_and(|h| h.sounding));
        if id.is_some() {
            let back = auto && factory.is_some() && !horn.sounding;
            if back && own.is_some() {
                self.set_horn(client, id, None)?;
            } else if !back && own.as_ref() != Some(&horn) && (designed || sounding.is_some()) {
                self.set_horn(client, id, Some(&horn))?;
            }
        } else if sounding == Some(true) {
            return Err("`sounding` : donner l'`id` de l'entité qui doit sonner".into());
        }

        let check = check_horn(&horn);
        let mut value = json!({
            "id": id.map(|i| i.0),
            "factory": factory_name,
            "own": (own.is_some() && !auto) || (id.is_some() && designed),
            "horn": tidy(to_value(&horn)?),
            "check": tidy(to_value(&check)?),
        });
        if !understood.is_empty() {
            value["understood"] = json!(understood);
        }
        let notes: Vec<String> = check
            .notes
            .iter()
            .map(|n| format!("{:.0} Hz", n[1]))
            .collect();
        let mut summary = format!(
            "avertisseur ({}) : {}, {:.0} dB à deux mètres",
            horn.kind.name(),
            notes.join(" et "),
            check.level_db
        );
        if let Some(rel) = text("preview") {
            let path = safe_path(self.assets_root, rel, "wav")?;
            if let Some(folder) = path.parent() {
                std::fs::create_dir_all(folder)
                    .map_err(|e| format!("dossier « {} » : {e}", folder.display()))?;
            }
            let samples = demo_horn(&horn);
            write_wav(&path, &[samples.clone(), samples])
                .map_err(|e| format!("écriture de « {rel} » impossible : {e}"))?;
            value["preview"] = json!(rel);
            summary.push_str(&format!(" ; essai dans « {rel} »"));
        }
        Ok((vec![json_text(&value)], summary))
    }

    /// Pose ou retire l'avertisseur de `id`, annulable.
    fn set_horn(
        &mut self,
        client: &str,
        id: Option<se_command::EntityId>,
        horn: Option<&Horn>,
    ) -> Result<(), String> {
        let Some(id) = id else { return Ok(()) };
        let name = "Horn".to_owned();
        let command = match horn {
            Some(horn) => Command::SetComponent {
                id,
                name,
                value: to_value(horn)?,
            },
            None => Command::RemoveComponent { id, name },
        };
        self.execute(client, "horn_sound", command).map(|_| ())
    }
}
