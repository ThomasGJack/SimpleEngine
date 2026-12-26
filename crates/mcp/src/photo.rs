//! Phase 210 : `photo_camera` règle l'appareil photo de la caméra de la scène ; les mêmes réglages
//! servent à `photo_capture` et `photo_save`, pour une seule image, sans toucher à la scène.

use se_command::Command;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{
    Camera3d, EntityId, Environment, Name, PhotoCamera, PhotoPreset, PhotoRequest, PhotoResult,
};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, json_text};
use crate::tools::object;
use crate::{Permission, ToolDef, ToolHints};

/// Réglages d'appareil communs aux trois outils.
pub(crate) fn lens_props() -> Value {
    let number = |text: &str| json!({ "type": ["number", "string", "null"], "description": text });
    json!({
        "look": { "type": "string", "enum": PhotoPreset::ALL.map(PhotoPreset::name), "description": "Réglage tout prêt : game (net, tout automatique), portrait (85 mm f/1,8, fond flou), landscape (24 mm f/11), cinema (anamorphique 50 mm, 1/48 s)" },
        "focal": number("Focale en mm (24 large, 50 normal, 85 portrait, 200 téléobjectif) ; null = celle du champ de Camera3d"),
        "aperture": number("Ouverture : 1.8 ou \"f/1.8\" ; petit = plus de lumière et fond plus flou ; null = automatique"),
        "shutter": number("Temps de pose : 0.008 ou \"1/125\" ; long = plus de lumière et plus de flou de mouvement ; null = automatique"),
        "iso": number("Sensibilité : 100 à 12800 ; haut = plus de bruit ; null = automatique"),
        "focus": number("Distance nette en mètres ; null = autofocus"),
        "subject": { "type": ["string", "integer"], "description": "Objet à garder net : nom ou ID. Dans photo_capture sans `eye`, l'appareil se place devant lui et le cadre" },
        "focus_at": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2, "description": "Endroit de l'image visé par l'autofocus, 0 à 1 depuis le coin en haut à gauche" },
        "sensor": { "type": "string", "enum": ["full_frame", "super35", "aps_c", "micro_four_thirds", "phone"] },
        "lens": { "type": "string", "enum": ["standard", "wide", "portrait", "telephoto", "anamorphic"] },
        "adaptation": { "type": "string", "enum": ["eye", "camera"], "description": "Exposition automatique : comme l'œil (la nuit reste sombre) ou comme un appareil" },
        "compensation": { "type": "number", "description": "Correction en EV : +1 = deux fois plus clair" },
        "depth_blur": { "type": "boolean", "description": "Flou hors de la distance nette" },
        "motion_blur": { "type": "boolean", "description": "Flou de ce qui bouge pendant la pose" },
        "defects": { "type": "number", "minimum": 0, "maximum": 1, "description": "Défauts de l'objectif : coins sombres, distorsion, franges, reflets" },
        "noise": { "type": "number", "minimum": 0, "maximum": 1, "description": "Bruit du capteur" },
        "shadow_lift": { "type": "number", "minimum": 0, "maximum": 1, "description": "Éclaircit les zones sombres, par exemple une cabine en plein soleil" }
    })
}

/// Heure d'une seule photo.
pub(crate) fn hour_props() -> Value {
    json!({
        "hour": { "type": ["number", "string"], "description": "Heure de cette photo seulement : 0 à 24, ou sunrise, noon, sunset, night (demande un Environment)" }
    })
}

pub(crate) fn def() -> ToolDef {
    let mut props = lens_props();
    if let Value::Object(map) = &mut props {
        map.insert(
            "id".to_owned(),
            json!({ "type": "integer", "minimum": 1, "description": "Caméra (défaut : la première Camera3d)" }),
        );
        map.insert(
            "enabled".to_owned(),
            json!({ "type": "boolean", "description": "false : caméra ordinaire" }),
        );
    }
    ToolDef {
        name: "photo_camera",
        description: "Règle la caméra de la scène comme un vrai appareil photo (composant PhotoCamera) : ouverture, pose, sensibilité, focale, capteur, mise au point, flous, objectif, bruit. Le plus simple : `look` seul. Un réglage donné remplace celui du `look` ; null le rend automatique ; ce qui n'est pas cité ne change pas. Le jeu, les captures et les cinématiques (piste sur PhotoCamera) en tiennent compte. Pour une seule image sans changer la scène : photo_capture, avec les mêmes réglages. Annulable.",
        schema: object(props, &[]),
        permission: Permission::Scenes,
        hints: ToolHints::CHANGE,
    }
}

/// Nombre écrit « 1.8 », « f/1,8 », « 1/125 » ou « 85 mm ».
fn number(key: &str, value: &Value) -> Result<Option<f32>, String> {
    let read = match value {
        Value::Null => return Ok(None),
        Value::Number(n) => n.as_f64(),
        Value::String(text) => {
            let text = text.trim().to_lowercase().replace(',', ".");
            let text = text
                .trim_start_matches("f/")
                .trim_start_matches("iso")
                .trim_end_matches("mm")
                .trim_end_matches(['s', 'm'])
                .trim();
            if text == "auto" {
                return Ok(None);
            }
            match text.split_once('/') {
                Some((a, b)) => (a.trim().parse::<f64>().ok())
                    .zip(b.trim().parse::<f64>().ok())
                    .map(|(a, b)| a / b),
                None => text.parse().ok(),
            }
        }
        _ => None,
    };
    read.filter(|n| n.is_finite() && *n > 0.0)
        .map(|n| Some(n as f32))
        .ok_or_else(|| {
            format!(
                "« {key} » : nombre positif, \"f/1.8\", \"1/125\" ou null attendu, reçu {value}"
            )
        })
}

/// Réglages demandés par-dessus `base` ; `None` si l'appel n'en cite aucun.
fn asked(args: &Map<String, Value>, base: PhotoCamera) -> Result<Option<PhotoCamera>, String> {
    let known = lens_props();
    let cited = |key: &&String| known.get(key.as_str()).is_some() || *key == "enabled";
    if args.keys().filter(cited).count() == 0 {
        return Ok(None);
    }
    let mut camera = match args.get("look") {
        None | Some(Value::Null) => base,
        Some(v) => PhotoPreset::parse(v.as_str().unwrap_or_default())?.camera(),
    };
    for (key, field) in [
        ("focal", &mut camera.focal),
        ("aperture", &mut camera.aperture),
        ("shutter", &mut camera.shutter),
        ("iso", &mut camera.iso),
        ("focus", &mut camera.focus),
    ] {
        if let Some(value) = args.get(key) {
            *field = number(key, value)?;
        }
    }
    // Le reste a la forme du composant, qui dit lui-même ce qui ne va pas.
    let mut value = serde_json::to_value(&camera).map_err(|e| e.to_string())?;
    for key in [
        "enabled",
        "focus_at",
        "sensor",
        "lens",
        "adaptation",
        "compensation",
        "depth_blur",
        "motion_blur",
        "defects",
        "noise",
        "shadow_lift",
    ] {
        if let Some(given) = args.get(key).filter(|v| !v.is_null()) {
            value[key] = given.clone();
        }
    }
    serde_json::from_value(value)
        .map(Some)
        .map_err(|e| format!("réglage de l'appareil photo invalide : {e}"))
}

/// Objet nommé ou numéroté dans `subject`.
fn subject(world: &mut World, args: &Map<String, Value>) -> Result<Option<String>, String> {
    let Some(wanted) = args.get("subject").filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    let mut query = world.query::<(&EntityId, &Name)>();
    let mut names = Vec::new();
    for (id, name) in query.iter(world) {
        if wanted.as_u64() == Some(id.0) || wanted.as_str() == Some(name.0.as_str()) {
            return Ok(Some(name.0.clone()));
        }
        names.push(format!("{} ({})", name.0, id.0));
    }
    names.sort_unstable();
    names.truncate(20);
    Err(format!(
        "sujet {wanted} introuvable parmi les objets nommés ; existants : {}",
        names.join(", ")
    ))
}

/// Heure d'une photo, dite en mots ou en nombre.
fn hour_of(env: &Environment, wanted: &Value) -> Result<f32, String> {
    if let Some(hour) = wanted.as_f64() {
        return Ok((hour as f32).rem_euclid(24.0));
    }
    let height = |hour: f32| {
        Environment {
            time_of_day: hour,
            ..env.clone()
        }
        .sun_height()
    };
    let minutes = (0..24 * 60).map(|m| m as f32 / 60.0);
    // Soleil à 4 degrés : bas et chaud, encore au-dessus de l'horizon.
    let low = 4f32.to_radians().sin();
    let crossing = |rising: bool| {
        minutes
            .clone()
            .find(|&h| {
                let (now, next) = (height(h), height(h + 1.0 / 60.0));
                if rising {
                    now < low && next >= low
                } else {
                    now >= low && next < low
                }
            })
            .ok_or_else(|| {
                "le soleil ne passe pas l'horizon ce jour-là : donnez une heure".to_owned()
            })
    };
    let most = |sign: f32| {
        minutes
            .clone()
            .max_by(|a, b| (sign * height(*a)).total_cmp(&(sign * height(*b))))
            .unwrap_or(12.0)
    };
    match wanted.as_str().unwrap_or_default() {
        "sunset" => crossing(false),
        "sunrise" => crossing(true),
        "noon" => Ok(most(1.0)),
        "night" => Ok(most(-1.0)),
        _ => Err(format!(
            "« hour » : nombre de 0 à 24, sunrise, noon, sunset ou night attendu, reçu {wanted}"
        )),
    }
}

/// Heure de la scène à remettre après une photo.
pub(crate) struct Prepared(Option<(Entity, Environment)>);

impl ToolContext<'_> {
    fn first_camera(&mut self) -> Option<Entity> {
        let world = &mut self.engine.world;
        world
            .query::<(Entity, &Camera3d)>()
            .iter(world)
            .next()
            .map(|(e, _)| e)
    }

    /// Pose l'appareil demandé et l'heure de la photo. [`Self::finish_photo`] remet tout.
    pub(crate) fn prepare_photo(&mut self, args: &Map<String, Value>) -> Result<Prepared, String> {
        let base = self
            .first_camera()
            .and_then(|e| self.engine.world.get::<PhotoCamera>(e).cloned())
            .unwrap_or_default();
        let camera = asked(args, base)?;
        let subject = subject(&mut self.engine.world, args)?;
        let world = &mut self.engine.world;
        if let Some(mut camera) = camera {
            let frame = subject.is_some() && !args.contains_key("eye");
            if let Some(name) = subject {
                camera.focus_on = name;
                camera.focus = None;
            }
            world.insert_resource(PhotoRequest { camera, frame });
        }
        let mut hour = None;
        if let Some(wanted) = args.get("hour").filter(|v| !v.is_null()) {
            let found = world
                .query::<(Entity, &Environment)>()
                .iter(world)
                .next()
                .map(|(e, env)| (e, env.clone()));
            let Some((entity, env)) = found else {
                world.remove_resource::<PhotoRequest>();
                return Err(
                    "« hour » demande un ciel : ajoutez-en un avec set_sky ou set_time_of_day"
                        .to_owned(),
                );
            };
            match hour_of(&env, wanted) {
                Ok(time_of_day) => {
                    if let Some(mut own) = world.get_mut::<Environment>(entity) {
                        own.time_of_day = time_of_day;
                    }
                }
                Err(e) => {
                    world.remove_resource::<PhotoRequest>();
                    return Err(e);
                }
            }
            hour = Some((entity, env));
        }
        Ok(Prepared(hour))
    }

    /// Remet l'heure de la scène et rend les réglages utilisés, s'il y en a.
    pub(crate) fn finish_photo(&mut self, prepared: Prepared) -> Option<PhotoResult> {
        let world = &mut self.engine.world;
        world.remove_resource::<PhotoRequest>();
        if let Some((entity, env)) = prepared.0
            && let Some(mut own) = world.get_mut::<Environment>(entity)
        {
            *own = env;
        }
        world.remove_resource::<PhotoResult>()
    }

    pub(crate) fn photo_camera(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let entity = match args.get("id").and_then(Value::as_u64) {
            Some(id) => se_ecs::find_entity(&mut self.engine.world, EntityId(id))
                .filter(|e| self.engine.world.get::<Camera3d>(*e).is_some())
                .ok_or_else(|| format!("l'entité {id} n'est pas une caméra 3D (Camera3d)"))?,
            None => self
                .first_camera()
                .ok_or("aucune Camera3d dans la scène : créez-en une avec create_entity")?,
        };
        let world = &mut self.engine.world;
        let id = *world
            .get::<EntityId>(entity)
            .ok_or("cette caméra n'a pas d'identifiant")?;
        let before = world.get::<PhotoCamera>(entity).cloned();
        let mut camera = asked(args, before.unwrap_or_default())?.ok_or(
            "aucun réglage donné : `look` (game, portrait, landscape, cinema), focal, aperture, shutter, iso…",
        )?;
        if let Some(name) = subject(world, args)? {
            camera.focus_on = name;
            camera.focus = None;
        }
        let value = serde_json::to_value(&camera).map_err(|e| e.to_string())?;
        self.execute(
            client,
            "photo_camera",
            Command::SetComponent {
                id,
                name: "PhotoCamera".to_owned(),
                value: value.clone(),
            },
        )?;
        let auto: Vec<&str> = [
            ("ouverture", camera.aperture),
            ("pose", camera.shutter),
            ("sensibilité", camera.iso),
        ]
        .iter()
        .filter(|(_, v)| v.is_none())
        .map(|(n, _)| *n)
        .collect();
        let summary = if auto.is_empty() {
            "appareil photo réglé, exposition manuelle : elle ne s'adapte pas".to_owned()
        } else {
            format!("appareil photo réglé, automatique : {}", auto.join(", "))
        };
        Ok((
            vec![json_text(&json!({ "id": id.0, "PhotoCamera": value }))],
            summary,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn photographers_notation_is_read() {
        let read = |v: Value| number("x", &v).unwrap();
        assert_eq!(read(json!("f/1,8")), Some(1.8));
        assert_eq!(read(json!("1/125")), Some(0.008));
        assert_eq!(read(json!("85 mm")), Some(85.0));
        assert_eq!(read(json!("ISO 400")), Some(400.0));
        assert_eq!(read(json!("auto")), None);
        assert_eq!(read(Value::Null), None);
        assert!(
            number("iso", &json!("beaucoup"))
                .unwrap_err()
                .contains("beaucoup")
        );
    }

    #[test]
    fn a_given_setting_replaces_the_one_of_the_look() {
        let args = json!({ "look": "portrait", "aperture": "f/4", "iso": null });
        let camera = asked(args.as_object().unwrap(), PhotoCamera::default())
            .unwrap()
            .unwrap();
        assert_eq!((camera.focal, camera.aperture), (Some(85.0), Some(4.0)));
        let none = json!({ "width": 100 });
        assert_eq!(asked(none.as_object().unwrap(), camera).unwrap(), None);
    }

    #[test]
    fn sunset_is_when_the_sun_is_low_in_the_evening() {
        let env: Environment = serde_json::from_value(json!({})).unwrap();
        let hour = hour_of(&env, &json!("sunset")).unwrap();
        assert!((15.0..22.0).contains(&hour), "{hour}");
        let noon = hour_of(&env, &json!("noon")).unwrap();
        assert!((11.0..14.0).contains(&noon), "{noon}");
        assert!(hour_of(&env, &json!("tea")).is_err());
    }
}
