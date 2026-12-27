//! Un véhicule prêt à rouler, flotter ou voler par famille. Chaque exemple est un plan comme
//! un autre : on le copie, puis on change ses pièces.

use super::design::Design;
use super::part::{Part, PartKind};
use crate::params::VehicleKind;

/// Exemple proposé par l'assistant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Example {
    /// Nom.
    pub name: &'static str,
    /// Famille.
    pub family: VehicleKind,
    /// Phrase de présentation.
    pub help: &'static str,
}

const fn ex(name: &'static str, family: VehicleKind, help: &'static str) -> Example {
    Example { name, family, help }
}

/// Exemples, dans l'ordre de l'assistant.
pub const EXAMPLES: &[Example] = &[
    ex(
        "berline",
        VehicleKind::Car,
        "voiture familiale à traction, 150 ch",
    ),
    ex(
        "citadine",
        VehicleKind::Car,
        "petite voiture légère à traction, 75 ch",
    ),
    ex(
        "sportive",
        VehicleKind::Car,
        "voiture basse à propulsion, 450 ch, aileron",
    ),
    ex(
        "tout-terrain",
        VehicleKind::Car,
        "4 × 4 haut sur roues, 200 ch",
    ),
    ex(
        "camionnette",
        VehicleKind::Car,
        "utilitaire à propulsion, 140 ch",
    ),
    ex("camion", VehicleKind::Car, "porteur de 9 tonnes, 300 ch"),
    ex("kart", VehicleKind::Car, "kart de 150 kg, 20 ch"),
    ex(
        "quad",
        VehicleKind::Car,
        "quad 4 × 4 de 48 ch, pilote à califourchon",
    ),
    ex(
        "voiture-caravane",
        VehicleKind::Car,
        "tout-terrain et sa caravane de 1 300 kg",
    ),
    ex(
        "camion-remorque",
        VehicleKind::Car,
        "tracteur routier et semi-remorque, 32 tonnes",
    ),
    ex(
        "pelleteuse",
        VehicleKind::Car,
        "pelle à chenilles de 21 tonnes",
    ),
    ex(
        "bulldozer",
        VehicleKind::Car,
        "bouteur à chenilles, lame de 3,2 m",
    ),
    ex("chargeuse", VehicleKind::Car, "chargeuse sur pneus à godet"),
    ex("moto", VehicleKind::Moto, "routière de 75 ch"),
    ex("moto-sport", VehicleKind::Moto, "sportive de 200 ch"),
    ex(
        "moto-cross",
        VehicleKind::Moto,
        "tout-terrain légère, 54 ch",
    ),
    ex("scooter", VehicleKind::Moto, "scooter de ville, 12 ch"),
    ex("velo", VehicleKind::Moto, "vélo de route de 9 kg"),
    ex("vtt", VehicleKind::Moto, "vélo tout-terrain suspendu"),
    ex(
        "train",
        VehicleKind::Train,
        "locomotive et cinq voitures de voyageurs",
    ),
    ex(
        "train-marchandises",
        VehicleKind::Train,
        "locomotive et vingt wagons de 60 tonnes",
    ),
    ex(
        "bateau",
        VehicleKind::Boat,
        "vedette de 6 m, hors-bord de 150 ch",
    ),
    ex(
        "voilier",
        VehicleKind::Boat,
        "voilier de 8 m, quille lestée, 34 m² de toile",
    ),
    ex(
        "cargo",
        VehicleKind::Boat,
        "cargo de 100 m et 7 300 tonnes, une hélice et un gouvernail",
    ),
    ex(
        "petrolier",
        VehicleKind::Boat,
        "pétrolier KVLCC2 de 320 m, carène mesurée en bassin",
    ),
    ex(
        "avion",
        VehicleKind::Plane,
        "avion léger à hélice de 180 ch",
    ),
    ex(
        "avion-ecole",
        VehicleKind::Plane,
        "quadriplace d'école de 1 160 kg, performances du Cessna 172S",
    ),
    ex(
        "planeur",
        VehicleKind::Plane,
        "planeur de 15 m, sans moteur : à lâcher en altitude",
    ),
    ex(
        "avion-de-ligne",
        VehicleKind::Plane,
        "biréacteur de 60 tonnes, volets et train rentrant",
    ),
    ex(
        "chasseur",
        VehicleKind::Plane,
        "F-16 de 9 300 kg, efforts mesurés dans la soufflerie de la NASA",
    ),
    ex(
        "montgolfiere",
        VehicleKind::Aerostat,
        "ballon à air chaud de 2 400 m³, trois personnes",
    ),
    ex(
        "parachute",
        VehicleKind::Aerostat,
        "parachutiste et son aile, à lâcher en altitude",
    ),
    ex(
        "helicoptere",
        VehicleKind::Helicopter,
        "hélicoptère léger, rotor de 10 m",
    ),
    ex(
        "drone",
        VehicleKind::Helicopter,
        "quatre rotors électriques, 2 kg",
    ),
    ex(
        "sous-marin",
        VehicleKind::Submarine,
        "submersible électrique de 7 m, deux ballasts",
    ),
    ex(
        "vaisseau",
        VehicleKind::Spaceship,
        "navette à propulseurs, décollage vertical",
    ),
];

/// Plan de l'exemple `name`.
///
/// # Errors
/// Nom inconnu : le message liste les exemples.
pub fn example(name: &str) -> Result<Design, String> {
    if let Some(spec) = CarSpec::named(name) {
        return Ok(car(&spec));
    }
    if let Some(design) = super::land_examples::land(name) {
        return Ok(design);
    }
    let (family, parts) = match name {
        "bateau" => (VehicleKind::Boat, boat()),
        "voilier" => (VehicleKind::Boat, sailboat()),
        "cargo" => (VehicleKind::Boat, cargo()),
        "petrolier" => (VehicleKind::Boat, tanker()),
        "avion" => (VehicleKind::Plane, plane()),
        "avion-ecole" => (VehicleKind::Plane, trainer()),
        "planeur" => (VehicleKind::Plane, glider()),
        "avion-de-ligne" => (VehicleKind::Plane, airliner()),
        "chasseur" => (VehicleKind::Plane, fighter()),
        "montgolfiere" => (VehicleKind::Aerostat, balloon()),
        "parachute" => (VehicleKind::Aerostat, parachute()),
        "helicoptere" => (VehicleKind::Helicopter, helicopter()),
        "drone" => (VehicleKind::Helicopter, drone()),
        "sous-marin" => (VehicleKind::Submarine, submarine()),
        "vaisseau" => (VehicleKind::Spaceship, spaceship()),
        _ => {
            return Err(format!(
                "exemple « {name} » inconnu ; exemples : {}",
                EXAMPLES
                    .iter()
                    .map(|e| e.name)
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
    };
    Ok(Design::new(family, parts))
}

/// Grandes lignes d'une voiture à quatre roues.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CarSpec {
    /// Longueur, largeur, hauteur au-dessus du sol (m).
    pub size: [f32; 3],
    /// Masse, réservoir plein (kg).
    pub mass: f32,
    /// Puissance (kW).
    pub power_kw: f32,
    /// Régime maximal (tr/min).
    pub redline: f32,
    /// Moteur électrique.
    pub electric: bool,
    /// Roues avant et arrière motrices.
    pub drive: (bool, bool),
    /// Diamètre des roues (m).
    pub wheel: f32,
    /// Garde au sol (m).
    pub clearance: f32,
    /// Coefficient de traînée.
    pub drag: f32,
    /// Adhérence des pneus.
    pub grip: f32,
    /// Position du moteur : −1 devant, 1 derrière.
    pub engine_at: f32,
    /// Aileron arrière.
    pub wing: bool,
}

impl CarSpec {
    /// Voiture de l'exemple `name`.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        let sedan = Self {
            size: [4.6, 1.82, 1.45],
            mass: 1450.0,
            power_kw: 110.0,
            redline: 6500.0,
            electric: false,
            drive: (true, false),
            wheel: 0.65,
            clearance: 0.15,
            drag: 0.28,
            grip: 1.0,
            engine_at: -1.0,
            wing: false,
        };
        Some(match name {
            "berline" => sedan,
            "citadine" => Self {
                size: [3.8, 1.7, 1.48],
                mass: 1020.0,
                power_kw: 55.0,
                wheel: 0.6,
                drag: 0.31,
                ..sedan
            },
            "sportive" => Self {
                size: [4.4, 1.9, 1.22],
                mass: 1420.0,
                power_kw: 331.0,
                redline: 8000.0,
                drive: (false, true),
                wheel: 0.68,
                clearance: 0.11,
                drag: 0.32,
                grip: 1.2,
                engine_at: 0.45,
                wing: true,
                ..sedan
            },
            "tout-terrain" => Self {
                size: [4.6, 1.9, 1.85],
                mass: 2100.0,
                power_kw: 147.0,
                redline: 4800.0,
                drive: (true, true),
                wheel: 0.8,
                clearance: 0.25,
                drag: 0.42,
                grip: 0.95,
                ..sedan
            },
            "camionnette" => Self {
                size: [5.6, 2.05, 2.4],
                mass: 2300.0,
                power_kw: 103.0,
                redline: 4500.0,
                drive: (false, true),
                wheel: 0.7,
                clearance: 0.2,
                drag: 0.36,
                grip: 0.9,
                ..sedan
            },
            "camion" => Self {
                size: [8.0, 2.5, 3.4],
                mass: 9000.0,
                power_kw: 221.0,
                redline: 2500.0,
                drive: (false, true),
                wheel: 1.0,
                clearance: 0.35,
                drag: 0.6,
                grip: 0.8,
                ..sedan
            },
            "kart" => Self {
                size: [1.9, 1.35, 0.65],
                mass: 165.0,
                power_kw: 15.0,
                redline: 12_000.0,
                drive: (false, true),
                wheel: 0.28,
                clearance: 0.05,
                drag: 0.8,
                grip: 1.3,
                engine_at: 0.35,
                ..sedan
            },
            _ => return None,
        })
    }
}

/// Voiture à quatre roues : origine au milieu des essieux, à mi-hauteur du châssis.
#[must_use]
pub fn car(s: &CarSpec) -> Design {
    let [length, width, height] = s.size;
    let m = s.mass;
    let r = s.wheel * 0.5;
    // Origine à 0,55 m du sol pour une berline.
    let ground = -(r + 0.12 * height);
    let hub = ground + r;
    let base = length * 0.295;
    let rubber = width * 0.115;
    let track = width * 0.5 - rubber * 0.5 - 0.02;
    let floor = ground + s.clearance;
    let top = ground + height;
    let heavy = m > 6000.0;
    let on = |b: bool| f32::from(u8::from(b));
    let wheel = |name: &str, z: f32, drive: bool, steer: f32| {
        Part::new(
            name,
            PartKind::Wheel,
            [track, hub, z],
            [rubber, s.wheel, s.wheel],
        )
        .weighing(m * 0.013)
        .mirrored()
        .with("drive", on(drive))
        .with("steer", steer)
        .with("grip", s.grip)
        .with("pressure", if heavy { 8.0 } else { 2.4 })
    };
    let spring = |name: &str, z: f32, frequency: f32| {
        Part::new(
            name,
            PartKind::Suspension,
            [track - rubber * 0.5 - 0.06, hub + r * 0.5, z],
            [0.1, r.min(0.5), 0.1],
        )
        .weighing(m * 0.011)
        .mirrored()
        .with("frequency", frequency)
        .with("travel", (s.clearance * 0.75).clamp(0.02, 0.2))
        .with("antiroll", m * 13.0)
    };
    let brake = |name: &str, z: f32, force: f32| {
        Part::new(
            name,
            PartKind::Brake,
            [track - 0.04, hub, z],
            [0.05, s.wheel * 0.5, s.wheel * 0.5],
        )
        .weighing(m * 0.006)
        .mirrored()
        .with("force", force * s.grip.max(1.0))
        .with("fade_temp", if s.power_kw > 250.0 { 450.0 } else { 300.0 })
    };
    let stiff = if s.clearance < 0.06 {
        3.5
    } else if s.grip > 1.1 {
        2.2
    } else {
        1.5
    };
    let engine_z = s.engine_at * base;
    // Le poids que le moteur n'apporte pas à un essieu, la caisse le porte.
    let lean = -s.engine_at * base * 0.12;
    let mut parts = vec![
        Part::new(
            "châssis",
            PartKind::Chassis,
            [0.0, floor + 0.05 * height, lean],
            [width * 0.8, height * 0.1, length * 0.9],
        )
        .weighing(m * 0.3),
        Part::new(
            "carrosserie",
            PartKind::Body,
            [0.0, (floor + top) * 0.5, lean],
            [width, top - floor, length],
        )
        .weighing(m * 0.27)
        .with("drag", s.drag),
        Part::new(
            "moteur",
            PartKind::Engine,
            [0.0, hub + 0.1 * height, engine_z],
            [width * 0.4, height * 0.35, length * 0.14],
        )
        .weighing(m * 0.13)
        .with("power_kw", s.power_kw)
        .with("redline_rpm", s.redline)
        .with("electric", on(s.electric)),
        wheel("roue avant", -base, s.drive.0, 35.0),
        wheel("roue arrière", base, s.drive.1, 0.0),
        spring("suspension avant", -base, stiff),
        spring("suspension arrière", base, stiff * 1.1),
        brake("frein avant", -base, 0.36),
        brake("frein arrière", base, 0.19),
        Part::new(
            "sièges avant",
            PartKind::Seat,
            [width * 0.2, floor + 0.3 * height, -0.02 * length],
            [width * 0.25, height * 0.5, length * 0.13],
        )
        .weighing(m * 0.05)
        .mirrored(),
    ];
    // Le réservoir complète la masse : 0,745 kg par litre d'essence.
    let used: f32 = parts
        .iter()
        .map(|p| p.mass.unwrap_or(0.0) * if p.mirror { 2.0 } else { 1.0 })
        .sum();
    let left = m - used;
    let tank = Part::new(
        "réservoir",
        PartKind::Tank,
        [0.0, floor + 0.12 * height, base * 0.75],
        [width * 0.55, height * 0.15, length * 0.12],
    );
    parts.push(if s.electric {
        // 6 kg par kWh.
        let battery = tank.weighing(left).with("capacity", left / 6.0);
        battery.with("density", 0.0)
    } else {
        let litres = left * 0.8 / 0.745;
        tank.weighing(left * 0.2).with("capacity", litres)
    });
    if s.wing {
        parts.push(
            Part::new(
                "aileron",
                PartKind::Wing,
                [0.0, top + 0.05, length * 0.47],
                [width * 0.85, 0.03, 0.28],
            )
            .weighing(6.0)
            .with("camber", -0.6)
            .with("incidence", -6.0),
        );
    }
    Design::new(VehicleKind::Car, parts)
}

fn boat() -> Vec<Part> {
    use PartKind::{Body, Engine, Hull, Propeller, Seat, Tank};
    vec![
        Part::new("coque", Hull, [0.0, 0.0, 0.0], [2.2, 0.9, 6.0])
            .weighing(620.0)
            .with("fullness", 0.5)
            .with("drag", 0.09),
        Part::new("pare-brise", Body, [0.0, 0.7, -0.6], [1.6, 0.5, 0.5])
            .weighing(30.0)
            .with("drag", 0.6),
        Part::new(
            "moteur hors-bord",
            Engine,
            [0.0, 0.35, 2.9],
            [0.5, 0.7, 0.6],
        )
        .weighing(190.0)
        .with("power_kw", 110.0),
        Part::new("hélice", Propeller, [0.0, -0.6, 3.1], [0.38, 0.38, 0.12])
            .weighing(5.0)
            .with("efficiency", 0.7)
            .with("steer", 30.0),
        Part::new("réservoir", Tank, [0.0, -0.2, 0.5], [0.8, 0.25, 0.8])
            .weighing(15.0)
            .with("capacity", 120.0),
        Part::new("sièges avant", Seat, [0.5, 0.2, 0.1], [0.5, 0.9, 0.5])
            .weighing(85.0)
            .mirrored(),
    ]
}

/// Cessna 172S : masse, puissance, envergure, surface et hélice de son manuel, profil NACA 2412,
/// et la traînée à portance nulle publiée pour lui (Cx₀ 0,031 pour 16,2 m²).
fn trainer() -> Vec<Part> {
    use PartKind::{Body, Brake, Engine, Propeller, Seat, Suspension, Tank, Wheel, Wing};
    let tyre = [0.15, 0.45, 0.45];
    vec![
        Part::new("fuselage", Body, [0.0, 0.0, 0.75], [1.1, 1.4, 7.9])
            .weighing(273.0)
            .with("drag", 0.17)
            .with("drag_side", 0.5),
        Part::new("ailes", Wing, [2.75, 0.75, 0.0], [5.5, 0.18, 1.47])
            .weighing(105.0)
            .mirrored()
            .with("incidence", 1.0)
            .with("profile", 2412.0)
            .with("flap", 0.25)
            .with("control", 0.2),
        Part::new("empennage", Wing, [0.86, 0.2, 4.55], [1.72, 0.06, 0.97])
            .weighing(10.0)
            .mirrored()
            .with("profile", 12.0)
            .with("control", 0.5),
        Part::new("dérive", Wing, [0.0, 1.2, 4.5], [1.5, 0.06, 1.1])
            .turned([0.0, 0.0, 90.0])
            .weighing(10.0)
            .with("control", 0.35)
            .with("profile", 12.0),
        Part::new("moteur", Engine, [0.0, 0.0, -2.4], [0.8, 0.6, 0.9])
            .weighing(135.0)
            .with("power_kw", 132.0)
            .with("redline_rpm", 2700.0),
        Part::new("hélice", Propeller, [0.0, 0.0, -3.15], [1.93, 1.93, 0.1])
            .weighing(18.0)
            // Pas fixe : un peu moins bonne qu'une hélice réglable.
            .with("efficiency", 0.72)
            .with("reverse", 0.0),
        Part::new("réservoir", Tank, [0.0, 0.75, 0.05], [3.0, 0.15, 0.9])
            .weighing(15.0)
            .with("capacity", 212.0),
        Part::new("sièges", Seat, [0.28, -0.1, -0.15], [0.45, 1.0, 0.6])
            .weighing(93.0)
            .mirrored(),
        Part::new("sièges arrière", Seat, [0.28, -0.1, 0.65], [0.45, 1.0, 0.6])
            .weighing(35.0)
            .mirrored(),
        Part::new("roue avant", Wheel, [0.0, -1.0, -1.7], tyre)
            .weighing(8.0)
            .with("steer", 20.0),
        Part::new("roues principales", Wheel, [1.2, -1.0, 0.42], tyre)
            .weighing(10.0)
            .mirrored(),
        Part::new(
            "jambe avant",
            Suspension,
            [0.0, -0.75, -1.7],
            [0.08, 0.5, 0.08],
        )
        .weighing(8.0)
        .with("frequency", 2.0)
        .with("bump", 0.6)
        .with("rebound", 0.8)
        .with("travel", 0.2),
        Part::new(
            "jambes principales",
            Suspension,
            [1.0, -0.75, 0.42],
            [0.08, 0.5, 0.08],
        )
        .weighing(10.0)
        .mirrored()
        .with("frequency", 2.0)
        .with("bump", 0.6)
        .with("rebound", 0.8)
        .with("travel", 0.2),
        Part::new("freins", Brake, [1.2, -1.0, 0.42], [0.05, 0.2, 0.2])
            .weighing(3.0)
            .mirrored()
            .with("force", 0.2),
    ]
}

fn plane() -> Vec<Part> {
    use PartKind::{Body, Brake, Engine, Propeller, Seat, Suspension, Tank, Wheel, Wing};
    let tyre = [0.15, 0.45, 0.45];
    vec![
        Part::new("fuselage", Body, [0.0, 0.0, 0.6], [1.1, 1.3, 7.4])
            .weighing(250.0)
            .with("drag", 0.2)
            .with("drag_side", 0.5),
        Part::new("ailes", Wing, [2.9, 0.65, 0.0], [4.8, 0.18, 1.5])
            .weighing(65.0)
            .mirrored()
            .with("incidence", 1.5)
            .with("camber", 0.3)
            .with("flap", 0.25)
            .with("control", 0.2),
        Part::new("empennage", Wing, [0.8, 0.2, 4.0], [1.6, 0.06, 0.95])
            .weighing(9.0)
            .mirrored()
            .with("control", 0.5),
        Part::new("dérive", Wing, [0.0, 1.1, 3.9], [1.4, 0.06, 1.1])
            .turned([0.0, 0.0, 90.0])
            .weighing(10.0)
            .with("control", 0.35),
        Part::new("moteur", Engine, [0.0, 0.0, -2.4], [0.8, 0.6, 0.9])
            .weighing(140.0)
            .with("power_kw", 132.0)
            .with("redline_rpm", 2700.0),
        Part::new("hélice", Propeller, [0.0, 0.0, -3.15], [1.95, 1.95, 0.1])
            .weighing(14.0)
            .with("reverse", 0.0),
        Part::new("réservoir", Tank, [0.0, 0.55, 0.05], [1.0, 0.15, 0.9])
            .weighing(10.0)
            .with("capacity", 160.0),
        Part::new("sièges", Seat, [0.28, -0.1, -0.15], [0.45, 1.0, 0.6])
            .weighing(85.0)
            .mirrored(),
        Part::new("roue avant", Wheel, [0.0, -1.0, -1.7], tyre)
            .weighing(8.0)
            .with("steer", 20.0),
        Part::new("roues principales", Wheel, [1.2, -1.0, 0.55], tyre)
            .weighing(10.0)
            .mirrored(),
        Part::new(
            "jambe avant",
            Suspension,
            [0.0, -0.75, -1.7],
            [0.08, 0.5, 0.08],
        )
        .weighing(8.0)
        .with("frequency", 2.0)
        .with("bump", 0.6)
        .with("rebound", 0.8)
        .with("travel", 0.2),
        Part::new(
            "jambes principales",
            Suspension,
            [1.0, -0.75, 0.55],
            [0.08, 0.5, 0.08],
        )
        .weighing(10.0)
        .mirrored()
        .with("frequency", 2.0)
        .with("bump", 0.6)
        .with("rebound", 0.8)
        .with("travel", 0.2),
        Part::new("freins", Brake, [1.2, -1.0, 0.55], [0.05, 0.2, 0.2])
            .weighing(3.0)
            .mirrored()
            .with("force", 0.2),
    ]
}

fn glider() -> Vec<Part> {
    use PartKind::{Body, Brake, Seat, Wheel, Wing};
    vec![
        Part::new("fuselage", Body, [0.0, 0.0, 0.9], [0.6, 0.8, 6.6])
            .weighing(110.0)
            .with("drag", 0.06)
            .with("drag_side", 0.5),
        Part::new("ailes", Wing, [3.75, 0.3, 0.0], [7.3, 0.1, 0.7])
            .weighing(62.0)
            .turned([0.0, 0.0, 3.0])
            .mirrored()
            .with("incidence", 1.0)
            .with("camber", 0.4)
            .with("flap", 0.15)
            .with("control", 0.2),
        Part::new("empennage", Wing, [0.65, 1.1, 4.0], [1.25, 0.05, 0.45])
            .weighing(4.0)
            .mirrored()
            .with("control", 0.3),
        Part::new("dérive", Wing, [0.0, 0.65, 3.9], [1.2, 0.06, 0.8])
            .turned([0.0, 0.0, 90.0])
            .weighing(5.0)
            .with("control", 0.4),
        Part::new("siège", Seat, [0.0, 0.0, -0.95], [0.5, 0.7, 1.2]).weighing(90.0),
        Part::new("roue", Wheel, [0.0, -0.45, -0.2], [0.12, 0.35, 0.35]).weighing(5.0),
        Part::new("roue de queue", Wheel, [0.0, -0.3, 3.6], [0.08, 0.2, 0.2]).weighing(1.0),
        Part::new("frein", Brake, [0.0, -0.45, -0.2], [0.04, 0.15, 0.15])
            .weighing(1.0)
            .with("force", 0.3),
    ]
}

/// F-16 : masses et dimensions de l'essai NASA TP-1538. Ses efforts viennent des mesures ; les
/// ailes et les gouvernes ne servent qu'à l'image.
fn fighter() -> Vec<Part> {
    use PartKind::{Body, Brake, Load, Seat, Suspension, Tank, Thruster, Wheel, Wing};
    let leg = |name: &str, x: f32, z: f32| {
        Part::new(name, Suspension, [x, -1.0, z], [0.14, 0.9, 0.14])
            .weighing(60.0)
            .with("frequency", 1.6)
            .with("bump", 0.6)
            .with("rebound", 0.8)
            .with("travel", 0.25)
    };
    vec![
        Part::new("fuselage", Body, [0.0, 0.0, 0.0], [1.5, 1.6, 14.0])
            .weighing(2_600.0)
            .with("tunnel", 16.0),
        Part::new("radar et canon", Load, [0.0, 0.1, -5.0], [0.9, 0.9, 2.2]).weighing(1_700.0),
        Part::new("ailes", Wing, [2.7, 0.0, 0.2], [3.9, 0.15, 3.4])
            .weighing(700.0)
            .mirrored()
            .with("control", 0.2),
        Part::new("empennage", Wing, [1.6, -0.1, 6.0], [2.0, 0.1, 1.9])
            .weighing(120.0)
            .mirrored()
            .with("control", 1.0),
        Part::new("dérive", Wing, [0.0, 2.0, 5.4], [2.6, 0.12, 2.6])
            .turned([0.0, 0.0, 90.0])
            .weighing(150.0)
            .with("control", 0.3),
        Part::new("réacteur", Thruster, [0.0, 0.0, 3.9], [1.1, 1.1, 4.8])
            .weighing(1_450.0)
            .with("thrust", 106_000.0)
            // Avec la postcombustion : 2 kg de carburant par heure et par kilo de poussée.
            .with("isp", 1_800.0)
            .with("jet", 1.0),
        Part::new("réservoirs", Tank, [0.0, 0.2, -1.6], [1.2, 1.0, 3.6])
            .weighing(100.0)
            .with("capacity", 1_400.0)
            .with("density", 0.8),
        Part::new("siège", Seat, [0.0, 0.6, -4.2], [0.6, 1.2, 1.0]).weighing(180.0),
        Part::new("roue avant", Wheel, [0.0, -1.45, -3.6], [0.16, 0.46, 0.46])
            .weighing(30.0)
            .with("steer", 30.0)
            .with("retract", 1.0),
        Part::new(
            "roues principales",
            Wheel,
            [1.15, -1.4, 0.35],
            [0.22, 0.68, 0.68],
        )
        .weighing(60.0)
        .mirrored()
        .with("retract", 1.0),
        leg("jambe avant", 0.0, -3.6),
        leg("jambes principales", 1.05, 0.35).mirrored(),
        Part::new("freins", Brake, [1.15, -1.4, 0.35], [0.08, 0.3, 0.3])
            .weighing(25.0)
            .mirrored()
            .with("force", 0.25),
    ]
}

fn airliner() -> Vec<Part> {
    use PartKind::{Body, Brake, Load, Seat, Suspension, Tank, Thruster, Wheel, Wing};
    let leg = |name: &str, x: f32, z: f32| {
        Part::new(name, Suspension, [x, -2.6, z], [0.3, 1.6, 0.3])
            .weighing(400.0)
            .with("frequency", 1.2)
            .with("bump", 0.6)
            .with("rebound", 0.9)
            .with("travel", 0.4)
    };
    vec![
        Part::new("fuselage", Body, [0.0, 0.0, 1.0], [4.0, 4.1, 37.0])
            .weighing(20_000.0)
            .with("drag", 0.1)
            .with("drag_side", 0.5),
        Part::new("ailes", Wing, [9.3, -0.9, 0.4], [15.0, 0.5, 3.9])
            .weighing(5_500.0)
            .turned([0.0, 0.0, 5.0])
            .mirrored()
            .with("incidence", 2.0)
            .with("camber", 0.3)
            .with("flap", 0.3)
            .with("control", 0.2)
            .with("stall", 16.0),
        Part::new("empennage", Wing, [3.6, 0.9, 16.5], [6.0, 0.25, 2.6])
            .weighing(500.0)
            .mirrored()
            .with("control", 0.35),
        Part::new("dérive", Wing, [0.0, 4.8, 16.0], [5.8, 0.3, 3.8])
            .turned([0.0, 0.0, 90.0])
            .weighing(600.0)
            .with("control", 0.35),
        Part::new("réacteurs", Thruster, [5.7, -1.9, -2.2], [2.0, 2.0, 3.6])
            .weighing(2_600.0)
            .mirrored()
            .with("thrust", 118_000.0)
            .with("isp", 6_000.0)
            .with("jet", 1.0),
        Part::new("réservoirs", Tank, [4.0, -0.9, 0.2], [5.0, 0.4, 2.5])
            .weighing(100.0)
            .mirrored()
            .with("capacity", 7_500.0)
            .with("density", 0.8),
        Part::new("pilotes", Seat, [0.5, 0.1, -14.5], [0.6, 1.3, 0.8])
            .weighing(95.0)
            .mirrored(),
        Part::new("passagers", Load, [0.0, 0.0, -0.5], [3.4, 1.5, 24.0]).weighing(13_000.0),
        Part::new("roue avant", Wheel, [0.0, -3.4, -12.5], [0.45, 0.9, 0.9])
            .weighing(150.0)
            .with("steer", 40.0)
            .with("retract", 1.0),
        Part::new(
            "roues principales",
            Wheel,
            [3.4, -3.3, 1.9],
            [0.9, 1.2, 1.2],
        )
        .weighing(400.0)
        .mirrored()
        .with("retract", 1.0),
        leg("jambe avant", 0.0, -12.5),
        leg("jambes principales", 3.4, 1.9).mirrored(),
        Part::new("freins", Brake, [3.4, -3.3, 1.9], [0.2, 0.5, 0.5])
            .weighing(100.0)
            .mirrored()
            .with("force", 0.2),
    ]
}

fn balloon() -> Vec<Part> {
    use PartKind::{Balloon, Body, Seat, Tank};
    vec![
        Part::new("nacelle", Body, [0.0, 0.0, 0.0], [1.4, 1.1, 1.2])
            .weighing(110.0)
            .with("drag", 1.0)
            .with("drag_side", 1.0),
        Part::new("enveloppe", Balloon, [0.0, 12.5, 0.0], [16.0, 18.0, 16.0]).weighing(120.0),
        Part::new(
            "bouteilles de gaz",
            Tank,
            [0.45, -0.1, 0.35],
            [0.35, 0.8, 0.35],
        )
        .weighing(45.0)
        .mirrored()
        .with("capacity", 0.0),
        Part::new("passagers", Seat, [0.35, 0.2, -0.2], [0.45, 1.5, 0.4])
            .weighing(80.0)
            .mirrored(),
    ]
}

fn parachute() -> Vec<Part> {
    use PartKind::{Body, Parachute, Seat};
    vec![
        // Le parachutiste, à plat ventre : c'est lui que l'air freine avant l'ouverture.
        Part::new("harnais", Body, [0.0, 0.0, 0.0], [0.6, 1.0, 0.9])
            .weighing(12.0)
            .with("drag", 1.0)
            .with("drag_side", 1.2),
        Part::new("parachutiste", Seat, [0.0, 0.0, 0.0], [0.5, 1.2, 0.4]).weighing(80.0),
        Part::new("voile", Parachute, [0.0, 5.5, 0.0], [7.6, 1.0, 3.6])
            .weighing(5.0)
            .with("glide", 2.5),
    ]
}

fn helicopter() -> Vec<Part> {
    use PartKind::{Body, Chassis, Engine, Rotor, Seat, Tank, Wing};
    vec![
        Part::new("cabine", Body, [0.0, 0.0, -0.2], [1.3, 1.6, 3.4])
            .weighing(230.0)
            .with("drag", 0.45),
        Part::new(
            "poutre de queue",
            Chassis,
            [0.0, 0.35, 4.0],
            [0.25, 0.25, 5.2],
        )
        .weighing(45.0),
        Part::new("patins", Chassis, [0.0, -1.0, -0.1], [1.9, 0.08, 2.8]).weighing(25.0),
        Part::new("moteur", Engine, [0.0, 0.0, 1.0], [0.8, 0.8, 0.9])
            .weighing(180.0)
            .with("power_kw", 180.0)
            .with("redline_rpm", 2800.0),
        Part::new("rotor principal", Rotor, [0.0, 1.7, 0.1], [10.0, 0.1, 10.0]).weighing(65.0),
        Part::new("rotor de queue", Rotor, [0.2, 0.6, 6.4], [1.5, 0.1, 1.5])
            .turned([0.0, 0.0, 90.0])
            .weighing(6.0),
        Part::new("stabilisateur", Wing, [0.0, 0.4, 5.8], [1.4, 0.05, 0.4]).weighing(6.0),
        Part::new("réservoir", Tank, [0.0, 0.1, 0.45], [1.0, 0.6, 0.4])
            .weighing(12.0)
            .with("capacity", 120.0),
        Part::new("sièges avant", Seat, [0.33, -0.1, -0.9], [0.5, 1.1, 0.6])
            .weighing(85.0)
            .mirrored(),
    ]
}

fn drone() -> Vec<Part> {
    use PartKind::{Chassis, Engine, Rotor, Tank};
    vec![
        Part::new("cadre", Chassis, [0.0, 0.0, 0.0], [0.35, 0.12, 0.35]).weighing(0.7),
        Part::new("moteurs", Engine, [0.0, 0.03, 0.0], [0.1, 0.05, 0.1])
            .weighing(0.4)
            .with("power_kw", 0.8)
            .with("electric", 1.0)
            .with("redline_rpm", 12_000.0),
        Part::new(
            "rotors avant",
            Rotor,
            [0.25, 0.08, -0.25],
            [0.28, 0.02, 0.28],
        )
        .weighing(0.02)
        .mirrored(),
        Part::new(
            "rotors arrière",
            Rotor,
            [0.25, 0.08, 0.25],
            [0.28, 0.02, 0.28],
        )
        .weighing(0.02)
        .mirrored(),
        Part::new("batterie", Tank, [0.0, -0.03, 0.0], [0.08, 0.05, 0.15])
            .weighing(0.8)
            .with("capacity", 0.16)
            .with("density", 0.0),
    ]
}

fn sailboat() -> Vec<Part> {
    use PartKind::{Hull, Load, Sail, Seat, Wing};
    vec![
        Part::new("coque", Hull, [0.0, 0.0, 0.0], [2.7, 1.3, 8.0])
            .weighing(1150.0)
            // Croiseur : étrave fine, fond qui remonte, tableau hors de l'eau.
            .shaped(&[
                [-1.0, 0.04, 0.2, 1.12, 3.0],
                [-0.85, 0.26, -0.35, 1.06, 2.8],
                [-0.6, 0.58, -0.68, 1.0, 2.5],
                [-0.3, 0.86, -0.93, 0.95, 2.3],
                [0.0, 1.0, -1.0, 0.92, 2.2],
                [0.3, 0.98, -0.9, 0.9, 2.2],
                [0.6, 0.86, -0.62, 0.92, 2.2],
                [0.85, 0.72, -0.33, 0.95, 2.2],
                [1.0, 0.62, -0.1, 0.98, 2.2],
            ])
            // Le bassin compte la forme avec les vagues.
            .with("drag", 0.01)
            .with("compartments", 3.0)
            .with("pump", 60.0),
        Part::new("quille", Wing, [0.0, -1.1, 0.0], [1.1, 0.12, 1.1])
            .turned([0.0, 0.0, 90.0])
            .weighing(120.0),
        Part::new("lest", Load, [0.0, -1.75, 0.0], [0.35, 0.25, 1.5]).weighing(1000.0),
        Part::new("safran", Wing, [0.0, -0.75, 3.7], [1.0, 0.06, 0.4])
            .turned([0.0, 0.0, 90.0])
            .weighing(25.0)
            .with("control", 1.0),
        Part::new("grand-voile", Sail, [0.0, 5.4, 0.9], [0.05, 8.6, 3.0]).weighing(60.0),
        Part::new("foc", Sail, [0.0, 4.4, -2.0], [0.05, 7.0, 2.2]).weighing(25.0),
        Part::new("équipage", Seat, [0.5, 0.55, 2.0], [0.5, 0.9, 0.5])
            .weighing(75.0)
            .mirrored(),
    ]
}

/// Cargo de 100 m : proportions courantes d'un caboteur (Cb 0,74), gouvernail d'un soixantième
/// de la surface de dérive.
fn cargo() -> Vec<Part> {
    use PartKind::{Body, Engine, Hull, Load, Propeller, Seat, Tank, Wing};
    vec![
        Part::new("coque", Hull, [0.0; 3], [16.0, 9.0, 100.0])
            .weighing(1_900_000.0)
            .shaped(&[
                [-1.0, 0.05, -0.6, 1.25, 3.0],
                [-0.9, 0.22, -1.0, 1.15, 3.0],
                [-0.72, 0.6, -1.0, 1.05, 5.0],
                [-0.45, 0.98, -1.0, 1.0, 14.0],
                [0.2, 1.0, -1.0, 1.0, 14.0],
                [0.55, 0.9, -1.0, 1.0, 6.0],
                [0.82, 0.6, -0.8, 1.0, 3.0],
                [1.0, 0.45, 0.2, 1.0, 4.0],
            ])
            .with("drag", 0.03)
            .with("drag_side", 0.8)
            .with("compartments", 6.0)
            .with("pump", 6_000.0),
        Part::new("cargaison", Load, [0.0, 0.0, -1.6], [13.0, 6.5, 82.0]).weighing(5_000_000.0),
        Part::new("château", Body, [0.0, 9.0, 38.0], [14.0, 9.0, 12.0])
            .weighing(200_000.0)
            .with("drag", 0.8),
        Part::new("moteur", Engine, [0.0, -2.0, 34.0], [3.0, 4.0, 8.0])
            .weighing(80_000.0)
            .with("power_kw", 3_600.0)
            .with("redline_rpm", 600.0),
        Part::new("soutes", Tank, [0.0, -3.4, 24.0], [10.0, 1.5, 8.0])
            .weighing(10_000.0)
            .with("capacity", 120_000.0)
            .with("density", 0.9),
        Part::new("hélice", Propeller, [0.0, -2.6, 45.5], [3.8, 3.8, 0.6])
            .weighing(8_000.0)
            .with("efficiency", 0.7)
            .with("reverse", 0.7),
        Part::new("gouvernail", Wing, [0.0, -2.2, 48.5], [4.6, 0.4, 2.5])
            .turned([0.0, 0.0, 90.0])
            .weighing(12_000.0)
            .with("control", 1.0)
            .with("travel", 35.0),
        Part::new("passerelle", Seat, [0.0, 12.0, 34.0], [0.6, 1.2, 0.6]).weighing(90.0),
    ]
}

/// Pétrolier KVLCC2 (centre coréen KRISO), la carène de référence des essais de manœuvre :
/// 320 × 58 m, tirant d'eau 20,8 m, 312 600 m³.
fn tanker() -> Vec<Part> {
    use PartKind::{Body, Engine, Hull, Load, Propeller, Seat, Tank, Wing};
    vec![
        Part::new("coque", Hull, [0.0; 3], [58.0, 30.0, 320.0])
            .weighing(40_000_000.0)
            .shaped(&[
                [-1.0, 0.12, -0.95, 1.1, 3.0],
                [-0.95, 0.42, -1.0, 1.05, 3.0],
                [-0.86, 0.78, -1.0, 1.0, 6.0],
                [-0.72, 0.98, -1.0, 1.0, 20.0],
                [-0.6, 1.0, -1.0, 1.0, 30.0],
                [0.1, 1.0, -1.0, 1.0, 30.0],
                [0.42, 0.93, -1.0, 1.0, 8.0],
                [0.72, 0.68, -0.95, 1.0, 3.0],
                [0.92, 0.5, -0.3, 1.0, 3.0],
                [1.0, 0.4, 0.3, 1.0, 4.0],
            ])
            .with("tank", 2.0)
            .with("drag", 0.02)
            .with("drag_side", 0.8)
            .with("compartments", 6.0)
            .with("pump", 60_000.0),
        Part::new("cargaison", Load, [0.0, 3.4, -17.0], [50.0, 24.0, 262.0])
            .weighing(268_000_000.0),
        Part::new("château", Body, [0.0, 24.0, 130.0], [46.0, 18.0, 18.0])
            .weighing(1_500_000.0)
            .with("drag", 0.8),
        Part::new("moteur", Engine, [0.0, -4.0, 120.0], [8.0, 14.0, 22.0])
            .weighing(1_000_000.0)
            .with("power_kw", 25_000.0)
            .with("redline_rpm", 80.0),
        Part::new("soutes", Tank, [0.0, 0.0, 112.0], [40.0, 10.0, 10.0])
            .weighing(100_000.0)
            .with("capacity", 2_000_000.0)
            .with("density", 0.95),
        Part::new("hélice", Propeller, [0.0, -9.2, 153.0], [9.86, 9.86, 1.2])
            .weighing(70_000.0)
            .with("efficiency", 0.7)
            .with("reverse", 0.7),
        Part::new("gouvernail", Wing, [0.0, -7.1, 160.0], [15.8, 1.2, 7.12])
            .turned([0.0, 0.0, 90.0])
            .weighing(150_000.0)
            .with("control", 1.0)
            .with("travel", 35.0),
        Part::new("passerelle", Seat, [0.0, 31.0, 122.0], [0.6, 1.2, 0.6]).weighing(90.0),
    ]
}

fn submarine() -> Vec<Part> {
    use PartKind::{Ballast, Body, Engine, Hull, Load, Propeller, Sonar, Tank, Wing};
    vec![
        Part::new("coque épaisse", Hull, [0.0, 0.0, 0.0], [2.2, 2.2, 7.0])
            .weighing(8800.0)
            .with("fullness", 0.72)
            .with("drag", 0.15)
            .with("compartments", 3.0)
            .with("thickness", 0.012)
            .made_of("steel"),
        Part::new("kiosque", Body, [0.0, 1.5, -0.6], [0.8, 0.9, 1.6])
            .weighing(400.0)
            .with("drag", 0.3),
        Part::new("lest", Load, [0.0, -0.85, -0.51], [0.7, 0.35, 4.4]).weighing(10_000.0),
        Part::new("moteur", Engine, [0.0, -0.1, 2.5], [0.8, 0.8, 1.0])
            .weighing(900.0)
            .with("power_kw", 75.0)
            .with("electric", 1.0)
            .with("redline_rpm", 1500.0),
        Part::new("hélice", Propeller, [0.0, 0.0, 3.9], [1.3, 1.3, 0.25])
            .weighing(80.0)
            .with("efficiency", 0.7),
        Part::new("batterie", Tank, [0.0, -0.5, -0.8], [1.2, 0.5, 2.0])
            .weighing(1900.0)
            .with("capacity", 250.0)
            .with("density", 0.0),
        Part::new("ballast avant", Ballast, [0.0, 0.1, -2.4], [1.4, 1.0, 1.2]).weighing(120.0),
        Part::new("ballast arrière", Ballast, [0.0, 0.1, 2.4], [1.4, 1.0, 1.2]).weighing(120.0),
        Part::new("barres avant", Wing, [1.5, 0.0, -2.6], [0.9, 0.08, 0.6])
            .weighing(40.0)
            .mirrored()
            .with("control", 1.0),
        Part::new("barres arrière", Wing, [1.1, 0.0, 3.2], [1.1, 0.08, 0.8])
            .weighing(50.0)
            .mirrored()
            .with("control", 0.8),
        Part::new("gouvernail", Wing, [0.0, 0.0, 3.3], [2.4, 0.08, 0.8])
            .turned([0.0, 0.0, 90.0])
            .weighing(90.0)
            .with("control", 0.8),
        Part::new("sonar", Sonar, [0.0, -0.3, -3.3], [0.5, 0.5, 0.4]).weighing(60.0),
    ]
}

fn spaceship() -> Vec<Part> {
    use PartKind::{Body, Chassis, Seat, Tank, Thruster, Wing};
    let nozzle = [0.5, 0.5, 0.7];
    vec![
        Part::new("fuselage", Body, [0.0, 0.0, 0.0], [2.6, 1.7, 8.0])
            .weighing(1500.0)
            .with("drag", 0.25),
        Part::new("structure", Chassis, [0.0, -0.4, 0.0], [2.0, 0.4, 7.0]).weighing(700.0),
        Part::new(
            "propulseur principal",
            Thruster,
            [0.0, 0.0, 4.2],
            [0.9, 0.9, 1.2],
        )
        .weighing(280.0)
        .with("thrust", 45_000.0)
        .with("isp", 9000.0)
        .with("gimbal", 6.0),
        Part::new("rétrofusées", Thruster, [1.0, 0.0, -3.4], [0.4, 0.4, 0.6])
            .turned([0.0, 180.0, 0.0])
            .weighing(50.0)
            .mirrored()
            .with("thrust", 9000.0)
            .with("isp", 9000.0),
        Part::new("sustentation avant", Thruster, [1.3, -0.5, -2.6], nozzle)
            .turned([90.0, 0.0, 0.0])
            .weighing(70.0)
            .mirrored()
            .with("thrust", 17_000.0)
            .with("isp", 9000.0),
        Part::new("sustentation arrière", Thruster, [1.3, -0.5, 2.6], nozzle)
            .turned([90.0, 0.0, 0.0])
            .weighing(70.0)
            .mirrored()
            .with("thrust", 17_000.0)
            .with("isp", 9000.0),
        Part::new("ailerons", Wing, [2.2, 0.0, 2.6], [1.8, 0.12, 1.6])
            .weighing(60.0)
            .mirrored(),
        Part::new("réservoir", Tank, [0.0, -0.1, 1.0], [1.6, 0.9, 1.8])
            .weighing(90.0)
            .with("capacity", 900.0)
            .with("density", 0.8),
        Part::new("sièges", Seat, [0.5, 0.0, -2.4], [0.6, 1.1, 0.8])
            .weighing(90.0)
            .mirrored(),
    ]
}
