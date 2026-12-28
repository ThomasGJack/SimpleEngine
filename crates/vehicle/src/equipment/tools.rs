//! Équiper une voiture depuis un script, l'éditeur ou MCP : régler, appuyer sur un bouton, savoir
//! lequel on regarde.

use glam::Vec3;
use se_command::{Command, EntityId};
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{Model3d, Transform3d};
use serde_json::{Map, Value, json};

use super::{Gearbox, VehicleEquipment, Wipers};
use crate::lights::{Beam, Turn, VehicleLights};
use crate::mechanism::{Rig, motion::top_gear};
use crate::seats::vehicle_of;

/// Places, dans l'ordre des tableaux : avant gauche, avant droite, arrière gauche, arrière droite.
const PLACES: [&str; 4] = ["fl", "fr", "rl", "rr"];

fn open(v: &Value, what: &str) -> Result<f32, String> {
    match v {
        Value::Bool(b) => Ok(f32::from(u8::from(*b))),
        #[allow(clippy::cast_possible_truncation)]
        Value::Number(n) => Ok(n.as_f64().unwrap_or_default() as f32),
        _ => Err(format!(
            "« {what} » : nombre de 0 (fermé) à 1 (ouvert) attendu, reçu {v}"
        )),
    }
}

/// Un nombre pour les quatre places, une liste, ou une table `{fl = 1}`.
fn four(old: [f32; 4], v: &Value, what: &str) -> Result<[f32; 4], String> {
    let mut out = old;
    match v {
        Value::Array(list) if list.len() <= 4 => {
            for (slot, v) in out.iter_mut().zip(list) {
                *slot = open(v, what)?;
            }
        }
        Value::Object(map) => {
            for (key, v) in map {
                let i = PLACES.iter().position(|p| p == key).ok_or_else(|| {
                    format!("« {what} » : place « {key} » inconnue ; places : fl, fr, rl, rr")
                })?;
                out[i] = open(v, what)?;
            }
        }
        _ => out = [open(v, what)?; 4],
    }
    Ok(out)
}

impl VehicleEquipment {
    /// Le même, changé par `asked` : un champ absent garde sa valeur. `doors` et `windows`
    /// prennent un nombre, une liste ou `{fl, fr, rl, rr}` ; `switches` et `knobs`, une table
    /// par nom de bouton.
    ///
    /// # Errors
    /// Champ ou valeur inconnus.
    pub fn merged(&self, asked: &Map<String, Value>) -> Result<Self, String> {
        let mut next = self.clone();
        let mut rest = Map::new();
        for (key, v) in asked {
            match (key.as_str(), v) {
                ("doors", v) => next.doors = four(self.doors, v, key)?,
                ("windows", v) => next.windows = four(self.windows, v, key)?,
                ("hood", v) => next.hood = open(v, key)?,
                ("trunk", v) => next.trunk = open(v, key)?,
                ("switches", Value::Object(map)) => {
                    for (name, on) in map {
                        next.switches.retain(|s| s != name);
                        if on.as_bool().ok_or_else(|| {
                            format!("bouton « {name} » : true ou false attendu, reçu {on}")
                        })? {
                            next.switches.push(name.clone());
                        }
                    }
                }
                ("knobs", Value::Object(map)) => {
                    for (name, v) in map {
                        next.knobs.insert(name.clone(), open(v, name)?);
                    }
                }
                _ => {
                    rest.insert(key.clone(), v.clone());
                }
            }
        }
        if !rest.is_empty() {
            let mut all = serde_json::to_value(&next).map_err(|e| e.to_string())?;
            for (key, v) in rest {
                all[key.as_str()] = v;
            }
            next = serde_json::from_value(all).map_err(|e| format!("équipement invalide : {e}"))?;
        }
        next.checked()
    }

    /// Fait ce que fait le bouton `name` d'une vraie voiture : `window_fl` ouvre ou ferme la
    /// vitre, `trunk` le coffre, `start` coupe le moteur… Un bouton sans rôle connu s'allume ou
    /// s'éteint, et le jeu en fait ce qu'il veut. Une molette tourne d'un cran.
    pub fn press(&mut self, name: &str, lights: &mut VehicleLights) {
        let flip = |v: &mut f32| *v = if *v > 0.5 { 0.0 } else { 1.0 };
        let place = |n: &str| PLACES.iter().position(|p| *p == n);
        if let Some(i) = name.strip_prefix("window_").and_then(place) {
            return flip(&mut self.windows[i]);
        }
        if let Some(i) = name.strip_prefix("door_").and_then(place) {
            return flip(&mut self.doors[i]);
        }
        match name {
            "trunk" => return flip(&mut self.trunk),
            "hood" => return flip(&mut self.hood),
            "start" => self.engine = !self.engine,
            "wipers" => {
                self.wipers = match self.wipers {
                    Wipers::Auto | Wipers::Off => Wipers::Pause,
                    Wipers::Pause => Wipers::Slow,
                    Wipers::Slow => Wipers::Fast,
                    Wipers::Fast => Wipers::Off,
                };
            }
            "horn" => self.horn = !self.horn,
            "rear_wiper" => self.rear_wiper = !self.rear_wiper,
            "aids" | "esp" => self.aids = !self.aids,
            "handbrake" => self.parking_brake = !self.parking_brake,
            "hazard" => {
                lights.turn = if lights.turn == Turn::Hazard {
                    Turn::None
                } else {
                    Turn::Hazard
                };
            }
            "lights" => {
                lights.beam = match lights.beam {
                    Beam::Auto | Beam::Off => Beam::Low,
                    Beam::Low => Beam::High,
                    Beam::High => Beam::Auto,
                };
            }
            _ => {
                if let Some(value) = self.knobs.get_mut(name) {
                    *value = if *value > 0.99 {
                        0.0
                    } else {
                        (*value + 0.1).min(1.0)
                    };
                    return;
                }
            }
        }
        if let Some(i) = self.switches.iter().position(|s| s == name) {
            self.switches.remove(i);
        } else {
            self.switches.push(name.to_owned());
        }
    }
}

/// Équipement et boutons d'un véhicule, prêts à lire.
///
/// # Errors
/// `id` n'est pas un véhicule.
pub fn report(world: &mut World, id: EntityId) -> Result<Value, String> {
    let (entity, vehicle, _, _) = vehicle_of(world, id).map_err(|e| e.to_string())?;
    let own = equipment_of(world, entity);
    let rig = rig_of(world, entity);
    let mut value = serde_json::to_value(&own).map_err(|e| e.to_string())?;
    value["controls"] = json!(rig.as_ref().map_or_else(Vec::new, |r| r.controls()));
    value["mechanics"] = json!(rig.as_ref().is_some_and(|r| r.has_engine()));
    if let Some(p) = vehicle.params.real_car() {
        value["gears"] = json!(top_gear(p));
    }
    Ok(value)
}

fn equipment_of(world: &World, entity: Entity) -> VehicleEquipment {
    world
        .get::<VehicleEquipment>(entity)
        .cloned()
        .unwrap_or_default()
}

fn rig_of(world: &World, entity: Entity) -> Option<std::sync::Arc<Rig>> {
    let model = world.get::<Model3d>(entity)?;
    Some(Rig::of_model(&model.model)).filter(|r| !r.is_empty())
}

/// Équipe le véhicule `id` : champs de `asked` ([`VehicleEquipment::merged`]), et `press`, nom
/// d'un bouton à enfoncer.
///
/// # Errors
/// `id` n'est pas un véhicule, champ inconnu, rapport ou bouton absent.
pub fn equip_command(
    world: &mut World,
    id: EntityId,
    asked: &Map<String, Value>,
) -> Result<Command, String> {
    let (entity, vehicle, _, _) = vehicle_of(world, id).map_err(|e| e.to_string())?;
    let old = equipment_of(world, entity);
    let mut asked = asked.clone();
    let press = asked.remove("press").filter(|v| !v.is_null());
    if asked.is_empty() && press.is_none() {
        return Err("rien à changer : donner doors, windows, hood, trunk, wipers, rear_wiper, parking_brake, aids, gearbox, gear, engine, switches, knobs, cutaway, slow_motion ou press".into());
    }
    let mut next = old.merged(&asked)?;
    if next.gearbox == Gearbox::Manual || next.gear != old.gear {
        let Some(p) = vehicle.params.real_car() else {
            return Err(format!(
                "la boîte manuelle demande une voiture réaliste ; le véhicule {id} est de sorte « {} »",
                vehicle.kind().name()
            ));
        };
        let top = top_gear(p);
        if next.gear > top {
            return Err(format!(
                "rapport {} absent : cette boîte a {top} rapports (-1 marche arrière, 0 point mort)",
                next.gear
            ));
        }
    }
    let mut commands = Vec::new();
    if let Some(name) = press {
        let name = name
            .as_str()
            .ok_or("« press » : nom d'un bouton attendu, ex. \"window_fl\"")?;
        let rig = rig_of(world, entity);
        let known = rig.as_ref().map_or_else(Vec::new, |r| r.controls());
        if !known.contains(&name) {
            return Err(format!(
                "bouton « {name} » absent de ce modèle ; boutons : {}",
                if known.is_empty() {
                    "aucun".to_owned()
                } else {
                    known.join(", ")
                }
            ));
        }
        let knob = rig
            .iter()
            .flat_map(|r| &r.items)
            .any(|i| i.name.ends_with(&format!("knob_{name}")));
        if knob {
            next.knobs.entry(name.to_owned()).or_insert(0.5);
        }
        let before = world
            .get::<VehicleLights>(entity)
            .copied()
            .unwrap_or_default();
        let mut lights = before;
        next.press(name, &mut lights);
        next = next.checked()?;
        if lights != before {
            commands.push(Command::SetComponent {
                id,
                name: "VehicleLights".into(),
                value: serde_json::to_value(lights).map_err(|e| e.to_string())?,
            });
        }
    }
    commands.push(Command::SetComponent {
        id,
        name: "VehicleEquipment".into(),
        value: serde_json::to_value(&next).map_err(|e| e.to_string())?,
    });
    Ok(Command::Batch {
        label: format!("équipement du véhicule {id}"),
        commands,
    })
}

/// Commande visée depuis `eye` vers `look` (monde) : un bouton par son nom, sinon une portière
/// (`door_fl`) dont on regarde la poignée. `None` : rien à portée.
///
/// # Errors
/// `id` n'est pas un véhicule.
pub fn control_at(
    world: &mut World,
    id: EntityId,
    eye: Vec3,
    look: Vec3,
) -> Result<Option<String>, String> {
    let (entity, ..) = vehicle_of(world, id).map_err(|e| e.to_string())?;
    let (Some(rig), Some(at)) = (rig_of(world, entity), world.get::<Transform3d>(entity)) else {
        return Ok(None);
    };
    let inside = at.matrix().inverse();
    let (eye, look) = (inside.transform_point3(eye), inside.transform_vector3(look));
    let seen = rig.control_at(eye, look).and_then(|item| item.control());
    Ok(seen.map(str::to_owned))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn only_the_asked_fields_change() {
        let e = VehicleEquipment::default()
            .merged(&asked(json!({ "windows": 1, "doors": { "rl": 0.5 }, "gearbox": "manual", "switches": { "sport": true }, "knobs": { "volume": 0.4 } })))
            .unwrap();
        assert_eq!(e.windows, [1.0; 4]);
        assert_eq!(e.doors, [0.0, 0.0, 0.5, 0.0]);
        assert_eq!(e.gearbox, Gearbox::Manual);
        assert!(e.is_on("sport") && (e.knobs["volume"] - 0.4).abs() < 1e-6);
        let e = e
            .merged(&asked(
                json!({ "switches": { "sport": false }, "trunk": true }),
            ))
            .unwrap();
        assert!(!e.is_on("sport") && e.trunk == 1.0 && e.windows[0] == 1.0);
        let wrong = e.merged(&asked(json!({ "doors": { "haut": 1 } })));
        assert!(wrong.unwrap_err().contains("fl, fr, rl, rr"));
        assert!(
            e.merged(&asked(json!({ "toit": 1 })))
                .unwrap_err()
                .contains("toit")
        );
    }

    #[test]
    fn a_button_does_what_it_says() {
        let mut e = VehicleEquipment::default();
        let mut lights = VehicleLights::default();
        e.press("window_fr", &mut lights);
        assert_eq!(e.windows, [0.0, 1.0, 0.0, 0.0]);
        e.press("window_fr", &mut lights);
        assert_eq!(e.windows, [0.0; 4]);
        e.press("hazard", &mut lights);
        assert!(lights.turn == Turn::Hazard && e.is_on("hazard"));
        e.press("hazard", &mut lights);
        assert!(lights.turn == Turn::None && !e.is_on("hazard"));
        e.press("start", &mut lights);
        assert!(!e.engine);
        e.press("ac", &mut lights);
        assert!(e.is_on("ac"));
    }
}
