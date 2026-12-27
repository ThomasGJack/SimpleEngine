//! Le système de la foule serrée, à pas fixe et déterministe (personnes par `EntityId`
//! croissant, même résultat quel que soit le nombre de fils).

use glam::{DVec3, Vec2};
use se_command::EntityId;
use se_core::{FixedStep, SimLod, Tick};
use se_ecs::prelude::{Entity, World};
use se_ecs::query::Without;
use se_ecs::{SmokeFire, Transform3d, local_origin};
use web_time::Instant;

use super::balance::{self, Event};
use super::body::{Body, yaw_of};
use super::map::PressMap;
use super::mind::{self, Gate};
use super::person::{NavAlarm, NavExit, NavPress, PressStance, PressState};
use super::place::{Haze, PressWorld, Spot, Way};
use super::steer::{Mood, Nearest, Seen, steer};
use crate::mesh::CLIMB_COST;
use crate::{CrowdBodies, NavAgent, NavDoor, NavWorld};

/// Personnes traitées d'un bloc par un fil.
const CHUNK: usize = 32;
/// Rayon des corps de la navigation ordinaire (joueurs, PNJ) vus par la foule serrée.
const GUEST_RADIUS: f32 = 0.2;

/// Une personne pendant le tick.
pub(super) struct Row {
    pub entity: Entity,
    pub id: u64,
    pub press: NavPress,
    pub pos: Vec2,
    pub y: f32,
    pub cell: Option<u32>,
    /// Où elle va.
    pub way: Option<Way>,
    /// Point visé directement (aider quelqu'un, suivre).
    pub aim: Option<Vec2>,
    /// Allure de ce tick (m/s), 0 : sur place.
    pub pace: f32,
    /// Loin des joueurs.
    pub far: bool,
    /// Loin des joueurs et au large : suit le courant sans calcul de contact.
    pub light: bool,
}

/// Système : fait avancer toutes les [`NavPress`].
pub fn nav_step_press(world: &mut World) {
    let started = Instant::now();
    let mut people = world.query::<(
        Entity,
        &EntityId,
        &mut NavPress,
        &Transform3d,
        Option<&SimLod>,
    )>();
    let mut rows: Vec<Row> = Vec::new();
    let mut spots: Vec<DVec3> = Vec::new();
    for (entity, id, mut press, t, lod) in people.iter_mut(world) {
        let press = std::mem::take(&mut *press);
        let at = press.center(t.position());
        spots.push(at);
        rows.push(Row {
            entity,
            id: id.0,
            press,
            pos: Vec2::ZERO,
            y: at.y as f32,
            cell: None,
            way: None,
            aim: None,
            pace: 0.0,
            far: lod.is_some_and(|l| l.period() != 1),
            light: false,
        });
    }
    let Some(first) = spots.first() else {
        return;
    };
    // Repère commun : celui de la première personne par identifiant.
    let lead = (0..rows.len()).min_by_key(|i| rows[*i].id).unwrap_or(0);
    let origin = local_origin(if lead == 0 { *first } else { spots[lead] });
    for (row, p) in rows.iter_mut().zip(&spots) {
        let local = *p - origin;
        row.pos = Vec2::new(local.x as f32, local.z as f32);
    }
    rows.sort_by_key(|r| (r.id, r.entity.to_bits()));
    world.init_resource::<PressWorld>();
    world.resource_scope::<PressWorld, _>(|world, mut place| {
        advance(world, &mut place, &mut rows, origin);
        place.last_step_ms = started.elapsed().as_secs_f32() * 1000.0;
    });
    for row in rows {
        let out = row.press.state == PressState::Out && row.press.goal.is_none();
        if out {
            world.despawn(row.entity);
        } else if let Some(mut press) = world.get_mut::<NavPress>(row.entity) {
            *press = row.press;
        }
    }
}

fn gates(world: &mut World, origin: DVec3) -> Vec<Gate> {
    let mut exits = world.query::<(Entity, &EntityId, &NavExit, &Transform3d)>();
    let mut out: Vec<Gate> = exits
        .iter(world)
        .map(|(entity, id, exit, t)| {
            let p = t.position() - origin;
            let (s, c) = t.rotation.y.to_radians().sin_cos();
            Gate {
                entity,
                id: id.0,
                spot: Spot {
                    center: Vec2::new(p.x as f32, p.z as f32),
                    y: t.translation.y,
                    axis: Vec2::new(c, -s),
                    half: Vec2::new(exit.width * 0.5, 0.3),
                },
                exit: exit.clone(),
                passed: 0,
                ahead: Vec::new(),
            }
        })
        .collect();
    out.sort_by_key(|g| g.id);
    out
}

/// Joueurs et PNJ ordinaires : ils prennent leur place dans la foule sans être poussés.
fn guests(world: &mut World, origin: DVec3) -> Vec<Body> {
    let body = |p: DVec3, velocity: Vec2, radius: f32| {
        let local = p - origin;
        let mut b = Body::standing(Vec2::new(local.x as f32, local.z as f32), p.y as f32);
        (b.half, b.radius, b.velocity, b.guest) = (0.0, radius, velocity, true);
        b
    };
    let mut agents =
        world.query_filtered::<(&EntityId, &NavAgent, &Transform3d), Without<NavPress>>();
    let mut all: Vec<(u64, Body)> = agents
        .iter(world)
        .map(|(id, _, t)| (id.0, body(t.position(), Vec2::ZERO, GUEST_RADIUS)))
        .collect();
    if let Some(bodies) = world.get_resource::<CrowdBodies>() {
        all.extend(
            bodies
                .0
                .iter()
                .map(|b| (b.id, body(b.position.as_dvec3(), b.velocity, b.radius))),
        );
    }
    all.sort_by_key(|(id, _)| *id);
    all.into_iter().map(|(_, b)| b).collect()
}

impl PressWorld {
    /// Part de l'allure gardée sur la pente ou les marches devant `r` : un mètre de dénivelé
    /// prend le temps de [`CLIMB_COST`] mètres à plat, comme pour les autres PNJ.
    fn slope(&self, r: &Row, dir: Vec2) -> f32 {
        const AHEAD: f32 = 0.8;
        let Some(mesh) = self.mesh.as_ref().filter(|m| m.has_levels()) else {
            return 1.0;
        };
        let y = mesh.walk(r.y, self.world(r.pos + dir * AHEAD));
        let climb = y.map_or(0.0, |y| (y - r.y).abs() / AHEAD);
        1.0 / (1.0 + climb * CLIMB_COST)
    }

    /// Personne à moins de `reach` mètres de `rows[i]`.
    fn alone(&self, rows: &[Row], i: usize, reach: f32) -> bool {
        let mut alone = true;
        self.grid.for_each(rows[i].pos, reach, |j| {
            alone &= j as usize == i
                || rows
                    .get(j as usize)
                    .is_some_and(|o| o.pos.distance_squared(rows[i].pos) > reach * reach);
        });
        alone
    }
}

/// Extinction de la suie (m²/kg) et vue d'un panneau : 3 fois la distance d'extinction.
const SOOT_M2_KG: f32 = 8700.0;
const SIGN_SMOKE: f32 = 3.0;
/// Chaleur du bois qui brûle (kJ/kg), et montée de la fumée (m/s, estimée).
const WOOD_KJ_KG: f32 = 18_000.0;
const RISE_M_S: f32 = 1.0;

/// Fumées des feux de la scène, d'après ce qu'ils émettent et la zone qu'ils remplissent.
fn hazes(world: &mut World, origin: DVec3) -> Vec<Haze> {
    let mut fires = world.query::<(&EntityId, &SmokeFire, &Transform3d)>();
    let mut out: Vec<(u64, Haze)> = fires
        .iter(world)
        .filter(|(_, f, _)| f.enabled && (f.power > 0.0 || f.smoke > 0.0))
        .map(|(id, f, t)| {
            let p = t.position() - origin;
            let [wide, tall, deep] = f.effective_size();
            let grams = f.power / WOOD_KJ_KG * f.soot * 1000.0 + f.smoke;
            let soot = grams / 1000.0 * (tall / RISE_M_S) / (wide * tall * deep).max(0.1);
            let haze = Haze {
                center: Vec2::new(p.x as f32, p.z as f32),
                y: t.translation.y,
                radius: wide.max(deep) * 0.5,
                height: tall,
                visibility: SIGN_SMOKE / (SOOT_M2_KG * soot).max(1e-3),
                hot: if f.power > 0.0 {
                    f.effective_radius() + 0.8
                } else {
                    0.0
                },
            };
            (id.0, haze)
        })
        .collect();
    out.sort_by_key(|(id, _)| *id);
    out.into_iter().map(|(_, h)| h).collect()
}

/// Densité (personnes par m²) sous laquelle une foule lointaine suit le courant, et place
/// libre (m) qu'il faut à chacun : personne ne peut se toucher d'ici le tick suivant.
const LIGHT_DENSITY: f32 = 0.8;
const LIGHT_M: f32 = 0.8;

/// Vitesse d'une foule d'après sa densité (loi de Weidmann, 1993).
fn stream(speed: f32, density: f32) -> f32 {
    speed * (1.0 - (-1.913 * (1.0 / density.max(0.05) - 1.0 / 5.4)).exp()).clamp(0.0, 1.0)
}

/// Portes devant quelqu'un qui marche : il les ouvre.
fn open_doors(world: &mut World, place: &PressWorld, rows: &[Row], origin: DVec3) {
    let mut doors = world.query::<(&mut NavDoor, &Transform3d)>();
    for (mut door, t) in doors.iter_mut(world) {
        if door.locked || door.request {
            continue;
        }
        let at = door
            .rest
            .map_or(t.translation, |[x, y, z, _]| glam::Vec3::new(x, y, z));
        let local = at.as_dvec3() - origin;
        let mut wanted = false;
        place
            .grid
            .for_each(Vec2::new(local.x as f32, local.z as f32), 2.0, |i| {
                wanted |= rows
                    .get(i as usize)
                    .is_some_and(|r| r.pace > 0.0 && (r.y - at.y).abs() < 2.5);
            });
        if wanted {
            door.request = true;
        }
    }
}

fn advance(world: &mut World, place: &mut PressWorld, rows: &mut [Row], origin: DVec3) {
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    let tick = world.get_resource::<Tick>().map_or(0, |t| t.0);
    let mut alarms = world.query::<(Entity, &EntityId, &NavAlarm)>();
    let alarm = alarms
        .iter(world)
        .min_by_key(|(_, id, _)| id.0)
        .map(|(e, _, a)| (e, a.clone()));
    let mut gates = gates(world, origin);
    let guests = guests(world, origin);
    let hazes = hazes(world, origin);
    let Some(nav) = world.get_resource::<NavWorld>() else {
        return;
    };
    // Le lieu : autour des gens, des sorties et des buts.
    let (mut min, mut max) = (Vec2::INFINITY, Vec2::NEG_INFINITY);
    let mut hold = |p: Vec2| {
        min = min.min(p);
        max = max.max(p);
    };
    let flat = glam::DVec2::new(origin.x, origin.z);
    for r in rows.iter() {
        hold(r.pos);
        if let Some(g) = r.press.goal {
            hold((glam::DVec2::new(f64::from(g.x), f64::from(g.z)) - flat).as_vec2());
        }
    }
    gates.iter().for_each(|g| hold(g.spot.center));
    let far = |p: Vec2| (flat + p.as_dvec2()).as_vec2();
    place.refresh(&nav.mesh, flat, (far(min), far(max)));

    place.see_fires(hazes);

    let here = &*place;
    se_core::par_for_each_mut(rows, CHUNK, |_, r| r.cell = here.locate(r.pos, r.y));
    place.grid.rebuild(
        1.0,
        rows.iter()
            .map(|r| r.pos)
            .chain(guests.iter().map(|b| b.pos)),
    );
    let mut alarm_now = alarm.as_ref().map(|(_, a)| a.clone());
    mind::decide(place, rows, &mut gates, alarm_now.as_mut(), flat, tick, dt);
    place.grow();
    open_doors(world, place, rows, origin);
    let here = &*place;
    let light = se_core::par_map(rows, 128, |i, r| {
        r.far
            && r.press.stance == PressStance::Standing
            && here.grid.density(r.pos) < LIGHT_DENSITY
            // Une porte se joue au centimètre, même de loin.
            && here.walls.nearest(r.pos, r.y, 1.0).is_none()
            && here.alone(rows, i, LIGHT_M)
    });
    for (r, light) in rows.iter_mut().zip(light) {
        r.light = light;
    }

    walk(place, rows, &guests);
    let mut bodies = std::mem::take(&mut place.bodies);
    let mut solver = std::mem::take(&mut place.solver);
    solver.step(&mut bodies, &place.grid, &place.walls, dt);
    settle(place, rows, &mut bodies, &solver, alarm_now.as_mut(), dt);
    place.bodies = bodies;
    place.solver = solver;

    let mut map = world.remove_resource::<PressMap>().unwrap_or_default();
    map.note(place, rows, tick, dt);
    world.insert_resource(map);
    mind::leave(rows, &mut gates, alarm_now.as_mut());
    for g in &gates {
        if g.passed > 0
            && let Some(mut exit) = world.get_mut::<NavExit>(g.entity)
        {
            exit.out += g.passed;
        }
    }
    if let (Some((entity, before)), Some(now)) = (alarm, alarm_now)
        && now != before
        && let Some(mut alarm) = world.get_mut::<NavAlarm>(entity)
    {
        *alarm = now;
    }
    for r in rows.iter() {
        if let Some(mut t) = world.get_mut::<Transform3d>(r.entity) {
            place_on(&mut t, r, origin);
        }
    }
}

/// Pose l'entité où est la personne, tournée comme elle.
fn place_on(t: &mut Transform3d, r: &Row, origin: DVec3) {
    let (pitch, feet) = r.press.pose();
    let at = DVec3::new(
        origin.x + f64::from(r.pos.x),
        f64::from(r.y),
        origin.z + f64::from(r.pos.y),
    ) + feet.as_dvec3();
    if t.position().distance_squared(at) > 1e-8 {
        t.set_position(at);
    }
    let yaw = r.press.yaw.to_degrees();
    if (t.rotation.y - yaw).abs() > 0.05 {
        t.rotation.y = yaw;
    }
    if t.rotation.x != pitch {
        t.rotation.x = pitch;
    }
}

/// Vitesse voulue de chacun, d'après ce que tous voyaient au tick d'avant.
fn walk(place: &mut PressWorld, rows: &mut [Row], guests: &[Body]) {
    let people = &*rows;
    let here = &*place;
    let mut bodies = se_core::par_map(people, CHUNK, |i, r| {
        let mut b = balance::body(&r.press, r.pos, r.y);
        b.want_yaw = r.press.yaw;
        if r.press.stance != PressStance::Standing || r.pace <= 0.0 {
            return b;
        }
        let dir = r
            .aim
            .map(|a| a - r.pos)
            .or_else(|| {
                here.field(r.way?)?
                    .direction(&here.surface, r.cell?, here.world(r.pos))
            })
            .and_then(Vec2::try_normalize);
        let Some(dir) = dir else {
            return b;
        };
        if r.light {
            b.guest = true;
            b.want = dir * stream(r.pace, here.grid.density(r.pos));
            b.want_yaw = yaw_of(dir);
            b.velocity = b.want;
            return b;
        }
        let pace = r.pace * here.slope(r, dir);
        let mood = Mood {
            speed: pace,
            hurry: r.press.hurry,
        };
        let view = mood.view();
        let mut seen = Nearest::default();
        here.grid.for_each(r.pos, view, |j| {
            let j = j as usize;
            if j == i {
                return;
            }
            let (pos, y, speed, lying) = match people.get(j) {
                Some(o) => {
                    let lying = o.press.stance != PressStance::Standing;
                    (o.pos, o.y, o.press.velocity, lying)
                }
                None => {
                    let g = &guests[j - people.len()];
                    (g.pos, g.y, g.velocity, false)
                }
            };
            let offset = pos - r.pos;
            // Ni derrière soi, ni à un autre étage.
            if (y - r.y).abs() < 1.5
                && offset.length_squared() < view * view
                && offset.dot(dir) > -0.35 * offset.length()
            {
                let drift = speed - r.press.velocity;
                seen.push(
                    j as u32,
                    Seen {
                        offset,
                        drift,
                        lying,
                    },
                );
            }
        });
        let wall = here.walls.nearest(r.pos, r.y, 0.7);
        b.want = steer(mood, dir, &mut seen, wall, r.press.velocity);
        let face = if b.want.length_squared() > 0.04 {
            b.want
        } else {
            dir
        };
        b.want_yaw = yaw_of(face);
        b
    });
    bodies.extend_from_slice(guests);
    place.bodies = bodies;
}

/// Après le contact : équilibre, sol, mesures.
fn settle(
    place: &PressWorld,
    rows: &mut [Row],
    bodies: &mut [Body],
    solver: &super::body::Solver,
    alarm: Option<&mut NavAlarm>,
    dt: f32,
) {
    let mut helped: Vec<u64> = rows
        .iter()
        .filter(|r| r.press.helping != 0 && r.aim.is_none())
        .map(|r| r.press.helping)
        .collect();
    helped.sort_unstable();
    // Enfoncement des corps au sol : ils ne s'étalent que si on leur laisse la place.
    let deep: Vec<f32> = se_core::par_map(rows, CHUNK, |i, r| {
        if r.press.stance == PressStance::Standing {
            return 0.0;
        }
        let me = bodies[i].shape();
        let others = solver.contacts.of(i).iter();
        others
            .map(|j| -super::body::gap(&me, &bodies[*j as usize].shape()))
            .fold(place.walls.depth(&me), f32::max)
    });
    let events: Vec<Event> = rows
        .iter_mut()
        .enumerate()
        .map(|(i, r)| {
            let b = &mut bodies[i];
            if b.guest {
                drift(place, r, b, dt);
                return Event::None;
            }
            let old = r.pos;
            r.pos = b.pos;
            if !on_floor(place, r) {
                // Au bord du vide : on s'arrête, on ne tombe pas dedans.
                r.pos = old;
                b.velocity = Vec2::ZERO;
            }
            let helped = helped.binary_search(&r.id).is_ok();
            balance::settle(&mut r.press, b, helped, deep[i], dt)
        })
        .collect();
    if let Some(alarm) = alarm.filter(|a| a.active) {
        for e in events {
            alarm.falls += u32::from(e == Event::Fell);
            alarm.hurt += u32::from(e == Event::Hurt);
        }
    }
}

/// Suit le courant.
fn drift(place: &PressWorld, r: &mut Row, b: &Body, dt: f32) {
    let old = r.pos;
    r.pos += b.want * dt;
    if !on_floor(place, r) {
        r.pos = old;
    }
    let p = &mut r.press;
    (p.velocity, p.feet, p.lean) = (b.want, b.want, Vec2::ZERO);
    (p.yaw, p.spin) = (b.want_yaw, 0.0);
    (p.force, p.squeeze) = (0.0, 0.0);
}

/// Met la personne sur le sol ; `false` : le vide.
fn on_floor(place: &PressWorld, r: &mut Row) -> bool {
    let Some(mesh) = &place.mesh else {
        return true;
    };
    let at = place.world(r.pos);
    if let Some(y) = mesh.walk(r.y, at) {
        r.y = y;
        return true;
    }
    // Contre un mur, plus près que la marge du sol marchable : le sol d'à côté.
    let Some(i) = place.locate(r.pos, r.y) else {
        return true;
    };
    let floor = place.surface.point(i);
    let near = Vec2::new(floor.x, floor.z).distance(at) < 0.35;
    if near || place.walls.nearest(r.pos, r.y, 0.4).is_some() {
        r.y = floor.y;
        return true;
    }
    false
}

/// Écart le plus petit entre deux corps et plus grand enfoncement dans un mur (m), pour les
/// tests et les mesures.
#[must_use]
pub fn press_overlap(world: &mut World) -> (f32, f32) {
    let mut people = world.query::<(&EntityId, &NavPress, &Transform3d)>();
    let mut all: Vec<(u64, NavPress, DVec3)> = people
        .iter(world)
        .map(|(id, p, t)| (id.0, p.clone(), p.center(t.position())))
        .collect();
    all.sort_by_key(|a| a.0);
    let Some(place) = world.get_resource::<PressWorld>() else {
        return (0.0, 0.0);
    };
    let bodies: Vec<Body> = all
        .iter()
        .map(|(_, p, at)| {
            let local = glam::DVec2::new(at.x, at.z) - place.origin;
            balance::body(p, local.as_vec2(), at.y as f32)
        })
        .collect();
    let mut grid = super::grid::Grid::default();
    grid.rebuild(1.0, bodies.iter().map(|b| b.pos));
    let worst = se_core::par_map(&bodies, 64, |i, b| {
        let me = b.shape();
        let mut deep = 0.0_f32;
        grid.for_each(b.pos, 1.7, |j| {
            let o = &bodies[j as usize];
            if j as usize != i && (o.y - b.y).abs() < 1.5 {
                deep = deep.max(-super::body::gap(&me, &o.shape()));
            }
        });
        (deep, place.walls.depth(&me))
    });
    worst
        .into_iter()
        .fold((0.0, 0.0), |a, w| (a.0.max(w.0), a.1.max(w.1)))
}
