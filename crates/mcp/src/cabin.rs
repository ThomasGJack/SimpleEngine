//! Outil MCP `vehicle_cabin` : sièges, toit et volant d'un véhicule, et ce que mesurent les
//! corps assis (crâne sous le toit, mains sur le volant).

use se_command::Command;
use se_vehicle::Cabin;
use se_vehicle::seats::{entity_of, vehicle_of};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, json_text};
use crate::tools::{ToolDef, object};
use crate::vehicle::{arg_entity, to_value};
use crate::{Permission, ToolContext, ToolHints};

/// Définition de l'outil.
#[must_use]
pub fn cabin_tool_defs() -> Vec<ToolDef> {
    let point =
        json!({ "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 });
    vec![ToolDef {
        name: "vehicle_cabin",
        description: "Habitacle du véhicule `id` : comment et où l'on s'y assied. Sans réglage, le lit et mesure chaque occupant : `head_clearance` (m du crâne au toit, négatif s'il le traverse), `hands_to_wheel` (m de chaque paume au volant), `feet_to_floor`, `recline`, `progress` (1 = installé, moins pendant la montée ou la descente). Tout se calcule d'après les dimensions du véhicule ; ne régler que ce qui ne tombe pas juste sur le modèle, en mètres dans le repère du modèle (Y en haut, −Z devant) : `cushions` (dessus du coussin sous les hanches, une position par place, conducteur d'abord), `floor`, `roof` (dessous du toit), `recline` (degrés), `wheel` (centre du volant ou du guidon), `wheel_radius`, `wheel_tilt` (degrés, 0 debout, 90 à plat), `style` (chair, saddle : à califourchon, free : garde l'animation du personnage), `eject_speed` (m/s perdus d'un coup qui éjectent les occupants, 0 jamais). `reset: true` revient au calcul. La montée, la descente et l'éjection s'animent seules, identiques pour tous les joueurs. Le même bloc `[cabin]` s'écrit dans un `.sevehicle`. Annulable.",
        schema: object(
            json!({
                "id": { "type": "integer", "minimum": 1 },
                "style": { "type": "string", "enum": ["chair", "saddle", "free"] },
                "cushions": { "type": "array", "items": point },
                "floor": { "type": "number" },
                "roof": { "type": "number" },
                "recline": { "type": "number", "minimum": -60, "maximum": 60 },
                "wheel": point,
                "wheel_radius": { "type": "number", "minimum": 0.02, "maximum": 1 },
                "wheel_tilt": { "type": "number", "minimum": -20, "maximum": 110 },
                "eject_speed": { "type": "number", "minimum": 0, "maximum": 200 },
                "reset": { "type": "boolean" }
            }),
            &["id"],
        ),
        permission: Permission::Scenes,
        hints: ToolHints::SET,
    }]
}

impl ToolContext<'_> {
    pub(crate) fn vehicle_cabin(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = arg_entity(args, "id")?;
        let (_, mut vehicle, _, _) =
            vehicle_of(&mut self.engine.world, id).map_err(|e| e.to_string())?;
        let mut wanted = args.clone();
        wanted.remove("id");
        let reset = wanted.remove("reset").and_then(|v| v.as_bool()) == Some(true);
        let mut cabin = if reset {
            Cabin::default()
        } else {
            vehicle.cabin.clone()
        };
        if !wanted.is_empty() {
            let mut merged = to_value(&cabin)?;
            if let Some(object) = merged.as_object_mut() {
                object.extend(wanted);
            }
            cabin = serde_json::from_value(merged).map_err(|e| e.to_string())?;
        }
        cabin.validate().map_err(|e| e.to_string())?;
        let changed = cabin != vehicle.cabin;
        if changed {
            vehicle.cabin = cabin;
            self.execute(
                client,
                "vehicle_cabin",
                Command::SetComponent {
                    id,
                    name: "Vehicle".into(),
                    value: to_value(&vehicle)?,
                },
            )?;
        }
        let (_, vehicle, _, seats) =
            vehicle_of(&mut self.engine.world, id).map_err(|e| e.to_string())?;
        let mut places = Vec::new();
        let mut worst: Option<f32> = None;
        for (index, occupant) in seats.occupants.iter().enumerate() {
            let place = vehicle.seat_place(index);
            let at = place.offset;
            let world = &mut self.engine.world;
            let body = occupant
                .and_then(|o| entity_of(world, o))
                .and_then(|e| se_anim::sitting_report(world, e));
            if let Some(room) = body.and_then(|b| b.head_clearance) {
                worst = Some(worst.map_or(room, |w| w.min(room)));
            }
            places.push(json!({
                "seat": index,
                "style": place.space.style,
                "cushion": round3(at + place.space.cushion),
                "floor": round(place.space.floor + at.y),
                "roof": place.space.roof.map(|r| round(r + at.y)),
                "wheel": place.space.wheel.map(|w| json!({
                    "center": round3(at + w.center),
                    "radius": round(w.radius),
                    "tilt": round(w.tilt.to_degrees()),
                })),
                "occupant": occupant.map(|o| o.0),
                "body": body,
            }));
        }
        let value = json!({
            "id": id.0,
            "set": to_value(&vehicle.cabin)?,
            "eject_speed": vehicle.eject_speed().unwrap_or(0.0),
            "seats": places,
        });
        let state = if changed { "réglé" } else { "lu" };
        let note = match worst {
            Some(room) if room < 0.0 => {
                format!(" ; une tête traverse le toit de {:.0} cm", -room * 100.0)
            }
            _ => String::new(),
        };
        Ok((
            vec![json_text(&value)],
            format!("habitacle du véhicule {id} {state}{note}"),
        ))
    }
}

fn round(v: f32) -> f64 {
    (f64::from(v) * 1000.0).round() / 1000.0
}

fn round3(v: glam::Vec3) -> [f64; 3] {
    v.to_array().map(round)
}
