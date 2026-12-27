//! Motos et vélos : un corps rigide posé sur deux pneus, tenu en équilibre par son pilote.
//!
//! Rien n'impose l'inclinaison : le pilote ne commande que le guidon, les gaz, les freins et
//! son propre poids. Pour pencher à gauche il braque un instant à droite (contre-braquage),
//! et la moto se cabre, pique du nez ou glisse quand les forces le veulent. À l'équilibre,
//! `tan(inclinaison) = v² / (g R)`.
//!
//! Repère : X à droite, Y en haut, −Z devant ; une inclinaison positive penche à gauche.
//! Pneus : modèle à brosse de [`crate::real::tyre`], plus la poussée de carrossage (Pacejka,
//! « Tire and Vehicle Dynamics », chapitre 11 ; Cossalter, « Motorcycle Dynamics »).

use glam::{Mat3, Quat, Vec3};
use serde::{Deserialize, Serialize};

use crate::ground::Ground;
use crate::physics::GRAVITY;
use crate::real::params::AIR_DENSITY;
use crate::real::tyre::Tyre;
use crate::soft::{Mire, resist, wheel_tread};

/// Durée visée d'un sous-pas (s).
const SUBSTEP: f32 = 0.002;
/// Vitesse (m/s) sous laquelle le glissement est rapporté à cette vitesse.
const SLIP_SPEED: f32 = 2.0;
/// Vitesse (m/s) sous laquelle les pieds commencent à aider.
const FEET_SPEED: f32 = 3.0;
/// Inclinaison ou cabrage (rad) au-delà duquel on est tombé.
const FALLEN: f32 = 1.13;
/// Frottement de la carrosserie sur la route.
const SCRAPE: f32 = 0.45;

/// Réglages d'une moto ou d'un vélo, en unités réelles.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BikeParams {
    /// Masse sans le pilote (kg).
    pub mass: f32,
    /// Masse du pilote (kg).
    pub rider_mass: f32,
    /// Distance entre les essieux (m).
    pub wheelbase: f32,
    /// Hauteur du centre de gravité, pilote compris (m).
    pub cg_height: f32,
    /// Part du poids sur la roue avant à l'arrêt (0 à 1).
    pub front_weight: f32,
    /// Rayon des roues (m).
    pub wheel_radius: f32,
    /// Rayon de la section du pneu (m) : le point de contact se déplace quand on penche.
    pub tyre_section: f32,
    /// Inertie d'une roue (kg·m²).
    pub wheel_inertia: f32,
    /// Rayons de giration autour des axes de tangage, lacet et roulis (m).
    pub gyration: [f32; 3],
    /// Fréquence de la fourche et de la suspension arrière (Hz).
    pub suspension: [f32; 2],
    /// Amortissement (1 = critique).
    pub damping: f32,
    /// Débattement (m).
    pub travel: f32,
    /// Puissance à la roue (W).
    pub power: f32,
    /// Poussée maximale à la roue arrière (N).
    pub thrust: f32,
    /// Freinage maximal de chaque roue (N), avant puis arrière.
    pub brakes: [f32; 2],
    /// Antiblocage, qui empêche aussi la roue arrière de décoller.
    pub abs: bool,
    /// Coupe les gaz quand la roue avant se déleste.
    pub wheelie_control: bool,
    /// Adhérence des pneus.
    pub grip: f32,
    /// Part de gomme hiver.
    pub winter: f32,
    /// Résistance au roulement.
    pub rolling: f32,
    /// Traînée : Cx × surface (m²).
    pub drag_area: f32,
    /// Braquage maximal (rad).
    pub max_steer: f32,
    /// Inclinaison (rad) à laquelle les repose-pieds touchent.
    pub max_lean: f32,
    /// Vivacité du pilote : fréquence (rad/s) à laquelle il rattrape l'équilibre.
    pub reflex: f32,
    /// Déplacement du pilote vers l'intérieur du virage (m).
    pub hang_off: f32,
}

impl Default for BikeParams {
    fn default() -> Self {
        ROADSTER
    }
}

/// Moto routière de 700 cm³ environ.
const ROADSTER: BikeParams = BikeParams {
    mass: 190.0,
    rider_mass: 80.0,
    wheelbase: 1.42,
    cg_height: 0.62,
    front_weight: 0.49,
    wheel_radius: 0.31,
    tyre_section: 0.055,
    wheel_inertia: 0.55,
    gyration: [0.46, 0.44, 0.27],
    suspension: [1.9, 2.1],
    damping: 0.5,
    travel: 0.13,
    power: 52_000.0,
    thrust: 2_900.0,
    brakes: [2_900.0, 1_300.0],
    abs: true,
    wheelie_control: true,
    grip: 1.1,
    winter: 0.0,
    rolling: 0.014,
    drag_area: 0.42,
    max_steer: 0.6,
    max_lean: 0.86,
    reflex: 4.5,
    hang_off: 0.14,
};

/// Modèles prêts à rouler : nom, libellé, réglages.
pub const PRESETS: &[(&str, &str, BikeParams)] = &[
    ("roadster", "moto routière", ROADSTER),
    (
        "sport",
        "moto sportive",
        BikeParams {
            mass: 200.0,
            wheelbase: 1.41,
            front_weight: 0.52,
            power: 145_000.0,
            thrust: 4_200.0,
            brakes: [3_400.0, 1_400.0],
            grip: 1.3,
            drag_area: 0.32,
            max_lean: 1.0,
            hang_off: 0.24,
            tyre_section: 0.06,
            ..ROADSTER
        },
    ),
    (
        "cruiser",
        "custom",
        BikeParams {
            mass: 300.0,
            wheelbase: 1.65,
            cg_height: 0.54,
            front_weight: 0.45,
            power: 60_000.0,
            thrust: 3_300.0,
            drag_area: 0.6,
            max_lean: 0.6,
            hang_off: 0.03,
            reflex: 3.8,
            ..ROADSTER
        },
    ),
    (
        "cross",
        "moto-cross",
        BikeParams {
            mass: 108.0,
            wheelbase: 1.48,
            cg_height: 0.78,
            front_weight: 0.47,
            wheel_radius: 0.34,
            tyre_section: 0.05,
            suspension: [1.4, 1.5],
            travel: 0.3,
            power: 36_000.0,
            thrust: 2_600.0,
            brakes: [1_900.0, 1_000.0],
            abs: false,
            wheelie_control: false,
            grip: 1.0,
            max_steer: 0.75,
            max_lean: 0.95,
            ..ROADSTER
        },
    ),
    (
        "scooter",
        "scooter",
        BikeParams {
            mass: 125.0,
            wheelbase: 1.34,
            cg_height: 0.6,
            front_weight: 0.42,
            wheel_radius: 0.24,
            tyre_section: 0.05,
            wheel_inertia: 0.2,
            power: 8_500.0,
            thrust: 1_300.0,
            brakes: [1_700.0, 1_100.0],
            grip: 1.0,
            drag_area: 0.5,
            max_lean: 0.75,
            hang_off: 0.03,
            ..ROADSTER
        },
    ),
    (
        "bicycle",
        "vélo de route",
        BikeParams {
            mass: 9.0,
            rider_mass: 75.0,
            wheelbase: 1.0,
            cg_height: 1.05,
            front_weight: 0.42,
            wheel_radius: 0.335,
            tyre_section: 0.013,
            wheel_inertia: 0.1,
            gyration: [0.42, 0.3, 0.32],
            suspension: [5.0, 5.0],
            damping: 0.4,
            travel: 0.015,
            power: 350.0,
            thrust: 260.0,
            brakes: [480.0, 300.0],
            abs: false,
            grip: 0.95,
            rolling: 0.005,
            drag_area: 0.35,
            max_steer: 0.8,
            max_lean: 0.75,
            hang_off: 0.03,
            ..ROADSTER
        },
    ),
    (
        "mountain_bike",
        "vélo tout-terrain",
        BikeParams {
            mass: 14.0,
            rider_mass: 75.0,
            wheelbase: 1.18,
            cg_height: 1.02,
            front_weight: 0.42,
            wheel_radius: 0.36,
            tyre_section: 0.028,
            wheel_inertia: 0.18,
            gyration: [0.42, 0.3, 0.32],
            suspension: [2.0, 2.2],
            travel: 0.14,
            power: 350.0,
            thrust: 320.0,
            brakes: [520.0, 350.0],
            abs: false,
            grip: 1.0,
            rolling: 0.012,
            drag_area: 0.45,
            max_steer: 0.9,
            max_lean: 0.75,
            hang_off: 0.05,
            ..ROADSTER
        },
    ),
];

/// Inclinaison d'équilibre (rad) dans un virage de `radius` mètres pris à `speed` m/s.
#[must_use]
pub fn balance_lean(speed: f32, radius: f32) -> f32 {
    (speed * speed / (GRAVITY * radius.abs().max(0.01))).atan()
}

impl BikeParams {
    /// Réglages d'un modèle prêt à l'emploi.
    #[must_use]
    pub fn preset(name: &str) -> Option<Self> {
        PRESETS.iter().find(|p| p.0 == name).map(|p| p.2)
    }

    /// Masse totale (kg).
    #[must_use]
    pub fn total_mass(&self) -> f32 {
        self.mass + self.rider_mass
    }

    /// Accélération (m/s²) à partir de laquelle la roue avant décolle : `g b / h`.
    #[must_use]
    pub fn wheelie_acceleration(&self) -> f32 {
        GRAVITY * self.front_weight * self.wheelbase / self.cg_height
    }

    /// Freinage (m/s²) à partir duquel la roue arrière décolle.
    #[must_use]
    pub fn stoppie_deceleration(&self) -> f32 {
        GRAVITY * (1.0 - self.front_weight) * self.wheelbase / self.cg_height
    }
}

/// Ce que demande le pilote.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct BikeInput {
    /// Inclinaison voulue (rad), positive à gauche.
    pub lean: f32,
    /// Gaz ou pédales (0 à 1).
    pub gas: f32,
    /// Frein avant (0 à 1).
    pub front_brake: f32,
    /// Frein arrière (0 à 1).
    pub rear_brake: f32,
    /// Poids du pilote vers l'arrière (1) ou vers l'avant (−1).
    pub weight_back: f32,
    /// Avance (1) ou recule (−1) à pied, au plus à 1,2 m/s.
    pub walk: f32,
    /// Laisse la roue avant se lever, même avec l'antidécollage.
    pub wheelie: bool,
}

/// État d'une moto. Tout vit ici.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BikeState {
    /// Point de référence : au sol entre les roues quand la moto est droite (m).
    pub position: Vec3,
    /// Orientation.
    pub rotation: Quat,
    /// Vitesse du centre de gravité (m/s).
    pub velocity: Vec3,
    /// Vitesse de rotation, dans le repère de la moto (rad/s).
    pub spin: Vec3,
    /// Braquage au sol (rad), positif à gauche.
    pub steer: f32,
    /// Vitesse de rotation des roues avant et arrière (rad/s).
    pub wheel_speed: [f32; 2],
    /// Déplacement latéral du pilote (m), positif à droite.
    pub rider: f32,
    /// Poids porté par les roues avant et arrière (N).
    pub load: [f32; 2],
    /// La moto est par terre ; [`BikeState::pick_up`] la relève.
    pub fallen: bool,
}

impl BikeState {
    /// Moto droite, roulant à `speed` m/s dans la direction `yaw`.
    #[must_use]
    pub fn new(p: &BikeParams, position: Vec3, yaw: f32, speed: f32) -> Self {
        let rotation = Quat::from_rotation_y(yaw);
        let weight = p.total_mass() * GRAVITY;
        Self {
            position,
            rotation,
            velocity: rotation * Vec3::NEG_Z * speed,
            spin: Vec3::ZERO,
            steer: 0.0,
            wheel_speed: [speed / p.wheel_radius; 2],
            rider: 0.0,
            load: [weight * p.front_weight, weight * (1.0 - p.front_weight)],
            fallen: false,
        }
    }

    /// Inclinaison de la machine (rad), positive à gauche.
    #[must_use]
    pub fn lean(&self) -> f32 {
        let right = self.rotation * Vec3::X;
        right.y.clamp(-1.0, 1.0).asin()
    }

    /// Angle (rad) de la ligne qui va du sol au centre de gravité, pilote compris. C'est lui
    /// que fixe la loi de l'équilibre ; la machine penche un peu plus, car le pneu est large.
    #[must_use]
    pub fn balance(&self, p: &BikeParams) -> f32 {
        let core = Vec3::Y * p.tyre_section;
        let weight = Vec3::new(self.rider * p.rider_mass / p.total_mass(), p.cg_height, 0.0);
        let line = self.rotation * (weight - core) + core;
        let side = Vec3::new(-self.yaw().cos(), 0.0, self.yaw().sin());
        line.dot(side).atan2(line.y).abs()
    }

    /// Cabrage (rad), positif roue avant en l'air.
    #[must_use]
    pub fn pitch(&self) -> f32 {
        (self.rotation * Vec3::NEG_Z).y.clamp(-1.0, 1.0).asin()
    }

    /// Direction (rad).
    #[must_use]
    pub fn yaw(&self) -> f32 {
        let ahead = self.rotation * Vec3::NEG_Z;
        (-ahead.x).atan2(-ahead.z)
    }

    /// Vitesse vers l'avant (m/s).
    #[must_use]
    pub fn speed(&self) -> f32 {
        self.velocity.dot(self.rotation * Vec3::NEG_Z)
    }

    /// Relève la moto là où elle est tombée.
    #[must_use]
    pub fn pick_up(&self, p: &BikeParams, ground: &dyn Ground) -> Self {
        let at = Vec3::new(
            self.position.x,
            ground.height(self.position.x, self.position.z),
            self.position.z,
        );
        Self::new(p, at, self.yaw(), 0.0)
    }
}

/// Vent au niveau du pilote (m/s).
fn air_at(ground: &dyn Ground, at: Vec3) -> Vec3 {
    let wind = ground.wind(at + Vec3::Y);
    if wind.is_finite() { wind } else { Vec3::ZERO }
}

/// Supplément de poussée de travers (N) : de profil, l'ensemble offre plus de surface.
fn side_push(p: &BikeParams, air: Vec3, side: Vec3) -> f32 {
    air.dot(side) * air.length() * 0.5 * AIR_DENSITY * p.drag_area * 0.6
}

/// Poussée (N) que le vent ajoute vers `side`, par rapport au même trajet en air calme.
fn crosswind(p: &BikeParams, wind: Vec3, velocity: Vec3, side: Vec3) -> f32 {
    let full = |air: Vec3| {
        air.dot(side) * air.length() * 0.5 * AIR_DENSITY * p.drag_area + side_push(p, air, side)
    };
    full(wind - velocity) - full(-velocity)
}

/// Inclinaison (rad, positive à gauche) qui tient la ligne droite dans le vent de travers.
#[must_use]
pub fn crosswind_lean(p: &BikeParams, s: &BikeState, ground: &dyn Ground) -> f32 {
    let right = Vec3::new(s.yaw().cos(), 0.0, -s.yaw().sin());
    let push = crosswind(p, air_at(ground, s.position), s.velocity, right);
    (push / (p.total_mass() * GRAVITY)).atan()
}

/// Avance `s` d'un pas de `dt` secondes.
#[must_use]
pub fn step(
    p: &BikeParams,
    s: &BikeState,
    input: &BikeInput,
    ground: &dyn Ground,
    dt: f32,
) -> BikeState {
    let mut n = *s;
    let steps = (dt / SUBSTEP).ceil().max(1.0);
    let normal = ground.normal(s.position.x, s.position.z);
    let wind = air_at(ground, s.position);
    let half = p.total_mass() * GRAVITY * 0.5;
    let on = ground
        .surface(s.position.x, s.position.z)
        .grip(0.0, 0.0, 0.0);
    let tyre = Tyre {
        mu: (p.grip * on.grip).max(0.01),
        slide: on.slide,
        peak_ratio: 0.12 * on.softness,
        peak_angle: 0.13 * on.softness,
        rolling: p.rolling * on.rolling,
        nominal: half,
        flex: p.rolling * on.rolling,
        stiff: None,
    };
    let (q, travel) = (s.rotation, s.velocity * dt);
    let mire = std::array::from_fn(|i| {
        let end = if i == 0 { -0.5 } else { 0.5 };
        let at = s.position + q * Vec3::new(0.0, 0.0, end * p.wheelbase);
        let share = if i == 0 {
            p.front_weight
        } else {
            1.0 - p.front_weight
        };
        let load = 2.0 * half * share;
        let tread = wheel_tread(p.wheel_radius, load / GRAVITY);
        Mire::under(ground, (at, travel), q * Vec3::NEG_Z, load, &tread)
    });
    let road = Road {
        ground,
        mire,
        normal,
        wind,
        tyre,
    };
    for _ in 0..steps as u32 {
        substep(p, &mut n, input, &road, dt / steps);
    }
    n
}

/// Ce qui ne change pas pendant un pas.
struct Road<'a> {
    ground: &'a dyn Ground,
    /// Sable, neige ou boue sous chaque roue.
    mire: [Option<Mire>; 2],
    normal: Vec3,
    wind: Vec3,
    tyre: Tyre,
}

#[allow(clippy::too_many_lines)]
fn substep(p: &BikeParams, n: &mut BikeState, input: &BikeInput, road: &Road<'_>, h: f32) {
    let mass = p.total_mass();
    let q = n.rotation;
    let (up, ahead) = (q * Vec3::Y, q * Vec3::NEG_Z);
    let flat = (ahead - road.normal * ahead.dot(road.normal)).normalize_or(ahead);
    let side = flat.cross(road.normal);
    let speed = n.velocity.dot(flat);

    // Le poids du pilote déplace le centre de gravité de l'ensemble.
    let share = p.rider_mass / mass;
    let wanted = if n.fallen {
        0.0
    } else {
        -(input.lean / p.max_lean).clamp(-1.0, 1.0) * p.hang_off
    };
    n.rider += (wanted - n.rider).clamp(-0.6 * h, 0.6 * h);
    let back = if n.fallen { 0.0 } else { input.weight_back };
    let cg = Vec3::new(
        n.rider * share,
        p.cg_height,
        -p.wheelbase * (p.front_weight - 0.5) + 0.15 * share * back.clamp(-1.0, 1.0),
    );
    let com = n.position + q * cg;
    let omega = q * n.spin;
    let at = |local: Vec3| q * (local - cg);

    // Suspension et contact. La gomme est un tore : le contact glisse vers l'intérieur.
    let core = p.tyre_section;
    let mut contact = [Vec3::ZERO; 2];
    let mut load = [0.0f32; 2];
    for i in 0..2 {
        let end = if i == 0 { -0.5 } else { 0.5 };
        let arm = at(Vec3::new(0.0, core, end * p.wheelbase)) - road.normal * core;
        let foot = com + arm;
        let sink = road.mire[i].map_or(0.0, |m| m.sink[0]);
        let gap = road.ground.height(foot.x, foot.z) - sink - foot.y;
        contact[i] = arm;
        let straight = up.dot(road.normal);
        if straight < 0.25 {
            continue;
        }
        let carried = mass
            * if i == 0 {
                p.front_weight
            } else {
                1.0 - p.front_weight
            };
        let w = std::f32::consts::TAU * p.suspension[i];
        let (stiff, critical) = (w * w * carried, 2.0 * w * carried);
        let squash = gap * road.normal.y / straight;
        let rate = -(n.velocity + omega.cross(arm)).dot(road.normal) / straight;
        let stop = 20.0 * stiff * (squash - p.travel).max(0.0);
        let force = carried * GRAVITY + stiff * squash + stop + critical * p.damping * rate;
        load[i] = (force * straight).max(0.0);
    }
    n.load = load;

    // Équilibre : le pilote vise une inclinaison du centre de gravité, et la rattrape au
    // guidon. Braquer déplace les roues sous lui.
    let base = (contact[0] + contact[1]) * 0.5;
    let tall = (-base).dot(road.normal).max(0.1);
    let tilt = base.dot(side).atan2(tall);
    let tilt_rate = -omega.dot(flat);
    let limit = p.max_lean.min((0.93 * road.tyre.mu).atan());
    // Au pas, il garde du guidon pour se redresser, et s'y prend avant quand il freine :
    // sinon il tombe en s'arrêtant.
    let soon = (speed.abs() - 3.0 * input.front_brake.max(input.rear_brake).min(1.0)).max(0.0);
    let v2 = soon * soon;
    let tightest = (0.6 * v2 * p.max_steer.tan() / (p.wheelbase * GRAVITY)).atan();
    let goal = input.lean.clamp(-limit, limit).clamp(-tightest, tightest);
    let reach = tall + p.gyration[2] * p.gyration[2] / tall;
    let w = p.reflex;
    let push = GRAVITY * tilt.sin() + reach * (w * w * (tilt - goal) + 1.8 * w * tilt_rate);
    let push = push / tilt.cos().max(0.3);
    // Lacet qui donnerait cette accélération, moins la part que le vent annule, corrigé du
    // glissement des pneus. Au freinage l'arrière se déleste et la moto louvoie à haute
    // vitesse : il contre-braque franchement.
    let quick = speed.max(1.0);
    let turn = (push - crosswind(p, road.wind, n.velocity, side) / mass) / quick;
    let steer = (p.wheelbase * turn / quick).atan()
        + 2.0 * (turn - omega.dot(road.normal)) * p.wheelbase / quick;
    if !n.fallen {
        let steer = steer.clamp(-p.max_steer, p.max_steer);
        n.steer += (steer - n.steer).clamp(-7.0 * h, 7.0 * h);
    }

    let mut force = Vec3::NEG_Y * mass * GRAVITY;
    let mut moment = Vec3::ZERO;
    // Air : appliqué au centre de gravité.
    let air = road.wind - n.velocity;
    force += air * air.length() * 0.5 * AIR_DENSITY * p.drag_area;
    force += side * side_push(p, air, side);

    let throttle = if n.fallen {
        0.0
    } else {
        input.gas.clamp(0.0, 1.0)
    };
    let mut drive = throttle * p.thrust.min(p.power / speed.max(1.0));
    if p.wheelie_control && !input.wheelie {
        let light = load[0] / (mass * GRAVITY * p.front_weight);
        drive *= (light * 5.0).clamp(0.0, 1.0);
    }
    // À pied, il pousse la moto entre ses jambes.
    let pace = 1.2 * input.walk.clamp(-1.0, 1.0);
    if !n.fallen && pace != 0.0 && load[0] + load[1] > 0.0 {
        force += flat * (mass * (pace - speed) * 4.0).clamp(-250.0, 250.0);
    }
    let radius = p.wheel_radius;
    let mut wheels = Vec3::ZERO;
    for i in 0..2 {
        let steer = if i == 0 { n.steer } else { 0.0 };
        let heading = Quat::from_axis_angle(road.normal, steer) * flat;
        let right = heading.cross(road.normal);
        let slide = n.velocity + omega.cross(contact[i]);
        let (v_long, v_lat) = (slide.dot(heading), slide.dot(right));
        let base = v_long.abs().max(SLIP_SPEED);
        // Poussée de carrossage : un pneu rond penché pousse de lui-même vers l'intérieur.
        let camber = (q * Vec3::X).dot(road.normal).clamp(-0.95, 0.95);
        let camber = camber / (1.0 - camber * camber).sqrt();
        let thrust = 0.85 * camber * road.tyre.peak_angle / (1.5 * road.tyre.mu);
        let wheel = n.wheel_speed[i];
        let tyre = match &road.mire[i] {
            Some(m) => Tyre {
                mu: road.tyre.mu.min(m.grip),
                slide: 1.0,
                ..road.tyre
            },
            None => road.tyre,
        };
        let f = tyre.force(
            (wheel * radius - v_long) / base,
            v_lat / base + thrust,
            load[i],
            0.0,
        );
        let gain = f.stiffness * radius / base;
        let inertia = p.wheel_inertia + h * radius * gain;
        let engine = if i == 1 { drive * radius } else { 0.0 };
        let mut next = wheel + h * (engine - radius * f.long) / inertia;
        let pedal = match (n.fallen, i) {
            (true, _) => 0.0,
            // La roue arrière se déleste : le frein avant se relâche.
            (_, 0) if p.abs => {
                let left = load[1] / (mass * GRAVITY * (1.0 - p.front_weight));
                let dive = (omega.dot(side) * -0.8).max(0.0);
                input.front_brake * (4.0 * left - dive).clamp(0.0, 1.0)
            }
            (_, 0) => input.front_brake,
            _ => input.rear_brake,
        };
        let brake =
            pedal.clamp(0.0, 1.0) * p.brakes[i] * radius + road.tyre.rolling * load[i] * radius;
        let free = next;
        next -= (h * brake / inertia).min(next.abs()).copysign(next);
        // Penché, ou sur le point de l'être, le pneu garde de quoi tenir le virage. Sans cela
        // l'arrière chasse et la moto se couche.
        let lean = tilt.abs().max(goal.abs());
        let left = (1.0 - lean.tan() / road.tyre.mu).clamp(0.1, 1.0);
        if p.abs && pedal > 0.0 && v_long > 1.5 {
            // ABS de virage. L'arrière est délesté, et rien ne rattrape une moto qui chasse.
            let left = left.powi(if i == 0 { 2 } else { 4 });
            let floor = (v_long - 0.9 * left * road.tyre.peak_ratio * base) / radius;
            next = next.max(floor.min(free));
        }
        if p.wheelie_control && !input.wheelie && engine > 0.0 && v_long > 1.5 {
            // Antipatinage de virage.
            let ceiling = (v_long + 0.9 * left * road.tyre.peak_ratio * base) / radius;
            next = next.min(ceiling.max(wheel));
        }
        // Effort à la vitesse finale de la roue.
        let long = f.long + f.stiffness * (next - wheel) * radius / base;
        let most = tyre.grip_at(load[i]) * load[i];
        let room = (most * most - f.lat * f.lat).max(0.0).sqrt();
        let long = long.clamp(-room, room);
        let mut total = road.normal * load[i] + heading * long + right * f.lat;
        if let Some(m) = &road.mire[i]
            && load[i] > 0.0
        {
            total += resist(slide, road.normal, m.drag, 0.4 * mass / h);
        }
        force += total;
        moment += contact[i].cross(total);
        // La roue qui accélère repousse le cadre, et celle qui tourne résiste au roulis.
        let axle = heading.cross(up).normalize_or(right);
        moment += axle * (p.wheel_inertia * (next - wheel) / h);
        wheels -= axle * (p.wheel_inertia * next);
        n.wheel_speed[i] = next;
    }
    moment -= omega.cross(wheels);

    // Pieds au sol à très basse vitesse.
    let feet = 1.0 - (n.velocity.length() / FEET_SPEED).min(1.0);
    if !n.fallen && feet > 0.0 && load[0] + load[1] > 0.0 {
        let most = 0.3 * mass * GRAVITY;
        let roll_inertia = mass * tall * tall;
        let want = roll_inertia * (40.0 * tilt + 11.0 * tilt_rate) + mass * GRAVITY * tall * tilt;
        moment += flat * (want * feet).clamp(-most, most);
    }

    // Carrosserie : repose-pieds, guidon, selle et queue.
    let peg = 0.3;
    let peg_height = peg * p.max_lean.tan() + core * (1.0 - 1.0 / p.max_lean.cos());
    let mut lying = false;
    for local in [
        Vec3::new(-peg, peg_height, 0.0),
        Vec3::new(peg, peg_height, 0.0),
        Vec3::new(-0.38, 0.95, -0.45),
        Vec3::new(0.38, 0.95, -0.45),
        Vec3::new(-0.2, 0.75, 0.75),
        Vec3::new(0.2, 0.75, 0.75),
    ] {
        let arm = at(local);
        let point = com + arm;
        let deep = road.ground.height(point.x, point.z) - point.y;
        if deep <= 0.0 {
            continue;
        }
        lying = true;
        let v = n.velocity + omega.cross(arm);
        let stiff = mass * GRAVITY / 0.03;
        let damp = 2.0 * 0.5 * (stiff * mass * 0.3).sqrt();
        let press = (stiff * deep - damp * v.dot(road.normal)).max(0.0);
        let slip = v - road.normal * v.dot(road.normal);
        let rub = slip * (-SCRAPE * press / slip.length().max(0.3));
        let total = road.normal * press + rub;
        force += total;
        moment += arm.cross(total);
    }
    let over = up.dot(road.normal) < FALLEN.cos();
    if over && (lying || ahead.dot(road.normal).abs() > FALLEN.sin()) {
        n.fallen = true;
    }

    let g = p.gyration;
    let inertia = Vec3::new(g[0] * g[0], g[1] * g[1], g[2] * g[2]) * mass;
    n.velocity += force * (h / mass);
    let local = Mat3::from_quat(q).transpose() * moment - n.spin.cross(inertia * n.spin);
    n.spin += local / inertia * h;
    if n.fallen {
        n.spin *= 1.0 - 1.5 * h;
    }
    let omega = q * n.spin;
    let turn = Quat::from_scaled_axis(omega * h);
    n.rotation = (turn * q).normalize();
    n.position = com + n.velocity * h - n.rotation * cg;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ground::SimpleGround;

    const DT: f32 = 0.05;

    /// Tient un cercle de `radius` à `speed` ; inclinaisons (machine, centre de gravité) et
    /// rayon réels, en moyenne sur 5 s.
    fn circle(p: &BikeParams, speed: f32, radius: f32) -> (f32, f32) {
        let ground = SimpleGround::flat();
        let mut s = BikeState::new(p, Vec3::ZERO, 0.0, speed);
        let (mut lean, mut turned, mut run) = (0.0, 0.0, 0.0);
        let mut trim = 0.0;
        for k in 0..400 {
            let rate = (s.rotation * s.spin).y;
            trim += 0.4 * DT * (speed / radius - rate);
            let input = BikeInput {
                lean: balance_lean(s.speed(), radius) + trim,
                gas: (0.3 + (speed - s.speed())).clamp(0.0, 1.0),
                ..BikeInput::default()
            };
            let before = s;
            s = step(p, &s, &input, &ground, DT);
            assert!(!s.fallen, "tombée à {k} : {s:?}");
            if k >= 300 {
                lean += s.lean() / 100.0;
                turned += (s.yaw() - before.yaw()).rem_euclid(std::f32::consts::TAU);
                run += s.position.distance(before.position);
            }
        }
        (lean.to_degrees(), run / turned)
    }

    #[test]
    fn a_bike_leans_as_the_law_says() {
        for (name, speed, radius) in [
            ("roadster", 15.0, 30.0),
            ("sport", 25.0, 80.0),
            ("bicycle", 8.0, 20.0),
        ] {
            let p = BikeParams::preset(name).unwrap_or_default();
            let (lean, real) = circle(&p, speed, radius);
            let law = balance_lean(speed, radius).to_degrees();
            println!("{name} : {lean:.1}° pour {law:.1}°, rayon {real:.1} m");
            assert!((real / radius - 1.0).abs() < 0.05, "{name} : rayon {real}");
            assert!((lean - law).abs() < 2.0, "{name} : {lean} contre {law}");
        }
    }

    #[test]
    fn leaning_left_starts_by_steering_right() {
        let p = BikeParams::default();
        let ground = SimpleGround::flat();
        let mut s = BikeState::new(&p, Vec3::ZERO, 0.0, 20.0);
        let input = BikeInput {
            lean: 0.5,
            ..BikeInput::default()
        };
        let mut least = 0.0f32;
        for _ in 0..10 {
            s = step(&p, &s, &input, &ground, DT);
            least = least.min(s.steer);
        }
        assert!(least < -0.003, "{least}");
        for _ in 0..30 {
            s = step(&p, &s, &input, &ground, DT);
        }
        assert!(s.steer > 0.0 && s.lean() > 0.4, "{s:?}");
    }

    #[test]
    fn the_front_wheel_lifts_at_the_computed_acceleration() {
        let ground = SimpleGround::flat();
        let base = BikeParams {
            wheelie_control: false,
            grip: 1.7,
            drag_area: 0.0,
            // La formule vaut pour une moto rigide : une fourche souple recule le centre de
            // gravité en s'allongeant.
            suspension: [9.0, 9.0],
            ..BikeParams::default()
        };
        let lifts = |a: f32| {
            let p = BikeParams {
                thrust: base.total_mass() * a,
                power: 1e6,
                ..base
            };
            let mut s = BikeState::new(&p, Vec3::ZERO, 0.0, 5.0);
            let mut most = 0.0f32;
            for k in 0..60 {
                let gas = (k as f32 * 0.05).min(1.0);
                s = step(
                    &p,
                    &s,
                    &BikeInput {
                        gas,
                        ..BikeInput::default()
                    },
                    &ground,
                    DT,
                );
                most = most.max(s.pitch());
            }
            println!("{a:.2} m/s² : cabrage {:.1}°", most.to_degrees());
            most > 0.2
        };
        let law = base.wheelie_acceleration();
        assert!(!lifts(0.95 * law) && lifts(1.07 * law), "{law}");
    }

    #[test]
    fn it_stands_still_then_falls_on_ice() {
        let p = BikeParams::default();
        let ground = SimpleGround::flat();
        let mut s = BikeState::new(&p, Vec3::ZERO, 0.0, 0.0);
        for _ in 0..200 {
            s = step(&p, &s, &BikeInput::default(), &ground, DT);
        }
        assert!(s.lean().abs() < 0.02 && s.position.length() < 0.1, "{s:?}");

        // Couchée dans un virage, la roue avant bloquée : elle tombe et glisse.
        let p = BikeParams { abs: false, ..p };
        let mut s = BikeState::new(&p, Vec3::ZERO, 0.0, 18.0);
        for k in 0..200 {
            let brake = if k > 60 { 1.0 } else { 0.0 };
            let input = BikeInput {
                lean: 0.7,
                front_brake: brake,
                ..BikeInput::default()
            };
            s = step(&p, &s, &input, &ground, DT);
        }
        assert!(s.fallen && s.velocity.length() < 0.5, "{s:?}");
        assert!(s.position.is_finite() && s.position.y.abs() < 1.0);
        let up = s.pick_up(&p, &ground);
        assert!(!up.fallen && up.lean().abs() < 1e-3);
    }

    #[test]
    fn braking_hard_stops_without_falling() {
        let p = BikeParams::default();
        let ground = SimpleGround::flat();
        let mut s = BikeState::new(&p, Vec3::ZERO, 0.0, 27.8);
        let input = BikeInput {
            front_brake: 1.0,
            rear_brake: 1.0,
            ..BikeInput::default()
        };
        let mut time = 0.0;
        while s.speed() > 0.3 && time < 10.0 {
            s = step(&p, &s, &input, &ground, DT);
            time += DT;
        }
        let metres = -s.position.z;
        println!("100 km/h : arrêt en {metres:.1} m, {time:.1} s");
        assert!(
            !s.fallen && (35.0..60.0).contains(&metres),
            "{metres} {s:?}"
        );
    }

    struct Windy(Vec3);

    impl Ground for Windy {
        fn height(&self, _x: f32, _z: f32) -> f32 {
            0.0
        }
        fn water_level(&self, _x: f32, _z: f32) -> Option<f32> {
            None
        }
        fn wind(&self, _p: Vec3) -> Vec3 {
            self.0
        }
    }

    #[test]
    fn the_rider_leans_into_a_crosswind() {
        let p = BikeParams::default();
        // 15 m/s venus de la gauche, à 25 m/s.
        let ground = Windy(Vec3::X * 15.0);
        let mut s = BikeState::new(&p, Vec3::ZERO, 0.0, 25.0);
        for _ in 0..200 {
            let input = BikeInput {
                lean: crosswind_lean(&p, &s, &ground),
                gas: (0.3 + (25.0 - s.speed())).clamp(0.0, 1.0),
                ..BikeInput::default()
            };
            s = step(&p, &s, &input, &ground, DT);
        }
        let lean = s.lean().to_degrees();
        println!(
            "vent de travers : {lean:.1}°, cap {:.1}°",
            s.yaw().to_degrees()
        );
        assert!(!s.fallen && (2.0..12.0).contains(&lean), "{lean}");
        assert!(s.yaw().abs() < 0.3, "cap {}", s.yaw());
    }
}
