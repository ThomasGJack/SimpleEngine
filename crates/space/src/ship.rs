//! Un vaisseau : étages, moteurs, propulseurs d'orientation, air, échauffement et contact au sol.
//!
//! Le calcul d'un pas ([`step`]) ne dépend que de ses arguments : le serveur, l'essai au banc et
//! l'accélération du temps donnent le même résultat.

use glam::{DQuat, DVec3};
use serde::{Deserialize, Serialize};

use crate::kepler::{Motion, Orbit};
use crate::sky::{Body, Sky};

/// Constante de Stefan-Boltzmann (W/(m²·K⁴)).
const STEFAN: f64 = 5.670_374e-8;
/// Émissivité d'un bouclier thermique.
const EMISSIVITY: f64 = 0.85;
/// Constante de Sutton et Graves (1971) pour l'air, en unités SI.
const SUTTON_GRAVES: f64 = 1.741_5e-4;
/// Température de l'espace et de l'air loin de tout échauffement (K).
const COLD: f64 = 290.0;

/// Étage d'un vaisseau, du bas vers le haut.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Stage {
    /// Masse à vide (kg).
    pub mass: f64,
    /// Carburant à plein (kg).
    pub fuel: f64,
    /// Poussée du moteur (N).
    pub thrust: f64,
    /// Vitesse d'éjection des gaz (m/s) : 3 000 pour un moteur ordinaire, 4 400 à l'hydrogène.
    pub exhaust: f64,
    /// Longueur (m).
    pub length: f64,
}

impl Default for Stage {
    fn default() -> Self {
        Self {
            mass: 2_000.0,
            fuel: 10_000.0,
            thrust: 250_000.0,
            exhaust: 3_200.0,
            length: 8.0,
        }
    }
}

/// Façon de piloter.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Piloting {
    /// Lois du mouvement : rien ne freine sans air, le carburant compte.
    #[default]
    Real,
    /// Science-fiction : le vaisseau va où l'on pousse, freine tout seul et ne consomme rien.
    Arcade,
}

/// Plan d'un vaisseau.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ShipPlan {
    /// Étages, du bas vers le haut ; le premier s'allume et se largue d'abord.
    pub stages: Vec<Stage>,
    /// Diamètre (m).
    pub width: f64,
    /// Poussée des petits propulseurs, dans chaque direction (N).
    pub thrusters: f64,
    /// Accélération de rotation des propulseurs (degrés/s²).
    pub turning: f64,
    /// Coefficient de traînée, nez en avant.
    pub drag: f64,
    /// Coefficient de traînée, base en avant : le vaisseau freine ainsi à la rentrée.
    pub blunt: f64,
    /// Rayon de courbure de la face exposée à l'air (m) : plus elle est ronde, moins elle chauffe.
    pub nose: f64,
    /// Température que supporte la coque (K).
    pub shield: f64,
    /// Vitesse de contact que supportent les pieds (m/s).
    pub landing_speed: f64,
    /// Pilotage.
    pub piloting: Piloting,
    /// Arcade : vitesse maximale voulue (m/s).
    pub cruise: f64,
}

impl Default for ShipPlan {
    /// Fusée à deux étages et sa capsule : elle rejoint une orbite basse de la Terre et en revient.
    fn default() -> Self {
        Self {
            stages: vec![
                Stage {
                    mass: 22_000.0,
                    fuel: 400_000.0,
                    thrust: 7_600_000.0,
                    exhaust: 3_050.0,
                    length: 42.0,
                },
                Stage {
                    mass: 4_500.0,
                    fuel: 100_000.0,
                    thrust: 980_000.0,
                    exhaust: 3_420.0,
                    length: 14.0,
                },
                Stage {
                    mass: 6_000.0,
                    fuel: 2_000.0,
                    thrust: 120_000.0,
                    exhaust: 3_000.0,
                    length: 5.0,
                },
            ],
            width: 3.7,
            thrusters: 6_000.0,
            turning: 12.0,
            drag: 0.4,
            blunt: 1.3,
            nose: 1.8,
            shield: 2_900.0,
            landing_speed: 6.0,
            piloting: Piloting::Real,
            cruise: 300.0,
        }
    }
}

/// Cap tenu par l'ordinateur de bord.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hold {
    /// Aucun : le pilote tourne lui-même.
    #[default]
    Free,
    /// Garde l'orientation : la rotation s'arrête.
    Steady,
    /// Nez dans le sens de l'orbite.
    Prograde,
    /// Nez à l'opposé, pour freiner.
    Retrograde,
    /// Nez vers le haut.
    Up,
    /// Nez vers un cap donné ([`Controls::heading`]).
    Heading,
}

/// Commandes du pilote.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Controls {
    /// Moteur principal, 0 à 1.
    pub throttle: f64,
    /// Petits propulseurs : droite, haut du nez (avant), dos ; −1 à 1 par axe du vaisseau.
    pub slide: DVec3,
    /// Rotation demandée autour des axes du vaisseau, −1 à 1.
    pub turn: DVec3,
    /// Cap automatique.
    pub hold: Hold,
    /// Direction voulue pour [`Hold::Heading`], dans les axes fixes de l'astre.
    pub heading: DVec3,
    /// L'ordinateur de bord pilote : il compte sur les lois du mouvement, même dans un vaisseau
    /// de science-fiction.
    #[serde(skip)]
    pub computer: bool,
    /// Largue l'étage du bas : un changement de `false` à `true` par étage.
    pub separate: bool,
}

/// État d'un vaisseau entre deux pas.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ShipState {
    /// Astre qui sert de référence.
    pub body: String,
    /// Position et vitesse du centre de masse par rapport à cet astre.
    pub motion: Motion,
    /// Orientation : le nez est l'axe Y du vaisseau.
    pub attitude: DQuat,
    /// Vitesse de rotation (rad/s), dans les axes du vaisseau.
    pub spin: DVec3,
    /// Carburant restant par étage (kg).
    pub fuel: Vec<f64>,
    /// Étages déjà largués.
    pub dropped: usize,
    /// Le bouton de largage était tenu.
    pub separating: bool,
    /// Posé : il suit le sol de l'astre.
    pub landed: bool,
    /// Température de la face exposée (K).
    pub temperature: f64,
    /// Masse amarrée qu'il porte (kg).
    pub cargo: f64,
    /// Détruit par un choc ou par la chaleur ; dit pourquoi.
    pub destroyed: Option<String>,
}

impl Default for ShipState {
    fn default() -> Self {
        Self {
            body: String::new(),
            motion: Motion::default(),
            attitude: DQuat::IDENTITY,
            spin: DVec3::ZERO,
            fuel: Vec::new(),
            dropped: 0,
            separating: false,
            landed: false,
            temperature: COLD,
            cargo: 0.0,
            destroyed: None,
        }
    }
}

/// Mesures d'un pas, pour les instruments de bord.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Reading {
    /// Masse actuelle (kg).
    pub mass: f64,
    /// Accélération ressentie à bord (m/s²), dans les axes du vaisseau.
    pub felt: DVec3,
    /// Densité de l'air traversé (kg/m³).
    pub air: f64,
    /// Flux de chaleur (W/m²).
    pub heat: f64,
    /// Hauteur des pieds au-dessus du sol (m).
    pub height: f64,
}

impl ShipPlan {
    /// Vérifie le plan.
    ///
    /// # Errors
    /// La valeur fautive et ce qui est attendu.
    pub fn validate(&self) -> Result<(), String> {
        if self.stages.is_empty() || self.stages.len() > 8 {
            return Err(format!(
                "vaisseau : {} étages (attendu : 1 à 8)",
                self.stages.len()
            ));
        }
        for (i, s) in self.stages.iter().enumerate() {
            let sound = s.mass > 0.0 && s.fuel >= 0.0 && s.thrust >= 0.0 && s.exhaust > 0.0;
            let finite = [s.mass, s.fuel, s.thrust, s.exhaust, s.length]
                .iter()
                .all(|x| x.is_finite());
            if !(sound && finite && s.length > 0.0) {
                return Err(format!(
                    "étage {i} : mass {} kg, fuel {} kg, thrust {} N, exhaust {} m/s, length {} m (attendu : masse, éjection et longueur > 0, le reste ≥ 0)",
                    s.mass, s.fuel, s.thrust, s.exhaust, s.length
                ));
            }
        }
        for (name, v, low) in [
            ("width", self.width, 0.01),
            ("thrusters", self.thrusters, 0.0),
            ("turning", self.turning, 0.0),
            ("drag", self.drag, 0.0),
            ("blunt", self.blunt, 0.0),
            ("nose", self.nose, 0.01),
            ("shield", self.shield, 300.0),
            ("landing_speed", self.landing_speed, 0.0),
            ("cruise", self.cruise, 1.0),
        ] {
            if !(v.is_finite() && v >= low) {
                return Err(format!(
                    "vaisseau : {name} = {v} (attendu : au moins {low})"
                ));
            }
        }
        Ok(())
    }

    /// Vaisseau plein, immobile.
    #[must_use]
    pub fn fuelled(&self) -> ShipState {
        ShipState {
            fuel: self.stages.iter().map(|s| s.fuel).collect(),
            ..ShipState::default()
        }
    }

    /// Masse (kg) dans l'état `state`.
    #[must_use]
    pub fn mass(&self, state: &ShipState) -> f64 {
        (self.stages.iter().enumerate().skip(state.dropped))
            .map(|(i, s)| s.mass + state.fuel.get(i).copied().unwrap_or(0.0))
            .sum::<f64>()
            + state.cargo
    }

    /// Longueur (m) dans l'état `state`.
    #[must_use]
    pub fn length(&self, state: &ShipState) -> f64 {
        (self.stages.iter().skip(state.dropped))
            .map(|s| s.length)
            .sum()
    }

    /// Vitesse (m/s) que tout le carburant restant peut encore donner sans air ni pesanteur :
    /// `Σ u ln(m₀ / m₁)` (Tsiolkovski), chaque étage vide étant largué.
    #[must_use]
    pub fn delta_v(&self, state: &ShipState) -> f64 {
        let mut mass = self.mass(state);
        let mut total = 0.0;
        for (i, s) in self.stages.iter().enumerate().skip(state.dropped) {
            let fuel = state.fuel.get(i).copied().unwrap_or(0.0);
            if s.thrust > 0.0 {
                total += s.exhaust * (mass / (mass - fuel)).ln();
            }
            mass -= fuel + s.mass;
        }
        total
    }
}

/// Flux de chaleur (W/m²) au point d'arrêt : `k √(ρ / r) v³` (Sutton et Graves).
#[must_use]
pub fn entry_heat(density: f64, nose: f64, speed: f64) -> f64 {
    SUTTON_GRAVES * (density / nose).sqrt() * speed.powi(3)
}

/// Température (K) où un bouclier rayonne autant qu'il reçoit.
#[must_use]
pub fn balance_temperature(flux: f64) -> f64 {
    (flux / (EMISSIVITY * STEFAN) + COLD.powi(4)).powf(0.25)
}

/// Rotation à donner pour amener le nez sur `aim`, freinage compris (−1 à 1 par axe).
fn steer(state: &ShipState, aim: DVec3, turning: f64) -> DVec3 {
    let nose = state.attitude * DVec3::Y;
    let mut axis = nose.cross(aim);
    if axis.length_squared() < 1e-12 && nose.dot(aim) < 0.0 {
        axis = state.attitude * DVec3::X;
    }
    let angle = nose.angle_between(aim);
    let error = state.attitude.inverse() * axis.normalize_or_zero() * angle;
    // La plus grande vitesse d'où l'on s'arrête encore pile sur le cap : √(2 a θ).
    let speed = error.normalize_or_zero() * (1.6 * turning * angle).sqrt().min(2.0 * angle);
    (speed - state.spin) / (turning * 0.1)
}

/// Un pas de `dt` secondes à l'instant `time`. `ground` : altitude du sol sous le vaisseau (m).
pub fn step(
    sky: &Sky,
    plan: &ShipPlan,
    state: &mut ShipState,
    controls: &Controls,
    ground: f64,
    (time, dt): (f64, f64),
) -> Reading {
    let Some(at) = sky.find(&state.body) else {
        return Reading::default();
    };
    let body = &sky.bodies()[at];
    if state.destroyed.is_some() {
        return Reading::default();
    }
    if controls.separate && !state.separating && state.dropped + 1 < plan.stages.len() {
        // L'étage du bas s'en va : le centre de ce qui reste monte d'autant.
        let gone = plan.stages[state.dropped].length;
        state.dropped += 1;
        state.motion.position += state.attitude * DVec3::Y * (gone / 2.0);
        state.landed = false;
    }
    state.separating = controls.separate;

    let mass = plan.mass(state);
    let half = plan.length(state) / 2.0;
    let arcade = plan.piloting == Piloting::Arcade;
    let easy = arcade && !controls.computer;
    let up = state.motion.position.normalize_or(DVec3::Y);
    let carried = body.surface_velocity(state.motion.position);

    // Rotation.
    let turning = plan.turning.to_radians().max(1e-6);
    let wanted = match controls.hold {
        Hold::Free if easy => (controls.turn * 1.2 - state.spin) / (turning * 0.1),
        Hold::Free => controls.turn,
        Hold::Steady => (controls.turn * 0.5 - state.spin) / (turning * 0.1),
        Hold::Prograde => steer(state, state.motion.velocity.normalize_or(up), turning),
        Hold::Retrograde => steer(state, -state.motion.velocity.normalize_or(-up), turning),
        Hold::Up => steer(state, up, turning),
        Hold::Heading => steer(state, controls.heading.normalize_or(up), turning),
    };
    if state.landed {
        state.spin = DVec3::ZERO;
    } else {
        let before = state.spin;
        state.spin += wanted.clamp(DVec3::NEG_ONE, DVec3::ONE) * (turning * dt);
        let mean = (before + state.spin) / 2.0;
        state.attitude = (state.attitude * DQuat::from_scaled_axis(mean * dt)).normalize();
    }

    // Moteur : `u ln(m₀ / m₁) / dt` est l'accélération moyenne exacte pendant que la masse baisse.
    let stage = &plan.stages[state.dropped];
    let throttle = controls.throttle.clamp(0.0, 1.0);
    let mut push = DVec3::ZERO;
    if let Some(fuel) = state.fuel.get_mut(state.dropped)
        && throttle > 0.0
        && stage.thrust > 0.0
    {
        let burnt = (stage.thrust * throttle / stage.exhaust * dt).min(*fuel);
        if !arcade {
            *fuel -= burnt;
        }
        push = state.attitude * DVec3::Y * (stage.exhaust * (mass / (mass - burnt)).ln() / dt);
    }
    push +=
        state.attitude * controls.slide.clamp(DVec3::NEG_ONE, DVec3::ONE) * (plan.thrusters / mass);
    if easy {
        push = fly_easily(sky, plan, state, controls, (at, time));
    }

    // Air.
    let altitude = state.motion.position.length() - body.radius;
    let density = body.air.map_or(0.0, |a| a.density_at(altitude));
    let flow = carried - state.motion.velocity;
    let speed = flow.length();
    if density > 0.0 && !easy {
        let area = std::f64::consts::PI * plan.width * plan.width / 4.0;
        // Part de la base que l'air frappe : 0 nez en avant, 1 base en avant.
        let back = (1.0 + (state.attitude * DVec3::Y).dot(flow / speed.max(1e-9))) / 2.0;
        let drag = plan.drag + (plan.blunt - plan.drag) * back;
        let rate = 0.5 * density * drag * area * speed / mass;
        // Pas implicite : l'air freine, il ne renvoie jamais en arrière.
        push += flow * (rate / (1.0 + rate * dt));
    }
    let heat = if arcade {
        0.0
    } else {
        entry_heat(density, plan.nose, speed)
    };
    warm(plan, state, heat, dt);

    // Posé : le sol porte tant que la poussée ne dépasse pas le poids.
    let pull = body.mu() / state.motion.position.length_squared();
    if state.landed && push.dot(up) <= pull {
        rest(body, state, ground + half, dt);
        return Reading {
            mass,
            felt: state.attitude.inverse() * up * pull,
            air: density,
            heat,
            height: 0.0,
        };
    }
    state.landed = false;
    state.motion = sky.drift(at, state.motion, push, time, dt);
    let height = state.motion.position.length() - body.radius - half - ground;
    if height <= 0.0 {
        touch_down(plan, body, state, ground + half);
    }
    let motions = sky.motions(time + dt);
    if let Some((next, seen)) = sky.handover(at, &motions, &state.motion) {
        state.body.clone_from(&sky.bodies()[next].name);
        state.motion = seen;
    }
    Reading {
        mass,
        felt: state.attitude.inverse() * push,
        air: density,
        heat,
        height: height.max(0.0),
    }
}

/// Une orbite qui ne redescend ni au sol ni dans l'air : lâcher les commandes y est sans risque.
pub(crate) fn in_orbit(body: &Body, motion: &Motion) -> bool {
    let top = body.air.map_or(1_000.0, |a| a.top);
    let orbit = Orbit::of(body.mu(), motion, 0.0);
    motion.position.length() > body.radius + top && orbit.lowest() > body.radius + top
}

/// Pilotage de science-fiction : l'accélération qui donne la vitesse demandée par rapport au
/// sol, pesanteur compensée. En orbite, le vaisseau garde son élan et les gaz l'accélèrent.
fn fly_easily(
    sky: &Sky,
    plan: &ShipPlan,
    state: &ShipState,
    controls: &Controls,
    (at, time): (usize, f64),
) -> DVec3 {
    /// Accélération des gaz en orbite (m/s²).
    const ORBIT_PUSH: f64 = 20.0;
    let body = &sky.bodies()[at];
    let mut order = controls.slide.clamp(DVec3::NEG_ONE, DVec3::ONE);
    order.y += controls.throttle.clamp(0.0, 1.0);
    if in_orbit(body, &state.motion) {
        return state.attitude * order.clamp_length_max(1.0) * ORBIT_PUSH;
    }
    let ground = body.surface_velocity(state.motion.position);
    let order = state.attitude * order.clamp_length_max(1.0) * plan.cruise;
    if state.landed && order.dot(state.motion.position) <= 0.0 {
        // Posé et rien ne le pousse vers le haut : il reste au sol.
        return DVec3::ZERO;
    }
    let wanted = ground + order;
    // Suivre le sol, c'est tourner avec lui.
    let turning = DVec3::Y * body.spin();
    let gravity = sky.gravity(at, &sky.motions(time), state.motion.position);
    let limit = plan.cruise.max(20.0) / 2.0;
    ((wanted - state.motion.velocity) * 1.5).clamp_length_max(limit) - gravity
        + turning.cross(ground)
}

/// Échauffement et refroidissement de la coque : `c dT/dt = q − ε σ (T⁴ − T₀⁴)`.
fn warm(plan: &ShipPlan, state: &mut ShipState, flux: f64, dt: f64) {
    /// Chaleur emmagasinée par la peau du bouclier (J/(m²·K)).
    const SKIN: f64 = 6_000.0;
    // Pas implicite linéarisé : stable aussi quand le temps est accéléré.
    let t = state.temperature.max(1.0);
    let net = flux - EMISSIVITY * STEFAN * (t.powi(4) - COLD.powi(4));
    let slope = 4.0 * EMISSIVITY * STEFAN * t.powi(3);
    state.temperature = (t + net * dt / (SKIN + slope * dt)).max(3.0);
    if state.temperature > plan.shield {
        state.destroyed = Some(format!(
            "coque à {:.0} K, limite {:.0} K : rentrée trop rapide dans l'air",
            state.temperature, plan.shield
        ));
    }
}

/// Le sol emporte un vaisseau posé.
fn rest(body: &Body, state: &mut ShipState, altitude: f64, dt: f64) {
    let turn = DQuat::from_rotation_y(body.spin() * dt);
    let up = (turn * state.motion.position).normalize_or(DVec3::Y);
    state.motion.position = up * (body.radius + altitude);
    state.motion.velocity = body.surface_velocity(state.motion.position);
    state.attitude = (turn * state.attitude).normalize();
    state.spin = DVec3::ZERO;
}

fn touch_down(plan: &ShipPlan, body: &Body, state: &mut ShipState, altitude: f64) {
    let up = state.motion.position.normalize_or(DVec3::Y);
    let speed = (state.motion.velocity - body.surface_velocity(state.motion.position)).length();
    let tilt = (state.attitude * DVec3::Y).angle_between(up).to_degrees();
    if speed > plan.landing_speed || tilt > 25.0 {
        state.destroyed = Some(format!(
            "contact à {speed:.1} m/s, penché de {tilt:.0}° (limites : {:.1} m/s et 25°)",
            plan.landing_speed
        ));
    } else {
        // Les pieds se posent à plat.
        let nose = state.attitude * DVec3::Y;
        state.attitude = (DQuat::from_rotation_arc(nose, up) * state.attitude).normalize();
    }
    state.landed = true;
    rest(body, state, altitude, 0.0);
}

/// Pose un vaisseau plein au sol de `body`, à `latitude` et `longitude` (degrés).
#[must_use]
pub fn on_pad(plan: &ShipPlan, body: &Body, (latitude, longitude): (f64, f64)) -> ShipState {
    let (lat, lon) = (latitude.to_radians(), longitude.to_radians());
    let up = DVec3::new(lat.cos() * lon.cos(), lat.sin(), -lat.cos() * lon.sin());
    let mut state = plan.fuelled();
    state.body.clone_from(&body.name);
    state.attitude = DQuat::from_rotation_arc(DVec3::Y, up);
    state.motion.position = up * (body.radius + plan.length(&state) / 2.0);
    state.motion.velocity = body.surface_velocity(state.motion.position);
    state.landed = true;
    state
}
