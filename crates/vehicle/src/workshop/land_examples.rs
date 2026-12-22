//! Exemples d'engins terrestres (phase 167) : deux-roues, quad, remorques, trains et engins
//! de chantier. Dimensions et masses de véhicules courants.

use super::design::Design;
use super::examples::{CarSpec, car};
use super::land::Towed;
use super::part::{Part, PartKind};
use crate::params::VehicleKind;

/// Remorques et wagons prêts à atteler : nom et présentation.
pub const TRAILERS: &[(&str, &str)] = &[
    ("remorque", "petite remorque à un essieu, 600 kg chargée"),
    ("caravane", "caravane de 1 300 kg, un essieu"),
    ("semi-remorque", "semi-remorque de 24 tonnes, trois essieux"),
    ("wagon", "wagon couvert de 60 tonnes, chargé"),
    ("voiture-voyageurs", "voiture de train de 45 tonnes, 26 m"),
];

/// Plan d'une remorque ou d'un wagon.
#[must_use]
pub fn trailer(name: &str) -> Option<Design> {
    Some(match name {
        "remorque" => light_trailer(false),
        "caravane" => light_trailer(true),
        "semi-remorque" => semi(),
        "wagon" => wagon(false),
        "voiture-voyageurs" => wagon(true),
        _ => return None,
    })
}

/// Plan d'un engin terrestre complet.
pub(super) fn land(name: &str) -> Option<Design> {
    let bike = |spec: &Bike| Design::new(VehicleKind::Moto, two_wheels(spec));
    let behind = |mut design: Design, name: &str, count: u8| {
        design
            .trailers
            .extend(trailer(name).map(|design| Towed { count, design }));
        design
    };
    let road = |parts| Design::new(VehicleKind::Car, parts);
    Some(match name {
        "moto" => bike(&ROADSTER),
        "moto-sport" => bike(&Bike {
            mass: 200.0,
            power_kw: 145.0,
            redline: 14_000.0,
            grip: 1.3,
            drag: 0.33,
            brakes: [0.85, 0.3],
            ..ROADSTER
        }),
        "moto-cross" => bike(&Bike {
            mass: 112.0,
            base: 1.48,
            wheel: [0.1, 0.68],
            power_kw: 40.0,
            redline: 13_000.0,
            grip: 1.0,
            clearance: 0.33,
            travel: 0.3,
            springs: [1.4, 1.5],
            drag: 0.5,
            fairing: 0.35,
            ..ROADSTER
        }),
        "scooter" => bike(&Bike {
            mass: 125.0,
            base: 1.34,
            wheel: [0.11, 0.5],
            power_kw: 9.0,
            redline: 9000.0,
            grip: 0.95,
            clearance: 0.14,
            drag: 0.48,
            fairing: 0.9,
            brakes: [0.5, 0.3],
            ..ROADSTER
        }),
        "velo" => bike(&BICYCLE),
        "vtt" => bike(&Bike {
            mass: 13.0,
            wheel: [0.057, 0.73],
            grip: 0.95,
            travel: 0.12,
            springs: [2.0, 2.4],
            drag: 0.42,
            ..BICYCLE
        }),
        "quad" => quad(),
        "voiture-caravane" => {
            let mut hauler = car(&CarSpec::named("tout-terrain")?);
            hauler.parts.push(
                Part::new(
                    "boule",
                    PartKind::Hitch,
                    [0.0, -0.2, 2.45],
                    [0.06, 0.06, 0.3],
                )
                .weighing(12.0),
            );
            behind(hauler, "caravane", 1)
        }
        "camion-remorque" => behind(tractor(), "semi-remorque", 1),
        "train" => behind(locomotive(), "voiture-voyageurs", 5),
        "train-marchandises" => {
            let mut head = locomotive();
            for p in &mut head.parts {
                if p.kind == PartKind::Bogie {
                    p.settings.insert("fill_time".into(), 20.0);
                }
            }
            behind(head, "wagon", 20)
        }
        "pelleteuse" => road(excavator()),
        "bulldozer" => road(bulldozer()),
        "chargeuse" => road(loader()),
        _ => return None,
    })
}

struct Bike {
    /// Masse sans pilote (kg).
    mass: f32,
    /// Masse du pilote (kg).
    rider: f32,
    /// Empattement (m).
    base: f32,
    /// Largeur et diamètre des roues (m).
    wheel: [f32; 2],
    power_kw: f32,
    redline: f32,
    grip: f32,
    /// Garde au sol du moteur (m).
    clearance: f32,
    travel: f32,
    springs: [f32; 2],
    /// Traînée du pilote et de la moto : Cx × surface (m²).
    drag: f32,
    /// Part de carénage : 0 = aucun.
    fairing: f32,
    brakes: [f32; 2],
    /// Pédales au lieu d'un moteur et d'un réservoir.
    pedals: bool,
}

const ROADSTER: Bike = Bike {
    mass: 190.0,
    rider: 80.0,
    base: 1.42,
    wheel: [0.14, 0.62],
    power_kw: 55.0,
    redline: 10_500.0,
    grip: 1.1,
    clearance: 0.22,
    travel: 0.12,
    springs: [1.9, 2.1],
    drag: 0.42,
    fairing: 1.0,
    brakes: [0.65, 0.3],
    pedals: false,
};

const BICYCLE: Bike = Bike {
    mass: 9.0,
    rider: 75.0,
    base: 1.0,
    wheel: [0.028, 0.68],
    power_kw: 0.4,
    redline: 300.0,
    grip: 0.95,
    clearance: 0.27,
    travel: 0.02,
    springs: [5.0, 5.0],
    drag: 0.35,
    fairing: 0.0,
    brakes: [0.55, 0.35],
    pedals: true,
};

fn two_wheels(b: &Bike) -> Vec<Part> {
    use PartKind::{Body, Brake, Chassis, Engine, Seat, Suspension, Tank, Wheel};
    let [width, across] = b.wheel;
    // Origine à la hauteur des moyeux.
    let (hub, ground, half) = (0.0, -across * 0.5, b.base * 0.5);
    let floor = ground + b.clearance;
    let saddle = ground + if b.pedals { 0.95 } else { 0.8 };
    let tyre = [width, across, across];
    let slim = if b.pedals { 0.05 } else { 0.18 };
    let engine = if b.pedals {
        [0.16, 0.2, 0.3]
    } else {
        [0.34, 0.36, 0.4]
    };
    let m = b.mass;
    let mut parts = vec![
        Part::new(
            "cadre",
            Chassis,
            [0.0, 0.5 * (floor + saddle) + 0.05, 0.0],
            [slim, (saddle - floor) * 0.7, b.base * 0.65],
        )
        .weighing(m * 0.25),
        Part::new(
            if b.pedals { "pédalier" } else { "moteur" },
            Engine,
            [0.0, floor + engine[1] * 0.5, 0.02],
            engine,
        )
        .weighing(m * if b.pedals { 0.15 } else { 0.32 })
        .with("power_kw", b.power_kw)
        .with("electric", f32::from(u8::from(b.pedals)))
        .with("redline_rpm", b.redline),
        Part::new("roue avant", Wheel, [0.0, hub, -half], tyre)
            .weighing(m * if b.pedals { 0.12 } else { 0.055 })
            .with("steer", 35.0)
            .with("grip", b.grip),
        Part::new("roue arrière", Wheel, [0.0, hub, half], tyre)
            .weighing(m * if b.pedals { 0.14 } else { 0.07 })
            .with("drive", 1.0)
            .with("grip", b.grip),
        Part::new(
            "fourche",
            Suspension,
            [0.0, across * 0.55, -half + 0.12],
            [width + 0.06, across, 0.05],
        )
        .weighing(m * 0.07)
        .with("frequency", b.springs[0])
        .with("travel", b.travel),
        Part::new(
            "amortisseur arrière",
            Suspension,
            [0.0, across * 0.4, half - 0.2],
            [0.06, across * 0.55, 0.06],
        )
        .weighing(m * 0.03)
        .with("frequency", b.springs[1])
        .with("travel", b.travel),
        Part::new(
            "frein avant",
            Brake,
            [0.0, hub, -half],
            [width * 0.8, across * 0.45, across * 0.45],
        )
        .weighing(m * 0.025)
        .with("force", b.brakes[0]),
        Part::new(
            "frein arrière",
            Brake,
            [0.0, hub, half],
            [width * 0.5, across * 0.35, across * 0.35],
        )
        .weighing(m * 0.015)
        .with("force", b.brakes[1]),
        Part::new("pilote", Seat, [0.0, saddle + 0.32, 0.12], [0.4, 0.8, 0.45]).weighing(b.rider),
    ];
    let used: f32 = parts
        .iter()
        .filter(|p| p.kind != Seat)
        .filter_map(|p| p.mass)
        .sum();
    let left = (m - used).max(0.5);
    let skin = 0.25 + 0.5 * b.fairing;
    // Le pilote prend le vent autant que la moto : la traînée de l'ensemble va au carénage.
    parts.push(
        Part::new(
            if b.pedals {
                "guidon et selle"
            } else {
                "carénage"
            },
            Body,
            [0.0, saddle - 0.02, -0.1],
            [0.45, skin.max(0.3) * 0.9, b.base * 0.8],
        )
        .weighing(left * if b.pedals { 1.0 } else { 0.55 })
        .with("drag", b.drag / (0.45 * skin.max(0.3) * 0.9)),
    );
    if !b.pedals {
        parts.push(
            Part::new(
                "réservoir",
                Tank,
                [0.0, saddle + 0.06, -0.22],
                [0.24, 0.2, 0.42],
            )
            .weighing(left * 0.15)
            .with("capacity", (left * 0.3 / 0.745).clamp(4.0, 25.0)),
        );
    }
    parts
}

fn quad() -> Design {
    let mut design = car(&CarSpec {
        size: [1.95, 1.25, 1.05],
        mass: 370.0,
        power_kw: 35.0,
        redline: 8000.0,
        electric: false,
        drive: (true, true),
        wheel: 0.62,
        clearance: 0.26,
        drag: 0.8,
        grip: 0.72,
        engine_at: 0.05,
        wing: false,
    });
    for p in &mut design.parts {
        match p.kind {
            // Les ailes et le nez, étroits : le pilote est à califourchon dessus.
            PartKind::Body => {
                p.size = [0.5, 0.35, 1.7];
                p.position = [0.0, 0.3, 0.0];
                p.settings.insert("drag".into(), 3.0);
            }
            PartKind::Seat => {
                p.name = "pilote".into();
                p.mirror = false;
                p.size = [0.45, 0.85, 0.5];
                p.position = [0.0, 0.75, 0.15];
                p.mass = Some(80.0);
            }
            _ => {}
        }
    }
    design
}

/// Remorque à un essieu, attelée à une boule à 0,45 m du sol.
fn light_trailer(caravan: bool) -> Design {
    use PartKind::{Body, Brake, Chassis, Hitch, Load, Suspension, Wheel};
    let (width, height, length, mass, r) = if caravan {
        (2.2, 2.3, 5.0, 1300.0, 0.33)
    } else {
        (1.5, 0.55, 2.4, 600.0, 0.28)
    };
    // Origine au milieu du plancher ; le timon dépasse d'un mètre vingt devant.
    let ground = -0.55;
    let hub = ground + r;
    let nose = -length * 0.5 - 1.2;
    let track = if caravan { 0.98 } else { 0.85 };
    let tyre = [0.18, 2.0 * r, 2.0 * r];
    let mut parts = vec![
        Part::new(
            "châssis",
            Chassis,
            [0.0, 0.0, 0.0],
            [width * 0.85, 0.1, length],
        )
        .weighing(mass * 0.2),
        Part::new("timon", Chassis, [0.0, 0.0, nose + 0.65], [0.1, 0.1, 1.3]).weighing(mass * 0.03),
        Part::new("attelage", Hitch, [0.0, -0.1, nose], [0.06, 0.06, 0.15]).weighing(4.0),
        Part::new("roues", Wheel, [track, hub, 0.18], tyre)
            .weighing(18.0)
            .mirrored(),
        Part::new(
            "suspension",
            Suspension,
            [track - 0.15, hub, 0.18],
            [0.08, 0.3, 0.08],
        )
        .weighing(8.0)
        .mirrored()
        .with("frequency", 1.7)
        .with("travel", 0.1),
        Part::new(
            "freins",
            Brake,
            [track - 0.1, hub, 0.18],
            [0.05, 0.25, 0.25],
        )
        .weighing(6.0)
        .mirrored()
        .with("force", 0.5),
        Part::new(
            if caravan { "cellule" } else { "caisse" },
            Body,
            [0.0, 0.05 + height * 0.5, 0.0],
            [width, height, length],
        )
        .weighing(mass * if caravan { 0.45 } else { 0.12 })
        .with("drag", if caravan { 0.7 } else { 0.9 }),
    ];
    let used: f32 = parts
        .iter()
        .map(|p| p.mass.unwrap_or(0.0) * if p.mirror { 2.0 } else { 1.0 })
        .sum();
    let height = if caravan { 0.35 } else { 0.4 };
    parts.push(
        Part::new(
            "chargement",
            Load,
            [0.0, 0.05 + height * 0.5, -0.25],
            [width * 0.7, height, length * 0.4],
        )
        .weighing((mass - used).max(1.0)),
    );
    Design::new(VehicleKind::Car, parts)
}

fn semi() -> Design {
    use PartKind::{Body, Brake, Chassis, Hitch, Load, Suspension, Wheel};
    // Origine au plancher, à 1,25 m du sol.
    let (r, z) = (0.5, 3.4);
    let hub = -1.25 + r;
    let mut parts = vec![
        Part::new("châssis", Chassis, [0.0, -0.1, 0.0], [1.2, 0.25, 13.4]).weighing(2600.0),
        Part::new("pivot", Hitch, [0.0, -0.12, -5.3], [0.09, 0.09, 0.12])
            .weighing(40.0)
            .with("saddle", 1.0),
        Part::new("caisse", Body, [0.0, 1.4, 0.0], [2.55, 2.7, 13.6])
            .weighing(2700.0)
            .with("drag", 0.55),
        Part::new("chargement", Load, [0.0, 0.8, 0.0], [2.3, 1.4, 12.0]).weighing(16_500.0),
    ];
    for (i, name) in ["essieu 1", "essieu 2", "essieu 3"].iter().enumerate() {
        let z = z + (i as f32 - 1.0) * 1.35;
        parts.push(
            Part::new(name, Wheel, [1.02, hub, z], [0.38, 2.0 * r, 2.0 * r])
                .weighing(110.0)
                .mirrored()
                .with("pressure", 9.0)
                .with("grip", 0.8),
        );
        parts.push(
            Part::new(
                &format!("suspension {}", i + 1),
                Suspension,
                [0.6, hub + 0.1, z],
                [0.15, 0.4, 0.15],
            )
            .weighing(60.0)
            .mirrored()
            .with("frequency", 1.6)
            .with("travel", 0.12),
        );
        parts.push(
            Part::new(
                &format!("frein {}", i + 1),
                Brake,
                [0.8, hub, z],
                [0.12, 0.43, 0.43],
            )
            .weighing(45.0)
            .mirrored()
            .with("force", 0.2),
        );
    }
    Design::new(VehicleKind::Car, parts)
}

/// Tracteur routier : la sellette est juste devant l'essieu arrière.
fn tractor() -> Design {
    let mut design = car(&CarSpec {
        size: [5.9, 2.5, 3.6],
        mass: 7800.0,
        power_kw: 340.0,
        redline: 2100.0,
        electric: false,
        drive: (false, true),
        wheel: 1.0,
        clearance: 0.4,
        drag: 0.55,
        grip: 0.8,
        engine_at: -1.0,
        wing: false,
    });
    for p in &mut design.parts {
        match (p.kind, p.name.as_str()) {
            (PartKind::Body, _) => {
                // La cabine n'occupe que l'avant.
                p.size[2] = 2.3;
                p.position[2] = -1.75;
            }
            (PartKind::Chassis, _) => p.size[0] = 0.9,
            (PartKind::Seat, _) => p.position[2] = -1.6,
            // Coussins d'air : raides à vide, justes avec dix tonnes sur la sellette.
            (PartKind::Suspension, "suspension arrière") => {
                p.settings.insert("frequency".into(), 3.2);
            }
            _ => {}
        }
    }
    design.parts.push(
        Part::new(
            "sellette",
            PartKind::Hitch,
            [0.0, 0.18, 1.5],
            [0.35, 0.1, 0.6],
        )
        .weighing(180.0)
        .with("saddle", 1.0),
    );
    design
}

fn bogies(apart: f32, wheel: f32, mass: f32, drive: f32, brake: f32) -> [Part; 2] {
    let y = -1.1 + wheel * 0.5;
    [("bogie avant", -1.0), ("bogie arrière", 1.0)].map(|(name, side)| {
        Part::new(
            name,
            PartKind::Bogie,
            [0.0, y, side * apart * 0.5],
            [2.2, wheel, 2.6 + wheel * 0.5],
        )
        .weighing(mass)
        .with("drive", drive)
        .with("brake", brake)
    })
}

/// Locomotive électrique de 84 tonnes, alimentée par la voie.
fn locomotive() -> Design {
    use PartKind::{Body, Chassis, Engine, Seat};
    // Origine au plancher, à 1,1 m du rail.
    let mut parts = vec![
        Part::new("châssis", Chassis, [0.0, -0.1, 0.0], [2.6, 0.35, 18.0]).weighing(16_000.0),
        Part::new("caisse", Body, [0.0, 1.5, 0.0], [2.95, 2.9, 18.6])
            .weighing(14_000.0)
            .with("drag", 0.6),
        Part::new("moteurs", Engine, [0.0, 0.9, 0.5], [2.0, 1.7, 9.0])
            .weighing(23_800.0)
            .with("power_kw", 4200.0)
            .with("electric", 1.0)
            .with("redline_rpm", 4000.0),
        Part::new("conducteur", Seat, [0.6, 1.0, -8.0], [0.6, 1.2, 0.6]).weighing(200.0),
    ];
    parts.extend(bogies(9.8, 1.15, 15_000.0, 1.0, 0.11));
    Design::new(VehicleKind::Train, parts)
}

fn wagon(passengers: bool) -> Design {
    use PartKind::{Body, Chassis, Load};
    let (length, apart, shell, load) = if passengers {
        (26.0, 18.0, 18_000.0, 7000.0)
    } else {
        (15.5, 10.5, 7000.0, 38_000.0)
    };
    let mut parts = vec![
        Part::new("châssis", Chassis, [0.0, -0.05, 0.0], [2.5, 0.25, length])
            .weighing(if passengers { 7000.0 } else { 6000.0 }),
        Part::new("caisse", Body, [0.0, 1.45, 0.0], [2.85, 2.7, length + 0.2])
            .weighing(shell)
            .with("drag", 0.1),
        Part::new(
            if passengers {
                "voyageurs"
            } else {
                "chargement"
            },
            Load,
            [0.0, 0.8, 0.0],
            [2.4, 1.3, length * 0.85],
        )
        .weighing(load),
    ];
    parts.extend(bogies(
        apart,
        0.92,
        if passengers { 6500.0 } else { 4500.0 },
        0.0,
        0.1,
    ));
    Design::new(VehicleKind::Train, parts)
}

fn crawler(length: f32, width: f32, height: f32, apart: f32, mass: f32, top: f32) -> Part {
    Part::new(
        "chenilles",
        PartKind::Track,
        [apart * 0.5, -1.0 + height * 0.5, 0.0],
        [width, height, length],
    )
    .weighing(mass)
    .mirrored()
    .with("top_kmh", top)
    // Châssis rigide : les galets n'ont presque pas de débattement.
    .with("frequency", 7.0)
}

/// Segment de bras de `from` à `to` (vue de côté : hauteur, avant négatif).
fn link(name: &str, from: [f32; 2], to: [f32; 2], section: [f32; 2], mass: f32) -> Part {
    let (up, ahead) = (to[0] - from[0], from[1] - to[1]);
    let length = up.hypot(ahead);
    Part::new(
        name,
        PartKind::Arm,
        [0.0, 0.5 * (from[0] + to[0]), 0.5 * (from[1] + to[1])],
        [section[0], section[1], length],
    )
    .turned([up.atan2(ahead).to_degrees(), 0.0, 0.0])
    .weighing(mass)
}

fn hydraulic(part: Part, range: [f32; 2], bore: f32, cylinders: f32, lever: f32) -> Part {
    part.with("low", range[0])
        .with("high", range[1])
        .with("bore", bore)
        .with("cylinders", cylinders)
        .with("lever", lever)
}

/// Pelle de 21 tonnes. Origine sous la tourelle, à un mètre du sol.
fn excavator() -> Vec<Part> {
    use PartKind::{Chassis, Engine, Seat, Tank, Turret};
    vec![
        Part::new(
            "train de roulement",
            Chassis,
            [0.0, -0.45, 0.0],
            [1.9, 0.5, 2.6],
        )
        .weighing(3200.0),
        crawler(4.2, 0.6, 0.9, 2.4, 2100.0, 5.5),
        Part::new("tourelle", Turret, [0.0, 1.05, 0.55], [2.7, 1.9, 3.9])
            .weighing(8000.0)
            .with("speed", 66.0),
        Part::new("moteur", Engine, [0.0, 0.7, 1.7], [1.6, 0.8, 0.9])
            .weighing(900.0)
            .with("power_kw", 118.0)
            .with("redline_rpm", 2000.0),
        Part::new("réservoir", Tank, [0.9, 0.5, 0.2], [0.6, 0.8, 1.0])
            .weighing(60.0)
            .with("capacity", 380.0)
            .with("density", 0.84),
        Part::new("conducteur", Seat, [-0.7, 1.0, -0.6], [0.6, 1.2, 0.6]).weighing(90.0),
        hydraulic(
            link("flèche", [0.7, -0.5], [4.3, -4.79], [0.55, 0.7], 1700.0),
            [-65.0, 22.0],
            120.0,
            2.0,
            0.8,
        )
        .with("flow", 300.0),
        hydraulic(
            link("balancier", [4.3, -4.79], [1.67, -6.02], [0.4, 0.55], 900.0),
            [-50.0, 60.0],
            135.0,
            1.0,
            0.7,
        )
        .with("flow", 260.0),
        hydraulic(
            link("godet", [1.67, -6.02], [0.35, -5.54], [1.2, 1.0], 800.0),
            [-50.0, 100.0],
            115.0,
            1.0,
            0.45,
        )
        .with("flow", 200.0)
        .with("tool", 1.0),
    ]
}

/// Bouteur de 18 tonnes : la lame se lève et force sur le sol.
fn bulldozer() -> Vec<Part> {
    use PartKind::{Body, Chassis, Engine, Seat, Tank};
    vec![
        Part::new("châssis", Chassis, [0.0, -0.2, 0.0], [1.4, 0.6, 3.6]).weighing(4500.0),
        crawler(3.4, 0.6, 1.05, 2.0, 2600.0, 10.0),
        Part::new("capot", Body, [0.0, 0.55, -0.9], [1.1, 1.0, 1.9])
            .weighing(1200.0)
            .with("drag", 0.9),
        Part::new("cabine", Body, [0.0, 1.05, 0.7], [1.5, 1.7, 1.5])
            .weighing(1500.0)
            .with("drag", 0.9),
        Part::new("moteur", Engine, [0.0, 0.45, -0.9], [0.8, 0.8, 1.5])
            .weighing(1400.0)
            .with("power_kw", 150.0)
            .with("redline_rpm", 2100.0),
        Part::new("réservoir", Tank, [0.0, 0.3, 1.6], [1.2, 0.7, 0.4])
            .weighing(60.0)
            .with("capacity", 320.0)
            .with("density", 0.84),
        Part::new("conducteur", Seat, [0.0, 0.9, 0.7], [0.6, 1.2, 0.6]).weighing(90.0),
        hydraulic(
            link("lame", [-0.3, -0.4], [-0.3, -2.75], [3.2, 1.15], 2400.0),
            [-12.0, 24.0],
            110.0,
            2.0,
            0.9,
        )
        .with("tool", 2.0),
    ]
}

/// Chargeuse sur pneus de 14 tonnes.
fn loader() -> Vec<Part> {
    use PartKind::{Body, Brake, Chassis, Engine, Seat, Suspension, Tank, Wheel};
    let wheel = |name: &str, z: f32, steer: f32| {
        Part::new(name, Wheel, [0.95, -0.3, z], [0.55, 1.4, 1.4])
            .weighing(420.0)
            .mirrored()
            .with("drive", 1.0)
            .with("steer", steer)
            .with("pressure", 3.5)
            .with("grip", 0.85)
    };
    let spring = |name: &str, z: f32| {
        Part::new(name, Suspension, [0.55, -0.3, z], [0.1, 0.4, 0.1])
            .weighing(30.0)
            .mirrored()
            .with("frequency", 2.6)
            .with("travel", 0.1)
    };
    let brake = |name: &str, z: f32| {
        Part::new(name, Brake, [0.65, -0.3, z], [0.1, 0.6, 0.6])
            .weighing(60.0)
            .mirrored()
            .with("force", 0.35)
    };
    vec![
        Part::new("châssis", Chassis, [0.0, -0.1, 0.4], [1.0, 0.6, 5.0]).weighing(3400.0),
        Part::new(
            "contrepoids",
            PartKind::Load,
            [0.0, 0.0, 2.9],
            [2.0, 0.8, 0.5],
        )
        .weighing(2200.0),
        Part::new("capot", Body, [0.0, 0.75, 1.8], [1.7, 1.1, 1.9])
            .weighing(700.0)
            .with("drag", 0.8),
        Part::new("cabine", Body, [0.0, 1.35, 0.1], [1.5, 1.9, 1.5])
            .weighing(900.0)
            .with("drag", 0.8),
        Part::new("moteur", Engine, [0.0, 0.5, 1.9], [0.9, 0.9, 1.3])
            .weighing(1100.0)
            .with("power_kw", 125.0)
            .with("redline_rpm", 2200.0)
            .with("limit_kmh", 38.0),
        Part::new("réservoir", Tank, [0.0, 0.1, 0.9], [1.2, 0.5, 0.6])
            .weighing(50.0)
            .with("capacity", 220.0)
            .with("density", 0.84),
        Part::new("conducteur", Seat, [0.0, 1.2, 0.1], [0.6, 1.2, 0.6]).weighing(90.0),
        wheel("roues avant", -1.5, 0.0),
        wheel("roues arrière", 1.5, 35.0),
        spring("suspension avant", -1.5),
        spring("suspension arrière", 1.5),
        brake("freins avant", -1.5),
        brake("freins arrière", 1.5),
        hydraulic(
            link("bras", [1.0, -0.6], [-0.5, -2.7], [0.9, 0.35], 900.0),
            [-14.0, 75.0],
            130.0,
            2.0,
            0.75,
        )
        .with("flow", 220.0),
        hydraulic(
            link("godet", [-0.5, -2.7], [-0.6, -3.9], [2.55, 1.05], 1000.0),
            [-95.0, 45.0],
            140.0,
            1.0,
            0.5,
        )
        .with("flow", 180.0)
        .with("tool", 1.0),
    ]
}
