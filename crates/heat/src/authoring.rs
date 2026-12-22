//! Chauffer, allumer, éteindre et mesurer : les mêmes demandes servent au MCP, à Luau et à
//! l'éditeur, et chacune donne une seule commande annulable. Les températures y sont en °C.

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::Vec3;
use se_command::{Command, EntityId, IdAllocator, MatterLibrary, entity_by_id};
use se_ecs::{
    Face, Heat, HeatSource, HeatState, LiquidTank, Name, RealMaterial, RoomAir, Spray, SprayAgent,
    Transform3d,
};
use se_matter::{CELSIUS, blackbody};
use se_physics::Collider3d;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::fire::Emitter;
use crate::solid::Exposure;
use crate::{Block, Grid, HeatReport, air_at};

/// Ce qu'on veut faire à un objet ou à une cuve.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct HeatRequest {
    /// Objet en vraie matière, ou cuve.
    pub id: Option<EntityId>,
    /// Met le feu : petite flamme tenue contre l'objet jusqu'à ce qu'il prenne.
    pub ignite: bool,
    /// Puissance donnée (W).
    pub watts: Option<f32>,
    /// Température imposée à la face (°C).
    pub celsius: Option<f32>,
    /// Face chauffée.
    pub face: Option<Face>,
    /// Aucune perte ailleurs.
    pub insulated: bool,
    /// Durée (s).
    pub seconds: Option<f32>,
    /// Température de départ de tout l'objet (°C) ; efface les dégâts.
    pub start_celsius: Option<f32>,
    /// Retire la source de chaleur.
    pub stop: bool,
}

/// Pièce à créer (`id` absent) ou à modifier.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct RoomRequest {
    /// Pièce existante.
    pub id: Option<EntityId>,
    /// Nom.
    pub name: Option<String>,
    /// Centre du sol (m).
    pub position: Option<[f32; 3]>,
    /// Taille X, hauteur, Z (m).
    pub size: Option<[f32; 3]>,
    /// Largeur et hauteur de l'ouverture (m).
    pub opening: Option<[f32; 2]>,
    /// Porte ouverte.
    pub open: Option<bool>,
}

/// Jet à créer (`id` absent) ou à modifier.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SprayRequest {
    /// Jet existant.
    pub id: Option<EntityId>,
    /// Nom.
    pub name: Option<String>,
    /// Objet visé, au lieu d'une position.
    pub target: Option<EntityId>,
    /// Centre de la zone mouillée (m).
    pub position: Option<[f32; 3]>,
    /// Eau ou mousse.
    pub agent: Option<SprayAgent>,
    /// Débit (L/min).
    pub liters_per_minute: Option<f32>,
    /// Rayon mouillé (m).
    pub radius: Option<f32>,
    /// Réserve (L) ; le jet disparaît une fois vide.
    pub liters: Option<f32>,
    /// Ouvert.
    pub on: Option<bool>,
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

fn kelvin(name: &str, celsius: f32) -> Result<f32, String> {
    let kelvin = celsius + CELSIUS as f32;
    if kelvin.is_finite() && (0.0..=4000.0).contains(&kelvin) {
        Ok(kelvin)
    } else {
        Err(format!(
            "« {name} » : température entre -273 et 3700 °C attendue, reçu {celsius}"
        ))
    }
}

fn positive(name: &str, values: &[f32]) -> Result<(), String> {
    if values.iter().all(|v| v.is_finite() && *v > 0.0) {
        Ok(())
    } else {
        Err(format!(
            "« {name} » : nombres positifs attendus, reçu {values:?}"
        ))
    }
}

fn json_of(value: &impl serde::Serialize) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}

fn set(id: EntityId, name: &str, value: Value) -> Command {
    Command::SetComponent {
        id,
        name: name.to_owned(),
        value,
    }
}

fn remove(id: EntityId, name: &str) -> Command {
    Command::RemoveComponent {
        id,
        name: name.to_owned(),
    }
}

fn plan(id: EntityId, summary: String, commands: Vec<Command>) -> Plan {
    Plan {
        command: Command::Batch {
            label: summary.clone(),
            commands,
        },
        id,
        summary,
    }
}

/// Prépare une source de chaleur, un allumage, un arrêt ou une température de départ.
///
/// # Errors
/// Entité introuvable ou sans matière, matière qui ne brûle pas, valeur hors limites.
pub fn heat_command(world: &mut World, request: &HeatRequest) -> Result<Plan, String> {
    let id = request
        .id
        .ok_or("« id » manque : l'objet ou la cuve à chauffer")?;
    let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
    let library = MatterLibrary::of(world).map_err(|e| e.to_string())?;
    let material = match (
        world.get::<LiquidTank>(entity),
        world.get::<RealMaterial>(entity),
    ) {
        (Some(tank), _) => tank
            .layers
            .last()
            .map(|l| l.liquid.clone())
            .ok_or_else(|| format!("la cuve {id} est vide"))?,
        (None, Some(material)) => material.material.clone(),
        (None, None) => {
            return Err(format!(
                "l'entité {id} n'a pas de vraie matière : donnez-lui-en une avec « matter_apply » (chêne, acier…), ou visez une cuve"
            ));
        }
    };
    let thermal = library.thermal(&material).map_err(|e| e.to_string())?;
    if request.ignite && thermal.fuel.is_none() {
        return Err(format!(
            "« {} » ne brûle pas",
            library
                .material(&material)
                .map_or(material.as_str(), |m| &m.name_fr)
        ));
    }
    if let Some(seconds) = request.seconds {
        positive("seconds", &[seconds])?;
    }
    let mut commands = Vec::new();
    let mut said = Vec::new();
    if let Some(start) = request.start_celsius {
        let temperature = kelvin("start_celsius", start)?;
        if world.get::<HeatState>(entity).is_some() {
            commands.push(remove(id, "HeatState"));
        }
        commands.push(set(
            id,
            "Heat",
            json_of(&Heat {
                temperature,
                surface: temperature,
                melted: f32::from(u8::from(
                    thermal.melting.is_some_and(|m| f64::from(temperature) > m),
                )),
                ..Heat::default()
            })?,
        ));
        said.push(format!("départ à {start} °C"));
    }
    if request.watts.is_some() && request.celsius.is_some() {
        return Err(
            "« watts » et « celsius » ensemble : choisissez une puissance ou une température imposée"
                .to_owned(),
        );
    }
    let heats = request.ignite || request.watts.is_some() || request.celsius.is_some();
    if heats {
        let power = request.watts.unwrap_or(0.0);
        if !power.is_finite() {
            return Err("« watts » : nombre fini attendu".to_owned());
        }
        let source = HeatSource {
            power,
            temperature: request.celsius.map(|c| kelvin("celsius", c)).transpose()?,
            face: request.face,
            flame: request.ignite,
            insulated: request.insulated,
            seconds: request.seconds.or(request.ignite.then_some(300.0)),
        };
        if world.get::<Heat>(entity).is_none() && request.start_celsius.is_none() {
            let at = world
                .get::<Transform3d>(entity)
                .map_or(Vec3::ZERO, |t| t.translation);
            let air = air_at(world, at).0 as f32;
            // Annuler retire `Heat` : le feu et ses dégâts s'effacent avec lui.
            commands.push(set(
                id,
                "Heat",
                json_of(&Heat {
                    temperature: air,
                    surface: air,
                    ..Heat::default()
                })?,
            ));
        }
        commands.push(set(id, "HeatSource", json_of(&source)?));
        if request.ignite {
            said.push("mise à feu".to_owned());
        }
        if let Some(watts) = request.watts {
            said.push(format!("{watts} W"));
        }
        if let Some(celsius) = request.celsius {
            said.push(format!("face à {celsius} °C"));
        }
    } else if request.stop {
        if world.get::<HeatSource>(entity).is_none() {
            return Err(format!("l'entité {id} n'a pas de source de chaleur"));
        }
        commands.push(remove(id, "HeatSource"));
        said.push("source retirée".to_owned());
    }
    if commands.is_empty() {
        return Err(
            "rien à faire : donnez « ignite », « watts », « celsius », « start_celsius » ou « stop »"
                .to_owned(),
        );
    }
    let summary = format!("chaleur de {id} : {}", said.join(", "));
    Ok(plan(id, summary, commands))
}

fn allocate(world: &mut World) -> EntityId {
    world
        .get_resource_or_insert_with(IdAllocator::default)
        .allocate()
}

/// Crée ou modifie une entité qui porte `component`.
fn place(
    world: &mut World,
    id: Option<EntityId>,
    name: Option<&str>,
    default_name: &str,
    position: Option<[f32; 3]>,
    (component, value): (&str, Value),
) -> Result<(EntityId, Vec<Command>), String> {
    if let Some(p) = position
        && !p.iter().all(|v| v.is_finite())
    {
        return Err("« position » contient un nombre infini ou invalide".to_owned());
    }
    let Some(id) = id else {
        let id = allocate(world);
        let mut components = Map::new();
        components.insert("Name".into(), json!(name.unwrap_or(default_name)));
        components.insert(
            "Transform3d".into(),
            json!({ "translation": position.unwrap_or_default() }),
        );
        components.insert(component.into(), value);
        return Ok((
            id,
            vec![Command::CreateEntity {
                id: Some(id),
                components: components.into_iter().collect(),
                scene_order: None,
            }],
        ));
    };
    let mut commands = vec![set(id, component, value)];
    if let Some(position) = position {
        let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
        let mut t = world
            .get::<Transform3d>(entity)
            .copied()
            .unwrap_or_default();
        t.translation = position.into();
        commands.push(set(id, "Transform3d", json_of(&t)?));
    }
    if let Some(name) = name {
        commands.push(set(id, "Name", json!(name)));
    }
    Ok((id, commands))
}

/// Prépare la création ou la modification de l'air d'une pièce.
///
/// # Errors
/// Taille invalide, entité introuvable ou sans `RoomAir`.
pub fn room_command(world: &mut World, request: &RoomRequest) -> Result<Plan, String> {
    let mut room = match request.id {
        Some(id) => {
            let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
            *world.get::<RoomAir>(entity).ok_or_else(|| {
                format!("l'entité {id} n'a pas de composant « RoomAir » : ce n'est pas une pièce")
            })?
        }
        None => serde_json::from_value(json!({ "size": [4.0, 2.5, 4.0], "opening": [0.8, 2.0] }))
            .map_err(|e| e.to_string())?,
    };
    if let Some(size) = request.size {
        positive("size", &size)?;
        room.size = size;
    }
    if let Some(opening) = request.opening {
        if !opening.iter().all(|v| v.is_finite() && *v >= 0.0) {
            return Err(format!(
                "« opening » : largeur et hauteur positives attendues, reçu {opening:?}"
            ));
        }
        room.opening = opening;
    }
    room.open = request.open.unwrap_or(room.open);
    let value = json_of(&room)?;
    let (id, commands) = place(
        world,
        request.id,
        request.name.as_deref(),
        "Air de la pièce",
        request.position,
        ("RoomAir", value),
    )?;
    let [x, y, z] = room.size;
    let summary = format!(
        "pièce {id} : {x} × {y} × {z} m, {}",
        if room.open && room.opening[0] * room.opening[1] > 0.0 {
            "ouverte"
        } else {
            "fermée"
        }
    );
    Ok(plan(id, summary, commands))
}

/// Prépare un jet d'eau ou de mousse.
///
/// # Errors
/// Débit ou rayon invalide, entité introuvable ou sans `Spray`.
pub fn spray_command(world: &mut World, request: &SprayRequest) -> Result<Plan, String> {
    let mut spray = match request.id {
        Some(id) => {
            let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
            *world.get::<Spray>(entity).ok_or_else(|| {
                format!("l'entité {id} n'a pas de composant « Spray » : ce n'est pas un jet")
            })?
        }
        None => Spray {
            agent: SprayAgent::Water,
            liters_per_minute: 60.0,
            radius: 1.5,
            on: true,
            liters: None,
        },
    };
    let mut position = request.position;
    if let Some(target) = request.target {
        let entity = entity_by_id(world, target).map_err(|e| e.to_string())?;
        let t = world
            .get::<Transform3d>(entity)
            .copied()
            .ok_or_else(|| format!("l'entité {target} n'a pas de place dans le monde 3D"))?;
        position = Some(t.translation.to_array());
        if request.radius.is_none() {
            let block = Block::new(entity, &t, world.get::<Collider3d>(entity));
            spray.radius = block.radius() + 0.1;
        }
    }
    if let Some(agent) = request.agent {
        spray.agent = agent;
    }
    if let Some(flow) = request.liters_per_minute {
        positive("liters_per_minute", &[flow])?;
        spray.liters_per_minute = flow;
    }
    if let Some(radius) = request.radius {
        positive("radius", &[radius])?;
        spray.radius = radius;
    }
    if let Some(liters) = request.liters {
        positive("liters", &[liters])?;
        spray.liters = Some(liters);
    }
    spray.on = request.on.unwrap_or(spray.on);
    let value = json_of(&spray)?;
    let (id, commands) = place(
        world,
        request.id,
        request.name.as_deref(),
        "Jet d'eau",
        position,
        ("Spray", value),
    )?;
    let summary = format!(
        "jet {id} : {} L/min {} sur {:.1} m{}",
        spray.liters_per_minute,
        if spray.agent == SprayAgent::Foam {
            "de mousse"
        } else {
            "d'eau"
        },
        spray.radius,
        if spray.on { "" } else { ", fermé" }
    );
    Ok(plan(id, summary, commands))
}

fn celsius(kelvin: f32) -> f64 {
    ((f64::from(kelvin) - CELSIUS) * 10.0).round() / 10.0
}

/// Ce que mesure un thermomètre sur chaque objet chaud, brûlé ou en flammes, et dans chaque
/// pièce. `only` : une seule entité.
pub fn describe_heat(world: &mut World, only: Option<EntityId>) -> Value {
    let library = MatterLibrary::of(world).ok();
    let mut query = world.query::<(
        Entity,
        Option<&EntityId>,
        Option<&Name>,
        &Heat,
        Option<&RealMaterial>,
        Option<&LiquidTank>,
        Option<&HeatState>,
        Option<&HeatSource>,
        Option<&Transform3d>,
        Option<&Collider3d>,
    )>();
    let mut objects: Vec<(Option<EntityId>, Value)> = query
        .iter(world)
        .filter(|(_, id, ..)| only.is_none() || id.copied() == only)
        .map(
            |(entity, id, name, heat, material, tank, state, source, t, collider)| {
                let mut out = json!({
                    "id": id,
                    "name": name.map(|n| &n.0),
                    "celsius": celsius(heat.temperature),
                    "surface_celsius": celsius(heat.surface),
                    "burning": heat.burning(),
                    "power_kw": f64::from(heat.power) / 1000.0,
                    "soot_g_per_s": f64::from(heat.soot) * 1000.0,
                    "steam_g_per_s": f64::from(heat.steam) * 1000.0,
                    "strength": heat.strength,
                    "melted": heat.melted,
                    "source": source,
                });
                if let Some(m) = material {
                    out["material"] = json!(m.material);
                    out["fuel_left"] = json!(heat.remaining);
                    out["charred"] = json!(heat.char);
                    let thermal = library.as_ref().and_then(|l| l.thermal(&m.material).ok());
                    if let (Some(state), Some(t), Some(thermal)) = (state, t, thermal) {
                        out["along"] = along(state, &Block::new(entity, t, collider), &thermal);
                    }
                }
                if let Some(tank) = tank {
                    out["liters"] = json!(tank.volume() * 1000.0);
                    out["frozen"] = json!(1.0 - heat.melted);
                }
                (id.copied(), out)
            },
        )
        .collect();
    objects.sort_by_key(|o| o.0);
    let mut query = world.query::<(Option<&EntityId>, &RoomAir)>();
    let mut rooms: Vec<(Option<EntityId>, Value)> = query
        .iter(world)
        .filter(|(id, _)| only.is_none() || id.copied() == only)
        .map(|(id, r)| {
            let value = json!({
                "id": id,
                "celsius": celsius(r.temperature),
                "oxygen_percent": f64::from(r.oxygen) * 100.0,
                "smoke_g_per_m3": r.smoke,
                "open": r.open,
            });
            (id.copied(), value)
        })
        .collect();
    rooms.sort_by_key(|r| r.0);
    let report = world
        .get_resource::<HeatReport>()
        .cloned()
        .unwrap_or_default();
    json!({
        "objects": objects.into_iter().map(|o| o.1).collect::<Vec<_>>(),
        "rooms": rooms.into_iter().map(|r| r.1).collect::<Vec<_>>(),
        "computed": report.active,
        "problems": report.problems,
    })
}

/// Température moyenne de chaque tranche, du côté négatif au côté positif du plus grand axe.
fn along(state: &HeatState, block: &Block, thermal: &se_matter::Thermal) -> Value {
    let cells = state.cells.map(|c| usize::from(c).max(1));
    let size = block.half.to_array().map(|h| 2.0 * f64::from(h));
    let grid = Grid {
        cells,
        step: [0, 1, 2].map(|i| size[i] / cells[i] as f64),
    };
    if grid.len() != state.enthalpy.len() {
        return Value::Null;
    }
    let axis = grid.long_axis();
    let mut sums = vec![(0.0, 0.0); cells[axis]];
    for (cell, h) in state.enthalpy.iter().enumerate() {
        let slot = &mut sums[grid.place(cell)[axis]];
        slot.0 += thermal.state(*h).0;
        slot.1 += 1.0;
    }
    let name = ["x", "y", "z"][axis];
    json!({
        "axis": name,
        "step_m": grid.step[axis],
        "celsius": sums
            .iter()
            .map(|(sum, n)| ((sum / n - CELSIUS) * 100.0).round() / 100.0)
            .collect::<Vec<f64>>(),
    })
}

/// Ce que subit quelqu'un en `point` : air, oxygène, fumée et rayonnement (kW/m²).
pub fn describe_point(world: &mut World, point: Vec3) -> Value {
    let (air, oxygen, smoke) = air_at(world, point);
    let wind = {
        let mut query = world.query::<&se_ecs::Environment>();
        query.iter(world).next().map_or([0.0; 2], |e| e.wind)
    };
    let mut out = Exposure::default();
    let mut query = world.query::<(Entity, &Heat, &Transform3d)>();
    let mut fires: Vec<Emitter> = query
        .iter(world)
        .filter(|(_, h, _)| h.burning())
        .map(|(entity, h, t)| {
            let base = t.translation + t.quat() * Vec3::from_array(h.seat);
            let radius = (4.0 * h.extent[0] * h.extent[2] / std::f32::consts::PI)
                .sqrt()
                .max(0.02);
            Emitter::fire(entity, base, radius, f64::from(h.power), 0.3, wind)
        })
        .collect();
    fires.sort_by_key(|f| f.entity);
    for f in &fires {
        let toward = ((f.base + f.tip) / 2.0 - point).normalize_or_zero();
        f.heat(point, toward, air, true, &mut out);
    }
    let kw = out.radiation / 1000.0;
    json!({
        "air_celsius": celsius(air.max(if out.gas.1 > 0.0 { out.gas.0 } else { 0.0 }) as f32),
        "oxygen_percent": oxygen * 100.0,
        "smoke_g_per_m3": smoke,
        "radiation_kw_per_m2": (kw * 1000.0).round() / 1000.0,
        "in_flames": out.pilot && out.gas.0 > 1000.0,
        // Seuils usuels : douleur vers 2,5 kW/m², brûlure en quelques secondes vers 10.
        "danger": if kw >= 10.0 || air > 473.0 { "mortel" } else if kw >= 2.5 || air > 333.0 { "douloureux" } else { "aucun" },
    })
}

/// Couleur et lumière d'un objet porté à `degrees` °C (loi de Planck).
///
/// # Errors
/// Température hors limites.
pub fn blackbody_report(degrees: f32) -> Result<Value, String> {
    let t = kelvin("celsius", degrees)?;
    let (color, luminance) = blackbody(f64::from(t));
    let peak = color.iter().copied().fold(0.0_f32, f32::max).max(1e-6);
    Ok(json!({
        "celsius": degrees,
        "color": color.map(|c| c / peak),
        "luminance_cd_per_m2": luminance,
        "visible": luminance > 0.01,
    }))
}
