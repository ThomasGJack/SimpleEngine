//! Blocs moteur par MCP : `vehicle_engine` pose un moteur décrit par une phrase, avec sa pièce 3D,
//! sa puissance, son poids et son bruit, puis le modifie pièce par pièce.

use glam::Vec3;
use se_command::{Command, EntityId};
use se_race::RaceCar;
use se_vehicle::block::{BLOCKS, FIELDS, engine_command, engine_report, stand_command};
use se_vehicle::{RealCarParams, Vehicle, seats::vehicle_of};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, json_text};
use crate::tools::{ToolDef, object};
use crate::vehicle::arg_entity;
use crate::{Permission, ToolContext, ToolHints};

/// Réglages de voiture réaliste qui viennent du moteur.
const FROM_ENGINE: [&str; 12] = [
    "mass",
    "electric",
    "power_kw",
    "power_rpm",
    "torque_nm",
    "torque_rpm",
    "idle_rpm",
    "redline_rpm",
    "engine_inertia",
    "engine_brake",
    "clutch_torque",
    "final_drive",
];

/// Définitions des outils.
#[must_use]
pub fn engine_block_tool_defs() -> Vec<ToolDef> {
    vec![ToolDef {
        name: "vehicle_engine",
        description: "Pose un moteur complet dans la voiture, le camion ou la moto `id` : la pièce 3D, la puissance, le couple, le poids et le vrai bruit suivent ensemble. `describe` : une phrase suffit, ex. « un V8 6,2 L avec double sortie sport », « flat-6 3,8 L », « V6 turbo à 60 degrés de 400 ch », « vieux V8 froid sans silencieux », « 6 cylindres diesel turbo de camion » ; ou `block` : un moteur tout prêt. `change` modifie ensuite le moteur pièce par pièce, la puissance est recalculée : cylinders (1 à 16), layout (en_ligne, v, a_plat), bank_angle (angle du V en degrés, 0 = au mieux), firing_order (ex. [1,8,4,3,6,5,7,2], [] = d'usine), cross_plane, displacement (litres), redline_rpm, idle_rpm, turbo, supercharger (compresseur), diesel, wear (usure), roughness, crackle, intake, mechanical (0 à 1), volume, et `exhaust` {header_length (m), header_mm, catalyst_l (litres, 0 = sans), pipe_length (m), pipe_mm, resonator_l, muffler_l (litres, 0 = sans silencieux), muffler_length (m), packing (laine, 0 à 1), outlets (1 ou 2), outlet_mm} ; null remet une valeur d'usine. `power_kw` impose la puissance ; `celsius` la température (froid : ralenti haut et bruit plus rude, il chauffe en roulant). Sans changement, lit le moteur : réglages, puissance, ordre d'allumage, explosions par seconde attendues et mesurées dans le son. Sans `id` : liste les blocs, ou avec `describe` ou `block` et `position` pose le moteur seul au sol, avec son échappement. Le voir dans la voiture : vehicle_mechanics (`view`) ; l'écouter : vehicle_sound (`preview`). Annulable.",
        schema: object(
            json!({
                "id": { "type": "integer", "minimum": 1 },
                "describe": { "type": "string" },
                "block": { "type": "string", "enum": BLOCKS.map(|b| b.0) },
                "change": { "type": "object" },
                "power_kw": { "type": "number", "minimum": 1, "maximum": 3000 },
                "celsius": { "type": "number", "minimum": -40, "maximum": 130 },
                "position": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                "yaw": { "type": "number" }
            }),
            &[],
        ),
        permission: Permission::Scenes,
        hints: ToolHints::SET,
    }]
}

/// Valeur que `command` donne au composant `name`.
fn given<'a>(command: &'a Command, name: &str) -> Option<&'a Value> {
    match command {
        Command::Batch { commands, .. } => commands.iter().rev().find_map(|c| given(c, name)),
        Command::SetComponent { name: n, value, .. } if n == name => Some(value),
        _ => None,
    }
}

fn point(args: &Map<String, Value>) -> Result<Vec3, String> {
    let Some(v) = args.get("position").filter(|v| !v.is_null()) else {
        return Ok(Vec3::ZERO);
    };
    serde_json::from_value::<[f32; 3]>(v.clone())
        .map(Vec3::from_array)
        .map_err(|_| format!("`position` : [x, y, z] attendu, reçu {v}"))
}

impl ToolContext<'_> {
    pub(crate) fn vehicle_engine(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        if args.get("id").is_none_or(Value::is_null) {
            return self.engine_alone(client, args);
        }
        let mut id = arg_entity(args, "id")?;
        if args.get("position").is_some_and(|v| !v.is_null()) {
            return Err("`position` pose un moteur seul, sans `id` ; dans le véhicule, sa place est calculée".into());
        }
        let asked: Map<String, Value> = (args.iter())
            .filter(|(k, v)| FIELDS.contains(&k.as_str()) && !v.is_null())
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let changes = !asked.is_empty();
        if changes {
            let command = engine_command(&mut self.engine.world, id, &asked)?;
            id = self.fit_engine(client, id, command)?;
        }
        let mut value = engine_report(&mut self.engine.world, id)?;
        value["id"] = json!(id.0);
        let name = value["engine"].as_str().unwrap_or("moteur").to_owned();
        let summary = if changes {
            format!(
                "{name} posé dans le véhicule {id} : {} ch",
                value["power_ch"]
            )
        } else {
            format!("moteur du véhicule {id} : {name}")
        };
        Ok((vec![json_text(&value)], summary))
    }

    /// Applique `command`. La voiture d'une course est refaite d'après les réglages de la course :
    /// ce sont eux qui portent le moteur. Rend l'identifiant du véhicule, qui change alors.
    fn fit_engine(
        &mut self,
        client: &str,
        id: EntityId,
        command: Command,
    ) -> Result<EntityId, String> {
        let world = &mut self.engine.world;
        let (entity, ..) = vehicle_of(world, id).map_err(|e| e.to_string())?;
        let racing = world.get::<RaceCar>(entity).filter(|c| !c.traffic);
        let (Some(slot), Some(sound)) = (racing.map(|c| c.slot), given(&command, "EngineSound"))
        else {
            self.execute(client, "vehicle_engine", command)?;
            return Ok(id);
        };
        let mut race = Map::new();
        race.insert("car".into(), json!(slot));
        race.insert("engine".into(), sound.clone());
        let real: Option<RealCarParams> = given(&command, "Vehicle")
            .and_then(|v| serde_json::from_value::<Vehicle>(v.clone()).ok())
            .and_then(|v| v.params.real_car().copied());
        if let Some(p) = real {
            let all = serde_json::to_value(p).map_err(|e| e.to_string())?;
            let tuning: Map<String, Value> = FROM_ENGINE
                .iter()
                .filter_map(|n| Some(((*n).to_owned(), all.get(*n)?.clone())))
                .collect();
            race.insert("tuning".into(), Value::Object(tuning));
        }
        self.race_cars(client, &race)?;
        let world = &mut self.engine.world;
        let id = world
            .query::<(&EntityId, &RaceCar)>()
            .iter(world)
            .find(|(_, c)| c.slot == slot && !c.traffic)
            .map(|(id, _)| *id)
            .ok_or("la voiture a quitté la course")?;
        if let Some(heat) = given(&command, "EngineHeat") {
            let set = Command::SetComponent {
                id,
                name: "EngineHeat".into(),
                value: heat.clone(),
            };
            self.execute(client, "vehicle_engine", set)?;
        }
        Ok(id)
    }

    /// Sans véhicule : la liste des blocs, ou un moteur posé au sol.
    fn engine_alone(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let text = |key: &str| args.get(key).and_then(Value::as_str);
        if ["change", "power_kw", "celsius"]
            .iter()
            .any(|k| args.get(*k).is_some_and(|v| !v.is_null()))
        {
            return Err("`change`, `power_kw` et `celsius` règlent le moteur d'un véhicule : donner son `id`".into());
        }
        let Some(wanted) = text("describe").or_else(|| text("block")) else {
            let blocks: Vec<Value> = BLOCKS
                .iter()
                .map(|(name, family, phrase)| json!({ "block": name, "for": family.label(), "describe": phrase }))
                .collect();
            let value = json!({ "blocks": blocks });
            return Ok((vec![json_text(&value)], "blocs moteur".into()));
        };
        let yaw = args.get("yaw").and_then(Value::as_f64).unwrap_or(0.0) as f32;
        let at = point(args)?;
        let (command, id, block) = stand_command(&mut self.engine.world, wanted, at, yaw)?;
        self.execute(client, "vehicle_engine", command)?;
        let out = block.output();
        let value = json!({
            "id": id.0,
            "engine": block.title,
            "understood": block.understood,
            "power_kw": out.power_kw.round(),
            "power_ch": out.horsepower().round(),
            "torque_nm": out.torque_nm.round(),
            "engine_mass": out.mass.round(),
        });
        let summary = format!("{} posé au sol (entité {id})", block.title);
        Ok((vec![json_text(&value)], summary))
    }
}
