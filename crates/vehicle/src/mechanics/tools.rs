//! Régler et lire la mécanique visible depuis un script, l'éditeur ou MCP : moteur et boîte,
//! vues, pièces démontées ou remplacées, pannes.

use std::collections::BTreeSet;

use se_audio::EngineLayout;
use se_command::{Command, EntityId};
use se_ecs::entity::Entity;
use se_ecs::world::World;
use serde_json::{Map, Value, json};

use super::{
    Faults, Health, VehicleMechanics, base_sound, bench_wheels, car_params, health_of, place, plans,
};
use crate::components::Vehicle;
use crate::equipment::VehicleEquipment;
use crate::mechanism::Part;
use crate::mechanism::works::plan::cage_ratio;
use crate::mechanism::works::{GearPlan, Group, Works};
use crate::params::VehicleParams;
use crate::seats::vehicle_of;

/// Vues toutes prêtes, et ce qu'elles montrent.
pub const VIEWS: [(&str, &str); 5] = [
    ("closed", "la voiture, sans rien montrer"),
    ("hood", "capot ouvert sur le moteur"),
    ("transparent", "carrosserie et carters transparents"),
    ("section", "carters coupés du côté de l'œil"),
    ("exploded", "pièces écartées et nommées"),
];

/// Ralenti d'une vue de l'intérieur quand rien n'est demandé : un tour de moteur en deux secondes.
const SHOWN_PACE: f32 = 0.035;

/// Champs acceptés.
pub const FIELDS: [&str; 20] = [
    "view",
    "cylinders",
    "layout",
    "gears",
    "gear",
    "section",
    "exploded",
    "transparent",
    "focus",
    "labels",
    "flow",
    "slow_motion",
    "bench",
    "remove",
    "refit",
    "replace",
    "faults",
    "repair",
    "gearbox",
    "hood",
];

/// Mots acceptés pour la disposition des cylindres.
const LAYOUTS: [(&str, EngineLayout); 8] = [
    ("en_ligne", EngineLayout::EnLigne),
    ("inline", EngineLayout::EnLigne),
    ("v", EngineLayout::V),
    ("a_plat", EngineLayout::APlat),
    ("flat", EngineLayout::APlat),
    ("boxer", EngineLayout::APlat),
    ("electrique", EngineLayout::Electrique),
    ("electric", EngineLayout::Electrique),
];

fn number(v: &Value, what: &str) -> Result<f32, String> {
    #[allow(clippy::cast_possible_truncation)]
    match v {
        Value::Bool(b) => Ok(f32::from(u8::from(*b))),
        _ => (v.as_f64().map(|n| n as f32))
            .ok_or_else(|| format!("« {what} » : nombre attendu, reçu {v}")),
    }
}

fn whole(v: &Value, what: &str) -> Result<i64, String> {
    #[allow(clippy::cast_possible_truncation)]
    (v.as_i64())
        .or_else(|| v.as_f64().filter(|n| n.fract() == 0.0).map(|n| n as i64))
        .ok_or_else(|| format!("« {what} » : nombre entier attendu, reçu {v}"))
}

fn flag(v: &Value, what: &str) -> Result<bool, String> {
    v.as_bool()
        .ok_or_else(|| format!("« {what} » : true ou false attendu, reçu {v}"))
}

/// Un nom, ou une liste de noms.
fn names(v: &Value, what: &str) -> Result<Vec<String>, String> {
    let one = |v: &Value| {
        v.as_str()
            .map(str::to_owned)
            .ok_or_else(|| format!("« {what} » : nom de pièce attendu, reçu {v}"))
    };
    match v {
        Value::Array(list) => list.iter().map(one).collect(),
        // Une table Luau vide.
        Value::Object(map) if map.is_empty() => Ok(Vec::new()),
        _ => Ok(vec![one(v)?]),
    }
}

fn group_of(name: &str) -> Option<Group> {
    serde_json::from_value(json!(name)).ok()
}

fn group_names() -> Vec<Value> {
    Group::ALL.iter().map(|g| json!(g)).collect()
}

/// Mécanique calculée de `entity`, telle que le jeu la dessine (à la place des roues près).
fn works_of(
    world: &World,
    entity: Entity,
    vehicle: &Vehicle,
    own: &VehicleMechanics,
) -> Option<std::sync::Arc<Works>> {
    let (engine, gears) = plans(vehicle, base_sound(world, entity)?, Some(own))?;
    let p = car_params(vehicle)?;
    Some(Works::shared(engine.as_ref(), &gears, &place(&p, [None; 4], None)).1)
}

/// Nom complet de la pièce `asked` : `piston_2` veut dire `engine.piston_2`.
fn full_name(works: &Works, asked: &str) -> Result<String, String> {
    let known = works.names();
    let found = known
        .iter()
        .find(|n| **n == asked || n.split_once('.').is_some_and(|(_, short)| short == asked));
    if let Some(name) = found {
        return Ok((*name).to_owned());
    }
    let start = asked.rsplit('.').next().unwrap_or(asked);
    let start: String = start.chars().take(3).collect();
    let near: BTreeSet<&str> = known
        .iter()
        .copied()
        .filter(|n| n.contains(&start))
        .take(24)
        .collect();
    let list: Vec<&str> = if near.is_empty() {
        known.iter().copied().take(40).collect()
    } else {
        near.into_iter().collect()
    };
    Err(format!(
        "pièce « {asked} » absente de cette voiture ; pièces : {}…",
        list.join(", ")
    ))
}

/// Règle la mécanique visible du véhicule `id` : seuls les champs présents dans `asked` changent
/// ([`FIELDS`]).
///
/// # Errors
/// `id` n'est pas une voiture, champ, pièce ou valeur inconnus.
#[allow(clippy::too_many_lines)]
pub fn mechanics_command(
    world: &mut World,
    id: EntityId,
    asked: &Map<String, Value>,
) -> Result<Command, String> {
    let (entity, vehicle, _, seats) = vehicle_of(world, id).map_err(|e| e.to_string())?;
    if car_params(&vehicle).is_none() {
        return Err(format!(
            "la mécanique visible est celle des voitures ; le véhicule {id} est de sorte « {} »",
            vehicle.kind().name()
        ));
    }
    let asked: Map<String, Value> = (asked.iter())
        .filter(|(_, v)| !v.is_null())
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    if asked.is_empty() {
        return Err(format!("rien à changer : donner {}", FIELDS.join(", ")));
    }
    if let Some(wrong) = asked.keys().find(|k| !FIELDS.contains(&k.as_str())) {
        return Err(format!(
            "champ « {wrong} » inconnu ; champs : {}",
            FIELDS.join(", ")
        ));
    }
    let old = world.get::<VehicleMechanics>(entity).cloned();
    let mut next = old.clone().unwrap_or_default();
    let old_equipment = world.get::<VehicleEquipment>(entity).cloned();
    let mut own = old_equipment.clone().unwrap_or_default();
    if let Some(v) = asked.get("view") {
        view(v, &mut next, &mut own, seats.driver().is_none())?;
    }
    for (key, v) in &asked {
        match key.as_str() {
            "cylinders" => {
                next.cylinders = u8::try_from(whole(v, key)?)
                    .map_err(|_| "« cylinders » : de 1 à 12 (0 : ceux de la voiture)")?;
            }
            "layout" => {
                let word = v.as_str().unwrap_or_default();
                next.layout = match LAYOUTS.iter().find(|(n, _)| *n == word) {
                    Some((_, layout)) => Some(*layout),
                    None if word == "own" => None,
                    None => {
                        return Err(format!(
                            "disposition {v} inconnue : en_ligne, v, a_plat, electrique, ou own (celle de la voiture)"
                        ));
                    }
                };
                if next.layout == Some(EngineLayout::Electrique) && !asked.contains_key("cylinders")
                {
                    next.cylinders = 0;
                }
            }
            "section" => next.section = flag(v, key)?,
            "exploded" => next.exploded = number(v, key)?,
            "transparent" => own.cutaway = flag(v, key)?,
            "labels" => next.labels = flag(v, key)?,
            "flow" => next.flow = flag(v, key)?,
            "bench" => next.bench = flag(v, key)?,
            "slow_motion" => own.slow_motion = number(v, key)?,
            "hood" => own.hood = number(v, key)?,
            "focus" => {
                let word = v.as_str().unwrap_or_default();
                next.focus = match group_of(word) {
                    Some(group) => Some(group),
                    None if word == "all" => None,
                    None => {
                        return Err(format!(
                            "groupe {v} inconnu ; groupes : all, {}",
                            group_names()
                                .iter()
                                .filter_map(Value::as_str)
                                .collect::<Vec<_>>()
                                .join(", ")
                        ));
                    }
                };
            }
            "gearbox" => {
                own.gearbox = serde_json::from_value(v.clone())
                    .map_err(|_| format!("boîte {v} inconnue : automatic ou manual"))?;
            }
            _ => {}
        }
    }
    if let Some(v) = asked.get("repair")
        && flag(v, "repair")?
    {
        next.faults = Faults::default();
        next.removed.clear();
        next.replaced.clear();
    }
    if let Some(v) = asked.get("faults") {
        faults(v, &mut next.faults)?;
    }
    let mut commands = Vec::new();
    let mut car = vehicle.clone();
    if let Some(v) = asked.get("gears") {
        ratios(v, &mut car, id)?;
        commands.push(set(id, "Vehicle", &car)?);
    }
    next = next.checked()?;
    let touched = ["remove", "refit", "replace"]
        .iter()
        .any(|k| asked.contains_key(*k));
    let gear_known = GearPlan::of(&car_params(&car).unwrap_or_default());
    let reach = |gear: i8| {
        let top = i8::try_from(gear_known.gears.len()).unwrap_or(8);
        if gear > top {
            Err(format!(
                "rapport {gear} absent : cette boîte a {top} rapports (-1 marche arrière, 0 point mort)"
            ))
        } else {
            Ok(())
        }
    };
    reach(next.faults.gear)?;
    if touched {
        parts(world, (entity, &car), &asked, &mut next)?;
        next = next.checked()?;
    }
    let cylinders = base_sound(world, entity).map_or(0, |s| match next.sound(s) {
        s if s.electric() => 0,
        s => s.cylinders as usize,
    });
    if let Some(n) = (next.faults.dead_cylinders.iter()).find(|n| usize::from(**n) > cylinders) {
        return Err(format!(
            "cylindre {n} absent : ce moteur en a {cylinders} (numérotés à partir de 1)"
        ));
    }
    if let Some(v) = asked.get("gear") {
        if car.params.real_car().is_none() {
            return Err(
                "changer de rapport demande une voiture réaliste (vehicle_set_params, preset)"
                    .into(),
            );
        }
        let gear = i8::try_from(whole(v, "gear")?).map_err(|_| "« gear » : de -1 à 8")?;
        reach(gear)?;
        own.gear = gear;
        // Choisir un rapport, c'est prendre le levier.
        own.gearbox = crate::Gearbox::Manual;
    }
    let own = own.checked()?;
    if old.as_ref() != Some(&next) {
        commands.push(set(id, "VehicleMechanics", &next)?);
    }
    if old_equipment.unwrap_or_default() != own {
        commands.push(set(id, "VehicleEquipment", &own)?);
    }
    Ok(Command::Batch {
        label: format!("mécanique du véhicule {id}"),
        commands,
    })
}

fn set(id: EntityId, name: &str, value: &impl serde::Serialize) -> Result<Command, String> {
    Ok(Command::SetComponent {
        id,
        name: name.into(),
        value: serde_json::to_value(value).map_err(|e| e.to_string())?,
    })
}

fn view(
    asked: &Value,
    next: &mut VehicleMechanics,
    own: &mut VehicleEquipment,
    alone: bool,
) -> Result<(), String> {
    let word = asked.as_str().unwrap_or_default();
    let known = VIEWS.map(|(n, _)| n);
    if !known.contains(&word) {
        return Err(format!(
            "vue {asked} inconnue ; vues : {}",
            known.join(", ")
        ));
    }
    let inside = !matches!(word, "closed" | "hood");
    next.section = word == "section";
    next.exploded = f32::from(u8::from(word == "exploded"));
    next.labels = word == "exploded";
    next.focus = None;
    next.flow = false;
    own.cutaway = word == "transparent";
    own.hood = f32::from(u8::from(word == "hood"));
    // Personne au volant : la mécanique tourne quand même, sinon il n'y a rien à voir.
    next.bench = alone && word != "closed";
    if inside && own.slow_motion >= 1.0 {
        own.slow_motion = SHOWN_PACE;
    } else if !inside {
        own.slow_motion = 1.0;
    }
    Ok(())
}

fn faults(asked: &Value, own: &mut Faults) -> Result<(), String> {
    let Some(map) = asked.as_object() else {
        return Err(format!(
            "« faults » : table attendue, ex. {{\"dead_cylinders\": [3], \"belt\": true}}, reçu {asked}"
        ));
    };
    for (key, v) in map {
        match key.as_str() {
            "dead_cylinders" => {
                let list = match v {
                    Value::Array(list) => list.clone(),
                    Value::Object(map) if map.is_empty() => Vec::new(),
                    one => vec![one.clone()],
                };
                own.dead_cylinders = list
                    .iter()
                    .map(|n| {
                        u8::try_from(whole(n, key)?)
                            .map_err(|_| format!("cylindre {n} : numéro de 1 à 12"))
                    })
                    .collect::<Result<_, String>>()?;
            }
            "belt" => own.belt = flag(v, key)?,
            "timing" => own.timing = flag(v, key)?,
            "mount" => own.mount = flag(v, key)?,
            "gear" => {
                own.gear = i8::try_from(whole(v, key)?)
                    .map_err(|_| "rapport en panne : -1 marche arrière, 1 à 8, 0 aucun")?;
            }
            _ => {
                return Err(format!(
                    "panne « {key} » inconnue ; pannes : dead_cylinders (liste), belt, timing, mount, gear"
                ));
            }
        }
    }
    Ok(())
}

/// Change les démultiplications de la boîte.
fn ratios(asked: &Value, car: &mut Vehicle, id: EntityId) -> Result<(), String> {
    let VehicleParams::RealCar(p) = &mut car.params else {
        return Err(format!(
            "la boîte de vitesses se choisit sur une voiture réaliste (vehicle_set_params, preset) ; le véhicule {id} se conduit simplement"
        ));
    };
    let list = asked
        .as_array()
        .filter(|l| (1..=8).contains(&l.len()))
        .ok_or("« gears » : 1 à 8 démultiplications, de la première à la dernière, ex. [3.5, 2.0, 1.37, 1.0, 0.82]")?;
    let mut all = [0.0; 8];
    let mut before = f32::INFINITY;
    for (slot, v) in all.iter_mut().zip(list) {
        let r = number(v, "gears")?;
        if !(0.3..=20.0).contains(&r) || r >= before {
            return Err(format!(
                "démultiplication {r} : de 0,3 à 20, chaque rapport plus petit que le précédent"
            ));
        }
        (*slot, before) = (r, r);
    }
    let own = [
        &mut p.gear_1,
        &mut p.gear_2,
        &mut p.gear_3,
        &mut p.gear_4,
        &mut p.gear_5,
        &mut p.gear_6,
        &mut p.gear_7,
        &mut p.gear_8,
    ];
    for (own, new) in own.into_iter().zip(all) {
        *own = new;
    }
    Ok(())
}

/// Démonte, remonte ou remplace des pièces.
fn parts(
    world: &World,
    (entity, car): (Entity, &Vehicle),
    asked: &Map<String, Value>,
    next: &mut VehicleMechanics,
) -> Result<(), String> {
    let works = works_of(world, entity, car, next).ok_or("cette voiture n'a pas de mécanique")?;
    if let Some(v) = asked.get("refit") {
        if v == &json!("all") {
            next.removed.clear();
            next.replaced.clear();
        } else {
            for name in names(v, "refit")? {
                let name = full_name(&works, &name)?;
                next.removed.retain(|n| *n != name);
                next.replaced.remove(&name);
            }
        }
    }
    if let Some(v) = asked.get("remove") {
        for name in names(v, "remove")? {
            next.removed.push(full_name(&works, &name)?);
        }
    }
    if let Some(v) = asked.get("replace") {
        let map = v.as_object().ok_or_else(|| {
            format!("« replace » : table nom de pièce → modèle .glb attendue, reçu {v}")
        })?;
        for (name, path) in map {
            let path = path
                .as_str()
                .filter(|p| p.ends_with(".glb"))
                .ok_or_else(|| {
                    format!("pièce « {name} » : chemin d'un modèle .glb attendu, reçu {path}")
                })?;
            let name = full_name(&works, name)?;
            next.replaced.insert(name, path.to_owned());
        }
    }
    Ok(())
}

/// Vitesses (tr/min) de chaque arbre, dents comprises.
struct Shafts {
    crank: f32,
    input: f32,
    counter: f32,
    output: f32,
    wheels: [f32; 4],
}

impl Shafts {
    fn of(gears: &GearPlan, crank: f32, gear: i8, wheels: [f32; 4], driven: usize) -> Self {
        let crown = (wheels[driven] + wheels[driven + 1]) * 0.5;
        #[allow(clippy::cast_possible_truncation)]
        let output = crown * gears.last_ratio() as f32;
        #[allow(clippy::cast_possible_truncation)]
        let input = gears.ratio(gear).map_or(crank, |r| output * r as f32);
        let first = gears.input.map_or(1.0, |p| p.high as f32 / p.low as f32);
        Self {
            crank,
            input,
            counter: input / first,
            output,
            wheels,
        }
    }

    /// Vitesse d'une pièce ; `None` : elle ne tourne pas.
    fn part(&self, gears: &GearPlan, part: Part) -> Option<f32> {
        #[allow(clippy::cast_possible_truncation)]
        let last = gears.last_ratio() as f32;
        #[allow(clippy::cast_possible_truncation)]
        let cage = cage_ratio() as f32;
        Some(match part {
            Part::Crank | Part::CrankPulley => self.crank,
            Part::Camshaft(_) => self.crank * 0.5,
            Part::ShaftIn => self.input,
            Part::ShaftCounter => self.counter,
            Part::ShaftOut | Part::Propshaft => self.output,
            Part::Differential => self.output / last,
            Part::Driveshaft(w) => self.wheels[usize::from(w).min(3)],
            Part::InnerRace(w) => self.wheels[usize::from(w).min(3)],
            Part::Cage(w) => self.wheels[usize::from(w).min(3)] * cage,
            _ => return None,
        })
    }
}

/// État de la mécanique du véhicule `id`. `parts` : détail de chaque pièce d'un groupe, ou de
/// toutes avec `all`.
///
/// # Errors
/// `id` n'est pas une voiture, ou groupe inconnu.
pub fn mechanics_report(
    world: &mut World,
    id: EntityId,
    parts: Option<&str>,
) -> Result<Value, String> {
    let (entity, vehicle, state, _) = vehicle_of(world, id).map_err(|e| e.to_string())?;
    let p = car_params(&vehicle).ok_or_else(|| {
        format!(
            "la mécanique visible est celle des voitures ; le véhicule {id} est de sorte « {} »",
            vehicle.kind().name()
        )
    })?;
    let detail = match parts {
        None => None,
        Some("all") => Some(None),
        Some(word) => Some(Some(group_of(word).ok_or_else(|| {
            format!("groupe « {word} » inconnu ; groupes : all, engine, gearbox, differential, exhaust, bearings")
        })?)),
    };
    let own = world
        .get::<VehicleMechanics>(entity)
        .cloned()
        .unwrap_or_default();
    let equipment = world
        .get::<VehicleEquipment>(entity)
        .cloned()
        .unwrap_or_default();
    let sound = base_sound(world, entity).ok_or("cette voiture n'a pas de moteur")?;
    let (engine, gears) =
        plans(&vehicle, sound.clone(), Some(&own)).ok_or("cette voiture n'a pas de mécanique")?;
    let works = works_of(world, entity, &vehicle, &own).ok_or("mécanique absente")?;
    let health = health_of(world, entity);
    let car = &state.car;
    let turning = car.rpm > 1.0 && equipment.engine && !health.has(super::STOPPED);
    let rpm = if turning { car.rpm } else { 0.0 };
    let still = state.speed.abs() < 0.3;
    let spin = if own.bench && still && turning {
        bench_wheels(&p, car.gear, rpm)
    } else {
        car.wheel_speed
    };
    let wheels = spin.map(|w| w * 60.0 / std::f32::consts::TAU);
    let driven = if p.front_drive >= 1.0 { 0 } else { 2 };
    let shafts = Shafts::of(&gears, rpm, car.gear, wheels, driven);
    let tenth = |v: f32| (f64::from(v) * 10.0).round() / 10.0;
    let hundredth = |v: f64| (v * 100.0).round() / 100.0;
    let chosen = own.sound(sound);
    let engine = match &engine {
        None => json!({ "type": "électrique" }),
        Some(e) => json!({
            "type": title(chosen.layout, e.cylinders.len()),
            "cylinders": e.cylinders.len(),
            "layout": chosen.layout,
            "bore_mm": tenth(e.bore * 1000.0),
            "stroke_mm": tenth(e.stroke * 1000.0),
            "displacement_l": hundredth(f64::from(e.displacement())),
            "firing_order": e.firing_order(),
        }),
    };
    let teeth: Vec<Value> = (1..)
        .zip(&gears.gears)
        .map(|(gear, pair)| {
            json!({
                "gear": gear,
                "ratio": gears.ratio(gear).map(hundredth),
                "teeth": pair.map(|p| [p.low, p.high]),
                "missing": health.is_missing(gear),
            })
        })
        .collect();
    let mut out = json!({
        "engine": engine,
        "gearbox": {
            "gear": car.gear,
            // Rapport demandé au levier : la boîte met un instant à le passer.
            "asked_gear": (equipment.gearbox == crate::Gearbox::Manual).then_some(equipment.gear),
            "input_teeth": gears.input.map(|p| [p.low, p.high]),
            "gears": teeth,
            "reverse_ratio": gears.ratio(-1).map(hundredth),
            "final_teeth": [gears.last.low, gears.last.high],
        },
        "rpm": {
            "crankshaft": tenth(shafts.crank),
            "camshaft": tenth(shafts.crank * 0.5),
            "input": tenth(shafts.input),
            "countershaft": tenth(shafts.counter),
            "output": tenth(shafts.output),
            "wheels": shafts.wheels.map(tenth),
        },
        "health": {
            "running": turning,
            "torque_percent": (health.power() * 100.0).round(),
            "power_steering": !health.has(super::HEAVY_STEERING),
            "driveline": !health.has(super::OPEN_DRIVELINE),
            "mounts": !health.has(super::LOOSE_MOUNT),
        },
        "view": {
            "section": own.section,
            "exploded": own.exploded,
            "transparent": equipment.cutaway,
            "focus": own.focus,
            "labels": own.labels,
            "flow": own.flow,
            "bench": own.bench,
            "slow_motion": equipment.slow_motion,
            "hood": equipment.hood,
        },
        "faults": own.faults,
        "removed": own.removed,
        "replaced": own.replaced,
    });
    let mut groups = Map::new();
    let mut list = Vec::new();
    for (item, piece) in works.rig.items.iter().zip(&works.pieces) {
        // Les billes ne se démontent pas une à une.
        if matches!(item.part, Part::Ball(..)) {
            continue;
        }
        let group = json!(piece.group);
        let names = groups
            .entry(group.as_str().unwrap_or_default().to_owned())
            .or_insert_with(|| json!([]));
        if let Some(names) = names.as_array_mut()
            && names.last() != Some(&json!(item.name))
        {
            names.push(json!(item.name));
        } else {
            continue;
        }
        if detail.is_some_and(|only| only.is_none_or(|g| g == piece.group)) {
            let state = part_state(&own, health, &item.name, item.part);
            let mut line = json!({ "name": item.name, "group": group, "state": state });
            if let Some(rpm) = shafts.part(&gears, item.part) {
                line["rpm"] = json!(tenth(rpm));
            }
            list.push(line);
        }
    }
    if detail.is_some() {
        out["parts"] = json!(list);
    } else {
        out["part_names"] = Value::Object(groups);
    }
    Ok(out)
}

/// Un mot sur l'état d'une pièce.
fn part_state(own: &VehicleMechanics, health: Health, name: &str, part: Part) -> &'static str {
    let gear_of = |n: u8| {
        if n == 8 {
            -1
        } else {
            i8::try_from(n + 1).unwrap_or(8)
        }
    };
    if own.lacks(name) {
        "removed"
    } else if (part == Part::Belt && own.faults.belt)
        || (matches!(part, Part::Chain(..)) && own.faults.timing)
        || matches!(part, Part::Gear(n) if health.chipped != 0 && gear_of(n) == health.chipped)
    {
        "broken"
    } else if part.cylinder().is_some_and(|c| own.is_dead(c)) {
        "dead"
    } else if own.replaced.contains_key(name) {
        "replaced"
    } else {
        "ok"
    }
}

fn title(layout: EngineLayout, cylinders: usize) -> String {
    match layout {
        _ if cylinders == 1 => "monocylindre".to_owned(),
        EngineLayout::EnLigne => format!("{cylinders} cylindres en ligne"),
        EngineLayout::V => format!("V{cylinders}"),
        EngineLayout::APlat => format!("{cylinders} cylindres à plat"),
        EngineLayout::Electrique => "électrique".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::VehicleState;
    use crate::file::VehicleType;

    fn car(preset: &str) -> (World, EntityId, Entity) {
        let mut world = World::new();
        let kind = VehicleType::preset(preset).unwrap();
        let mut vehicle = Vehicle::new(crate::VehicleKind::Car);
        vehicle.params = kind.params;
        let id = EntityId(1);
        let entity = world.spawn((id, vehicle, VehicleState::default())).id();
        (world, id, entity)
    }

    fn asked(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    /// Valeur que la commande donnerait au composant `name`.
    fn given(command: &Command, name: &str) -> Option<Value> {
        let Command::Batch { commands, .. } = command else {
            panic!("lot attendu");
        };
        commands.iter().find_map(|c| match c {
            Command::SetComponent { name: n, value, .. } if n == name => Some(value.clone()),
            _ => None,
        })
    }

    #[test]
    fn one_word_opens_a_view_that_turns() {
        let (mut world, id, entity) = car("propulsion");
        let c = mechanics_command(
            &mut world,
            id,
            &asked(json!({ "view": "exploded", "gear": 3 })),
        )
        .unwrap();
        let m = given(&c, "VehicleMechanics").unwrap();
        assert!(m["exploded"] == 1.0 && m["labels"] == true && m["bench"] == true);
        let e = given(&c, "VehicleEquipment").unwrap();
        assert!(e["gear"] == 3 && e["gearbox"] == "manual");
        assert!(e["slow_motion"].as_f64().unwrap() < 0.1);
        world
            .entity_mut(entity)
            .insert(serde_json::from_value::<VehicleMechanics>(m).unwrap());
        let mut state = VehicleState::default();
        (state.car.gear, state.car.rpm) = (3, 1370.0);
        world.entity_mut(entity).insert(state);
        let r = mechanics_report(&mut world, id, None).unwrap();
        assert_eq!(r["engine"]["firing_order"], json!([1, 3, 4, 2]));
        // 1 370 tr/min en troisième (1,37) : l'arbre de sortie fait 1 000 tours.
        let output = r["rpm"]["output"].as_f64().unwrap();
        assert!((output / 1000.0 - 1.0).abs() < 0.01, "{output}");
        assert!((r["rpm"]["input"].as_f64().unwrap() / 1370.0 - 1.0).abs() < 0.01);
    }

    #[test]
    fn parts_come_off_and_go_back() {
        let (mut world, id, entity) = car("propulsion");
        let c = mechanics_command(
            &mut world,
            id,
            &asked(json!({ "remove": ["piston_2", "engine.belt"], "replace": { "flywheel": "models/volant.glb" } })),
        )
        .unwrap();
        let m = given(&c, "VehicleMechanics").unwrap();
        assert_eq!(m["removed"], json!(["engine.belt", "engine.piston_2"]));
        assert!(m["replaced"]["engine.flywheel"] == "models/volant.glb");
        world
            .entity_mut(entity)
            .insert(serde_json::from_value::<VehicleMechanics>(m).unwrap());
        let r = mechanics_report(&mut world, id, Some("engine")).unwrap();
        let state = |name: &str| {
            let list = r["parts"].as_array().unwrap();
            list.iter().find(|p| p["name"] == name).unwrap()["state"].clone()
        };
        assert_eq!(state("engine.piston_2"), "removed");
        assert_eq!(state("engine.rod_2"), "dead");
        assert_eq!(state("engine.flywheel"), "replaced");
        assert_eq!(r["health"]["power_steering"], false);
        let c = mechanics_command(&mut world, id, &asked(json!({ "refit": "all" }))).unwrap();
        assert_eq!(given(&c, "VehicleMechanics").unwrap()["removed"], json!([]));
        let wrong = mechanics_command(&mut world, id, &asked(json!({ "remove": "piston_9" })));
        let wrong = wrong.unwrap_err();
        assert!(wrong.contains("engine.piston_1"), "{wrong}");
    }

    #[test]
    fn engine_gearbox_and_faults_are_checked() {
        let (mut world, id, _) = car("propulsion");
        let mut run = |v: Value| mechanics_command(&mut world, id, &asked(v));
        let c =
            run(json!({ "cylinders": 8, "layout": "v", "gears": [3.2, 1.9, 1.2, 0.8] })).unwrap();
        assert_eq!(given(&c, "VehicleMechanics").unwrap()["layout"], "v");
        assert!(given(&c, "Vehicle").is_some());
        assert!(run(json!({ "cylinders": 13 })).unwrap_err().contains("12"));
        assert!(run(json!({ "gears": [1.0, 2.0] })).is_err());
        assert!(
            run(json!({ "gear": 7 }))
                .unwrap_err()
                .contains("5 rapports")
        );
        assert!(
            run(json!({ "faults": { "dead_cylinders": [6] } }))
                .unwrap_err()
                .contains("en a 4")
        );
        assert!(
            run(json!({ "faults": { "roue": true } }))
                .unwrap_err()
                .contains("belt")
        );
        assert!(run(json!({ "vue": 1 })).unwrap_err().contains("view"));
        assert!(
            run(json!({ "view": "rayons" }))
                .unwrap_err()
                .contains("section")
        );
    }

    #[test]
    fn every_ready_made_car_has_its_mechanics() {
        for (name, _) in crate::PRESETS {
            let (mut world, id, _) = car(name);
            let r =
                mechanics_report(&mut world, id, None).unwrap_or_else(|e| panic!("{name} : {e}"));
            assert!(
                !r["part_names"]["engine"].as_array().unwrap().is_empty(),
                "{name}"
            );
        }
    }
}
