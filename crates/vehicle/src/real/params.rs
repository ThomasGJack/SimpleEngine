//! Réglages d'une voiture réaliste, en unités réelles. Tout a une valeur par défaut : une
//! berline à traction de 1 400 kg et 110 kW.

use serde::{Deserialize, Serialize};

use super::engine::{RPM, full_torque, gear_count, gears, total_ratio};
use crate::params::{CarParams, params_struct};
use crate::physics::GRAVITY;

/// Masse volumique de l'air (kg/m³).
pub const AIR_DENSITY: f32 = 1.225;

params_struct!(
    /// Voiture ou camion à quatre roues, simulé pièce par pièce.
    RealCarParams {
        /// Masse en ordre de marche, sans le carburant (kg).
        mass: 1400.0,
        /// Contenance du réservoir (L), ou de la batterie (kWh) en électrique.
        fuel_capacity: 50.0,
        /// Consommation du moteur (g de carburant par kWh fourni).
        fuel_consumption: 270.0,
        /// Longueur (m).
        length: 4.4,
        /// Largeur (m).
        width: 1.8,
        /// Hauteur (m).
        height: 1.45,
        /// Empattement (m).
        wheelbase: 2.7,
        /// Voie (m).
        track: 1.55,
        /// Hauteur du centre du modèle au-dessus du sol au repos (m).
        ride_height: 0.5,
        /// Hauteur du centre de gravité au-dessus du sol (m).
        cg_height: 0.53,
        /// Part du poids sur l'avant à l'arrêt.
        front_weight: 0.6,
        /// Rayon des roues (m).
        wheel_radius: 0.32,
        /// Inertie d'une roue (kg·m²).
        wheel_inertia: 1.1,
        /// Inertie de tangage (kg·m²) ; 0 = celle d'une boîte des dimensions de la voiture.
        inertia_pitch: 0.0,
        /// Inertie de lacet (kg·m²) ; 0 = celle d'une boîte.
        inertia_yaw: 0.0,
        /// Inertie de roulis (kg·m²) ; 0 = celle d'une boîte.
        inertia_roll: 0.0,
        /// Braquage maximal (rad).
        max_steer: 0.6,
        /// Vitesse de braquage (rad/s).
        steer_rate: 1.6,
        /// Écart de braquage des deux roues avant : 1 = Ackermann, 0 = parallèle.
        ackermann: 1.0,
        /// Aide au clavier : 1 = braquage limité à ce que les pneus tiennent, 0 = libre.
        steer_help: 1.0,
        /// Part de la meilleure dérive des pneus que l'aide au clavier va chercher en virage :
        /// 1 = toute l'adhérence, 0,6 = virage appuyé qui garde une réserve.
        steer_reach: 1.0,
        /// Fréquence de la suspension avant (Hz) : raideur des ressorts.
        spring_front: 1.4,
        /// Fréquence de la suspension arrière (Hz).
        spring_rear: 1.55,
        /// Amortissement en compression (1 = critique).
        damper_bump: 0.25,
        /// Amortissement en détente (1 = critique).
        damper_rebound: 0.45,
        /// Barre antiroulis avant (N par mètre d'écart entre les roues).
        antiroll_front: 22000.0,
        /// Barre antiroulis arrière (N par mètre d'écart).
        antiroll_rear: 12000.0,
        /// Débattement avant la butée (m).
        suspension_travel: 0.09,
        /// Carrossage avant (degrés, positif = haut de la roue vers l'intérieur).
        camber_front: 0.8,
        /// Carrossage arrière (degrés).
        camber_rear: 1.2,
        /// Part du roulis compensée par la géométrie des trains (0 à 1).
        camber_gain: 0.35,
        /// Pincement avant (degrés).
        toe_front: 0.05,
        /// Pincement arrière (degrés).
        toe_rear: 0.1,
        /// Adhérence des pneus sur asphalte sec, à chaud.
        tyre_grip: 1.0,
        /// Gomme : 0 dure (dure longtemps), 1 tendre (s'use vite).
        tyre_softness: 0.4,
        /// Part de gomme hiver (0 à 1) : mord la neige et la glace.
        tyre_winter: 0.0,
        /// Pression à froid (bar).
        tyre_pressure: 2.4,
        /// Pression à froid prévue par le constructeur (bar) : la meilleure adhérence.
        tyre_best_pressure: 2.4,
        /// Température de meilleure adhérence (°C).
        tyre_best_temp: 65.0,
        /// Écart de température (°C) qui coûte 4 % d'adhérence.
        tyre_temp_range: 50.0,
        /// Dérive au maximum d'adhérence (rad).
        tyre_peak_angle: 0.13,
        /// Glissement au maximum d'adhérence (0,1 = 10 %).
        tyre_peak_ratio: 0.1,
        /// Vitesse d'usure (1 = normale, 0 = aucune).
        tyre_wear_rate: 1.0,
        /// 1 = pneu mesuré : chaleur en surface et au cœur, usure bande par bande, raideur et
        /// adhérence de mesures publiées ; 0 = pneu d'origine. Le pneu mesuré ignore
        /// `tyre_best_temp` et `tyre_temp_range`.
        tyre_measured: 0.0,
        /// Charge maximale d'un pneu mesuré (N) ; 0 = déduite du poids de la voiture.
        tyre_max_load: 0.0,
        /// Résistance au roulement.
        rolling_resistance: 0.011,
        /// Freinage maximal à froid, en multiple de la gravité.
        brake_force: 1.35,
        /// Part du freinage sur l'avant.
        brake_bias: 0.7,
        /// Masse d'un disque avant (kg).
        disc_front: 6.5,
        /// Masse d'un disque ou d'un tambour arrière (kg).
        disc_rear: 4.0,
        /// Température (°C) où les freins commencent à perdre de leur force.
        brake_fade_temp: 280.0,
        /// 1 = tambours à l'arrière (refroidissent mal), 0 = disques.
        drum_rear: 0.0,
        /// Antiblocage : 1 = actif, 0 = absent.
        abs: 1.0,
        /// Antipatinage : 1 = actif, 0 = absent.
        traction_control: 1.0,
        /// Correcteur de trajectoire : 1 = actif, 0 = absent.
        stability_control: 1.0,
        /// 1 = moteur électrique, 0 = thermique.
        electric: 0.0,
        /// Puissance maximale (kW).
        power_kw: 110.0,
        /// Régime de puissance maximale (tr/min).
        power_rpm: 5500.0,
        /// Couple maximal (N·m).
        torque_nm: 230.0,
        /// Régime de couple maximal (tr/min).
        torque_rpm: 2500.0,
        /// Couple disponible au ralenti, en part du couple maximal.
        torque_idle: 0.65,
        /// Régime (tr/min) que tient le moteur au départ, pleins gaz, tant que l'embrayage patine ;
        /// 0 = près du couple maximal.
        launch_rpm: 0.0,
        /// Ralenti (tr/min).
        idle_rpm: 800.0,
        /// Régime maximal (tr/min).
        redline_rpm: 6500.0,
        /// Inertie du moteur (kg·m²).
        engine_inertia: 0.18,
        /// Frein moteur au régime maximal (N·m).
        engine_brake: 45.0,
        /// Couple que l'embrayage transmet au plus (N·m).
        clutch_torque: 400.0,
        /// 1 = après un passage de rapport, le moteur encore lancé rend son élan aux roues par
        /// l'embrayage ; 0 = il prend leur régime d'un coup.
        flywheel: 0.0,
        /// Durée d'un passage de vitesse (s).
        shift_time: 0.2,
        /// Première.
        gear_1: 3.6,
        /// Deuxième (0 = pas de rapport, comme les suivantes).
        gear_2: 2.05,
        /// Troisième.
        gear_3: 1.38,
        /// Quatrième.
        gear_4: 1.03,
        /// Cinquième.
        gear_5: 0.82,
        /// Sixième.
        gear_6: 0.68,
        /// Septième.
        gear_7: 0.0,
        /// Huitième.
        gear_8: 0.0,
        /// Marche arrière.
        reverse_gear: 3.4,
        /// Démultiplication du pont.
        final_drive: 3.9,
        /// Rendement de la transmission.
        driveline_efficiency: 0.92,
        /// Part du couple aux roues avant : 1 traction, 0 propulsion, 0,4 quatre roues motrices.
        front_drive: 1.0,
        /// Différentiels : 0 libre, 0,3 à glissement limité, 1 bloqué.
        diff_lock: 0.0,
        /// Surface de traînée Cx × S (m²).
        drag_area: 0.65,
        /// Appui aérodynamique avant (m²).
        downforce_front: 0.0,
        /// Appui aérodynamique arrière (m²).
        downforce_rear: 0.0,
        /// Profondeur d'eau (m) qui noie le moteur.
        max_wade_depth: 0.5,
        /// Dégâts des chocs (1 = réalistes, 0 = aucun).
        damage_rate: 1.0,
        /// Longueur de l'avant (m), du pare-chocs au tablier : ce qui s'écrase dans un choc.
        /// 0 = déduite de la longueur.
        front_length: 0.0,
        /// Conduite : 0 = réaliste, 1 = arcade, entre les deux = mélange des deux.
        arcade: 0.0,
    }
);

/// Modèles prêts à l'emploi : nom et description.
pub const PRESETS: [(&str, &str); 10] = [
    ("berline", "traction de 1 400 kg, 110 kW"),
    ("citadine", "petite traction de 1 000 kg, tambours arrière"),
    (
        "sportive",
        "propulsion de 1 350 kg, 300 kW, pneus tendres et appui",
    ),
    ("muscle", "propulsion lourde de 1 750 kg, gros couple"),
    ("rallye", "quatre roues motrices, longs débattements"),
    ("tout_terrain", "4x4 haut de 2 100 kg, pneus mixtes"),
    ("electrique", "quatre roues motrices, couple immédiat"),
    (
        "piste",
        "voiture de course légère, pneus lisses, sans aides",
    ),
    ("camion", "porteur de 12 tonnes, huit rapports"),
    (
        "propulsion",
        "berline à propulsion de 1 250 kg, 2,0 L, cinq rapports, comparée à la voiture de référence",
    ),
];

impl RealCarParams {
    /// La même voiture, aides à la conduite coupées : ni électronique, ni volant qui se retient et
    /// contre-braque à la place du conducteur.
    #[must_use]
    pub fn without_aids(&self) -> Self {
        Self {
            abs: 0.0,
            traction_control: 0.0,
            stability_control: 0.0,
            steer_help: 0.0,
            ..*self
        }
    }

    /// Pneus mesurés (phase 207) ?
    #[must_use]
    pub fn has_measured_tyres(&self) -> bool {
        self.tyre_measured > 0.5
    }

    /// Régime tenu au départ, pleins gaz, pendant que l'embrayage patine (tr/min).
    #[must_use]
    pub fn launch_rpm(&self) -> f32 {
        if self.launch_rpm > 0.0 {
            self.launch_rpm
        } else {
            self.idle_rpm + 0.9 * (self.torque_rpm - self.idle_rpm)
        }
    }

    /// Poids lourd : la cabine est à l'avant, haute, et le reste est une caisse.
    #[must_use]
    pub fn is_truck(&self) -> bool {
        self.mass > 6000.0
    }

    /// Modèle prêt à l'emploi.
    ///
    /// # Errors
    /// Message qui liste les modèles.
    pub fn preset(name: &str) -> Result<Self, String> {
        let base = Self::default();
        Ok(match name {
            "berline" => base,
            "citadine" => Self {
                mass: 1000.0,
                front_length: 0.95,
                fuel_capacity: 40.0,
                length: 3.8,
                width: 1.68,
                height: 1.48,
                wheelbase: 2.45,
                track: 1.45,
                front_weight: 0.62,
                wheel_radius: 0.29,
                wheel_inertia: 0.7,
                antiroll_front: 14000.0,
                antiroll_rear: 7000.0,
                brake_force: 1.2,
                disc_front: 4.5,
                disc_rear: 4.0,
                drum_rear: 1.0,
                power_kw: 52.0,
                power_rpm: 5500.0,
                torque_nm: 105.0,
                torque_rpm: 3500.0,
                engine_inertia: 0.1,
                engine_brake: 25.0,
                clutch_torque: 180.0,
                gear_6: 0.0,
                drag_area: 0.62,
                ..base
            },
            "sportive" => Self {
                mass: 1350.0,
                fuel_capacity: 65.0,
                length: 4.4,
                width: 1.88,
                height: 1.25,
                wheelbase: 2.5,
                track: 1.6,
                ride_height: 0.45,
                cg_height: 0.45,
                front_weight: 0.42,
                wheel_radius: 0.34,
                wheel_inertia: 1.3,
                steer_rate: 2.0,
                spring_front: 2.0,
                spring_rear: 2.2,
                damper_bump: 0.35,
                damper_rebound: 0.6,
                antiroll_front: 32000.0,
                antiroll_rear: 14000.0,
                suspension_travel: 0.06,
                camber_front: 1.5,
                camber_rear: 1.8,
                camber_gain: 0.5,
                tyre_grip: 1.15,
                tyre_softness: 0.7,
                tyre_best_temp: 80.0,
                tyre_peak_angle: 0.11,
                brake_force: 1.6,
                brake_bias: 0.6,
                disc_front: 10.0,
                disc_rear: 8.0,
                brake_fade_temp: 450.0,
                power_kw: 300.0,
                power_rpm: 6800.0,
                torque_nm: 480.0,
                torque_rpm: 4500.0,
                redline_rpm: 7600.0,
                engine_inertia: 0.16,
                engine_brake: 70.0,
                clutch_torque: 750.0,
                shift_time: 0.08,
                gear_1: 3.7,
                gear_2: 2.35,
                gear_3: 1.7,
                gear_4: 1.3,
                gear_5: 1.05,
                gear_6: 0.88,
                gear_7: 0.72,
                final_drive: 3.45,
                front_drive: 0.0,
                diff_lock: 0.35,
                drag_area: 0.66,
                downforce_front: 0.15,
                downforce_rear: 0.35,
                ..base
            },
            "muscle" => Self {
                mass: 1750.0,
                fuel_capacity: 65.0,
                length: 4.85,
                width: 1.92,
                height: 1.38,
                wheelbase: 2.8,
                track: 1.6,
                cg_height: 0.52,
                front_weight: 0.54,
                wheel_radius: 0.35,
                wheel_inertia: 1.6,
                spring_front: 1.25,
                spring_rear: 1.35,
                damper_bump: 0.22,
                damper_rebound: 0.4,
                antiroll_front: 18000.0,
                antiroll_rear: 7000.0,
                suspension_travel: 0.11,
                tyre_grip: 1.02,
                tyre_softness: 0.55,
                brake_bias: 0.66,
                disc_front: 9.0,
                disc_rear: 6.5,
                brake_fade_temp: 350.0,
                stability_control: 0.0,
                power_kw: 335.0,
                power_rpm: 6500.0,
                torque_nm: 560.0,
                torque_rpm: 4300.0,
                redline_rpm: 7000.0,
                engine_inertia: 0.28,
                engine_brake: 85.0,
                clutch_torque: 800.0,
                gear_1: 3.66,
                gear_2: 2.43,
                gear_3: 1.69,
                gear_4: 1.32,
                gear_5: 1.0,
                gear_6: 0.65,
                final_drive: 3.4,
                front_drive: 0.0,
                diff_lock: 0.3,
                drag_area: 0.78,
                ..base
            },
            "rallye" => Self {
                mass: 1260.0,
                length: 4.1,
                width: 1.82,
                height: 1.4,
                wheelbase: 2.55,
                track: 1.6,
                ride_height: 0.55,
                cg_height: 0.52,
                front_weight: 0.55,
                steer_rate: 2.4,
                spring_front: 1.9,
                spring_rear: 1.9,
                damper_bump: 0.4,
                damper_rebound: 0.6,
                antiroll_front: 14000.0,
                antiroll_rear: 14000.0,
                suspension_travel: 0.2,
                tyre_softness: 0.6,
                tyre_winter: 0.3,
                brake_force: 1.5,
                brake_bias: 0.6,
                disc_front: 8.0,
                disc_rear: 7.0,
                brake_fade_temp: 420.0,
                abs: 0.0,
                traction_control: 0.0,
                stability_control: 0.0,
                power_kw: 230.0,
                power_rpm: 5800.0,
                torque_nm: 440.0,
                torque_rpm: 3800.0,
                redline_rpm: 7000.0,
                clutch_torque: 700.0,
                shift_time: 0.06,
                gear_1: 3.1,
                gear_2: 2.2,
                gear_3: 1.65,
                gear_4: 1.27,
                gear_5: 1.0,
                gear_6: 0.82,
                final_drive: 4.4,
                front_drive: 0.45,
                diff_lock: 0.5,
                drag_area: 0.85,
                downforce_front: 0.1,
                downforce_rear: 0.3,
                ..base
            },
            "tout_terrain" => Self {
                mass: 2100.0,
                fuel_capacity: 80.0,
                length: 4.7,
                width: 1.92,
                height: 1.85,
                wheelbase: 2.75,
                track: 1.6,
                ride_height: 0.7,
                cg_height: 0.75,
                front_weight: 0.53,
                wheel_radius: 0.39,
                wheel_inertia: 2.4,
                antiroll_front: 26000.0,
                antiroll_rear: 14000.0,
                suspension_travel: 0.2,
                tyre_grip: 0.88,
                tyre_softness: 0.3,
                tyre_winter: 0.4,
                tyre_pressure: 2.2,
                tyre_best_pressure: 2.2,
                tyre_peak_angle: 0.17,
                rolling_resistance: 0.014,
                disc_front: 10.0,
                disc_rear: 7.0,
                power_kw: 150.0,
                power_rpm: 3800.0,
                torque_nm: 450.0,
                torque_rpm: 2000.0,
                redline_rpm: 4600.0,
                engine_inertia: 0.35,
                engine_brake: 80.0,
                clutch_torque: 700.0,
                gear_1: 4.2,
                gear_2: 2.5,
                gear_3: 1.6,
                gear_4: 1.15,
                gear_5: 0.85,
                gear_6: 0.68,
                front_drive: 0.45,
                diff_lock: 0.7,
                drag_area: 1.05,
                max_wade_depth: 0.8,
                ..base
            },
            "electrique" => Self {
                mass: 1850.0,
                fuel_capacity: 75.0,
                length: 4.7,
                width: 1.86,
                height: 1.44,
                wheelbase: 2.88,
                track: 1.6,
                cg_height: 0.46,
                front_weight: 0.48,
                wheel_radius: 0.34,
                wheel_inertia: 1.4,
                disc_front: 8.0,
                disc_rear: 7.0,
                electric: 1.0,
                power_kw: 280.0,
                power_rpm: 7000.0,
                torque_nm: 500.0,
                torque_rpm: 1000.0,
                idle_rpm: 0.0,
                redline_rpm: 16500.0,
                engine_inertia: 0.03,
                engine_brake: 120.0,
                clutch_torque: 5000.0,
                shift_time: 0.0,
                gear_1: 1.0,
                gear_2: 0.0,
                gear_3: 0.0,
                gear_4: 0.0,
                gear_5: 0.0,
                gear_6: 0.0,
                reverse_gear: 1.0,
                final_drive: 9.0,
                driveline_efficiency: 0.95,
                front_drive: 0.45,
                drag_area: 0.52,
                ..base
            },
            "piste" => Self {
                mass: 1100.0,
                fuel_capacity: 80.0,
                length: 4.5,
                width: 1.98,
                height: 1.15,
                wheelbase: 2.65,
                track: 1.68,
                ride_height: 0.4,
                cg_height: 0.36,
                front_weight: 0.45,
                wheel_radius: 0.34,
                steer_rate: 2.5,
                spring_front: 3.0,
                spring_rear: 3.2,
                damper_bump: 0.5,
                damper_rebound: 0.7,
                antiroll_front: 45000.0,
                antiroll_rear: 22000.0,
                suspension_travel: 0.04,
                camber_front: 3.0,
                camber_rear: 2.5,
                camber_gain: 0.6,
                tyre_grip: 1.5,
                tyre_softness: 1.0,
                tyre_pressure: 1.9,
                tyre_best_pressure: 1.9,
                tyre_best_temp: 90.0,
                tyre_temp_range: 35.0,
                tyre_peak_angle: 0.1,
                tyre_peak_ratio: 0.09,
                brake_force: 2.6,
                brake_bias: 0.58,
                disc_front: 11.0,
                disc_rear: 9.0,
                brake_fade_temp: 650.0,
                abs: 0.0,
                traction_control: 0.0,
                stability_control: 0.0,
                power_kw: 400.0,
                power_rpm: 8000.0,
                torque_nm: 540.0,
                torque_rpm: 6000.0,
                idle_rpm: 1500.0,
                redline_rpm: 8800.0,
                engine_inertia: 0.1,
                engine_brake: 80.0,
                clutch_torque: 900.0,
                shift_time: 0.04,
                gear_1: 2.9,
                gear_2: 2.1,
                gear_3: 1.65,
                gear_4: 1.35,
                gear_5: 1.13,
                gear_6: 0.96,
                final_drive: 3.9,
                front_drive: 0.0,
                diff_lock: 0.5,
                drag_area: 0.95,
                downforce_front: 1.2,
                downforce_rear: 1.7,
                ..base
            },
            "camion" => Self {
                mass: 12000.0,
                // Cabine avancée : presque rien devant les pieds du conducteur.
                front_length: 0.7,
                fuel_capacity: 250.0,
                fuel_consumption: 200.0,
                length: 8.5,
                width: 2.5,
                height: 3.4,
                wheelbase: 4.8,
                track: 2.05,
                ride_height: 1.0,
                cg_height: 1.35,
                front_weight: 0.42,
                wheel_radius: 0.5,
                wheel_inertia: 14.0,
                max_steer: 0.75,
                steer_rate: 1.0,
                spring_front: 1.5,
                spring_rear: 1.8,
                antiroll_front: 250_000.0,
                antiroll_rear: 400_000.0,
                suspension_travel: 0.12,
                camber_front: 0.0,
                camber_rear: 0.0,
                tyre_grip: 0.78,
                tyre_softness: 0.1,
                tyre_pressure: 7.5,
                tyre_best_pressure: 7.5,
                tyre_peak_angle: 0.26,
                rolling_resistance: 0.02,
                brake_force: 0.85,
                brake_bias: 0.5,
                disc_front: 32.0,
                disc_rear: 45.0,
                drum_rear: 1.0,
                power_kw: 210.0,
                power_rpm: 2200.0,
                torque_nm: 1100.0,
                torque_rpm: 1300.0,
                idle_rpm: 600.0,
                redline_rpm: 2600.0,
                engine_inertia: 1.8,
                engine_brake: 400.0,
                clutch_torque: 1900.0,
                shift_time: 0.45,
                gear_1: 8.0,
                gear_2: 5.5,
                gear_3: 3.9,
                gear_4: 2.8,
                gear_5: 2.0,
                gear_6: 1.45,
                gear_7: 1.0,
                gear_8: 0.78,
                reverse_gear: 7.5,
                final_drive: 4.1,
                driveline_efficiency: 0.9,
                front_drive: 0.0,
                drag_area: 5.0,
                max_wade_depth: 0.9,
                ..base
            },
            // La voiture de docs/reference-corps-voiture ; moteur, boîte et pertes : fiche 17.
            "propulsion" => Self {
                // 1 250 kg avec le plein.
                mass: 1212.75,
                fuel_capacity: 50.0,
                length: 4.35,
                width: 1.76,
                height: 1.36,
                wheelbase: 2.58,
                track: 1.475,
                cg_height: 0.4,
                front_weight: 0.537,
                wheel_radius: 0.32,
                wheel_inertia: 0.95,
                // Roues avant à 34,4° et 26,2°, soit 29,8° au milieu.
                max_steer: 0.52,
                steer_reach: 0.6,
                spring_front: 1.1,
                spring_rear: 1.18,
                damper_bump: 0.4,
                damper_rebound: 0.4,
                antiroll_front: 6000.0,
                antiroll_rear: 4000.0,
                tyre_grip: 1.05,
                tyre_peak_angle: 0.156,
                tyre_peak_ratio: 0.07,
                rolling_resistance: 0.012,
                brake_force: 1.06,
                brake_bias: 0.7,
                power_kw: 118.4,
                power_rpm: 6000.0,
                torque_nm: 204.0,
                torque_rpm: 4500.0,
                torque_idle: 0.8,
                launch_rpm: 2750.0,
                flywheel: 1.0,
                idle_rpm: 850.0,
                redline_rpm: 6500.0,
                engine_inertia: 0.144,
                engine_brake: 74.0,
                clutch_torque: 300.0,
                shift_time: 0.47,
                gear_1: 3.5,
                gear_2: 2.0,
                gear_3: 1.37,
                gear_4: 1.0,
                gear_5: 0.82,
                gear_6: 0.0,
                final_drive: 3.846,
                driveline_efficiency: 0.931,
                front_drive: 0.0,
                drag_area: 0.61,
                ..base
            },
            _ => {
                return Err(format!(
                    "modèle « {name} » inconnu ; modèles : {}",
                    PRESETS.map(|p| p.0).join(", ")
                ));
            }
        })
    }

    /// Vitesse maximale (m/s) : la puissance égale la traînée et le roulement, dans la
    /// limite du dernier rapport.
    #[must_use]
    pub fn top_speed(&self) -> f32 {
        let need = |v: f32| {
            (0.5 * AIR_DENSITY * self.drag_area * v * v
                + self.rolling_resistance * self.mass * GRAVITY)
                * v
        };
        let best = |v: f32| {
            (1..=gear_count(self))
                .map(|g| {
                    let rpm = v / self.wheel_radius * total_ratio(self, g) * RPM;
                    full_torque(self, rpm) * rpm / RPM * self.driveline_efficiency
                })
                .fold(0.0, f32::max)
        };
        // Pas de 0,5 m/s : la puissance disponible n'est pas monotone.
        let mut top = 1.0;
        for i in 1..300 {
            let v = i as f32 * 0.5;
            if best(v) >= need(v) {
                top = v;
            }
        }
        top
    }

    /// Voiture « arcade » qui a les mêmes performances de pointe : sert au mélange
    /// [`Self::arcade`].
    #[must_use]
    pub fn as_arcade(&self, top_speed: f32) -> CarParams {
        let push = full_torque(self, self.torque_rpm) * gears(self)[0] * self.final_drive
            / self.wheel_radius
            / self.mass;
        let grip = self.tyre_grip * GRAVITY;
        CarParams {
            max_speed: top_speed,
            acceleration: push.min(0.6 * grip).clamp(1.0, 12.0),
            brake: (self.brake_force * GRAVITY).min(grip),
            wheelbase: self.wheelbase,
            track: self.track,
            max_steer: self.max_steer,
            steer_rate: self.steer_rate,
            max_lateral_accel: grip,
            ride_height: self.ride_height,
            length: self.length,
            width: self.width,
            max_wade_depth: self.max_wade_depth,
            ..CarParams::default()
        }
    }

    /// Règles entre réglages : nom du champ, valeur et ce qui était attendu.
    pub(crate) fn mistake(&self) -> Option<(&'static str, f32, String)> {
        let shares = [
            ("front_weight", self.front_weight, 0.2, 0.8),
            ("brake_bias", self.brake_bias, 0.0, 1.0),
            ("front_drive", self.front_drive, 0.0, 1.0),
            ("diff_lock", self.diff_lock, 0.0, 1.0),
            ("arcade", self.arcade, 0.0, 1.0),
            ("tyre_winter", self.tyre_winter, 0.0, 1.0),
            ("tyre_softness", self.tyre_softness, 0.0, 1.0),
            ("tyre_measured", self.tyre_measured, 0.0, 1.0),
            ("steer_help", self.steer_help, 0.0, 1.0),
            ("steer_reach", self.steer_reach, 0.1, 1.0),
            ("torque_idle", self.torque_idle, 0.0, 1.0),
            ("camber_gain", self.camber_gain, 0.0, 1.0),
            ("driveline_efficiency", self.driveline_efficiency, 0.3, 1.0),
            ("mass", self.mass, 100.0, 60_000.0),
            ("wheelbase", self.wheelbase, 0.8, 12.0),
            ("track", self.track, 0.5, 4.0),
            ("wheel_radius", self.wheel_radius, 0.1, 1.5),
            ("cg_height", self.cg_height, 0.05, 4.0),
            ("wheel_inertia", self.wheel_inertia, 0.05, 1000.0),
            ("max_steer", self.max_steer, 0.05, 1.2),
            ("spring_front", self.spring_front, 0.5, 6.0),
            ("spring_rear", self.spring_rear, 0.5, 6.0),
            ("damper_bump", self.damper_bump, 0.0, 2.0),
            ("damper_rebound", self.damper_rebound, 0.0, 2.0),
            ("tyre_grip", self.tyre_grip, 0.1, 3.0),
            ("tyre_pressure", self.tyre_pressure, 0.5, 12.0),
            ("tyre_best_pressure", self.tyre_best_pressure, 0.5, 12.0),
            ("tyre_peak_angle", self.tyre_peak_angle, 0.03, 0.6),
            ("tyre_peak_ratio", self.tyre_peak_ratio, 0.03, 0.6),
            ("disc_front", self.disc_front, 0.5, 200.0),
            ("disc_rear", self.disc_rear, 0.5, 200.0),
        ];
        for (name, value, min, max) in shares {
            if !(min..=max).contains(&value) {
                return Some((name, value, format!("entre {min} et {max}")));
            }
        }
        if self.torque_rpm >= self.power_rpm {
            return Some((
                "torque_rpm",
                self.torque_rpm,
                format!("inférieur à power_rpm ({})", self.power_rpm),
            ));
        }
        if self.power_rpm >= self.redline_rpm {
            return Some((
                "power_rpm",
                self.power_rpm,
                format!("inférieur à redline_rpm ({})", self.redline_rpm),
            ));
        }
        None
    }

    /// Champs qui peuvent valoir 0.
    pub(crate) fn zero_ok(name: &str) -> bool {
        !matches!(
            name,
            "mass"
                | "fuel_capacity"
                | "length"
                | "width"
                | "height"
                | "wheelbase"
                | "track"
                | "wheel_radius"
                | "wheel_inertia"
                | "suspension_travel"
                | "power_kw"
                | "power_rpm"
                | "torque_nm"
                | "torque_rpm"
                | "redline_rpm"
                | "gear_1"
                | "reverse_gear"
                | "final_drive"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::VehicleParams;

    #[test]
    fn every_preset_is_valid_and_has_a_sensible_top_speed() {
        for (name, _) in PRESETS {
            let p = RealCarParams::preset(name).unwrap();
            VehicleParams::RealCar(p).validate().unwrap();
            let kmh = p.top_speed() * 3.6;
            let (low, high) = match name {
                "camion" => (85.0, 130.0),
                "citadine" => (145.0, 185.0),
                "tout_terrain" => (160.0, 210.0),
                "berline" => (195.0, 235.0),
                _ => (200.0, 320.0),
            };
            assert!((low..high).contains(&kmh), "{name} : {kmh} km/h");
        }
        assert!(
            RealCarParams::preset("tank")
                .unwrap_err()
                .contains("camion")
        );
    }

    #[test]
    fn mistakes_are_explained() {
        let p = VehicleParams::RealCar(RealCarParams::default());
        let err = p
            .merged(&serde_json::json!({ "front_weight": 1.4 }))
            .unwrap_err();
        assert!(err.contains("real_car.front_weight"), "{err}");
        let err = p
            .merged(&serde_json::json!({ "torque_rpm": 9000 }))
            .unwrap_err();
        assert!(err.contains("power_rpm"), "{err}");
        let err = p.merged(&serde_json::json!({ "wings": 1 })).unwrap_err();
        assert!(err.contains("tyre_pressure"), "{err}");
    }
}
