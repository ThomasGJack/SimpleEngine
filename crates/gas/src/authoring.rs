//! Créer, régler et lire les gaz : les mêmes demandes servent au MCP, à Luau et à l'éditeur, et
//! chacune donne une seule commande annulable.
//!
//! Unités des demandes : bars **au-dessus de l'air ambiant** (comme un manomètre), °C, mètres,
//! litres par minute. Les composants gardent des pascals absolus, des kelvins et des kg.

use bevy_ecs::world::World;
use glam::{DVec3, Quat, Vec3};
use se_command::{Command, EntityId, IdAllocator, MatterLibrary, entity_by_id};
use se_ecs::{
    GasBlast, GasFlame, GasLink, GasPart, GasPiston, GasPump, GasShape, GasShell, GasVolume,
    Transform3d,
};
use se_matter::{GasMix, Library};
use se_physics::{Joint3d, JointKind};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::network::{Cell, Flame};
use crate::shell::{burst_pressure, collapse_pressure};
use crate::system::{GasReport, around, surroundings};

/// Un bar (Pa).
const BAR: f64 = 1e5;
const ZERO_CELSIUS: f64 = 273.15;
/// Un litre par minute (m³/s).
const LITER_PER_MINUTE: f64 = 1.0 / 60_000.0;
/// Modèles intégrés au moteur, dans une boîte de 1 m.
const TANK_MODEL: &str = "@bouteille";
const BALL_MODEL: &str = "@sphere";
const ROD_MODEL: &str = "@cylindre";
const CUBE_MODEL: &str = "@cube";

/// Part d'un gaz dans un mélange.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartRequest {
    /// Nom du gaz, en français ou en anglais.
    pub gas: String,
    /// Part du volume (n'importe quelle échelle : 21 et 79, ou 0,21 et 0,79).
    pub share: Option<f64>,
    /// Masse (kg), au lieu d'une part.
    pub mass: Option<f64>,
}

/// Paroi.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ShellRequest {
    /// Matériau.
    pub material: Option<String>,
    /// Épaisseur (mm).
    pub thickness_mm: Option<f32>,
}

/// Volume de gaz à créer (`id` absent) ou à modifier.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct VolumeRequest {
    /// Entité qui porte ou portera le volume.
    pub id: Option<EntityId>,
    /// Nom affiché dans la hiérarchie.
    pub name: Option<String>,
    /// Modèle de départ : `room`, `tank`, `balloon` ou `cabin`.
    pub kind: Option<String>,
    /// Centre (m).
    pub position: Option<[f64; 3]>,
    /// Taille intérieure X, Y, Z (m).
    pub size: Option<[f32; 3]>,
    /// `box`, `cylinder` ou `sphere`.
    pub shape: Option<GasShape>,
    /// Gaz unique.
    pub gas: Option<String>,
    /// Mélange.
    pub mix: Option<Vec<PartRequest>>,
    /// Gaz ajouté au contenu, en masse.
    pub add: Vec<PartRequest>,
    /// Pression (bars au-dessus de l'air ambiant).
    pub pressure: Option<f64>,
    /// Masse de gaz (kg), au lieu d'une pression.
    pub mass: Option<f64>,
    /// Température (°C).
    pub temperature: Option<f64>,
    /// Chauffage (W).
    pub heating: Option<f32>,
    /// Calorifugé.
    pub insulated: Option<bool>,
    /// Paroi.
    pub shell: Option<ShellRequest>,
    /// `false` : la paroi ne cède jamais.
    pub breakable: Option<bool>,
    /// Peut tomber, rouler, s'envoler.
    pub movable: Option<bool>,
}

/// Pompe.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct PumpRequest {
    /// Litres aspirés par minute.
    pub flow: Option<f64>,
    /// Pression la plus haute (bars).
    pub max_pressure: Option<f64>,
    /// En marche.
    pub on: Option<bool>,
}

/// Ouverture à créer (`id` absent) ou à modifier.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct LinkRequest {
    /// Ouverture existante.
    pub id: Option<EntityId>,
    /// Nom affiché dans la hiérarchie.
    pub name: Option<String>,
    /// Volume de départ.
    pub from: Option<EntityId>,
    /// Volume d'arrivée ; absent : l'air autour.
    pub to: Option<EntityId>,
    /// Place de l'ouverture (m).
    pub position: Option<[f64; 3]>,
    /// Diamètre (m).
    pub diameter: Option<f32>,
    /// Longueur (m).
    pub length: Option<f32>,
    /// Ouverture de la vanne, de 0 à 1.
    pub open: Option<f32>,
    /// Clapet anti-retour.
    pub one_way: Option<bool>,
    /// Pompe.
    pub pump: Option<PumpRequest>,
}

/// Vérin à créer (`id` absent) ou à commander.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct PistonRequest {
    /// Tige existante.
    pub id: Option<EntityId>,
    /// Nom affiché dans la hiérarchie.
    pub name: Option<String>,
    /// Bas du corps du vérin (m).
    pub position: Option<[f64; 3]>,
    /// Sens où sort la tige.
    pub direction: Option<[f32; 3]>,
    /// Diamètre du piston (m).
    pub diameter: Option<f32>,
    /// Diamètre de la tige (m).
    pub rod: Option<f32>,
    /// Course (m).
    pub stroke: Option<f32>,
    /// Volume de gaz qui le pousse.
    pub chamber: Option<EntityId>,
    /// Pression du réseau ou de la pompe (bars).
    pub pressure: Option<f64>,
    /// Débit d'huile (L/min) : le vérin devient hydraulique.
    pub flow: Option<f64>,
    /// 1 sort la tige, −1 la rentre, 0 l'arrête.
    pub drive: Option<f32>,
}

/// Mélange à enflammer.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IgniteRequest {
    /// Volume.
    pub id: EntityId,
}

/// Charge explosive.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BlastRequest {
    /// Nom affiché dans la hiérarchie.
    pub name: Option<String>,
    /// Centre (m).
    pub position: Option<[f64; 3]>,
    /// Masse de TNT de même énergie (kg).
    pub tnt: Option<f32>,
}

/// Commande prête à exécuter.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// Lot annulable en une fois.
    pub command: Command,
    /// Entité créée ou modifiée.
    pub id: EntityId,
    /// Phrase pour l'historique.
    pub summary: String,
}

fn number(name: &str, value: f64, low: f64, high: f64) -> Result<f64, String> {
    if value.is_finite() && (low..=high).contains(&value) {
        Ok(value)
    } else {
        Err(format!(
            "« {name} » = {value} : nombre de {low} à {high} attendu"
        ))
    }
}

fn number32(name: &str, value: f32, low: f64, high: f64) -> Result<f32, String> {
    number(name, f64::from(value), low, high).map(|_| value)
}

/// Position demandée, exacte même loin du centre du monde (phase 113).
fn place_of(p: [f64; 3]) -> Result<DVec3, String> {
    let p = DVec3::from(p);
    if p.is_finite() {
        Ok(p)
    } else {
        Err("« position » contient un nombre infini ou invalide".to_owned())
    }
}

fn point(name: &str, p: [f32; 3]) -> Result<Vec3, String> {
    let p = Vec3::from(p);
    if p.is_finite() {
        Ok(p)
    } else {
        Err(format!("« {name} » contient un nombre infini ou invalide"))
    }
}

fn direction(name: &str, d: [f32; 3]) -> Result<Vec3, String> {
    let d = point(name, d)?.normalize_or_zero();
    if d == Vec3::ZERO {
        Err(format!(
            "« {name} » est nulle : donnez par exemple [0, 1, 0]"
        ))
    } else {
        Ok(d)
    }
}

fn json_of(value: &impl serde::Serialize) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}

fn library(world: &World) -> Result<Library, String> {
    MatterLibrary::of(world).map_err(|e| e.to_string())
}

fn allocate(world: &mut World) -> EntityId {
    world
        .get_resource_or_insert_with(IdAllocator::default)
        .allocate()
}

fn create(id: EntityId, components: Map<String, Value>) -> Command {
    Command::CreateEntity {
        id: Some(id),
        components: components.into_iter().collect(),
        scene_order: None,
    }
}

fn set(id: EntityId, name: &str, value: Value) -> Command {
    Command::SetComponent {
        id,
        name: name.to_owned(),
        value,
    }
}

fn batch(id: EntityId, summary: String, commands: Vec<Command>) -> Plan {
    Plan {
        command: Command::Batch {
            label: summary.clone(),
            commands,
        },
        id,
        summary,
    }
}

fn volume_of(world: &mut World, id: EntityId) -> Result<(GasVolume, Transform3d), String> {
    let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
    let volume = world.get::<GasVolume>(entity).cloned().ok_or_else(|| {
        format!("l'entité {id} n'a pas de composant « GasVolume » : la créer avec gas_volume")
    })?;
    let t = world.get::<Transform3d>(entity).copied();
    Ok((volume, t.unwrap_or_default()))
}

/// Rotation (degrés) qui tourne l'axe `from` vers `to`.
fn turn(from: Vec3, to: Vec3) -> Vec3 {
    let mut t = Transform3d::default();
    let (y, x, z) = Quat::from_rotation_arc(from, to).to_euler(glam::EulerRot::YXZ);
    t.rotation = Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees());
    t.rotation
}

/// Réglages d'un modèle de départ.
struct Preset {
    label: &'static str,
    volume: GasVolume,
    gas: &'static str,
    /// Bars au-dessus de l'air ambiant.
    pressure: f64,
    movable: bool,
    visible: bool,
}

fn preset(kind: &str) -> Result<Preset, String> {
    let shell = |material: &str, thickness: f32| {
        Some(GasShell {
            material: material.to_owned(),
            thickness,
            temperature: None,
        })
    };
    Ok(match kind {
        "room" => Preset {
            label: "Air de la pièce",
            volume: GasVolume::new(GasShape::Box, [4.0, 2.5, 4.0]),
            gas: "air",
            pressure: 0.0,
            movable: false,
            visible: false,
        },
        "cabin" => Preset {
            label: "Cabine",
            volume: GasVolume::new(GasShape::Box, [2.5, 2.0, 6.0]),
            gas: "air",
            pressure: 0.0,
            movable: false,
            visible: false,
        },
        "tank" => Preset {
            label: "Réservoir",
            volume: GasVolume {
                shell: shell("steel", 0.003),
                ..GasVolume::new(GasShape::Cylinder, [0.4, 1.2, 0.4])
            },
            gas: "air",
            pressure: 8.0,
            movable: false,
            visible: true,
        },
        "balloon" => Preset {
            label: "Ballon",
            volume: GasVolume {
                flexible: true,
                shell: shell("rubber", 1.5e-5),
                ..GasVolume::new(GasShape::Sphere, [0.3, 0.3, 0.3])
            },
            gas: "helium_gas",
            pressure: 0.0,
            movable: true,
            visible: true,
        },
        _ => {
            return Err(format!(
                "sorte « {kind} » inconnue ; sortes possibles : room, tank, balloon, cabin"
            ));
        }
    })
}

/// Moles demandées par une liste de gaz : en parts (à multiplier ensuite) ou en masses.
fn mix_of(library: &Library, parts: &[PartRequest]) -> Result<(GasMix, bool), String> {
    let mut mix = GasMix::default();
    let by_mass = parts.iter().any(|p| p.mass.is_some());
    for part in parts {
        let gas = library.gas(&part.gas).map_err(|e| e.to_string())?;
        let moles = match (part.mass, part.share) {
            (Some(mass), None) => number("mass", mass, 0.0, 1e7)? / gas.molar_mass,
            (None, share) if !by_mass => number("share", share.unwrap_or(1.0), 0.0, 1e6)?,
            _ => {
                return Err(format!(
                    "« {} » : donner « share » pour tous les gaz, ou « mass » pour tous",
                    part.gas
                ));
            }
        };
        mix.add(&gas, moles);
    }
    if mix.moles() <= 0.0 {
        return Err("« mix » : au moins un gaz en quantité positive attendu".to_owned());
    }
    Ok((mix, by_mass))
}

fn parts_of(mix: &GasMix) -> Vec<GasPart> {
    mix.parts()
        .iter()
        .map(|(g, n)| GasPart {
            gas: g.id.clone(),
            mass: n * g.molar_mass,
        })
        .collect()
}

fn mix_in(library: &Library, volume: &GasVolume) -> Result<GasMix, String> {
    let mut mix = GasMix::default();
    for part in &volume.contents {
        let gas = library.gas(&part.gas).map_err(|e| e.to_string())?;
        mix.add(&gas, part.mass / gas.molar_mass);
    }
    Ok(mix)
}

/// Remplit le volume d'après la demande. `ambient` : pression autour (Pa).
fn fill(
    volume: &mut GasVolume,
    library: &Library,
    request: &VolumeRequest,
    ambient: f64,
    start: Option<(&str, f64)>,
) -> Result<(), String> {
    let named = match (&request.gas, &request.mix, start) {
        (Some(_), Some(_), _) => {
            return Err("donner « gas » ou « mix », pas les deux".to_owned());
        }
        (Some(gas), None, _) => Some(vec![PartRequest {
            gas: gas.clone(),
            share: Some(1.0),
            mass: None,
        }]),
        (None, Some(mix), _) => Some(mix.clone()),
        (None, None, Some((gas, _))) => Some(vec![PartRequest {
            gas: gas.to_owned(),
            share: Some(1.0),
            mass: None,
        }]),
        (None, None, None) => None,
    };
    let before = mix_in(library, volume)?;
    let old = volume.pressure;
    let (mut mix, exact) = match &named {
        Some(parts) => mix_of(library, parts)?,
        None => (before.clone(), true),
    };
    if request.pressure.is_some() && request.mass.is_some() {
        return Err("donner « pressure » ou « mass », pas les deux".to_owned());
    }
    let wanted = match request.pressure {
        Some(bars) => Some(ambient + number("pressure", bars, -1.1, 2000.0)? * BAR),
        // Un nouveau gaz remplace l'ancien à la même pression.
        None if named.is_some() && !exact && request.mass.is_none() => Some(match start {
            Some((_, bars)) => ambient + bars * BAR,
            None if old > 0.0 => old,
            None => ambient,
        }),
        None => None,
    };
    if let Some(mass) = request.mass {
        let mass = number("mass", mass, 0.0, 1e7)?;
        let now = mix.mass();
        if now <= 0.0 {
            return Err("« mass » : dites aussi de quel gaz (« gas » ou « mix »)".to_owned());
        }
        mix = mix.scaled(mass / now);
    } else if let Some(pressure) = wanted {
        if pressure <= 0.0 {
            mix = GasMix::default();
        } else {
            if mix.moles() <= 0.0 {
                mix.add(&library.gas("air").map_err(|e| e.to_string())?, 1.0);
            }
            mix = mix
                .filled(volume.capacity(), volume.temperature, pressure)
                .map_err(|e| e.to_string())?;
        }
    }
    if !request.add.is_empty() {
        let (extra, by_mass) = mix_of(library, &request.add)?;
        if !by_mass {
            return Err("« add » : donner la masse de chaque gaz ajouté (kg)".to_owned());
        }
        for (gas, n) in extra.parts() {
            mix.add(gas, *n);
        }
    }
    volume.contents = parts_of(&mix);
    let mut cell = Cell::new(mix, volume.temperature, volume.capacity());
    cell.flexible = volume.flexible;
    cell.around = ambient;
    cell.settle();
    volume.pressure = cell.pressure();
    Ok(())
}

/// Prépare la création ou la modification d'un volume de gaz.
///
/// # Errors
/// Gaz inconnu, pression impossible, taille invalide, entité introuvable.
pub fn volume_command(world: &mut World, request: VolumeRequest) -> Result<Plan, String> {
    let library = library(world)?;
    let known = match request.id {
        Some(id) => {
            let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
            let t = world.get::<Transform3d>(entity).copied();
            Some((
                id,
                world.get::<GasVolume>(entity).cloned(),
                t.unwrap_or_default(),
            ))
        }
        None => None,
    };
    let existing = known.as_ref().and_then(|(_, v, _)| v.clone());
    let kind = request.kind.as_deref();
    let start = match (&existing, kind) {
        (Some(_), None) => None,
        (_, kind) => Some(preset(kind.unwrap_or("room"))?),
    };
    let mut volume = match (&existing, &start) {
        (_, Some(start)) => start.volume.clone(),
        (Some(volume), None) => volume.clone(),
        (None, None) => GasVolume::new(GasShape::Box, [1.0; 3]),
    };
    shape_volume(&mut volume, &library, &request)?;

    let mut t = known.as_ref().map(|k| k.2).unwrap_or_default();
    if let Some(p) = request.position {
        t.set_position(place_of(p)?);
    }
    let outside = around(world, t.translation, request.id);
    if volume.burst && (request.pressure.is_some() || request.mass.is_some()) {
        // Remplir un volume éclaté le répare.
        volume.burst = false;
    }
    fill(
        &mut volume,
        &library,
        &request,
        outside.pressure,
        start.as_ref().map(|s| (s.gas, s.pressure)),
    )?;
    let limit = burst_pressure(&volume, &library)?;
    let value = json_of(&volume)?;

    let mut commands = Vec::new();
    let mut body = Map::new();
    let movable = request
        .movable
        .unwrap_or(start.as_ref().is_some_and(|s| s.movable));
    let id = if let Some((id, ..)) = known {
        commands.push(set(id, "GasVolume", value));
        if volume.flexible && request.size.is_some() {
            t.scale = Vec3::from(volume.size);
        }
        if request.position.is_some() || volume.flexible && request.size.is_some() {
            commands.push(set(id, "Transform3d", json_of(&t)?));
        }
        if let Some(name) = &request.name {
            commands.push(set(id, "Name", json!(name)));
        }
        id
    } else {
        let id = allocate(world);
        let start = start.as_ref();
        let label = start.map_or("Volume de gaz", |s| s.label);
        body.insert(
            "Name".into(),
            json!(request.name.as_deref().unwrap_or(label)),
        );
        if start.is_some_and(|s| s.visible) || movable {
            t.scale = Vec3::from(volume.size);
            dress(&mut body, &volume, &library, movable)?;
        }
        body.insert("Transform3d".into(), json_of(&t)?);
        body.insert("GasVolume".into(), value);
        commands.push(create(id, body));
        id
    };
    let mut summary = format!(
        "volume de gaz {id} : {:.4} kg, {:.2} bars au-dessus de l'air",
        volume.mass(),
        (volume.pressure - outside.pressure) / BAR,
    );
    if let Some(limit) = limit {
        summary.push_str(&format!(", cède à {:.3} bars", limit / BAR));
    }
    Ok(batch(id, summary, commands))
}

/// Forme, paroi et température demandées.
fn shape_volume(
    volume: &mut GasVolume,
    library: &Library,
    request: &VolumeRequest,
) -> Result<(), String> {
    volume.shape = request.shape.unwrap_or(volume.shape);
    if let Some(size) = request.size {
        for v in size {
            number32("size", v, 0.005, 2000.0)?;
        }
        volume.size = size;
    }
    if let Some(celsius) = request.temperature {
        volume.temperature = number("temperature", celsius, -270.0, 5000.0)? + ZERO_CELSIUS;
    }
    if let Some(watts) = request.heating {
        volume.heating = number32("heating", watts, -1e9, 1e9)?;
    }
    volume.insulated = request.insulated.unwrap_or(volume.insulated);
    if request.breakable == Some(false) {
        volume.shell = None;
    }
    if let Some(wanted) = &request.shell {
        let shell = volume.shell.get_or_insert(GasShell {
            material: "steel".to_owned(),
            thickness: 0.003,
            temperature: None,
        });
        if let Some(material) = &wanted.material {
            let material = library.material(material).map_err(|e| e.to_string())?;
            shell.material = material.id.clone();
        }
        if let Some(mm) = wanted.thickness_mm {
            shell.thickness = number32("shell.thickness_mm", mm, 1e-3, 1e4)? / 1000.0;
        }
    }
    Ok(())
}

/// Modèle, forme de collision, poids et matière d'un volume visible.
fn dress(
    body: &mut Map<String, Value>,
    volume: &GasVolume,
    library: &Library,
    movable: bool,
) -> Result<(), String> {
    let (model, shape) = match volume.shape {
        GasShape::Box => (
            CUBE_MODEL,
            json!({ "box": { "half_extents": [0.5, 0.5, 0.5] } }),
        ),
        GasShape::Cylinder => (
            TANK_MODEL,
            json!({ "cylinder": { "half_height": 0.5, "radius": 0.5 } }),
        ),
        GasShape::Sphere => (BALL_MODEL, json!({ "sphere": { "radius": 0.5 } })),
    };
    body.insert("Model3d".into(), json!({ "model": model }));
    body.insert("Collider3d".into(), json!({ "shape": shape }));
    let material = volume.shell.as_ref().map_or("steel", |s| &s.material);
    let plan =
        se_matter::plan_object(library, body, material, None, false).map_err(|e| e.to_string())?;
    for (name, value) in plan.components {
        // Une paroi creuse n'étouffe pas les sons comme un bloc plein.
        if name != "AudioOccluder" {
            body.insert(name.to_owned(), value);
        }
    }
    // Le poids est celui de la paroi, réparti dans la forme de collision.
    let thickness = volume.shell.as_ref().map_or(0.002, |s| s.thickness);
    let shell = volume.area() * f64::from(thickness) * plan.physics.density.value;
    if let Some(collider) = body.get_mut("Collider3d").and_then(Value::as_object_mut) {
        collider.insert("density".into(), json!((shell / volume.capacity()) as f32));
    }
    if volume.flexible {
        body.insert(
            "Material3d".into(),
            json!({ "base_color": [0.6, 0.02, 0.03, 1.0], "roughness": 0.25 }),
        );
    }
    body.insert(
        "RigidBody3d".into(),
        json!({ "kind": if movable { "dynamic" } else { "fixed" } }),
    );
    Ok(())
}

/// Point à `along` mètres de `t`, vers son côté +X.
fn side_of(t: &Transform3d, along: f32) -> DVec3 {
    t.position() + (t.quat() * Vec3::X * along).as_dvec3()
}

/// Point de la paroi de `volume` le plus proche de `target`.
fn on_wall(volume: &GasVolume, t: &Transform3d, target: DVec3) -> DVec3 {
    let half = Vec3::from(volume.size) / 2.0;
    let local = t.quat().inverse() * (target - t.position()).as_vec3();
    let share = (local.abs() / half).max_element().max(1e-6);
    t.position() + (t.quat() * (local / share)).as_dvec3()
}

/// Prépare la création ou la modification d'un trou, d'une porte, d'un tuyau ou d'une pompe.
///
/// # Errors
/// Volume introuvable, dimensions invalides, ou ouverture qui ne relie rien.
pub fn link_command(world: &mut World, request: LinkRequest) -> Result<Plan, String> {
    let (mut link, mut t, known) = match request.id {
        Some(id) => {
            let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
            let link = world.get::<GasLink>(entity).copied().ok_or_else(|| {
                format!(
                    "l'entité {id} n'a pas de composant « GasLink » : ce n'est pas une ouverture"
                )
            })?;
            let t = world.get::<Transform3d>(entity).copied();
            (link, t.unwrap_or_default(), true)
        }
        None => (
            GasLink {
                from: None,
                to: None,
                diameter: 0.01,
                length: 0.0,
                open: 1.0,
                one_way: false,
                pump: None,
            },
            Transform3d::default(),
            false,
        ),
    };
    link.from = request.from.or(link.from);
    link.to = request.to.or(link.to);
    if link.from.is_none() && link.to.is_none() {
        return Err("donner « from », « to », ou les deux : une ouverture relie un volume de gaz (gas_volume) à un autre ou à l'air".to_owned());
    }
    if link.from == link.to {
        return Err("« from » et « to » sont le même volume".to_owned());
    }
    if let Some(d) = request.diameter {
        link.diameter = number32("diameter", d, 1e-5, 100.0)?;
    }
    if let Some(l) = request.length {
        link.length = number32("length", l, 0.0, 1e5)?;
    }
    if let Some(open) = request.open {
        link.open = number32("open", open, 0.0, 1.0)?;
    }
    link.one_way = request.one_way.unwrap_or(link.one_way);
    if let Some(pump) = &request.pump {
        let old = link.pump.unwrap_or(GasPump {
            flow: (100.0 * LITER_PER_MINUTE) as f32,
            max_pressure: (8.0 * BAR) as f32,
            on: true,
        });
        link.pump = Some(GasPump {
            flow: match pump.flow {
                Some(f) => (number("pump.flow", f, 0.0, 1e9)? * LITER_PER_MINUTE) as f32,
                None => old.flow,
            },
            max_pressure: match pump.max_pressure {
                Some(p) => (number("pump.max_pressure", p, 0.0, 2000.0)? * BAR) as f32,
                None => old.max_pressure,
            },
            on: pump.on.unwrap_or(old.on),
        });
    }
    let from = link.from.map(|id| volume_of(world, id)).transpose()?;
    let to = link.to.map(|id| volume_of(world, id)).transpose()?;
    let moved = !known || request.position.is_some();
    if moved {
        let center = |v: &Option<(GasVolume, Transform3d)>| v.as_ref().map(|v| v.1.position());
        let (a, b) = (center(&from), center(&to));
        let place = match (request.position, &from, a, b) {
            (Some(p), ..) => place_of(p)?,
            // Entre deux volumes : sur la paroi du premier, face au second.
            (None, Some((v, place)), Some(a), Some(b)) if a != b => on_wall(v, place, b),
            // Vers l'air : au milieu du côté +X.
            (None, Some((v, place)), ..) => on_wall(v, place, side_of(place, 1e4)),
            _ => match &to {
                Some((v, place)) => on_wall(v, place, side_of(place, -1e4)),
                None => DVec3::ZERO,
            },
        };
        t.set_position(place);
        let axis = match (&from, b) {
            (Some((v, place)), None) => outward(v, place, t.position()),
            (Some((_, place)), Some(b)) => (b - place.position()).as_vec3(),
            (None, Some(b)) => (b - t.position()).as_vec3(),
            (None, None) => Vec3::Z,
        };
        t.rotation = turn(Vec3::Z, axis.normalize_or(Vec3::Z));
    }
    let what = match (link.pump.is_some(), link.length > 2.0 * link.diameter) {
        (true, _) => "Pompe",
        (false, true) => "Tuyau",
        (false, false) => "Ouverture",
    };
    let value = json_of(&link)?;
    let name = |id: Option<EntityId>| id.map_or("l'air".to_owned(), |i| i.to_string());
    let summary = format!(
        "{} de {} mm entre {} et {}, ouverte à {:.0} %",
        what.to_lowercase(),
        link.diameter * 1000.0,
        name(link.from),
        name(link.to),
        link.open * 100.0
    );
    let mut commands = Vec::new();
    let id = if let Some(id) = request.id {
        commands.push(set(id, "GasLink", value));
        if moved {
            commands.push(set(id, "Transform3d", json_of(&t)?));
        }
        if let Some(name) = &request.name {
            commands.push(set(id, "Name", json!(name)));
        }
        id
    } else {
        let id = allocate(world);
        let mut body = Map::new();
        body.insert(
            "Name".into(),
            json!(request.name.as_deref().unwrap_or(what)),
        );
        body.insert("Transform3d".into(), json_of(&t)?);
        body.insert("GasLink".into(), value);
        // Percée dans un réservoir qui bouge, l'ouverture le suit.
        if let Some(parent) = link.from.filter(|p| is_body(world, *p)) {
            body.insert("Parent".into(), json!({ "id": parent }));
        }
        commands.push(create(id, body));
        id
    };
    Ok(batch(id, summary, commands))
}

fn is_body(world: &mut World, id: EntityId) -> bool {
    entity_by_id(world, id).is_ok_and(|e| world.get::<se_physics::RigidBody3d>(e).is_some())
}

/// Direction vers dehors de la paroi la plus proche de `p`.
fn outward(volume: &GasVolume, t: &Transform3d, p: DVec3) -> Vec3 {
    let half = Vec3::from(volume.size) / 2.0;
    let local = t.quat().inverse() * (p - t.position()).as_vec3();
    let q = local / half;
    let side = match volume.shape {
        GasShape::Sphere => q,
        GasShape::Cylinder if q.y.abs() < q.x.hypot(q.z) => Vec3::new(q.x, 0.0, q.z),
        GasShape::Cylinder => Vec3::Y * q.y,
        GasShape::Box => {
            let axis = q.abs().max_position();
            Vec3::AXES[axis] * q[axis]
        }
    };
    t.quat() * side
}

/// Prépare un vérin (corps fixe, tige mobile et glissière) ou change ses réglages.
///
/// # Errors
/// Dimensions invalides, chambre introuvable, entité sans vérin.
pub fn piston_command(world: &mut World, request: PistonRequest) -> Result<Plan, String> {
    let mut piston = match request.id {
        Some(id) => {
            let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
            world.get::<GasPiston>(entity).copied().ok_or_else(|| {
                format!("l'entité {id} n'a pas de composant « GasPiston » : ce n'est pas la tige d'un vérin")
            })?
        }
        None => GasPiston {
            diameter: 0.05,
            rod: 0.02,
            stroke: 0.3,
            chamber: None,
            pressure: (6.0 * BAR) as f32,
            flow: None,
            drive: 1.0,
            force: 0.0,
        },
    };
    if request.id.is_some()
        && [
            request.position.is_some(),
            request.direction.is_some(),
            request.diameter.is_some(),
            request.rod.is_some(),
            request.stroke.is_some(),
        ]
        .contains(&true)
    {
        return Err("un vérin posé garde sa place et ses dimensions : le supprimer et en créer un autre ; « pressure », « flow », « drive » et « chamber » se changent".to_owned());
    }
    if let Some(d) = request.diameter {
        piston.diameter = number32("diameter", d, 0.002, 5.0)?;
        piston.rod = piston.diameter * 0.4;
    }
    if let Some(rod) = request.rod {
        piston.rod = number32("rod", rod, 0.001, f64::from(piston.diameter) * 0.95)?;
    }
    if let Some(stroke) = request.stroke {
        piston.stroke = number32("stroke", stroke, 0.01, 50.0)?;
    }
    if let Some(chamber) = request.chamber {
        volume_of(world, chamber)?;
        piston.chamber = Some(chamber);
    }
    if let Some(bars) = request.pressure {
        piston.pressure = (number("pressure", bars, 0.0, 2000.0)? * BAR) as f32;
    }
    if let Some(flow) = request.flow {
        piston.flow = Some((number("flow", flow, 0.0, 1e6)? * LITER_PER_MINUTE) as f32);
    }
    if let Some(drive) = request.drive {
        piston.drive = number32("drive", drive, -1.0, 1.0)?;
    }
    let force = |out: bool| f64::from(piston.pressure) * piston.area(out);
    let summary = match piston.chamber {
        Some(c) => format!(
            "vérin de {} mm poussé par le volume {c}",
            piston.diameter * 1000.0
        ),
        None => format!(
            "vérin de {} mm à {:.1} bars : {:.0} N en poussant, {:.0} N en tirant",
            piston.diameter * 1000.0,
            f64::from(piston.pressure) / BAR,
            force(true),
            force(false)
        ),
    };
    if let Some(id) = request.id {
        let mut commands = vec![set(id, "GasPiston", json_of(&piston)?)];
        if let Some(name) = &request.name {
            commands.push(set(id, "Name", json!(name)));
        }
        return Ok(batch(id, summary, commands));
    }
    let base = place_of(request.position.unwrap_or_default())?;
    let axis = direction("direction", request.direction.unwrap_or([0.0, 1.0, 0.0]))?;
    let rotation = turn(Vec3::Y, axis);
    let library = library(world)?;
    let (body_id, rod_id) = (allocate(world), allocate(world));
    let name = request.name.as_deref().unwrap_or("Vérin");
    let outer = piston.diameter * 1.2;
    let length = piston.stroke + piston.diameter;
    let body = part(
        &library,
        format!("{name} (corps)"),
        Transform3d {
            rotation,
            scale: Vec3::new(outer, length, outer),
            ..Transform3d::at(base + (axis * length / 2.0).as_dvec3())
        },
        "fixed",
    )?;
    // La tige dépasse d'un quart de diamètre une fois rentrée.
    let lip = piston.diameter * 0.25;
    let mut rod = part(
        &library,
        name.to_owned(),
        Transform3d {
            rotation,
            scale: Vec3::new(piston.rod, length, piston.rod),
            ..Transform3d::at(base + (axis * (length / 2.0 + lip)).as_dvec3())
        },
        "dynamic",
    )?;
    let mut joint = Joint3d::new(JointKind::Slider, Some(body_id));
    joint.axis = Vec3::Y;
    joint.limits = Some([0.0, piston.stroke]);
    rod.insert("Joints3d".into(), json!({ "links": [json_of(&joint)?] }));
    rod.insert("GasPiston".into(), json_of(&piston)?);
    Ok(batch(
        rod_id,
        summary,
        vec![create(body_id, body), create(rod_id, rod)],
    ))
}

/// Cylindre d'acier plein.
fn part(
    library: &Library,
    name: String,
    t: Transform3d,
    kind: &str,
) -> Result<Map<String, Value>, String> {
    let mut body = Map::new();
    body.insert("Name".into(), json!(name));
    body.insert("Transform3d".into(), json_of(&t)?);
    body.insert("Model3d".into(), json!({ "model": ROD_MODEL }));
    body.insert(
        "Collider3d".into(),
        json!({ "shape": { "cylinder": { "half_height": 0.5, "radius": 0.5 } } }),
    );
    let plan =
        se_matter::plan_object(library, &body, "steel", None, false).map_err(|e| e.to_string())?;
    for (name, value) in plan.components {
        if name != "AudioOccluder" {
            body.insert(name.to_owned(), value);
        }
    }
    body.insert("RigidBody3d".into(), json!({ "kind": kind }));
    Ok(body)
}

/// Prépare l'étincelle qui enflamme un volume.
///
/// # Errors
/// Volume introuvable ou mélange qui ne peut pas brûler : le message dit pourquoi.
pub fn ignite_command(world: &mut World, request: IgniteRequest) -> Result<Plan, String> {
    let id = request.id;
    let library = library(world)?;
    let (mut volume, _) = volume_of(world, id)?;
    let mix = mix_in(&library, &volume)?;
    let flame = Flame::light(&mix, &library, volume.capacity(), volume.temperature)
        .ok_or_else(|| format!("le volume {id} ne s'enflamme pas : {}", why_not(&mix)))?;
    volume.flame = Some(GasFlame {
        burnt: flame.burnt,
        yield_share: flame.kept,
        expansion: flame.expansion,
    });
    let summary = format!("étincelle dans le volume {id}");
    let command = set(id, "GasVolume", json_of(&volume)?);
    Ok(batch(id, summary, vec![command]))
}

fn why_not(mix: &GasMix) -> String {
    match mix.flammability() {
        None => "aucun gaz combustible (méthane, propane, hydrogène…)".to_owned(),
        Some((share, lower, _)) if share < lower => format!(
            "{:.1} % de combustible, il en faut au moins {:.1} %",
            share * 100.0,
            lower * 100.0
        ),
        Some((share, _, upper)) => format!(
            "{:.1} % de combustible pour {:.1} % d'oxygène : trop riche ou sans air (au plus {:.1} % dans l'air)",
            share * 100.0,
            mix.oxygen() / mix.moles() * 100.0,
            upper * 100.0
        ),
    }
}

/// Prépare une charge explosive qui part au premier tick de jeu.
///
/// # Errors
/// Masse ou position invalide.
pub fn blast_command(world: &mut World, request: BlastRequest) -> Result<Plan, String> {
    let tnt = number32("tnt", request.tnt.unwrap_or(1.0), 1e-4, 1e6)?;
    let at = place_of(request.position.unwrap_or_default())?;
    let id = allocate(world);
    let mut body = Map::new();
    body.insert(
        "Name".into(),
        json!(request.name.as_deref().unwrap_or("Explosion")),
    );
    body.insert("Transform3d".into(), json!({ "translation": at }));
    body.insert("GasBlast".into(), json_of(&GasBlast { tnt, vanish: true })?);
    Ok(batch(
        id,
        format!("explosion {id} de {tnt} kg de TNT"),
        vec![create(id, body)],
    ))
}

fn rounded(x: f64, digits: i32) -> f64 {
    let k = 10f64.powi(digits);
    (x * k).round() / k
}

/// Ce que font les gaz en ce moment. `only` limite la réponse à une entité.
///
/// # Errors
/// Bibliothèque de matériaux illisible.
pub fn describe_state(world: &mut World, only: Option<EntityId>) -> Result<Value, String> {
    let library = library(world)?;
    let keep = |id: EntityId| only.is_none_or(|o| o == id);
    let mut query = world.query::<(&EntityId, &GasVolume, &Transform3d)>();
    let mut volumes: Vec<(EntityId, GasVolume, Vec3)> = query
        .iter(world)
        .filter(|(id, ..)| keep(**id))
        .map(|(id, v, t)| (*id, v.clone(), t.translation))
        .collect();
    volumes.sort_by_key(|v| v.0);
    let mut problems = Vec::new();
    let mut out = Vec::new();
    for (id, volume, at) in volumes {
        match describe_volume(world, &library, id, &volume, at) {
            Ok(v) => out.push(v),
            Err(e) => problems.push(format!("volume {id} : {e}")),
        }
    }
    let mut query = world.query::<(&EntityId, &GasPiston)>();
    let mut pistons: Vec<(EntityId, Value)> = query
        .iter(world)
        .filter(|(id, _)| keep(**id))
        .map(|(id, p)| {
            (
                *id,
                json!({
                    "id": id,
                    "force_newtons": rounded(f64::from(p.force), 1),
                    "chamber": p.chamber,
                    "drive": p.drive,
                }),
            )
        })
        .collect();
    pistons.sort_by_key(|p| p.0);
    let report = world
        .get_resource::<GasReport>()
        .cloned()
        .unwrap_or_default();
    let flows: Vec<Value> = report
        .flows
        .iter()
        .filter(|f| keep(f.id))
        .map(|f| {
            json!({
                "id": f.id,
                "grams_per_second": rounded(f.mass_flow * 1000.0, 4),
                "speed": rounded(f.speed, 1),
                "sonic": f.sonic,
                "mixing_liters_per_second": rounded(f.mixing * 1000.0, 3),
            })
        })
        .collect();
    let blasts: Vec<Value> = report
        .blasts
        .iter()
        .filter(|b| keep(b.id))
        .map(|b| {
            let hits: Vec<Value> = b
                .hits
                .iter()
                .map(|h| {
                    json!({
                        "id": h.id,
                        "distance": h.distance,
                        "overpressure_kpa": rounded(f64::from(h.pressure) / 1000.0, 2),
                        "speed_given": h.speed,
                        "sheltered": h.sheltered,
                    })
                })
                .collect();
            json!({
                "id": b.id,
                "kind": b.kind,
                "position": b.position,
                "energy_kj": rounded(b.energy / 1000.0, 2),
                "tnt_kg": rounded(b.energy / crate::TNT, 4),
                "burst_at_bars": rounded(b.pressure / BAR, 3),
                "hits": hits,
            })
        })
        .collect();
    problems.extend(report.problems);
    Ok(json!({
        "volumes": out,
        "openings": flows,
        "pistons": pistons.into_iter().map(|p| p.1).collect::<Vec<_>>(),
        "blasts": blasts,
        "problems": problems,
    }))
}

fn describe_volume(
    world: &mut World,
    library: &Library,
    id: EntityId,
    volume: &GasVolume,
    at: Vec3,
) -> Result<Value, String> {
    let outside = around(world, at, Some(id));
    let mix = mix_in(library, volume)?;
    let mut cell = Cell::new(mix, volume.temperature, volume.capacity());
    cell.flexible = volume.flexible;
    cell.around = outside.pressure;
    cell.settle();
    let limit = burst_pressure(volume, library)?;
    let moles = cell.mix.moles();
    let gases: Vec<Value> = cell
        .mix
        .parts()
        .iter()
        .map(|(g, n)| {
            json!({
                "gas": g.id,
                "name": g.name,
                "kg": n * g.molar_mass,
                "percent": rounded(n / moles * 100.0, 3),
            })
        })
        .collect();
    // En jeu, un piston change la place : la pression écrite par la simulation fait foi.
    let pressure = if volume.pressure > 0.0 {
        volume.pressure
    } else {
        cell.pressure()
    };
    let lift = (outside.density * cell.volume - cell.mix.mass()) * 9.81;
    let flammable = cell.mix.flammability().map(|(share, lower, upper)| {
        json!({
            "percent": rounded(share * 100.0, 3),
            "lower_limit": rounded(lower * 100.0, 2),
            "upper_limit": rounded(upper * 100.0, 2),
            "explosive": cell.mix.explosive(),
        })
    });
    Ok(json!({
        "id": id,
        "burst": volume.burst,
        "pressure_bars": rounded((pressure - outside.pressure) / BAR, 5),
        "absolute_bars": rounded(pressure / BAR, 5),
        "temperature_celsius": rounded(volume.temperature - ZERO_CELSIUS, 3),
        "volume_liters": rounded(cell.volume * 1000.0, 4),
        "capacity_liters": rounded(volume.capacity() * 1000.0, 4),
        "kg": volume.mass(),
        "gases": gases,
        "liquid_kg": cell.state.liquid.iter().map(|(_, m)| m).sum::<f64>(),
        "density": rounded(cell.density(), 5),
        "lift_newtons": rounded(lift, 5),
        "bursts_at_bars": limit.map(|l| rounded(l / BAR, 4)),
        "crushed_at_bars": collapse_pressure(volume, library)?.map(|l| rounded(l / BAR, 4)),
        "wall_celsius": volume
            .shell
            .as_ref()
            .and_then(|s| s.temperature)
            .map(|k| rounded(f64::from(k) - ZERO_CELSIUS, 1)),
        "flammable": flammable,
        "burning": volume.flame.is_some(),
        "outside": outside,
    }))
}

/// Pression en un point : air selon l'altitude, liquide selon la profondeur, ou gaz d'une pièce.
///
/// # Errors
/// Point invalide.
pub fn describe_point(world: &mut World, p: [f32; 3]) -> Result<Value, String> {
    let p = point("point", p)?;
    let s = surroundings(world, p);
    Ok(json!({
        "point": [p.x, p.y, p.z],
        "absolute_bars": rounded(s.pressure / BAR, 5),
        "temperature_celsius": rounded(s.temperature - ZERO_CELSIUS, 2),
        "density": rounded(s.density, 5),
        "inside": s.inside,
        "liquid": s.liquid,
        "depth": s.depth,
    }))
}
