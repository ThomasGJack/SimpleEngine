//! Phase 186 : `light_measure`, luxmètre et luminancemètre. La lumière est suivie exactement,
//! rebond après rebond : le relevé ne dépend ni du préréglage de rendu ni des effets d'image.

use se_ecs::{LightMeter, LightProbeRequest};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, arg_id, json_text};
use crate::tools::object;
use crate::{Permission, ToolContent, ToolDef, ToolHints};

/// Nom de la demande : un outil répond avant le suivant.
const NAME: &str = "outil light_measure";

/// Éclairements connus (lux), pour situer un relevé.
const USUAL: &[(f32, &str)] = &[
    (1.0, "nuit, presque noir"),
    (50.0, "pénombre, couloir la nuit"),
    (300.0, "salon éclairé le soir"),
    (1000.0, "bureau bien éclairé"),
    (5000.0, "pièce en plein jour, près d'une fenêtre"),
    (30_000.0, "dehors, à l'ombre ou sous les nuages"),
];

fn usual(lux: f32) -> &'static str {
    (USUAL.iter())
        .find(|(below, _)| lux < *below)
        .map_or("dehors, en plein soleil", |(_, name)| name)
}

pub(crate) fn def() -> ToolDef {
    let point =
        json!({ "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 });
    ToolDef {
        name: "light_measure",
        description: "Luxmètre et luminancemètre de la scène 3D. Pose le capteur sur un objet (`id` : au milieu de son dessus, par exemple une table) ou sur la surface vue en visant le point `at` depuis `eye` (défaut : la caméra). Renvoie une capture et un JSON : `lux` (lumière reçue), `direct_lux` (venue tout droit du soleil, du ciel et des lampes), `bounce_lux` (venue des rebonds), `luminance` (cd/m² renvoyés vers l'œil), `color`, `uncertainty`, et `usual`, un repère en mots. `normal` pose le capteur en `at`, tourné dans cette direction, sans chercher de surface. Repères : salon le soir 100 à 300 lux, bureau 500, pièce de jour 500 à 5000, dehors 10 000 à 100 000. `width`, `height`, `look_at` règlent la capture ; `image` false = JSON seul. Pour éclairer d'abord : set_time_of_day et light_add. Erreur explicite sans ray tracing matériel.",
        schema: object(
            json!({
                "id": { "type": "integer", "minimum": 1, "description": "Objet sur lequel poser le luxmètre" },
                "at": point,
                "normal": point,
                "eye": point,
                "look_at": point,
                "width": { "type": "integer" },
                "height": { "type": "integer" },
                "image": { "type": "boolean" }
            }),
            &[],
        ),
        permission: Permission::Read,
        hints: ToolHints::READ,
    }
}

fn point(args: &Map<String, Value>, key: &str) -> Result<Option<[f32; 3]>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => serde_json::from_value(v.clone())
            .map(Some)
            .map_err(|_| format!("« {key} » : [x, y, z] attendu, reçu {v}")),
    }
}

impl ToolContext<'_> {
    pub(crate) fn light_measure(&mut self, args: &Map<String, Value>) -> Out {
        let object = match args.get("id") {
            None | Some(Value::Null) => None,
            Some(_) => Some(arg_id(args)?.0),
        };
        let at = point(args, "at")?;
        if object.is_none() && at.is_none() {
            return Err(
                "dire où mesurer : `id` d'un objet (query_entities les liste) ou point `at` [x, y, z]"
                    .to_owned(),
            );
        }
        let request = LightProbeRequest {
            at: at.unwrap_or_default(),
            object,
            normal: point(args, "normal")?,
            eye: point(args, "eye")?,
        };
        let world = &mut self.engine.world;
        let mut meter = world.get_resource_or_insert_with(LightMeter::default);
        meter.read.remove(NAME);
        meter.ask(NAME, request)?;
        let captured = self.call_screenshot(args);
        let mut meter = (self.engine.world)
            .get_resource_mut::<LightMeter>()
            .ok_or("luxmètre perdu pendant la mesure")?;
        let waiting = meter.wanted.remove(NAME).is_some();
        let read = meter.read.remove(NAME);
        let (mut content, _) = captured?;
        let read = match read {
            Some(read) => read?,
            None if waiting => {
                return Err(
                    "aucune mesure : la scène n'a pas d'objet 3D (Model3d) à éclairer".to_owned(),
                );
            }
            None => return Err("le luxmètre n'a rien répondu".to_owned()),
        };
        let words = usual(read.lux);
        let mut value = serde_json::to_value(&read).map_err(|e| e.to_string())?;
        value["usual"] = json!(words);
        content.retain(|c| matches!(c, ToolContent::Png(_)));
        if args.get("image").and_then(Value::as_bool) == Some(false) {
            content.clear();
        }
        content.push(json_text(&value));
        Ok((
            content,
            format!(
                "{:.0} lux ({words}) : {:.0} directs, {:.0} par rebonds ; {:.0} cd/m²",
                read.lux, read.direct_lux, read.bounce_lux, read.luminance
            ),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::usual;

    #[test]
    fn a_reading_is_put_into_words() {
        assert!(usual(0.2).contains("noir"));
        assert!(usual(190.0).contains("soir"));
        assert!(usual(1756.0).contains("jour"));
        assert!(usual(100_000.0).contains("soleil"));
    }
}
