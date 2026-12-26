//! Un pied et une roue dans la matière, avec les efforts qu'elle leur rend (phase 188).
//!
//! Mêmes essais que la fiche 13 des références calculées : le pas d'une personne de 80 kg dans une
//! couche de 10 cm, et une roue de 64 cm chargée de 3 300 N tirée dans une couche de 15 cm.

use std::f32::consts::FRAC_PI_2;

use glam::{Quat, Vec3};

use crate::{Heap, Matter, Nature, Shape, Solid};

const GRAVITY: f32 = 9.81;
/// Durée sur laquelle les efforts sont lissés, comme dans la référence (s).
const SMOOTH: f32 = 1.0 / 60.0;
/// Temps laissé à la couche pour porter son propre poids avant l'essai (s).
const SETTLE: f32 = 0.1;

/// Un instant d'un essai.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Moment {
    /// Temps (s).
    pub time: f32,
    /// Force du sol, vers le haut (N).
    pub lift: f32,
    /// Force du sol le long de la marche, positive quand elle pousse en avant (N).
    pub thrust: f32,
    /// Enfoncement (m).
    pub sink: f32,
    /// Place le long de la marche (m).
    pub along: f32,
}

/// Ce qu'un essai a donné.
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    /// Un instant toutes les 5 ms environ, efforts lissés sur un soixantième de seconde.
    pub moments: Vec<Moment>,
    /// Matière à la fin.
    pub mass: f64,
    /// Matière au départ.
    pub mass_before: f64,
}

impl Record {
    /// Moyenne de `value` entre deux temps.
    #[must_use]
    pub fn mean(&self, from: f32, to: f32, value: impl Fn(&Moment) -> f32) -> f32 {
        let kept = self
            .moments
            .iter()
            .filter(|m| m.time >= from && m.time < to);
        let (sum, count) = kept.fold((0.0, 0.0), |(s, n), m| (s + value(m), n + 1.0));
        sum / count
    }

    /// Plus grande valeur entre deux temps ; la plus petite avec l'opposé de `value`.
    #[must_use]
    pub fn most(&self, from: f32, to: f32, value: impl Fn(&Moment) -> f32) -> f32 {
        self.moments
            .iter()
            .filter(|m| m.time >= from && m.time < to)
            .map(value)
            .fold(f32::NEG_INFINITY, f32::max)
    }

    /// Part de la matière perdue en route.
    #[must_use]
    pub fn lost(&self) -> f64 {
        1.0 - self.mass / self.mass_before
    }
}

/// Relevé brut, lissé à la fin.
struct Log {
    raw: Vec<(f32, Moment)>,
}

impl Log {
    fn finish(self, heap: &Heap, mass_before: f64, inside: &dyn Fn(Vec3) -> f32) -> Record {
        let last = self.raw.last().map_or(0.0, |r| r.1.time);
        let count = (last / 0.005) as usize;
        let moments = (0..=count)
            .filter_map(|i| {
                let time = i as f32 * 0.005;
                let mut sum = Moment::default();
                let mut long = 0.0;
                let from = self.raw.partition_point(|r| r.1.time < time - 0.5 * SMOOTH);
                for (dt, m) in &self.raw[from..] {
                    if m.time > time + 0.5 * SMOOTH {
                        break;
                    }
                    sum.lift += m.lift * dt;
                    sum.thrust += m.thrust * dt;
                    sum.sink += m.sink * dt;
                    sum.along += m.along * dt;
                    long += dt;
                }
                (long > 0.0).then(|| Moment {
                    time,
                    lift: sum.lift / long,
                    thrust: sum.thrust / long,
                    sink: sum.sink / long,
                    along: sum.along / long,
                })
            })
            .collect();
        // Un grain passé à travers le bac compte comme perdu.
        let kept = heap
            .grains
            .iter()
            .filter(|g| inside(g.at) > -heap.cell())
            .count();
        Record {
            moments,
            mass: heap.mass() * kept as f64 / heap.grains.len().max(1) as f64,
            mass_before,
        }
    }
}

/// Frottement de la semelle ou du pneu contre la matière (estimé dans la fiche 13).
#[must_use]
pub fn grip(matter: &Matter) -> f32 {
    match matter.nature {
        Nature::Snow { .. } => 0.3,
        Nature::Dry { .. } | Nature::Paste { .. } => 0.6,
    }
}

/// Bac rempli sur `deep`, de −`long` à `long` le long de X et de 0 à `wide` le long de Z. L'autre
/// moitié est son reflet, et les efforts comptent double.
fn tray(matter: Matter, cell: f32, [long, wide]: [f32; 2], deep: f32) -> Heap {
    let mut heap = Heap::new(matter, cell);
    heap.fill(
        Vec3::new(-long, 0.0, 0.0),
        Vec3::new(long, deep, wide),
        |_| true,
    );
    heap.mirror[1][0] = 0.0;
    if matches!(matter.nature, Nature::Paste { .. }) {
        heap.ground_friction = None;
    }
    heap
}

/// Distance aux parois et au fond du bac.
fn walls([long, wide]: [f32; 2]) -> impl Fn(Vec3) -> f32 + Sync {
    move |p| p.y.min(long - p.x.abs()).min(wide - p.z)
}

/// Jambe et pose du pied pendant un pas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Walker {
    /// Masse de la personne (kg).
    pub weight: f32,
    /// Masse qui accompagne le pied (kg).
    pub leg: f32,
    /// Freinage de la cheville et du genou (N·s/m).
    pub damping: f32,
}

impl Default for Walker {
    fn default() -> Self {
        Self {
            weight: 80.0,
            leg: 5.0,
            damping: 1000.0,
        }
    }
}

/// Une ligne de `data/pas.csv`.
#[derive(Clone, Copy, Default)]
struct Pose([f32; 9]);

/// Durée entre deux lignes de `data/pas.csv` (s).
const POSE_STEP: f32 = 0.005;

fn poses() -> Vec<Pose> {
    include_str!("../data/pas.csv")
        .lines()
        .filter(|l| l.starts_with(|c: char| c == '-' || c.is_ascii_digit()))
        .map(|line| {
            let mut row = Pose::default();
            for (to, from) in row.0.iter_mut().zip(line.split(',')) {
                *to = from.parse().unwrap_or(0.0);
            }
            row
        })
        .collect()
}

/// Pose au temps `time`, et vitesse de chaque valeur.
fn pose_at(poses: &[Pose], time: f32) -> ([f32; 9], [f32; 9]) {
    let place = (time / POSE_STEP).clamp(0.0, poses.len() as f32 - 1.001);
    let (i, f) = (place as usize, place.fract());
    let (a, b) = (poses[i].0, poses[i + 1].0);
    (
        std::array::from_fn(|k| a[k] + (b[k] - a[k]) * f),
        std::array::from_fn(|k| (b[k] - a[k]) / POSE_STEP),
    )
}

/// Arrière et avant de la chaussure : demi-côtés, puis centre depuis la ligne des métatarses.
const SHOE: [(Vec3, Vec3); 2] = [
    (
        Vec3::new(0.1025, 0.05, 0.037),
        Vec3::new(-0.1025, 0.038, 0.0),
    ),
    (Vec3::new(0.045, 0.03, 0.048), Vec3::new(0.045, 0.018, 0.0)),
];

/// Matière telle qu'un pied la sent : un sable plus raide que celui des coulées, plus près du vrai.
#[must_use]
pub fn underfoot(matter: Matter) -> Matter {
    match matter.nature {
        Nature::Dry { .. } => matter.with_sound(60.0),
        Nature::Snow { .. } | Nature::Paste { .. } => matter,
    }
}

/// Regarde un essai avancer : matière, solides, temps (s).
pub type Watch<'a> = &'a mut dyn FnMut(&Heap, &[Solid], f32);

/// Instants où le pied entre dans la matière et en sort (s).
pub const STEP_TIMES: [f32; 2] = [0.165, 0.83];

/// Un pas dans une couche de 10 cm, sur des cellules de `cell` mètres. Le pied suit la pose d'un
/// marcheur réel ; son enfoncement et son glissement viennent des efforts.
#[must_use]
pub fn step(matter: Matter, walker: Walker, cell: f32) -> Record {
    step_seen(matter, walker, cell, &mut |_, _, _| ())
}

/// [`step`], regardé par `watch`.
pub fn step_seen(matter: Matter, walker: Walker, cell: f32, watch: Watch<'_>) -> Record {
    const DEEP: f32 = 0.1;
    let size = [0.25, 0.15];
    let mut heap = tray(matter, cell, size, DEEP);
    let mass_before = heap.mass();
    let walls = walls(size);
    heap.advance(SETTLE, &walls, &mut []);
    let top = surface(&heap);

    let poses = poses();
    let weight = walker.weight * GRAVITY;
    // Milieu de la chaussure au milieu du bac.
    let start = 0.06;
    let [rear, front] = SHOE.map(|(half, _)| Solid {
        friction: grip(&matter),
        ..Solid::new(Shape::Block(half, 0.008), Vec3::ZERO)
    });
    let mut solids = [rear, front];
    let (mut sink, mut sinking, mut slid, mut sliding, mut flown) = (0.0f32, 0.0, 0.0, 0.0, 0.0);
    let mut log = Log { raw: Vec::new() };
    // La chaussure est au-dessus de la couche jusque-là.
    let mut time = STEP_TIMES[0];
    while time < STEP_TIMES[1] {
        let dt = heap.longest(3.0);
        let (pose, rate) = pose_at(&poses, time);
        let [part, x, y, free, rear, front, fly, load, thrust] = pose;
        let joint = Vec3::new(start + x + flown + slid, top + y + free + sink, 0.0);
        let lifted = ((free + sink + 0.03) / 0.04).clamp(0.0, 1.0);
        let fly = fly * lifted * lifted;
        let moving = Vec3::new(rate[1] + fly + sliding, rate[2] + rate[3] + sinking, 0.0);
        for (solid, ((_, offset), (angle, turning))) in solids
            .iter_mut()
            .zip(SHOE.iter().zip([(rear, rate[4]), (front, rate[5])]))
        {
            solid.turn = Quat::from_rotation_z(angle);
            let arm = solid.turn * *offset;
            solid.at = joint + arm;
            solid.spin = Vec3::Z * turning;
            solid.velocity = moving + solid.spin.cross(arm);
        }
        let push = heap.advance(dt, &walls, &mut solids);
        let force = 2.0 * (push[0].force + push[1].force);
        // Fond dur du bac.
        let gap = top + free + sink;
        let hard = if gap < 0.001 {
            (1.0e6 * (0.001 - gap) - 3.0e3 * sinking).max(0.0)
        } else {
            0.0
        };
        let (m, c) = (walker.leg, walker.damping);
        if part > 0.0 && part < 1.0 {
            let floor = (-2.0e3 * (rate[1] + sliding)).clamp(-0.6 * hard, 0.6 * hard);
            sliding =
                (sliding + dt * (force.x + floor + thrust * weight) / m) / (1.0 + dt * 0.3 * c / m);
            sinking = (sinking + dt * (force.y + hard - load * weight) / m) / (1.0 + dt * c / m);
        } else if part >= 1.0 {
            sliding *= 1.0 - (dt / 0.02).min(1.0);
            let w = 18.0;
            sinking = (sinking + dt * (force.y.clamp(-60.0, 60.0) / m - w * w * sink))
                / (1.0 + dt * 2.0 * w);
        }
        sink += dt * sinking;
        slid += dt * sliding;
        flown += dt * fly;
        log.raw.push((
            dt,
            Moment {
                time,
                lift: force.y + hard,
                thrust: force.x,
                sink: -sink,
                along: joint.x,
            },
        ));
        watch(&heap, &solids, time);
        time += dt;
    }
    log.finish(&heap, mass_before, &walls)
}

/// Hauteur moyenne de la surface (m).
fn surface(heap: &Heap) -> f32 {
    2.0 * heap.grains.iter().map(|g| g.at.y).sum::<f32>() / heap.grains.len().max(1) as f32
}

/// Charge usuelle de la roue (N).
pub const WHEEL_LOAD: f32 = 3300.0;

/// Une roue libre de 64 cm de haut et 20,5 cm de large, chargée de `load` newtons, tirée à 1,2 m/s dans
/// une couche de 15 cm, sur des cellules de `cell` mètres.
#[must_use]
pub fn roll(matter: Matter, load: f32, cell: f32) -> Record {
    roll_seen(matter, load, cell, &mut |_, _, _| ())
}

/// [`roll`], regardé par `watch`.
pub fn roll_seen(matter: Matter, weight: f32, cell: f32, watch: Watch<'_>) -> Record {
    const DEEP: f32 = 0.15;
    const RADIUS: f32 = 0.32;
    const SPEED: f32 = 1.2;
    /// Raideur et amortissement du pneu sur un fond dur.
    const TYRE: [f32; 2] = [2.0e5, 2.0e3];
    let size = [0.65, 0.255];
    let mut heap = tray(matter, cell, size, DEEP);
    let mass_before = heap.mass();
    let walls = walls(size);
    heap.advance(SETTLE, &walls, &mut []);
    let top = surface(&heap);
    let start = -0.35;
    let wheel = Solid {
        friction: grip(&matter),
        // Son axe suit Z : elle roule le long de X.
        turn: Quat::from_rotation_y(FRAC_PI_2),
        ..Solid::new(
            Shape::Wheel(RADIUS, 0.1025),
            Vec3::new(start, top + RADIUS, 0.0),
        )
    };
    let mut solids = [wheel];
    let mut log = Log { raw: Vec::new() };
    let mut time = 0.0f32;
    let mut falling = 0.0f32;
    while solids[0].at.x < 0.35 {
        let dt = heap.longest(3.0 * SPEED);
        // Posée doucement : la charge vient en un dixième de seconde, puis la roue part.
        let load = weight * (time / 0.1).min(1.0);
        let speed = SPEED * ((time - 0.1) / 0.1).clamp(0.0, 1.0);
        solids[0].velocity = Vec3::new(speed, falling, 0.0);
        let push = heap.advance(dt, &walls, &mut solids)[0];
        let (force, torque) = (2.0 * push.force, 2.0 * push.torque);
        let wheel = &mut solids[0];
        let gap = wheel.at.y - RADIUS;
        let hard = (-TYRE[0] * gap - TYRE[1] * falling).max(0.0) * f32::from(gap < 0.0);
        falling += dt * (force.y + hard - load) / (weight / GRAVITY);
        wheel.spin.z += dt * torque.z;
        log.raw.push((
            dt,
            Moment {
                time,
                lift: force.y + hard,
                thrust: force.x,
                sink: top + RADIUS - wheel.at.y,
                along: wheel.at.x,
            },
        ));
        watch(&heap, &solids, time);
        time += dt;
    }
    log.finish(&heap, mass_before, &walls)
}
