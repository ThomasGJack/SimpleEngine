//! Hélices et rotors d'un modèle : lesquels tournent, autour de quoi et à quelle vitesse à
//! l'écran. Partagé par les clients PC et navigateur.

use glam::Vec3;

use crate::glb_objects::GlbObject;

/// Hélice ou rotor d'un modèle.
#[derive(Debug, Clone, PartialEq)]
pub struct Blades {
    /// Nom de son objet.
    pub name: String,
    /// Moyeu : l'origine de l'objet, sinon le milieu de sa boîte.
    pub center: Vec3,
    /// Axe de rotation.
    pub axis: Vec3,
    /// Rayon (m).
    pub radius: f32,
}

/// Nom en minuscules, sans accent, mots séparés par `_`.
#[must_use]
pub fn plain_name(name: &str) -> String {
    name.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'à' | 'â' => 'a',
            'ô' => 'o',
            'î' | 'ï' => 'i',
            ' ' | '-' => '_',
            c => c,
        })
        .collect()
}

/// Axe d'une hélice ou d'un rotor d'après le nom de son objet ; `None` pour un autre objet.
#[must_use]
pub fn blade_axis(name: &str) -> Option<Vec3> {
    let text = plain_name(name.split('.').next().unwrap_or(name));
    let word = |w: &str| {
        text.strip_prefix(w)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(['_', '1', '2', '3', '4']))
    };
    let is = |words: &[&str]| words.iter().any(|w| word(w));
    let tail = (text.split('_')).any(|w| matches!(w, "queue" | "tail" | "anticouple"));
    if is(&["rotor", "rotors", "pales", "blades"]) || (tail && text.contains("rotor")) {
        return Some(if tail { Vec3::X } else { Vec3::Y });
    }
    is(&["helice", "helices", "propeller", "propellers", "prop"]).then_some(Vec3::Z)
}

impl Blades {
    /// Hélices et rotors parmi `objects`, par ordre de nom.
    #[must_use]
    pub fn among(objects: &[GlbObject]) -> Vec<Self> {
        let mut blades: Vec<Self> = objects
            .iter()
            .filter_map(|o| {
                let name = o.name.as_ref()?;
                let usual = blade_axis(name)?;
                let center = o.pivot.unwrap_or((o.low + o.high) * 0.5);
                // Axe choisi par l'auteur du modèle : propriété « axis » de l'objet.
                let axis = o.axis.unwrap_or(usual).normalize_or(usual);
                let reach = (o.high - center).abs().max((o.low - center).abs());
                Some(Self {
                    name: name.clone(),
                    center,
                    axis,
                    radius: (reach - reach * axis.abs()).max_element().max(0.05),
                })
            })
            .collect();
        blades.sort_by(|a, b| a.name.cmp(&b.name));
        blades
    }
}

/// Vitesse du bout des pales (m/s) au régime nominal.
const TIP_SPEED: f32 = 200.0;

/// Tour le plus vif dessiné (rad/s). Au-delà, deux images de suite montreraient des pales
/// arrêtées ou qui reculent : un disque flou prend le relais.
const SHARP_TURN: f32 = 40.0;

/// Temps de mise en route et d'arrêt des pales (s).
const SPOOL: f32 = 1.2;

/// Vrai tour (rad/s) d'une hélice de rayon `radius` au régime `regime`.
fn turn_speed(radius: f32, regime: f32) -> f32 {
    TIP_SPEED / radius.max(0.2) * regime
}

/// Rotation affichée des pales d'un engin.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BladeSpin {
    /// Régime (0 à 1) ; `None` avant la première image.
    regime: Option<f32>,
    /// Tour de chaque hélice (rad).
    pub turns: Vec<f64>,
}

impl BladeSpin {
    /// Régime d'un engin dont on ne voit que l'extérieur : un pilote à bord ou un engin qui
    /// bouge. `flies` : il vole ; sinon, son hélice est dans l'eau. `speed` en m/s.
    #[must_use]
    pub fn seen_regime(flies: bool, piloted: bool, speed: f32) -> f32 {
        match (flies, speed > 1.0) {
            (true, moving) if moving || piloted => 0.8,
            (false, true) => (speed / 8.0).min(1.0),
            _ => 0.0,
        }
    }

    /// `dt` secondes de plus, vers le régime `wanted`.
    pub fn advance(&mut self, blades: &[Blades], wanted: f32, dt: f32) {
        let old = self.regime.unwrap_or(wanted);
        let dt = dt.clamp(-0.2, 0.2);
        let regime = old + (wanted - old) * (1.0 - (-dt.abs() / SPOOL).exp());
        self.regime = Some(regime);
        self.turns.resize(blades.len(), 0.0);
        for (turn, b) in self.turns.iter_mut().zip(blades) {
            let speed = turn_speed(b.radius, regime).clamp(-SHARP_TURN, SHARP_TURN);
            // Deux hélices côte à côte tournent en sens contraires.
            let side = if b.center.x > 0.1 { -1.0 } else { 1.0 };
            *turn += f64::from(speed * dt * side);
        }
    }

    /// Part de flou (0 à 1) d'une hélice.
    #[must_use]
    pub fn blur(&self, blades: &Blades) -> f32 {
        let speed = turn_speed(blades.radius, self.regime.unwrap_or(0.0).abs());
        ((speed / SHARP_TURN - 0.4) / 1.6).clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blades_spool_up_and_never_look_still() {
        let blades = [Blades {
            name: "helice".to_owned(),
            center: Vec3::ZERO,
            axis: Vec3::Z,
            radius: 1.0,
        }];
        let mut spin = BladeSpin::default();
        spin.advance(&blades, 0.0, 0.0);
        let mut last = 0.0;
        for i in 0..300 {
            spin.advance(&blades, 1.0, 1.0 / 60.0);
            let step = spin.turns[0] - last;
            last = spin.turns[0];
            // Moins d'un quart de tour par image : l'œil suit le sens.
            assert!(
                step > 0.0 && step < std::f64::consts::FRAC_PI_2,
                "{i} : {step}"
            );
        }
        assert!(spin.blur(&blades[0]) > 0.9);
        spin.advance(&blades, 0.0, 0.0);
        assert!((spin.turns[0] - last).abs() < f64::EPSILON);
    }
}
