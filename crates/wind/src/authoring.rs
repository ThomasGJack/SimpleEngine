//! Régler et lire le vent : les mêmes demandes servent au MCP, à Luau et à l'éditeur, et
//! chacune donne une seule commande annulable.

use glam::{DVec3, Vec2, Vec3};
use se_command::{Command, EntityId, IdAllocator, entity_by_id, id_of};
use se_ecs::world::World;
use se_ecs::{ClothPins, Environment, Name, Transform3d, WindCloth, WindSource, WindSourceKind};
use se_physics::{Collider3d, RigidBody3d};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::field::{MAX_GUSTS, MAX_WIND};
use crate::source::{MAX_RADIUS, MAX_SPEED};
use crate::{Airfoil, WindField, WindReport};

/// Vitesse (m/s) au milieu d'un degré de l'échelle de Beaufort : 0,836 × B^1,5.
#[must_use]
pub fn beaufort_speed(force: f32) -> f32 {
    0.836 * force.max(0.0).powf(1.5)
}

/// Degré de l'échelle de Beaufort (0 à 12) d'un vent de `speed` m/s.
#[must_use]
pub fn speed_beaufort(speed: f32) -> u32 {
    ((speed.max(0.0) / 0.836).powf(2.0 / 3.0).round() as u32).min(12)
}

fn beaufort_name(force: u32) -> &'static str {
    match force {
        0 => "calme",
        1 => "très légère brise",
        2 => "légère brise",
        3 => "petite brise",
        4 => "jolie brise",
        5 => "bonne brise",
        6 => "vent frais",
        7 => "grand frais",
        8 => "coup de vent",
        9 => "fort coup de vent",
        10 => "tempête",
        11 => "violente tempête",
        _ => "ouragan",
    }
}

/// Points cardinaux d'où vient le vent, et sens du souffle (X = est, −Z = nord).
const COMPASS: [(&str, &str, [f32; 2]); 8] = [
    ("nord", "north", [0.0, 1.0]),
    ("nord-est", "northeast", [-1.0, 1.0]),
    ("est", "east", [-1.0, 0.0]),
    ("sud-est", "southeast", [-1.0, -1.0]),
    ("sud", "south", [0.0, -1.0]),
    ("sud-ouest", "southwest", [1.0, -1.0]),
    ("ouest", "west", [1.0, 0.0]),
    ("nord-ouest", "northwest", [1.0, 1.0]),
];

/// Sortes de sol et leur rugosité (m), classes de l'Eurocode 1.
const GROUNDS: [(&str, f32); 5] = [
    ("mer", 0.003),
    ("plaine", 0.05),
    ("campagne", 0.2),
    ("foret", 0.6),
    ("ville", 1.0),
];

/// Vent général ; ce qui manque garde sa valeur.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct WindRequest {
    /// Vent vers +X (m/s).
    pub x: Option<f32>,
    /// Vent vers +Z (m/s).
    pub z: Option<f32>,
    /// Force (m/s), dans la direction actuelle ou celle de `from`.
    pub speed: Option<f32>,
    /// Force de 0 à 12 sur l'échelle de Beaufort.
    pub beaufort: Option<f32>,
    /// Point cardinal d'où vient le vent.
    pub from: Option<String>,
    /// Force des rafales (1 = naturelles, 0 = aucune).
    pub gusts: Option<f32>,
    /// Sorte de sol.
    pub ground: Option<String>,
}

/// Source locale à créer (`id` absent) ou à modifier.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SourceRequest {
    /// Entité qui porte ou portera la source.
    pub id: Option<EntityId>,
    /// Nom affiché dans la hiérarchie.
    pub name: Option<String>,
    /// `fan`, `rotor` ou `tornado`.
    pub kind: Option<String>,
    /// Position (m).
    pub position: Option<[f64; 3]>,
    /// Sens du souffle d'un ventilateur.
    pub direction: Option<[f32; 3]>,
    /// Rayon (m).
    pub radius: Option<f32>,
    /// Vitesse de l'air (m/s).
    pub speed: Option<f32>,
    /// Hauteur d'une tornade (m).
    pub height: Option<f32>,
    /// En marche.
    pub on: Option<bool>,
}

/// Tissu porté par le vent à créer (`id` absent) ou à modifier.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ClothRequest {
    /// Tissu existant.
    pub id: Option<EntityId>,
    /// Nom affiché dans la hiérarchie.
    pub name: Option<String>,
    /// Coin haut attaché (m).
    pub position: Option<[f64; 3]>,
    /// Angle autour de la verticale (degrés).
    pub yaw: Option<f32>,
    /// Largeur et hauteur (m).
    pub size: Option<[f32; 2]>,
    /// `side` (drapeau), `top` (rideau) ou `corners` (voile).
    pub pins: Option<ClothPins>,
    /// Étoffe du catalogue : jersey, toile, polyester, laine, cuir ou soie.
    pub fabric: Option<String>,
    /// Masse du tissu (kg/m²) ; absente : celle de l'étoffe donnée.
    pub density: Option<f32>,
    /// Raideur à l'étirement, en part de celle de l'étoffe.
    pub stretch: Option<f32>,
    /// Raideur au pliage, en part de celle de l'étoffe.
    pub bend: Option<f32>,
    /// Couleurs RGB linéaires, en bandes verticales depuis le mât.
    pub colors: Option<Vec<[f32; 3]>>,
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

fn number(name: &str, value: f32, low: f32, high: f32) -> Result<f32, String> {
    if value.is_finite() && (low..=high).contains(&value) {
        Ok(value)
    } else {
        Err(format!(
            "« {name} » = {value} : nombre de {low} à {high} attendu"
        ))
    }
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

pub(crate) fn json_of(value: &impl serde::Serialize) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}

fn heading_from(name: &str) -> Result<Vec2, String> {
    let wanted = name.trim().to_lowercase().replace([' ', '_'], "-");
    COMPASS
        .iter()
        .find(|(fr, en, _)| *fr == wanted || *en == wanted.replace('-', ""))
        .map(|(_, _, d)| Vec2::from(*d).normalize())
        .ok_or_else(|| {
            format!(
                "direction « {name} » inconnue ; directions possibles : {}",
                COMPASS.map(|(fr, ..)| fr).join(", ")
            )
        })
}

fn roughness_of(name: &str) -> Result<f32, String> {
    let wanted = name.trim().to_lowercase().replace('ê', "e");
    GROUNDS
        .iter()
        .find(|(n, _)| *n == wanted)
        .map(|(_, z0)| *z0)
        .ok_or_else(|| {
            format!(
                "sol « {name} » inconnu ; sols possibles : {}",
                GROUNDS.map(|(n, _)| n).join(", ")
            )
        })
}

fn create(world: &mut World, components: Map<String, Value>) -> (EntityId, Command) {
    let id = world
        .get_resource_or_insert_with(IdAllocator::default)
        .allocate();
    let command = Command::CreateEntity {
        id: Some(id),
        components: components.into_iter().collect(),
        scene_order: None,
    };
    (id, command)
}

pub(crate) fn set(id: EntityId, name: &str, value: Value) -> Command {
    Command::SetComponent {
        id,
        name: name.into(),
        value,
    }
}

/// Change le vent général. L'entité `Environment` est créée si la scène n'en a pas.
///
/// # Errors
/// Valeur, direction ou sol impossible.
pub fn wind_command(world: &mut World, request: &WindRequest) -> Result<Plan, String> {
    if *request == WindRequest::default() {
        return Err(
            "rien à régler : donnez « beaufort » ou « speed » (et « from »), ou « x » et « z »"
                .to_owned(),
        );
    }
    se_command::assign_ids(world, &se_ecs::ComponentRegistry::with_base_components());
    let mut query = world.query::<(se_ecs::entity::Entity, &Environment)>();
    let found = query.iter(world).next().map(|(e, env)| (e, *env));
    let mut env = found.map_or_else(Environment::default, |(_, env)| env);
    if request.x.is_some() || request.z.is_some() {
        env.wind = [
            number("x", request.x.unwrap_or(env.wind[0]), -MAX_WIND, MAX_WIND)?,
            number("z", request.z.unwrap_or(env.wind[1]), -MAX_WIND, MAX_WIND)?,
        ];
    }
    let mut speed = Vec2::from(env.wind).length();
    if let Some(force) = request.beaufort {
        speed = beaufort_speed(number("beaufort", force, 0.0, 12.0)?);
    }
    if let Some(wanted) = request.speed {
        speed = number("speed", wanted, 0.0, MAX_WIND)?;
    }
    let mut heading = Vec2::from(env.wind).normalize_or(Vec2::X);
    if let Some(from) = &request.from {
        heading = heading_from(from)?;
    }
    if request.beaufort.is_some() || request.speed.is_some() || request.from.is_some() {
        env.wind = (heading * speed).to_array();
    }
    if let Some(gusts) = request.gusts {
        env.gusts = number("gusts", gusts, 0.0, MAX_GUSTS)?;
    }
    if let Some(ground) = &request.ground {
        env.roughness = roughness_of(ground)?;
    }
    let speed = Vec2::from(env.wind).length();
    let force = speed_beaufort(speed);
    let summary = format!(
        "vent de {speed:.1} m/s à 10 m du sol (force {force}, {})",
        beaufort_name(force)
    );
    let value = json_of(&env)?;
    let existing = found.and_then(|(entity, _)| id_of(world, entity));
    let (id, command) = match existing {
        Some(id) => (id, set(id, "Environment", value)),
        None => {
            let mut components = Map::new();
            components.insert("Name".into(), json!("environnement"));
            components.insert("Environment".into(), value);
            create(world, components)
        }
    };
    Ok(Plan {
        command,
        id,
        summary,
    })
}

fn transform_of(world: &mut World, id: Option<EntityId>) -> Result<Transform3d, String> {
    let Some(id) = id else {
        return Ok(Transform3d::default());
    };
    let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
    Ok(world.get(entity).copied().unwrap_or_default())
}

/// Angles (degrés) qui tournent +Z vers `direction`.
fn facing(direction: Vec3) -> Vec3 {
    let d = direction.normalize_or(Vec3::Z);
    Vec3::new((-d.y).asin().to_degrees(), d.x.atan2(d.z).to_degrees(), 0.0)
}

fn finish(
    world: &mut World,
    id: Option<EntityId>,
    name: Option<String>,
    default_name: &str,
    component: (&str, Value),
    transform: Option<Transform3d>,
) -> Result<(EntityId, Command), String> {
    if let Some(id) = id {
        let mut batch = vec![set(id, component.0, component.1)];
        if let Some(t) = transform {
            batch.push(set(id, "Transform3d", json_of(&t)?));
        }
        if let Some(name) = name {
            batch.push(set(id, "Name", json_of(&Name(name))?));
        }
        return Ok((
            id,
            Command::Batch {
                label: format!("vent : {}", component.0),
                commands: batch,
            },
        ));
    }
    let mut components = Map::new();
    components.insert(
        "Name".into(),
        json_of(&Name(name.unwrap_or_else(|| default_name.to_owned())))?,
    );
    components.insert(
        "Transform3d".into(),
        json_of(&transform.unwrap_or_default())?,
    );
    components.insert(component.0.into(), component.1);
    Ok(create(world, components))
}

/// Pose ou règle un ventilateur, un rotor ou une tornade.
///
/// # Errors
/// Entité absente, sorte inconnue ou valeur impossible.
pub fn source_command(world: &mut World, request: SourceRequest) -> Result<Plan, String> {
    let current = match request.id {
        Some(id) => {
            let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
            world.get::<WindSource>(entity).copied()
        }
        None => None,
    };
    let kind = request
        .kind
        .as_deref()
        .map(WindSourceKind::parse)
        .transpose()?;
    let mut source = match (current, kind) {
        (Some(source), None) => source,
        (Some(source), Some(kind)) if source.kind == kind => source,
        (_, kind) => WindSource::new(kind.unwrap_or_default()),
    };
    if let Some(r) = request.radius {
        source.radius = number("radius", r, 0.01, MAX_RADIUS)?;
    }
    if let Some(v) = request.speed {
        source.speed = number("speed", v, 0.0, MAX_SPEED)?;
    }
    if let Some(h) = request.height {
        source.height = number("height", h, 1.0, 5000.0)?;
    }
    source.on = request.on.unwrap_or(source.on);
    let mut t = transform_of(world, request.id)?;
    let moved = request.position.is_some() || request.direction.is_some() || request.id.is_none();
    if let Some(p) = request.position {
        t.set_position(place_of(p)?);
    }
    if let Some(d) = request.direction {
        let d = point("direction", d)?;
        if d == Vec3::ZERO {
            return Err("« direction » est nulle : donnez par exemple [0, 0, 1]".to_owned());
        }
        t.rotation = facing(d);
    }
    let (label, what) = match source.kind {
        WindSourceKind::Fan => ("Ventilateur", "ventilateur"),
        WindSourceKind::Rotor => ("Souffle de rotor", "rotor"),
        WindSourceKind::Tornado => ("Tornade", "tornade"),
    };
    let value = json_of(&source)?;
    let (id, command) = finish(
        world,
        request.id,
        request.name,
        label,
        ("WindSource", value),
        moved.then_some(t),
    )?;
    let state = if source.on {
        "en marche"
    } else {
        "à l'arrêt"
    };
    Ok(Plan {
        command,
        id,
        summary: format!(
            "{what} {state} : rayon {} m, {} m/s",
            source.radius, source.speed
        ),
    })
}

/// Pose ou règle un drapeau, un rideau ou une voile.
///
/// # Errors
/// Entité absente ou valeur impossible.
pub fn cloth_command(world: &mut World, request: ClothRequest) -> Result<Plan, String> {
    let mut cloth = match request.id {
        Some(id) => {
            let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
            world.get::<WindCloth>(entity).cloned().unwrap_or_default()
        }
        None => WindCloth::default(),
    };
    if let Some([w, h]) = request.size {
        cloth.size = [
            number("size (largeur)", w, 0.05, 50.0)?,
            number("size (hauteur)", h, 0.05, 50.0)?,
        ];
    }
    if let Some(name) = request.fabric {
        cloth.density = se_ecs::Fabric::named(&name)?.density;
        cloth.fabric = name;
    }
    cloth.density = request.density.unwrap_or(cloth.density);
    cloth.stretch = request.stretch.unwrap_or(cloth.stretch);
    cloth.bend = request.bend.unwrap_or(cloth.bend);
    cloth.material()?;
    cloth.pins = request.pins.unwrap_or(cloth.pins);
    if let Some(colors) = &request.colors {
        let Some((first, rest)) = colors.split_first() else {
            return Err("« colors » est vide : donnez au moins une couleur [r, v, b]".to_owned());
        };
        cloth.color = *first;
        cloth.stripes = rest.to_vec();
    }
    let mut t = transform_of(world, request.id)?;
    let moved = request.position.is_some() || request.yaw.is_some() || request.id.is_none();
    if let Some(p) = request.position {
        t.set_position(place_of(p)?);
    }
    if let Some(yaw) = request.yaw {
        t.rotation = Vec3::Y * number("yaw", yaw, -360.0, 360.0)?;
    }
    let label = match cloth.pins {
        ClothPins::Side => "Drapeau",
        ClothPins::Top => "Rideau",
        ClothPins::Corners => "Voile",
    };
    let summary = format!(
        "{label} de {} × {} m en {}",
        cloth.size[0], cloth.size[1], cloth.fabric
    );
    let value = json_of(&cloth)?;
    let (id, command) = finish(
        world,
        request.id,
        request.name,
        label,
        ("WindCloth", value),
        moved.then_some(t),
    )?;
    Ok(Plan {
        command,
        id,
        summary,
    })
}

fn round(x: f32) -> f64 {
    (f64::from(x) * 1000.0).round() / 1000.0
}

fn vector(v: Vec3) -> Value {
    json!([round(v.x), round(v.y), round(v.z)])
}

/// Vent mesuré en `p` : instantané, moyen, part du vent libre.
///
/// # Errors
/// Aucun vent dans la scène, ou partie jamais avancée.
pub fn describe_at(world: &mut World, p: Vec3) -> Result<Value, String> {
    let leaves = crate::leaves_near(world, p);
    let field = world.get_resource::<WindField>().ok_or(
        "pas de vent : ajoutez un « Environment » (set_wind) ou une source (wind_source), puis avancez la partie d'un tick (step)",
    )?;
    let (now, mean) = (field.at(p), field.mean_at(p));
    let sound = field.sound(p, leaves);
    Ok(json!({
        "position": vector(p),
        "height": round(p.y - field.ground_at(p)),
        "wind": vector(now),
        "speed": round(now.length()),
        "beaufort": speed_beaufort(now.length()),
        "mean_wind": vector(mean),
        "mean_speed": round(mean.length()),
        "exposure": round(field.exposure(p)),
        "storm_outflow": round(field.outflow_at(p).length()),
        "sound": {
            "roar": round(sound.roar),
            "whistle": round(sound.whistle),
            "whistle_hz": round(sound.whistle_hz),
            "leaves": round(sound.leaves),
        },
    }))
}

/// État du vent : réglages, sources, coût, et poussée reçue par `id` s'il est donné.
///
/// # Errors
/// Entité absente ou sans forme de collision.
pub fn describe_state(world: &mut World, id: Option<EntityId>) -> Result<Value, String> {
    let Some(field) = world.get_resource::<WindField>().cloned() else {
        return Err("pas de vent : ajoutez un « Environment » (set_wind) ou une source (wind_source), puis avancez la partie d'un tick (step)".to_owned());
    };
    let reference = field.reference();
    let force = speed_beaufort(reference.length());
    let report = world
        .get_resource::<WindReport>()
        .copied()
        .unwrap_or_default();
    let mut out = json!({
        "reference_wind": [round(reference.x), round(reference.y)],
        "reference_speed": round(reference.length()),
        "beaufort": force,
        "beaufort_name": beaufort_name(force),
        "sources": field.sources().iter().map(|s| json!({
            "kind": s.source.kind.name(),
            "position": vector(s.position),
            "radius": s.source.radius,
            "speed": s.source.speed,
        })).collect::<Vec<_>>(),
        "shelter_map": field.map_size().map(|(cells, step)| json!({ "cells": cells, "cell_meters": round(step) })),
        "report": report,
    });
    if let Some(id) = id {
        let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
        let (Some(collider), Some(t)) = (
            world.get::<Collider3d>(entity),
            world.get::<Transform3d>(entity),
        ) else {
            return Err(format!(
                "l'entité {id} n'a pas de « Collider3d » : sans forme, le vent n'a pas de prise"
            ));
        };
        let foil = Airfoil::new(&collider.shape, t.scale);
        let rotation = t.quat();
        let center = t.translation + rotation * (collider.offset * t.scale);
        let body = world.get::<RigidBody3d>(entity);
        let moving = body.is_some_and(|b| b.kind == se_physics::BodyKind::Dynamic);
        // Un mur arrête le vent sur sa propre place : sa charge se calcule avec le vent libre.
        let air = if moving {
            field.at(center)
        } else {
            field.open_at(center)
        };
        let velocity = body.map_or(Vec3::ZERO, |b| b.velocity);
        let gap = center.y - foil.half_height(rotation) - field.ground_at(center);
        let push = foil.push(rotation, air - velocity, gap);
        out["body"] = json!({
            "id": id,
            "wind": vector(air),
            "force": vector(push.force),
            "newtons": round(push.force.length()),
            "weight": round(collider.density * foil.volume() * 9.81),
            "velocity": vector(velocity),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beaufort_goes_both_ways() {
        for force in 0..=12 {
            assert_eq!(speed_beaufort(beaufort_speed(force as f32)), force);
        }
        assert!((beaufort_speed(10.0) - 26.4).abs() < 0.1);
    }

    #[test]
    fn plain_words_set_the_wind() {
        let mut world = World::new();
        let request = WindRequest {
            beaufort: Some(10.0),
            from: Some("Ouest".into()),
            ground: Some("mer".into()),
            ..WindRequest::default()
        };
        let plan = wind_command(&mut world, &request).unwrap();
        assert!(plan.summary.contains("tempête"), "{}", plan.summary);
        plan.command
            .apply_forward(
                &mut world,
                &se_ecs::ComponentRegistry::with_base_components(),
            )
            .unwrap();
        let env = *world.query::<&Environment>().single(&world).unwrap();
        assert!(env.wind[0] > 26.0 && env.wind[1].abs() < 1e-4, "{env:?}");
        assert_eq!(env.roughness, 0.003);
        let bad = WindRequest {
            from: Some("haut".into()),
            ..WindRequest::default()
        };
        assert!(
            wind_command(&mut world, &bad)
                .unwrap_err()
                .contains("nord-est")
        );
        assert!(wind_command(&mut world, &WindRequest::default()).is_err());
    }

    #[test]
    fn a_fan_turns_toward_its_direction() {
        for d in [Vec3::X, Vec3::NEG_Z, Vec3::new(1.0, 2.0, -0.5)] {
            let t = Transform3d {
                rotation: facing(d),
                ..Transform3d::default()
            };
            assert!((t.quat() * Vec3::Z).distance(d.normalize()) < 1e-4, "{d}");
        }
    }
}
