//! Côté serveur : la ville habitée (piétons, circulation, voitures à conduire, commerces).

use se_core::CellMap;
use std::sync::Arc;

use glam::{Vec2, Vec3};
use se_command::EntityId;
use se_core::{Engine, FixedStep, SimLod};
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::query::{Has, Or, With, Without};
use se_ecs::resource::Resource;
use se_ecs::world::World;
use se_ecs::{Animator, CrowdLook, Environment, Model3d, Name, Transform3d};
use se_gameplay::{Inventory, Shop, ShopEntry, Wallet};
use se_nav::{
    CrowdSettings, EXTERNAL_OBSTACLE_BIT, Footprint, NavAgent, NavConfig, NavGroundSource, NavMesh,
    NavMode, NavWander, NavWorld, Rng,
};
use se_net::{NetServer, NoticeKind, Player, Replicated, ServerConfig, ServerEvent};
use se_populate::{CROSSWALK, Pedestrian, TrafficCar, TrafficParams, TrafficSim};
use se_vehicle::{GroundResource, Seated, Seats, Vehicle, VehicleKind, VehicleState};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::ground::SharedGround;
use crate::{
    BUY_MESSAGE_KIND, CITY_MESSAGE_KIND, CityGround, LivingCity, LivingCityError, LivingPlan,
};

/// Modèle des piétons (LOD `_lod1` / `_lod2` trouvés seuls par le rendu de foule).
pub const WALKER_MODEL: &str = "models/personnage_lod0.glb";
/// Modèle des voitures de la circulation.
pub const CAR_MODEL: &str = "models/vehicles/car.glb";
/// Distance (m) à laquelle un commerce sert un joueur.
pub const SHOP_REACH: f32 = 4.0;
/// Une voiture abandonnée retourne à sa place après ce délai (s).
const ABANDONED_AFTER: f32 = 90.0;
/// Les commerces se réapprovisionnent d'une unité à cette période (s).
const RESTOCK_EVERY: f32 = 20.0;

/// Couleurs des voitures.
const CAR_COLORS: [[f32; 4]; 8] = [
    [0.92, 0.92, 0.94, 1.0],
    [0.08, 0.09, 0.11, 1.0],
    [0.72, 0.08, 0.07, 1.0],
    [0.10, 0.25, 0.62, 1.0],
    [0.45, 0.48, 0.52, 1.0],
    [0.85, 0.62, 0.10, 1.0],
    [0.12, 0.42, 0.22, 1.0],
    [0.95, 0.80, 0.15, 1.0],
];
/// Teintes des piétons.
const WALKER_TINTS: [[f32; 4]; 6] = [
    [1.0, 1.0, 1.0, 1.0],
    [0.95, 0.75, 0.70, 1.0],
    [0.70, 0.82, 1.0, 1.0],
    [0.78, 0.95, 0.75, 1.0],
    [1.0, 0.92, 0.65, 1.0],
    [0.75, 0.72, 0.80, 1.0],
];

/// Dessous du toit et coussins de `car.glb`, depuis son origine (m).
const CAR_ROOF: f32 = 0.68;
/// Voir [`CAR_ROOF`].
const CAR_CUSHION: f32 = -0.24;

/// Entité créée par la ville : reconstruite à chaque démarrage, même après la restauration
/// d'un instantané du monde.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LivingPart {}

/// Voiture à conduire : sa place, et le temps passé sans occupant loin d'elle.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
struct ParkedCar {
    home: VehicleState,
    idle: f32,
}

/// Sol de la ville, lu par le système des joueurs.
#[derive(Resource, Clone)]
struct CityGroundResource(Arc<CityGround>);

/// Ville active d'un serveur.
#[derive(Debug, Clone)]
pub struct CityServer {
    /// Plan de la ville.
    pub plan: Arc<LivingPlan>,
    /// Sol et murs.
    pub ground: Arc<CityGround>,
    payload: Value,
    shops: Vec<Entity>,
    /// Piétons créés.
    pub walkers: usize,
    /// Voitures de la circulation créées.
    pub cars: usize,
}

/// Enregistre les composants et les systèmes de la ville. À appeler avant le chargement de
/// la scène ou d'un instantané ; sans [`LivingCity`] dans le monde, tout reste inactif.
///
/// # Errors
/// Nom de composant déjà pris.
pub fn install_server(engine: &mut Engine) -> Result<(), LivingCityError> {
    if engine.registry.contains("LivingCity") {
        return Ok(());
    }
    engine.registry.register::<LivingCity>("LivingCity")?;
    engine.registry.register::<LivingPart>("LivingPart")?;
    se_populate::install_traffic(engine)?;
    engine.add_fixed_systems(city_step);
    Ok(())
}

/// Système exclusif : obstacles vus par la circulation, retour
/// des voitures abandonnées, réapprovisionnement.
fn city_step(world: &mut World) {
    let Some(CityGroundResource(ground)) = world.get_resource::<CityGroundResource>().cloned()
    else {
        return;
    };
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    let new: Vec<Entity> = world
        .query_filtered::<Entity, (With<Player>, Without<Pedestrian>)>()
        .iter(world)
        .collect();
    for entity in new {
        world.entity_mut(entity).insert(Pedestrian);
    }
    step_parked_cars(world, &ground, dt);
    hold_walkers(world, dt);
    restock(world, dt);
}

/// Piéton arrêté devant une voiture ou au feu : sa vitesse de marche, depuis combien de temps,
/// et vers où il regarde (degrés ; la foule le pousse sans le faire changer de trottoir).
#[derive(Component, Debug, Clone, Copy, PartialEq)]
struct Waiting {
    speed: f32,
    since: f32,
    facing: f32,
}

/// Avancée d'un piéton : d'où il est parti, et temps de marche depuis, sans s'en éloigner.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
struct Headway {
    from: Vec2,
    walked: f32,
}

/// Un piéton qui marche depuis ce temps (s) sans s'éloigner de [`STRIDE`] mètres est pris dans
/// une foule arrêtée à un coin de rue : il se faufile, puis reprend ses distances.
const SQUEEZE_AFTER: f32 = 4.0;
/// Coincé depuis ce temps (s) entre une voiture garée et un mur, il coupe au travers.
const CUT_THROUGH_AFTER: f32 = 10.0;
/// Voir [`SQUEEZE_AFTER`].
const STRIDE: f32 = 2.0;

/// Piéton qui contourne une voiture : sens de rotation gardé autour d'elle (il n'hésite pas
/// entre les deux côtés), et temps depuis le dernier contact.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
struct Detour {
    sense: f32,
    clear: f32,
}

/// Un piéton attend au plus ce temps (s) devant une voiture arrêtée sur son passage, puis
/// passe : elle l'attend elle aussi.
const MAX_WAIT: f32 = 4.0;
/// Voiture vue par les piétons : centre, avant, et `true` si elle est garée.
type CarSpot = (Vec2, Vec2, bool);
/// Demi-tailles (largeur, longueur) d'une voiture, marge comprise (m).
const CAR_HALF: Vec2 = Vec2::new(1.25, 2.5);

/// Distance (m), sur chaque axe, au-delà de laquelle un point ne peut plus toucher une voiture :
/// un peu plus que sa demi-diagonale.
const CAR_REACH: Vec2 = Vec2::splat(2.8);

/// Piéton au contact d'une voiture (centre et avant) : position ramenée au bord et avancée le
/// long de la carrosserie, sens suivi.
fn slide_around(
    (at, forward): (Vec2, Vec2),
    p: Vec2,
    heading: Vec2,
    step: f32,
    sense: Option<f32>,
) -> (Vec2, f32) {
    let side = Vec2::new(-forward.y, forward.x);
    let d = p - at;
    let local = Vec2::new(d.dot(side), d.dot(forward));
    let gap = CAR_HALF - local.abs();
    // Face la plus proche : sa normale, et le point ramené dessus.
    let (normal, on_face) = if gap.x < gap.y {
        let s = 1f32.copysign(local.x);
        (Vec2::new(s, 0.0), Vec2::new(s * CAR_HALF.x, local.y))
    } else {
        let s = 1f32.copysign(local.y);
        (Vec2::new(0.0, s), Vec2::new(local.x, s * CAR_HALF.y))
    };
    let along = normal.perp();
    let wish = Vec2::new(heading.dot(side), heading.dot(forward)).dot(along);
    // Premier contact : du côté où il va déjà, sinon vers le coin le plus proche.
    let sense = sense.unwrap_or_else(|| {
        1f32.copysign(if wish.abs() > 0.5 {
            wish
        } else {
            on_face.dot(along)
        })
    });
    let moved = on_face + along * sense * step * (1.0 - wish * sense).max(0.0);
    (at + side * moved.x + forward * moved.y, sense)
}

/// Les piétons traversent au feu, s'arrêtent devant une voiture de la circulation et
/// contournent les voitures garées (les voitures, elles, freinent devant ceux qui sont sur la
/// chaussée : [`se_populate::traffic_step`]).
fn hold_walkers(world: &mut World, dt: f32) {
    let traffic = world.remove_resource::<TrafficSim>();
    hold_walkers_with(world, traffic.as_ref(), dt);
    if let Some(traffic) = traffic {
        world.insert_resource(traffic);
    }
}

fn hold_walkers_with(world: &mut World, traffic: Option<&TrafficSim>, dt: f32) {
    const CELL: f32 = 8.0;
    let cell = |p: Vec2| ((p.x / CELL).floor() as i32, (p.y / CELL).floor() as i32);
    let ahead = |yaw_degrees: f32| {
        let yaw = yaw_degrees.to_radians();
        Vec2::new(-yaw.sin(), -yaw.cos())
    };
    // Voitures par case : centre, avant, garée ou non.
    let mut grid: CellMap<(i32, i32), Vec<CarSpot>> = CellMap::default();
    let mut cars = world
        .query_filtered::<(&Transform3d, Has<TrafficCar>), Or<(With<TrafficCar>, With<VehicleState>)>>(
        );
    for (t, traffic) in cars.iter(world) {
        let p = Vec2::new(t.translation.x, t.translation.z);
        grid.entry(cell(p))
            .or_default()
            .push((p, ahead(t.rotation.y), !traffic));
    }
    let car_at = |p: Vec2| {
        // Seules les cases où peut se trouver le centre d'une voiture qui touche `p`.
        let ((x0, z0), (x1, z1)) = (cell(p - CAR_REACH), cell(p + CAR_REACH));
        (x0..=x1)
            .flat_map(|x| (z0..=z1).map(move |z| (x, z)))
            .filter_map(|key| grid.get(&key))
            .flatten()
            .find(|(at, forward, _)| {
                let d = p - *at;
                d.dot(*forward).abs() < CAR_HALF.y && d.perp_dot(*forward).abs() < CAR_HALF.x
            })
            .copied()
    };
    let mut stop = Vec::new();
    let mut go = Vec::new();
    let mut detours = Vec::new();
    let mut walkers = world.query_filtered::<(
        Entity,
        &mut Transform3d,
        &mut NavAgent,
        &mut Animator,
        Option<&mut Waiting>,
        Option<&mut Detour>,
        Option<&mut Headway>,
    ), With<LivingPart>>();
    for (entity, mut t, mut agent, mut animator, waiting, detour, headway) in
        walkers.iter_mut(world)
    {
        let p = Vec2::new(t.translation.x, t.translation.z);
        if let Some(w) = waiting.as_ref().filter(|_| agent.speed == 0.0)
            && t.rotation.y != w.facing
        {
            t.rotation.y = w.facing;
        }
        let mut cut_through = false;
        if let Some(mut way) = headway {
            if p.distance(way.from) > STRIDE {
                *way = Headway {
                    from: p,
                    walked: 0.0,
                };
                if agent.separation == 0.0 {
                    agent.separation = NavAgent::default().separation;
                }
            } else if agent.speed > 0.0 {
                way.walked += dt;
                cut_through = way.walked > CUT_THROUGH_AFTER;
                if way.walked > SQUEEZE_AFTER && agent.separation != 0.0 {
                    agent.separation = 0.0;
                }
            }
        }
        let heading = ahead(t.rotation.y);
        // Au contact d'une voiture garée : il la longe au lieu de la traverser.
        let touching = car_at(p).filter(|_| !cut_through);
        if let Some((at, forward, true)) = touching {
            let sense = detour.as_ref().map(|d| d.sense);
            let (to, sense) = slide_around((at, forward), p, heading, agent.speed * dt, sense);
            t.translation.x = to.x;
            t.translation.z = to.y;
            match detour {
                Some(mut d) => d.clear = 0.0,
                None => detours.push((entity, Some(Detour { sense, clear: 0.0 }))),
            }
        } else if let Some(mut d) = detour {
            d.clear += dt;
            if d.clear > 1.0 {
                detours.push((entity, None));
            }
        }
        let inside = touching.is_some();
        let next = p + heading * 0.9;
        let hold = !inside && car_at(next).is_some_and(|(_, _, parked)| !parked);
        // Du trottoir, il ne s'engage que si les voitures ont le rouge assez longtemps.
        let walking = waiting.as_ref().map_or(agent.speed, |w| w.speed);
        let red_man = traffic.is_some_and(|sim| {
            sim.network.crosswalk_at(p).is_none() && !sim.can_cross(next, walking)
        });
        match waiting {
            None if hold || red_man => {
                stop.push((
                    entity,
                    Waiting {
                        speed: agent.speed,
                        since: 0.0,
                        facing: t.rotation.y,
                    },
                ));
                agent.speed = 0.0;
                "repos".clone_into(&mut animator.clip);
            }
            Some(mut w) => {
                // Au feu, le temps d'attente devant une voiture ne court pas.
                w.since = if red_man { 0.0 } else { w.since + dt };
                if red_man && agent.speed != 0.0 {
                    w.facing = t.rotation.y;
                    agent.speed = 0.0;
                    "repos".clone_into(&mut animator.clip);
                }
                if agent.speed == 0.0 && !red_man && (!hold || w.since > MAX_WAIT) {
                    agent.speed = w.speed;
                    "marche".clone_into(&mut animator.clip);
                }
                // Gardé tant qu'il contourne la voiture : il ne s'arrête pas deux fois.
                if !hold && !red_man && !inside {
                    go.push(entity);
                }
            }
            None => {}
        }
    }
    for (entity, detour) in detours {
        match detour {
            Some(d) => world.entity_mut(entity).insert(d),
            None => world.entity_mut(entity).remove::<Detour>(),
        };
    }
    for (entity, waiting) in stop {
        world.entity_mut(entity).insert(waiting);
    }
    for entity in go {
        world.entity_mut(entity).remove::<Waiting>();
    }
}

fn step_parked_cars(world: &mut World, ground: &CityGround, dt: f32) {
    let mut mark = Vec::new();
    let mut unmark = Vec::new();
    let mut back = Vec::new();
    let mut cars = world.query::<(
        Entity,
        &mut ParkedCar,
        &VehicleState,
        Option<&Seats>,
        Option<&Pedestrian>,
    )>();
    for (entity, mut car, state, seats, seen) in cars.iter_mut(world) {
        let occupied = seats.is_some_and(|s| s.count() > 0);
        // Sur la chaussée, la circulation s'arrête derrière elle ; garée, elle l'ignore.
        let on_road = ground.height(state.position.x, state.position.z) == 0.0;
        match (occupied || on_road, seen.is_some()) {
            (true, false) => mark.push(entity),
            (false, true) => unmark.push(entity),
            _ => {}
        }
        let away = state.position.distance(car.home.position) > 2.0;
        if occupied || !away {
            if car.idle != 0.0 {
                car.idle = 0.0;
            }
            continue;
        }
        car.idle += dt;
        if car.idle > ABANDONED_AFTER {
            car.idle = 0.0;
            back.push((entity, car.home));
        }
    }
    for entity in mark {
        world.entity_mut(entity).insert(Pedestrian);
    }
    for entity in unmark {
        world.entity_mut(entity).remove::<Pedestrian>();
    }
    for (entity, home) in back {
        let mut e = world.entity_mut(entity);
        let base = e.get::<Transform3d>().copied().unwrap_or_default();
        e.insert((home, home.transform(&base)));
    }
}

#[derive(Resource, Default)]
struct RestockClock(f32);

fn restock(world: &mut World, dt: f32) {
    let mut clock = world.get_resource_or_insert_with(RestockClock::default);
    clock.0 += dt;
    if clock.0 < RESTOCK_EVERY {
        return;
    }
    clock.0 = 0.0;
    let mut shops = world.query_filtered::<&mut Shop, With<LivingPart>>();
    for mut shop in shops.iter_mut(world) {
        if shop.entries.iter().all(|e| e.stock >= e.target) {
            continue;
        }
        for entry in &mut shop.entries {
            if entry.stock < entry.target {
                entry.stock += 1;
            }
        }
    }
}

/// Construit la ville décrite par le premier [`LivingCity`] du monde (scène chargée ou
/// instantané restauré). `None` s'il n'y en a pas.
///
/// # Errors
/// Réglages hors limites, navmesh impossible.
pub fn populate_from_scene(engine: &mut Engine) -> Result<Option<CityServer>, LivingCityError> {
    let Some((root, settings)) = engine
        .world
        .query::<(Entity, &LivingCity)>()
        .iter(&engine.world)
        .next()
        .map(|(e, c)| (e, c.clone()))
    else {
        return Ok(None);
    };
    let plan = Arc::new(LivingPlan::new(&settings)?);
    let ground = Arc::new(CityGround::new(&plan));
    let world = &mut engine.world;
    let old: Vec<Entity> = world
        .query_filtered::<Entity, With<LivingPart>>()
        .iter(world)
        .collect();
    for entity in old {
        world.despawn(entity);
    }
    ground.make_solid(world, root)?;
    world.insert_resource(CityGroundResource(ground.clone()));
    let shared = Arc::new(SharedGround(ground.clone()));
    world.insert_resource(GroundResource {
        ground: shared.clone(),
        owner: Some(root),
    });
    world.insert_resource(NavGroundSource(shared.clone()));

    let walkers = spawn_walkers(world, &plan, shared)?;
    let traffic = TrafficSim::new(
        &plan.city,
        TrafficParams {
            seed: settings.seed,
            cars: settings.cars,
            planes: 0,
            ..TrafficParams::default()
        },
    )?;
    let cars = traffic.cars.len();
    for index in 0..cars {
        let Some(pose) = traffic.car_pose(index) else {
            continue;
        };
        world.spawn((
            Model3d {
                tint: CAR_COLORS[index % CAR_COLORS.len()],
                ..Model3d::new(CAR_MODEL)
            },
            Transform3d {
                translation: pose.position,
                rotation: Vec3::new(0.0, pose.yaw_degrees, 0.0),
                ..Transform3d::IDENTITY
            },
            TrafficCar {
                index: index as u32,
            },
            LivingPart {},
            Replicated,
        ));
    }
    world.insert_resource(traffic);
    spawn_parked(world, &plan, &ground);
    let shops = spawn_shops(world, &plan);
    if world.query::<&Environment>().iter(world).next().is_none() {
        world.spawn((
            Environment {
                time_of_day: settings.hour,
                day_length: 0.0,
                ..Environment::default()
            },
            LivingPart {},
        ));
    }
    se_command::assign_ids(&mut engine.world, &engine.registry);
    let payload = serde_json::to_value(&settings)
        .map_err(|e| LivingCityError::Invalid(format!("réglages impossibles à envoyer : {e}")))?;
    Ok(Some(CityServer {
        plan,
        ground,
        payload,
        shops,
        walkers,
        cars,
    }))
}

/// Navmesh (trottoirs et passages piétons) et piétons qui vont d'un commerce à l'autre.
fn spawn_walkers(
    world: &mut World,
    plan: &LivingPlan,
    ground: Arc<SharedGround>,
) -> Result<usize, LivingCityError> {
    if plan.settings.walkers == 0 {
        return Ok(0);
    }
    let bounds = plan.city.bounds;
    // Chaussées et centres des carrefours interdits : on marche sur les trottoirs et on
    // traverse sur les passages, au feu.
    let roads = plan
        .network
        .road_segments(CROSSWALK)
        .into_iter()
        .chain(plan.network.crossroads())
        .map(|(center, half)| Footprint::rect(center, half));
    let parked = plan
        .parked
        .iter()
        .map(|p| Footprint::rect(p.position, Vec2::splat(1.0)));
    let obstacles = plan
        .city
        .obstacles(&plan.kit)
        .into_iter()
        .chain(roads)
        .chain(parked)
        .enumerate()
        .map(|(i, f)| (EXTERNAL_OBSTACLE_BIT | i as u64, f));
    let config = NavConfig {
        min: (bounds.min - Vec2::splat(8.0)).to_array(),
        max: (bounds.max + Vec2::splat(8.0)).to_array(),
        ..NavConfig::default()
    };
    let mesh = NavMesh::build(config, ground, obstacles)?;
    let targets = plan.destinations();
    let mut rng = Rng::new(plan.settings.seed ^ 0x9E37);
    let mut made = 0usize;
    let mut tries = 0u32;
    while made < plan.settings.walkers as usize && tries < plan.settings.walkers * 50 {
        tries += 1;
        let p = bounds.min + Vec2::new(rng.next_f32(), rng.next_f32()) * bounds.size();
        if !mesh.is_walkable(p) {
            continue;
        }
        let speed = 1.2 + 0.6 * rng.next_f32();
        world.spawn((
            Model3d {
                tint: WALKER_TINTS[made % WALKER_TINTS.len()],
                ..Model3d::new(WALKER_MODEL)
            },
            Transform3d::from_xyz(p.x, mesh.height(p), p.y),
            Animator {
                clip: "marche".to_owned(),
                time: rng.next_f32(),
                speed: speed / 1.4,
                looping: true,
            },
            NavAgent {
                speed,
                mode: NavMode::Path,
                ..NavAgent::default()
            },
            NavWander {
                targets: targets.clone(),
                nearest: 6,
                rng: Rng::new(plan.settings.seed.wrapping_add(made as u64 + 1)),
                ..NavWander::default()
            },
            SimLod::with_phase(made as u64 + 1),
            Headway {
                from: p,
                walked: 0.0,
            },
            LivingPart {},
            Replicated,
        ));
        made += 1;
    }
    world.insert_resource(NavWorld::new(mesh, CrowdSettings::default()));
    Ok(made)
}

fn spawn_parked(world: &mut World, plan: &LivingPlan, ground: &Arc<CityGround>) {
    let kind = VehicleKind::Car;
    let shared = SharedGround(ground.clone());
    for (k, spot) in plan.parked.iter().enumerate() {
        let mut vehicle = Vehicle::new(kind);
        // Le toit de ce modèle est bas : assis plus bas, le conducteur tient dessous.
        vehicle.cabin.roof = Some(CAR_ROOF);
        vehicle.cabin.cushions = (0..vehicle.seat_count())
            .map(|seat| {
                let at = se_vehicle::seat_offset(&vehicle.params, seat);
                [at.x, CAR_CUSHION, at.z]
            })
            .collect();
        let home =
            se_vehicle::initial_state(&vehicle.params, &shared, spot.position, None, spot.yaw);
        let model = Model3d {
            tint: CAR_COLORS[(k + 2) % CAR_COLORS.len()],
            ..Model3d::new(se_vehicle::default_model_path(kind))
        };
        world.spawn((
            Name(format!("Voiture garée {k}")),
            model,
            home.transform(&Transform3d::IDENTITY),
            Seats::empty(vehicle.seat_count()),
            vehicle,
            home,
            ParkedCar { home, idle: 0.0 },
            LivingPart {},
            Replicated,
        ));
    }
}

fn spawn_shops(world: &mut World, plan: &LivingPlan) -> Vec<Entity> {
    plan.shops
        .iter()
        .map(|spot| {
            let entries = spot
                .items
                .iter()
                .enumerate()
                .map(|(k, item)| {
                    let stock = 20 + (k as u32) * 5;
                    ShopEntry {
                        item: (*item).to_owned(),
                        stock,
                        price: 3 + (k as i64) * 4,
                        target: stock,
                    }
                })
                .collect();
            world
                .spawn((
                    Name(spot.name.clone()),
                    Shop {
                        entries,
                        coins: 200,
                        buy_ratio: 0.6,
                    },
                    Transform3d::from_xyz(spot.door.x, spot.ground, spot.door.y),
                    LivingPart {},
                ))
                .id()
        })
        .collect()
}

impl CityServer {
    /// Point d'arrivée des joueurs, si le `.seserver` laisse celui par défaut (0, 0) : le
    /// centre de la ville peut être dans un bâtiment.
    pub fn configure(&self, config: &mut ServerConfig) {
        if config.spawn == Vec2::ZERO {
            let p = self.plan.spawn_point();
            config.spawn = Vec2::new(p.x, -p.y);
        }
    }

    /// Arrivées : réglages du décor pour le client, porte-monnaie et sac pour l'avatar.
    pub fn on_events(&self, net: &mut NetServer, world: &mut World, events: &[ServerEvent]) {
        for event in events {
            let ServerEvent::PlayerJoined {
                client_id, net_id, ..
            } = event
            else {
                continue;
            };
            net.send_extension(*client_id, CITY_MESSAGE_KIND, self.payload.clone());
            let Some(entity) = net.entity_of(*net_id) else {
                continue;
            };
            se_vehicle::seats::ensure_id(world, entity);
            let mut e = world.entity_mut(entity);
            if !e.contains::<Wallet>() {
                e.insert(Wallet {
                    coins: self.plan.settings.coins,
                });
            }
            // Sa couleur va sur sa chemise, pas sur son visage.
            if let Some(mut model) = e.get_mut::<Model3d>() {
                let [r, g, b, _] = std::mem::replace(&mut model.tint, [1.0; 4]);
                e.insert(CrowdLook {
                    top: Some([r, g, b]),
                    height: 1.0,
                    build: 1.0,
                    ..CrowdLook::generate(u64::from(*net_id))
                });
            }
            if !e.contains::<Inventory>() {
                e.insert(Inventory::default());
            }
        }
    }

    /// Achats demandés par les joueurs : le serveur décide (distance, stock, argent) et
    /// répond par une notification.
    pub fn pump(&self, net: &mut NetServer, engine: &mut Engine) {
        for message in net.drain_extensions_of(BUY_MESSAGE_KIND) {
            let slot = message.payload.get("slot").and_then(Value::as_u64);
            let Some(entity) = net.entity_of(message.net_id) else {
                continue;
            };
            let text = match self.buy(engine, entity, slot.unwrap_or(0) as usize) {
                Ok(text) | Err(text) => text,
            };
            net.notify(message.net_id, NoticeKind::Info, &text);
        }
    }

    fn buy(&self, engine: &mut Engine, buyer: Entity, slot: usize) -> Result<String, String> {
        let world = &mut engine.world;
        if world.get::<Seated>(buyer).is_some() {
            return Err("Descends du véhicule pour acheter (F).".to_owned());
        }
        let at = world
            .get::<Transform3d>(buyer)
            .map(|t| Vec2::new(t.translation.x, t.translation.z))
            .ok_or("Position inconnue.")?;
        let (index, spot) = nearest_shop(&self.plan, at)
            .ok_or_else(|| "Aucun commerce à portée : approche-toi d'une enseigne.".to_owned())?;
        let item = spot
            .items
            .get(slot)
            .ok_or_else(|| format!("{} vend {} articles.", spot.name, spot.items.len()))?;
        let shop = self
            .shops
            .get(index)
            .and_then(|e| world.get::<EntityId>(*e))
            .ok_or("Commerce fermé.")?
            .0;
        let buyer_id = world.get::<EntityId>(buyer).ok_or("Acheteur inconnu.")?.0;
        let done = se_gameplay::call_direct(
            world,
            &engine.registry,
            "shop.buy",
            &json!({ "buyer": buyer_id, "shop": shop, "item": item, "count": 1 }),
        )
        .map_err(|e| e.to_string())?;
        let cost = done.get("cost").and_then(Value::as_i64).unwrap_or(0);
        let left = world.get::<Wallet>(buyer).map_or(0, |w| w.coins);
        Ok(format!(
            "{} : achat de « {item} » pour {cost} pièces. Il te reste {left} pièces.",
            spot.name
        ))
    }
}

/// Commerce le plus proche de `(x, z)`, à [`SHOP_REACH`] m au plus.
#[must_use]
pub fn nearest_shop(plan: &LivingPlan, at: Vec2) -> Option<(usize, &crate::ShopSpot)> {
    plan.shops
        .iter()
        .enumerate()
        .map(|(i, s)| (i, s, s.door.distance_squared(at)))
        .filter(|(_, _, d)| *d <= SHOP_REACH * SHOP_REACH)
        .min_by(|a, b| a.2.total_cmp(&b.2))
        .map(|(i, s, _)| (i, s))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn traffic_cars_stand_on_their_wheels() {
        let mut engine = Engine::new(20.0).unwrap();
        install_server(&mut engine).unwrap();
        engine.world.spawn(LivingCity::default());
        populate_from_scene(&mut engine).unwrap().unwrap();
        engine.tick();
        let world = &mut engine.world;
        let ground = world.resource::<CityGroundResource>().0.clone();
        let above = |t: &Transform3d| {
            let at = t.translation;
            at.y - ground.height(at.x, at.z)
        };
        // Même modèle, même hauteur : les voitures à conduire sont posées par leur suspension.
        let parked = world
            .query_filtered::<&Transform3d, With<ParkedCar>>()
            .iter(world)
            .next()
            .map(above)
            .unwrap();
        let mut cars = world.query_filtered::<&Transform3d, With<TrafficCar>>();
        assert!(cars.iter(world).count() > 0);
        for car in cars.iter(world).map(above) {
            assert!(
                (car - parked).abs() < 0.05,
                "voiture à {car} m du sol, voitures garées à {parked} m"
            );
        }
    }

    #[test]
    fn a_walker_waits_for_a_stopped_car_then_goes_on() {
        let mut world = World::new();
        // Voiture en travers du chemin d'un piéton qui marche vers −Z.
        let car = world
            .spawn((
                Transform3d {
                    rotation: Vec3::new(0.0, 90.0, 0.0),
                    ..Transform3d::from_xyz(0.0, 0.0, -2.0)
                },
                TrafficCar { index: 0 },
            ))
            .id();
        let walker = world
            .spawn((
                Transform3d::from_xyz(0.0, 0.0, 0.0),
                NavAgent::default(),
                Animator {
                    clip: "marche".to_owned(),
                    time: 0.0,
                    speed: 1.0,
                    looping: true,
                },
                LivingPart {},
            ))
            .id();
        let speed = |world: &World| world.get::<NavAgent>(walker).unwrap().speed;
        hold_walkers(&mut world, 0.05);
        assert_eq!(speed(&world), 0.0, "il attend");
        world.get_mut::<Transform3d>(car).unwrap().translation.x = 30.0;
        hold_walkers(&mut world, 0.05);
        assert_eq!(speed(&world), NavAgent::default().speed, "voie libre");
        world.get_mut::<Transform3d>(car).unwrap().translation.x = 0.0;
        hold_walkers(&mut world, 0.05);
        assert_eq!(speed(&world), 0.0);
        hold_walkers(&mut world, MAX_WAIT + 1.0);
        assert!(speed(&world) > 0.0, "jamais bloqué pour toujours");
        hold_walkers(&mut world, 0.05);
        assert!(speed(&world) > 0.0);
    }

    #[test]
    fn a_walker_caught_in_a_crowd_squeezes_through() {
        let mut world = World::new();
        let walker = world
            .spawn((
                Transform3d::from_xyz(0.0, 0.0, 0.0),
                NavAgent::default(),
                Animator {
                    clip: "marche".to_owned(),
                    time: 0.0,
                    speed: 1.0,
                    looping: true,
                },
                Headway {
                    from: Vec2::ZERO,
                    walked: 0.0,
                },
                LivingPart {},
            ))
            .id();
        let separation = |world: &World| world.get::<NavAgent>(walker).unwrap().separation;
        hold_walkers(&mut world, SQUEEZE_AFTER - 0.5);
        assert!(separation(&world) > 0.0, "il garde ses distances");
        hold_walkers(&mut world, 1.0);
        assert_eq!(separation(&world), 0.0, "il se faufile");
        world.get_mut::<Transform3d>(walker).unwrap().translation.x = STRIDE + 0.1;
        hold_walkers(&mut world, 0.05);
        assert_eq!(separation(&world), NavAgent::default().separation);
    }

    #[test]
    fn a_walker_goes_around_a_parked_car() {
        // Voiture garée en long, en travers, ou en biais sur le chemin, plus ou moins centrée.
        for (angle, offset) in [
            (0.0, 0.0),
            (0.0, 0.8),
            (90.0, 0.0),
            (90.0, -1.5),
            (35.0, 0.3),
        ] {
            let mut world = World::new();
            world.spawn((
                Transform3d {
                    rotation: Vec3::new(0.0, angle, 0.0),
                    ..Transform3d::from_xyz(offset, 0.0, -6.0)
                },
                VehicleState::default(),
            ));
            let walker = world
                .spawn((
                    Transform3d::from_xyz(0.0, 0.0, 0.0),
                    NavAgent::default(),
                    Animator {
                        clip: "marche".to_owned(),
                        time: 0.0,
                        speed: 1.0,
                        looping: true,
                    },
                    LivingPart {},
                ))
                .id();
            let target = Vec2::new(0.0, -12.0);
            let dt = 0.05;
            let mut arrived = None;
            for tick in 0..600 {
                let mut t = world.get_mut::<Transform3d>(walker).unwrap();
                let p = Vec2::new(t.translation.x, t.translation.z);
                if p.distance(target) < 0.3 {
                    arrived = Some(tick);
                    break;
                }
                let dir = (target - p).normalize();
                t.rotation.y = (-dir.x).atan2(-dir.y).to_degrees();
                let step = dir * NavAgent::default().speed * dt;
                t.translation.x += step.x;
                t.translation.z += step.y;
                hold_walkers(&mut world, dt);
                let t = world.get::<Transform3d>(walker).unwrap();
                let d = Vec2::new(t.translation.x - offset, t.translation.z + 6.0);
                let yaw = f32::to_radians(angle);
                let forward = Vec2::new(-yaw.sin(), -yaw.cos());
                assert!(
                    d.dot(forward).abs() > CAR_HALF.y - 0.1
                        || d.perp_dot(forward).abs() > CAR_HALF.x - 0.1,
                    "dans la voiture ({angle}°, {offset} m) : {d}"
                );
            }
            // 12 m à 1,4 m/s : 8,6 s tout droit, quelques secondes de plus pour le détour.
            assert!(
                arrived.is_some_and(|tick| tick < 340),
                "arrivée ({angle}°, {offset} m) : {arrived:?}"
            );
        }
    }
}
