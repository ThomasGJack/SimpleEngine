//! Description d'un avertisseur : quelles pièces, quelles mesures, et combien de notes.

use se_ecs::component::Component;
use serde::{Deserialize, Serialize};

/// Notes jouées ensemble au plus (un train américain en a cinq).
pub const MAX_NOTES: usize = 6;

/// Ce qui met l'air en mouvement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HornKind {
    /// Bobine, membrane et pavillon enroulé : la plupart des voitures.
    #[default]
    Escargot,
    /// Bobine et disque de métal : petites voitures, scooters.
    Disque,
    /// Air comprimé qui fait battre une membrane : camions, trains, navires.
    Air,
    /// Roue dentée contre une membrane : voitures de 1920.
    Dents,
}

impl HornKind {
    /// Nom écrit dans les scènes.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Escargot => "escargot",
            Self::Disque => "disque",
            Self::Air => "air",
            Self::Dents => "dents",
        }
    }
}

/// Une note : sa hauteur et son pavillon.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HornNote {
    /// Hauteur (Hz) ; pour `dents`, dents par seconde.
    pub hz: f32,
    /// Longueur du pavillon, déroulé (m).
    pub length: f32,
    /// Rayon de la bouche du pavillon (m).
    pub mouth: f32,
}

impl Default for HornNote {
    fn default() -> Self {
        Self {
            hz: 420.0,
            length: 0.38,
            mouth: 0.034,
        }
    }
}

/// Pièces d'un avertisseur à air. Leur taille décide du timbre : une grande membrane garde le son
/// dans le grave.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AirParts {
    /// Pression d'air (bar).
    pub pressure: f32,
    /// Masse de la membrane (kg).
    pub mass: f32,
    /// Rayon de la membrane (m).
    pub membrane: f32,
    /// Rayon de la gorge du pavillon (m).
    pub throat: f32,
    /// Appui de la membrane sur son siège (part de la pression).
    pub seat: f32,
    /// Volume de la chambre d'air (m³).
    pub cavity: f32,
    /// Passage de l'arrivée d'air (m²).
    pub inlet: f32,
    /// Temps que met l'air à arriver (s).
    pub rise: f32,
}

impl Default for AirParts {
    fn default() -> Self {
        Self {
            pressure: 5.0,
            mass: 0.1,
            membrane: 0.032,
            throat: 0.009,
            seat: 0.15,
            cavity: 25e-6,
            inlet: 5.5e-5,
            rise: 0.03,
        }
    }
}

/// Avertisseur sonore d'une entité (klaxon, trompe, sirène de navire), calculé pièce par pièce
/// pendant qu'on l'entend. Aucun fichier.
///
/// Sur un véhicule, il remplace celui que le jeu déduit ; ailleurs (port, chantier, porte), il
/// sonne tant que `sounding` est vrai.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Horn {
    /// Sorte d'avertisseur.
    pub kind: HornKind,
    /// Notes jouées ensemble (1 à [`MAX_NOTES`]).
    pub notes: Vec<HornNote>,
    /// Tension de la batterie (V), pour `escargot` et `disque` : faible, la note baisse.
    pub voltage: f32,
    /// Note propre du disque (Hz), pour `disque`.
    pub disc_hz: f32,
    /// Résonance du disque : 4 sec, 40 qui chante.
    pub disc_ring: f32,
    /// Pièces d'un avertisseur à `air`.
    pub air: AirParts,
    /// Fixé sur un véhicule : on entend aussi le rebond sur la carrosserie et sur le sol.
    pub mounted: bool,
    /// Traîne du son dehors, une fois relâché (s) ; 0 : aucune.
    pub tail: f32,
    /// Volume (0 à 2) ; 1 : le niveau calculé.
    pub volume: f32,
    /// Il sonne.
    pub sounding: bool,
}

impl Default for Horn {
    fn default() -> Self {
        Self {
            kind: HornKind::Escargot,
            notes: vec![
                HornNote::default(),
                HornNote {
                    hz: 510.0,
                    length: 0.34,
                    mouth: 0.034,
                },
            ],
            voltage: 13.0,
            disc_hz: 2950.0,
            disc_ring: 10.0,
            air: AirParts::default(),
            mounted: true,
            tail: 0.55,
            volume: 1.0,
            sounding: false,
        }
    }
}

/// Avertisseurs prêts à l'emploi : nom, et ce qu'on entend.
pub const HORN_PRESETS: [(&str, &str); 7] = [
    ("voiture", "deux escargots, deux notes"),
    ("petite_voiture", "un disque, une note claire"),
    ("scooter", "petit disque aigu"),
    ("camion", "deux trompes à air graves"),
    ("train", "cinq trompes, accord américain"),
    ("paquebot", "deux sirènes très graves, longue traîne"),
    ("ancien", "roue dentée des années 1920"),
];

fn notes(list: &[(f32, f32, f32)]) -> Vec<HornNote> {
    let note = |&(hz, length, mouth)| HornNote { hz, length, mouth };
    list.iter().map(note).collect()
}

/// Valeur saine : `v` dans les bornes, ou `other` si ce n'est pas un nombre.
fn within(v: f32, low: f32, high: f32, other: f32) -> f32 {
    if v.is_finite() {
        v.clamp(low, high)
    } else {
        other
    }
}

impl Horn {
    /// Avertisseur prêt, par son nom ([`HORN_PRESETS`]).
    ///
    /// # Errors
    /// Nom inconnu.
    pub fn preset(name: &str) -> Result<Self, String> {
        let base = Self::default();
        Ok(match name {
            "voiture" => base,
            "petite_voiture" => Self {
                kind: HornKind::Disque,
                notes: notes(&[(360.0, 0.38, 0.034)]),
                ..base
            },
            "scooter" => Self {
                kind: HornKind::Disque,
                notes: notes(&[(470.0, 0.38, 0.034)]),
                voltage: 12.0,
                disc_hz: 3500.0,
                disc_ring: 9.0,
                ..base
            },
            "camion" => Self {
                kind: HornKind::Air,
                notes: notes(&[(240.0, 0.62, 0.06), (300.0, 0.49, 0.06)]),
                ..base
            },
            "train" => Self {
                kind: HornKind::Air,
                notes: notes(&[
                    (311.0, 0.55, 0.09),
                    (370.0, 0.46, 0.09),
                    (415.0, 0.42, 0.08),
                    (494.0, 0.36, 0.075),
                    (622.0, 0.28, 0.07),
                ]),
                air: AirParts {
                    mass: 0.05,
                    throat: 0.012,
                    rise: 0.05,
                    ..AirParts::default()
                },
                ..base
            },
            "paquebot" => Self {
                kind: HornKind::Air,
                notes: notes(&[(110.0, 1.13, 0.115), (112.6, 1.11, 0.115)]),
                air: AirParts {
                    pressure: 6.7,
                    mass: 0.52,
                    membrane: 0.0563,
                    throat: 0.0293,
                    seat: 0.284,
                    cavity: 1.22e-3,
                    inlet: 3.78e-4,
                    rise: 0.02,
                },
                tail: 3.5,
                ..base
            },
            "ancien" => Self {
                kind: HornKind::Dents,
                notes: notes(&[(400.0, 0.3, 0.07)]),
                ..base
            },
            _ => {
                let names = HORN_PRESETS.map(|p| p.0).join(", ");
                return Err(format!("avertisseur « {name} » inconnu ; noms : {names}"));
            }
        })
    }

    /// Le même, avec des mesures que le calcul supporte, même si un script a écrit n'importe quoi.
    #[must_use]
    pub fn safe(&self) -> Self {
        let mut own = self.clone();
        let normal = Self::default();
        if own.notes.is_empty() {
            own.notes.push(HornNote::default());
        }
        own.notes.truncate(MAX_NOTES);
        let (low, high) = match own.kind {
            HornKind::Air => (70.0, 700.0),
            _ => (200.0, 800.0),
        };
        for n in &mut own.notes {
            n.hz = within(n.hz, low, high, 420.0);
            n.length = within(n.length, 0.12, 2.4, 0.38);
            n.mouth = within(n.mouth, 0.02, 0.25, 0.034);
        }
        own.voltage = within(own.voltage, 6.0, 15.0, normal.voltage);
        own.disc_hz = within(own.disc_hz, 1500.0, 5000.0, normal.disc_hz);
        own.disc_ring = within(own.disc_ring, 4.0, 40.0, normal.disc_ring);
        own.tail = within(own.tail, 0.0, 6.0, normal.tail);
        own.volume = within(own.volume, 0.0, 2.0, 1.0);
        let (a, d) = (&mut own.air, AirParts::default());
        a.pressure = within(a.pressure, 2.5, 9.0, d.pressure);
        a.mass = within(a.mass, 0.01, 2.0, d.mass);
        a.throat = within(a.throat, 0.005, 0.045, d.throat);
        a.membrane = within(a.membrane, a.throat + 0.01, 0.15, d.membrane);
        a.seat = within(a.seat, 0.02, 0.6, d.seat);
        a.cavity = within(a.cavity, 1e-5, 2e-3, d.cavity);
        a.inlet = within(a.inlet, 2e-5, 6e-4, d.inlet);
        a.rise = within(a.rise, 0.005, 0.3, d.rise);
        own
    }

    /// Ce qui décide du son, sans le fait de sonner ni le volume : deux avertisseurs de même
    /// `voice` partagent leur accord.
    #[must_use]
    pub(crate) fn voice(&self) -> Self {
        Self {
            sounding: false,
            volume: 1.0,
            ..self.safe()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_is_already_sane_and_survives_a_scene_file() {
        for (name, _) in HORN_PRESETS {
            let horn = Horn::preset(name).unwrap();
            assert_eq!(horn, horn.safe(), "{name}");
            let text = serde_json::to_string(&horn).unwrap();
            assert_eq!(serde_json::from_str::<Horn>(&text).unwrap(), horn, "{name}");
        }
        let wrong = Horn::preset("trompette").unwrap_err();
        assert!(wrong.contains("paquebot"), "{wrong}");
    }

    #[test]
    fn nonsense_is_brought_back_to_something_that_can_sound() {
        let horn = Horn {
            notes: vec![
                HornNote {
                    hz: f32::NAN,
                    length: -3.0,
                    mouth: f32::INFINITY,
                };
                40
            ],
            voltage: 1e9,
            ..Horn::default()
        }
        .safe();
        assert_eq!(horn.notes.len(), MAX_NOTES);
        assert_eq!(horn.voltage, 15.0);
        assert!(horn.notes.iter().all(|n| n.hz == 420.0 && n.length == 0.12));
    }
}
