//! Réglages d'un jeu de voiture : composants [`RaceGame`] et [`TrackPoint`] de la scène.
//!
//! La scène est la source de vérité : l'éditeur, le MCP et un éditeur de texte modifient les
//! mêmes valeurs, et tout le reste (route, relief, comportement) en est recalculé.

use std::collections::BTreeMap;

use se_ecs::component::Component;
use se_vehicle::{CarParams, RealCarParams, VehicleKind, VehicleParams};
use serde::{Deserialize, Serialize};

use crate::RaceError;

/// Nombre de voitures au plus sur la grille.
pub const MAX_CARS: usize = 24;
/// Nombre de points au plus sur un tracé.
pub const MAX_POINTS: usize = 64;

/// Déclare une énumération de réglage avec ses noms de fichier.
macro_rules! choices {
    ($(#[$meta:meta])* $name:ident { $($(#[$vmeta:meta])* $variant:ident = $text:literal),* $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
        pub enum $name {
            $($(#[$vmeta])* #[serde(rename = $text)] $variant,)*
        }

        impl $name {
            /// Toutes les valeurs.
            pub const ALL: &'static [Self] = &[$(Self::$variant),*];

            /// Nom dans les fichiers et le MCP.
            #[must_use]
            pub fn name(self) -> &'static str {
                match self { $(Self::$variant => $text),* }
            }

            /// Valeur d'après son nom.
            ///
            /// # Errors
            /// Message qui liste les noms connus.
            pub fn parse(text: &str) -> Result<Self, String> {
                Self::ALL.iter().copied().find(|v| v.name() == text).ok_or_else(|| {
                    format!(
                        "valeur « {text} » inconnue ; valeurs : {}",
                        Self::ALL.iter().map(|v| v.name()).collect::<Vec<_>>().join(", ")
                    )
                })
            }
        }
    };
}

choices!(
    /// Règle du jeu.
    RaceMode {
        /// Course en tours contre des adversaires.
        #[default]
        Race = "course",
        /// Seul contre le chronomètre.
        TimeTrial = "contre_la_montre",
        /// Points pour les glissades sur la piste.
        Drift = "derapage",
        /// Semer des poursuivants jusqu'à la fin du temps.
        Pursuit = "poursuite",
        /// Conduite libre, sans arrivée.
        FreeRoam = "monde_ouvert",
    }
);

choices!(
    /// Paysage autour de la route.
    Landscape {
        /// Île : plage, palmiers et mer autour.
        #[default]
        Island = "ile",
        /// Forêt vallonnée.
        Forest = "foret",
        /// Désert : dunes, rochers, cactus.
        Desert = "desert",
        /// Montagne : grands reliefs et neige en hauteur.
        Mountain = "montagne",
        /// Ville : immeubles le long de la route.
        City = "ville",
    }
);

choices!(
    /// Force des adversaires.
    Difficulty {
        /// Un débutant gagne en quelques essais.
        Easy = "facile",
        /// Course disputée.
        #[default]
        Normal = "normale",
        /// Il faut bien conduire pour gagner.
        Hard = "difficile",
    }
);

choices!(
    /// Allure d'un véhicule de course : carrosserie et moteur.
    CarStyle {
        /// Petite sportive.
        #[default]
        Sport = "sportive",
        /// Grand tourisme, basse et rapide.
        Gt = "gt",
        /// Rallye : tient bien la route, plus haute.
        Rally = "rallye",
        /// Citadine : lente et maniable.
        City = "citadine",
        /// Grosse américaine : puissante et glissante.
        Muscle = "muscle",
        /// Voiture de police.
        Police = "police",
        /// Moto routière.
        Moto = "moto",
        /// Moto sportive : la plus rapide.
        MotoSport = "moto-sport",
        /// Moto-cross : haute et légère.
        #[serde(alias = "motocross")]
        MotoCross = "moto-cross",
        /// Scooter : lent et maniable.
        Scooter = "scooter",
        /// Hors-bord de course.
        #[serde(alias = "bateau")]
        Speedboat = "hors-bord",
        /// Vedette : plus longue, plus lourde.
        Launch = "vedette",
        /// Jet-ski : petit et vif.
        #[serde(alias = "jetski")]
        JetSki = "jet-ski",
    }
);

/// Ce que l'on conduit : change la façon de tourner, et la route elle-même pour un bateau.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Family {
    /// Voiture.
    Car,
    /// Moto ou scooter.
    Bike,
    /// Bateau : le circuit est sur l'eau, balisé par des bouées.
    Boat,
}

impl CarStyle {
    /// Famille de cette allure.
    #[must_use]
    pub fn family(self) -> Family {
        match self {
            Self::Sport | Self::Gt | Self::Rally | Self::City | Self::Muscle | Self::Police => {
                Family::Car
            }
            Self::Moto | Self::MotoSport | Self::MotoCross | Self::Scooter => Family::Bike,
            Self::Speedboat | Self::Launch | Self::JetSki => Family::Boat,
        }
    }
}

choices!(
    /// Conduite.
    Handling {
        /// Facile : beaucoup d'adhérence, direction douce.
        #[default]
        Easy = "facile",
        /// Équilibrée.
        Normal = "normale",
        /// Glissante : pour les dérapages.
        Slippery = "glissante",
        /// Réaliste : pneus, suspension, freins, moteur et boîte simulés, dégâts compris.
        Realistic = "realiste",
    }
);

choices!(
    /// Ressorts et amortisseurs, autour de ceux de l'allure choisie.
    Suspension {
        /// Souple : la caisse plonge et penche davantage, avale les bosses.
        Soft = "souple",
        /// Celle de la voiture.
        #[default]
        Normal = "normale",
        /// Ferme : la caisse reste à plat, saute sur les bosses.
        Firm = "ferme",
    }
);

impl Suspension {
    fn is_normal(&self) -> bool {
        *self == Self::Normal
    }

    /// Raideur face à celle de la voiture.
    fn stiffness(self) -> f32 {
        match self {
            Self::Soft => 0.62,
            Self::Normal => 1.0,
            Self::Firm => 1.7,
        }
    }
}

/// Une voiture de la grille.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CarSpec {
    /// Nom affiché au classement.
    pub name: String,
    /// Carrosserie et moteur.
    pub style: CarStyle,
    /// Couleur (`#rrggbb`).
    pub color: String,
    /// Conduite.
    pub handling: Handling,
    /// Suspension (voitures) ; absente : celle de l'allure.
    #[serde(skip_serializing_if = "Suspension::is_normal")]
    pub suspension: Suspension,
    /// Vitesse maximale (km/h) ; absente : celle du style.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_speed_kmh: Option<f32>,
    /// Réglages fins d'une voiture réaliste, posés sur ceux du style : mêmes noms que
    /// [`RealCarParams`] (`mass`, `power_kw`, `front_drive`…).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub tuning: BTreeMap<String, f32>,
    /// Modèle `.glb` du projet, à la place de la carrosserie du moteur.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Repeint ce modèle de `color`, si un de ses matériaux s'appelle « paint », « peinture » ou
    /// « carrosserie ». Mis par le choix du joueur ([`crate::garage`]), ou dans la grille pour
    /// peindre un adversaire ; sans lui, le modèle garde ses couleurs.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub paint: bool,
    /// Bruit du moteur ; absent : celui du style.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub engine_sound: Option<se_audio::EngineSound>,
    /// Bruit, fumée, poussière et traces des pneus ; absent : ceux de toutes les voitures.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tyre_effects: Option<se_vehicle::TyreEffects>,
}

impl Default for CarSpec {
    fn default() -> Self {
        Self {
            name: "Pilote".to_owned(),
            style: CarStyle::default(),
            color: "#c8161d".to_owned(),
            handling: Handling::default(),
            suspension: Suspension::default(),
            max_speed_kmh: None,
            tuning: BTreeMap::new(),
            model: None,
            paint: false,
            engine_sound: None,
            tyre_effects: None,
        }
    }
}

impl CarSpec {
    /// Paramètres de conduite de cette voiture.
    #[must_use]
    pub fn params(&self) -> VehicleParams {
        match self.style.family() {
            Family::Car => self.car(),
            Family::Bike | Family::Boat => {
                // Un exemple de l'atelier s'assemble toujours (test `every_ride_is_built`).
                self.built().unwrap_or_else(|| {
                    VehicleParams::default_for(if self.style.family() == Family::Bike {
                        VehicleKind::Moto
                    } else {
                        VehicleKind::Boat
                    })
                })
            }
        }
    }

    /// Moto ou bateau fait de pièces : la même physique pour toutes les conduites, plus ou
    /// moins aidée.
    fn built(&self) -> Option<VehicleParams> {
        let (words, kmh) = match self.style {
            CarStyle::Moto => ("moto", 200.0),
            CarStyle::MotoSport => ("moto sport", 260.0),
            CarStyle::MotoCross => ("moto-cross", 140.0),
            CarStyle::Scooter => ("scooter", 90.0),
            CarStyle::Speedboat => ("hors-bord", 120.0),
            CarStyle::Launch => ("bateau de 8 m", 85.0),
            CarStyle::JetSki => ("bateau de 4 m", 100.0),
            _ => return None,
        };
        let kmh = self.max_speed_kmh.unwrap_or(kmh);
        let mut plan = se_vehicle::workshop::describe(&format!("{words} {kmh:.0} km/h"))
            .ok()?
            .design;
        let (assist, grip) = match self.handling {
            Handling::Easy => (1.0, 1.25),
            Handling::Normal => (0.8, 1.1),
            Handling::Slippery => (0.6, 0.92),
            Handling::Realistic => (0.5, 1.0),
        };
        plan.assist = assist;
        for part in &mut plan.parts {
            if let Some(v) = part.settings.get_mut("grip") {
                *v *= grip;
            }
        }
        Some(VehicleParams::Built(std::sync::Arc::new(
            plan.assemble().ok()?,
        )))
    }

    fn car(&self) -> VehicleParams {
        // (km/h, accélération, frein, adhérence latérale, longueur, largeur, hauteur du centre)
        let (kmh, acceleration, brake, lateral, length, width, ride_height) = match self.style {
            CarStyle::Sport => (190.0, 7.5, 13.0, 11.0, 4.1, 1.8, 0.5),
            CarStyle::Gt => (230.0, 8.5, 14.0, 12.0, 4.5, 1.95, 0.46),
            CarStyle::Rally => (180.0, 8.0, 13.0, 11.5, 4.2, 1.85, 0.56),
            CarStyle::City => (140.0, 5.5, 11.0, 9.0, 3.7, 1.7, 0.52),
            CarStyle::Muscle => (210.0, 9.0, 12.0, 9.5, 4.8, 1.95, 0.52),
            _ => (205.0, 8.0, 13.5, 11.0, 4.7, 1.9, 0.52),
        };
        let base = CarParams {
            max_speed: self.max_speed_kmh.unwrap_or(kmh) / 3.6,
            acceleration,
            brake,
            max_lateral_accel: lateral,
            wheelbase: length * 0.6,
            track: width - 0.25,
            length,
            width,
            ride_height,
            body_lean: match self.style {
                CarStyle::Gt => 0.5,
                CarStyle::Sport => 0.65,
                CarStyle::Rally => 0.9,
                CarStyle::City => 1.25,
                CarStyle::Muscle => 1.4,
                _ => 1.0,
            } / self.suspension.stiffness(),
            ..CarParams::default()
        };
        if self.handling == Handling::Realistic {
            let real = VehicleParams::RealCar(self.real(length, width, ride_height));
            // Un réglage illisible est refusé par `RaceGame::validate`.
            return self.tuned(&real).unwrap_or(real);
        }
        VehicleParams::Car(match self.handling {
            Handling::Easy => CarParams {
                grip: 8.0,
                handbrake_grip: 1.6,
                max_lateral_accel: lateral * 1.15,
                steer_rate: 2.2,
                steer_falloff_speed: 18.0,
                ..base
            },
            Handling::Normal => CarParams {
                grip: 5.0,
                handbrake_grip: 0.9,
                steer_falloff_speed: 21.0,
                ..base
            },
            Handling::Slippery => CarParams {
                grip: 1.7,
                handbrake_grip: 0.35,
                max_lateral_accel: lateral * 1.2,
                steer_rate: 3.2,
                ..base
            },
            Handling::Realistic => base,
        })
    }

    /// Voiture réaliste de ce style, aux dimensions de sa carrosserie.
    fn real(&self, length: f32, width: f32, ride_height: f32) -> RealCarParams {
        let base = RealCarParams::default();
        let preset = |name: &str| RealCarParams::preset(name).unwrap_or(base);
        let mut p = match self.style {
            CarStyle::Gt => preset("sportive"),
            // Moins radicale qu'une grand tourisme : elle bouge davantage sur ses ressorts.
            CarStyle::Sport => RealCarParams {
                spring_front: 1.7,
                spring_rear: 1.85,
                damper_bump: 0.3,
                damper_rebound: 0.52,
                antiroll_front: 26000.0,
                antiroll_rear: 11000.0,
                suspension_travel: 0.075,
                ..preset("sportive")
            },
            CarStyle::Rally => preset("rallye"),
            CarStyle::City => preset("citadine"),
            CarStyle::Muscle => preset("muscle"),
            _ => RealCarParams {
                mass: 1650.0,
                power_kw: 190.0,
                torque_nm: 380.0,
                clutch_torque: 600.0,
                disc_front: 9.0,
                disc_rear: 6.5,
                brake_fade_temp: 380.0,
                ..base
            },
        };
        p.length = length;
        p.width = width;
        p.wheelbase = length * 0.6;
        p.track = width - 0.25;
        p.ride_height = ride_height;
        p.stiffen(self.suspension.stiffness());
        if let Some(kmh) = self.max_speed_kmh {
            // La puissance qu'il faut contre l'air croît comme le cube de la vitesse.
            for _ in 0..4 {
                let change = (kmh / 3.6 / p.top_speed().max(1.0)).clamp(0.5, 2.0);
                p.power_kw = (p.power_kw * change.powi(3)).clamp(20.0, 1200.0);
                p.torque_nm = (p.torque_nm * change.powi(2)).clamp(40.0, 1500.0);
                p.clutch_torque = p.torque_nm * 1.6;
                p.final_drive = (p.final_drive / change).clamp(1.5, 12.0);
            }
        }
        p
    }

    fn tuned(&self, real: &VehicleParams) -> Result<VehicleParams, String> {
        if self.tuning.is_empty() {
            return Ok(real.clone());
        }
        let patch = serde_json::to_value(&self.tuning).map_err(|e| e.to_string())?;
        real.merged(&patch)
    }

    /// Vérifie les réglages fins.
    ///
    /// # Errors
    /// Réglage inconnu ou hors limites, ou voiture qui n'est pas réaliste.
    fn check_tuning(&self) -> Result<(), String> {
        if self.tuning.is_empty() {
            return Ok(());
        }
        if self.handling != Handling::Realistic || self.style.family() != Family::Car {
            return Err(
                "tuning règle une voiture réaliste : ajouter handling = realiste".to_owned(),
            );
        }
        let real = VehicleParams::RealCar(RealCarParams::default());
        let tuned = self.tuned(&real)?;
        tuned.validate().map_err(|e| e.to_string())
    }

    /// Couleur en valeurs sRGB.
    ///
    /// # Errors
    /// Couleur qui n'est pas de la forme `#rrggbb`.
    pub fn rgb(&self) -> Result<[u8; 3], RaceError> {
        se_vehicle::paint::parse_color(&self.color).ok_or_else(|| {
            RaceError::Settings(format!(
                "couleur « {} » de la voiture « {} » illisible (attendu : #rrggbb)",
                self.color, self.name
            ))
        })
    }
}

/// Réglages du jeu de voiture. Une scène en contient un, sur l'entité nommée [`crate::HUD_NAME`].
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RaceGame {
    /// Titre affiché au menu.
    pub title: String,
    /// Règle du jeu.
    pub mode: RaceMode,
    /// Tours à parcourir (circuit fermé).
    pub laps: u32,
    /// Durée (s) d'une poursuite.
    pub duration: f32,
    /// Compte à rebours du départ (s).
    pub countdown: f32,
    /// Force des adversaires.
    pub difficulty: Difficulty,
    /// Force exacte (0,5 à 1), réglée par l'essai de l'IA ; absente : celle de `difficulty`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skill: Option<f32>,
    /// Voitures, dans l'ordre de la grille ; la première est celle du joueur.
    pub cars: Vec<CarSpec>,
    /// Voitures proposées au choix du joueur (`name` : nom de la voiture) ; vide : les modèles
    /// différents de la grille.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub garage: Vec<CarSpec>,
    /// Voitures de la circulation, qui roulent tranquillement.
    pub traffic: u32,
    /// Route qui revient à son départ.
    pub closed: bool,
    /// Largeur de la route (m).
    pub width: f32,
    /// Inclinaison maximale des virages (degrés).
    pub banking: f32,
    /// Glissières le long de la route.
    pub barriers: bool,
    /// Paysage.
    pub landscape: Landscape,
    /// Quantité de décor (0 : aucun, 1 : normal).
    pub decor: f32,
    /// Éclairage de nuit : lampadaires allumés le long de la route, fenêtres éclairées.
    pub lit: bool,
    /// Graine du paysage et du décor.
    pub seed: u64,
    /// Musique (`.ogg` ou `.wav` du projet), vide : aucune.
    pub music: String,
}

impl Default for RaceGame {
    fn default() -> Self {
        Self {
            title: "Course".to_owned(),
            mode: RaceMode::default(),
            laps: 3,
            duration: 120.0,
            countdown: 3.0,
            difficulty: Difficulty::default(),
            skill: None,
            cars: default_cars(8),
            garage: Vec::new(),
            traffic: 0,
            closed: true,
            width: 12.0,
            banking: 8.0,
            barriers: true,
            landscape: Landscape::default(),
            decor: 1.0,
            lit: false,
            seed: 1,
            music: String::new(),
        }
    }
}

/// Il fait nuit à cette heure (0 à 24) : la route a besoin d'éclairage.
#[must_use]
pub fn is_night(time_of_day: f32) -> bool {
    !(6.5..17.8).contains(&time_of_day)
}

/// Noms et couleurs des pilotes de la grille.
const DRIVERS: [(&str, &str); 12] = [
    ("Joueur", "#c8161d"),
    ("Léa", "#1f5fd0"),
    ("Malik", "#f2b01e"),
    ("Inès", "#1c9b57"),
    ("Hugo", "#f4f4f2"),
    ("Nora", "#7a35c4"),
    ("Sacha", "#ef6c12"),
    ("Yuki", "#17191d"),
    ("Tom", "#14a7b8"),
    ("Élise", "#e0559a"),
    ("Omar", "#8a939c"),
    ("Zoé", "#9ccc2e"),
];

/// Largeur d'un circuit sur l'eau (m) : un bateau prend plus de place pour tourner.
pub const WATER_WIDTH: f32 = 26.0;

/// `count` voitures différentes, prêtes à courir.
#[must_use]
pub fn default_cars(count: usize) -> Vec<CarSpec> {
    default_grid(count, Family::Car)
}

/// `count` véhicules d'une même famille, prêts à courir.
#[must_use]
pub fn default_grid(count: usize, family: Family) -> Vec<CarSpec> {
    let (styles, kmh): (&[CarStyle], f32) = match family {
        Family::Car => (
            &[
                CarStyle::Sport,
                CarStyle::Gt,
                CarStyle::Rally,
                CarStyle::Muscle,
            ],
            190.0,
        ),
        Family::Bike => (&[CarStyle::MotoSport, CarStyle::Moto], 200.0),
        Family::Boat => (&[CarStyle::Speedboat], 120.0),
    };
    (0..count.clamp(1, MAX_CARS))
        .map(|i| {
            let (name, color) = DRIVERS[i % DRIVERS.len()];
            CarSpec {
                name: if i < DRIVERS.len() {
                    name.to_owned()
                } else {
                    format!("{name} {}", i / DRIVERS.len() + 1)
                },
                style: styles[i % styles.len()],
                color: color.to_owned(),
                // Même moteur pour tous au départ : c'est la conduite qui décide.
                max_speed_kmh: Some(kmh),
                ..CarSpec::default()
            }
        })
        .collect()
}

impl RaceGame {
    /// Le circuit est sur l'eau : on y court en bateau.
    #[must_use]
    pub fn on_water(&self) -> bool {
        self.cars
            .first()
            .is_some_and(|c| c.style.family() == Family::Boat)
    }

    /// Les voitures sont classées entre elles (places et liste affichées).
    #[must_use]
    pub fn ranked(&self) -> bool {
        self.cars.len() > 1
            && matches!(
                self.mode,
                RaceMode::Race | RaceMode::Drift | RaceMode::TimeTrial
            )
    }

    /// Force des adversaires (0,5 à 1).
    #[must_use]
    pub fn opponent_skill(&self) -> f32 {
        self.skill.unwrap_or(match self.difficulty {
            Difficulty::Easy => 0.5,
            Difficulty::Normal => 0.72,
            Difficulty::Hard => 0.92,
        })
    }

    /// Tours comptés pour l'arrivée (une route ouverte se parcourt une fois).
    #[must_use]
    pub fn lap_count(&self) -> u32 {
        if self.closed { self.laps } else { 1 }
    }

    /// Vérifie les limites.
    ///
    /// # Errors
    /// Message qui dit le champ, sa valeur et ce qui est accepté.
    pub fn validate(&self) -> Result<(), RaceError> {
        let bad = |text: String| Err(RaceError::Settings(text));
        let range = |name: &str, v: f32, min: f32, max: f32| {
            if v.is_finite() && (min..=max).contains(&v) {
                Ok(())
            } else {
                Err(RaceError::Settings(format!(
                    "{name} = {v} hors limites ({min} à {max})"
                )))
            }
        };
        if self.cars.is_empty() || self.cars.len() > MAX_CARS {
            return bad(format!(
                "{} voitures : il en faut de 1 à {MAX_CARS}",
                self.cars.len()
            ));
        }
        if self.garage.len() > MAX_CARS {
            return bad(format!(
                "garage : {} voitures, {MAX_CARS} au plus",
                self.garage.len()
            ));
        }
        if !(1..=99).contains(&self.laps) {
            return bad(format!("laps = {} hors limites (1 à 99)", self.laps));
        }
        if self.traffic > 40 {
            return bad(format!("traffic = {} hors limites (0 à 40)", self.traffic));
        }
        range("width", self.width, 6.0, 30.0)?;
        range("banking", self.banking, 0.0, 25.0)?;
        range("duration", self.duration, 10.0, 3600.0)?;
        range("countdown", self.countdown, 0.0, 30.0)?;
        range("decor", self.decor, 0.0, 3.0)?;
        range("skill", self.opponent_skill(), 0.4, 1.0)?;
        let water = self.on_water();
        for car in self.cars.iter().chain(&self.garage) {
            if (car.style.family() == Family::Boat) != water {
                return bad(format!(
                    "« {} » ({}) ne peut pas courir avec « {} » ({}) : un circuit est sur la terre ou sur l'eau, donc des bateaux pour tous ou pour personne (race_cars avec car: \"all\")",
                    car.name,
                    car.style.name(),
                    self.cars[0].name,
                    self.cars[0].style.name(),
                ));
            }
            car.rgb()?;
            if let Some(v) = car.max_speed_kmh {
                range("max_speed_kmh", v, 40.0, 400.0)?;
            }
            if let Err(e) = car.check_tuning() {
                return bad(format!("voiture « {} » : {e}", car.name));
            }
        }
        Ok(())
    }
}

/// Point du tracé : une entité de la scène, déplaçable à la souris dans l'éditeur. La route
/// passe par les points dans l'ordre de `index` ; le départ est au premier.
#[derive(Component, Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TrackPoint {
    /// Place dans le tracé (0 : départ).
    pub index: u32,
    /// Largeur de la route ici (m) ; absente : celle du jeu.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<f32>,
    /// Inclinaison ici (degrés, positive : le bord droit est plus haut) ; absente :
    /// calculée d'après le virage.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bank: Option<f32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fine_settings_go_on_top_of_the_style() {
        let mut game = RaceGame {
            cars: vec![CarSpec {
                handling: Handling::Realistic,
                max_speed_kmh: Some(190.0),
                tuning: BTreeMap::from([
                    ("mass".to_owned(), 1350.0),
                    ("power_kw".to_owned(), 300.0),
                ]),
                ..CarSpec::default()
            }],
            ..RaceGame::default()
        };
        game.validate().unwrap();
        let VehicleParams::RealCar(p) = game.cars[0].params() else {
            panic!("voiture réaliste attendue");
        };
        assert_eq!((p.mass, p.power_kw), (1350.0, 300.0));
        let text = serde_json::to_string(&game).unwrap();
        assert_eq!(serde_json::from_str::<RaceGame>(&text).unwrap(), game);
        game.cars[0].tuning.insert("puissance".to_owned(), 1.0);
        let e = game.validate().unwrap_err().to_string();
        assert!(e.contains("puissance") && e.contains("power_kw"), "{e}");
        game.cars[0].tuning = BTreeMap::from([("mass".to_owned(), 1000.0)]);
        game.cars[0].handling = Handling::Easy;
        assert!(
            game.validate()
                .unwrap_err()
                .to_string()
                .contains("realiste")
        );
    }

    #[test]
    fn each_style_and_choice_has_its_own_suspension() {
        let lean = |style, handling, suspension| {
            let spec = CarSpec {
                style,
                handling,
                suspension,
                ..CarSpec::default()
            };
            match spec.params() {
                VehicleParams::Car(p) => p.body_springs(),
                VehicleParams::RealCar(p) => p.body_springs(),
                other => panic!("{other:?}"),
            }
        };
        for handling in [Handling::Easy, Handling::Realistic] {
            let own = |style| lean(style, handling, Suspension::Normal).roll;
            assert!(own(CarStyle::Gt) < own(CarStyle::Sport));
            assert!(own(CarStyle::Sport) < own(CarStyle::Police));
            assert!(own(CarStyle::Police) < own(CarStyle::Muscle));
            let soft = lean(CarStyle::Sport, handling, Suspension::Soft);
            let firm = lean(CarStyle::Sport, handling, Suspension::Firm);
            assert!(soft.pitch > 2.0 * firm.pitch && soft.roll > 2.0 * firm.roll);
        }
        let spec = CarSpec {
            suspension: Suspension::Firm,
            ..CarSpec::default()
        };
        let text = serde_json::to_string(&spec).unwrap();
        assert!(text.contains(r#""suspension":"ferme""#), "{text}");
        assert_eq!(serde_json::from_str::<CarSpec>(&text).unwrap(), spec);
    }

    #[test]
    fn defaults_are_valid_and_round_trip() {
        let game = RaceGame::default();
        game.validate().unwrap();
        let text = serde_json::to_string(&game).unwrap();
        assert_eq!(serde_json::from_str::<RaceGame>(&text).unwrap(), game);
        assert_eq!(game.cars.len(), 8);
    }

    #[test]
    fn errors_name_the_field_and_the_limits() {
        let mut game = RaceGame {
            width: 2.0,
            ..RaceGame::default()
        };
        assert!(game.validate().unwrap_err().to_string().contains("6 à 30"));
        game.width = 12.0;
        game.cars[1].color = "rouge".to_owned();
        let err = game.validate().unwrap_err().to_string();
        assert!(err.contains("Léa") && err.contains("#rrggbb"), "{err}");
        let err = RaceMode::parse("rallye").unwrap_err();
        assert!(err.contains("contre_la_montre"), "{err}");
    }
}
