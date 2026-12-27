//! Avion entier mesuré en soufflerie : forces et moments lus dans des tables, selon l'incidence,
//! la glissade, les rotations et les gouvernes. Rien n'est calculé ni réglé : c'est la référence
//! à laquelle les lois de [`super::wing`] se comparent, et le vol d'un avion dont les essais
//! sont publics.
//!
//! Les tables sont dans `crates/vehicle/references/`, avec leur source.

use std::sync::{Arc, LazyLock};

use glam::Vec3;
use serde::Deserialize;

use super::Air;

/// Angles d'incidence d'une table.
const ANGLES: usize = 12;
/// Points d'une table de poussée, dans chaque sens.
const ENGINE: usize = 6;

type Row = [f32; ANGLES];

/// Gouvernes, en degrés, avec les signes de la soufflerie.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Surfaces {
    /// Profondeur, positive à piquer (−25 à 25).
    pub elevator: f32,
    /// Ailerons, positifs à gauche (−21,5 à 21,5).
    pub aileron: f32,
    /// Dérive, positive à gauche (−30 à 30).
    pub rudder: f32,
}

impl Surfaces {
    /// Gouvernes d'un manche tenu à `turn` : −1 à 1 autour de X, Y, Z du véhicule.
    #[must_use]
    pub fn of_stick(turn: Vec3) -> Self {
        let t = turn.clamp(Vec3::NEG_ONE, Vec3::ONE);
        Self {
            elevator: -25.0 * t.x,
            aileron: 21.5 * t.z,
            rudder: 30.0 * t.y,
        }
    }
}

/// Réacteur : poussées mesurées (N), par nombre de Mach puis par altitude.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EngineTable {
    mach: [f32; ENGINE],
    altitude: [f32; ENGINE],
    idle: [[f32; ENGINE]; ENGINE],
    military: [[f32; ENGINE]; ENGINE],
    full: [[f32; ENGINE]; ENGINE],
}

impl EngineTable {
    /// Poussée (N) au régime `power` : 0 au ralenti, 0,5 à plein gaz sec, 1 avec la
    /// postcombustion.
    #[must_use]
    pub fn thrust(&self, power: f32, mach: f32, altitude: f32) -> f32 {
        let (m, h) = (place(&self.mach, mach), place(&self.altitude, altitude));
        let at = |table: &[[f32; ENGINE]; ENGINE]| between(table, m, h);
        let power = power.clamp(0.0, 1.0);
        let dry = at(&self.military);
        if power < 0.5 {
            let idle = at(&self.idle);
            idle + (dry - idle) * power * 2.0
        } else {
            dry + (at(&self.full) - dry) * (power - 0.5) * 2.0
        }
    }
}

/// Avion mesuré en soufflerie.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Airframe {
    /// Version du fichier.
    pub version: u32,
    /// Nom.
    pub name: String,
    /// Surface de l'aile (m²).
    pub area: f32,
    /// Envergure (m).
    pub span: f32,
    /// Corde moyenne (m).
    pub chord: f32,
    /// Masse de l'essai (kg).
    pub mass: f32,
    /// Inertie autour des axes avant, droite et bas, et produit avant-bas (kg·m²).
    pub inertia: [f32; 4],
    /// Centre de gravité de l'essai et point de mesure des efforts, en part de la corde.
    pub balance: [f32; 2],
    alpha: Row,
    elevator: [f32; 5],
    slip: [f32; 7],
    slip_controls: [f32; 7],
    forward: [Row; 5],
    pitch: [Row; 5],
    down: [Row; 1],
    roll: [Row; 7],
    yaw: [Row; 7],
    forward_pitching: Row,
    side_yawing: Row,
    side_rolling: Row,
    down_pitching: Row,
    roll_yawing: Row,
    roll_rolling: Row,
    pitch_pitching: Row,
    yaw_yawing: Row,
    yaw_rolling: Row,
    roll_aileron: [Row; 7],
    roll_rudder: [Row; 7],
    yaw_aileron: [Row; 7],
    yaw_rudder: [Row; 7],
    /// Réacteur.
    pub engine: EngineTable,
}

/// Case d'une valeur dans une graduation croissante, et part vers la suivante.
fn place(scale: &[f32], value: f32) -> (usize, f32) {
    let last = scale.len() - 2;
    let i = scale[1..=last].iter().take_while(|s| **s <= value).count();
    let share = (value - scale[i]) / (scale[i + 1] - scale[i]);
    (i, share.clamp(0.0, 1.0))
}

fn along(row: &[f32], (i, k): (usize, f32)) -> f32 {
    row[i] + (row[i + 1] - row[i]) * k
}

fn between<const N: usize>(table: &[[f32; N]], (i, k): (usize, f32), at: (usize, f32)) -> f32 {
    let low = along(&table[i], at);
    low + (along(&table[i + 1], at) - low) * k
}

/// Avions livrés avec le moteur, par numéro.
static F16: LazyLock<Result<Arc<Airframe>, String>> = LazyLock::new(|| {
    toml::from_str(include_str!("../../references/f16.toml"))
        .map(Arc::new)
        .map_err(|e| format!("references/f16.toml : {e}"))
});

impl Airframe {
    /// Avion mesuré portant ce numéro : 16 pour le F-16.
    ///
    /// # Errors
    /// Aucun avion de ce numéro.
    pub fn numbered(number: f32) -> Result<Arc<Self>, String> {
        match number.round() as i32 {
            16 => F16.clone(),
            other => Err(format!(
                "aucun avion mesuré en soufflerie ne porte le numéro {other} ; numéros existants : 16 (F-16)"
            )),
        }
    }

    /// Portance maximale utile : celle d'une incidence de 25°, la limite des commandes de vol.
    #[must_use]
    pub fn max_lift(&self) -> f32 {
        let at = place(&self.alpha, 25.0);
        let (sin, cos) = 25f32.to_radians().sin_cos();
        -along(&self.down[0], at) * cos - along(&self.forward[2], at) * sin
    }

    /// Traînée (Cx × S, m²) à portance presque nulle.
    #[must_use]
    pub fn drag_area(&self) -> f32 {
        -along(&self.forward[2], place(&self.alpha, 0.0)) * self.area
    }

    /// Raideur en tangage (N·m par radian et par pascal) autour de l'incidence 2°, le point de
    /// mesure placé en `at` : positive, l'avion est instable et ses commandes le tiennent.
    #[must_use]
    pub fn pitch_stiffness(&self, at: Vec3) -> f32 {
        let turn = |degrees: f32| {
            let (sin, cos) = degrees.to_radians().sin_cos();
            let ahead = Vec3::new(0.0, -sin, -cos) * 100.0;
            let (force, moment) = self.load(ahead, Vec3::ZERO, 1.0, Surfaces::default());
            (moment + at.cross(force)).x / 5_000.0
        };
        (turn(6.0) - turn(-2.0)) / 8f32.to_radians()
    }

    /// Force (N) et moment (N·m) au point de mesure, dans le repère du véhicule. `velocity` :
    /// vitesse de l'avion dans l'air, `spin` : sa rotation (rad/s).
    #[must_use]
    pub fn load(&self, velocity: Vec3, spin: Vec3, density: f32, set: Surfaces) -> (Vec3, Vec3) {
        // Repère de la soufflerie : devant, droite, bas.
        let v = Vec3::new(-velocity.z, velocity.x, -velocity.y);
        let speed = v.length();
        if speed < 0.5 {
            return (Vec3::ZERO, Vec3::ZERO);
        }
        let [p, q, r] = [-spin.z, spin.x, -spin.y];
        let a = place(&self.alpha, v.z.atan2(v.x).to_degrees());
        let beta = (v.y / speed).clamp(-1.0, 1.0).asin().to_degrees();
        let side = place(&self.slip, beta.abs());
        let controls = place(&self.slip_controls, beta);
        let elevator = place(&self.elevator, set.elevator);
        let (aileron, rudder) = (set.aileron / 20.0, set.rudder / 30.0);
        let long = q * self.chord / (2.0 * speed);
        let [p, r] = [p, r].map(|w| w * self.span / (2.0 * speed));

        let forward = between(&self.forward, elevator, a) + long * along(&self.forward_pitching, a);
        let right = -0.02 * beta
            + 0.021 * aileron
            + 0.086 * rudder
            + r * along(&self.side_yawing, a)
            + p * along(&self.side_rolling, a);
        let down = along(&self.down[0], a) * (1.0 - beta.to_radians().powi(2))
            - 0.19 * set.elevator / 25.0
            + long * along(&self.down_pitching, a);
        let roll = beta.signum() * between(&self.roll, side, a)
            + aileron * between(&self.roll_aileron, controls, a)
            + rudder * between(&self.roll_rudder, controls, a)
            + r * along(&self.roll_yawing, a)
            + p * along(&self.roll_rolling, a);
        let pitch = between(&self.pitch, elevator, a) + long * along(&self.pitch_pitching, a);
        let yaw = beta.signum() * between(&self.yaw, side, a)
            + aileron * between(&self.yaw_aileron, controls, a)
            + rudder * between(&self.yaw_rudder, controls, a)
            + r * along(&self.yaw_yawing, a)
            + p * along(&self.yaw_rolling, a);

        let press = 0.5 * density * speed * speed * self.area;
        (
            Vec3::new(right, -down, -forward) * press,
            Vec3::new(pitch * self.chord, -yaw * self.span, -roll * self.span) * press,
        )
    }

    /// Poussée du réacteur (N), voir [`EngineTable::thrust`].
    #[must_use]
    pub fn thrust(&self, power: f32, speed: f32, altitude: f32, air: &Air) -> f32 {
        self.engine
            .thrust(power, speed / air.sound_speed(), altitude)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Valeurs du modèle de la NASA, contrôlées à la main sur ses tables.
    #[test]
    fn tables_are_read_like_the_wind_tunnel_report() {
        let f16 = Airframe::numbered(16.0).unwrap();
        let press = 0.5 * 1.225 * 100.0 * 100.0 * f16.area;
        let (sin, cos) = 7.5f32.to_radians().sin_cos();
        let ahead = Vec3::new(0.0, -sin, -cos) * 100.0;
        let (force, moment) = f16.load(ahead, Vec3::ZERO, 1.225, Surfaces::default());
        // À mi-chemin entre 5° et 10°.
        assert!((force.y / press - 0.573_5).abs() < 1e-3, "{force}");
        assert!((force.z / press + 0.014).abs() < 1e-3, "{force}");
        assert!((moment.x / press / f16.chord + 0.005_5).abs() < 1e-3);
        assert!(force.x.abs() < 1.0 && moment.y.abs() < 1.0);
        // Chaque commande tourne du côté demandé.
        for (stick, axis) in [(Vec3::X, 0), (Vec3::Y, 1), (Vec3::Z, 2)] {
            let (_, m) = f16.load(ahead, Vec3::ZERO, 1.225, Surfaces::of_stick(stick));
            assert!(m[axis] > 1e4, "{stick} {m}");
        }
        assert!(Airframe::numbered(3.0).unwrap_err().contains("16"));
    }

    #[test]
    fn the_engine_follows_its_measured_thrust() {
        let f16 = Airframe::numbered(16.0).unwrap();
        let at = |power| f16.engine.thrust(power, 0.2, 3048.0);
        assert!((at(0.0) - 1_890.5).abs() < 0.1);
        assert!((at(0.5) - 40_701.2).abs() < 0.1);
        assert!((at(1.0) - 69_837.1).abs() < 0.1);
        assert!((at(0.25) - 21_295.9).abs() < 0.1);
    }
}
