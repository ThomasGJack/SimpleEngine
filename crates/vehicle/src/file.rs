//! Types de véhicules `.sevehicle` (TOML versionné) : l'IA en crée de nouveaux sans code.
//!
//! ```toml
//! version = 1
//! name = "sportive"
//! model = "models/vehicles/car.glb"
//! seats = 2
//!
//! [params.car]
//! max_speed = 70.0
//! grip = 8.0
//! ```

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::VehicleError;
use crate::cabin::Cabin;
use crate::components::Vehicle;
use crate::params::{VehicleKind, VehicleParams};
use crate::real::RealCarParams;

/// Version du format `.sevehicle`. 2 (phase 166) ajoute les véhicules faits de pièces
/// (`[params.built]`) ; les fichiers de version 1 s'ouvrent sans changement.
pub const VEHICLE_TYPE_VERSION: u32 = 2;
/// Extension des types de véhicules.
pub const VEHICLE_TYPE_EXTENSION: &str = "sevehicle";

/// Un type de véhicule réutilisable.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VehicleType {
    /// Version du format.
    pub version: u32,
    /// Nom (identifiant du type).
    pub name: String,
    /// Modèle `.glb` (relatif au dossier assets), sinon le modèle par défaut de la sorte.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Places, conducteur compris (0 = valeur par défaut de la sorte).
    #[serde(default)]
    pub seats: u8,
    /// Habitacle (`[cabin]`), quand le calcul ne tombe pas juste sur le modèle.
    #[serde(default, skip_serializing_if = "Cabin::is_default")]
    pub cabin: Cabin,
    /// Paramètres physiques (`[params.car]`, `[params.plane]`…).
    pub params: VehicleParams,
}

impl VehicleType {
    /// Type par défaut de `kind`.
    #[must_use]
    pub fn builtin(kind: VehicleKind) -> Self {
        Self {
            version: VEHICLE_TYPE_VERSION,
            name: kind.name().to_owned(),
            model: Some(default_model_path(kind)),
            seats: 0,
            cabin: Cabin::default(),
            params: VehicleParams::default_for(kind),
        }
    }

    /// Voiture réaliste prête à l'emploi (`berline`, `camion`…, voir [`crate::PRESETS`]).
    ///
    /// # Errors
    /// Nom inconnu : le message liste les modèles.
    pub fn preset(name: &str) -> Result<Self, String> {
        Ok(Self {
            version: VEHICLE_TYPE_VERSION,
            name: name.to_owned(),
            model: Some(format!("models/vehicles/{name}.glb")),
            seats: 0,
            cabin: Cabin::default(),
            params: VehicleParams::RealCar(RealCarParams::preset(name)?),
        })
    }

    /// Modèle `.glb` dessiné par le moteur quand le fichier n'existe pas.
    #[must_use]
    pub fn default_glb(&self) -> Vec<u8> {
        match &self.params {
            VehicleParams::RealCar(p) => crate::models::real_car_glb(&self.name, p),
            VehicleParams::Built(b) => crate::workshop::glb(&self.name, &b.design),
            other => crate::models::kind_glb(other.kind()),
        }
    }

    /// Lit un `.sevehicle` en texte. `origin` sert aux messages.
    ///
    /// # Errors
    /// TOML invalide, version inconnue, paramètres hors limites.
    pub fn from_toml(text: &str, origin: &str) -> Result<Self, VehicleError> {
        let value: toml::Value = toml::from_str(text).map_err(|e| VehicleError::File {
            path: origin.to_owned(),
            reason: e.to_string(),
        })?;
        let version = value
            .get("version")
            .and_then(toml::Value::as_integer)
            .unwrap_or(0);
        if !(1..=i64::from(VEHICLE_TYPE_VERSION)).contains(&version) {
            return Err(VehicleError::Version {
                path: origin.to_owned(),
                found: u32::try_from(version).unwrap_or(0),
                expected: VEHICLE_TYPE_VERSION,
            });
        }
        let mut ty: Self = value
            .try_into()
            .map_err(|e: toml::de::Error| VehicleError::File {
                path: origin.to_owned(),
                reason: format!(
                    "{e} (sortes : {} ; ex. [params.car] max_speed = 60.0)",
                    VehicleKind::ALL.map(VehicleKind::name).join(", ")
                ),
            })?;
        ty.version = VEHICLE_TYPE_VERSION;
        ty.params.validate()?;
        ty.cabin.validate()?;
        Ok(ty)
    }

    /// Lit un fichier `.sevehicle`.
    ///
    /// # Errors
    /// Fichier absent ou invalide.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, VehicleError> {
        let path = path.as_ref();
        let origin = path.display().to_string();
        let text = std::fs::read_to_string(path).map_err(|e| VehicleError::File {
            path: origin.clone(),
            reason: e.to_string(),
        })?;
        Self::from_toml(&text, &origin)
    }

    /// Texte TOML.
    #[must_use]
    pub fn to_toml(&self) -> String {
        toml::to_string_pretty(self).unwrap_or_default()
    }

    /// Composant `Vehicle` correspondant.
    #[must_use]
    pub fn component(&self) -> Vehicle {
        Vehicle {
            type_name: self.name.clone(),
            params: self.params.clone(),
            seats: self.seats,
            cabin: self.cabin.clone(),
        }
    }
}

/// Chemin du modèle par défaut d'une sorte (relatif au dossier assets).
#[must_use]
pub fn default_model_path(kind: VehicleKind) -> String {
    format!("models/vehicles/{}.glb", kind.name())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toml_round_trip_and_errors() {
        let text =
            "version = 1\nname = \"sportive\"\nseats = 2\n\n[params.car]\nmax_speed = 70.0\n";
        let ty = VehicleType::from_toml(text, "sportive.sevehicle").unwrap();
        assert_eq!(ty.params.kind(), VehicleKind::Car);
        assert_eq!(ty.component().seat_count(), 2);
        let back = VehicleType::from_toml(&ty.to_toml(), "x").unwrap();
        assert_eq!(back, ty);
        for kind in VehicleKind::ALL {
            let b = VehicleType::builtin(kind);
            assert_eq!(VehicleType::from_toml(&b.to_toml(), "b").unwrap(), b);
        }
        let err =
            VehicleType::from_toml("version = 9\nname = \"x\"\n[params.car]\n", "x").unwrap_err();
        assert!(err.to_string().contains("version 9"), "{err}");
        let err =
            VehicleType::from_toml("version = 1\nname = \"x\"\n[params.tank]\n", "x").unwrap_err();
        assert!(err.to_string().contains("horse"), "{err}");
        let err = VehicleType::from_toml(
            "version = 1\nname = \"x\"\n[params.car]\ngrip = -2.0\n",
            "x",
        )
        .unwrap_err();
        assert!(err.to_string().contains("car.grip"), "{err}");
    }
}
