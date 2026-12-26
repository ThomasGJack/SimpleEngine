//! Voitures qui se déforment et se cassent.
//!
//! - [`details`] : volant, aiguilles, écrans et feux, animés d'après leur nom.
//! - [`parts`] : les pièces d'un modèle, d'après les noms de ses objets.
//! - [`crush`] : la résistance de la tôle, le déroulé d'un choc, l'enfoncement.
//! - [`black_box`] : ce qu'une voiture a mesuré de ses chocs.
//! - [`trials`] : les trois chocs normalisés, comparés aux vrais essais.
//! - [`shape`] : la forme froissée, la même chez tous les joueurs.
//! - [`strike`] : ce qu'un choc plie, casse et arrache.
//! - [`step`] : les chocs du tick, le feu, les pièces tombées.
//! - [`tools`] : lire, régler, essayer, réparer (éditeur, MCP, Luau).
//!
//! Le serveur décide et réplique [`VehicleDamage`] ; chaque programme en tire la forme. Les
//! dégâts qui changent la conduite restent dans l'état de la voiture
//! ([`crate::CarState::damage`]) : le conducteur les prédit.

pub mod black_box;
pub mod crush;
pub mod details;
pub mod parts;
pub mod shape;
pub mod step;
pub mod strike;
pub mod tools;
pub mod trials;

use std::sync::{Arc, Mutex};

use glam::Vec3;
use se_command::EntityId;
use se_ecs::component::Component;
use serde::{Deserialize, Serialize};

pub use black_box::{BlackBox, Shock};
pub use details::{Axle, Detail, Gauge, Lamp, Side};
pub use parts::{Layout, Named, Parts, Role};
pub use shape::{Dent, bent, bent_normal, dents_on};

use crate::params::VehicleParams;
use crate::state::VehicleState;

/// Enfoncements gardés par véhicule ; au-delà, un nouveau choc creuse le plus proche.
pub const MAX_DENTS: usize = 16;

/// État du moteur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineTrouble {
    /// Il tourne rond.
    #[default]
    None,
    /// Radiateur ou durites percés : il fume.
    Smoke,
    /// Il brûle.
    Fire,
    /// Le feu a tout consumé.
    Burnt,
}

/// Dégâts visibles d'un véhicule, les mêmes pour tous les joueurs. Absent : intact.
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VehicleDamage {
    /// Tôle enfoncée, dans l'ordre des chocs.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub dents: Vec<Dent>,
    /// Vitres et feux cassés, mais encore là (pare-brise fissuré) ou en miettes.
    #[serde(skip_serializing_if = "Parts::is_none")]
    pub broken: Parts,
    /// Pièces qui pendent.
    #[serde(skip_serializing_if = "Parts::is_none")]
    pub loose: Parts,
    /// Pièces tombées.
    #[serde(skip_serializing_if = "Parts::is_none")]
    pub gone: Parts,
    /// Impacts sur le pare-brise, d'où partent les fissures (repère du modèle).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cracks: Vec<Vec3>,
    /// Moteur.
    pub engine: EngineTrouble,
    /// Part de l'avant et de l'arrière déjà écrasée (0 à 1), recopiée de la voiture : un autre
    /// conducteur, qui prédit son choc contre elle, la touche là où elle est vraiment.
    #[serde(skip_serializing_if = "intact")]
    pub lost: [f32; 2],
}

fn intact(lost: &[f32; 2]) -> bool {
    *lost == [0.0; 2]
}

impl VehicleDamage {
    /// Rien d'abîmé.
    #[must_use]
    pub fn is_none(&self) -> bool {
        *self == Self::default()
    }

    /// La pièce n'est plus sur le véhicule, seule ou avec celle qui la porte.
    #[must_use]
    pub fn is_gone(&self, role: Role) -> bool {
        self.gone.has(role) || role.carrier().is_some_and(|c| self.gone.has(c))
    }

    /// Enfoncements dessinables : un message ou un fichier abîmé ne casse pas l'image.
    pub fn sound_dents(&self) -> impl Iterator<Item = &Dent> {
        self.dents.iter().filter(|d| d.is_sound()).take(MAX_DENTS)
    }

    /// Répare une pièce, ou tout avec `None`.
    pub fn repair(&mut self, role: Option<Role>) {
        let Some(role) = role else {
            *self = Self::default();
            return;
        };
        for set in [&mut self.broken, &mut self.loose, &mut self.gone] {
            set.remove(role);
        }
        match role {
            Role::Body => self.dents.clear(),
            Role::Engine => self.engine = EngineTrouble::None,
            Role::Windshield => self.cracks.clear(),
            _ => {}
        }
    }
}

/// Réglages de la casse d'un véhicule. Absent : une voiture de série en acier.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VehicleShell {
    /// Le véhicule se déforme et se casse.
    pub enabled: bool,
    /// Matière de la carrosserie (bibliothèque de matériaux) : sa limite élastique donne la
    /// raideur ; une matière cassante lâche au lieu de plier.
    pub material: String,
    /// Raideur : 1 voiture de série, 3 voiture blindée, 0,3 tôle de cinéma.
    pub stiffness: f32,
    /// Tenue des pièces : 1 série, 2 deux fois plus dures à arracher, 0,5 elles volent vite.
    pub hold: f32,
    /// Les vitres et les feux se cassent.
    pub glass: bool,
    /// Le moteur peut fumer et prendre feu.
    pub fire: bool,
    /// Durée du feu (s).
    pub fire_seconds: f32,
    /// Temps que les pièces tombées restent sur la route (s).
    pub debris_seconds: f32,
}

impl Default for VehicleShell {
    fn default() -> Self {
        Self {
            enabled: true,
            material: "steel".to_owned(),
            stiffness: 1.0,
            hold: 1.0,
            glass: true,
            fire: true,
            fire_seconds: 45.0,
            debris_seconds: 90.0,
        }
    }
}

impl VehicleShell {
    /// Vérifie les réglages.
    ///
    /// # Errors
    /// Le réglage fautif, sa valeur et la plage attendue.
    pub fn validate(&self) -> Result<(), crate::VehicleError> {
        for (name, value, low, high) in [
            ("stiffness", self.stiffness, 0.05, 50.0),
            ("hold", self.hold, 0.05, 50.0),
            ("fire_seconds", self.fire_seconds, 0.0, 3600.0),
            ("debris_seconds", self.debris_seconds, 0.0, 3600.0),
        ] {
            if !(low..=high).contains(&value) {
                return Err(crate::VehicleError::InvalidParam {
                    name: name.to_owned(),
                    value,
                    expected: format!("de {low} à {high}"),
                });
            }
        }
        Ok(())
    }
}

/// Pièce tombée d'un véhicule, simulée comme un objet. `Transform3d` : son centre.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VehicleDebris {
    /// Modèle du véhicule d'où elle vient.
    pub model: String,
    /// Teinte de ce véhicule.
    pub tint: [f32; 4],
    /// Pièce, avec ce qu'elle porte encore.
    pub part: Role,
    /// Ce qui manque de ce qu'elle portait (vitre cassée, rétroviseur arraché).
    #[serde(default, skip_serializing_if = "Parts::is_none")]
    pub missing: Parts,
    /// Son centre dans le repère du modèle, tôle froissée comprise.
    pub seat: Vec3,
    /// Enfoncements qui la plient, au moment où elle est tombée ([`dents_on`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dents: Vec<Dent>,
    /// Milieu de la caisse (voir [`shape::bent`]).
    pub center: Vec3,
    /// Véhicule d'où elle vient : une réparation complète la fait disparaître.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<EntityId>,
}

/// Choc reçu par un véhicule pendant un pas, dans son repère.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Crash {
    /// Point de contact.
    pub at: Vec3,
    /// Vers où la carrosserie est poussée, unitaire.
    pub push: Vec3,
    /// Énergie que la tôle absorbe (J).
    pub energy: f32,
    /// Changement de vitesse subi (m/s).
    pub jolt: f32,
    /// Ce qui a frappé, le long de la face touchée, à gauche et à droite du contact (m).
    pub reach: (f32, f32),
    /// Bas et haut touchés (m) ; `None` : toute la hauteur.
    pub band: Option<(f32, f32)>,
    /// Vitesse d'approche (m/s) ; 0 : inconnue, `jolt` la remplace.
    pub closing: f32,
    /// Son déroulé, quand la physique l'a calculé.
    pub told: Option<Told>,
}

/// Déroulé d'un choc, vu par un véhicule.
#[derive(Debug, Clone, PartialEq)]
pub struct Told {
    /// Force et enfoncements, instant par instant.
    pub pulse: Arc<crush::Pulse>,
    /// Sa tôle, dans `pulse`.
    pub sheet: usize,
    /// Enfoncement qui reste (m), réglage `damage_rate` compris.
    pub depth: f32,
    /// Raideur de sa tôle prise par le calcul.
    pub stiffness: f32,
    /// Sa masse (kg).
    pub mass: f32,
    /// Temps entre le premier contact et la fin du pas (s).
    pub late: f32,
    /// Énergie de mouvement perdue (J), par les deux véhicules s'ils sont deux.
    pub lost: f32,
    /// Part prise par le frottement (J).
    pub rub: f32,
}

/// Chocs notés pendant un pas ([`crate::Ground::crash_log`]).
#[derive(Debug, Default)]
pub struct CrashLog(Mutex<Vec<Crash>>);

impl CrashLog {
    pub(crate) fn push(&self, crash: Crash) {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(crash);
    }

    /// Chocs notés, dans l'ordre.
    #[must_use]
    pub fn into_inner(self) -> Vec<Crash> {
        self.0
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Part de sa longueur qu'une voiture peut perdre à chaque bout.
pub(crate) const MOST_CRUSHED: f32 = 0.17;

/// Mètres d'avant et d'arrière qu'une voiture réaliste a perdus : elle touche les murs et les
/// autres d'autant plus tard. Tiré de son état, donc le même pour le conducteur qui prédit.
#[must_use]
pub fn crushed(params: &VehicleParams, state: &VehicleState) -> (f32, f32) {
    let Some(p) = params.real_car() else {
        return (0.0, 0.0);
    };
    let most = MOST_CRUSHED * p.length;
    (
        state.car.damage[0].clamp(0.0, 1.0) * most,
        state.car.damage[1].clamp(0.0, 1.0) * most,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damage_is_saved_as_short_text() {
        let mut d = VehicleDamage::default();
        assert_eq!(serde_json::to_string(&d).unwrap(), r#"{"engine":"none"}"#);
        d.loose.add(Role::Hood);
        d.gone.add(Role::DoorFl);
        d.engine = EngineTrouble::Smoke;
        let text = serde_json::to_string(&d).unwrap();
        assert!(text.contains(r#""loose":["hood"]"#), "{text}");
        assert_eq!(serde_json::from_str::<VehicleDamage>(&text).unwrap(), d);
        assert!(d.is_gone(Role::WindowFl), "la vitre part avec la portière");
        d.repair(Some(Role::DoorFl));
        assert!(!d.is_gone(Role::WindowFl) && d.loose.has(Role::Hood));
        d.repair(None);
        assert!(d.is_none());
    }

    #[test]
    fn a_bad_setting_says_what_is_expected() {
        let shell = VehicleShell {
            hold: 0.0,
            ..VehicleShell::default()
        };
        let text = shell.validate().unwrap_err().to_string();
        assert!(text.contains("hold") && text.contains("0.05"), "{text}");
    }
}
