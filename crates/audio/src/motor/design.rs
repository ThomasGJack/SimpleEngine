//! Ce qui donne son caractère au bruit d'un moteur : cylindres, échappement, admission, turbo.

use bevy_ecs::component::Component;
use serde::{Deserialize, Serialize};

/// Cylindres au plus.
pub const MAX_CYLINDERS: usize = 16;

/// Disposition des cylindres : elle décide de l'ordre des explosions, donc du rythme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineLayout {
    /// Cylindres alignés : explosions régulières.
    #[default]
    EnLigne,
    /// Deux rangées en V, chacune avec son échappement.
    V,
    /// Deux rangées face à face.
    APlat,
    /// Pas de cylindres : le sifflement d'un moteur électrique.
    Electrique,
}

/// Bruit du moteur d'un véhicule, calculé pendant le jeu. Sans ce composant, il est déduit de la
/// puissance, du régime et du poids du véhicule.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EngineSound {
    /// Nombre de cylindres (1 à 16).
    pub cylinders: u32,
    /// Disposition des cylindres.
    pub layout: EngineLayout,
    /// Vilebrequin en croix d'un V8 : le grondement irrégulier des grosses américaines. `false` :
    /// vilebrequin plat, aigu et régulier.
    pub cross_plane: bool,
    /// Cylindrée totale (L) : plus elle est grande, plus le son est grave et ample.
    pub displacement: f32,
    /// Régime de ralenti (tr/min).
    pub idle_rpm: f32,
    /// Régime maximal (tr/min).
    pub redline_rpm: f32,
    /// Longueur de l'échappement (m) : place ses résonances.
    pub exhaust_length: f32,
    /// Silencieux (0 : échappement libre, 1 : très étouffé).
    pub muffler: f32,
    /// Bruit d'admission, à l'avant (0 à 1).
    pub intake: f32,
    /// Bruits mécaniques : soupapes, chaînes, claquement (0 à 1).
    pub mechanical: f32,
    /// Irrégularité entre cylindres et ralenti qui boite (0 à 1).
    pub roughness: f32,
    /// Sifflement du turbo (0 : pas de turbo).
    pub turbo: f32,
    /// Pétarades au lever de pied (0 à 1).
    pub crackle: f32,
    /// Sifflement des pignons, comme une boîte de course (0 à 1).
    pub gear_whine: f32,
    /// Claquement d'un diesel (0 à 1).
    pub diesel: f32,
    /// Nombre de rapports, quand la physique du véhicule n'a pas de boîte de vitesses.
    pub gears: u32,
    /// Volume (0 à 2).
    pub volume: f32,
}

impl Default for EngineSound {
    fn default() -> Self {
        Self {
            cylinders: 4,
            layout: EngineLayout::EnLigne,
            cross_plane: false,
            displacement: 1.8,
            idle_rpm: 850.0,
            redline_rpm: 6500.0,
            exhaust_length: 3.4,
            muffler: 0.7,
            intake: 0.35,
            mechanical: 0.4,
            roughness: 0.25,
            turbo: 0.0,
            crackle: 0.0,
            gear_whine: 0.08,
            diesel: 0.0,
            gears: 6,
            volume: 1.0,
        }
    }
}

/// Caractères prêts à l'emploi : nom et description.
pub const ENGINE_SOUND_PRESETS: [(&str, &str); 13] = [
    ("berline", "quatre cylindres discret, bien étouffé"),
    ("citadine", "petit trois cylindres qui ronronne"),
    ("sportive", "six cylindres à plat, rauque puis hurlant"),
    ("gt", "V8 à vilebrequin plat, aigu, monte très haut"),
    (
        "muscle",
        "gros V8 en croix, ralenti qui boite, grondement grave",
    ),
    (
        "rallye",
        "quatre cylindres turbo à plat, sifflement et pétarades",
    ),
    ("police", "V8 en croix, échappement d'origine"),
    ("piste", "V10 sans silencieux, boîte qui siffle"),
    ("tout_terrain", "six cylindres diesel turbo"),
    (
        "diesel",
        "quatre cylindres diesel turbo de tous les jours, échappement discret",
    ),
    ("camion", "gros six cylindres diesel, ralenti lent"),
    ("moto", "deux cylindres en V, coups bien séparés"),
    ("electrique", "sifflement électrique qui suit la vitesse"),
];

impl EngineSound {
    /// Caractère prêt à l'emploi.
    ///
    /// # Errors
    /// Message qui liste les noms connus.
    pub fn preset(name: &str) -> Result<Self, String> {
        let base = Self::default();
        Ok(match name {
            "berline" => base,
            "citadine" => Self {
                cylinders: 3,
                displacement: 1.0,
                idle_rpm: 900.0,
                redline_rpm: 6200.0,
                exhaust_length: 3.0,
                muffler: 0.75,
                roughness: 0.4,
                gears: 5,
                ..base
            },
            "sportive" => Self {
                cylinders: 6,
                layout: EngineLayout::APlat,
                displacement: 3.8,
                idle_rpm: 900.0,
                redline_rpm: 7600.0,
                exhaust_length: 2.1,
                muffler: 0.3,
                intake: 0.6,
                mechanical: 0.5,
                roughness: 0.35,
                crackle: 0.45,
                gear_whine: 0.12,
                gears: 7,
                ..base
            },
            "gt" => Self {
                cylinders: 8,
                layout: EngineLayout::V,
                displacement: 4.5,
                idle_rpm: 1000.0,
                redline_rpm: 8800.0,
                exhaust_length: 1.9,
                muffler: 0.22,
                intake: 0.7,
                roughness: 0.2,
                crackle: 0.4,
                gear_whine: 0.12,
                gears: 7,
                ..base
            },
            "muscle" => Self {
                cylinders: 8,
                layout: EngineLayout::V,
                cross_plane: true,
                displacement: 6.2,
                idle_rpm: 700.0,
                redline_rpm: 6800.0,
                exhaust_length: 3.2,
                muffler: 0.35,
                intake: 0.5,
                roughness: 0.6,
                crackle: 0.3,
                ..base
            },
            "rallye" => Self {
                layout: EngineLayout::APlat,
                displacement: 2.0,
                idle_rpm: 1100.0,
                redline_rpm: 7000.0,
                exhaust_length: 2.4,
                muffler: 0.25,
                intake: 0.55,
                mechanical: 0.55,
                roughness: 0.65,
                turbo: 0.8,
                crackle: 0.85,
                gear_whine: 0.55,
                ..base
            },
            "police" => Self {
                cylinders: 8,
                layout: EngineLayout::V,
                cross_plane: true,
                displacement: 5.0,
                idle_rpm: 750.0,
                redline_rpm: 6500.0,
                muffler: 0.6,
                roughness: 0.35,
                ..base
            },
            "piste" => Self {
                cylinders: 10,
                layout: EngineLayout::V,
                displacement: 5.2,
                idle_rpm: 1400.0,
                redline_rpm: 9000.0,
                exhaust_length: 1.4,
                muffler: 0.05,
                intake: 0.8,
                mechanical: 0.7,
                roughness: 0.3,
                crackle: 0.7,
                gear_whine: 0.7,
                ..base
            },
            "tout_terrain" => Self {
                cylinders: 6,
                displacement: 3.0,
                idle_rpm: 700.0,
                redline_rpm: 4600.0,
                exhaust_length: 4.0,
                muffler: 0.65,
                mechanical: 0.6,
                roughness: 0.35,
                turbo: 0.4,
                diesel: 0.6,
                gears: 8,
                ..base
            },
            "diesel" => Self {
                displacement: 2.0,
                idle_rpm: 800.0,
                redline_rpm: 4800.0,
                exhaust_length: 4.2,
                muffler: 0.85,
                intake: 0.3,
                mechanical: 0.55,
                roughness: 0.3,
                turbo: 0.45,
                diesel: 0.55,
                ..base
            },
            "camion" => Self {
                cylinders: 6,
                displacement: 12.0,
                idle_rpm: 550.0,
                redline_rpm: 2300.0,
                exhaust_length: 5.0,
                muffler: 0.5,
                mechanical: 0.8,
                roughness: 0.4,
                turbo: 0.6,
                gear_whine: 0.3,
                diesel: 1.0,
                gears: 8,
                ..base
            },
            "moto" => Self {
                cylinders: 2,
                layout: EngineLayout::V,
                displacement: 1.1,
                idle_rpm: 1000.0,
                redline_rpm: 9000.0,
                exhaust_length: 1.3,
                muffler: 0.3,
                intake: 0.6,
                mechanical: 0.6,
                roughness: 0.5,
                crackle: 0.4,
                gear_whine: 0.2,
                ..base
            },
            "electrique" => Self {
                layout: EngineLayout::Electrique,
                redline_rpm: 16_000.0,
                idle_rpm: 0.0,
                gear_whine: 0.5,
                gears: 1,
                ..base
            },
            _ => {
                let names: Vec<&str> = ENGINE_SOUND_PRESETS.iter().map(|p| p.0).collect();
                return Err(format!(
                    "bruit de moteur « {name} » inconnu ; connus : {}",
                    names.join(", ")
                ));
            }
        })
    }

    /// Caractère déduit d'un véhicule : puissance (kW), régime maximal, ralenti et masse (kg).
    #[must_use]
    pub fn guess(
        power_kw: f32,
        redline_rpm: f32,
        idle_rpm: f32,
        mass: f32,
        electric: bool,
    ) -> Self {
        let name = if electric {
            "electrique"
        } else if mass > 5000.0 {
            "camion"
        } else if mass < 450.0 {
            "moto"
        } else if redline_rpm < 5000.0 && power_kw < 140.0 && mass < 1900.0 {
            "diesel"
        } else if redline_rpm < 5000.0 {
            "tout_terrain"
        } else if power_kw > 420.0 && redline_rpm > 8000.0 {
            "piste"
        } else if power_kw > 260.0 && mass > 1600.0 {
            "muscle"
        } else if power_kw > 240.0 {
            "sportive"
        } else if power_kw > 200.0 && mass < 1400.0 {
            "rallye"
        } else if power_kw < 70.0 {
            "citadine"
        } else {
            "berline"
        };
        Self {
            idle_rpm,
            redline_rpm,
            ..Self::preset(name).unwrap_or_default()
        }
        .safe()
    }

    /// Moteur électrique.
    #[must_use]
    pub fn electric(&self) -> bool {
        self.layout == EngineLayout::Electrique
    }

    /// Mêmes réglages, ramenés dans leurs limites : une valeur absurde ne casse pas les oreilles.
    #[must_use]
    pub fn safe(&self) -> Self {
        let d = Self::default();
        let within = |v: f32, low: f32, high: f32, default: f32| {
            if v.is_finite() {
                v.clamp(low, high)
            } else {
                default
            }
        };
        let share = |v: f32| within(v, 0.0, 1.0, 0.0);
        let redline = within(self.redline_rpm, 1000.0, 22_000.0, d.redline_rpm);
        Self {
            cylinders: self.cylinders.clamp(1, 16),
            layout: self.layout,
            cross_plane: self.cross_plane,
            displacement: within(self.displacement, 0.05, 60.0, d.displacement),
            idle_rpm: within(self.idle_rpm, 200.0, redline * 0.6, d.idle_rpm),
            redline_rpm: redline,
            exhaust_length: within(self.exhaust_length, 0.3, 10.0, d.exhaust_length),
            muffler: share(self.muffler),
            intake: share(self.intake),
            mechanical: share(self.mechanical),
            roughness: share(self.roughness),
            turbo: share(self.turbo),
            crackle: share(self.crackle),
            gear_whine: share(self.gear_whine),
            diesel: share(self.diesel),
            gears: self.gears.clamp(1, 12),
            volume: within(self.volume, 0.0, 2.0, 1.0),
        }
    }

    /// Explosions sur deux tours : angle du vilebrequin (degrés) et rangée de chaque cylindre.
    #[must_use]
    pub fn firing(&self) -> Vec<(f32, usize)> {
        let n = self.cylinders.clamp(1, 16) as usize;
        let step = 720.0 / n as f32;
        let even = |bank: &dyn Fn(usize) -> usize| -> Vec<(f32, usize)> {
            (0..n).map(|i| (i as f32 * step, bank(i))).collect()
        };
        match self.layout {
            EngineLayout::Electrique => Vec::new(),
            // Un bicylindre en ligne moderne, calé à 270°.
            EngineLayout::EnLigne if n == 2 => vec![(0.0, 0), (270.0, 0)],
            EngineLayout::EnLigne => even(&|_| 0),
            // Un bicylindre en V à 45° : deux coups rapprochés, puis un silence.
            EngineLayout::V if n == 2 => vec![(0.0, 0), (405.0, 1)],
            // Ordre 1-8-4-3-6-5-7-2 : deux explosions de suite dans la même rangée.
            EngineLayout::V if n == 8 && self.cross_plane => {
                const BANKS: [usize; 8] = [0, 1, 1, 0, 1, 0, 0, 1];
                even(&|i| BANKS[i])
            }
            // Quatre cylindres à plat : les explosions vont par deux dans chaque rangée.
            EngineLayout::APlat if n == 4 => even(&|i| i / 2),
            EngineLayout::V | EngineLayout::APlat => even(&|i| i % 2),
        }
    }

    /// Explosions par seconde au régime `rpm`.
    #[must_use]
    pub fn firing_hz(&self, rpm: f32) -> f32 {
        rpm / 120.0 * self.cylinders as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_is_known_within_limits_and_fires_once_per_cylinder() {
        for (name, _) in ENGINE_SOUND_PRESETS {
            let s = EngineSound::preset(name).unwrap();
            if !s.electric() {
                assert_eq!(s, s.safe(), "{name}");
                let fires = s.firing();
                assert_eq!(fires.len(), s.cylinders as usize, "{name}");
                assert!(fires.windows(2).all(|w| w[0].0 < w[1].0), "{name}");
                assert!(fires.iter().all(|f| f.0 < 720.0 && f.1 < 2), "{name}");
            }
        }
        let err = EngineSound::preset("tracteur").unwrap_err();
        assert!(err.contains("muscle"), "{err}");
    }

    #[test]
    fn a_car_gets_a_sound_that_suits_it() {
        let guess = |kw, red, kg| EngineSound::guess(kw, red, 800.0, kg, false);
        assert_eq!(guess(335.0, 7000.0, 1750.0).cylinders, 8);
        assert_eq!(guess(300.0, 7600.0, 1350.0).layout, EngineLayout::APlat);
        assert_eq!(guess(52.0, 6500.0, 1000.0).cylinders, 3);
        assert!(guess(300.0, 2300.0, 12_000.0).diesel > 0.9);
        assert!(EngineSound::guess(200.0, 16_000.0, 0.0, 1900.0, true).electric());
        // Une valeur absurde est ramenée dans ses limites.
        let odd = EngineSound {
            redline_rpm: f32::NAN,
            volume: 1e9,
            cylinders: 0,
            ..EngineSound::default()
        };
        assert_eq!(odd.safe().volume, 2.0);
        assert_eq!(odd.safe().cylinders, 1);
        assert!(odd.safe().redline_rpm.is_finite());
    }
}
