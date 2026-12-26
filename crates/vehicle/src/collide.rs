//! Chocs entre véhicules, une fois que tous ont avancé (phase 118).
//!
//! Le serveur décide : chaque joueur reçoit le même résultat. Un conducteur en ligne prédit
//! les siens avec le même calcul ([`bump`]) et ne traverse pas la voiture qu'il touche. L'ordre des
//! `EntityId` rend le calcul reproductible. Deux véhicules rapides se croisent en moins d'un
//! tick : le moment du premier contact est cherché le long du pas, puis la fin du pas est
//! refaite avec les vitesses d'après le choc.

use std::sync::Arc;

use glam::{DVec3, Vec2, Vec3};
use se_command::EntityId;
use se_ecs::entity::Entity;
use se_ecs::prelude::Resource;
use se_ecs::world::World;
use se_ecs::{Transform3d, local_origin};

use crate::components::{ScriptedMotion, Vehicle};
use crate::damage::crush::{BUMPER, Pulse, Sheet, absorbed, shock};
use crate::damage::step::Crashes;
use crate::damage::{Crash, Told, VehicleShell, crushed};
use crate::flat;
use crate::hull::{SIDES, VehicleHull, turned};
use crate::impact::{BODY_FRICTION, Body, collide, rate, sheet_of, strips_of};
use crate::params::VehicleParams;
use crate::physics::wrap_angle;
use crate::solid::kept;
use crate::state::VehicleState;

/// Écart de position (m) entre deux instants essayés le long d'un pas.
const TRAVEL: f32 = 0.2;
/// Passes : la première cherche le moment du choc, les autres séparent les carambolages.
const PASSES: usize = 3;

/// En dessous (m/s), deux véhicules se touchent sans se heurter : garés l'un contre l'autre.
const HIT_SPEED: f32 = 0.3;

/// Un choc entre deux véhicules pendant le dernier pas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VehicleHit {
    /// Premier véhicule.
    pub a: Entity,
    /// Second véhicule.
    pub b: Entity,
    /// Point de contact.
    pub point: Vec3,
    /// Vitesse d'approche (m/s).
    pub speed: f32,
}

/// Chocs entre véhicules du dernier pas (sons, scores…).
#[derive(Resource, Debug, Clone, Default, PartialEq)]
pub struct VehicleHits(pub Vec<VehicleHit>);

/// Un véhicule pendant le calcul.
#[derive(Debug, Clone)]
pub(crate) struct Car {
    entity: Entity,
    pub params: VehicleParams,
    pub state: VehicleState,
    pub hull: VehicleHull,
    /// Rayon du disque qui contient la caisse (m).
    reach: f32,
    /// Bas et haut de la carrosserie autour de la position (m).
    span: (f32, f32),
    driven: bool,
    moved: bool,
    /// Raideur de la carrosserie : la plus molle se plie le plus.
    stiffness: f32,
}

/// Contour d'une caisse vue de dessus.
type Outline = [Vec2; SIDES];

/// Endroit où deux caisses se recouvrent.
struct Contact {
    /// De la première vers la seconde.
    normal: Vec2,
    depth: f32,
    point: Vec2,
    /// Hauteurs où elles se recouvrent.
    band: (f32, f32),
    /// Leurs coupes à la hauteur la plus enfoncée.
    outlines: (Outline, Outline),
}

/// Vide (m) d'au moins cette largeur entre les caisses vues de dessus tout entières, `back`
/// secondes avant la fin du pas ; zéro si elles se touchent peut-être. `way` : direction qui les
/// séparait la dernière fois.
fn gap(a: &Car, b: &Car, back: f32, way: &mut Vec2) -> f32 {
    let (pa, pb) = (a.pose(back), b.pose(back));
    let discs = pa.0.distance(pb.0) - a.reach - b.reach;
    if discs > 0.0 {
        return discs;
    }
    let (la, lb) = (crushed(&a.params, &a.state), crushed(&b.params, &b.state));
    let found = flat::apart(
        &turned(a.hull.outline(la), pa.1, pa.0),
        &turned(b.hull.outline(lb), pb.1, pb.0),
        *way,
    );
    found.map_or(0.0, |(axis, wide)| {
        *way = axis;
        wide.max(f32::MIN_POSITIVE)
    })
}

/// Caisses de `a` et `b`, `back` secondes avant la fin du pas, entre les hauteurs `low` et
/// `high`.
fn touch(a: &Car, b: &Car, back: f32, (low, high): (f32, f32)) -> Option<Contact> {
    let (pa, pb) = (a.pose(back), b.pose(back));
    let (la, lb) = (crushed(&a.params, &a.state), crushed(&b.params, &b.state));
    let (ya, yb) = (a.state.position.y, b.state.position.y);
    // Entre deux contours, une caisse varie droit : le pire est à l'une de ces hauteurs.
    let mut heights: Vec<f32> = [low, high]
        .into_iter()
        .chain(a.hull.heights(low - ya, high - ya).map(|y| y + ya))
        .chain(b.hull.heights(low - yb, high - yb).map(|y| y + yb))
        .collect();
    heights.sort_unstable_by(f32::total_cmp);
    let mut found: Option<Contact> = None;
    for y in heights {
        let sa = turned(a.hull.section(y - ya, la), pa.1, pa.0);
        let sb = turned(b.hull.section(y - yb, lb), pb.1, pb.0);
        let Some((normal, depth)) = flat::overlap(&sa, &sb) else {
            continue;
        };
        let band = found.as_ref().map_or((y, y), |f| (f.band.0, y));
        match &mut found {
            Some(f) if f.depth >= depth => f.band = band,
            _ => {
                found = Some(Contact {
                    normal,
                    depth,
                    point: Vec2::ZERO,
                    band,
                    outlines: (sa, sb),
                });
            }
        }
    }
    let mut found = found?;
    // Une coupe vaut pour ce qui l'entoure.
    found.band = (
        (found.band.0 - 0.05).max(low),
        (found.band.1 + 0.05).min(high),
    );
    found.point = flat::common(&found.outlines.0, &found.outlines.1);
    Some(found)
}

impl Car {
    pub fn new(
        entity: Entity,
        params: VehicleParams,
        hull: VehicleHull,
        state: VehicleState,
        driven: bool,
    ) -> Self {
        Self {
            entity,
            params,
            state,
            reach: hull.reach(),
            span: hull.span(),
            hull,
            driven,
            moved: false,
            stiffness: 1.0,
        }
    }

    /// Rayon (m) du disque qui contient la caisse, vue de dessus.
    pub fn radius(&self) -> f32 {
        self.reach
    }

    /// Position à plat et lacet, `back` secondes avant la fin du pas.
    fn pose(&self, back: f32) -> (Vec2, f32) {
        let s = &self.state;
        let at = Vec2::new(
            s.position.x - s.velocity.x * back,
            s.position.z - s.velocity.z * back,
        );
        (at, s.yaw - s.yaw_rate * back)
    }

    fn body(&self) -> Body {
        let body = Body::of(&self.params, &self.state);
        if self.driven { body.driven() } else { body }
    }

    /// Reçoit les vitesses de `body` et refait les `back` dernières secondes du pas. `into` :
    /// vers l'autre véhicule ; `depth` : ce que sa tôle a perdu (m).
    fn take(&mut self, body: &Body, back: f32, into: Vec2, depth: f32) {
        if self.driven {
            return;
        }
        let old = self.state;
        let whole = crushed(&self.params, &old);
        body.give_back(&self.params, &mut self.state, (-into, depth));
        let s = &mut self.state;
        s.position.x += (s.velocity.x - old.velocity.x) * back;
        s.position.z += (s.velocity.z - old.velocity.z) * back;
        s.yaw = wrap_angle(s.yaw + (s.yaw_rate - old.yaw_rate) * back);
        self.moved = true;
        // Les deux tôles restent au contact : chaque caisse avance de ce qu'elle a perdu.
        let lost = crushed(&self.params, s);
        let (sin, cos) = s.yaw.sin_cos();
        let ahead = -Vec2::new(sin, cos).dot(into);
        self.shift(
            into * ((lost.0 - whole.0) * ahead.max(0.0) + (lost.1 - whole.1) * (-ahead).max(0.0)),
        );
    }

    /// Le choc, dans le repère de ce véhicule. `into` : vers l'autre, `other` : son contour.
    /// La tôle est calculée ensuite ([`crumple`]).
    fn crash(
        &self,
        (point, into): (Vec2, Vec2),
        other: &Outline,
        (closing, jolt): (f32, f32),
        (low, high): (f32, f32),
    ) -> Crash {
        let s = &self.state;
        let turn = s.rotation().inverse();
        let push = Vec3::new(-into.x, 0.0, -into.y);
        let side = push.cross(Vec3::Y);
        let side = Vec2::new(side.x, side.z);
        let along = other.map(|c| (c - point).dot(side));
        let local = Vec3::new(point.x - s.position.x, 0.0, point.y - s.position.z);
        Crash {
            at: turn * local,
            push: turn * push,
            closing,
            jolt,
            reach: (
                along.into_iter().fold(0.0, f32::min),
                along.into_iter().fold(0.0, f32::max),
            ),
            band: Some((low - s.position.y, high - s.position.y)),
            ..Crash::default()
        }
    }

    fn shift(&mut self, by: Vec2) {
        if !self.driven && by != Vec2::ZERO {
            self.state.position.x += by.x;
            self.state.position.z += by.y;
            self.moved = true;
        }
    }
}

/// Les deux tôles s'écrasent l'une contre l'autre : à chaque instant la plus tendre cède.
fn crumple((a, ca): (&Car, &mut Crash), (b, cb): (&Car, &mut Crash), ease: f32) -> Pulse {
    let sheet = |car: &Car, crash: &Crash| {
        let (law, from) = sheet_of(&car.params, &car.state, crash.push, car.stiffness);
        let hit = (crash.push, crash.at, crash.reach);
        let strips = strips_of(&car.params, &car.state, &law, car.hull.bounds(), hit)?;
        Some((law, strips, from))
    };
    let whole = absorbed(ca.closing, ease);
    let pulse = match (sheet(a, ca), sheet(b, cb)) {
        (Some(x), Some(y)) if ca.closing > BUMPER => {
            let sheets = [&x, &y].map(|(law, strips, from)| Sheet {
                law,
                strips,
                from: *from,
            });
            shock(&sheets, ca.closing, ease)
        }
        _ => Pulse::default(),
    };
    let [ea, eb] = pulse.taken.map(|t| t.energy);
    let part = if ea + eb > 0.0 { ea / (ea + eb) } else { 0.5 };
    (ca.energy, cb.energy) = (whole * part, whole * (1.0 - part));
    pulse
}

fn pair(cars: &mut [Car], i: usize, j: usize) -> Option<(&mut Car, &mut Car)> {
    let (left, right) = cars.split_at_mut(j);
    Some((left.get_mut(i)?, right.first_mut()?))
}

/// Un contact entre deux véhicules.
struct Met {
    point: Vec2,
    speed: f32,
    /// Ce que chacun encaisse, s'ils se sont vraiment heurtés.
    crashes: Option<(Crash, Crash)>,
}

/// Un contact entre `a` et `b`. `look_back` : cherche son instant le long du pas `dt`. `band` :
/// hauteurs communes aux deux.
fn meet(a: &mut Car, b: &mut Car, dt: f32, look_back: bool, band: (f32, f32)) -> Option<Met> {
    let mut found = None;
    let back = if look_back { dt } else { 0.0 };
    let travel = (a.state.velocity - b.state.velocity).length() * back
        + (a.state.yaw_rate.abs() * a.reach + b.state.yaw_rate.abs() * b.reach) * back;
    let steps = (travel / TRAVEL).ceil().clamp(1.0, 64.0);
    let mut way = Vec2::ZERO;
    let mut k = 0.0;
    while k <= steps {
        let left = back * (1.0 - k / steps);
        let free = gap(a, b, left, &mut way);
        if free == 0.0
            && let Some(contact) = touch(a, b, left, band)
        {
            found = Some((left, contact));
            break;
        }
        // Elles ne peuvent pas se toucher avant d'avoir parcouru le vide qui les sépare. Le
        // dernier instant, celui où elles s'arrêtent, est toujours essayé.
        let next = k + (free * steps / travel.max(1e-6)).floor().max(1.0);
        k = if k < steps { next.min(steps) } else { next };
    }
    let (left, contact) = found?;
    let (normal, point, band) = (contact.normal, contact.point, contact.band);
    // Le choc se calcule là où les deux corps étaient à cet instant.
    let (mut x, mut y) = (a.body(), b.body());
    x.center -= x.velocity * left;
    y.center -= y.velocity * left;
    let ease = x.ease(point, normal) + y.ease(point, normal);
    let (va, vb) = (x.velocity, y.velocity);
    let before = x.energy() + y.energy();
    let hit = collide(&mut x, &mut y, point, normal, BODY_FRICTION);
    let closing = hit.closing;
    let mut crashes = None;
    let mut depths = (0.0, 0.0);
    if closing > HIT_SPEED {
        let (ja, jb) = ((x.velocity - va).length(), (y.velocity - vb).length());
        // Un véhicule sur son trajet imposé ne dévie pas, mais sa tôle a senti le choc.
        let (ja, jb) = (ja.max(0.3 * closing), jb.max(0.3 * closing));
        let mut ca = a.crash((point, normal), &contact.outlines.1, (closing, ja), band);
        let mut cb = b.crash((point, -normal), &contact.outlines.0, (closing, jb), band);
        let pulse = Arc::new(crumple((a, &mut ca), (b, &mut cb), ease));
        let told = |sheet: usize, car: &Car| Told {
            pulse: pulse.clone(),
            sheet,
            depth: pulse.taken[sheet].left * rate(&car.params),
            stiffness: car.stiffness,
            mass: car.params.mass(),
            late: left,
            lost: before - x.energy() - y.energy(),
            rub: hit.rub,
        };
        let (ta, tb) = (told(0, a), told(1, b));
        depths = (ta.depth, tb.depth);
        (ca.told, cb.told) = (Some(ta), Some(tb));
        crashes = Some((ca, cb));
    }
    if closing > 0.0 {
        a.take(&x, left, normal, depths.0);
        b.take(&y, left, -normal, depths.1);
    }
    let common = (
        (a.state.position.y + a.span.0).max(b.state.position.y + b.span.0),
        (a.state.position.y + a.span.1).min(b.state.position.y + b.span.1),
    );
    if gap(a, b, 0.0, &mut way) == 0.0
        && let Some(Contact { normal, depth, .. }) = touch(a, b, 0.0, common)
    {
        let (wa, wb) = (x.inv_mass, y.inv_mass);
        let total = wa + wb;
        if total > 0.0 {
            let push = normal * (depth + 0.005);
            a.shift(-push * (wa / total));
            b.shift(push * (wb / total));
        }
    }
    Some(Met {
        point,
        speed: closing,
        crashes,
    })
}

/// Un choc entre deux véhicules, dans le repère du monde.
struct Encounter {
    point: Vec3,
    speed: f32,
    crashes: Option<(Crash, Crash)>,
}

/// [`meet`] entre deux véhicules à la même hauteur, calculé depuis un point proche d'eux.
fn encounter(a: &mut Car, b: &mut Car, dt: f32, look_back: bool) -> Option<Encounter> {
    let low = (a.state.position.y + a.span.0).max(b.state.position.y + b.span.0);
    let high = (a.state.position.y + a.span.1).min(b.state.position.y + b.span.1);
    if low >= high || a.driven && b.driven {
        return None;
    }
    let origin = local_origin(a.state.exact());
    a.state = a.state.seen_from(origin);
    b.state = b.state.seen_from(origin);
    let met = meet(a, b, dt, look_back, (low, high));
    a.state = a.state.placed_from(origin);
    b.state = b.state.placed_from(origin);
    met.map(|met| Encounter {
        point: Vec3::new(met.point.x, (low + high) * 0.5, met.point.y) + origin.as_vec3(),
        speed: met.speed,
        crashes: met.crashes,
    })
}

/// Chocs de `own` contre ses voisins, qui viennent tous d'avancer d'un pas : la prédiction du
/// conducteur, comme [`vehicle_collisions`] au serveur.
pub(crate) fn bump<'a>(own: &mut Car, others: impl Iterator<Item = &'a mut Car>, dt: f32) {
    let mut others: Vec<&mut Car> = others.collect();
    for pass in 0..PASSES {
        let mut touched = false;
        for other in &mut others {
            touched |= encounter(own, other, dt, pass == 0).is_some();
        }
        if !touched {
            break;
        }
    }
}

/// Calcule les chocs entre tous les véhicules du monde, dans l'ordre des `EntityId`, et
/// remplit [`VehicleHits`].
pub fn vehicle_collisions(world: &mut World, dt: f32) {
    // Les places d'abord : une voiture loin des autres n'est pas recopiée.
    type Shape = (
        Entity,
        &'static EntityId,
        &'static Vehicle,
        &'static VehicleState,
        Option<&'static VehicleHull>,
    );
    let mut found: Vec<(EntityId, Entity, Spot)> = kept::<Shape, (), _>(world, |query, world| {
        let spot = |(entity, id, v, state, hull): (_, &EntityId, &Vehicle, _, Option<_>)| {
            let reach = hull.map_or_else(
                || VehicleHull::of_params(&v.params).reach(),
                VehicleHull::reach,
            );
            (*id, entity, Spot::new(state, reach))
        };
        query.iter(world).map(spot).collect()
    });
    found.sort_unstable_by_key(|f| f.0);
    let spots: Vec<Spot> = found.iter().map(|f| f.2).collect();
    let pairs = near_pairs(&spots, dt);
    let mut hits = Vec::new();
    let mut crashes = Vec::new();
    if !pairs.is_empty() {
        // Seules celles qui ont une voisine sont recopiées ; elles gardent leur ordre.
        let mut place = vec![usize::MAX; spots.len()];
        for &(i, j) in &pairs {
            (place[i], place[j]) = (0, 0);
        }
        for (rank, p) in place.iter_mut().filter(|p| **p == 0).enumerate() {
            *p = rank;
        }
        let pairs: Vec<_> = pairs.iter().map(|&(i, j)| (place[i], place[j])).collect();
        let shared = &*world;
        let mut cars: Vec<Car> = found
            .iter()
            .zip(&place)
            .filter(|(_, p)| **p != usize::MAX)
            .filter_map(|(&(_, entity, _), _)| {
                let v = shared.get::<Vehicle>(entity)?;
                let hull = shared
                    .get::<VehicleHull>(entity)
                    .cloned()
                    .unwrap_or_else(|| VehicleHull::of_params(&v.params));
                let state = *shared.get::<VehicleState>(entity)?;
                let driven = shared.get::<ScriptedMotion>(entity).is_some();
                let mut car = Car::new(entity, v.params.clone(), hull, state, driven);
                car.stiffness = shared
                    .get::<VehicleShell>(entity)
                    .map_or(1.0, |s| s.stiffness);
                Some(car)
            })
            .collect();
        // Tour où chaque voiture a bougé pour la dernière fois, et où chaque paire a été vue :
        // deux voitures immobiles depuis ne se touchent toujours pas.
        let mut stirred = vec![0usize; cars.len()];
        let mut seen = vec![0usize; pairs.len()];
        let mut turn = 0;
        for pass in 0..PASSES {
            let mut touched = false;
            for (&(i, j), seen) in pairs.iter().zip(&mut seen) {
                if pass > 0 && stirred[i].max(stirred[j]) <= *seen {
                    continue;
                }
                turn += 1;
                *seen = turn;
                let Some((a, b)) = pair(&mut cars, i, j) else {
                    continue;
                };
                let Some(met) = encounter(a, b, dt, pass == 0) else {
                    continue;
                };
                touched = true;
                // Remise à plus tard que cet essai : la paire elle-même sera revue.
                turn += 1;
                (stirred[i], stirred[j]) = (turn, turn);
                if let Some((ca, cb)) = met.crashes {
                    crashes.extend([(a.entity, ca), (b.entity, cb)]);
                }
                if met.speed > HIT_SPEED {
                    hits.push(VehicleHit {
                        a: a.entity,
                        b: b.entity,
                        point: met.point,
                        speed: met.speed,
                    });
                }
            }
            if !touched {
                break;
            }
        }
        for car in cars.iter().filter(|c| c.moved) {
            let mut e = world.entity_mut(car.entity);
            let base = e.get::<Transform3d>().copied().unwrap_or_default();
            e.insert((car.state, car.state.transform(&base)));
        }
    }
    if !crashes.is_empty() {
        world
            .get_resource_or_insert_with(Crashes::default)
            .0
            .extend(crashes);
    }
    world.insert_resource(VehicleHits(hits));
}

/// Place d'une voiture : de quoi savoir qui est près de qui.
#[derive(Clone, Copy)]
struct Spot {
    x: f32,
    exact: DVec3,
    velocity: Vec3,
    reach: f32,
}

impl Spot {
    fn new(state: &VehicleState, reach: f32) -> Self {
        Self {
            x: state.position.x,
            exact: state.exact(),
            velocity: state.velocity,
            reach,
        }
    }
}

/// Paires assez proches pour se toucher pendant le pas, en ordre croissant.
fn near_pairs(cars: &[Spot], dt: f32) -> Vec<(usize, usize)> {
    let mut spans: Vec<(f32, f32, usize)> = cars
        .iter()
        .enumerate()
        .map(|(i, c)| {
            // Une marge pour les voitures poussées par un choc du même pas.
            let r = c.reach + 0.5;
            let x = c.x;
            let back = x - c.velocity.x * dt;
            (x.min(back) - r, x.max(back) + r, i)
        })
        .collect();
    spans.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.2.cmp(&b.2)));
    let mut pairs = Vec::new();
    for (k, &(_, end, i)) in spans.iter().enumerate() {
        for &(start, _, j) in &spans[k + 1..] {
            if start > end {
                break;
            }
            let (a, b) = (&cars[i], &cars[j]);
            let reach = a.reach + b.reach + 1.0 + (a.velocity - b.velocity).length() * dt;
            let gap = (a.exact - b.exact).as_vec3();
            if Vec2::new(gap.x, gap.z).length_squared() < reach * reach {
                pairs.push((i.min(j), i.max(j)));
            }
        }
    }
    pairs.sort_unstable();
    pairs
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::real::RealCarParams;

    fn spawn(
        world: &mut World,
        id: u64,
        params: VehicleParams,
        at: Vec3,
        yaw: f32,
        v: f32,
    ) -> Entity {
        let (sin, cos) = yaw.sin_cos();
        let state = VehicleState {
            position: at,
            yaw,
            velocity: Vec3::new(-sin, 0.0, -cos) * v,
            speed: v,
            ..VehicleState::default()
        };
        let vehicle = Vehicle {
            type_name: String::new(),
            cabin: Default::default(),
            params,
            seats: 0,
        };
        world
            .spawn((EntityId(id), vehicle, state, Transform3d::default()))
            .id()
    }

    fn real(name: &str) -> VehicleParams {
        VehicleParams::RealCar(RealCarParams::preset(name).unwrap())
    }

    fn state(world: &World, e: Entity) -> VehicleState {
        *world.get::<VehicleState>(e).unwrap()
    }

    #[test]
    fn head_on_at_full_speed_never_passes_through() {
        // 200 km/h chacune : 5,5 m de rapprochement par pas, plus que la longueur d'une voiture.
        for offset in [0.0, 1.3, 2.1, 3.9] {
            let mut world = World::new();
            let v = 200.0 / 3.6;
            let a = spawn(
                &mut world,
                1,
                real("berline"),
                Vec3::new(0.0, 0.5, offset - 3.0),
                0.0,
                v,
            );
            let b = spawn(
                &mut world,
                2,
                real("berline"),
                Vec3::new(0.0, 0.5, -3.0),
                std::f32::consts::PI,
                v,
            );
            vehicle_collisions(&mut world, 0.05);
            let (sa, sb) = (state(&world, a), state(&world, b));
            // Deux avants détruits : chacun a perdu 17 % de sa longueur.
            let gap = sa.position.z - sb.position.z;
            assert!(gap > 2.9, "{offset} : {gap}");
            assert!(sa.velocity.z > -0.5 && sb.velocity.z < 0.5, "{offset}");
            assert!(
                (sa.velocity.z + sb.velocity.z).abs() < 0.05,
                "chocs symétriques"
            );
            assert!(sa.car.damage[0] > 0.9 && sb.car.damage[0] > 0.9);
            assert!(world.resource::<VehicleHits>().0[0].speed > 100.0);
        }
    }

    #[test]
    fn mass_counts_and_a_scripted_vehicle_is_not_moved() {
        let mut world = World::new();
        let car = spawn(
            &mut world,
            1,
            real("citadine"),
            Vec3::new(0.0, 0.5, 0.0),
            0.0,
            0.0,
        );
        let truck = spawn(
            &mut world,
            2,
            real("camion"),
            Vec3::new(0.0, 1.0, 5.9),
            0.0,
            15.0,
        );
        vehicle_collisions(&mut world, 0.05);
        let (c, t) = (state(&world, car), state(&world, truck));
        assert!(c.speed > 14.0 && t.speed > 12.5, "{} {}", c.speed, t.speed);
        assert!(c.car.damage[1] > 0.5 && t.car.damage[0] < 0.1);

        let mut world = World::new();
        let car = spawn(
            &mut world,
            1,
            real("citadine"),
            Vec3::new(0.0, 0.5, 0.0),
            0.0,
            0.0,
        );
        let on_rails = spawn(
            &mut world,
            2,
            real("citadine"),
            Vec3::new(0.0, 0.5, 3.6),
            0.0,
            10.0,
        );
        world.entity_mut(on_rails).insert(ScriptedMotion);
        vehicle_collisions(&mut world, 0.05);
        assert_eq!(state(&world, on_rails).speed, 10.0);
        assert!(state(&world, car).speed > 10.0);
    }

    #[test]
    fn a_hit_behind_the_wheel_spins_the_car_and_bridges_do_not_collide() {
        let mut world = World::new();
        let hit = spawn(
            &mut world,
            1,
            real("berline"),
            Vec3::new(0.0, 0.5, 0.0),
            0.0,
            20.0,
        );
        // Percutée à l'arrière droit par une voiture qui vient de la droite.
        let quarter = std::f32::consts::FRAC_PI_2;
        spawn(
            &mut world,
            2,
            real("berline"),
            Vec3::new(3.0, 0.5, 1.6),
            quarter,
            15.0,
        );
        vehicle_collisions(&mut world, 0.05);
        let s = state(&world, hit);
        assert!(
            s.yaw_rate < -0.5,
            "l'arrière part à gauche : {}",
            s.yaw_rate
        );
        assert!(s.velocity.x < -3.0);

        let mut world = World::new();
        let low = spawn(
            &mut world,
            1,
            real("berline"),
            Vec3::new(0.0, 0.5, 0.0),
            0.0,
            20.0,
        );
        spawn(
            &mut world,
            2,
            real("berline"),
            Vec3::new(0.0, 5.5, 0.0),
            quarter,
            20.0,
        );
        let before = state(&world, low);
        vehicle_collisions(&mut world, 0.05);
        assert_eq!(state(&world, low), before);
    }

    #[test]
    fn a_pile_up_ends_without_overlap_and_twice_the_same() {
        let run = || {
            let mut world = World::new();
            let cars: Vec<Entity> = (0..8)
                .map(|i| {
                    let at = Vec3::new((i % 2) as f32 * 0.4, 0.5, i as f32 * 5.0);
                    let speed = if i == 0 { 0.0 } else { 30.0 };
                    spawn(
                        &mut world,
                        i + 1,
                        real("berline"),
                        at,
                        0.02 * i as f32,
                        speed,
                    )
                })
                .collect();
            for _ in 0..60 {
                for &e in &cars {
                    let mut s = world.get_mut::<VehicleState>(e).unwrap();
                    let v = s.velocity;
                    s.position += v * 0.05;
                    s.velocity *= 0.9;
                    s.yaw_rate *= 0.8;
                }
                vehicle_collisions(&mut world, 0.05);
            }
            cars.iter().map(|&e| state(&world, e)).collect::<Vec<_>>()
        };
        let end = run();
        assert_eq!(end, run());
        for w in end.windows(2) {
            let gap = (w[0].position - w[1].position).length();
            assert!(gap > 2.9, "{gap}");
        }
    }
}
