//! Forces d'un liquide sur un corps : Archimède, traînée, masse entraînée.

use glam::{Quat, Vec3};
use se_matter::{Fluid, drag_coefficient};
use se_physics::{ImposedDrag, RigidBody3d};

use crate::geometry::{Cut, Solid};

/// Masse de liquide accélérée avec le corps, rapportée au liquide déplacé (sphère : 1/2).
const ADDED_MASS: f32 = 0.5;
/// Un corps à arêtes vives décroche l'écoulement plus tôt (cube : 1,05 au lieu de 0,42).
const EDGE_DRAG: f32 = 0.63;
/// Énergie emportée par les vagues que fait un corps qui oscille à la surface.
const WAVE_DAMPING: f32 = 0.3;

/// Part d'un corps dans un liquide.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiquidSlice<'a> {
    /// Liquide.
    pub fluid: &'a Fluid,
    /// Volume plongé dans ce liquide.
    pub cut: Cut,
    /// Altitude du haut de cette couche.
    pub surface: f32,
}

/// Corps plongé, en entier ou non.
#[derive(Debug, Clone, Copy)]
pub struct Immersion<'a> {
    /// Forme placée dans le monde.
    pub solid: &'a Solid,
    /// Masse (kg).
    pub mass: f32,
    /// Liquides traversés, du fond vers la surface.
    pub slices: &'a [LiquidSlice<'a>],
    /// Courant (m/s).
    pub current: Vec3,
    /// Gravité (m/s²).
    pub gravity: Vec3,
    /// Traînée connue d'avance, à la place de celle que donnent la forme et la vitesse.
    pub law: Option<ImposedDrag>,
}

/// Force et couple du liquide sur le corps pendant `dt` secondes, poids exclu.
///
/// Schéma implicite : la traînée et la raideur de flottaison sont prises à la fin du pas, donc
/// une balle de ping-pong ou un tronc dans le miel restent stables à 20 pas par seconde.
#[must_use]
pub fn apply_liquid(body: &RigidBody3d, immersion: &Immersion<'_>, dt: f32) -> (Vec3, Vec3) {
    let Immersion {
        solid,
        mass,
        slices,
        current,
        gravity,
        law,
    } = *immersion;
    let law = law.map(ImposedDrag::checked);
    let gravity = gravity * body.gravity_scale;
    let g = gravity.length();
    let relative = body.velocity - current;
    let speed = relative.length();
    let direction = if speed > 1e-6 {
        relative / speed
    } else {
        Vec3::Y
    };
    let area = solid.projected_area(direction);
    let diameter = (4.0 * area / std::f32::consts::PI).sqrt();
    let arm = solid.half.max_element();
    let spin = body.angular_velocity.length();

    let resistance = |rho: f32, mu: f32, speed: f32| match law {
        Some(law) => 0.5 * rho * law.coefficient * area * speed,
        None => linear_drag(rho, mu, speed, area, diameter, solid.round),
    };

    let mut buoyancy = Vec3::ZERO;
    let mut torque = Vec3::ZERO;
    let mut displaced = 0.0;
    let mut drag = 0.0;
    let mut spin_drag = 0.0;
    for slice in slices {
        let (rho, mu) = (
            slice.fluid.density as f32,
            slice.fluid.viscosity.value as f32,
        );
        let push = -gravity * (rho * slice.cut.volume);
        buoyancy += push;
        torque += slice.cut.center.cross(push);
        displaced += rho * slice.cut.volume;
        let share = slice.cut.volume / solid.volume;
        drag += share * resistance(rho, mu, speed);
        let at_edge = resistance(rho, mu, spin * arm);
        spin_drag += share * at_edge * arm * arm;
    }

    // Raideur : ce que la poussée gagne par mètre d'enfoncement, à la surface seulement.
    let height = 2.0 * solid.vertical_half_extent();
    let mut heave = 0.0;
    let mut waves = 0.0;
    if let Some(top) = slices.last() {
        let e = 0.01 * height;
        let step = solid.below(top.surface + e).volume - solid.below(top.surface - e).volume;
        let waterline = step / (2.0 * e).max(f32::MIN_POSITIVE);
        heave = top.fluid.density as f32 * g * waterline;
        if heave > 0.0 {
            waves = law
                .and_then(|l| l.wave_damping)
                .unwrap_or_else(|| WAVE_DAMPING * displaced * (g / height.max(1e-4)).sqrt());
        }
    }

    let inertia = mass + ADDED_MASS * displaced;
    let force = gravity * mass + buoyancy + current * drag;
    let across = inertia + dt * drag;
    let vertical = across + dt * waves + dt * dt * heave;
    let start = body.velocity * inertia + force * dt;
    let velocity = Vec3::new(start.x / across, start.y / vertical, start.z / across);
    let push = (velocity - body.velocity) * (mass / dt) - gravity * mass;

    let twist = if body.lock_rotation {
        Vec3::ZERO
    } else {
        // Axes principaux du solide : l'inertie y est diagonale.
        let to_local: Quat = solid.rotation.inverse();
        let own = solid.unit_inertia * mass;
        let entrained = solid.unit_inertia * (ADDED_MASS * displaced);
        let total = own + entrained;
        let righting = if heave > 0.0 {
            displaced * g * arm
        } else {
            0.0
        };
        let damping = spin_drag + waves * arm * arm / 3.0;
        let now = to_local * body.angular_velocity;
        let start = now * total + to_local * torque * dt;
        let next = start / (total + Vec3::splat(dt * damping + dt * dt * righting));
        solid.rotation * ((next - now) * own / dt)
    };
    (push, twist)
}

/// Traînée ramenée à `force = c × vitesse` : `c` tend vers la loi de Stokes à l'arrêt.
fn linear_drag(rho: f32, mu: f32, speed: f32, area: f32, diameter: f32, round: bool) -> f32 {
    let mu = mu.max(f32::MIN_POSITIVE);
    // Sous ce Reynolds, la loi est linéaire : le coefficient ne dépend plus de la vitesse.
    let speed = speed.max(1e-3 * mu / (rho * diameter).max(f32::MIN_POSITIVE));
    let reynolds = rho * speed * diameter / mu;
    let mut cd = drag_coefficient(f64::from(reynolds)) as f32;
    if !round {
        cd += EDGE_DRAG;
    }
    0.5 * rho * cd * area * speed
}
