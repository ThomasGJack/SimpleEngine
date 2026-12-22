//! Parois acoustiques (phase 129) : ce qu'une matière laisse passer et ce qu'elle renvoie, par
//! bande d'octave.

use std::sync::LazyLock;

use se_matter::{Library, Material, Property, transmission_loss_db};
use serde::Serialize;

use crate::bands::{BAND_HZ, BANDS, Bands, broadband_loss_db, from_db};

/// Perte maximale d'une paroi (dB) : au-delà, le son passe par la structure autour.
const MAX_LOSS_DB: f32 = 70.0;
/// Absorption des parois dont la matière n'a jamais été mesurée : enduit ordinaire.
const PLAIN: [f32; 7] = [0.02, 0.03, 0.04, 0.05, 0.04, 0.03, 0.02];
/// Affaiblissement à 500 Hz d'un collider sans matière connue : cloison ordinaire (dB).
pub const PLAIN_WALL_DB: f32 = 30.0;

/// Matières nommées des obstacles (`AudioOccluder.material`) : nom, matériau réel, masse
/// volumique (kg/m³), absorption de surface de 125 Hz à 8 kHz (Vorländer, « Auralization »,
/// par la bibliothèque de matériaux).
const NAMED: [(&str, &str, f32, [f32; 7]); 6] = [
    (
        "cloth",
        "cotton_curtain",
        15.0,
        [0.3, 0.45, 0.65, 0.56, 0.59, 0.71, 0.71],
    ),
    (
        "glass",
        "glass",
        2400.0,
        [0.08, 0.04, 0.03, 0.03, 0.02, 0.02, 0.02],
    ),
    (
        "wood",
        "wood_oak_white_white",
        700.0,
        [0.18, 0.12, 0.1, 0.09, 0.08, 0.07, 0.07],
    ),
    (
        "door",
        "wood_oak_white_white",
        300.0,
        [0.18, 0.12, 0.1, 0.09, 0.08, 0.07, 0.07],
    ),
    (
        "brick",
        "brick",
        1920.0,
        [0.01, 0.01, 0.02, 0.02, 0.02, 0.02, 0.02],
    ),
    (
        "concrete",
        "concrete",
        2300.0,
        [0.02, 0.03, 0.03, 0.03, 0.04, 0.07, 0.07],
    ),
];

/// Épaisseur d'une porte (m), même si son obstacle est plus épais. Avec 300 kg/m³ en moyenne,
/// c'est une porte intérieure courante : deux parements de bois sur une âme creuse, 12 kg/m².
const DOOR_PANEL: f32 = 0.04;
/// Jour sous une porte ordinaire (m).
pub const DOOR_GAP: f32 = 0.002;

/// Une paroi : perte à la traversée et part absorbée par sa surface.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Surface {
    /// Affaiblissement à la traversée (dB) par bande.
    pub loss_db: Bands,
    /// Part de l'énergie absorbée à chaque rebond (0 à 1) par bande.
    pub absorption: Bands,
}

/// 63 Hz et 8 kHz manquent souvent : on garde la mesure voisine.
fn spread(measured: &[f32]) -> Bands {
    let last = measured.last().copied().unwrap_or(0.05);
    std::array::from_fn(|b| {
        let i = b.saturating_sub(1);
        measured.get(i).copied().unwrap_or(last).clamp(0.005, 1.0)
    })
}

/// Loi de masse par bande.
fn mass_law(density: f32, thickness: f32) -> Bands {
    let mass = f64::from(density * thickness);
    BAND_HZ.map(|hz| {
        #[allow(clippy::cast_possible_truncation)]
        let loss = transmission_loss_db(mass, f64::from(hz)) as f32;
        loss.min(MAX_LOSS_DB)
    })
}

impl Surface {
    /// Matière nommée d'un `AudioOccluder` (`brick`, `wood`, `door`…), d'épaisseur `thickness` ;
    /// `None` si le nom est inconnu ou si la matière laisse tout passer (`open`).
    #[must_use]
    pub fn named(name: &str, thickness: f32) -> Option<Self> {
        let (_, _, density, absorption) = NAMED.iter().find(|(n, ..)| *n == name)?;
        let thickness = if name == "door" {
            thickness.min(DOOR_PANEL)
        } else {
            thickness
        };
        Some(Self {
            loss_db: mass_law(*density, thickness),
            absorption: spread(absorption),
        })
    }

    /// Matériau réel (phase 152) d'épaisseur `thickness`.
    #[must_use]
    pub fn real(library: &Library, material: &Material, thickness: f32) -> Self {
        let measured = material.sound_absorption.as_ref().or_else(|| {
            // Jamais mesuré : celui de la matière générale la plus proche (« chêne » → « bois »),
            // sinon un matériau mesuré de la même famille.
            material
                .tags
                .iter()
                .find_map(|t| library.material(t).ok()?.sound_absorption.as_ref())
        });
        #[allow(clippy::cast_possible_truncation)]
        let density = material.value(Property::Density).unwrap_or(700.0) as f32;
        Self {
            loss_db: mass_law(density, thickness),
            absorption: measured.map_or_else(|| spread(&PLAIN), |m| spread(&m.value)),
        }
    }

    /// Paroi qui bloque la part `absorption` du son (réglage direct d'un `AudioOccluder`),
    /// toutes bandes réunies, avec la pente de la loi de masse : 6 dB de plus par octave.
    #[must_use]
    pub fn blocking(absorption: f32) -> Self {
        Self::losing(-20.0 * (1.0 - absorption.clamp(0.0, 0.9999)).log10())
    }

    /// Cloison dont on ne sait rien.
    #[must_use]
    pub fn plain() -> Self {
        Self::losing(PLAIN_WALL_DB)
    }

    /// Paroi qui retire `loss` dB à un bruit ordinaire.
    fn losing(loss: f32) -> Self {
        Self {
            loss_db: if loss <= 0.0 {
                [0.0; BANDS]
            } else {
                sloped(at_500(loss))
            },
            absorption: spread(&PLAIN),
        }
    }

    /// Ajoute une fente qui occupe la part `share` de la paroi (jour sous une porte) : ce qui
    /// passe par la fente s'ajoute, en énergie, à ce qui traverse la matière.
    #[must_use]
    pub fn with_leak(mut self, share: f32) -> Self {
        let share = share.clamp(0.0, 1.0);
        if share > 0.0 {
            for loss in &mut self.loss_db {
                let through = from_db(-*loss).powi(2) * (1.0 - share) + share;
                *loss = -10.0 * through.log10();
            }
        }
        self
    }

    /// Part du son (amplitude) qui traverse, par bande.
    #[must_use]
    pub fn transmission(&self) -> Bands {
        self.loss_db.map(|db| from_db(-db))
    }

    /// Absorption « à l'ancienne » : 0 = laisse tout passer, 1 = bloque tout.
    #[must_use]
    pub fn blocked_share(&self) -> f32 {
        1.0 - from_db(-broadband_loss_db(&self.loss_db))
    }
}

const _: () = assert!(BANDS == 8);

/// Loi de masse qui vaut `loss` dB à 500 Hz.
fn sloped(loss: f32) -> Bands {
    BAND_HZ.map(|hz| (loss + 20.0 * (hz / 500.0).log10()).clamp(0.0, MAX_LOSS_DB))
}

/// Perte à 500 Hz d'une paroi en loi de masse qui retire `loss` dB toutes bandes réunies.
fn at_500(loss: f32) -> f32 {
    /// Perte globale, de −20 à 70 dB à 500 Hz, par pas de 1 dB.
    static TABLE: LazyLock<[f32; 91]> = LazyLock::new(|| {
        #[allow(clippy::cast_precision_loss)]
        std::array::from_fn(|i| broadband_loss_db(&sloped(i as f32 - 20.0)))
    });
    let above = TABLE.partition_point(|t| *t < loss).clamp(1, 90);
    let (low, high) = (TABLE[above - 1], TABLE[above]);
    let part = if high > low {
        ((loss - low) / (high - low)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    #[allow(clippy::cast_precision_loss)]
    let first = above as f32 - 21.0;
    first + part
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_materials_match_the_real_library() {
        let library = Library::builtin().unwrap();
        for (name, real, density, absorption) in NAMED {
            let m = library.material(real).unwrap();
            let measured = m
                .sound_absorption
                .as_ref()
                .unwrap_or_else(|| panic!("{real}"));
            assert_eq!(&measured.value[..6], &absorption[..6], "{name}");
            // Rideau : étoffe lâche ; porte : âme creuse ; les autres sont pleins.
            if !matches!(name, "cloth" | "door") {
                let d = m.value(Property::Density).unwrap() as f32;
                assert!((d / density - 1.0).abs() < 0.12, "{name} : {d} kg/m³");
            }
        }
    }

    #[test]
    fn a_wooden_door_mostly_kills_the_treble() {
        let door = Surface::named("door", 0.2).unwrap();
        // Loi de masse à la main : 20 log₁₀(500 × 12) − 47.
        assert!((door.loss_db[3] - 28.56).abs() < 0.1, "{:?}", door.loss_db);
        assert!(door.loss_db[6] - door.loss_db[1] > 25.0);
        let leaky = door.with_leak(DOOR_GAP / 2.1);
        assert!(leaky.loss_db[6] < 31.0 && leaky.loss_db[6] > 28.0);
        assert!(leaky.loss_db[1] < 17.0, "{:?}", leaky.loss_db);
        assert_eq!(Surface::named("lava", 0.2), None);
    }

    #[test]
    fn a_real_material_uses_its_own_mass_and_absorption() {
        let library = Library::builtin().unwrap();
        let brick = Surface::real(library, library.material("brick").unwrap(), 0.2);
        let glass = Surface::real(library, library.material("glass").unwrap(), 0.004);
        assert!(brick.loss_db[3] > glass.loss_db[3] + 25.0);
        // Le béton cellulaire n'a pas de mesure d'absorption : il prend celle d'un voisin.
        for m in library.materials() {
            let s = Surface::real(library, m, 0.1);
            assert!(
                s.absorption.iter().all(|a| (0.0..=1.0).contains(a)),
                "{}",
                m.id
            );
        }
    }
}
