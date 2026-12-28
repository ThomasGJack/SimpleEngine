//! Phase 176 : les grains autour de ce qui remue un sol meuble. Là où une roue, un pied ou un objet
//! passe, la surface s'ouvre sur quelques centimètres et des grains prennent sa place ; au repos,
//! elle remonte et ils redeviennent du sol. Rien de tout cela ne décide de la partie : le relief
//! du serveur reste la seule vérité, et les grains ne font que l'habiller.

use std::collections::HashMap;

use glam::{DVec3, IVec2, Quat, Vec2, Vec3};
use se_core::interpolated_transform3d;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{SoilKind, Transform3d};
use se_grains::{GroundBed, Matter};
use se_physics::{CharacterController, NearForm, Physics3d, QueryFilter3d};
use se_render::grains::{GrainFrame, GrainRoom, GrainShape, GrainSolid, GrainView, MOST_BIRTHS};
use se_render::{GpuContext, ModelId, Renderer3d};
use se_vehicle::machine::Core;
use se_vehicle::puddles::wheel_places;
use se_vehicle::{Vehicle, VehicleParams, VehicleState};

use crate::loose_view::{PATCH, gpu_matter};

/// Côté de la zone (colonnes) : 12,8 m avec des colonnes de 10 cm.
const SIDE: i32 = 128;
/// Hauteur de la zone, en carreaux de quatre cellules.
const TALL: u32 = 24;
/// Grains d'une zone, au plus.
pub const GRAINS: u32 = 200_000;
/// Épaisseur de sol remplacée par des grains (m).
const DEEP: f32 = 0.09;
/// Descente d'une colonne à la suivante, au bord (m), et colonnes ouvertes autour d'un solide.
const STAIR: f32 = 0.03;
const SPREAD: f32 = 2.2;
/// Colonnes laissées fermées au bord de la zone.
const RIM: i32 = 3;
/// Colonne la plus large que des grains peuvent habiller (m) : au-delà ils seraient des cailloux.
const WIDEST: f32 = 0.21;
/// Changement d'altitude qui compte comme remué (m).
const MOVED: f32 = 1.5e-3;
/// Distance de l'œil où les grains se voient encore (m).
const REACH: f64 = 30.0;
/// Calme avant que le sol se referme, et durée de sa remontée (s).
const CALM: f32 = 0.6;
const CLOSING: f32 = 0.5;
/// Sans rien à montrer, la mémoire est rendue après ce temps (s).
const IDLE: f32 = 6.0;
/// Trou entre deux images au-delà duquel on repart de zéro (s).
const GAP: f64 = 0.25;
/// Vitesse sous laquelle un solide ne remue rien (m/s).
const STILL: f32 = 0.05;
const TYRE: f32 = 0.11;
/// Foulée, écart des pieds et rayon d'un pied (m).
const STRIDE: f32 = 1.4;
const APART: f32 = 0.1;
const FOOT: f32 = 0.075;

/// Solide qui peut remuer un sol. `at` : dans le monde.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mover {
    at: DVec3,
    solid: GrainSolid,
    /// Une roue se pose au fond de son ornière, où que soit la caisse.
    rests: bool,
}

/// Relève ce qui bouge près de l'œil.
#[derive(Debug, Default)]
pub struct Movers {
    /// Dernière place de chaque marcheur, chemin parcouru et heure du passage.
    walked: HashMap<Entity, (DVec3, f32)>,
}

impl Movers {
    /// Roues, caisses, pieds et objets à moins de 30 m de `eye`, les plus proches d'abord.
    pub fn read(&mut self, world: &mut World, eye: DVec3, alpha: f32) -> Vec<Mover> {
        let mut out = Vec::new();
        let near = |p: DVec3| p.distance(eye) < REACH;
        let mut cars = world.query::<(Entity, &Vehicle, &VehicleState)>();
        let cars: Vec<Entity> = cars.iter(world).map(|c| c.0).collect();
        for car in &cars {
            let entity = world.entity(*car);
            let (Some(vehicle), Some(state), Some(place)) = (
                entity.get::<Vehicle>(),
                entity.get::<VehicleState>(),
                interpolated_transform3d(&entity, alpha),
            ) else {
                continue;
            };
            if near(place.position()) {
                roll(&vehicle.params, state, &place, &mut out);
            }
        }
        let mut walkers = world.query::<(Entity, &CharacterController)>();
        let walkers: Vec<(Entity, Vec3, bool)> = walkers
            .iter(world)
            .map(|(e, c)| (e, c.state.moving, c.state.grounded))
            .collect();
        self.walked.retain(|e, _| walkers.iter().any(|w| w.0 == *e));
        for (walker, moving, grounded) in walkers {
            let Some(at) = interpolated_transform3d(&world.entity(walker), alpha) else {
                continue;
            };
            let at = at.position();
            let known = self.walked.entry(walker).or_insert((at, 0.0));
            known.1 += (at - known.0).as_vec3().with_y(0.0).length();
            known.0 = at;
            if grounded && near(at) {
                step(at, moving.with_y(0.0), known.1, &mut out);
            }
        }
        if let Some(physics) = world.get_resource::<Physics3d>() {
            let origin = se_ecs::local_origin(eye);
            let filter = QueryFilter3d {
                origin,
                ..QueryFilter3d::default()
            };
            let middle = (eye - origin).as_vec3();
            let reach = Vec3::splat(REACH as f32 * 0.5);
            for body in physics.solids_near(middle - reach, middle + reach, &filter) {
                if !body.dynamic || cars.contains(&body.entity) {
                    continue;
                }
                let (form, at, turn) = body.form();
                let shape = match form {
                    NearForm::Ball(radius) => GrainShape::Ball(radius),
                    NearForm::Block(half) => GrainShape::Block(half, 0.01),
                };
                out.push(Mover {
                    at: at + origin,
                    solid: GrainSolid {
                        shape,
                        at: Vec3::ZERO,
                        turn,
                        velocity: body.velocity_at(at.as_vec3()),
                        spin: body.spin(),
                        friction: 0.5,
                    },
                    rests: false,
                });
            }
        }
        out.sort_by(|a, b| a.at.distance(eye).total_cmp(&b.at.distance(eye)));
        out
    }
}

/// Roues et caisse d'un véhicule.
fn roll(params: &VehicleParams, state: &VehicleState, place: &Transform3d, out: &mut Vec<Mover>) {
    let turn = place.quat();
    let real = match params {
        VehicleParams::RealCar(p) => Some(p),
        VehicleParams::Built(b) => match &b.core {
            Core::Car(p) => Some(&**p),
            Core::Machine(_) => None,
        },
        _ => None,
    };
    let ahead = -state.velocity.dot(turn * Vec3::Z);
    for (i, (at, radius)) in wheel_places(params).into_iter().enumerate() {
        let steer = if i < 2 { state.steer } else { 0.0 };
        let own = turn * Quat::from_rotation_y(steer);
        let known = real.and(state.car.wheel_speed.get(i));
        let speed = known.copied().unwrap_or(ahead / radius.max(0.05));
        out.push(Mover {
            at: place.position() + (turn * (at + Vec3::Y * radius)).as_dvec3(),
            solid: GrainSolid {
                shape: GrainShape::Wheel(radius, TYRE),
                at: Vec3::ZERO,
                turn: own,
                velocity: state.velocity,
                spin: own * Vec3::NEG_X * speed,
                friction: 0.7,
            },
            rests: true,
        });
    }
    if let Some(p) = real {
        let half = Vec3::new(0.5 * p.track, 0.2, 0.5 * p.wheelbase + 0.6);
        let middle = Vec3::Y * (p.wheel_radius * 0.6 - p.ride_height + half.y);
        out.push(Mover {
            at: place.position() + (turn * middle).as_dvec3(),
            solid: GrainSolid {
                shape: GrainShape::Block(half, 0.08),
                at: Vec3::ZERO,
                turn,
                velocity: state.velocity,
                spin: Vec3::Y * state.yaw_rate,
                friction: 0.3,
            },
            rests: false,
        });
    }
}

/// Les deux pieds d'un marcheur : l'un reste posé pendant que l'autre avance.
fn step(at: DVec3, moving: Vec3, walked: f32, out: &mut Vec<Mover>) {
    let way = moving.normalize_or_zero();
    let side = Vec3::new(-way.z, 0.0, way.x) * APART;
    for foot in [0.0, 0.5] {
        let phase = (walked / STRIDE + foot).fract();
        // Première moitié de la foulée : posé, il recule sous le corps ; seconde : en l'air.
        let (along, lift, speed) = if phase < 0.5 {
            (0.25 - phase, 0.0, 0.0)
        } else {
            let t = (phase - 0.5) * 2.0;
            (t * 0.5 - 0.25, (t * std::f32::consts::PI).sin(), 2.0)
        };
        let side = if foot == 0.0 { side } else { -side };
        let spot = way * (along * STRIDE) + side + Vec3::Y * (FOOT + 0.12 * lift);
        out.push(Mover {
            at: at + spot.as_dvec3(),
            solid: GrainSolid {
                shape: GrainShape::Ball(FOOT),
                at: Vec3::ZERO,
                turn: Quat::IDENTITY,
                velocity: moving * speed,
                spin: Vec3::ZERO,
                friction: 0.6,
            },
            rests: false,
        });
    }
}

/// Place laissée aux grains sous la surface (m), colonne par colonne.
#[derive(Debug, Clone, Copy)]
pub struct Opened<'a> {
    corner: IVec2,
    dug: &'a [f32],
}

impl Opened<'_> {
    /// Rien d'ouvert.
    pub const NONE: Self = Opened {
        corner: IVec2::ZERO,
        dug: &[],
    };

    /// Profondeur ouverte à la colonne `c` du sol.
    #[must_use]
    pub fn at(&self, c: IVec2) -> f32 {
        slot(c - self.corner)
            .and_then(|i| self.dug.get(i))
            .copied()
            .unwrap_or(0.0)
    }

    /// Vrai si une colonne est ouverte entre `low` et `high`, ou juste à côté.
    #[must_use]
    pub fn any(&self, low: IVec2, high: IVec2) -> bool {
        if self.dug.is_empty() {
            return false;
        }
        let from = (low - 1 - self.corner).max(IVec2::ZERO);
        let to = (high + 1 - self.corner).min(IVec2::splat(SIDE - 1));
        (from.y..=to.y).any(|z| {
            (from.x..=to.x).any(|x| {
                let i = slot(IVec2::new(x, z));
                i.and_then(|i| self.dug.get(i)).is_some_and(|d| *d > 0.0)
            })
        })
    }
}

/// Cellules du calcul par colonne de `cell` mètres : 2,5 cm pour les reliefs fins.
fn finer(cell: f32) -> i32 {
    if cell < 0.075 { 2 } else { 4 }
}

/// Grains côte à côte dans une colonne : deux par cellule.
fn across(cell: f32) -> i32 {
    2 * finer(cell)
}

/// Hauteur de la zone (m).
fn tall(cell: f32) -> f32 {
    (TALL * 4) as f32 * cell / finer(cell) as f32
}

fn slot(c: IVec2) -> Option<usize> {
    let inside = c.cmpge(IVec2::ZERO).all() && c.cmplt(IVec2::splat(SIDE)).all();
    inside.then(|| (c.x + c.y * SIDE) as usize)
}

/// Grains d'un sol, autour de ce qui le remue.
pub(crate) struct Zone {
    key: u64,
    /// Colonne du sol au coin de la zone, et altitude de son fond depuis le coin du sol (m).
    corner: IVec2,
    base: f32,
    /// Dernière altitude connue de chaque colonne ; place ouverte ; temps depuis le dernier remous.
    tops: Vec<f32>,
    dug: Vec<f32>,
    calm: Vec<f32>,
    /// Grains nés dans chaque colonne encore ouverte.
    held: Vec<u16>,
    revision: u64,
    instant: Option<f64>,
    idle: f32,
    /// Un calcul existe sur la carte graphique.
    live: bool,
    births: Vec<[f32; 4]>,
    floor: Vec<f32>,
}

impl Zone {
    pub fn new(key: u64) -> Self {
        Self {
            key,
            corner: IVec2::ZERO,
            base: 0.0,
            tops: Vec::new(),
            dug: Vec::new(),
            calm: Vec::new(),
            held: Vec::new(),
            revision: 0,
            instant: None,
            idle: 0.0,
            live: false,
            births: Vec::new(),
            floor: Vec::new(),
        }
    }

    pub fn grains(&self) -> u32 {
        self.held.iter().map(|h| u32::from(*h)).sum()
    }

    pub fn opened(&self) -> Opened<'_> {
        Opened {
            corner: self.corner,
            dug: &self.dug,
        }
    }

    /// Avance les grains jusqu'à `instant`. `eye` se compte depuis `origin`.
    #[allow(clippy::too_many_arguments)]
    pub fn advance(
        &mut self,
        gpu: &GpuContext,
        renderer: &mut Renderer3d,
        ground: &GroundBed,
        look: ModelId,
        (eye, origin): (Vec3, DVec3),
        instant: f64,
        movers: &[Mover],
    ) {
        let bed = &ground.bed;
        if bed.cell() > WIDEST {
            return;
        }
        let past = self.instant.replace(instant);
        let dt = past.map_or(f64::INFINITY, |p| instant - p);
        if dt == 0.0 {
            return;
        }
        // Un sol calme et déjà vu ne coûte rien.
        let touching: Vec<(&Mover, DVec3)> = movers
            .iter()
            .filter_map(|m| {
                let at = rest(m, ground);
                let top = ground.height(at)?;
                let reach = f64::from(size(&m.solid.shape));
                (at.y - reach < top + 0.1 && at.y + reach > top - 0.6).then_some((m, at))
            })
            .collect();
        if !(0.0..GAP).contains(&dt) || self.tops.is_empty() {
            self.reset(renderer);
            let eye = ground.local(eye.as_dvec3() + origin);
            let middle = touching.first().map_or(eye, |t| ground.local(t.1));
            self.settle_at(ground, middle);
            return;
        }
        let dt = dt as f32;
        let shift = self.follow(ground, &touching);
        let moving: Vec<&(&Mover, DVec3)> = touching.iter().filter(|t| stirs(&t.0.solid)).collect();
        let changed = bed.revision() != self.revision;
        if self.live || changed || !moving.is_empty() {
            self.stir(ground, changed, &moving);
            self.revision = bed.revision();
        }
        self.close(dt);
        let open = self.dug.iter().any(|d| *d > 0.0);
        self.idle = if open { 0.0 } else { self.idle + dt };
        if !open && (!self.live || self.idle > IDLE) {
            if self.live {
                renderer.drop_grains(self.key);
                self.live = false;
            }
            return;
        }
        self.live = self.compute(gpu, renderer, ground, look, origin, (dt, shift), &touching);
        if !self.live {
            // Pas de grains sur cette machine, ou pas encore : le relief reste entier.
            self.dug.fill(0.0);
            self.held.fill(0);
        }
    }

    fn reset(&mut self, renderer: &mut Renderer3d) {
        if self.live {
            renderer.drop_grains(self.key);
        }
        self.live = false;
        self.idle = 0.0;
        self.dug.fill(0.0);
        self.held.fill(0);
    }

    /// Pose la zone, vide, autour de `middle`.
    fn settle_at(&mut self, ground: &GroundBed, middle: Vec2) {
        let count = (SIDE * SIDE) as usize;
        self.corner = ground.bed.column(middle) - SIDE / 2;
        self.tops = vec![0.0; count];
        self.dug = vec![0.0; count];
        self.calm = vec![0.0; count];
        self.held = vec![0; count];
        self.base = self.level(ground, middle);
        for i in 0..count {
            self.tops[i] = top(ground, self.corner + place(i));
        }
        self.revision = ground.bed.revision();
    }

    /// Altitude du fond de la zone quand elle est centrée sur `middle`.
    fn level(&self, ground: &GroundBed, middle: Vec2) -> f32 {
        let tall = tall(ground.bed.cell());
        let h = ground.bed.height(middle).unwrap_or(0.0);
        let cell = ground.bed.cell();
        ((h - 0.4 * tall) / cell).round() * cell
    }

    /// Déplace la zone avec ce qui remue, par colonnes entières. Renvoie son trajet (m).
    fn follow(&mut self, ground: &GroundBed, touching: &[(&Mover, DVec3)]) -> Vec3 {
        let first = touching.iter().find(|t| stirs(&t.0.solid));
        let Some((_, at)) = first else {
            return Vec3::ZERO;
        };
        let middle = ground.local(*at);
        let cell = ground.bed.cell();
        let off = (middle / cell).round().as_ivec2() - self.corner - SIDE / 2;
        let level = self.level(ground, middle);
        let climbs = (level - self.base).abs() > 0.2 * tall(cell);
        if off.abs().max_element() < SIDE / 5 && !climbs {
            return Vec3::ZERO;
        }
        let rise = if climbs { level - self.base } else { 0.0 };
        self.base += rise;
        self.corner += off;
        let count = (SIDE * SIDE) as usize;
        let from = |i: usize| slot(place(i) + off);
        let moved = |old: &[f32]| -> Vec<f32> {
            (0..count)
                .map(|i| from(i).map_or(0.0, |j| old[j]))
                .collect()
        };
        self.dug = moved(&self.dug);
        self.calm = moved(&self.calm);
        self.held = (0..count)
            .map(|i| from(i).map_or(0, |j| self.held[j]))
            .collect();
        self.tops = (0..count)
            .map(|i| from(i).map_or_else(|| top(ground, self.corner + place(i)), |j| self.tops[j]))
            .collect();
        Vec3::new(off.x as f32 * cell, rise, off.y as f32 * cell)
    }

    /// Ouvre les colonnes remuées et y fait naître des grains.
    fn stir(&mut self, ground: &GroundBed, changed: bool, moving: &[&(&Mover, DVec3)]) {
        let bed = &ground.bed;
        let cell = bed.cell();
        let mut wanted: Vec<(f32, usize)> = Vec::new();
        // Sous et juste devant un solide : les grains sont là avant que le sol ne cède.
        for (mover, at) in moving {
            let middle = ground.local(*at);
            let reach = size(&mover.solid.shape);
            let bottom = (at.y - ground.corner.y) as f32;
            let ahead = mover.solid.velocity.with_y(0.0) * 0.05;
            let half = ((reach + ahead.length()) / cell + SPREAD).ceil() as i32;
            let center = bed.column(middle);
            for z in -half..=half {
                for x in -half..=half {
                    let c = center + IVec2::new(x, z);
                    let Some(i) = slot(c - self.corner) else {
                        continue;
                    };
                    let from = Vec3::new(middle.x, bottom, middle.y);
                    let flat = c.as_vec2() * cell;
                    let p = Vec3::new(flat.x, self.tops[i], flat.y);
                    let gap = [Vec3::ZERO, ahead]
                        .map(|a| distance(&mover.solid, p - from - a))
                        .into_iter()
                        .fold(f32::MAX, f32::min);
                    if gap < SPREAD * cell {
                        wanted.push((gap, i));
                    }
                }
            }
        }
        if changed {
            for i in 0..self.tops.len() {
                let now = top(ground, self.corner + place(i));
                if (now - self.tops[i]).abs() > MOVED {
                    wanted.push((SPREAD * 0.5 * cell, i));
                }
            }
        }
        wanted.sort_by(|a, b| a.0.total_cmp(&b.0));
        let grain = cell / across(cell) as f32;
        let (mut opened, mut coming) = (HashMap::new(), 0);
        let deep = self.taper(&wanted);
        let mut alive = self.grains();
        for (_, i) in wanted {
            let want = deep.get(&i).copied().unwrap_or(0.0);
            let c = place(i);
            let rim = c.min(SIDE - 1 - c).min_element() < RIM;
            let all = self.corner + c;
            if rim || se_grains::is_bare(bed, all) {
                continue;
            }
            self.calm[i] = 0.0;
            if self.dug[i] >= want || opened.contains_key(&i) {
                continue;
            }
            // Un grain de plus par épaisseur manquante, sur toute la colonne.
            let bottom = (top(ground, all) - want).max(bed.floor(all).unwrap_or(0.0));
            let deep = (self.tops[i] - self.dug[i] - bottom).max(0.0);
            let count = (deep / grain).round() as usize * across(cell).pow(2) as usize;
            if coming + count > MOST_BIRTHS * 9 / 10 || alive + count as u32 > GRAINS {
                continue;
            }
            coming += count;
            alive += count as u32;
            self.held[i] = self.held[i].saturating_add(count as u16);
            opened.insert(i, want);
        }
        self.fill(ground, &opened);
        for (i, want) in opened {
            self.dug[i] = want;
        }
        if changed {
            for i in 0..self.tops.len() {
                self.tops[i] = top(ground, self.corner + place(i));
            }
        }
    }

    /// Profondeur à ouvrir dans chaque colonne remuée : le bord descend en pente douce, sans mur
    /// que les grains laisseraient voir en glissant.
    fn taper(&self, wanted: &[(f32, usize)]) -> HashMap<usize, f32> {
        let mut deep: HashMap<usize, f32> = wanted.iter().map(|w| (w.1, DEEP)).collect();
        for _ in 0..(DEEP / STAIR).ceil() as usize {
            let before = deep.clone();
            for (i, own) in &mut deep {
                for d in [IVec2::X, IVec2::Y, IVec2::NEG_X, IVec2::NEG_Y] {
                    let near = slot(place(*i) + d).map_or(0.0, |n| {
                        before.get(&n).copied().unwrap_or(0.0).max(self.dug[n])
                    });
                    *own = own.min(near + STAIR);
                }
            }
        }
        deep
    }

    /// Remplit de grains la place que libèrent les colonnes `opened`, talus compris : entre deux
    /// colonnes, la surface est une pente.
    fn fill(&mut self, ground: &GroundBed, opened: &HashMap<usize, f32>) {
        let bed = &ground.bed;
        let cell = bed.cell();
        let n = across(cell) as usize;
        let grain = cell / n as f32;
        let mut quads: Vec<IVec2> = opened
            .keys()
            .flat_map(|i| [IVec2::ZERO, IVec2::X, IVec2::Y, IVec2::ONE].map(|d| place(*i) - d))
            .collect();
        quads.sort_by_key(|q| (q.y, q.x));
        quads.dedup();
        for quad in quads {
            let corners = [IVec2::ZERO, IVec2::X, IVec2::Y, IVec2::ONE].map(|d| quad + d);
            let Some(slots) = corners
                .iter()
                .map(|c| slot(*c))
                .collect::<Option<Vec<usize>>>()
            else {
                continue;
            };
            let high: Vec<f32> = (slots.iter())
                .map(|i| self.tops[*i] - self.dug[*i])
                .collect();
            let low: Vec<f32> = (slots.iter().zip(&high))
                .map(|(i, high)| {
                    let Some(want) = opened.get(i) else {
                        return *high;
                    };
                    let all = self.corner + place(*i);
                    (top(ground, all) - want).max(bed.floor(all).unwrap_or(0.0))
                })
                .collect();
            let tight = bed.stack(self.corner + quad).map_or(1000, |s| s.tight);
            let packed = packing(bed.kind(), tight);
            for k in 0..n * n {
                let f = (Vec2::new((k % n) as f32, (k / n) as f32) + 0.5) / n as f32;
                let at = |h: &[f32]| {
                    let near = h[0] + (h[1] - h[0]) * f.x;
                    let far = h[2] + (h[3] - h[2]) * f.x;
                    near + (far - near) * f.y
                };
                let (from, to) = (at(&low), at(&high));
                let seed = (k as u32) << 16 ^ (quad.x + quad.y * SIDE) as u32;
                // Même le bord, plus mince qu'un grain, en reçoit un : il montrerait une fente.
                // Une part de grain au hasard : la masse est juste en moyenne.
                let layers = (to - from) / grain + 0.5 * scatter(seed).x;
                let layers = layers.round().max(f32::from(to - from > 5e-4));
                for layer in 0..layers as u32 {
                    if self.births.len() >= MOST_BIRTHS {
                        return;
                    }
                    let luck = scatter(seed ^ layer.wrapping_mul(0x01F1_23BB)) * 0.35;
                    let flat = (quad.as_vec2() + f) * cell;
                    let high = to - self.base - (layer as f32 + 0.5) * grain;
                    let p = Vec3::new(flat.x, high, flat.y) + luck * grain;
                    self.births.push(p.extend(packed).to_array());
                }
            }
        }
    }

    /// Le sol remonte là où plus rien ne bouge, plus vite quand les grains manquent.
    fn close(&mut self, dt: f32) {
        let alive = self.grains();
        let hurry = if alive > GRAINS / 2 { 3.0 } else { 1.0 };
        for ((dug, calm), held) in self.dug.iter_mut().zip(&mut self.calm).zip(&mut self.held) {
            if *dug <= 0.0 {
                continue;
            }
            *calm += dt * hurry;
            if *calm > CALM {
                *dug = (*dug - DEEP * dt * hurry / CLOSING).max(0.0);
                if *dug == 0.0 {
                    *held = 0;
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn compute(
        &mut self,
        gpu: &GpuContext,
        renderer: &mut Renderer3d,
        ground: &GroundBed,
        look: ModelId,
        origin: DVec3,
        (dt, shift): (f32, Vec3),
        touching: &[(&Mover, DVec3)],
    ) -> bool {
        let bed = &ground.bed;
        let cell = bed.cell();
        self.floor.clear();
        for i in 0..self.tops.len() {
            let c = (self.corner + place(i)).clamp(IVec2::ZERO, bed.size() - 1);
            let low = bed.floor(c).unwrap_or(0.0);
            let height = bed.top(c).unwrap_or(0.0) - self.dug[i];
            self.floor.push(height.max(low) - self.base);
        }
        let flat = self.corner.as_vec2() * cell;
        let corner = Vec3::new(flat.x, self.base, flat.y);
        let solids: Vec<GrainSolid> = touching
            .iter()
            .map(|(m, at)| GrainSolid {
                at: (*at - ground.corner).as_vec3() - corner,
                ..m.solid
            })
            .collect();
        let side = (SIDE * finer(cell) / 4) as u32;
        let room = GrainRoom {
            cell: cell / finer(cell) as f32,
            tiles: [side, TALL, side],
            grains: GRAINS,
            floor: [SIDE as u32; 2],
            floor_step: cell,
            floor_friction: match bed.kind() {
                SoilKind::Mud => -1.0,
                SoilKind::Sand | SoilKind::Snow => 0.6,
            },
        };
        let view = GrainView {
            corner: (ground.corner - origin).as_vec3() + corner,
            look,
            uv: flat / PATCH,
            patch: PATCH,
            relief: 0.3,
        };
        let frame = GrainFrame {
            dt,
            shift,
            floor: &self.floor,
            births: &self.births,
            solids: &solids,
        };
        let matter = gpu_matter(&light(bed.kind()));
        let done = renderer.advance_grains(gpu, self.key, (matter, room), &view, &frame);
        self.births.clear();
        done
    }
}

/// Matière calculée pour l'image : plus souple que la vraie, pour de plus longs pas.
fn light(kind: SoilKind) -> Matter {
    match kind {
        SoilKind::Sand => Matter::sand().with_sound(10.0),
        SoilKind::Snow => Matter::snow().with_sound(15.0),
        SoilKind::Mud => Matter::mud(),
    }
}

/// Tassement d'une colonne, tel que la loi de la neige le garde.
fn packing(kind: SoilKind, tight: u16) -> f32 {
    match kind {
        SoilKind::Snow => (f32::from(tight) / 1000.0).max(1.0).ln(),
        SoilKind::Sand | SoilKind::Mud => 0.0,
    }
}

/// Un solide remue s'il bouge ou s'il tourne.
fn stirs(solid: &GrainSolid) -> bool {
    solid.velocity.length() + solid.spin.length() * size(&solid.shape) > STILL
}

/// Place d'un solide : une roue touche le fond de son ornière.
fn rest(mover: &Mover, ground: &GroundBed) -> DVec3 {
    let mut at = mover.at;
    if let GrainShape::Wheel(radius, _) = mover.solid.shape
        && mover.rests
        && let Some(top) = ground.height(at)
    {
        let sits = top + f64::from(radius);
        if (sits - at.y).abs() < 0.4 {
            at.y = sits;
        }
    }
    at
}

/// Rayon de la boule qui contient un solide.
fn size(shape: &GrainShape) -> f32 {
    match shape {
        GrainShape::Ball(r) => *r,
        GrainShape::Block(half, _) => half.length(),
        GrainShape::Wheel(r, half) => r.hypot(*half),
        GrainShape::Capsule(r, half) => r + half,
    }
}

/// Distance d'un point au solide, `p` depuis son centre.
fn distance(solid: &GrainSolid, p: Vec3) -> f32 {
    let p = solid.turn.inverse() * p;
    match solid.shape {
        GrainShape::Ball(r) => p.length() - r,
        GrainShape::Block(half, _) => {
            let d = p.abs() - half;
            d.max(Vec3::ZERO).length() + d.max_element().min(0.0)
        }
        GrainShape::Wheel(r, half) => (p.y.hypot(p.z) - r).max(p.x.abs() - half),
        GrainShape::Capsule(r, half) => (p - Vec3::Y * p.y.clamp(-half, half)).length() - r,
    }
}

fn place(i: usize) -> IVec2 {
    IVec2::new(i as i32 % SIDE, i as i32 / SIDE)
}

fn top(ground: &GroundBed, c: IVec2) -> f32 {
    ground.bed.top(c).unwrap_or(0.0)
}

/// Écart de −1 à 1 par axe, toujours le même pour un même grain.
fn scatter(n: u32) -> Vec3 {
    let mut h = n.wrapping_mul(0x9E37_79B1) ^ 0x5bd1_e995;
    let mut next = || {
        h ^= h >> 15;
        h = h.wrapping_mul(0x85EB_CA77);
        h ^= h >> 13;
        (h >> 8) as f32 * (2.0 / 16_777_216.0) - 1.0
    };
    Vec3::new(next(), next(), next())
}

#[cfg(test)]
mod tests {
    use super::*;
    use se_ecs::LooseGround;

    fn field() -> GroundBed {
        let ground = LooseGround {
            size: [10.0, 10.0],
            depth: 0.3,
            cell: 0.1,
            soil: SoilKind::Sand,
            mounds: Vec::new(),
        };
        GroundBed::new(&ground, DVec3::ZERO)
    }

    fn rolling(at: DVec3) -> Mover {
        Mover {
            at,
            solid: GrainSolid {
                shape: GrainShape::Ball(0.3),
                at: Vec3::ZERO,
                turn: Quat::IDENTITY,
                velocity: Vec3::X,
                spin: Vec3::ZERO,
                friction: 0.5,
            },
            rests: false,
        }
    }

    #[test]
    fn grains_fill_what_the_surface_leaves_and_the_ground_closes() {
        let ground = field();
        let mut zone = Zone::new(1);
        zone.settle_at(&ground, ground.local(DVec3::ZERO));
        let mover = rolling(DVec3::new(0.0, 0.5, 0.0));
        // Les naissances sont comptées par image : la zone s'ouvre en quelques-unes.
        let mut grains = 0;
        for _ in 0..6 {
            zone.stir(&ground, false, &[&(&mover, mover.at)]);
            grains += zone.births.len();
            zone.births.clear();
        }
        let open: f32 = zone.dug.iter().sum::<f32>() * 0.01;
        let born = grains as f32 * (0.1f32 / across(0.1) as f32).powi(3);
        assert!(open > 0.01, "{open} m³ ouverts");
        assert!((born / open - 1.0).abs() < 0.1, "{born} et {open} m³");
        // Pas de mur : une marche de 3 cm au plus d'une colonne à la suivante.
        for i in 0..zone.dug.len() {
            for d in [IVec2::X, IVec2::Y] {
                let near = slot(place(i) + d).map_or(0.0, |n| zone.dug[n]);
                let own = zone.dug[i];
                assert!((own - near).abs() < STAIR + 1e-5, "{own} puis {near}");
            }
        }
        for _ in 0..80 {
            zone.close(1.0 / 60.0);
        }
        assert_eq!((zone.dug.iter().sum::<f32>(), zone.grains()), (0.0, 0));
    }

    #[test]
    fn the_zone_follows_without_losing_what_is_open() {
        let ground = field();
        let mut zone = Zone::new(1);
        zone.settle_at(&ground, ground.local(DVec3::ZERO));
        let mover = rolling(DVec3::new(3.0, 0.5, 0.0));
        zone.stir(&ground, false, &[&(&mover, mover.at)]);
        let (open, corner) = (zone.dug.iter().sum::<f32>(), zone.corner);
        let shift = zone.follow(&ground, &[(&mover, mover.at)]);
        assert!((shift - Vec3::X * 3.0).length() < 1e-4, "{shift}");
        assert_eq!(zone.corner, corner + IVec2::new(30, 0));
        assert!((zone.dug.iter().sum::<f32>() - open).abs() < 1e-4);
    }
}
