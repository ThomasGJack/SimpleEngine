//! Phase 188 : un essai de sable, de neige ou de boue calculé en direct sur la carte graphique,
//! pendant que la partie tourne. Le pied et la roue suivent la descente que le calcul exact
//! ([`Recording`]) a mesurée ; les grains, eux, ne sont jamais rejoués.

use std::sync::Arc;

use glam::{Quat, Vec3};
use se_ecs::{SoilKind, SoilTrial};
use se_grains::bench::{Recording, SoilTest, matter_of};
use se_grains::trials::grip;
use se_grains::{Heap, Matter, Shape};
use se_render::grains::{GrainFrame, GrainMatter, GrainRoom, GrainShape, GrainSolid, MOST_BIRTHS};

use crate::loose_view::gpu_matter;

/// Plus longue avance d'une image (s) : un ralentissement du jeu se rattrape en plusieurs images.
const LONGEST: f32 = 1.0 / 60.0;
/// Plus petite part de cette avance quand le jeu ralentit.
pub(crate) const SLOWEST: f32 = 0.25;
/// Avance d'une image où le temps s'arrête : assez pour faire naître des grains.
const STILL: f32 = 1e-6;
/// Écart entre deux images d'un enregistrement (s).
const BETWEEN: f32 = 1.0 / 120.0;
/// Côté d'un carreau (cellules).
const TILE: f32 = 4.0;
/// Fond au-dessus du bas de la zone (cellules) : son premier carreau doit rester vide.
const UNDER: f32 = 6.0;
/// Marge de plus (cellules) : un grain contre une paroi ne doit pas toucher le tour de la zone, où il
/// disparaît.
const EDGE: f32 = 6.0;
/// Demi-épaisseur d'une paroi (m).
const WALL: f32 = 0.04;

/// Un essai en cours sur la carte graphique.
pub struct SoilLive {
    test: SoilTest,
    turn: Quat,
    room: GrainRoom,
    floor: Vec<f32>,
    starts: Vec<[f32; 4]>,
    born: usize,
    time: f32,
    pace: f32,
    walls: Vec<GrainSolid>,
    guide: Option<Arc<Recording>>,
    births: Vec<[f32; 4]>,
    solids: Vec<GrainSolid>,
}

/// Grains au départ de `test`, depuis le milieu du fond.
#[must_use]
pub fn starts(test: &SoilTest) -> Vec<Vec3> {
    let mut heap = Heap::new(matter_of(test.soil), test.cell());
    let size = test.size();
    if test.trial == SoilTrial::Cylinder {
        let half = Vec3::new(0.1, 0.0, 0.1);
        heap.fill(-half, half + Vec3::Y * 0.2, |p| p.x.hypot(p.z) < 0.1);
    } else {
        let half = Vec3::new(0.5 * size.x, 0.0, 0.5 * size.z);
        heap.fill(-half, half + Vec3::Y * size.y, |_| true);
    }
    heap.grains.iter().map(|g| g.at).collect()
}

impl SoilLive {
    /// Vrai si cet essai se calcule en direct : une couche sans fin sur une pente ne le peut pas.
    #[must_use]
    pub fn can(test: &SoilTest) -> bool {
        test.trial != SoilTrial::Slope
    }

    /// Essai prêt à partir, tourné de `turn`. `guide` donne le chemin du pied ou de la roue ; sans
    /// lui, la couche reste au repos.
    #[must_use]
    pub fn new(test: SoilTest, turn: Quat, guide: Option<Arc<Recording>>) -> Self {
        let cell = test.cell();
        let size = test.size();
        let across = (turn * Vec3::X).abs() * size.x + (turn * Vec3::Z).abs() * size.z;
        // Un carreau vide de chaque côté ; en hauteur, de quoi projeter la matière.
        let tile = TILE * cell;
        let tiles = |length: f32| ((length + EDGE * cell) / tile).ceil() as u32 + 2;
        let spray = match test.trial {
            SoilTrial::Cylinder => 0.06,
            SoilTrial::Step | SoilTrial::Slope => 0.35,
            // La roue emporte de la boue jusqu'à son sommet.
            SoilTrial::Wheel => 0.7,
        };
        let tiles = [
            tiles(across.x),
            tiles(size.y + spray + UNDER * cell),
            tiles(across.z),
        ];
        let wide = Vec3::new(tiles[0] as f32, 0.0, tiles[2] as f32) * tile;
        let middle = wide * 0.5 + Vec3::Y * UNDER * cell;
        let starts: Vec<[f32; 4]> = (starts(&test).into_iter())
            .map(|p| (middle + turn * p).extend(0.0).to_array())
            .collect();
        let points = [2, (wide.z / wide.x).ceil() as u32 + 1];
        let sticks = Heap::new(matter_of(test.soil), cell).ground_friction;
        let friction = grip(&matter_of(test.soil));
        let walls = if test.trial == SoilTrial::Cylinder {
            Vec::new()
        } else {
            let high = 0.5 * (size.y + spray);
            let wall = |at: Vec3, half: Vec3| GrainSolid {
                shape: GrainShape::Block(half, 0.0),
                at: middle + turn * (at + Vec3::Y * high),
                turn,
                velocity: Vec3::ZERO,
                spin: Vec3::ZERO,
                friction,
            };
            let (x, z) = (0.5 * size.x + WALL, 0.5 * size.z + WALL);
            let (side, end) = (
                Vec3::new(x + WALL, high, WALL),
                Vec3::new(WALL, high, z + WALL),
            );
            vec![
                wall(Vec3::X * x, end),
                wall(Vec3::NEG_X * x, end),
                wall(Vec3::Z * z, side),
                wall(Vec3::NEG_Z * z, side),
            ]
        };
        Self {
            test,
            turn,
            room: GrainRoom {
                cell,
                tiles,
                grains: starts.len() as u32,
                floor: points,
                floor_step: wide.x,
                floor_friction: sticks.unwrap_or(-1.0),
            },
            floor: vec![UNDER * cell; (points[0] * points[1]) as usize],
            starts,
            born: 0,
            time: 0.0,
            pace: 1.0,
            walls,
            guide,
            births: Vec::new(),
            solids: Vec::new(),
        }
    }

    /// Matière et taille du calcul.
    #[must_use]
    pub fn setup(&self) -> (GrainMatter, GrainRoom) {
        (gpu_matter(&supple(self.test.soil)), self.room)
    }

    /// Du coin de la zone au milieu du fond.
    #[must_use]
    pub fn middle(&self) -> Vec3 {
        let tile = TILE * self.room.cell;
        Vec3::new(
            0.5 * self.room.tiles[0] as f32 * tile,
            UNDER * self.room.cell,
            0.5 * self.room.tiles[2] as f32 * tile,
        )
    }

    /// Instant atteint (s).
    #[must_use]
    pub fn time(&self) -> f32 {
        self.time
    }

    /// Vrai une fois l'essai fini.
    #[must_use]
    pub fn ended(&self) -> bool {
        self.time >= self.test.seconds() - 1e-3
    }

    /// Vrai quand toute la matière est là et que l'essai n'est pas parti.
    #[must_use]
    pub fn loaded(&self) -> bool {
        self.born == self.starts.len() && self.time == 0.0
    }

    /// Repart du début, avec les grains déjà nés et le chemin `guide`.
    pub fn rewind(&mut self, guide: Option<Arc<Recording>>) {
        self.time = 0.0;
        self.guide = guide;
    }

    /// Part de l'avance permise à chaque image : une machine lente voit l'essai au ralenti, sans
    /// que le jeu saccade.
    pub fn set_pace(&mut self, pace: f32) {
        self.pace = pace.clamp(SLOWEST, 1.0);
    }

    /// Chemin suivi par le pied ou la roue.
    #[must_use]
    pub fn guide(&self) -> Option<&Arc<Recording>> {
        self.guide.as_ref()
    }

    /// Ce que la prochaine image calcule, pour s'approcher de l'instant `until`.
    pub fn advance(&mut self, until: f32) -> GrainFrame<'_> {
        let to = (self.born + MOST_BIRTHS).min(self.starts.len());
        self.births.clear();
        self.births.extend_from_slice(&self.starts[self.born..to]);
        // Le temps part quand toute la matière est là.
        let dt = if self.born == self.starts.len() {
            (until - self.time).clamp(STILL, LONGEST * self.pace)
        } else {
            STILL
        };
        self.born = to;
        self.solids.clone_from(&self.walls);
        if let Some(guide) = &self.guide {
            let middle = self.middle();
            let friction = grip(&matter_of(self.test.soil));
            let place = |time: f32| {
                let at = (time / BETWEEN).clamp(0.0, (guide.frames.len().max(1) - 1) as f32);
                let (a, part) = (at as usize, at.fract());
                let b = (a + 1).min(guide.frames.len().max(1) - 1);
                move |i: usize| {
                    let from = guide.frames.get(a)?.solids.get(i)?;
                    let to = guide.frames.get(b)?.solids.get(i)?;
                    Some((from.0.lerp(to.0, part), from.1.slerp(to.1, part)))
                }
            };
            let (now, next) = (place(self.time), place(self.time + BETWEEN));
            for (i, shape) in guide.shapes.iter().enumerate() {
                let (Some((at, turn)), Some((to, turned))) = (now(i), next(i)) else {
                    continue;
                };
                let moving = dt > STILL;
                let rate = if moving { BETWEEN.recip() } else { 0.0 };
                self.solids.push(GrainSolid {
                    shape: shape_of(shape),
                    at: middle + self.turn * at,
                    turn: self.turn * turn,
                    velocity: self.turn * (to - at) * rate,
                    spin: self.turn * (turned * turn.inverse()).to_scaled_axis() * rate,
                    friction,
                });
            }
        }
        if dt > STILL {
            self.time += dt;
        }
        GrainFrame {
            dt,
            shift: Vec3::ZERO,
            floor: &self.floor,
            births: &self.births,
            solids: &self.solids,
        }
    }
}

/// Matière calculée en direct : plus souple que la vraie, pour de plus longs pas. Une neige à
/// 15 m/s perd des grains sous le pied.
fn supple(soil: SoilKind) -> Matter {
    let matter = matter_of(soil);
    match soil {
        SoilKind::Sand => matter.with_sound(10.0),
        SoilKind::Snow => matter.with_sound(30.0),
        SoilKind::Mud => matter,
    }
}

fn shape_of(shape: &Shape) -> GrainShape {
    match *shape {
        Shape::Ball(r) => GrainShape::Ball(r),
        Shape::Block(half, round) => GrainShape::Block(half, round),
        Shape::Wheel(r, half) => GrainShape::Wheel(r, half),
        Shape::Capsule(r, half) => GrainShape::Capsule(r, half),
    }
}
