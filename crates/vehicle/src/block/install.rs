//! Poser un bloc moteur dans un véhicule, puis le modifier pièce par pièce : la même commande pour
//! l'éditeur, les scripts et MCP.

use std::sync::Arc;

use glam::Vec3;
use serde_json::{Map, Value, json};

use se_audio::motor::{EngineSound, check_engine_sound};
use se_command::{Command, EntityId};
use se_ecs::world::World;
use se_ecs::{
    IdAllocator, LocalTransform, Model3d, Name, Parent, SerializedComponents, Transform3d,
};

use super::describe::{BLOCKS, Block, block, describe_engine};
use super::stand::{STAND_PREFIX, stand_path};
use super::{EngineHeat, Family, Figures, changed, title};
use crate::components::Vehicle;
use crate::mechanics::{VehicleMechanics, base_sound};
use crate::params::{VehicleKind, VehicleParams};
use crate::real::RealCarParams;
use crate::seats::vehicle_of;
use crate::workshop::{PartKind, edit::refit_command};

/// Champs acceptés par [`engine_command`].
pub const FIELDS: [&str; 5] = ["describe", "block", "change", "power_kw", "celsius"];

fn set(id: EntityId, name: &str, value: &impl serde::Serialize) -> Result<Command, String> {
    Ok(Command::SetComponent {
        id,
        name: name.into(),
        value: serde_json::to_value(value).map_err(|e| e.to_string())?,
    })
}

fn number(v: &Value, what: &str) -> Result<f32, String> {
    #[allow(clippy::cast_possible_truncation)]
    v.as_f64()
        .map(|n| n as f32)
        .filter(|n| n.is_finite())
        .ok_or_else(|| format!("« {what} » : nombre attendu, reçu {v}"))
}

/// Moteur à pistons que porte le véhicule, tel qu'on le voit et l'entend.
fn current(world: &World, entity: se_ecs::entity::Entity) -> Option<EngineSound> {
    let base = base_sound(world, entity)?;
    let sound = match world.get::<VehicleMechanics>(entity) {
        Some(own) => own.sound(base),
        None => base,
    };
    (!sound.electric()).then_some(sound)
}

/// Sorte de moteur qui convient à `vehicle`.
fn family_of(vehicle: &Vehicle) -> Family {
    match vehicle.kind() {
        VehicleKind::Moto => Family::Moto,
        VehicleKind::Car if vehicle.params.mass() > 5000.0 => Family::Truck,
        _ => Family::Car,
    }
}

/// Ce qu'une demande change : le moteur, son rendement, sa température.
struct Wanted {
    engine: EngineSound,
    /// Banc du nouveau moteur, puissance demandée comprise.
    output: Figures,
    celsius: Option<f32>,
}

/// Pose un moteur dans le véhicule `id`, ou change celui qu'il a ([`FIELDS`]) : `describe` (une
/// phrase), `block` (un bloc tout prêt), `change` (réglages et pièces), `power_kw`, `celsius`
/// (température). Le son, la pièce 3D, la puissance et le poids suivent.
///
/// # Errors
/// Véhicule sans moteur à pistons possible, champ ou valeur inconnus.
pub fn engine_command(
    world: &mut World,
    id: EntityId,
    asked: &Map<String, Value>,
) -> Result<Command, String> {
    let (entity, vehicle, ..) = vehicle_of(world, id).map_err(|e| e.to_string())?;
    if !matches!(vehicle.kind(), VehicleKind::Car | VehicleKind::Moto) {
        return Err(format!(
            "un bloc moteur se pose dans une voiture, un camion ou une moto ; le véhicule {id} est de sorte « {} »",
            vehicle.kind().name()
        ));
    }
    let asked: Map<String, Value> = (asked.iter())
        .filter(|(_, v)| !v.is_null())
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    if let Some(wrong) = asked.keys().find(|k| !FIELDS.contains(&k.as_str())) {
        return Err(format!(
            "champ « {wrong} » inconnu ; champs : {}",
            FIELDS.join(", ")
        ));
    }
    if asked.is_empty() {
        return Err(format!("rien à changer : donner {}", FIELDS.join(", ")));
    }
    let now = current(world, entity);
    let wanted = wanted(&vehicle, now.as_ref(), &asked)?;
    let mut commands = Vec::new();
    if asked.keys().any(|k| k != "celsius") {
        commands.push(set(id, "EngineSound", &wanted.engine)?);
        // Le bloc posé remplace le choix fait dans la mécanique visible.
        if let Some(own) = world.get::<VehicleMechanics>(entity)
            && (own.cylinders > 0 || own.layout.is_some())
        {
            let mut own = own.clone();
            (own.cylinders, own.layout) = (0, None);
            commands.push(set(id, "VehicleMechanics", &own)?);
        }
        let before = now.as_ref().and_then(Figures::of);
        if let Some(c) = powered(world, id, &vehicle, before, &wanted)? {
            commands.push(c);
        }
        if vehicle.kind() == VehicleKind::Moto {
            commands.push(in_frame(world, id, &vehicle, &wanted.engine)?);
        }
    }
    if let Some(celsius) = wanted.celsius {
        commands.push(set(id, "EngineHeat", &EngineHeat::at(celsius))?);
    }
    Ok(Command::Batch {
        label: format!("moteur du véhicule {id} : {}", title(&wanted.engine)),
        commands,
    })
}

fn wanted(
    vehicle: &Vehicle,
    now: Option<&EngineSound>,
    asked: &Map<String, Value>,
) -> Result<Wanted, String> {
    let text = |key: &str| match asked.get(key) {
        None => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.as_str())),
        Some(v) => Err(format!("« {key} » : texte attendu, reçu {v}")),
    };
    let new = match (text("describe")?, text("block")?) {
        (Some(_), Some(_)) => return Err("donner `describe` ou `block`, pas les deux".into()),
        (Some(phrase), None) => Some(describe_engine(phrase, Some(family_of(vehicle)))?),
        (None, Some(name)) => Some(block(name)?),
        (None, None) => None,
    };
    let mut celsius = match asked.get("celsius") {
        Some(v) => Some(number(v, "celsius")?),
        None => None,
    };
    if celsius.is_none() && new.as_ref().is_some_and(|b| b.cold) {
        celsius = Some(super::heat::COLD);
    }
    let (mut engine, mut output) = match (new, now) {
        (Some(b), _) => (b.engine.clone(), b.output()),
        (None, Some(e)) => {
            let calc = Figures::of(e).ok_or("moteur sans cylindres")?;
            (e.clone(), real_output(vehicle, calc))
        }
        (None, None) => {
            return Err(format!(
                "ce véhicule n'a pas de moteur à pistons : lui en poser un d'abord, par `describe` (ex. « un V8 6,2 L avec double sortie sport ») ou `block` ({})",
                BLOCKS.map(|b| b.0).join(", ")
            ));
        }
    };
    if let Some(v) = asked.get("change") {
        let fields = v.as_object().ok_or_else(|| {
            format!("« change » : objet attendu, ex. {{\"supercharger\": 1, \"exhaust\": {{\"outlets\": 2}}}}, reçu {v}")
        })?;
        let old = Figures::of(&engine).ok_or("moteur sans cylindres")?;
        engine = changed(&engine, fields)?;
        let new = Figures::of(&engine)
            .ok_or("un moteur électrique se demande au véhicule, pas au bloc moteur")?;
        // Une préparation gardée : la même part en plus ou en moins que le calcul.
        let tuned = output.power_kw / old.power_kw.max(0.01);
        output = Figures {
            power_kw: new.power_kw * tuned,
            torque_nm: new.torque_nm * tuned,
            ..new
        };
    }
    // Un moteur posé décrit toujours sa ligne : sa cylindrée est alors la vraie.
    engine.exhaust = Some(engine.exhaust_parts());
    if let Some(v) = asked.get("power_kw") {
        let kw = number(v, "power_kw")?;
        if !(1.0..=3000.0).contains(&kw) {
            return Err(format!("{kw} kW : de 1 à 3000 kW (1 ch = 0,736 kW)"));
        }
        output.torque_nm *= kw / output.power_kw.max(0.01);
        output.power_kw = kw;
    }
    Ok(Wanted {
        engine,
        output,
        celsius,
    })
}

/// Puissance que donne aujourd'hui le véhicule ; sans elle, celle du calcul.
fn real_output(vehicle: &Vehicle, calc: Figures) -> Figures {
    match vehicle.params.real_car() {
        Some(p) if p.electric < 0.5 => Figures {
            power_kw: p.power_kw,
            power_rpm: p.power_rpm,
            torque_nm: p.torque_nm,
            torque_rpm: p.torque_rpm,
            ..calc
        },
        _ => calc,
    }
}

/// Donne au véhicule le couple, les régimes et le poids du moteur. `None` : conduite simplifiée,
/// qui n'a pas de moteur.
fn powered(
    world: &mut World,
    id: EntityId,
    vehicle: &Vehicle,
    before: Option<Figures>,
    wanted: &Wanted,
) -> Result<Option<Command>, String> {
    let (e, out) = (&wanted.engine, &wanted.output);
    match &vehicle.params {
        VehicleParams::RealCar(p) => {
            let next = refit_real(p, before, e, out);
            if let Some((name, value, expected)) = next.mistake() {
                return Err(format!(
                    "ce moteur ne va pas dans cette voiture : `{name}` vaudrait {value:.3}, attendu {expected}"
                ));
            }
            let mut vehicle = vehicle.clone();
            vehicle.params = VehicleParams::RealCar(next);
            Ok(Some(set(id, "Vehicle", &vehicle)?))
        }
        VehicleParams::Built(built) => {
            let mut design = built.design.clone();
            let count = design
                .parts
                .iter()
                .filter(|p| p.kind == PartKind::Engine)
                .count();
            if count == 0 {
                return Err(format!(
                    "le véhicule {id} n'a pas de pièce « moteur » : en ajouter une d'abord (vehicle_part)"
                ));
            }
            let share = 1.0 / count as f32;
            for p in &mut design.parts {
                if p.kind != PartKind::Engine {
                    continue;
                }
                let burnt = if e.diesel > 0.3 { 210.0 } else { 270.0 };
                for (name, value) in [
                    ("power_kw", out.power_kw * share),
                    ("redline_rpm", e.redline_rpm),
                    ("electric", 0.0),
                    ("consumption", burnt),
                ] {
                    p.settings.insert(name.into(), value);
                }
                p.mass = Some(out.mass * share);
            }
            let built = Arc::new(design.assemble()?);
            let label = format!("moteur du véhicule {id}");
            refit_command(world, id, built, label).map(Some)
        }
        _ => Ok(None),
    }
}

/// Réglages d'une voiture réaliste avec son nouveau moteur : mêmes roues, même vitesse au même
/// régime de puissance, plus lourde ou plus légère de la différence.
fn refit_real(
    p: &RealCarParams,
    before: Option<Figures>,
    e: &EngineSound,
    out: &Figures,
) -> RealCarParams {
    let heavier = before.map_or(0.0, |b| out.mass - b.mass);
    let litres = e.displacement;
    let ratio = (out.power_rpm / p.power_rpm.max(1.0)).clamp(0.2, 5.0);
    RealCarParams {
        mass: (p.mass + heavier).max(0.5 * p.mass),
        electric: 0.0,
        power_kw: out.power_kw,
        power_rpm: out.power_rpm,
        torque_nm: out.torque_nm,
        torque_rpm: out.torque_rpm,
        idle_rpm: e.idle_rpm,
        redline_rpm: e.redline_rpm,
        // Volant et pièces mobiles : ils grandissent avec la cylindrée.
        engine_inertia: (0.05 + 0.055 * litres).clamp(0.02, 6.0),
        // Pertes et pompage : une quinzaine de newtons-mètres par litre.
        engine_brake: 15.0 * litres + 10.0,
        clutch_torque: p.clutch_torque.max(1.5 * out.torque_nm),
        final_drive: p.final_drive * ratio,
        ..*p
    }
}

/// Moteur dessiné dans le cadre de la moto `id` : un objet attaché, refait à chaque changement.
fn in_frame(
    world: &mut World,
    id: EntityId,
    vehicle: &Vehicle,
    engine: &EngineSound,
) -> Result<Command, String> {
    let model = stand_path(engine, false);
    let old = world
        .query::<(&EntityId, &Parent, &Model3d)>()
        .iter(world)
        .find(|(_, parent, m)| parent.id == id && m.model.starts_with(STAND_PREFIX))
        .map(|(child, _, m)| (*child, m.clone()));
    if let Some((child, mut shown)) = old {
        shown.model = model;
        return set(child, "Model3d", &shown);
    }
    let part = (vehicle.params.built()).and_then(|b| {
        b.design
            .parts
            .iter()
            .find(|p| p.kind == PartKind::Engine)
            .cloned()
    });
    let (at, room) = part.map_or((Vec3::new(0.0, 0.05, 0.0), 0.45), |p| {
        (Vec3::from_array(p.position), p.dims().max_element())
    });
    // Un gros moteur dépasse un peu, sans avaler la roue avant.
    let each = (engine.displacement / engine.cylinders as f32).cbrt();
    let own = 0.42 + 0.34 * each;
    let local = Transform3d {
        translation: at,
        scale: Vec3::splat((1.15 * room / own).clamp(0.45, 1.0)),
        ..Transform3d::IDENTITY
    };
    attached(world, id, local, model, "Moteur")
}

fn attached(
    world: &mut World,
    parent: EntityId,
    local: Transform3d,
    model: String,
    name: &str,
) -> Result<Command, String> {
    let entity = se_ecs::find_entity(world, parent);
    let base = entity
        .and_then(|e| world.get::<Transform3d>(e).copied())
        .unwrap_or(Transform3d::IDENTITY);
    let json = |v: serde_json::Result<Value>| v.map_err(|e| e.to_string());
    let mut c = SerializedComponents::new();
    c.insert(
        "Name".into(),
        json(serde_json::to_value(Name(name.into())))?,
    );
    c.insert(
        "Transform3d".into(),
        // La place exacte vient du lien, dès que l'objet existe.
        json(serde_json::to_value(base))?,
    );
    c.insert(
        "Model3d".into(),
        json(serde_json::to_value(Model3d::new(model)))?,
    );
    let mut link = Parent::new(parent);
    link.local = Some(LocalTransform::D3(local));
    c.insert("Parent".into(), json(serde_json::to_value(link))?);
    let id = world
        .get_resource_or_insert_with(IdAllocator::default)
        .allocate();
    Ok(Command::CreateEntity {
        id: Some(id),
        components: c,
        scene_order: None,
    })
}

/// Pose le moteur seul au sol, avec son échappement : la commande, l'identifiant de l'objet et ce
/// qui a été compris.
///
/// # Errors
/// Phrase ou bloc inconnu.
pub fn stand_command(
    world: &mut World,
    wanted: &str,
    at: Vec3,
    yaw_degrees: f32,
) -> Result<(Command, EntityId, Block), String> {
    let block = if BLOCKS.iter().any(|b| b.0 == wanted) {
        block(wanted)?
    } else {
        describe_engine(wanted, None)?
    };
    let json = |v: serde_json::Result<Value>| v.map_err(|e| e.to_string());
    let mut c = SerializedComponents::new();
    c.insert(
        "Name".into(),
        json(serde_json::to_value(Name(block.title.clone())))?,
    );
    c.insert(
        "Transform3d".into(),
        json(serde_json::to_value(Transform3d {
            translation: at,
            rotation: Vec3::Y * yaw_degrees,
            ..Transform3d::IDENTITY
        }))?,
    );
    let model = Model3d::new(stand_path(&block.engine, true));
    c.insert("Model3d".into(), json(serde_json::to_value(model))?);
    let id = world
        .get_resource_or_insert_with(IdAllocator::default)
        .allocate();
    let command = Command::CreateEntity {
        id: Some(id),
        components: c,
        scene_order: None,
    };
    Ok((command, id, block))
}

/// Moteur du véhicule `id` : nom, réglages, pièces de l'échappement, puissance, température, et ce
/// que mesure le spectre de son bruit.
///
/// # Errors
/// Véhicule inconnu, ou sans moteur à pistons.
pub fn engine_report(world: &mut World, id: EntityId) -> Result<Value, String> {
    let (entity, vehicle, ..) = vehicle_of(world, id).map_err(|e| e.to_string())?;
    let Some(engine) = current(world, entity) else {
        return Err(format!(
            "le véhicule {id} n'a pas de moteur à pistons ; en poser un avec `describe` ou `block`"
        ));
    };
    let mut full = engine.clone();
    full.exhaust = Some(engine.exhaust_parts());
    let calc = Figures::of(&engine).ok_or("moteur sans cylindres")?;
    let out = real_output(&vehicle, calc);
    let plan = crate::mechanism::works::EnginePlan::of_sound(&full);
    let checks: Vec<Value> = [(engine.idle_rpm, 0.0), (0.6 * engine.redline_rpm, 1.0)]
        .into_iter()
        .map(|(rpm, load)| {
            let c = check_engine_sound(&engine, rpm, load);
            json!({
                "rpm": rpm.round(),
                "firing_hz": tidy(c.firing_hz),
                "heard_hz": tidy(c.found.hz),
                "level_db": tidy(c.level_db),
            })
        })
        .collect();
    let simple = !matches!(
        vehicle.params,
        VehicleParams::RealCar(_) | VehicleParams::Built(_)
    );
    let mut value = json!({
        "engine": title(&engine),
        "power_kw": tidy(out.power_kw),
        "power_ch": out.horsepower().round(),
        "power_rpm": out.power_rpm.round(),
        "torque_nm": out.torque_nm.round(),
        "torque_rpm": out.torque_rpm.round(),
        "engine_mass": calc.mass.round(),
        "firing_order": plan.map(|p| p.firing_order()),
        "bank_angle": (engine.rows() == 2).then(|| if engine.layout == se_audio::EngineLayout::V { engine.vee() } else { 180.0 }),
        "celsius": world.get::<EngineHeat>(entity).map_or(90, |h| h.celsius),
        "settings": rounded(serde_json::to_value(&full).map_err(|e| e.to_string())?),
        "sound": checks,
    });
    if simple {
        value["note"] = json!(
            "conduite simplifiée : le son et la pièce 3D suivent le moteur, la vitesse et l'accélération se règlent à part ; vehicle_set_params avec `preset` donne une voiture réaliste"
        );
    }
    Ok(value)
}

fn tidy(v: f32) -> f64 {
    (f64::from(v) * 10.0).round() / 10.0
}

/// Nombres à trois décimales : 0.7 au lieu de 0.699999988.
fn rounded(v: Value) -> Value {
    match v {
        Value::Number(n) if !n.is_i64() && !n.is_u64() => n
            .as_f64()
            .map_or(Value::Null, |f| json!((f * 1000.0).round() / 1000.0)),
        Value::Array(list) => list.into_iter().map(rounded).collect(),
        Value::Object(map) => map.into_iter().map(|(k, v)| (k, rounded(v))).collect(),
        v => v,
    }
}
