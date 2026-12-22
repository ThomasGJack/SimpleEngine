//! Créer, piloter et mesurer : les mêmes demandes servent au MCP, à Luau et à l'éditeur, et
//! chacune donne une seule commande annulable.

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::{DQuat, DVec3, Vec3};
use se_command::{Command, EntityId, IdAllocator, entity_by_id};
use se_core::Tick;
use se_ecs::{LocalTransform, Name, Parent, Transform3d};
use se_physics::{Collider3d, ColliderShape3d};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::cabin::{bay_around, berth, foot, gravity_on_board};
use crate::components::{Cabin, SpaceClock, SpaceFlight, SpacePart, SpaceSystem, Spaceship};
use crate::frame::Frame;
use crate::helm::{Helm, HelmKeys, check_free, let_go};
use crate::homing::on_ground;
use crate::kepler::Orbit;
use crate::pilot::{Goal, Phase, Pilot};
use crate::ship::{Controls, Hold, Piloting, ShipPlan, Stage, on_pad};
use crate::sky::{Air, Body, Sky, earth, moon};
use crate::system::{SpaceReport, SpaceRules, nose_transform, ship_entity, system_of};

/// Système d'astres ; ce qui manque garde sa valeur.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SystemRequest {
    /// `terre`, `terre_lune` ou `petite` (planète de jeu de 60 km de rayon).
    pub preset: Option<String>,
    /// Astres, à la place du préréglage.
    pub bodies: Option<Vec<Body>>,
    /// Astre où se trouve le centre du monde.
    pub home: Option<String>,
    /// Latitude du centre du monde (degrés).
    pub latitude: Option<f64>,
    /// Longitude (degrés).
    pub longitude: Option<f64>,
    /// Vitesse du temps.
    pub warp: Option<f64>,
}

/// Vaisseau à créer (`id` absent) ou à modifier.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ShipRequest {
    /// Vaisseau existant.
    pub id: Option<EntityId>,
    /// `rocket`, `shuttle`, `lander` ou `station`.
    pub kind: Option<String>,
    /// Nom affiché dans la hiérarchie.
    pub name: Option<String>,
    /// Endroit du sol où il est posé (m).
    pub position: Option<[f64; 3]>,
    /// Départ en orbite ronde.
    pub orbit: Option<OrbitRequest>,
    /// Réglages du plan à changer.
    pub plan: Option<Map<String, Value>>,
    /// Réglages de l'intérieur à changer.
    pub cabin: Option<Map<String, Value>>,
}

/// Orbite ronde de départ.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OrbitRequest {
    /// Altitude (m).
    pub altitude: f64,
    /// Inclinaison sur l'équateur (degrés).
    #[serde(default)]
    pub inclination: f64,
    /// Avance sur le centre du monde (degrés, vers l'est).
    #[serde(default)]
    pub ahead: f64,
}

/// Ordre au pilote ou à l'ordinateur de bord.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlyRequest {
    /// Vaisseau.
    pub id: EntityId,
    /// `orbit`, `dock`, `land` ou `stop`.
    pub goal: Option<String>,
    /// Altitude (m) de `orbit`.
    pub altitude: Option<f64>,
    /// Où se poser avec `land` : point du monde. Par défaut l'endroit du décollage, sinon le
    /// centre du monde.
    pub at: Option<[f64; 3]>,
    /// Vaisseau visé par `dock`.
    pub target: Option<EntityId>,
    /// Moteur, 0 à 1.
    pub throttle: Option<f64>,
    /// Petits propulseurs, axes du vaisseau, −1 à 1.
    pub slide: Option<[f64; 3]>,
    /// Rotation autour des axes du vaisseau, −1 à 1.
    pub turn: Option<[f64; 3]>,
    /// Cap tenu.
    pub hold: Option<Hold>,
    /// Direction visée, dans les axes du monde.
    pub heading: Option<[f64; 3]>,
    /// Largue l'étage du bas.
    pub separate: Option<bool>,
    /// Touches tenues à la place du pilote ([`crate::helm::KEYS`]), jusqu'au prochain ordre.
    pub keys: Option<Vec<String>>,
}

/// Monter à bord ou descendre.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoardRequest {
    /// Qui se déplace.
    pub id: EntityId,
    /// Vaisseau ; absent pour descendre.
    pub ship: Option<EntityId>,
    /// Endroit précis, dans les axes du vaisseau (m, pieds).
    pub at: Option<[f32; 3]>,
    /// `true` : prend les commandes ; `false` : les quitte. Sans `ship`, il reste où il est.
    pub pilot: Option<bool>,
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

fn json_of(value: &impl serde::Serialize) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}

fn set(id: EntityId, name: &str, value: Value) -> Command {
    Command::SetComponent {
        id,
        name: name.into(),
        value,
    }
}

fn create(world: &mut World, components: Vec<(&str, Value)>) -> (EntityId, Command) {
    let id = world
        .get_resource_or_insert_with(IdAllocator::default)
        .allocate();
    let command = Command::CreateEntity {
        id: Some(id),
        components: components
            .into_iter()
            .map(|(n, v)| (n.to_owned(), v))
            .collect(),
        scene_order: None,
    };
    (id, command)
}

/// Remplace des champs d'une valeur ; un champ inconnu est refusé avec la liste des vrais.
fn patched<T>(value: &T, what: &str, fields: Option<&Map<String, Value>>) -> Result<T, String>
where
    T: serde::Serialize + serde::de::DeserializeOwned,
{
    let mut json = json_of(value)?;
    if let (Some(fields), Some(object)) = (fields, json.as_object_mut()) {
        object.extend(fields.iter().map(|(k, v)| (k.clone(), v.clone())));
    }
    serde_json::from_value(json).map_err(|e| format!("{what} : {e}"))
}

/// Petite planète de jeu : même pesanteur que la Terre, mais une orbite en quelques minutes.
#[must_use]
pub fn small_planet() -> Body {
    Body {
        model: None,
        name: "Planète".to_owned(),
        radius: 60_000.0,
        gravity: 9.81,
        day: 3_600.0,
        air: Some(Air {
            density: 1.225,
            scale: 900.0,
            top: 9_000.0,
        }),
        around: None,
        orbit: None,
    }
}

/// Crée ou règle le système d'astres.
///
/// # Errors
/// Préréglage ou astre d'attache inconnu, valeur impossible.
pub fn system_command(world: &mut World, request: SystemRequest) -> Result<Plan, String> {
    if request == SystemRequest::default() && system_of(world).is_some() {
        return Err(
            "rien à régler : donnez « preset », « bodies », « latitude » ou « warp »".into(),
        );
    }
    let found = system_of(world);
    let mut system = found.as_ref().map(|f| f.1.clone()).unwrap_or_default();
    match request.preset.as_deref() {
        None => {}
        Some("terre") => system.bodies = vec![earth()],
        Some("terre_lune") => system.bodies = vec![earth(), moon()],
        Some("petite") => system.bodies = vec![small_planet()],
        Some(other) => {
            return Err(format!(
                "préréglage « {other} » inconnu ; possibles : terre, terre_lune, petite"
            ));
        }
    }
    if let Some(bodies) = request.bodies {
        system.bodies = bodies;
    }
    match request.home {
        Some(home) => system.home = home,
        None if !system.bodies.iter().any(|b| b.name == system.home) => {
            system.home = (system.bodies.first())
                .map(|b| b.name.clone())
                .ok_or("il faut au moins un astre")?;
        }
        None => {}
    }
    system.latitude = request.latitude.unwrap_or(system.latitude);
    system.longitude = request.longitude.unwrap_or(system.longitude);
    system.warp = request.warp.unwrap_or(system.warp);
    let sky = system.sky()?;
    let solo = world.get_resource::<SpaceRules>().is_none_or(|r| r.solo);
    if request.warp.is_some() && system.warp > 1.0 && !solo {
        return Err(
            "le temps ne s'accélère qu'en solo : d'autres joueurs partagent ce monde".into(),
        );
    }
    let summary = format!(
        "{} astre(s), centre du monde sur {} à {:.1}° de latitude, temps × {}",
        sky.bodies().len(),
        system.home,
        system.latitude,
        system.warp
    );
    let value = json_of(&system)?;
    let (id, command) = match found {
        Some((entity, ..)) => {
            let id = se_ecs::ensure_id(world, entity).ok_or("système disparu")?;
            (id, set(id, "SpaceSystem", value))
        }
        None => create(
            world,
            vec![
                ("Name", json_of(&Name("Espace".into()))?),
                ("SpaceSystem", value),
            ],
        ),
    };
    Ok(Plan {
        command,
        id,
        summary,
    })
}

/// Modèles de vaisseaux prêts à l'emploi.
const KINDS: [(&str, &str); 4] = [
    ("rocket", "Fusée"),
    ("shuttle", "Navette"),
    ("lander", "Module d'atterrissage"),
    ("station", "Station spatiale"),
];

fn preset(kind: &str) -> Result<(&'static str, Spaceship), String> {
    let stage = |mass, fuel, thrust, length| Stage {
        mass,
        fuel,
        thrust,
        exhaust: 3_100.0,
        length,
    };
    let cabin = |floor: f32| {
        Some(Cabin {
            door: Vec3::new(0.0, floor + 0.05, 0.6),
            ..Cabin::default()
        })
    };
    let ship = match kind {
        "rocket" => Spaceship {
            plan: ShipPlan::default(),
            cabin: cabin(-4.7),
        },
        "shuttle" => Spaceship {
            plan: ShipPlan {
                stages: vec![stage(30_000.0, 8_000.0, 900_000.0, 12.0)],
                width: 8.0,
                piloting: Piloting::Arcade,
                turning: 60.0,
                ..ShipPlan::default()
            },
            cabin: cabin(-7.0),
        },
        "lander" => Spaceship {
            plan: ShipPlan {
                stages: vec![stage(4_000.0, 9_000.0, 60_000.0, 6.0)],
                width: 4.4,
                thrusters: 4_000.0,
                ..ShipPlan::default()
            },
            cabin: cabin(-5.0),
        },
        "station" => Spaceship {
            plan: ShipPlan {
                stages: vec![stage(90_000.0, 0.0, 0.0, 16.0)],
                width: 9.0,
                thrusters: 0.0,
                turning: 1.0,
                ..ShipPlan::default()
            },
            cabin: cabin(-7.0),
        },
        other => {
            let known: Vec<&str> = KINDS.iter().map(|(k, _)| *k).collect();
            return Err(format!(
                "sorte de vaisseau « {other} » inconnue ; sortes possibles : {}",
                known.join(", ")
            ));
        }
    };
    let label = KINDS
        .iter()
        .find(|(k, _)| *k == kind)
        .map_or("Vaisseau", |k| k.1);
    Ok((label, ship))
}

/// Heure du système au tick en cours.
fn now_of(world: &World, clock: &SpaceClock) -> f64 {
    clock.at(world.get_resource::<Tick>().map_or(0, |t| t.0) as f64)
}

/// Pose, met en orbite ou modifie un vaisseau. Le système d'astres est créé s'il manque.
///
/// # Errors
/// Sorte inconnue, plan impossible ou orbite sous le sol.
pub fn ship_command(world: &mut World, request: ShipRequest) -> Result<Plan, String> {
    let mut commands = Vec::new();
    if system_of(world).is_none() {
        commands.push(system_command(world, SystemRequest::default())?.command);
    }
    let (system, clock) = system_of(world).map(|(_, s, c)| (s, c)).unwrap_or_default();
    let sky = system.sky()?;
    let home = sky.find(&system.home).ok_or("astre d'attache inconnu")?;
    let now = now_of(world, &clock);

    let known = match request.id {
        Some(id) => {
            let entity = ship_entity(world, id)?;
            (world.get::<Spaceship>(entity).cloned()).zip(world.get::<SpaceFlight>(entity).cloned())
        }
        None => None,
    };
    let (label, base) = match (&known, request.kind.as_deref()) {
        (Some((ship, _)), None) => ("Vaisseau", ship.clone()),
        (_, kind) => preset(kind.unwrap_or("rocket"))?,
    };
    let mut ship = base;
    ship.plan = patched(&ship.plan, "plan", request.plan.as_ref())?;
    ship.plan.validate()?;
    if request.cabin.is_some() {
        ship.cabin = Some(patched(
            &ship.cabin.unwrap_or_default(),
            "cabin",
            request.cabin.as_ref(),
        )?);
    }

    let body = &sky.bodies()[home];
    let mut flight = known.as_ref().map(|k| k.1.clone()).unwrap_or_default();
    let moved = request.id.is_none() || request.position.is_some() || request.orbit.is_some();
    if moved {
        let bay = flight.bay;
        flight = start(&ship.plan, &system, body, now, &request)?;
        flight.bay = bay;
    } else if flight.state.fuel.len() != ship.plan.stages.len() {
        flight.state.fuel = ship.plan.fuelled().fuel;
        flight.state.dropped = 0;
    }
    let frame = Frame::at(body, (system.latitude, system.longitude), now);
    let nose = ship.plan.length(&flight.state) / 2.0;
    let t = nose_transform(&frame, &flight.state.motion, flight.state.attitude, nose);

    let summary = describe_plan(&ship, &flight);
    let id = if let Some(id) = request.id {
        commands.push(set(id, "Spaceship", json_of(&ship)?));
        if moved {
            commands.push(set(id, "SpaceFlight", json_of(&flight)?));
            commands.push(set(id, "Transform3d", json_of(&t)?));
        }
        if let Some(name) = request.name {
            commands.push(set(id, "Name", json_of(&Name(name))?));
        }
        id
    } else {
        let (id, command) = create(
            world,
            vec![
                (
                    "Name",
                    json_of(&Name(request.name.unwrap_or(label.into())))?,
                ),
                ("Transform3d", json_of(&t)?),
                ("Spaceship", json_of(&ship)?),
                ("SpaceFlight", json_of(&flight)?),
            ],
        );
        commands.push(command);
        for part in parts(&ship, id)? {
            let (_, command) = create(world, part);
            commands.push(command);
        }
        id
    };
    Ok(Plan {
        command: Command::Batch {
            label: format!("espace : {label}"),
            commands,
        },
        id,
        summary,
    })
}

fn start(
    plan: &ShipPlan,
    system: &SpaceSystem,
    body: &Body,
    now: f64,
    request: &ShipRequest,
) -> Result<SpaceFlight, String> {
    let mut flight = SpaceFlight {
        time: now,
        ..SpaceFlight::default()
    };
    let place = (system.latitude, system.longitude);
    if let Some(orbit) = request.orbit {
        let air = body.air.map_or(0.0, |a| a.top);
        if !(orbit.altitude.is_finite() && orbit.altitude > air && orbit.altitude < 1e10) {
            return Err(format!(
                "altitude {} m : au-dessus de l'air ({air} m) attendu",
                orbit.altitude
            ));
        }
        let turned = (body.spin() * now).to_degrees() % 360.0;
        let mut path = Orbit::circular(body.radius + orbit.altitude, orbit.inclination);
        path.ascending_node = (system.longitude + turned) % 360.0;
        path.mean_anomaly = orbit.ahead;
        path.validate()?;
        let mut state = plan.fuelled();
        state.body.clone_from(&body.name);
        state.motion = path.at(body.mu(), 0.0);
        // Nez vers l'arrière de l'orbite : l'amarre se présente à qui arrive.
        state.attitude =
            DQuat::from_rotation_arc(DVec3::Y, -state.motion.velocity.normalize_or(DVec3::X));
        flight.state = state;
        return Ok(flight);
    }
    let at = DVec3::from(request.position.unwrap_or_default());
    if !at.is_finite() || at.length() > body.radius / 2.0 {
        return Err("« position » trop loin du centre du monde ou invalide".into());
    }
    let mut state = on_pad(plan, body, (0.0, 0.0));
    let frame = Frame::at(body, place, now);
    state.motion = frame.fixed(body, at + DVec3::Y * (plan.length(&state) / 2.0));
    state.attitude = frame.turn;
    flight.state = state;
    Ok(flight)
}

fn describe_plan(ship: &Spaceship, flight: &SpaceFlight) -> String {
    let plan = &ship.plan;
    let mut text = format!(
        "{} étage(s), {:.0} m, {:.0} t, {:.0} m/s de réserve",
        plan.stages.len() - flight.state.dropped.min(plan.stages.len()),
        plan.length(&flight.state),
        plan.mass(&flight.state) / 1_000.0,
        plan.delta_v(&flight.state)
    );
    if plan.piloting == Piloting::Arcade {
        text.push_str(", pilotage facile");
    }
    if ship.cabin.is_some() {
        text.push_str(", intérieur où l'on marche");
    }
    text
}

type Part = Vec<(&'static str, Value)>;

/// Pièces d'un vaisseau : coques, flammes, et une cabine creuse avec trois hublots.
fn parts(ship: &Spaceship, id: EntityId) -> Result<Vec<Part>, String> {
    let plan = &ship.plan;
    let mut out: Vec<Part> = Vec::new();
    let radius = plan.width as f32 / 2.0;
    let mut piece = |name: &str,
                     stage: usize,
                     (at, turn, scale): (Vec3, f32, Vec3),
                     model: Option<(&str, [f32; 4])>,
                     solid: Option<ColliderShape3d>|
     -> Result<(), String> {
        let local = Transform3d {
            translation: at,
            rotation: Vec3::Y * turn,
            scale,
            ..Transform3d::IDENTITY
        };
        let parent = Parent {
            id,
            local: Some(LocalTransform::D3(local)),
        };
        let flame = name == "Flamme";
        let mut part: Part = vec![
            ("Name", json_of(&Name(name.to_owned()))?),
            ("Transform3d", json_of(&local)?),
            ("Parent", json_of(&parent)?),
            ("SpacePart", json_of(&SpacePart { stage, flame })?),
        ];
        if let Some((model, tint)) = model {
            part.push(("Model3d", json!({ "model": model, "tint": tint })));
        }
        if flame {
            part.push(("Material3d", json!({ "emissive": [6.0, 2.6, 0.9] })));
        }
        if name == "Plafonnier" {
            part.push(("Material3d", json!({ "emissive": [2.2, 2.1, 1.9] })));
            let lamp = json!({ "color": [1.0, 0.95, 0.86], "intensity": 5.0, "range": radius * 2.5, "shadows": false });
            part.push(("PointLight", lamp));
        }
        if let Some(shape) = solid {
            part.push(("Collider3d", json_of(&Collider3d::new(shape))?));
        }
        out.push(part);
        Ok(())
    };
    let white = [0.86, 0.87, 0.9, 1.0];
    let grey = [0.32, 0.34, 0.38, 1.0];
    let total: f32 = plan.stages.iter().map(|s| s.length as f32).sum();
    let mut low = -total;
    let last = plan.stages.len() - 1;
    for (i, stage) in plan.stages.iter().enumerate() {
        let length = stage.length as f32;
        let high = low + length;
        let deck = ship.cabin.map(|c| c.door.y - 0.05).filter(|_| i == last);
        // La coque pleine s'arrête sous le plancher de la cabine.
        let top = deck.map_or(high, |d| (d - 0.15).max(low + 0.05));
        let tall = top - low;
        piece(
            "Coque",
            i,
            (
                Vec3::Y * (low + tall / 2.0),
                0.0,
                Vec3::new(radius * 2.0, tall, radius * 2.0),
            ),
            Some(("@cylindre", if i % 2 == 0 { white } else { grey })),
            None,
        )?;
        if stage.thrust > 0.0 {
            piece(
                "Flamme",
                i,
                (
                    Vec3::Y * (low - length * 0.3),
                    0.0,
                    Vec3::new(radius * 1.3, 0.001, radius * 1.3),
                ),
                Some(("@cone", [1.0, 0.62, 0.25, 0.0])),
                None,
            )?;
        }
        if let Some(deck) = deck {
            cabin_parts(&mut piece, i, (deck, high, radius))?;
        }
        low = high;
    }
    Ok(out)
}

/// Plancher, paroi à douze pans, hublots et cône du nez.
#[allow(clippy::type_complexity)]
fn cabin_parts(
    piece: &mut impl FnMut(
        &str,
        usize,
        (Vec3, f32, Vec3),
        Option<(&str, [f32; 4])>,
        Option<ColliderShape3d>,
    ) -> Result<(), String>,
    stage: usize,
    (deck, top, radius): (f32, f32, f32),
) -> Result<(), String> {
    const SIDES: u32 = 12;
    let cube = |size: Vec3| {
        Some(ColliderShape3d::Box {
            half_extents: size / 2.0,
        })
    };
    let white = [0.86, 0.87, 0.9, 1.0];
    let floor = [0.24, 0.27, 0.33, 1.0];
    piece(
        "Plancher",
        stage,
        (
            Vec3::Y * (deck - 0.075),
            0.0,
            Vec3::new(radius * 2.0, 0.15, radius * 2.0),
        ),
        Some(("@cylindre", floor)),
        None,
    )?;
    let slab = Vec3::new(radius * 2.0, 0.6, radius * 2.0);
    piece(
        "Sol solide",
        stage,
        (Vec3::Y * (deck - 0.3), 0.0, Vec3::ONE),
        None,
        cube(slab),
    )?;
    // Le nez commence au-dessus des têtes.
    let ceiling = (deck + 3.0).min(top - 0.4);
    let thick = 0.12;
    // Les coins des pans touchent la coque, sans la dépasser.
    let (half, flat) = (std::f32::consts::PI / SIDES as f32).sin_cos();
    let width = 2.0 * radius * half;
    for side in 0..SIDES {
        let angle = side as f32 / SIDES as f32 * std::f32::consts::TAU;
        let out = Vec3::new(angle.sin(), 0.0, angle.cos()) * (radius * flat - thick / 2.0);
        let window = side % 4 == 0;
        let bands: &[(f32, f32)] = if window {
            &[(deck, deck + 0.9), (deck + 2.0, ceiling)]
        } else {
            &[(deck, ceiling)]
        };
        for (from, to) in bands {
            let size = Vec3::new(width, to - from, thick);
            piece(
                "Paroi",
                stage,
                (
                    out + Vec3::Y * ((from + to) / 2.0),
                    angle.to_degrees(),
                    size,
                ),
                Some(("@cube", white)),
                None,
            )?;
        }
        // La paroi arrête aussi au hublot.
        piece(
            "Paroi solide",
            stage,
            (
                out + Vec3::Y * ((deck + ceiling) / 2.0),
                angle.to_degrees(),
                Vec3::ONE,
            ),
            None,
            cube(Vec3::new(width, ceiling - deck, thick)),
        )?;
    }
    piece(
        "Plafonnier",
        stage,
        (Vec3::Y * (ceiling - 0.25), 0.0, Vec3::new(0.5, 0.06, 0.5)),
        Some(("@cylindre", [1.0, 0.97, 0.9, 1.0])),
        None,
    )?;
    let cone = top - ceiling;
    piece(
        "Nez",
        stage,
        (
            Vec3::Y * (ceiling + cone / 2.0),
            0.0,
            Vec3::new(radius * 2.0, cone, radius * 2.0),
        ),
        Some(("@cone", white)),
        None,
    )?;
    piece(
        "Plafond solide",
        stage,
        (Vec3::Y * (ceiling + 0.1), 0.0, Vec3::ONE),
        None,
        cube(Vec3::new(radius * 2.0, 0.2, radius * 2.0)),
    )
}

/// Lieu où revenir : celui demandé, sinon celui d'où l'on part, sinon le centre du monde.
pub(crate) fn landing_site(
    world: &mut World,
    flight: &SpaceFlight,
    at: Option<[f64; 3]>,
) -> Result<Option<glam::DVec3>, String> {
    let Some((_, system, clock)) = system_of(world) else {
        return Ok(None);
    };
    let sky = system.sky()?;
    let here = sky.find(&flight.state.body).map(|i| &sky.bodies()[i]);
    let Some(body) = here else {
        return Ok(None);
    };
    let now = now_of(world, &clock);
    if let Some(at) = at {
        let at = glam::DVec3::from(at);
        if !at.is_finite() || body.name != system.home {
            return Err(format!(
                "« at » est un point du monde, sur {} ; le vaisseau tourne autour de {}",
                system.home, body.name
            ));
        }
        let frame = Frame::at(body, (system.latitude, system.longitude), now);
        return Ok(Some(on_ground(body, frame.to_sky(at), now)));
    }
    if flight.state.landed {
        return Ok(Some(on_ground(body, flight.state.motion.position, now)));
    }
    let home = Frame::at(body, (system.latitude, system.longitude), now).origin;
    Ok((flight.pilot.site)
        .or_else(|| (body.name == system.home).then(|| on_ground(body, home, now))))
}

/// Donne un ordre au pilote ou à l'ordinateur de bord.
///
/// # Errors
/// Vaisseau absent ou détruit, ordre incomplet ou valeur impossible.
pub fn fly_command(world: &mut World, request: &FlyRequest) -> Result<Plan, String> {
    let entity = ship_entity(world, request.id)?;
    if let Some(names) = &request.keys {
        return keys_plan(world, entity, request, names);
    }
    crate::system::ready(world, entity);
    let mut flight = world.get::<SpaceFlight>(entity).cloned().ok_or(
        "ce vaisseau n'est pas prêt : son plan ou le système d'astres est faux (voir space_state)",
    )?;
    if request.goal.as_deref() == Some("undock") {
        return undock_plan(world, request.id);
    }
    if let Some(why) = &flight.state.destroyed {
        return Err(format!("vaisseau {} détruit : {why}", request.id.0));
    }
    let mut said = Vec::new();
    if let Some(goal) = request.goal.as_deref() {
        let goal = match goal {
            "stop" => Goal::None,
            "land" => Goal::Land,
            "orbit" => {
                let altitude = request.altitude.unwrap_or(400_000.0);
                if !(altitude.is_finite() && altitude > 1_000.0) {
                    return Err(format!("altitude {altitude} m : plus de 1 000 m attendu"));
                }
                Goal::Orbit { altitude }
            }
            "dock" => {
                let target = request
                    .target
                    .ok_or("« dock » demande « target », l'id du vaisseau ou de la station")?;
                if target == request.id {
                    return Err("un vaisseau ne s'amarre pas à lui-même".into());
                }
                ship_entity(world, target)?;
                Goal::Dock { target: target.0 }
            }
            other => {
                return Err(format!(
                    "but « {other} » inconnu ; possibles : orbit, dock, land, undock, stop"
                ));
            }
        };
        if flight.docked.is_some() && goal != Goal::None {
            return Err(format!(
                "le vaisseau {} est amarré : détachez-le d'abord",
                request.id.0
            ));
        }
        let site = landing_site(world, &flight, request.at)?;
        flight.pilot = Pilot {
            site,
            ..Pilot::new(goal)
        };
        flight.controls = Controls {
            hold: Hold::Steady,
            ..Controls::default()
        };
        said.push(goal_text(&flight.pilot));
    }
    let manual = request.throttle.is_some()
        || request.slide.is_some()
        || request.turn.is_some()
        || request.hold.is_some()
        || request.heading.is_some()
        || request.separate.is_some();
    if manual {
        if request.goal.is_none() {
            flight.pilot = Pilot::default();
        }
        let c = &mut flight.controls;
        let unit = |name: &str, v: f64, low: f64| {
            if v.is_finite() && (low..=1.0).contains(&v) {
                Ok(v)
            } else {
                Err(format!("« {name} » = {v} : de {low} à 1 attendu"))
            }
        };
        if let Some(v) = request.throttle {
            c.throttle = unit("throttle", v, 0.0)?;
        }
        for (name, given, slot) in [
            ("slide", request.slide, &mut c.slide),
            ("turn", request.turn, &mut c.turn),
        ] {
            if let Some(v) = given {
                for x in v {
                    unit(name, x, -1.0)?;
                }
                *slot = DVec3::from(v);
            }
        }
        if let Some(hold) = request.hold {
            c.hold = hold;
        }
        if let Some(heading) = request.heading {
            let wanted = DVec3::from(heading);
            if !wanted.is_finite() || wanted == DVec3::ZERO {
                return Err(
                    "« heading » : direction non nulle attendue, par exemple [1, 0, 0]".into(),
                );
            }
            let (_, system, clock) = system_of(world).ok_or("aucun système d'astres")?;
            let sky = system.sky()?;
            let home = sky.find(&system.home).ok_or("astre d'attache inconnu")?;
            let frame = Frame::at(
                &sky.bodies()[home],
                (system.latitude, system.longitude),
                now_of(world, &clock),
            );
            c.heading = frame.turn * wanted.normalize();
            c.hold = Hold::Heading;
        }
        c.separate = request.separate.unwrap_or(false);
        said.push(format!("moteur à {:.0} %", c.throttle * 100.0));
    }
    if said.is_empty() {
        return Err("aucun ordre : donnez « goal » (orbit, dock, land, stop) ou « throttle », « turn », « slide », « hold », « heading », « separate », « keys »".into());
    }
    Ok(Plan {
        command: set(request.id, "SpaceFlight", json_of(&flight)?),
        id: request.id,
        summary: said.join(", "),
    })
}

/// Tient des touches à la place du pilote : le même chemin qu'un joueur en ligne.
fn keys_plan(
    world: &World,
    ship: Entity,
    request: &FlyRequest,
    names: &[String],
) -> Result<Plan, String> {
    let alone: FlyRequest = serde_json::from_value(json!({ "id": request.id, "keys": names }))
        .map_err(|e| e.to_string())?;
    if *request != alone {
        return Err("« keys » se donne seul, sans autre ordre".into());
    }
    if world.get::<Helm>(ship).is_none() {
        return Err(format!(
            "personne aux commandes du vaisseau {} : installez un pilote avec space_board et pilot = true",
            request.id.0
        ));
    }
    let keys = HelmKeys {
        busy: world.get::<HelmKeys>(ship).is_some_and(|k| k.busy),
        ..HelmKeys::named(names)?
    };
    Ok(Plan {
        command: set(request.id, "HelmKeys", json_of(&keys)?),
        id: request.id,
        summary: format!("touches tenues : {}", keys.names().join(", ")),
    })
}

/// Détache un vaisseau de celui qui le porte.
fn undock_plan(world: &mut World, id: EntityId) -> Result<Plan, String> {
    let commands = crate::system::parted(world, id)?
        .into_iter()
        .map(|(ship, flight)| Ok(set(ship, "SpaceFlight", json_of(&flight)?)))
        .collect::<Result<Vec<_>, String>>()?;
    Ok(Plan {
        command: Command::Batch {
            label: "espace : détachement".into(),
            commands,
        },
        id,
        summary: "vaisseau détaché".into(),
    })
}

/// Déplacement à bord ou au pied du vaisseau.
///
/// # Errors
/// Vaisseau sans intérieur, en vol pour descendre, ou entité sans position 3D.
pub fn board_command(world: &mut World, request: &BoardRequest) -> Result<Plan, String> {
    let entity = entity_by_id(world, request.id).map_err(|e| e.to_string())?;
    if request.ship.is_none() && request.pilot.is_some() {
        return helm_plan(world, entity, request);
    }
    let mut t = world
        .get::<Transform3d>(entity)
        .copied()
        .ok_or_else(|| format!("l'entité {} n'a pas de Transform3d", request.id.0))?;
    let (place, mut summary) = match request.ship {
        Some(ship) => (
            berth(world, ship, request.at.map(Vec3::from))?,
            format!("à bord du vaisseau {}", ship.0),
        ),
        None => (foot(world, entity)?, "au pied du vaisseau".to_owned()),
    };
    t.set_position(place);
    let mut command = set(request.id, "Transform3d", json_of(&t)?);
    if let Some(ship) = request.ship.filter(|_| request.pilot == Some(true)) {
        summary.push_str(", aux commandes");
        let mut commands = vec![command];
        commands.extend(take_commands(world, entity, request.id, ship)?);
        command = Command::Batch {
            label: "espace : monter aux commandes".into(),
            commands,
        };
    }
    Ok(Plan {
        command,
        id: request.id,
        summary,
    })
}

/// Prend ou quitte les commandes, sans bouger.
fn helm_plan(world: &mut World, entity: Entity, request: &BoardRequest) -> Result<Plan, String> {
    let who = request.id;
    let (vessel, ship) = crate::cabin::ship_of(world, entity).ok_or_else(|| {
        format!(
            "l'entité {} n'est à bord d'aucun vaisseau : donnez « ship »",
            who.0
        )
    })?;
    let (commands, summary) = if request.pilot == Some(true) {
        (
            take_commands(world, entity, who, ship)?,
            format!("aux commandes du vaisseau {}", ship.0),
        )
    } else {
        if world.get::<Helm>(vessel).is_none_or(|h| h.pilot != who) {
            return Err(format!(
                "l'entité {} ne pilote pas le vaisseau {}",
                who.0, ship.0
            ));
        }
        let flight = let_go(world, vessel).ok_or("ce vaisseau n'est pas prêt")?;
        let mut commands = vec![set(ship, "SpaceFlight", json_of(&flight)?)];
        for name in ["Helm", "HelmKeys"] {
            commands.push(Command::RemoveComponent {
                id: ship,
                name: name.into(),
            });
        }
        (commands, format!("commandes du vaisseau {} libres", ship.0))
    };
    Ok(Plan {
        command: Command::Batch {
            label: "espace : commandes".into(),
            commands,
        },
        id: who,
        summary,
    })
}

fn take_commands(
    world: &mut World,
    entity: Entity,
    who: EntityId,
    ship: EntityId,
) -> Result<Vec<Command>, String> {
    let vessel = ship_entity(world, ship)?;
    check_free(world, who, vessel)?;
    let name = world
        .get::<Name>(entity)
        .map_or_else(|| format!("entité {}", who.0), |n| n.0.clone());
    let helm = Helm { pilot: who, name };
    Ok(vec![
        set(ship, "Helm", json_of(&helm)?),
        set(ship, "HelmKeys", json_of(&HelmKeys::default())?),
    ])
}

fn goal_text(pilot: &Pilot) -> String {
    match pilot.goal {
        Goal::None => "pilote seul aux commandes".into(),
        Goal::Orbit { altitude } => format!("mise en orbite à {:.0} km", altitude / 1_000.0),
        Goal::Dock { target } => format!("amarrage au vaisseau {target}"),
        Goal::Land => "retour au sol".into(),
    }
}

fn round(v: f64, digits: i32) -> f64 {
    let k = 10f64.powi(digits);
    (v * k).round() / k
}

/// Mesures du système, de tous ses vaisseaux et des passagers ; un seul vaisseau avec `id`.
///
/// # Errors
/// Pas de système, système mal réglé ou vaisseau absent.
pub fn describe(world: &mut World, id: Option<EntityId>) -> Result<Value, String> {
    let (_, system, clock) = system_of(world).ok_or(
        "aucun système d'astres : créez-le avec space_system ou un vaisseau avec space_ship",
    )?;
    let sky = system.sky()?;
    let now = now_of(world, &clock);
    let warp = world.get_resource::<SpaceReport>().map_or(1.0, |r| r.warp);
    if let Some(id) = id {
        ship_entity(world, id)?;
    }
    let mut rows: Vec<(EntityId, Entity)> = world
        .query_filtered::<(&EntityId, Entity), bevy_ecs::query::With<Spaceship>>()
        .iter(world)
        .map(|(i, e)| (*i, e))
        .filter(|(i, _)| id.is_none_or(|id| id == *i))
        .collect();
    rows.sort_unstable();
    let ships: Vec<Value> = rows
        .iter()
        .filter_map(|(id, e)| describe_ship(world, &sky, *id, *e, now))
        .collect();
    Ok(json!({
        "time": round(now, 2),
        "warp": round(warp, 3),
        "home": system.home,
        "latitude": system.latitude,
        "longitude": system.longitude,
        "bodies": sky.bodies().iter().map(|b| json!({
            "name": b.name, "radius": b.radius, "gravity": b.gravity,
            "air_top": b.air.map(|a| a.top), "around": b.around,
        })).collect::<Vec<_>>(),
        "ships": ships,
    }))
}

fn describe_ship(
    world: &mut World,
    sky: &Sky,
    id: EntityId,
    entity: Entity,
    now: f64,
) -> Option<Value> {
    let ship = world.get::<Spaceship>(entity)?.clone();
    let flight = world.get::<SpaceFlight>(entity)?.clone();
    let name = world.get::<Name>(entity).map(|n| n.0.clone());
    let state = &flight.state;
    let body = &sky.bodies()[sky.find(&state.body)?];
    let m = &state.motion;
    let altitude = m.position.length() - body.radius;
    let ground_speed = (m.velocity - body.surface_velocity(m.position)).length();
    let climb = m.velocity.dot(m.position.normalize_or_zero());
    let mut out = json!({
        "id": id, "name": name, "body": state.body,
        "altitude": round(altitude, 1),
        "height": round(flight.reading.height, 2),
        "speed": round(m.velocity.length(), 3),
        "ground_speed": round(ground_speed, 3),
        "climb": round(climb, 3),
        "landed": state.landed,
        "docked_to": flight.docked.map(|d| d.to),
        "mass": round(ship.plan.mass(state), 0),
        "fuel": state.fuel.iter().skip(state.dropped).map(|f| round(*f, 0)).collect::<Vec<_>>(),
        "delta_v": round(ship.plan.delta_v(state), 0),
        "stages_left": ship.plan.stages.len() - state.dropped,
        "hull_temperature": round(state.temperature, 0),
        "felt_g": round(flight.reading.felt.length() / 9.80665, 2),
        "throttle": round(flight.controls.throttle, 2),
        "computer": { "goal": goal_text(&flight.pilot), "phase": flight.pilot.phase, "trouble": flight.pilot.trouble },
        "destroyed": state.destroyed,
    });
    if !state.landed {
        let orbit = Orbit::of(body.mu(), m, now);
        out["orbit"] = json!({
            "lowest": round(orbit.lowest() - body.radius, 0),
            "highest": orbit.highest().map(|h| round(h - body.radius, 0)),
            "period_minutes": orbit.period(body.mu()).map(|p| round(p / 60.0, 3)),
            "inclination": round(orbit.inclination, 3),
            "eccentricity": round(orbit.eccentricity, 6),
        });
    }
    if let (Some(gravity), Some(number)) = (gravity_on_board(&ship, Some(&flight)), flight.bay) {
        let center = crate::cabin::bay(number);
        let mut aboard: Vec<Value> = world
            .query_filtered::<(&EntityId, &Transform3d), bevy_ecs::query::Without<crate::components::CabinSolid>>()
            .iter(world)
            .filter(|(_, t)| t.translation.y < 0.0 && bay_around(t.position()) == Some(center))
            .map(|(id, t)| {
                let p = t.position() - center;
                json!({ "id": id, "at": [round(p.x, 3), round(p.y, 3), round(p.z, 3)] })
            })
            .collect();
        aboard.sort_by_key(|v| v["id"].as_u64());
        out["cabin"] = json!({ "center": center.to_array(), "gravity": gravity, "door": ship.cabin.map(|c| c.door), "aboard": aboard });
    }
    if let Some(helm) = world.get::<Helm>(entity) {
        let keys = world.get::<HelmKeys>(entity).map(HelmKeys::names);
        out["helm"] =
            json!({ "pilot": helm.pilot, "name": helm.name, "keys": keys.unwrap_or_default() });
    }
    if let Goal::Dock { target } = flight.pilot.goal
        && !matches!(flight.pilot.phase, Phase::Done)
        && let Ok(other) = ship_entity(world, EntityId(target))
        && let Some(other) = world.get::<SpaceFlight>(other)
        && other.state.body == state.body
    {
        out["target_distance"] = json!(round(other.state.motion.position.distance(m.position), 1));
    }
    Some(out)
}
