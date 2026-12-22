//! Paramètres physiques de chaque sorte de véhicule (lus dans les `.sevehicle` et le
//! composant `Vehicle`). Tous les champs ont une valeur par défaut : `{"car": {}}` donne
//! une berline, `{"car": {"max_speed": 70}}` une voiture de sport.
//!
//! Unités : mètres, secondes, radians, m/s, m/s².
//!
//! Énumération « externally tagged » (`{"car": {…}}`) : `serde_json` (option
//! `arbitrary_precision` du workspace) ne relit pas les nombres d'une énumération à
//! étiquette interne.

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use serde::{Deserialize, Serialize};

use crate::VehicleError;
use crate::machine::{Built, Core};
use crate::real::RealCarParams;

/// Sorte de véhicule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VehicleKind {
    /// Voiture (direction type bicyclette, adhérence, dérive, suspension).
    Car,
    /// Moto (comme la voiture, avec inclinaison dans les virages).
    Moto,
    /// Bateau (flottaison, traînée, seulement sur l'eau).
    Boat,
    /// Avion (poussée, portance, traînée, tangage / roulis / lacet, décollage, atterrissage).
    Plane,
    /// Monture (cheval : allures pas / trot / galop, endurance, saut).
    Horse,
    /// Hélicoptère ou drone (phase 166).
    Helicopter,
    /// Sous-marin (phase 166).
    Submarine,
    /// Vaisseau à propulseurs (phase 166).
    Spaceship,
    /// Train, sur une voie ferrée (phase 167).
    Train,
    /// Montgolfière ou parachute (phase 169).
    Aerostat,
}

impl VehicleKind {
    /// Toutes les sortes, dans l'ordre.
    pub const ALL: [Self; 10] = [
        Self::Car,
        Self::Moto,
        Self::Boat,
        Self::Plane,
        Self::Horse,
        Self::Helicopter,
        Self::Submarine,
        Self::Spaceship,
        Self::Train,
        Self::Aerostat,
    ];

    /// Nom dans les fichiers (« car », « moto »…).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Car => "car",
            Self::Moto => "moto",
            Self::Boat => "boat",
            Self::Plane => "plane",
            Self::Horse => "horse",
            Self::Helicopter => "helicopter",
            Self::Submarine => "submarine",
            Self::Spaceship => "spaceship",
            Self::Train => "train",
            Self::Aerostat => "aerostat",
        }
    }

    /// Sorte d'après son nom.
    ///
    /// # Errors
    /// Message qui liste les sortes connues.
    pub fn parse(name: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|k| k.name() == name)
            .ok_or_else(|| {
                format!(
                    "sorte de véhicule « {name} » inconnue ; sortes : {}",
                    Self::ALL.map(Self::name).join(", ")
                )
            })
    }

    /// Nombre de places par défaut (conducteur compris).
    #[must_use]
    pub fn default_seats(self) -> usize {
        match self {
            Self::Car | Self::Boat | Self::Aerostat => 4,
            Self::Moto | Self::Plane | Self::Helicopter | Self::Submarine | Self::Spaceship => 2,
            Self::Train => 2,
            Self::Horse => 1,
        }
    }
}

macro_rules! params_struct {
    ($(#[$meta:meta])* $name:ident { $($(#[$fmeta:meta])* $field:ident : $default:expr),* $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
        #[serde(default, deny_unknown_fields)]
        pub struct $name {
            $($(#[$fmeta])* pub $field: f32,)*
        }

        impl Default for $name {
            fn default() -> Self {
                Self { $($field: $default,)* }
            }
        }

        impl $name {
            /// Noms des champs (messages d'erreur, outils MCP).
            pub const FIELDS: &'static [&'static str] = &[$(stringify!($field)),*];

            pub(crate) fn values(&self) -> Vec<(&'static str, f32)> {
                vec![$((stringify!($field), self.$field)),*]
            }
        }
    };
}

pub(crate) use params_struct;

params_struct!(
    /// Voiture.
    CarParams {
        /// Vitesse maximale en marche avant (m/s).
        max_speed: 45.0,
        /// Vitesse maximale en marche arrière (m/s).
        reverse_speed: 8.0,
        /// Accélération au démarrage (m/s²), décroît jusqu'à la vitesse maximale.
        acceleration: 6.0,
        /// Décélération du frein (m/s²).
        brake: 12.0,
        /// Décélération en roue libre (m/s²).
        rolling: 1.2,
        /// Empattement (m) : distance entre essieux, règle le rayon de braquage.
        wheelbase: 2.7,
        /// Voie (m) : écart gauche-droite des roues (roulis sur une pente).
        track: 1.6,
        /// Braquage maximal des roues (rad) à l'arrêt.
        max_steer: 0.6,
        /// Vitesse de braquage (rad/s).
        steer_rate: 2.5,
        /// Vitesse (m/s) à laquelle le braquage maximal est divisé par deux.
        steer_falloff_speed: 25.0,
        /// Adhérence latérale (1/s) : vitesse à laquelle la dérive disparaît.
        grip: 6.0,
        /// Adhérence latérale avec le frein à main (dérapage).
        handbrake_grip: 0.8,
        /// Accélération latérale maximale (m/s²) avant sous-virage.
        max_lateral_accel: 9.0,
        /// Hauteur du centre au-dessus du sol au repos (m).
        ride_height: 0.5,
        /// Raideur de la suspension (1/s²).
        suspension_stiffness: 60.0,
        /// Amortissement de la suspension (1/s).
        suspension_damping: 10.0,
        /// Longueur (m).
        length: 4.4,
        /// Largeur (m).
        width: 1.8,
        /// Profondeur d'eau (m) au-delà de laquelle le moteur est noyé.
        max_wade_depth: 0.6,
        /// Souplesse de la caisse à l'écran : 1 = berline, 0 = ne penche pas, 2 = très souple.
        /// Ne change pas la conduite.
        body_lean: 1.0,
    }
);

params_struct!(
    /// Moto : comme la voiture, plus l'inclinaison dans les virages.
    MotoParams {
        /// Vitesse maximale (m/s).
        max_speed: 50.0,
        /// Vitesse maximale en marche arrière (m/s).
        reverse_speed: 2.0,
        /// Accélération (m/s²).
        acceleration: 8.0,
        /// Freinage (m/s²).
        brake: 10.0,
        /// Roue libre (m/s²).
        rolling: 1.0,
        /// Empattement (m).
        wheelbase: 1.45,
        /// Voie (m) (une moto n'a qu'une trace : sert au roulis sur pente, petit).
        track: 0.2,
        /// Braquage maximal (rad).
        max_steer: 0.5,
        /// Vitesse de braquage (rad/s).
        steer_rate: 3.0,
        /// Vitesse de demi-braquage (m/s).
        steer_falloff_speed: 18.0,
        /// Adhérence latérale (1/s).
        grip: 7.0,
        /// Adhérence au frein (dérapage).
        handbrake_grip: 1.0,
        /// Accélération latérale maximale (m/s²).
        max_lateral_accel: 10.0,
        /// Hauteur du centre (m).
        ride_height: 0.45,
        /// Raideur de suspension (1/s²).
        suspension_stiffness: 70.0,
        /// Amortissement (1/s).
        suspension_damping: 11.0,
        /// Longueur (m).
        length: 2.1,
        /// Largeur (m).
        width: 0.8,
        /// Gué maximal (m).
        max_wade_depth: 0.4,
        /// Inclinaison maximale dans un virage (rad).
        max_lean: 0.8,
        /// Vitesse d'inclinaison (rad/s).
        lean_rate: 3.0,
    }
);

params_struct!(
    /// Bateau : flotte et avance seulement sur l'eau.
    BoatParams {
        /// Vitesse maximale (m/s).
        max_speed: 18.0,
        /// Poussée du moteur (m/s²) ; la traînée équilibre à la vitesse maximale.
        thrust: 4.0,
        /// Part de la poussée en marche arrière.
        reverse_ratio: 0.4,
        /// Amortissement latéral (1/s) : la quille empêche de glisser de côté.
        lateral_damping: 3.0,
        /// Vitesse de virage du gouvernail (rad/s) à pleine efficacité.
        turn_rate: 0.8,
        /// Vitesse (m/s) à partir de laquelle le gouvernail est pleinement efficace.
        rudder_speed: 4.0,
        /// Tirant d'eau (m) : la coque s'enfonce de cette hauteur.
        draft: 0.4,
        /// Assiette maximale en déjaugeant (rad).
        planing_pitch: 0.12,
        /// Raideur de la flottaison (1/s²).
        buoyancy: 10.0,
        /// Amortissement vertical dans l'eau (1/s).
        water_damping: 4.0,
        /// Longueur (m).
        length: 6.0,
        /// Largeur (m).
        width: 2.2,
    }
);

params_struct!(
    /// Avion léger.
    PlaneParams {
        /// Vitesse maximale (m/s) à pleine poussée, en palier.
        max_speed: 75.0,
        /// Poussée maximale (m/s²).
        max_thrust: 12.0,
        /// Vitesse (m/s) à laquelle la portance compense le poids (≈ vitesse de décollage).
        lift_speed: 32.0,
        /// Vitesse de tangage (rad/s) à pleine efficacité des gouvernes.
        pitch_rate: 0.9,
        /// Vitesse de roulis (rad/s).
        roll_rate: 1.6,
        /// Vitesse de lacet à la gouverne de direction (rad/s).
        yaw_rate: 0.35,
        /// Variation de la manette des gaz (fraction par seconde).
        throttle_rate: 0.5,
        /// Tangage maximal (rad).
        max_pitch: 0.9,
        /// Roulis maximal (rad).
        max_roll: 1.2,
        /// Amortissement de la vitesse verticale de chute (1/s).
        sink_damping: 1.5,
        /// Hauteur du centre au-dessus du sol, train sorti (m).
        gear_height: 1.2,
        /// Freins de roues (m/s²), au sol avec « arrière ».
        wheel_brake: 4.0,
        /// Résistance au roulement au sol (m/s²).
        rolling: 0.3,
        /// Virage au sol (rad/s).
        taxi_turn: 0.7,
        /// Plafond (m) : la portance s'effondre sur les 20 m au-dessus.
        ceiling: 240.0,
        /// Vitesse verticale (m/s) au-delà de laquelle l'atterrissage est un crash.
        crash_speed: 7.0,
        /// Longueur (m).
        length: 8.0,
        /// Envergure (m).
        wingspan: 10.0,
    }
);

params_struct!(
    /// Cheval (monture).
    HorseParams {
        /// Vitesse au pas (m/s).
        walk_speed: 1.7,
        /// Vitesse au trot (m/s).
        trot_speed: 4.5,
        /// Vitesse au galop (m/s).
        gallop_speed: 13.0,
        /// Vitesse en reculant (m/s).
        back_speed: 1.0,
        /// Accélération (m/s²) ; le ralentissement est deux fois plus fort.
        acceleration: 4.0,
        /// Vitesse de rotation au pas (rad/s).
        turn_rate: 1.6,
        /// Vitesse de rotation au galop (rad/s).
        gallop_turn_rate: 0.9,
        /// Endurance consommée par seconde de galop (sur 1).
        stamina_drain: 0.07,
        /// Endurance récupérée par seconde hors galop (double à l'arrêt).
        stamina_regen: 0.05,
        /// Endurance minimale pour reprendre le galop après épuisement.
        stamina_recover: 0.3,
        /// Vitesse verticale d'un saut (m/s) : 4,5 m/s ≈ 1 m de haut.
        jump_speed: 4.5,
        /// Endurance consommée par saut.
        jump_cost: 0.12,
        /// Vitesse à la nage (m/s), en eau profonde.
        swim_speed: 1.2,
        /// Profondeur (m) à partir de laquelle le cheval nage.
        swim_depth: 1.2,
        /// Longueur (m).
        length: 2.4,
        /// Hauteur de la selle (m).
        saddle_height: 1.45,
    }
);

/// Paramètres d'un véhicule, selon sa sorte : `{"car": {…}}`, `{"plane": {…}}`…
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
// 316 octets par véhicule : sans importance face à une allocation de plus.
#[allow(clippy::large_enum_variant)]
pub enum VehicleParams {
    /// Voiture « arcade ».
    Car(CarParams),
    /// Voiture réaliste, pièce par pièce (phase 118).
    RealCar(RealCarParams),
    /// Moto.
    Moto(MotoParams),
    /// Bateau.
    Boat(BoatParams),
    /// Avion.
    Plane(PlaneParams),
    /// Cheval.
    Horse(HorseParams),
    /// Véhicule fait de pièces (phase 166) : seul son plan s'enregistre.
    #[serde(with = "shared")]
    Built(Arc<Built>),
}

/// Le plan est lu puis assemblé ; le résultat se partage entre copies.
mod shared {
    use super::{Arc, Built};
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub(super) fn serialize<S: Serializer>(built: &Arc<Built>, s: S) -> Result<S::Ok, S::Error> {
        built.design.serialize(s)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Arc<Built>, D::Error> {
        Built::deserialize(d).map(Arc::new)
    }
}

impl VehicleParams {
    /// Paramètres par défaut de `kind`.
    #[must_use]
    pub fn default_for(kind: VehicleKind) -> Self {
        match kind {
            VehicleKind::Car => Self::Car(CarParams::default()),
            VehicleKind::Moto => Self::Moto(MotoParams::default()),
            VehicleKind::Boat => Self::Boat(BoatParams::default()),
            VehicleKind::Plane => Self::Plane(PlaneParams::default()),
            VehicleKind::Horse => Self::Horse(HorseParams::default()),
            VehicleKind::Helicopter => Self::from_example("helicoptere"),
            VehicleKind::Submarine => Self::from_example("sous-marin"),
            VehicleKind::Spaceship => Self::from_example("vaisseau"),
            VehicleKind::Train => Self::from_example("train"),
            VehicleKind::Aerostat => Self::from_example("montgolfiere"),
        }
    }

    /// Exemple de l'atelier, assemblé une seule fois.
    fn from_example(name: &'static str) -> Self {
        static BUILT: OnceLock<BTreeMap<&'static str, Arc<Built>>> = OnceLock::new();
        let all = BUILT.get_or_init(|| {
            crate::workshop::EXAMPLES
                .iter()
                .filter_map(|e| {
                    let built = crate::workshop::example(e.name).ok()?.assemble().ok()?;
                    Some((e.name, Arc::new(built)))
                })
                .collect()
        });
        // Tous les exemples s'assemblent (test `every_example_works`).
        all.get(name).map_or_else(
            || Self::Car(CarParams::default()),
            |b| Self::Built(b.clone()),
        )
    }

    /// Sorte.
    #[must_use]
    pub fn kind(&self) -> VehicleKind {
        match self {
            Self::Car(_) | Self::RealCar(_) => VehicleKind::Car,
            Self::Moto(_) => VehicleKind::Moto,
            Self::Boat(_) => VehicleKind::Boat,
            Self::Plane(_) => VehicleKind::Plane,
            Self::Horse(_) => VehicleKind::Horse,
            Self::Built(b) => b.family,
        }
    }

    /// Réglages de voiture réaliste, assemblée ou non.
    #[must_use]
    pub fn real_car(&self) -> Option<&RealCarParams> {
        match self {
            Self::RealCar(p) => Some(p),
            Self::Built(b) => match &b.core {
                Core::Car(p) => Some(p),
                Core::Machine(_) => None,
            },
            _ => None,
        }
    }

    /// `true` si un choc l'abîme.
    pub(crate) fn breaks(&self) -> bool {
        matches!(self, Self::RealCar(_) | Self::Built(_))
    }

    /// Véhicule fait de pièces.
    #[must_use]
    pub fn built(&self) -> Option<&Built> {
        match self {
            Self::Built(b) => Some(b),
            _ => None,
        }
    }

    /// Nom du jeu de paramètres dans les fichiers : la sorte, `real_car` ou `built`.
    #[must_use]
    pub fn tag(&self) -> &'static str {
        match self {
            Self::RealCar(_) => "real_car",
            Self::Built(_) => "built",
            _ => self.kind().name(),
        }
    }

    /// Masse (kg), conducteur compris : sert aux chocs.
    #[must_use]
    pub fn mass(&self) -> f32 {
        match self {
            Self::RealCar(p) => p.mass,
            Self::Built(b) => b.mass(),
            _ => crate::solid::mass(self.kind()),
        }
    }

    /// Noms des champs de la sorte.
    #[must_use]
    pub fn fields(&self) -> &'static [&'static str] {
        match self {
            Self::Car(_) => CarParams::FIELDS,
            Self::RealCar(_) => RealCarParams::FIELDS,
            Self::Moto(_) => MotoParams::FIELDS,
            Self::Boat(_) => BoatParams::FIELDS,
            Self::Plane(_) => PlaneParams::FIELDS,
            Self::Horse(_) => HorseParams::FIELDS,
            Self::Built(_) => &["assist", "wear", "color", "parts", "trailers"],
        }
    }

    fn values(&self) -> Vec<(&'static str, f32)> {
        match self {
            Self::Car(p) => p.values(),
            Self::RealCar(p) => p.values(),
            Self::Moto(p) => p.values(),
            Self::Boat(p) => p.values(),
            Self::Plane(p) => p.values(),
            Self::Horse(p) => p.values(),
            // Vérifiés à l'assemblage.
            Self::Built(_) => Vec::new(),
        }
    }

    /// Longueur hors tout (m), pour la portée de montée et l'espacement des bots.
    #[must_use]
    pub fn length(&self) -> f32 {
        match self {
            Self::Car(p) => p.length,
            Self::RealCar(p) => p.length,
            Self::Moto(p) => p.length,
            Self::Boat(p) => p.length,
            Self::Plane(p) => p.length,
            Self::Horse(p) => p.length,
            Self::Built(b) => b.size.z,
        }
    }

    /// Hauteur de l'origine au-dessus du sol, à l'arrêt (m).
    #[must_use]
    pub fn standing_height(&self) -> f32 {
        match self {
            Self::Car(p) => p.ride_height,
            Self::RealCar(p) => p.ride_height,
            Self::Moto(p) => p.ride_height,
            Self::Boat(_) | Self::Horse(_) => 0.0,
            Self::Plane(p) => p.gear_height,
            Self::Built(b) => b.rest(),
        }
    }

    /// Largeur (m) : côté où l'on descend.
    #[must_use]
    pub fn width(&self) -> f32 {
        match self {
            Self::Car(p) => p.width,
            Self::RealCar(p) => p.width,
            Self::Moto(p) => p.width,
            Self::Boat(p) => p.width,
            Self::Plane(p) => p.wingspan * 0.25,
            Self::Horse(_) => 0.8,
            // Les ailes et les pales passent au-dessus des gens.
            Self::Built(b) if b.flies() => b.body_width(),
            Self::Built(b) => b.size.x,
        }
    }

    /// Vitesse de pointe approximative (m/s), pour les seuils des tests et des bots.
    #[must_use]
    pub fn top_speed(&self) -> f32 {
        match self {
            Self::Car(p) => p.max_speed,
            Self::RealCar(p) => p.top_speed(),
            Self::Moto(p) => p.max_speed,
            Self::Boat(p) => p.max_speed,
            Self::Plane(p) => p.max_speed,
            Self::Horse(p) => p.gallop_speed,
            Self::Built(b) => b.top_speed(),
        }
    }

    /// Vérifie que tous les paramètres sont finis et dans des plages raisonnables.
    ///
    /// # Errors
    /// [`VehicleError::InvalidParam`] avec le nom complet (`car.max_speed`) et la plage.
    pub fn validate(&self) -> Result<(), VehicleError> {
        let kind = self.tag();
        for (name, value) in self.values() {
            // Ratios et adhérences peuvent être nuls ; les dimensions et vitesses non.
            let real = matches!(self, Self::RealCar(_)) && RealCarParams::zero_ok(name);
            let zero_ok = real
                || matches!(
                    name,
                    "handbrake_grip"
                        | "body_lean"
                        | "rolling"
                        | "reverse_speed"
                        | "reverse_ratio"
                        | "planing_pitch"
                        | "stamina_drain"
                        | "jump_cost"
                        | "jump_speed"
                        | "max_lean"
                        | "back_speed"
                        | "max_wade_depth"
                        | "yaw_rate"
                );
            let ok = value.is_finite()
                && value <= 1_000_000.0
                && if zero_ok { value >= 0.0 } else { value > 0.0 };
            if !ok {
                return Err(VehicleError::InvalidParam {
                    name: format!("{kind}.{name}"),
                    value,
                    expected: if zero_ok {
                        "nombre fini ≥ 0".into()
                    } else {
                        "nombre fini > 0".into()
                    },
                });
            }
        }
        if let Self::RealCar(p) = self
            && let Some((name, value, expected)) = p.mistake()
        {
            return Err(VehicleError::InvalidParam {
                name: format!("{kind}.{name}"),
                value,
                expected,
            });
        }
        if let Self::Plane(p) = self
            && p.lift_speed >= p.max_speed
        {
            return Err(VehicleError::InvalidParam {
                name: "plane.lift_speed".into(),
                value: p.lift_speed,
                expected: format!(
                    "inférieure à plane.max_speed ({}) sinon l'avion ne décolle jamais",
                    p.max_speed
                ),
            });
        }
        Ok(())
    }

    /// Fusionne un objet JSON partiel (`{"max_speed": 70}`) dans les paramètres actuels de
    /// la même sorte, ou remplace tout (`{"car": {…}}`).
    ///
    /// # Errors
    /// Champ inconnu (avec la liste des champs) ou valeur invalide.
    pub fn merged(&self, patch: &serde_json::Value) -> Result<Self, String> {
        if let Some(obj) = patch.as_object()
            && obj.len() == 1
            && obj
                .keys()
                .next()
                .is_some_and(|k| k == "real_car" || k == "built" || VehicleKind::parse(k).is_ok())
        {
            let full: Self = serde_json::from_value(patch.clone()).map_err(|e| e.to_string())?;
            full.validate().map_err(|e| e.to_string())?;
            return Ok(full);
        }
        let Some(patch_obj) = patch.as_object() else {
            return Err("paramètres : objet JSON attendu, ex. {\"max_speed\": 60}".into());
        };
        if let Self::Built(b) = self {
            return Ok(Self::Built(Arc::new(
                b.design.merged(patch_obj)?.assemble()?,
            )));
        }
        let mut current = serde_json::to_value(self).map_err(|e| e.to_string())?;
        let kind = self.tag();
        if let Some(inner) = current.get_mut(kind).and_then(|v| v.as_object_mut()) {
            for (key, value) in patch_obj {
                if !self.fields().contains(&key.as_str()) {
                    return Err(format!(
                        "paramètre « {key} » inconnu pour « {kind} » ; paramètres : {}",
                        self.fields().join(", ")
                    ));
                }
                inner.insert(key.clone(), value.clone());
            }
        }
        let merged: Self = serde_json::from_value(current).map_err(|e| e.to_string())?;
        merged.validate().map_err(|e| e.to_string())?;
        Ok(merged)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_defaults_and_merge() {
        let p: VehicleParams = serde_json::from_str(r#"{"car": {"max_speed": 70}}"#).unwrap();
        let VehicleParams::Car(car) = p else {
            panic!("voiture attendue")
        };
        assert_eq!(car.max_speed, 70.0);
        assert_eq!(car.wheelbase, CarParams::default().wheelbase);
        let merged = p.merged(&serde_json::json!({ "grip": 3 })).unwrap();
        let VehicleParams::Car(car) = merged else {
            panic!()
        };
        assert_eq!((car.max_speed, car.grip), (70.0, 3.0));
        let err = p.merged(&serde_json::json!({ "wings": 3 })).unwrap_err();
        assert!(err.contains("wheelbase"), "{err}");
        let err = p.merged(&serde_json::json!({ "grip": -1 })).unwrap_err();
        assert!(err.contains("car.grip"), "{err}");
        let plane = p.merged(&serde_json::json!({ "plane": {} })).unwrap();
        assert_eq!(plane.kind(), VehicleKind::Plane);
        for kind in VehicleKind::ALL {
            VehicleParams::default_for(kind).validate().unwrap();
            assert_eq!(VehicleKind::parse(kind.name()).unwrap(), kind);
        }
        assert!(VehicleKind::parse("tank").unwrap_err().contains("horse"));
    }
}
