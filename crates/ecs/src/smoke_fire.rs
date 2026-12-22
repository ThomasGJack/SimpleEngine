//! Phase 123 : fumée, feu et explosions simulés (composant [`SmokeFire`]).
//!
//! Un débutant donne une puissance ou une masse de combustible ; le foyer, la zone calculée et
//! le vent s'en déduisent. Le départ de l'effet est noté par le moteur ([`EffectStart`]), et
//! les mesures du rendu sont publiées dans [`SmokeFireReports`].

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use serde::{Deserialize, Serialize};

/// Fumée, feu ou explosion simulés par le rendu, placés par le `Transform3d` de l'entité.
///
/// `power` > 0 : un feu ; `burst` > 0 : une explosion ; `smoke` > 0 : une fumée sans feu.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SmokeFire {
    /// La source émet ; `false` l'éteint (la fumée déjà là se disperse). Remettre `true`
    /// relance l'effet depuis le début.
    pub enabled: bool,
    /// Puissance du feu (kW) : torche 5, feu de camp 100, voiture 5000.
    pub power: f32,
    /// Combustible brûlé d'un coup au départ (kg) : grenade 0,1, bidon d'essence 5.
    pub burst: f32,
    /// Rayon du foyer (m) ; absent : déduit de la puissance.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub radius: Option<f32>,
    /// Suie par kg de combustible brûlé : bois 0,015, propane 0,024, pneu 0,1.
    pub soot: f32,
    /// Fumée émise sans feu (g/s) : fumigène, vapeur, cheminée.
    pub smoke: f32,
    /// Température de cette fumée (°C).
    pub smoke_temperature: f32,
    /// Couleur de la fumée (RGB linéaire, part de lumière diffusée : 0 noire, 1 blanche).
    pub smoke_color: [f32; 3],
    /// Zone calculée (m) ; absente : déduite de la source. La fumée s'arrête à ses bords.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<[f32; 3]>,
    /// Vent (m/s) ; absent : celui de l'`Environment`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wind: Option<[f32; 3]>,
    /// Force des petits tourbillons (0 à 1).
    pub turbulence: f32,
    /// Éclat des flammes ; 0 : adapté à la lumière du jour, 1 : valeur physique.
    pub brightness: f32,
    /// L'effet est posé au sol ; `false` : source en l'air.
    pub on_ground: bool,
    /// Les flammes éclairent la scène.
    pub light: bool,
    /// Les objets éclairés par les flammes projettent des ombres.
    pub shadows: bool,
    /// Avance donnée à l'effet (s) ; absente : 4 s pour un feu ou une fumée posés dans la
    /// scène de départ, 0 pour ce qui apparaît en jeu et pour les explosions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prewarm: Option<f32>,
    /// Durée de la source (s) ; 0 : sans fin.
    pub duration: f32,
    /// Recommence toutes les `repeat` secondes ; 0 : une seule fois.
    pub repeat: f32,
    /// Graine du hasard.
    pub seed: u32,
}

impl Default for SmokeFire {
    fn default() -> Self {
        Self {
            enabled: true,
            power: 0.0,
            burst: 0.0,
            radius: None,
            soot: 0.02,
            smoke: 0.0,
            smoke_temperature: 60.0,
            smoke_color: [0.6; 3],
            size: None,
            wind: None,
            turbulence: 0.5,
            brightness: 0.0,
            on_ground: true,
            light: true,
            shadows: true,
            prewarm: None,
            duration: 0.0,
            repeat: 0.0,
            seed: 0,
        }
    }
}

impl SmokeFire {
    /// Feu de `power` kW.
    #[must_use]
    pub fn fire(power: f32) -> Self {
        Self {
            power,
            ..Self::default()
        }
    }

    /// Explosion de `burst` kg de combustible.
    #[must_use]
    pub fn explosion(burst: f32) -> Self {
        Self {
            burst,
            soot: 0.08,
            ..Self::default()
        }
    }

    /// Fumée de `smoke` g/s, sans feu.
    #[must_use]
    pub fn smoke(smoke: f32) -> Self {
        Self {
            smoke,
            ..Self::default()
        }
    }

    /// Rayon du foyer (m) : celui donné, sinon un feu de 600 kW/m² (bois, essence), une boule
    /// de gaz pour une explosion, 20 cm par gramme et par seconde de fumée.
    #[must_use]
    pub fn effective_radius(&self) -> f32 {
        self.radius.unwrap_or_else(|| {
            let fire = (self.power / (600.0 * std::f32::consts::PI)).sqrt();
            let burst = 0.47 * self.burst.cbrt();
            let smoke = 0.2 * self.smoke.sqrt().min(5.0);
            fire.max(burst).max(smoke).max(0.05)
        })
    }

    /// Hauteur moyenne des flammes attendue (m), loi de Heskestad ; 0 sans feu.
    #[must_use]
    pub fn flame_height(&self) -> f32 {
        if self.power <= 0.0 {
            return 0.0;
        }
        (0.235 * self.power.powf(0.4) - 2.04 * self.effective_radius()).max(0.1)
    }

    /// Zone calculée (m) : celle donnée, sinon de quoi contenir les flammes et le début de leur
    /// fumée, ou la boule de feu d'une explosion (diamètre 5,8 × masse^(1/3)).
    #[must_use]
    pub fn effective_size(&self) -> [f32; 3] {
        if let Some(size) = self.size {
            return size;
        }
        let r = self.effective_radius();
        let mut height = 0.0f32;
        let mut width = 6.0 * r;
        if self.power > 0.0 {
            height = 3.2 * self.flame_height() + r;
            width = width.max(0.65 * height + r);
        }
        if self.burst > 0.0 {
            let ball = 1.85 * 5.8 * self.burst.cbrt();
            height = height.max(ball);
            width = width.max(ball);
        }
        if self.smoke > 0.0 {
            let column = 6.0 * self.smoke.powf(0.25).max(0.5);
            height = height.max(column);
            width = width.max(0.7 * column);
        }
        let [width, height] = [width, height].map(|v| v.clamp(0.4, 120.0));
        [width, height, width]
    }

    /// Avance de l'effet (s) : celle donnée, sinon selon qu'il fait partie de la scène de
    /// départ (`start` = 0) ou qu'il apparaît en jeu.
    #[must_use]
    pub fn effective_prewarm(&self, start: f32) -> f32 {
        self.prewarm.unwrap_or(
            if start <= 0.0 && self.burst <= 0.0 && self.duration <= 0.0 && self.repeat <= 0.0 {
                4.0
            } else {
                0.0
            },
        )
    }

    /// Vérifie les valeurs.
    ///
    /// # Errors
    /// Message qui dit quel champ est hors bornes.
    pub fn validate(&self) -> Result<(), String> {
        let within = |name: &str, v: f32, min: f32, max: f32| {
            if (min..=max).contains(&v) {
                Ok(())
            } else {
                Err(format!(
                    "« {name} » doit être entre {min} et {max} (reçu {v})"
                ))
            }
        };
        within("power", self.power, 0.0, 1e6)?;
        within("burst", self.burst, 0.0, 1e4)?;
        within("smoke", self.smoke, 0.0, 1e5)?;
        if self.power <= 0.0 && self.burst <= 0.0 && self.smoke <= 0.0 {
            return Err(
                "rien à brûler ni à fumer : donner « power » (kW, feu), « burst » (kg, explosion) ou « smoke » (g/s, fumée)"
                    .into(),
            );
        }
        if let Some(r) = self.radius {
            within("radius", r, 0.01, 50.0)?;
        }
        within("soot", self.soot, 0.0, 0.4)?;
        within("smoke_temperature", self.smoke_temperature, -40.0, 1500.0)?;
        for c in self.smoke_color {
            within("smoke_color", c, 0.0, 1.0)?;
        }
        for s in self.size.iter().flatten() {
            within("size", *s, 0.2, 200.0)?;
        }
        for w in self.wind.iter().flatten() {
            within("wind", *w, -60.0, 60.0)?;
        }
        within("turbulence", self.turbulence, 0.0, 1.0)?;
        within("brightness", self.brightness, 0.0, 100.0)?;
        within("prewarm", self.prewarm.unwrap_or(0.0), 0.0, 60.0)?;
        within("duration", self.duration, 0.0, 1e6)?;
        within("repeat", self.repeat, 0.0, 1e6)
    }
}

/// Moment où un effet a commencé (s, temps du jeu), noté par le moteur quand le composant
/// apparaît et quand il est rallumé. Ne s'enregistre pas dans les scènes.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq)]
pub struct EffectStart {
    /// Début.
    pub start: f32,
    /// Extinction, si l'effet est éteint.
    pub stop: Option<f32>,
}

impl EffectStart {
    /// État après l'écriture d'un effet allumé ou éteint (`enabled`) à l'instant `now`.
    #[must_use]
    pub fn updated(before: Option<Self>, enabled: bool, now: f32) -> Self {
        match before {
            Some(s) if enabled && s.stop.is_none() => s,
            Some(s) if !enabled => Self {
                stop: s.stop.or(Some(now)),
                ..s
            },
            _ => Self {
                start: now,
                stop: (!enabled).then_some(now),
            },
        }
    }
}

/// Demande au rendu de montrer un effet à un âge précis, sans toucher au jeu (outil MCP
/// `measure_fire`).
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub struct EffectPreview {
    /// Entité de l'effet.
    pub entity: Entity,
    /// Âge (s).
    pub age: f32,
}

/// Mesures d'un effet simulé, en unités physiques.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct SmokeFireReport {
    /// Temps simulé (s).
    pub simulated_seconds: f32,
    /// Chaleur dégagée (kW).
    pub heat_kw: f32,
    /// Part de cette chaleur rayonnée (kW).
    pub radiated_kw: f32,
    /// Fumée présente (g).
    pub smoke_grams: f32,
    /// Hauteur des flammes (m) : 90 % de la chaleur est dégagée au-dessous.
    pub flame_height: f32,
    /// Plus haute langue de feu à cet instant (m).
    pub flame_tip: f32,
    /// Température la plus haute (°C).
    pub hottest_celsius: f32,
    /// Vitesse de montée la plus forte (m/s).
    pub rise_speed: f32,
    /// Lumière envoyée à la scène (RGB, unités du moteur).
    pub light: [f32; 3],
    /// Position de cette lumière.
    pub light_position: [f32; 3],
    /// Cellules calculées.
    pub cells: u32,
}

/// Étincelles de l'effet montré par [`EffectPreview`] (écrites par le rendu).
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct SparksReport {
    /// Vivantes.
    pub alive: u32,
    /// Hauteur de la plus basse (m, monde) : sous le sol, elles l'auraient traversé.
    pub lowest: f32,
    /// Hauteur de la plus haute (m, monde).
    pub highest: f32,
    /// Distance de la plus éloignée (m).
    pub farthest: f32,
    /// En train de remonter après un rebond.
    pub rebounding: u32,
    /// Posées au sol, immobiles.
    pub resting: u32,
}

/// Mesures de la dernière image, par entité (écrites par le rendu).
#[derive(Resource, Debug, Clone, Default, PartialEq)]
pub struct SmokeFireReports(pub Vec<(Entity, SmokeFireReport)>);

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn only_a_power_is_needed() {
        let fire: SmokeFire = serde_json::from_str(r#"{"power": 300}"#).unwrap();
        assert!(fire.validate().is_ok());
        assert!((fire.effective_radius() - 0.4).abs() < 0.01);
        assert!((fire.flame_height() - 1.48).abs() < 0.05);
        let [w, h, _] = fire.effective_size();
        assert!(h > 3.0 * fire.flame_height() && w > 2.0);
        let bigger = SmokeFire::fire(3000.0).effective_size();
        assert!(bigger[1] > 1.5 * h);
        assert!(
            SmokeFire::default()
                .validate()
                .unwrap_err()
                .contains("power")
        );
    }

    #[test]
    fn a_switched_off_effect_starts_again() {
        let on = EffectStart::updated(None, true, 2.0);
        assert_eq!(EffectStart::updated(Some(on), true, 5.0), on);
        let off = EffectStart::updated(Some(on), false, 6.0);
        assert_eq!((off.start, off.stop), (2.0, Some(6.0)));
        assert_eq!(EffectStart::updated(Some(off), false, 7.0), off);
        let again = EffectStart::updated(Some(off), true, 8.0);
        assert_eq!((again.start, again.stop), (8.0, None));
    }
}
