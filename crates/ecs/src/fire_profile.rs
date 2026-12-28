//! Phase 191 : un feu face aux lois publiées.
//!
//! Les lois ([`flame_height`], [`plume_temperature`], [`plume_velocity`], [`puffing`]) viennent de
//! vrais feux mesurés en laboratoire ; [`FireProfile`] met l'essai d'un feu du jeu à côté d'elles.
//! L'essai se demande dans [`FireTrials`] et se fait dans le rendu : l'éditeur, MCP et Luau lisent
//! le même résultat.

use serde::Serialize;

use crate::entity::Entity;
use crate::resource::Resource;

/// Température de l'air autour d'un feu d'essai (K).
const AIR: f32 = 293.15;

/// Hauteur moyenne des flammes d'un foyer (m), corrélation de Heskestad (1983) :
/// L = 0,235 Q^(2/5) − 1,02 D, avec Q en kW et D le diamètre du foyer.
#[must_use]
pub fn flame_height(heat_kw: f32, diameter: f32) -> f32 {
    (0.235 * heat_kw.max(0.0).powf(0.4) - 1.02 * diameter).max(0.0)
}

/// Facteur et exposant de la vitesse, selon la hauteur réduite z / Q^(2/5) : flamme,
/// intermittence, panache (McCaffrey, 1979).
fn regime(scaled: f32) -> (f32, f32) {
    if scaled < 0.08 {
        (6.8, 0.5)
    } else if scaled < 0.2 {
        (1.9, 0.0)
    } else {
        (1.1, -1.0 / 3.0)
    }
}

/// Vitesse au centre d'un panache (m/s) à la hauteur `z` au-dessus d'un foyer de
/// `heat_kw`, corrélations de McCaffrey (1979).
#[must_use]
pub fn plume_velocity(heat_kw: f32, z: f32) -> f32 {
    let q = heat_kw.max(1e-3);
    let scaled = z / q.powf(0.4);
    let (rate, power) = regime(scaled);
    rate * scaled.max(0.0).powf(power) * q.powf(0.2)
}

/// Écart de température (K) avec l'air au centre d'un panache à la hauteur `z` au-dessus d'un
/// foyer de `heat_kw`, corrélations de McCaffrey (1979), lues au thermocouple : dans la flamme, le
/// gaz est plus chaud d'environ 20 %.
#[must_use]
pub fn plume_temperature(heat_kw: f32, z: f32) -> f32 {
    let scaled = z / heat_kw.max(1e-3).powf(0.4);
    let (rate, power) = regime(scaled);
    // ΔT / T0 = (κ / 0,9 √(2 g))² (z / Q^(2/5))^(2 η − 1).
    let head: f32 = rate / (0.9 * (2.0f32 * 9.81).sqrt());
    AIR * head * head * scaled.max(1e-4).powf(2.0 * power - 1.0)
}

/// Battements par seconde d'une flamme sur un foyer de `diameter` m : 1,5 / √D (Cetegen et
/// Ahmed, 1993).
#[must_use]
pub fn puffing(diameter: f32) -> f32 {
    1.5 / diameter.max(1e-3).sqrt()
}

/// Durée d'un essai (s) : une moyenne plus courte ne se compare pas à une loi.
pub const FIRE_TRIAL_SECONDS: f32 = 30.0;

/// Hauteurs comparées aux lois, réduites par Q^(2/5) : 0,3 à 1,5 m pour 60 kW.
const COMPARED: [f32; 5] = [0.0583, 0.1167, 0.175, 0.2333, 0.2917];
/// Sous cette hauteur réduite, le gaz brûle encore : la loi est lue au thermocouple, qui
/// rayonne et marque moins que le gaz.
const IN_FLAME: f32 = 0.15;

/// Une hauteur de l'axe du feu : mesure et loi côte à côte.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct FirePoint {
    /// Hauteur au-dessus du foyer (m).
    pub height: f32,
    /// Température moyenne (°C).
    pub celsius: f32,
    /// Celle de la loi (°C).
    pub law_celsius: f32,
    /// Vitesse moyenne de montée (m/s).
    pub speed: f32,
    /// Celle de la loi (m/s).
    pub law_speed: f32,
    /// Part du temps où une flamme s'y voit (0 à 1).
    pub flame: f32,
}

/// Une grandeur jugée face à sa loi.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FireCheck {
    /// Ce qui est jugé, en clair.
    pub what: String,
    /// Unité.
    pub unit: &'static str,
    /// Mesure et loi.
    pub measured: f32,
    /// Voir `measured`.
    pub law: f32,
    /// Écart à la loi (%).
    pub gap_percent: f32,
    /// Écarts admis (%), au plus bas et au plus haut.
    pub allowed_percent: [f32; 2],
    /// L'écart est admis.
    pub ok: bool,
}

impl FireCheck {
    fn new(what: String, unit: &'static str, [measured, law]: [f32; 2], allowed: [f32; 2]) -> Self {
        let gap = 100.0 * (measured / law.max(1e-6) - 1.0);
        Self {
            what,
            unit,
            measured,
            law,
            gap_percent: gap,
            allowed_percent: allowed,
            ok: (allowed[0]..=allowed[1]).contains(&gap),
        }
    }
}

/// Résultat de l'essai d'un feu.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct FireProfile {
    /// Puissance demandée (kW) et diamètre du foyer (m).
    pub power_kw: f32,
    /// Voir `power_kw`.
    pub diameter: f32,
    /// Durée relevée (s).
    pub seconds: f32,
    /// Chaleur dégagée par la flamme calculée (kW).
    pub heat_kw: f32,
    /// Hauteur où la flamme se voit la moitié du temps (m).
    pub flame_height: f32,
    /// Battements par seconde.
    pub puffing: f32,
    /// Profil de l'axe, tous les 5 cm.
    pub points: Vec<FirePoint>,
    /// Cellules calculées et côté des plus fines (m).
    pub cells: u32,
    /// Voir `cells`.
    pub cell: f32,
}

impl FireProfile {
    /// Moyennes à la hauteur `z` (m), entre les deux relevés voisins.
    #[must_use]
    pub fn at(&self, z: f32) -> Option<FirePoint> {
        let i = self.points.partition_point(|p| p.height < z);
        let b = *self.points.get(i)?;
        let Some(a) = i.checked_sub(1).map(|i| self.points[i]) else {
            return Some(b);
        };
        let f = (z - a.height) / (b.height - a.height);
        let mix = |a: f32, b: f32| a + (b - a) * f;
        Some(FirePoint {
            height: z,
            celsius: mix(a.celsius, b.celsius),
            law_celsius: AIR - 273.15 + plume_temperature(self.power_kw, z),
            speed: mix(a.speed, b.speed),
            law_speed: plume_velocity(self.power_kw, z),
            flame: mix(a.flame, b.flame),
        })
    }

    /// Hauteurs de l'axe jugées face aux lois (m).
    #[must_use]
    pub fn compared(&self) -> [f32; 5] {
        COMPARED.map(|s| s * self.power_kw.max(0.0).powf(0.4))
    }

    /// Chaque grandeur face à sa loi, avec les écarts admis de la phase 191.
    #[must_use]
    pub fn checks(&self) -> Vec<FireCheck> {
        let mut out = vec![FireCheck::new(
            "hauteur de flamme".to_owned(),
            "m",
            [
                self.flame_height,
                flame_height(self.power_kw, self.diameter),
            ],
            [-15.0, 15.0],
        )];
        for (z, scaled) in self.compared().into_iter().zip(COMPARED) {
            let Some(p) = self.at(z) else { continue };
            let hot = if scaled < IN_FLAME {
                [-30.0, 40.0]
            } else {
                [-20.0, 20.0]
            };
            out.push(FireCheck::new(
                format!("température à {z:.2} m"),
                "°C",
                [p.celsius, p.law_celsius],
                hot,
            ));
            out.push(FireCheck::new(
                format!("vitesse à {z:.2} m"),
                "m/s",
                [p.speed, p.law_speed],
                [-15.0, 15.0],
            ));
        }
        out.push(FireCheck::new(
            "battements".to_owned(),
            "par seconde",
            [self.puffing, puffing(self.diameter)],
            [-25.0, 25.0],
        ));
        out
    }

    /// Les lois tiennent-elles pour ce foyer ? Au-delà, un feu très étalé ou très serré n'est
    /// plus celui que Heskestad et McCaffrey ont mesuré.
    #[must_use]
    pub fn within_laws(&self) -> bool {
        // Puissance réduite Q* = Q / (1 110 D^(5/2)).
        let reduced = self.power_kw / (1110.0 * self.diameter.max(1e-3).powf(2.5));
        (0.2..=5.0).contains(&reduced)
    }
}

/// Essais de feux demandés et faits (le rendu fait l'essai à l'image suivante).
#[derive(Resource, Debug, Clone, Default, PartialEq)]
pub struct FireTrials {
    /// Feux à essayer, et durée du relevé (s).
    pub asked: Vec<(Entity, f32)>,
    /// Derniers résultats.
    pub done: Vec<(Entity, FireProfile)>,
}

impl FireTrials {
    /// Demande un essai de `seconds` secondes ; le résultat d'avant s'efface.
    pub fn ask(&mut self, entity: Entity, seconds: f32) {
        self.done.retain(|(e, _)| *e != entity);
        self.asked.retain(|(e, _)| *e != entity);
        self.asked.push((entity, seconds));
    }

    /// Résultat de `entity`.
    #[must_use]
    pub fn of(&self, entity: Entity) -> Option<&FireProfile> {
        self.done.iter().find(|(e, _)| *e == entity).map(|(_, p)| p)
    }

    /// Un essai de `entity` attend-il son tour ?
    #[must_use]
    pub fn waits(&self, entity: Entity) -> bool {
        self.asked.iter().any(|(e, _)| *e == entity)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// Feu qui suit exactement les lois.
    fn perfect(power: f32, diameter: f32) -> FireProfile {
        FireProfile {
            power_kw: power,
            diameter,
            flame_height: flame_height(power, diameter),
            puffing: puffing(diameter),
            points: (1..80)
                .map(|i| {
                    let z = i as f32 * 0.05;
                    FirePoint {
                        height: z,
                        celsius: 20.0 + plume_temperature(power, z),
                        speed: plume_velocity(power, z),
                        ..FirePoint::default()
                    }
                })
                .collect(),
            ..FireProfile::default()
        }
    }

    #[test]
    fn the_laws_give_the_values_of_the_reference_sheet() {
        // Fiche 16 : 60 kW sur 0,40 m.
        assert!((flame_height(60.0, 0.4) - 0.80).abs() < 0.01);
        assert!((puffing(0.4) - 2.37).abs() < 0.01);
        for (z, celsius, speed) in [
            (0.3, 873.0, 3.7),
            (0.6, 591.0, 4.3),
            (0.9, 401.0, 4.3),
            (1.2, 272.0, 4.1),
            (1.5, 194.0, 3.8),
        ] {
            let t = 20.0 + plume_temperature(60.0, z);
            assert!((t - celsius).abs() < 3.0, "{z} m : {t} °C");
            assert!((plume_velocity(60.0, z) - speed).abs() < 0.06, "{z} m");
        }
        assert!((flame_height(300.0, 0.8) - 1.49).abs() < 0.02);
    }

    #[test]
    fn a_fire_is_judged_on_every_law() {
        let mut fire = perfect(60.0, 0.4);
        let checks = fire.checks();
        assert_eq!(checks.len(), 12);
        assert!(checks.iter().all(|c| c.ok), "{checks:?}");
        assert!((fire.compared()[4] - 1.5).abs() < 0.01 && fire.within_laws());
        fire.flame_height *= 1.2;
        let wrong: Vec<_> = fire.checks().into_iter().filter(|c| !c.ok).collect();
        assert_eq!(wrong.len(), 1);
        assert!((wrong[0].gap_percent - 20.0).abs() < 0.1);
        assert!(!perfect(60.0, 3.0).within_laws());
    }

    #[test]
    fn a_new_trial_replaces_the_old_one() {
        let e = Entity::from_bits(7);
        let mut trials = FireTrials::default();
        trials.done.push((e, perfect(60.0, 0.4)));
        trials.ask(e, 30.0);
        trials.ask(e, 40.0);
        assert!(trials.of(e).is_none() && trials.waits(e));
        assert_eq!(trials.asked, vec![(e, 40.0)]);
    }
}
