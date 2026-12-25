//! Les dix scènes. Le banc, l'éditeur et les tests posent exactement les mêmes objets.
//!
//! Chaque scène est cadrée comme sa vidéo de référence : la caméra regarde vers −Z, de loin et
//! avec un champ étroit, pour que rien ne soit déformé par la perspective. [`View`] passe des
//! pixels de la vidéo (1920 × 1080) aux mètres.

use std::sync::LazyLock;

use glam::Vec3;
use se_ecs::bevy_ecs::entity::Entity;
use se_ecs::bevy_ecs::world::World;
use se_ecs::{
    Camera3d, DirectionalLight, LocalTransform, Model3d, Name, Parent, PhysicsTrial, Transform3d,
    Water, WaterKind, ensure_id,
};
use se_physics::{BodyKind, Collider3d, ColliderShape3d, ImposedDrag, RigidBody3d};

use crate::csv::{at, attitude};
use crate::find;

/// Gravité du moteur (m/s²).
const G: f32 = 9.81;
/// Masse volumique de l'air des essais (kg/m³).
const AIR: f32 = 1.225;
/// Champ vertical des caméras (°) : presque sans perspective.
const FOV: f32 = 8.0;

/// Distance du fond derrière les objets (m).
const BEHIND: f32 = 6.0;

const RED: [f32; 3] = [0.55, 0.02, 0.09];
const YELLOW: [f32; 3] = [0.75, 0.45, 0.03];
const DARK: [f32; 3] = [0.02, 0.02, 0.04];
const STEEL: [f32; 3] = [0.16, 0.18, 0.22];
const WHITE: [f32; 3] = [0.8, 0.8, 0.8];
const WOOD: [f32; 3] = [0.5, 0.27, 0.09];
const ORANGE: [f32; 3] = [0.6, 0.16, 0.03];
const GREEN: [f32; 3] = [0.03, 0.15, 0.07];
const BLUE: [f32; 3] = [0.06, 0.26, 0.6];
const GROUND: [f32; 3] = [0.16, 0.17, 0.18];
const BACKDROP: [f32; 3] = [0.93, 0.97, 1.0];
const DAYLIGHT: [f32; 3] = [0.5, 0.78, 1.0];
const NAVY: [f32; 3] = [0.03, 0.12, 0.42];

/// Un objet suivi par l'essai.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tracked {
    /// Nom, celui du CSV.
    pub name: &'static str,
    /// Entité.
    pub entity: Entity,
}

/// Cadrage d'une vidéo : pixels par mètre, et ligne de l'image où se trouve la hauteur 0.
struct View {
    scale: f32,
    zero: f32,
}

impl View {
    /// Hauteur du milieu de l'image (m).
    fn center(&self) -> f32 {
        (self.zero - 540.0) / self.scale
    }

    /// Abscisse (m) d'une colonne de l'image ; 0 au milieu.
    fn x(&self, pixel: f32) -> f32 {
        (pixel - 960.0) / self.scale
    }

    /// Distance de la caméra (m).
    fn distance(&self) -> f32 {
        540.0 / self.scale / (0.5 * FOV).to_radians().tan()
    }

    fn camera(&self, place: Vec3) -> (Transform3d, Camera3d) {
        let distance = self.distance();
        let camera = Camera3d {
            fov: FOV,
            near: 0.2 * distance,
            far: 4.0 * distance + 3000.0,
            target: None,
        };
        (placed(place + Vec3::Z * distance), camera)
    }
}

/// Cadrage de l'essai « 09 » : la caméra ne monte avec l'avion qu'au-dessus de 4 m.
const RUNWAY: View = View {
    scale: 46.0,
    zero: 900.0,
};
/// Cadrage de l'essai « 10 ».
const SKY: View = View {
    scale: 19.8,
    zero: 690.0,
};

/// Place de la caméra par rapport au centre de l'avion, et hauteur sous laquelle elle ne
/// descend pas.
pub(crate) fn film(trial: &str) -> (Vec3, f32) {
    if trial == "09" {
        let low = RUNWAY.center();
        (Vec3::new(2.8, low - 5.0, RUNWAY.distance()), low)
    } else {
        (Vec3::new(1.5, SKY.center(), SKY.distance()), f32::MIN)
    }
}

/// Assiette imposée à l'avion (°) à l'instant `t`.
pub(crate) fn pitch(trial: &str, t: f32) -> f32 {
    static TAKE_OFF: LazyLock<Vec<f64>> = LazyLock::new(|| attitude(true));
    static STALL: LazyLock<Vec<f64>> = LazyLock::new(|| attitude(false));
    let series = if trial == "09" { &*TAKE_OFF } else { &*STALL };
    at(series, f64::from(t)) as f32
}

fn placed(at: Vec3) -> Transform3d {
    Transform3d::from_xyz(at.x, at.y, at.z)
}

/// Sphère.
fn ball(radius: f32) -> ColliderShape3d {
    ColliderShape3d::Sphere { radius }
}

fn block(size: Vec3) -> ColliderShape3d {
    ColliderShape3d::Box {
        half_extents: 0.5 * size,
    }
}

/// Volume (m³) d'une forme simple.
fn volume(shape: &ColliderShape3d) -> f32 {
    use std::f32::consts::PI;
    match shape {
        ColliderShape3d::Box { half_extents } => 8.0 * half_extents.element_product(),
        ColliderShape3d::Sphere { radius } => 4.0 / 3.0 * PI * radius.powi(3),
        ColliderShape3d::Capsule {
            half_height,
            radius,
        } => PI * radius * radius * (2.0 * half_height + 4.0 / 3.0 * radius),
        ColliderShape3d::Cylinder {
            half_height,
            radius,
        } => 2.0 * PI * radius * radius * half_height,
        _ => 1.0,
    }
}

/// Objet qui bouge, décrit par sa masse.
struct Body {
    name: &'static str,
    shape: ColliderShape3d,
    mass: f32,
    color: [f32; 3],
    place: Transform3d,
    body: RigidBody3d,
    friction: f32,
    restitution: f32,
    drag: ImposedDrag,
}

impl Body {
    fn new(
        name: &'static str,
        shape: ColliderShape3d,
        mass: f32,
        color: [f32; 3],
        place: Vec3,
    ) -> Self {
        Self {
            name,
            shape,
            mass,
            color,
            place: placed(place),
            body: RigidBody3d::new(BodyKind::Dynamic),
            friction: 0.5,
            restitution: 0.0,
            // Air ignoré, sauf si l'essai en veut.
            drag: ImposedDrag::new(0.0),
        }
    }

    fn friction(mut self, friction: f32) -> Self {
        self.friction = friction;
        self
    }

    fn restitution(mut self, restitution: f32) -> Self {
        self.restitution = restitution;
        self
    }

    fn speed(mut self, velocity: Vec3) -> Self {
        self.body.velocity = velocity;
        self
    }

    /// Freiné par l'air de l'essai.
    fn air(mut self, coefficient: f32) -> Self {
        self.drag = ImposedDrag {
            coefficient,
            air_density: Some(AIR),
            wave_damping: None,
        };
        self
    }

    fn upright(mut self) -> Self {
        self.body.lock_rotation = true;
        self
    }
}

/// Scène en cours de pose.
struct Stage<'w> {
    world: &'w mut World,
    tracked: Vec<Tracked>,
}

fn paint(model: &str, color: [f32; 3]) -> Model3d {
    let mut model = Model3d::new(model);
    model.tint = [color[0], color[1], color[2], 1.0];
    model
}

impl Stage<'_> {
    /// Caméra et lumière.
    fn frame(&mut self, view: &View) {
        let camera = view.camera(Vec3::Y * view.center());
        self.world.spawn((Name::new("Caméra"), camera));
        self.sun();
    }

    fn sun(&mut self) {
        let light = DirectionalLight {
            direction: Vec3::new(-0.45, -0.75, -0.9),
            ambient: [0.2; 3],
            intensity: 2.4,
            ..DirectionalLight::default()
        };
        // Pas d'`Environment` : ni vent, ni brume devant une caméra placée à 80 m.
        self.world.spawn((Name::new("Soleil"), light));
    }

    /// Mur clair derrière la scène, comme le fond des vidéos.
    fn backdrop(&mut self, view: &View) {
        let size = Vec3::new(2400.0 / view.scale, 1400.0 / view.scale, 0.1);
        let place = Vec3::new(0.0, view.center(), -BEHIND);
        self.shown("Fond", "@cube", BACKDROP, place, size);
    }

    /// Objet sans collision.
    fn shown(&mut self, name: &str, model: &str, color: [f32; 3], place: Vec3, size: Vec3) {
        let mut at = placed(place);
        at.scale = size;
        self.world.spawn((Name::new(name), at, paint(model, color)));
    }

    /// Visuel d'un objet déjà posé, `size` fois une forme de 1 m.
    fn dress(&mut self, entity: Entity, model: Model3d, size: Vec3, turn: Vec3) {
        self.dress_at(entity, model, Vec3::ZERO, size, turn);
    }

    /// Comme [`Self::dress`], à la place `offset` dans le repère de l'objet.
    fn dress_at(&mut self, entity: Entity, model: Model3d, offset: Vec3, size: Vec3, turn: Vec3) {
        let Some(id) = ensure_id(self.world, entity) else {
            return;
        };
        let place = self.world.get::<Transform3d>(entity).copied();
        let mut local = placed(offset);
        local.scale = size;
        local.rotation = turn;
        let parent = Parent {
            id,
            local: Some(LocalTransform::D3(local)),
        };
        // Placé comme son parent en attendant le premier tick.
        let mut at = place.unwrap_or(local);
        at.translation += offset;
        at.scale = size;
        self.world.spawn((Name::new("Visuel"), at, model, parent));
    }

    /// Bloc immobile.
    fn solid(&mut self, name: &str, place: Transform3d, size: Vec3, surface: Collider3d) -> Entity {
        let body = RigidBody3d::new(BodyKind::Fixed);
        let collider = Collider3d {
            shape: block(size),
            ..surface
        };
        let entity = self
            .world
            .spawn((Name::new(name), place, body, collider))
            .id();
        self.dress(entity, paint("@cube", GROUND), size, Vec3::ZERO);
        entity
    }

    /// Sol plat, dessus à la hauteur `top`.
    fn ground(&mut self, top: f32, width: f32, surface: Collider3d) {
        let size = Vec3::new(width, 2.0, 6.0);
        let place = placed(Vec3::Y * (top - 1.0));
        self.solid("Sol", place, size, surface);
    }

    fn add(&mut self, spec: Body) -> Entity {
        self.add_scaled(spec, 1.0)
    }

    /// Pose un objet, dessiné `drawn` fois plus gros qu'il n'est.
    fn add_scaled(&mut self, spec: Body, drawn: f32) -> Entity {
        let collider = Collider3d {
            density: spec.mass / volume(&spec.shape),
            friction: spec.friction,
            restitution: spec.restitution,
            ..Collider3d::new(spec.shape.clone())
        };
        let parts = (
            Name::new(spec.name),
            spec.place,
            spec.body,
            collider,
            spec.drag,
        );
        let entity = self.world.spawn(parts).id();
        let (model, size) = match &spec.shape {
            ColliderShape3d::Sphere { radius } => ("@sphere", Vec3::splat(2.0 * radius)),
            ColliderShape3d::Cylinder {
                half_height,
                radius,
            } => (
                "@cylindre",
                Vec3::new(2.0 * radius, 2.0 * half_height, 2.0 * radius),
            ),
            ColliderShape3d::Box { half_extents } => ("@cube", 2.0 * *half_extents),
            _ => ("", Vec3::ONE),
        };
        if !model.is_empty() && drawn > 0.0 {
            self.dress(entity, paint(model, spec.color), size * drawn, Vec3::ZERO);
            self.marks(entity, &spec, size * drawn);
        }
        self.tracked.push(Tracked {
            name: spec.name,
            entity,
        });
        entity
    }

    /// Coutures d'une balle, panneau d'une caisse : on voit l'objet tourner.
    fn marks(&mut self, entity: Entity, spec: &Body, size: Vec3) {
        match spec.shape {
            ColliderShape3d::Sphere { .. } => {
                let dark = spec.color.map(|c| 0.35 * c);
                let seam = Vec3::new(1.012, 0.03, 1.012) * size;
                for turn in [Vec3::ZERO, Vec3::Z * 90.0] {
                    self.dress(entity, paint("@cylindre", dark), seam, turn);
                }
            }
            ColliderShape3d::Box { .. } if size.y > 0.1 => {
                let light = spec.color.map(|c| (1.2 * c).min(1.0));
                let panel = Vec3::new(0.8, 0.8, 1.01) * size;
                self.dress(entity, paint("@cube", light), panel, Vec3::ZERO);
            }
            _ => {}
        }
    }

    /// Fait mener un objet par l'essai.
    fn driven(&mut self, entity: Entity, trial: &str) {
        self.world
            .entity_mut(entity)
            .insert(PhysicsTrial::new(trial));
    }
}

/// Surface immobile de frottement et de rebond donnés.
fn surface(friction: f32, restitution: f32) -> Collider3d {
    Collider3d {
        friction,
        restitution,
        ..Collider3d::new(ball(1.0))
    }
}

/// Pose la scène d'un essai dans un monde vide ; renvoie ses objets suivis.
///
/// # Errors
/// Essai inconnu : la liste des essais.
pub fn spawn(world: &mut World, trial: &str) -> Result<Vec<Tracked>, String> {
    let id = find(trial)?.id;
    let mut stage = Stage {
        world,
        tracked: Vec::new(),
    };
    match id {
        "01" => fall(&mut stage),
        "02" => bounce(&mut stage),
        "03" => jump(&mut stage),
        "04" => push(&mut stage),
        "05" => slope(&mut stage),
        "06" => throw(&mut stage),
        "07" => wall(&mut stage),
        "08" => float(&mut stage),
        _ => fly(&mut stage, id),
    }
    Ok(stage.tracked)
}

/// Hauteur de chute de l'essai « 01 » (m).
pub(crate) const FALL: f32 = 6.0;

fn fall(stage: &mut Stage) {
    let view = View {
        scale: 121.0,
        zero: 985.0,
    };
    stage.frame(&view);
    stage.backdrop(&view);
    stage.ground(0.0, 20.0, surface(0.5, 0.0));
    let sheet = Vec3::new(0.297, 0.004, 0.21);
    let columns = [302.0, 559.0, 813.0, 1169.0, 1423.0, 1677.0];
    let names = [
        "vide,Bowling",
        "vide,Ballon plage",
        "vide,Feuille A4",
        "air,Bowling",
        "air,Ballon plage",
        "air,Feuille A4",
    ];
    for (i, (name, pixel)) in names.into_iter().zip(columns).enumerate() {
        let x = view.x(pixel);
        let (shape, mass, color, half, drag) = match i % 3 {
            0 => (ball(0.108), 6.0, DARK, 0.108, 0.47),
            1 => (ball(0.2), 0.1, YELLOW, 0.2, 0.47),
            _ => (block(sheet), 0.005, WHITE, 0.002, 1.2),
        };
        let place = Vec3::new(x, FALL + half, 0.0);
        let mut body = Body::new(name, shape, mass, color, place);
        if i >= 3 {
            body = body.air(drag);
        }
        if i % 3 == 2 {
            // La feuille tombe à plat : son balancement est un effet à part.
            body = body.upright();
        }
        stage.add(body);
    }
}

/// Hauteur de lâcher de l'essai « 02 » (m).
pub(crate) const DROP: f32 = 2.5;
/// Balles de l'essai « 02 » : nom, rebond, rayon (m).
pub(crate) const BALLS: [(&str, f32, f32); 4] = [
    ("Super balle", 0.88, 0.05),
    ("Basket", 0.78, 0.12),
    ("Pétanque", 0.35, 0.037),
    ("Médecine-ball", 0.15, 0.14),
];

fn bounce(stage: &mut Stage) {
    let view = View {
        scale: 289.0,
        zero: 975.0,
    };
    stage.frame(&view);
    stage.backdrop(&view);
    let looks = [
        (0.05, RED, 370.0),
        (0.62, ORANGE, 769.0),
        (0.7, STEEL, 1169.0),
        (3.0, GREEN, 1569.0),
    ];
    for ((name, e, radius), (mass, color, pixel)) in BALLS.into_iter().zip(looks) {
        let x = view.x(pixel);
        // Une dalle par balle : le rebond est celui du couple balle et sol.
        let place = Transform3d::from_xyz(x, -1.0, 0.0);
        let size = Vec3::new(1.384, 2.0, 6.0);
        stage.solid("Dalle", place, size, surface(0.5, e));
        let start = Vec3::new(x, DROP + radius, 0.0);
        let body = Body::new(name, ball(radius), mass, color, start).restitution(e);
        stage.add(body);
    }
}

/// Mondes de l'essai « 03 » : nom et gravité (m/s²).
pub(crate) const WORLDS: [(&str, f32); 4] = [
    ("Lune", 1.62),
    ("Mars", 3.72),
    ("Terre", 9.81),
    ("Jupiter", 24.79),
];
/// Demi-taille des sauteurs (m).
pub(crate) const JUMPER: f32 = 0.9;

fn jump(stage: &mut Stage) {
    let view = View {
        scale: 165.0,
        zero: 975.0,
    };
    stage.frame(&view);
    stage.backdrop(&view);
    stage.ground(0.0, 14.0, surface(0.5, 0.0));
    let looks = [
        (370.0, [0.35, 0.36, 0.4]),
        (769.0, [0.55, 0.17, 0.08]),
        (1169.0, BLUE),
        (1569.0, [0.6, 0.42, 0.2]),
    ];
    let radius = 0.27;
    for ((name, gravity), (pixel, color)) in WORLDS.into_iter().zip(looks) {
        let shape = ColliderShape3d::Capsule {
            half_height: JUMPER - radius,
            radius,
        };
        let place = Vec3::new(view.x(pixel), JUMPER, 0.0);
        let mut body = Body::new(name, shape, 75.0, color, place)
            .speed(3.0 * Vec3::Y)
            .upright();
        body.body.gravity_scale = gravity / G;
        let entity = stage.add(body);
        // Capsule : un cylindre et deux sphères.
        let tube = Vec3::new(2.0 * radius, 2.0 * (JUMPER - radius), 2.0 * radius);
        stage.dress(entity, paint("@cylindre", color), tube, Vec3::ZERO);
        for end in [-1.0, 1.0] {
            let at = Vec3::Y * end * (JUMPER - radius);
            let round = Vec3::splat(2.0 * radius);
            stage.dress_at(entity, paint("@sphere", color), at, round, Vec3::ZERO);
        }
        let visor = Vec3::new(0.12, JUMPER - radius, 0.0);
        let size = Vec3::new(0.32, 0.13, 0.53);
        stage.dress_at(entity, paint("@cube", DARK), visor, size, Vec3::ZERO);
    }
}

/// Caisses de l'essai « 04 » : nom et masse (kg).
pub(crate) const CRATES: [(&str, f32); 3] = [("Carton", 20.0), ("Bois", 40.0), ("Acier", 200.0)];
/// Abscisse de départ des caisses (m).
pub(crate) const CRATE_X: f32 = -3.82;

fn push(stage: &mut Stage) {
    let view = View {
        scale: 165.0,
        zero: 964.0,
    };
    stage.frame(&view);
    stage.backdrop(&view);
    let grip = Collider3d {
        sliding_friction: Some(0.3),
        ..surface(0.4, 0.0)
    };
    let looks = [(WOOD, 3.452), (WOOD, 1.726), (STEEL, 0.0)];
    for ((name, mass), (color, top)) in CRATES.into_iter().zip(looks) {
        let place = Transform3d::from_xyz(4.0, top - 0.1, 0.0);
        stage.solid("Étagère", place, Vec3::new(24.0, 0.2, 2.0), grip.clone());
        let start = Vec3::new(CRATE_X, top + 0.4, 0.0);
        let body = Body::new(name, block(Vec3::splat(0.8)), mass, color, start);
        let entity = stage.add(body.friction(0.4));
        if let Some(mut collider) = stage.world.get_mut::<Collider3d>(entity) {
            collider.sliding_friction = Some(0.3);
        }
        stage.driven(entity, "04");
    }
}

/// Pente de l'essai « 05 » (°) et rayon des objets (m).
const SLOPE: f32 = 10.0;
const ROLLER: f32 = 0.15;
/// Longueur descendue (m).
pub(crate) const RUN: f32 = 6.0;
/// Objets de l'essai « 05 ».
pub(crate) const ROLLERS: [&str; 4] = [
    "Cube sans frottement",
    "Boule pleine",
    "Cylindre plein",
    "Anneau creux",
];

impl Stage<'_> {
    /// Tube creux de l'essai « 05 », axe selon Y comme un cylindre.
    fn ring(&mut self, entity: Entity) {
        const PARTS: u8 = 24;
        let step = 360.0 / f32::from(PARTS);
        let thick = 0.03;
        let radius = ROLLER - 0.5 * thick;
        for i in 0..PARTS {
            let angle = step * f32::from(i);
            let (sin, cos) = angle.to_radians().sin_cos();
            let at = radius * Vec3::new(cos, 0.0, -sin);
            // Un secteur plus clair montre la rotation.
            let color = if i < 3 { RED } else { STEEL };
            let size = Vec3::new(thick, 0.3, 0.043);
            self.dress_at(entity, paint("@cube", color), at, size, Vec3::Y * angle);
        }
    }
}

/// Direction de la pente de l'essai « 05 ».
pub(crate) fn downhill() -> Vec3 {
    let angle = SLOPE.to_radians();
    Vec3::new(angle.cos(), -angle.sin(), 0.0)
}

fn slope(stage: &mut Stage) {
    let view = View {
        scale: 235.0,
        zero: 540.0,
    };
    stage.frame(&view);
    stage.backdrop(&view);
    let (down, up) = (downhill(), downhill().cross(Vec3::NEG_Z).normalize());
    let colors = [[0.3, 0.6, 0.6], RED, WOOD, STEEL];
    for (i, (name, color)) in ROLLERS.into_iter().zip(colors).enumerate() {
        let head = Vec3::new(-2.855, 1.1 - 0.671 * i as f32, 0.0);
        let friction = if i == 0 { 0.0 } else { 0.9 };
        let tilt = |at: Vec3| {
            let mut place = placed(at);
            place.rotation.z = -SLOPE;
            place
        };
        let plank = Vec3::new(6.52, 0.04, 0.6);
        let middle = head + down * 3.26 - up * 0.02;
        stage.solid("Pente", tilt(middle), plank, surface(friction, 0.0));
        // Butée juste après l'arrivée.
        let start = head + down * 0.33 + up * ROLLER;
        let stop = start + down * (RUN + ROLLER + 0.03) + up * 0.02;
        let size = Vec3::new(0.04, 0.3, 0.6);
        stage.solid("Butée", tilt(stop), size, surface(0.0, 0.0));
        let shape = match i {
            0 => block(Vec3::splat(2.0 * ROLLER)),
            1 => ball(ROLLER),
            _ => ColliderShape3d::Cylinder {
                half_height: 0.15,
                radius: ROLLER,
            },
        };
        let mut body = Body::new(name, shape, 5.0, color, start).friction(friction);
        body.place = tilt(start);
        if i >= 2 {
            // Cylindre couché, axe selon Z.
            body.place.rotation = Vec3::new(90.0, 0.0, 0.0);
        }
        // L'anneau est dessiné à part : un tube, et non un disque plein.
        let entity = stage.add_scaled(body, if i == 3 { 0.0 } else { 1.0 });
        if i == 3
            && let Some(mut collider) = stage.world.get_mut::<Collider3d>(entity)
        {
            collider.hollow = 1.0;
        }
        if i == 3 {
            stage.ring(entity);
        }
    }
}

/// Objets de l'essai « 06 » : nom, masse (kg), rayon (m), coefficient de traînée.
pub(crate) const SHOTS: [(&str, f32, f32, f32); 4] = [
    ("Vide (théorie)", 5.0, 0.053, 0.0),
    ("Boule acier 5 kg", 5.0, 0.053, 0.47),
    ("Ballon foot 430 g", 0.43, 0.11, 0.25),
    ("Ballon plage 100 g", 0.1, 0.2, 0.47),
];
/// Abscisse du départ des tirs (m).
pub(crate) const SHOT_X: f32 = -20.8;

fn throw(stage: &mut Stage) {
    let view = View {
        scale: 40.9,
        zero: 940.0,
    };
    stage.frame(&view);
    stage.backdrop(&view);
    let colors = [[0.1; 3], STEEL, [0.42; 3], YELLOW];
    let speed = 20.0 * std::f32::consts::FRAC_1_SQRT_2;
    for (i, ((name, mass, radius, drag), color)) in SHOTS.into_iter().zip(colors).enumerate() {
        // Un couloir par objet ; le sol touche l'objet, dont le centre part de la hauteur 0.
        let z = -1.5 * i as f32;
        let place = Transform3d::from_xyz(10.0, -radius - 1.0, z);
        stage.solid(
            "Couloir",
            place,
            Vec3::new(80.0, 2.0, 1.4),
            surface(0.9, 0.0),
        );
        let start = Vec3::new(SHOT_X, 0.0, z);
        let mut body = Body::new(name, ball(radius), mass, color, start)
            .friction(0.9)
            .speed(Vec3::new(speed, speed, 0.0));
        if drag > 0.0 {
            body = body.air(drag);
        }
        stage.add_scaled(body, 3.0);
    }
}

/// Moitiés de l'essai « 07 » : projectile, masse (kg), abscisse de l'origine (m).
pub(crate) const WALLS: [(&str, f32, f32); 2] =
    [("Balle 1 kg", 1.0, -8.29), ("Boulet 60 kg", 60.0, 0.356)];
/// Nom des caisses de chaque moitié.
pub(crate) const BRICKS: [&str; 2] = ["caisse, balle 1 kg", "caisse, boulet 60 kg"];

fn wall(stage: &mut Stage) {
    let view = View {
        scale: 111.5,
        zero: 959.0,
    };
    stage.frame(&view);
    stage.backdrop(&view);
    let size = 0.5;
    for ((name, mass, origin), brick) in WALLS.into_iter().zip(BRICKS) {
        // Deux sols, séparés comme les deux moitiés de l'image.
        let width = 8.6;
        let place = Transform3d::from_xyz(origin + 0.5 * width - 0.3, -1.0, 0.0);
        stage.solid("Sol", place, Vec3::new(width, 2.0, 6.0), surface(0.5, 0.15));
        for column in 0..3 {
            for row in 0..5 {
                let x = origin + 4.3 + 0.502 * column as f32;
                let y = size * (row as f32 + 0.5);
                let place = Vec3::new(x, y, 0.0);
                let shape = block(Vec3::splat(size));
                let body = Body::new(brick, shape, 5.0, WOOD, place)
                    .friction(0.5)
                    .restitution(0.15);
                stage.add(body);
            }
        }
        let color = if mass < 10.0 { RED } else { DARK };
        let start = Vec3::new(origin + 0.6, 1.15, 0.0);
        let body = Body::new(name, ball(0.22), mass, color, start)
            .friction(0.5)
            .restitution(0.15)
            .speed(Vec3::new(10.0, 1.8, 0.0));
        stage.add(body);
    }
}

/// Sphères de l'essai « 08 » : nom, masse volumique (kg/m³).
pub(crate) const FLOATS: [(&str, f32); 5] = [
    ("Polystyrène", 30.0),
    ("Pin", 500.0),
    ("Glace", 917.0),
    ("Densité 1", 1000.0),
    ("Acier", 7850.0),
];
/// Rayon des sphères de l'essai « 08 » (m).
pub(crate) const FLOAT_RADIUS: f32 = 0.25;

fn float(stage: &mut Stage) {
    let view = View {
        scale: 173.0,
        zero: 468.0,
    };
    stage.frame(&view);
    stage.backdrop(&view);
    let bed = 2.9;
    // L'eau vue par la tranche, comme dans un aquarium.
    let deep = Vec3::new(0.0, -0.5 * bed, 0.2 - BEHIND);
    let size = Vec3::new(14.0, bed, 0.1);
    stage.shown("Profondeur", "@cube", [0.09, 0.34, 0.62], deep, size);
    stage.ground(-bed, 14.0, surface(0.5, 0.15));
    let water = Water {
        kind: WaterKind::River,
        size: [14.0, 5.6],
        wave_height: 0.0,
        flow: [0.0; 2],
        liquid: "eau_essai".to_owned(),
        depth: bed + 0.1,
        color: None,
    };
    let surface = placed(Vec3::ZERO);
    stage.world.spawn((Name::new("Eau"), surface, water));
    let looks = [
        (329.0, WHITE),
        (653.0, [0.2, 0.25, 0.24]),
        (980.0, [0.15, 0.4, 0.55]),
        (1304.0, [0.08, 0.1, 0.45]),
        (1631.0, STEEL),
    ];
    for ((name, density), (pixel, color)) in FLOATS.into_iter().zip(looks) {
        let shape = ball(FLOAT_RADIUS);
        let mass = density * volume(&shape);
        let place = Vec3::new(view.x(pixel), 1.25, 0.0);
        let mut body = Body::new(name, shape, mass, color, place)
            .air(0.47)
            .restitution(0.15);
        body.drag.wave_damping = Some(55.0);
        stage.add(body);
    }
}

/// Rayon de la sphère qui porte l'avion : son centre est 1 m au-dessus des roues.
pub(crate) const PLANE_RADIUS: f32 = 1.0;
/// Altitude de départ de l'essai « 10 » (m).
pub(crate) const HIGH: f32 = 220.0;

/// Pièce d'un modèle : forme, couleur, place (m), taille (m), rotation (°).
type Part = (&'static str, [f32; 3], [f32; 3], [f32; 3], [f32; 3]);

/// Petit avion à aile haute des vidéos : nez vers +X, roues 1 m sous le centre.
const PLANE: [Part; 17] = [
    (
        "@sphere",
        WHITE,
        [0.9, 0.1, 0.0],
        [4.6, 1.3, 1.15],
        [0.0; 3],
    ),
    (
        "@sphere",
        WHITE,
        [-1.2, 0.25, 0.0],
        [6.6, 0.72, 0.62],
        [0.0; 3],
    ),
    (
        "@sphere",
        NAVY,
        [0.4, 0.12, 0.0],
        [5.4, 0.16, 1.19],
        [0.0; 3],
    ),
    ("@cube", DARK, [0.45, 0.72, 0.0], [1.7, 0.5, 1.0], [0.0; 3]),
    (
        "@cube",
        WHITE,
        [0.45, 0.72, 0.0],
        [0.1, 0.52, 1.02],
        [0.0; 3],
    ),
    (
        "@cube",
        WHITE,
        [0.5, 1.03, 0.0],
        [1.6, 0.14, 11.0],
        [0.0; 3],
    ),
    (
        "@cube",
        NAVY,
        [-4.05, 0.95, 0.0],
        [0.85, 1.5, 0.1],
        [0.0, 0.0, 28.0],
    ),
    ("@cube", NAVY, [-4.0, 0.35, 0.0], [0.9, 0.08, 3.2], [0.0; 3]),
    (
        "@sphere",
        NAVY,
        [3.2, 0.1, 0.0],
        [0.5, 0.34, 0.34],
        [0.0; 3],
    ),
    ("@cube", DARK, [3.3, 0.1, 0.0], [0.05, 1.8, 0.14], [0.0; 3]),
    (
        "@cube",
        STEEL,
        [0.1, -0.55, 0.6],
        [0.09, 0.7, 0.09],
        [30.0, 0.0, 0.0],
    ),
    (
        "@cube",
        STEEL,
        [0.1, -0.55, -0.6],
        [0.09, 0.7, 0.09],
        [-30.0, 0.0, 0.0],
    ),
    (
        "@cube",
        STEEL,
        [2.3, -0.55, 0.0],
        [0.09, 0.6, 0.09],
        [0.0; 3],
    ),
    (
        "@cylindre",
        DARK,
        [0.1, -0.78, 0.9],
        [0.44, 0.16, 0.44],
        [90.0, 0.0, 0.0],
    ),
    (
        "@cylindre",
        DARK,
        [0.1, -0.78, -0.9],
        [0.44, 0.16, 0.44],
        [90.0, 0.0, 0.0],
    ),
    (
        "@cylindre",
        DARK,
        [2.3, -0.8, 0.0],
        [0.4, 0.14, 0.4],
        [90.0, 0.0, 0.0],
    ),
    (
        "@cube",
        STEEL,
        [0.45, 0.45, 1.5],
        [0.08, 1.5, 0.06],
        [55.0, 0.0, 0.0],
    ),
];

impl Stage<'_> {
    /// Ciel clair et nuages derrière l'avion ; collines au bord de la piste.
    fn horizon(&mut self, ground: bool) {
        let place = Vec3::new(200.0, 150.0, -120.0);
        let size = Vec3::new(1600.0, 700.0, 0.1);
        self.shown("Ciel", "@cube", DAYLIGHT, place, size);
        let base = if ground { 14.0 } else { HIGH - 70.0 };
        for i in 0..40_u8 {
            let i = f32::from(i);
            // Suite régulière sans motif visible.
            let spread = (i * 0.618_034).fract();
            let x = -60.0 + 14.0 * i;
            if ground {
                let size = Vec3::new(20.0 + 9.0 * spread, 5.0 + 3.0 * spread, 3.0);
                let at = Vec3::new(1.1 * x, -0.3, -20.0);
                self.shown("Colline", "@sphere", [0.32, 0.48, 0.34], at, size);
            } else {
                let at = Vec3::new(x, base + 90.0 * spread, -60.0);
                for (dx, dy, width) in [(0.0, 0.0, 8.0), (-3.0, -0.8, 6.0), (3.2, -0.9, 5.5)] {
                    let at = at + Vec3::new(dx, dy, 0.0);
                    let size = Vec3::new(width, 0.6 * width, 2.0);
                    self.shown("Nuage", "@sphere", [0.95; 3], at, size);
                }
            }
        }
    }
}

fn fly(stage: &mut Stage, trial: &str) {
    let ground = trial == "09";
    let (place, speed, drawn) = if ground {
        (PLANE_RADIUS * Vec3::Y, 18.0, 1.0)
    } else {
        (HIGH * Vec3::Y, 34.0, 2.0)
    };
    let (offset, low) = film(trial);
    let view = if ground { RUNWAY } else { SKY };
    let mut eye = place + offset;
    eye.y = eye.y.max(low);
    let camera = view.camera(eye - Vec3::Z * offset.z);
    let camera = stage.world.spawn((Name::new("Caméra"), camera)).id();
    stage.driven(camera, trial);
    stage.sun();
    stage.horizon(ground);
    if ground {
        let runway = Transform3d::from_xyz(200.0, -1.0, 0.0);
        let size = Vec3::new(600.0, 2.0, 12.0);
        stage.solid("Piste", runway, size, surface(0.02, 0.0));
        for i in -5..45 {
            // Peinte sur la tranche de la piste, seule face que voit la caméra.
            let at = Vec3::new(10.0 * i as f32 - 1.6, -0.4, 6.0);
            let size = Vec3::new(3.2, 0.14, 0.04);
            stage.shown("Marque", "@cube", WHITE, at, size);
        }
        let green = [0.13, 0.26, 0.09];
        for (top, z, depth) in [(-0.05, -12.0, 12.0), (-0.9, 6.5, 0.8)] {
            let at = Vec3::new(200.0, top - 2.0, z);
            stage.shown("Herbe", "@cube", green, at, Vec3::new(900.0, 4.0, depth));
        }
    }
    let body = Body::new("Avion", ball(PLANE_RADIUS), 1100.0, WHITE, place)
        .friction(0.02)
        .speed(speed * Vec3::X)
        .upright();
    let collider = Collider3d {
        density: body.mass / volume(&body.shape),
        shape: body.shape.clone(),
        ..surface(body.friction, 0.0)
    };
    let parts = (
        Name::new(body.name),
        body.place,
        body.body,
        collider,
        body.drag,
    );
    let entity = stage.world.spawn(parts).id();
    for (model, color, at, size, turn) in PLANE {
        let model = paint(model, color);
        let turn = Vec3::from_array(turn);
        let (at, size) = (Vec3::from_array(at), Vec3::from_array(size));
        stage.dress_at(entity, model, drawn * at, drawn * size, turn);
    }
    stage.driven(entity, trial);
    stage.tracked.push(Tracked {
        name: "Avion",
        entity,
    });
}
