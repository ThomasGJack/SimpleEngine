//! Banc de physique de référence (phase 150) : des scènes dont le résultat est connu par la
//! formule, simulées par le vrai monde physique du moteur (mêmes ticks, mêmes sous-pas, mêmes
//! réglages), puis comparées.
//!
//! Lancé par les tests et par l'outil MCP `physics_reference`. Chaque [`Measure`] dit la
//! valeur mesurée, la valeur juste, l'écart et la marge permise.

use glam::{Quat, Vec3};
use rapier3d::prelude as rp;
use se_ecs::Transform3d;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::physics3d::{from_v, single};
use crate::{
    BodyKind, Collider3d, ColliderShape3d, Physics3d, Physics3dConfig, PhysicsDriver, RigidBody3d,
    SolverKind,
};

/// Durée d'un tick du moteur (s).
const TICK: f32 = 0.05;
/// Gravité du banc (m/s²).
const G: f32 = 9.81;

/// Scènes du banc.
pub const SCENES: [&str; 7] = [
    "fall",
    "pendulum",
    "bounce",
    "incline",
    "collision",
    "stack",
    "articulated",
];

/// Scène que seul le solveur maison tient : elle ne fait partie de « all » qu'avec lui.
pub const HEAVY_LOAD: &str = "heavy_load";

/// Matières du banc : à tirer de la bibliothèque de matériaux.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ReferenceMatter {
    /// Densité des objets (kg/m³).
    pub density: f32,
    /// Frottement du couple objet / support.
    pub friction: f32,
    /// Rebond du couple balle / sol.
    pub restitution: f32,
}

impl Default for ReferenceMatter {
    fn default() -> Self {
        Self {
            density: 700.0,
            friction: 0.5,
            restitution: 0.8,
        }
    }
}

/// Une grandeur mesurée et comparée.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Measure {
    /// Scène (voir [`SCENES`]).
    pub scene: &'static str,
    /// Grandeur.
    pub quantity: &'static str,
    /// Unité des valeurs.
    pub unit: &'static str,
    /// Valeur mesurée.
    pub measured: f64,
    /// Valeur juste.
    pub expected: f64,
    /// Écart, dans l'unité de `tolerance`.
    pub error: f64,
    /// Écart permis.
    pub tolerance: f64,
    /// Unité de l'écart (`%` ou l'unité de la grandeur).
    pub error_unit: &'static str,
    /// Écart dans la marge.
    pub ok: bool,
}

impl Measure {
    /// Écart relatif, en pour cent.
    fn relative(
        (scene, quantity, unit): (&'static str, &'static str, &'static str),
        measured: f64,
        expected: f64,
        tolerance: f64,
    ) -> Self {
        let error = ((measured - expected) / expected).abs() * 100.0;
        Self {
            scene,
            quantity,
            unit,
            measured,
            expected,
            error,
            tolerance,
            error_unit: "%",
            ok: error <= tolerance,
        }
    }

    /// Écart absolu, dans l'unité de la grandeur.
    fn absolute(
        (scene, quantity, unit): (&'static str, &'static str, &'static str),
        measured: f64,
        expected: f64,
        tolerance: f64,
    ) -> Self {
        let error = (measured - expected).abs();
        Self {
            scene,
            quantity,
            unit,
            measured,
            expected,
            error,
            tolerance,
            error_unit: unit,
            ok: error <= tolerance,
        }
    }
}

/// Lance `scene` (ou tout le banc avec `"all"`) avec les réglages `config` du moteur.
///
/// # Errors
/// Scène inconnue : la liste des scènes.
pub fn run(
    scene: &str,
    matter: &ReferenceMatter,
    config: &Physics3dConfig,
) -> Result<Vec<Measure>, String> {
    let one = |name: &str| match name {
        "fall" => Some(fall(matter, config)),
        "pendulum" => Some(pendulum(matter, config)),
        "bounce" => Some(bounce(matter, config)),
        "incline" => Some(incline(matter, config)),
        "collision" => Some(collision(matter, config)),
        "stack" => Some(stack(matter, config)),
        "articulated" => Some(articulated(matter, config)),
        HEAVY_LOAD => Some(heavy_load(matter, config)),
        _ => None,
    };
    if scene == "all" {
        // Scènes indépendantes : une par cœur.
        let mut scenes = SCENES.to_vec();
        if config.solver == SolverKind::Simple {
            scenes.push(HEAVY_LOAD);
        }
        return Ok(
            se_core::par_map(&scenes, 1, |_, s| one(s).unwrap_or_default())
                .into_iter()
                .flatten()
                .collect(),
        );
    }
    one(scene).ok_or_else(|| {
        format!(
            "scène « {scene} » inconnue ; scènes du banc : all, {}, {HEAVY_LOAD}",
            SCENES.join(", ")
        )
    })
}

/// Monde d'une scène, avancé par le code de production.
struct Bench {
    world: World,
    physics: Physics3d,
    config: Physics3dConfig,
}

impl Bench {
    fn new(config: &Physics3dConfig, gravity: Vec3) -> Self {
        Self {
            world: World::new(),
            physics: Physics3d::default(),
            config: Physics3dConfig { gravity, ..*config },
        }
    }

    fn collider(matter: &ReferenceMatter, shape: ColliderShape3d) -> Collider3d {
        Collider3d {
            density: matter.density,
            friction: matter.friction,
            restitution: 0.0,
            ..Collider3d::new(shape)
        }
    }

    fn body(&mut self, at: Transform3d, body: RigidBody3d, collider: Collider3d) -> Entity {
        self.world.spawn((at, body, collider)).id()
    }

    fn ball(&mut self, at: Vec3, velocity: Vec3, collider: Collider3d) -> Entity {
        let body = RigidBody3d {
            velocity,
            ..RigidBody3d::new(BodyKind::Dynamic)
        };
        self.body(Transform3d::from_xyz(at.x, at.y, at.z), body, collider)
    }

    fn tick(&mut self) {
        self.physics.step(&mut self.world, TICK, self.config);
    }

    /// Avance d'un seul sous-pas, pour observer un mouvement plus court qu'un tick.
    fn substep(&mut self) {
        self.physics
            .step(&mut self.world, 1.0 / self.config.substep_rate, self.config);
    }

    fn position(&self, entity: Entity) -> Vec3 {
        self.world
            .get::<Transform3d>(entity)
            .map_or(Vec3::NAN, |t| t.translation)
    }

    fn velocity(&self, entity: Entity) -> Vec3 {
        self.world
            .get::<RigidBody3d>(entity)
            .map_or(Vec3::NAN, |b| b.velocity)
    }

    fn rapier(&self, entity: Entity) -> Option<&rp::RigidBody> {
        self.physics
            .rapier()
            .bodies
            .get(self.physics.body_of(entity)?)
    }

    fn mass(&self, entity: Entity) -> f32 {
        self.rapier(entity).map_or(f32::NAN, |b| single(b.mass()))
    }
}

fn sphere(radius: f32) -> ColliderShape3d {
    ColliderShape3d::Sphere { radius }
}

fn cube(side: f32) -> ColliderShape3d {
    ColliderShape3d::Box {
        half_extents: Vec3::splat(side * 0.5),
    }
}

fn down() -> Vec3 {
    Vec3::NEG_Y * G
}

/// Chute libre pendant 2 s : h = g t² / 2, et l'énergie ne change pas.
fn fall(matter: &ReferenceMatter, config: &Physics3dConfig) -> Vec<Measure> {
    let mut b = Bench::new(config, down());
    let ball = b.ball(Vec3::ZERO, Vec3::ZERO, Bench::collider(matter, sphere(0.1)));
    let ticks = 40;
    for _ in 0..ticks {
        b.tick();
    }
    let t = f64::from(TICK) * f64::from(ticks);
    let g = f64::from(G);
    let fallen = -f64::from(b.position(ball).y);
    let speed = -f64::from(b.velocity(ball).y);
    vec![
        Measure::relative(("fall", "distance", "m"), fallen, 0.5 * g * t * t, 1.0),
        Measure::relative(("fall", "vitesse", "m/s"), speed, g * t, 1.0),
        Measure::relative(
            ("fall", "énergie cinétique / énergie de chute", ""),
            0.5 * speed * speed / (g * fallen),
            1.0,
            1.0,
        ),
    ]
}

/// Itérations du solveur ajoutées aux corps articulés : l'énergie perdue par une articulation
/// est proportionnelle à la durée du pas interne (13 % en dix battements sans elles, 4 % avec).
/// Seuls les corps articulés les paient.
pub const JOINT_ITERATIONS: usize = 12;

/// Articule deux corps avec la précision du banc.
pub fn join(
    world: &mut rp::PhysicsWorld,
    a: rp::RigidBodyHandle,
    b: rp::RigidBodyHandle,
    joint: impl Into<rp::GenericJoint>,
) -> rp::ImpulseJointHandle {
    for h in [a, b] {
        if let Some(body) = world.bodies.get_mut(h) {
            body.set_additional_solver_iterations(JOINT_ITERATIONS);
        }
    }
    world.impulse_joints.insert(a, b, joint, true)
}

/// Articulations du banc : le pilote les pose au premier sous-pas.
struct Joints {
    links: Vec<(rp::RigidBodyHandle, rp::RigidBodyHandle, rp::GenericJoint)>,
}

impl PhysicsDriver for Joints {
    fn rate(&self) -> f32 {
        0.0
    }

    fn before_substep(&mut self, world: &mut rp::PhysicsWorld, _h: f32) {
        for (a, b, joint) in self.links.drain(..) {
            join(world, a, b, joint);
        }
    }
}

/// Moyenne arithmético-géométrique : période exacte d'un pendule, même à grande amplitude.
fn agm(mut a: f64, mut b: f64) -> f64 {
    for _ in 0..8 {
        (a, b) = ((a + b) * 0.5, (a * b).sqrt());
    }
    a
}

/// Pendule d'un mètre lâché à 40° : période sur dix battements, énergie gardée.
fn pendulum(matter: &ReferenceMatter, config: &Physics3dConfig) -> Vec<Measure> {
    const LENGTH: f32 = 1.0;
    const RADIUS: f32 = 0.05;
    let start = 40f32.to_radians();
    let mut b = Bench::new(config, down());
    let pivot = b.body(
        Transform3d::IDENTITY,
        RigidBody3d::new(BodyKind::Fixed),
        Collider3d {
            sensor: true,
            ..Collider3d::new(sphere(0.01))
        },
    );
    let mut at = Transform3d::from_xyz(LENGTH * start.sin(), -LENGTH * start.cos(), 0.0);
    at.rotation.z = start.to_degrees();
    let bob = b.body(
        at,
        RigidBody3d::new(BodyKind::Dynamic),
        Bench::collider(matter, sphere(RADIUS)),
    );
    b.physics.mirror(&mut b.world);
    let handles = b.physics.body_of(pivot).zip(b.physics.body_of(bob));
    let joint = rp::RevoluteJointBuilder::new(rp::Vector::Z)
        .local_anchor1(rp::Vector::ZERO)
        .local_anchor2(rp::Vector::new(0.0, LENGTH.into(), 0.0))
        .build();
    let links = handles
        .map(|(a, c)| (a, c, joint.into()))
        .into_iter()
        .collect();
    b.physics.set_driver(pivot, Box::new(Joints { links }));

    let height = |p: Vec3| f64::from(p.y + LENGTH);
    let top = height(b.position(bob));
    // Boule de rayon r au bout du fil : I = m L² + 2/5 m r².
    let inertia = 1.0 + 0.4 * f64::from(RADIUS / LENGTH).powi(2);
    let small = std::f64::consts::TAU * (f64::from(LENGTH) * inertia / f64::from(G)).sqrt();
    let period = small / agm(1.0, f64::from(start * 0.5).cos());
    let mut crossings = Vec::new();
    let mut before = b.position(bob);
    let mut stretch = 0.0f64;
    let mut tick = 0u32;
    while crossings.len() < 21 && tick < 1000 {
        b.tick();
        tick += 1;
        let now = b.position(bob);
        stretch = stretch.max(f64::from((now.length() - LENGTH).abs()));
        if before.x.signum() != now.x.signum() {
            let part = f64::from(before.x / (before.x - now.x));
            crossings.push((f64::from(tick - 1) + part) * f64::from(TICK));
        }
        before = now;
    }
    let measured = match (crossings.first(), crossings.last()) {
        (Some(first), Some(last)) if crossings.len() == 21 => (last - first) / 10.0,
        _ => f64::NAN,
    };
    let v = f64::from(b.velocity(bob).length());
    let energy = f64::from(G) * height(before) + 0.5 * v * v * inertia;
    vec![
        Measure::relative(("pendulum", "période", "s"), measured, period, 1.0),
        Measure::relative(
            ("pendulum", "énergie après dix battements", "J/kg"),
            energy,
            f64::from(G) * top,
            5.0,
        ),
        Measure::absolute(("pendulum", "allongement du fil", "m"), stretch, 0.0, 0.005),
    ]
}

/// Balle lâchée d'un mètre : elle remonte à e² × h, puis e⁴ × h.
fn bounce(matter: &ReferenceMatter, config: &Physics3dConfig) -> Vec<Measure> {
    const RADIUS: f32 = 0.1;
    const DROP: f32 = 1.0;
    let mut b = Bench::new(config, down());
    let ground = Collider3d {
        restitution: matter.restitution,
        ..Bench::collider(
            matter,
            ColliderShape3d::Box {
                half_extents: Vec3::new(10.0, 0.5, 10.0),
            },
        )
    };
    b.body(
        Transform3d::from_xyz(0.0, -0.5, 0.0),
        RigidBody3d::new(BodyKind::Fixed),
        ground,
    );
    let ball = b.ball(
        Vec3::Y * (DROP + RADIUS),
        Vec3::ZERO,
        Collider3d {
            restitution: matter.restitution,
            ..Bench::collider(matter, sphere(RADIUS))
        },
    );
    // Sommet de chaque vol : parabole par les trois positions qui l'encadrent.
    let mut tops = Vec::new();
    let mut heights = [f64::from(DROP); 2];
    let mut rising = false;
    for _ in 0..600 {
        b.substep();
        let y = f64::from(b.position(ball).y - RADIUS);
        let [y0, y1] = heights;
        if rising && y < y1 {
            let curve = y0 - 2.0 * y1 + y;
            tops.push(y1 - (y - y0).powi(2) / (8.0 * curve));
        }
        rising = y > y1;
        heights = [y1, y];
        if tops.len() == 2 {
            break;
        }
    }
    let e2 = f64::from(matter.restitution).powi(2);
    let drop = f64::from(DROP);
    let measure = |i: usize, name, expected: f64| {
        // Un vol plus bas que 5 mm dure trois sous-pas au plus : la balle doit seulement
        // rester au sol.
        let top = tops.get(i).copied().unwrap_or(0.0);
        if expected < 0.005 {
            Measure::absolute(("bounce", name, "m"), top, expected, 0.005)
        } else {
            Measure::relative(("bounce", name, "m"), top, expected, 1.0)
        }
    };
    vec![
        measure(0, "premier rebond", e2 * drop),
        measure(1, "deuxième rebond", e2 * e2 * drop),
    ]
}

/// Une caisse plate (elle glisse au lieu de basculer) posée sur une pente, après une
/// demi-seconde pour se poser. Rend le chemin et la vitesse gagnés en deux secondes.
fn slide_down(matter: &ReferenceMatter, config: &Physics3dConfig, degrees: f32) -> (f32, f32) {
    let mut b = Bench::new(config, down());
    let turn = Quat::from_rotation_z(degrees.to_radians());
    let mut slope = Transform3d::IDENTITY;
    slope.rotation.z = degrees;
    b.body(
        slope,
        RigidBody3d::new(BodyKind::Fixed),
        Bench::collider(
            matter,
            ColliderShape3d::Box {
                half_extents: Vec3::new(60.0, 0.5, 5.0),
            },
        ),
    );
    let half_extents = Vec3::new(0.25, 0.1, 0.25);
    let start = turn * Vec3::new(0.0, 0.5 + half_extents.y, 0.0);
    let mut at = Transform3d::from_xyz(start.x, start.y, start.z);
    at.rotation.z = degrees;
    let crate_ = b.body(
        at,
        RigidBody3d::new(BodyKind::Dynamic),
        Bench::collider(matter, ColliderShape3d::Box { half_extents }),
    );
    for _ in 0..10 {
        b.tick();
    }
    let (from, speed) = (b.position(crate_), b.velocity(crate_).length());
    for _ in 0..40 {
        b.tick();
    }
    (
        b.position(crate_).distance(from),
        b.velocity(crate_).length() - speed,
    )
}

/// Plan incliné : la caisse part à l'angle dont la tangente est le frottement ; en
/// glissant, elle accélère de g (sin a − µ cos a).
fn incline(matter: &ReferenceMatter, config: &Physics3dConfig) -> Vec<Measure> {
    let expected = f64::from(matter.friction).atan().to_degrees();
    let (mut low, mut high) = (0.0f32, 80.0f32);
    for _ in 0..11 {
        let middle = (low + high) * 0.5;
        // Un dixième de degré de trop fait déjà glisser de 3 cm ; une caisse qui tient ne
        // bouge pas.
        if slide_down(matter, config, middle).0 > 0.01 {
            high = middle;
        } else {
            low = middle;
        }
    }
    // Dix degrés plus haut, l'accélération donne le frottement en glissant.
    let steep = (expected as f32 + 10.0).to_radians();
    let gained = slide_down(matter, config, steep.to_degrees()).1;
    let friction = (G * steep.sin() - gained / 2.0) / (G * steep.cos());
    vec![
        Measure::absolute(
            ("incline", "angle de glissement", "°"),
            f64::from(low + high) * 0.5,
            expected,
            1.0,
        ),
        Measure::relative(
            ("incline", "frottement en glissant", ""),
            f64::from(friction),
            f64::from(matter.friction),
            1.0,
        ),
    ]
}

/// Choc de face entre deux boules de masses différentes, sans frottement ni gravité.
fn collision(matter: &ReferenceMatter, config: &Physics3dConfig) -> Vec<Measure> {
    let mut b = Bench::new(config, Vec3::ZERO);
    let collider = |radius| Collider3d {
        friction: 0.0,
        restitution: matter.restitution,
        ..Bench::collider(matter, sphere(radius))
    };
    let v = 5.0f32;
    let one = b.ball(Vec3::new(-2.0, 0.0, 0.0), Vec3::X * v, collider(0.3));
    let two = b.ball(Vec3::new(1.0, 0.0, 0.0), Vec3::ZERO, collider(0.4));
    for _ in 0..30 {
        b.tick();
    }
    let (m1, m2) = (f64::from(b.mass(one)), f64::from(b.mass(two)));
    let (v1, v2) = (f64::from(b.velocity(one).x), f64::from(b.velocity(two).x));
    let v = f64::from(v);
    let e = f64::from(matter.restitution);
    let p0 = m1 * v;
    let after = |other: f64, sign: f64| (p0 + sign * other * e * v) / (m1 + m2);
    let (want1, want2) = (after(m2, -1.0), after(m1, 1.0));
    let kinetic = |a: f64, b: f64| 0.5 * (m1 * a * a + m2 * b * b);
    vec![
        Measure::relative(
            ("collision", "quantité de mouvement", "kg·m/s"),
            m1 * v1 + m2 * v2,
            p0,
            0.1,
        ),
        Measure::absolute(
            ("collision", "vitesse de la première boule", "m/s"),
            v1,
            want1,
            0.05,
        ),
        Measure::relative(
            ("collision", "vitesse de la seconde boule", "m/s"),
            v2,
            want2,
            1.0,
        ),
        Measure::relative(
            ("collision", "énergie après le choc", "J"),
            kinetic(v1, v2),
            kinetic(want1, want2),
            2.0,
        ),
    ]
}

/// Un bloc d'une tonne posé sur cinq caisses d'un kilo : rien ne bouge ni ne s'enfonce.
fn heavy_load(matter: &ReferenceMatter, config: &Physics3dConfig) -> Vec<Measure> {
    const SIDE: f32 = 0.5;
    const LIGHT: usize = 5;
    let config = Physics3dConfig {
        sleep: false,
        ..*config
    };
    let mut b = Bench::new(&config, down());
    b.body(
        Transform3d::from_xyz(0.0, -0.5, 0.0),
        RigidBody3d::new(BodyKind::Fixed),
        Bench::collider(
            matter,
            ColliderShape3d::Box {
                half_extents: Vec3::new(10.0, 0.5, 10.0),
            },
        ),
    );
    let weighing = |side: f32, mass: f32| Collider3d {
        density: mass / side.powi(3),
        ..Bench::collider(matter, cube(side))
    };
    let mut stack: Vec<Entity> = (0..LIGHT)
        .map(|i| {
            let at = Vec3::Y * SIDE * (i as f32 + 0.5);
            b.ball(at, Vec3::ZERO, weighing(SIDE, 1.0))
        })
        .collect();
    let top = Vec3::Y * (SIDE * LIGHT as f32 + 0.5);
    stack.push(b.ball(top, Vec3::ZERO, weighing(1.0, 1000.0)));
    let start: Vec<Vec3> = stack.iter().map(|e| b.position(*e)).collect();
    let (mut moved, mut sunk) = (0.0f32, 0.0f32);
    for _ in 0..1200 {
        b.tick();
        let mut below = 0.0;
        for (i, (e, at)) in stack.iter().zip(&start).enumerate() {
            let now = b.position(*e);
            moved = moved.max(now.distance(*at));
            let half = if i < LIGHT { SIDE * 0.5 } else { 0.5 };
            sunk = sunk.max(below + half - now.y);
            below = now.y + half;
        }
    }
    vec![
        Measure::absolute(
            (HEAVY_LOAD, "déplacement en 60 s", "m"),
            f64::from(moved),
            0.0,
            0.005,
        ),
        Measure::absolute(
            (HEAVY_LOAD, "pénétration", "m"),
            f64::from(sunk),
            0.0,
            0.005,
        ),
    ]
}

/// Dix caisses de 50 cm empilées, 60 s : déplacement, tremblement et pénétration. Les corps
/// n'ont pas le droit de s'endormir : la pile tient par le solveur seul.
fn stack(matter: &ReferenceMatter, config: &Physics3dConfig) -> Vec<Measure> {
    const SIDE: f32 = 0.5;
    let config = Physics3dConfig {
        sleep: false,
        ..*config
    };
    let mut b = Bench::new(&config, down());
    b.body(
        Transform3d::from_xyz(0.0, -0.5, 0.0),
        RigidBody3d::new(BodyKind::Fixed),
        Bench::collider(
            matter,
            ColliderShape3d::Box {
                half_extents: Vec3::new(10.0, 0.5, 10.0),
            },
        ),
    );
    let crates: Vec<Entity> = (0..10)
        .map(|i| {
            b.ball(
                Vec3::Y * SIDE * (i as f32 + 0.5),
                Vec3::ZERO,
                Bench::collider(matter, cube(SIDE)),
            )
        })
        .collect();
    // Une pile de dix se balance un peu en se posant : elle a huit secondes pour s'arrêter, puis
    // tout doit rester en place.
    for _ in 0..160 {
        b.tick();
    }
    let rest: Vec<Vec3> = crates.iter().map(|e| b.position(*e)).collect();
    let (mut moved, mut shake) = (0.0f32, 0.0f32);
    for _ in 0..1040 {
        b.tick();
        for (e, at) in crates.iter().zip(&rest) {
            moved = moved.max(b.position(*e).distance(*at));
            shake = shake.max(b.velocity(*e).length());
        }
    }
    let mut below = 0.0;
    let mut sunk = 0.0f32;
    for e in &crates {
        let y = b.position(*e).y;
        sunk = sunk.max(below + SIDE * 0.5 - y);
        below = y + SIDE * 0.5;
    }
    vec![
        Measure::absolute(
            ("stack", "déplacement en 52 s", "m"),
            f64::from(moved),
            0.0,
            0.001,
        ),
        Measure::absolute(
            ("stack", "tremblement", "m/s"),
            f64::from(shake),
            0.0,
            0.005,
        ),
        Measure::absolute(
            ("stack", "pénétration au repos", "m"),
            f64::from(sunk.max(0.0)),
            0.0,
            0.005,
        ),
    ]
}

/// Chaîne de quatre barres lancée en tournoyant, sans gravité : le centre de masse va tout
/// droit, la quantité de mouvement, le moment cinétique et l'énergie ne changent pas.
fn articulated(matter: &ReferenceMatter, config: &Physics3dConfig) -> Vec<Measure> {
    const HALF: f32 = 0.2;
    const COUNT: usize = 4;
    let mut b = Bench::new(config, Vec3::ZERO);
    let half_extents = Vec3::new(HALF, 0.04, 0.04);
    let spin = Vec3::new(0.0, 0.0, 3.0);
    let drift = Vec3::new(1.0, 0.5, 0.0);
    let bars: Vec<Entity> = (0..COUNT)
        .map(|i| {
            let x = (i as f32 - (COUNT as f32 - 1.0) * 0.5) * 2.0 * HALF;
            // Lancée comme un bloc rigide, sauf la dernière barre qui plie la chaîne.
            let at = Vec3::X * x;
            let body = RigidBody3d {
                velocity: drift + spin.cross(at),
                angular_velocity: spin + Vec3::Y * if i + 1 == COUNT { 2.0 } else { 0.0 },
                ..RigidBody3d::new(BodyKind::Dynamic)
            };
            let shape = ColliderShape3d::Box { half_extents };
            let mut collider = Bench::collider(matter, shape);
            collider.sensor = true;
            b.body(Transform3d::from_xyz(x, 0.0, 0.0), body, collider)
        })
        .collect();
    b.physics.mirror(&mut b.world);
    let handles: Vec<_> = bars.iter().filter_map(|e| b.physics.body_of(*e)).collect();
    let joint = rp::SphericalJointBuilder::new()
        .local_anchor1(rp::Vector::new(HALF.into(), 0.0, 0.0))
        .local_anchor2(rp::Vector::new((-HALF).into(), 0.0, 0.0))
        .build();
    let links = handles
        .windows(2)
        .map(|w| (w[0], w[1], joint.into()))
        .collect();
    if let Some(first) = bars.first() {
        b.physics.set_driver(*first, Box::new(Joints { links }));
    }
    // Le premier tick accorde les vitesses aux articulations ; on mesure à partir de là.
    b.tick();
    let before = Motion::of(&b, &bars);
    let mut gap = 0.0f32;
    for _ in 0..100 {
        b.tick();
        for w in bars.windows(2) {
            if let (Some(p), Some(q)) = (b.rapier(w[0]), b.rapier(w[1])) {
                let end = p.position() * rp::Vector::new(HALF.into(), 0.0, 0.0);
                let start = q.position() * rp::Vector::new((-HALF).into(), 0.0, 0.0);
                gap = gap.max(single((end - start).length()));
            }
        }
    }
    let after = Motion::of(&b, &bars);
    let elapsed = 100.0 * TICK;
    let path = after.center - before.center;
    let straight = before.momentum / before.mass * elapsed;
    vec![
        Measure::relative(
            ("articulated", "quantité de mouvement", "kg·m/s"),
            f64::from(after.momentum.length()),
            f64::from(before.momentum.length()),
            0.1,
        ),
        Measure::absolute(
            (
                "articulated",
                "écart du centre de masse à la ligne droite",
                "m",
            ),
            f64::from(path.distance(straight)),
            0.0,
            0.01,
        ),
        Measure::relative(
            ("articulated", "moment cinétique après 5 s", "kg·m²/s"),
            f64::from(after.angular.length()),
            f64::from(before.angular.length()),
            1.0,
        ),
        Measure::relative(
            ("articulated", "énergie après 5 s", "J"),
            f64::from(after.energy),
            f64::from(before.energy),
            5.0,
        ),
        Measure::absolute(
            ("articulated", "jeu des articulations", "m"),
            f64::from(gap),
            0.0,
            0.005,
        ),
    ]
}

/// Mouvement d'ensemble d'un groupe de corps.
struct Motion {
    mass: f32,
    center: Vec3,
    momentum: Vec3,
    /// Autour du centre de masse.
    angular: Vec3,
    energy: f32,
}

impl Motion {
    fn of(bench: &Bench, bodies: &[Entity]) -> Self {
        let rows: Vec<_> = bodies
            .iter()
            .filter_map(|e| bench.rapier(*e))
            .map(|rb| {
                let v = from_v;
                let p = rb.mass_properties();
                let axes = *rb.rotation() * p.local_mprops.principal_inertia_local_frame;
                let w = v(rb.angvel());
                let local = axes.inverse() * rb.angvel();
                let spin = axes * (local * p.local_mprops.principal_inertia());
                (
                    single(rb.mass()),
                    v(rb.center_of_mass()),
                    v(rb.linvel()),
                    v(spin),
                    w,
                )
            })
            .collect();
        let mass: f32 = rows.iter().map(|r| r.0).sum();
        let center = rows.iter().map(|r| r.1 * r.0).sum::<Vec3>() / mass;
        let momentum = rows.iter().map(|r| r.2 * r.0).sum::<Vec3>();
        let angular = rows
            .iter()
            .map(|r| (r.1 - center).cross(r.2 * r.0) + r.3)
            .sum();
        let energy = rows
            .iter()
            .map(|r| 0.5 * (r.0 * r.2.length_squared() + r.4.dot(r.3)))
            .sum();
        Self {
            mass,
            center,
            momentum,
            angular,
            energy,
        }
    }
}
