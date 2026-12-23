//! Bateaux et sous-marins par MCP (phase 168) : `vehicle_leak` ouvre et bouche des voies
//! d'eau, `vehicle_sonar` écoute sous l'eau. La flottaison et la stabilité sont dans
//! `vehicle_status` et `vehicle_design`.

use se_vehicle::naval::{Damage, damage_command, status_of};
use se_vehicle::sonar::{Mode, listen};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, json_text};
use crate::tools::{ToolDef, object};
use crate::vehicle::{arg_entity, rounded, to_value};
use crate::{Permission, ToolContext, ToolHints};

/// Définitions des outils.
#[must_use]
pub fn naval_tool_defs() -> Vec<ToolDef> {
    use Permission::{Read, Scenes};
    vec![
        ToolDef {
            name: "vehicle_leak",
            description: "Voie d'eau d'un bateau ou d'un sous-marin `id` : perce la coque (`hole_cm2`, 50 par défaut, 0 bouche le trou), remplit ou vide (`water_percent`) le compartiment `compartment` (0 à l'avant ; sans numéro : tous). L'eau entre selon la vraie loi (racine de la profondeur), court du côté bas, et peut le faire chavirer ou couler ; les pompes (réglage « pump » de la coque) l'évacuent. vehicle_status (`naval`) suit l'inondation. `repair: true` bouche et vide tout. Annulable.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "compartment": { "type": "integer", "minimum": 0, "maximum": 5 },
                    "hole_cm2": { "type": "number", "minimum": 0, "maximum": 10000 },
                    "water_percent": { "type": "number", "minimum": 0, "maximum": 100 },
                    "repair": { "type": "boolean" }
                }),
                &["id"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "vehicle_sonar",
            description: "Écoute depuis le véhicule `id`, muni d'une pièce « sonar » sous l'eau (vehicle_part l'ajoute ; réglages power_db, frequency_khz, beam). `mode` : « active » (défaut) émet et mesure distance, profondeur et vitesse de rapprochement de chaque coque, mais les autres sonars l'entendent (`heard_by`) ; « passive » n'entend que le bruit des navires qui avancent, et ne donne que leur direction. Portée calculée par l'équation du sonar : absorption de l'eau, bruit de la mer selon le vent, taille et orientation de la cible ; le relief du fond cache. `below_m` : eau sous l'antenne ; `under_water: false` : elle est hors de l'eau et n'entend rien.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "mode": { "type": "string", "enum": ["active", "passive"] }
                }),
                &["id"],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
    ]
}

impl ToolContext<'_> {
    pub(crate) fn vehicle_leak(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = arg_entity(args, "id")?;
        let repair = args.get("repair").and_then(Value::as_bool) == Some(true);
        let mut wanted = args.clone();
        wanted.retain(|k, _| k != "id" && k != "repair");
        let mut damage: Damage =
            serde_json::from_value(Value::Object(wanted)).map_err(|e| e.to_string())?;
        if repair {
            damage.hole_cm2.get_or_insert(0.0);
            damage.water_percent.get_or_insert(0.0);
        } else if damage.hole_cm2.is_none() && damage.water_percent.is_none() {
            damage.hole_cm2 = Some(50.0);
        }
        let (command, _, _) = damage_command(&mut self.engine.world, id, damage)?;
        self.execute(client, "vehicle_leak", command)?;
        let naval = status_of(&mut self.engine.world, id)?;
        let value = json!({ "id": id.0, "naval": rounded(to_value(&naval)?) });
        let open = naval
            .compartments
            .iter()
            .filter(|c| c.hole_cm2 > 0.0)
            .count();
        Ok((
            vec![json_text(&value)],
            format!(
                "véhicule {id} : {open} compartiments percés sur {}, {:.0} kg d'eau à bord",
                naval.compartments.len(),
                naval.flooded_kg
            ),
        ))
    }

    pub(crate) fn vehicle_sonar(&mut self, args: &Map<String, Value>) -> Out {
        let id = arg_entity(args, "id")?;
        let mode = Mode::parse(args.get("mode").and_then(Value::as_str).unwrap_or_default())?;
        let report = listen(&mut self.engine.world, id, mode)?;
        let summary = if !report.under_water {
            "antenne hors de l'eau : placer la pièce « sonar » sous la flottaison".to_owned()
        } else {
            format!(
                "{} navires entendus, portée {:.0} m",
                report.contacts.len(),
                report.reach_m
            )
        };
        Ok((vec![json_text(&rounded(to_value(&report)?))], summary))
    }
}
