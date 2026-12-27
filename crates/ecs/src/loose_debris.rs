//! Gravats de décor calculés par la carte graphique (phase 174).

use serde::{Deserialize, Serialize};

use crate::component::Component;

/// Des milliers de morceaux de décor (pierres, briques, caisses) qui tombent, s'empilent et
/// roulent quand on les bouscule. Chaque joueur calcule les siens sur sa carte graphique : ils ne
/// décident de rien, n'arrêtent personne et ne coûtent rien au serveur ni au réseau.
///
/// ```json
/// "LooseDebris": { "count": 8000, "area": [6, 6], "size": [0.05, 0.2], "color": [0.5, 0.3, 0.2] }
/// ```
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct LooseDebris {
    /// Nombre de morceaux, au plus [`Self::MOST`].
    pub count: u32,
    /// Longueur et largeur de la zone d'où ils tombent, autour de l'entité (m).
    pub area: [f32; 2],
    /// Côté du plus petit et du plus grand morceau (m).
    pub size: [f32; 2],
    /// Morceaux versés par seconde ; 0 : tous à la fois.
    pub pour: f32,
    /// Le tas est déjà posé quand on arrive ; sinon on le voit tomber. Sans effet avec `pour`.
    pub settled: bool,
    /// Coins cassés, de 0 (caisses) à 1 (éclats de pierre).
    pub broken: f32,
    /// Couleur (RGB linéaire).
    pub color: [f32; 3],
    /// Masse volumique (kg/m³).
    pub density: f32,
    /// Frottement des morceaux.
    pub friction: f32,
    /// Graine du hasard.
    pub seed: u32,
}

impl Default for LooseDebris {
    fn default() -> Self {
        Self {
            count: 2000,
            area: [3.0; 2],
            size: [0.06, 0.22],
            pour: 0.0,
            settled: true,
            broken: 1.0,
            color: [0.42, 0.39, 0.36],
            density: 2300.0,
            friction: 0.6,
            seed: 1,
        }
    }
}

impl LooseDebris {
    /// Morceaux d'un tas, au plus.
    pub const MOST: u32 = 60_000;

    /// Vérifie les réglages.
    ///
    /// # Errors
    /// Message lisible : le champ, sa valeur et ce qui est permis.
    pub fn validate(&self) -> Result<(), String> {
        let within = |name: &str, value: f32, low: f32, high: f32| {
            if (low..=high).contains(&value) {
                Ok(())
            } else {
                Err(format!("« {name} » = {value} : de {low} à {high} attendu"))
            }
        };
        if !(1..=Self::MOST).contains(&self.count) {
            let most = Self::MOST;
            return Err(format!(
                "« count » = {} : de 1 à {most} attendu",
                self.count
            ));
        }
        for side in self.area {
            within("area", side, 0.1, 200.0)?;
        }
        within("size[0]", self.size[0], 0.01, 2.0)?;
        within("size[1]", self.size[1], self.size[0], 8.0 * self.size[0])?;
        within("pour", self.pour, 0.0, 20_000.0)?;
        within("broken", self.broken, 0.0, 1.0)?;
        within("density", self.density, 1.0, 25_000.0)?;
        within("friction", self.friction, 0.0, 2.0)?;
        for part in self.color {
            within("color", part, 0.0, 1.0)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_are_checked_with_a_readable_message() {
        assert_eq!(LooseDebris::default().validate(), Ok(()));
        let wrong = LooseDebris {
            size: [0.1, 2.0],
            ..LooseDebris::default()
        };
        assert!(wrong.validate().unwrap_err().contains("size[1]"));
        let many = LooseDebris {
            count: 1_000_000,
            ..LooseDebris::default()
        };
        assert!(many.validate().unwrap_err().contains("60000"));
    }
}
