//! Machines toutes faites, dimensionnées par le calcul : une source, un outil, et ce qu'il faut
//! entre les deux.

use std::f64::consts::{FRAC_PI_2, PI, TAU};

use glam::{DQuat, DVec3, EulerRot, Quat, Vec3};
use se_ecs::{EntityId, LinkKind, MachinePart, PartKind, PartLink, ToolKind};
use serde_json::{Map, Value, json};

use crate::laws;

/// Composants d'un objet, prêts pour la commande de création.
pub type Object = (EntityId, Map<String, Value>);

/// Ce qui anime une machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Roue à eau sous un canal.
    WaterWheel,
    /// Roue posée dans un cours d'eau.
    River,
    /// Ailes de moulin à vent.
    Windmill,
    /// Moteur électrique.
    Motor,
    /// Moteur thermique.
    Engine,
    /// Manivelle.
    Handle,
}

/// Ce que fait une machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Work {
    /// Un outil qui tourne.
    Tool(ToolKind),
    /// Une scie droite, menée par bielle et vilebrequin.
    FrameSaw,
    /// Un treuil qui lève une caisse.
    Winch,
}

/// Machine à construire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recipe {
    /// Une source et son outil.
    Mill(Source, Work),
    /// Grue sur châssis, moufle à quatre brins.
    Crane,
    /// Vérin qui lève un plateau.
    Jack,
    /// Horloge à pendule de vingt roues.
    Clock,
    /// Trois roues de 12, 36 et 60 dents entre un moteur et une dynamo.
    GearTrain,
}

/// Mots reconnus, du plus précis au plus vague.
const WORDS: &[(&[&str], Recipe)] = &[
    (&["grue"], Recipe::Crane),
    (&["horloge", "pendule"], Recipe::Clock),
    (
        &["vérin", "verin", "hydraulique", "pont élévateur"],
        Recipe::Jack,
    ),
    (
        &["12, 36", "engrenages de démonstration"],
        Recipe::GearTrain,
    ),
];

const SOURCES: &[(&[&str], Source)] = &[
    (
        &["rivière", "riviere", "courant d'eau", "cours d'eau"],
        Source::River,
    ),
    (
        &[
            "moulin à eau",
            "moulin a eau",
            "roue à eau",
            "roue a eau",
            "aubes",
            "hydraul",
        ],
        Source::WaterWheel,
    ),
    (&["vent", "éolien", "eolien", "ailes"], Source::Windmill),
    (&["manivelle", "à la main", "a la main"], Source::Handle),
    (&["thermique", "diesel", "essence"], Source::Engine),
    (&["moteur", "électrique", "electrique"], Source::Motor),
    (&["moulin"], Source::WaterWheel),
];

const WORKS: &[(&[&str], Work)] = &[
    (
        &["scie droite", "scie alternative", "scie à cadre", "bielle"],
        Work::FrameSaw,
    ),
    (&["scie", "scier"], Work::Tool(ToolKind::Saw)),
    (
        &["meule", "farine", "blé", "grain", "moudre"],
        Work::Tool(ToolKind::Millstone),
    ),
    (
        &[
            "treuil",
            "palan",
            "monte-charge",
            "lève",
            "soulève",
            "lever",
        ],
        Work::Winch,
    ),
    (&["ventilateur", "soufflerie"], Work::Tool(ToolKind::Fan)),
    (
        &["dynamo", "générat", "generat", "électricité", "alternateur"],
        Work::Tool(ToolKind::Generator),
    ),
];

fn find<T: Copy>(text: &str, words: &[(&[&str], T)]) -> Option<T> {
    words
        .iter()
        .find(|(list, _)| list.iter().any(|w| text.contains(w)))
        .map(|(_, what)| *what)
}

impl Recipe {
    /// Lit une phrase : « un moulin à eau qui fait tourner une scie ».
    ///
    /// # Errors
    /// Rien de reconnu : le message donne ce qui l'est.
    pub fn parse(text: &str) -> Result<Self, String> {
        let text = text.to_lowercase();
        if let Some(whole) = find(&text, WORDS) {
            return Ok(whole);
        }
        // « moteur électrique » n'est pas une demande d'électricité : l'outil se cherche après
        // la source, dans ce qui reste.
        let source = find(&text, SOURCES);
        let rest = match source {
            Some(Source::Motor) => text.replace("électrique", "").replace("electrique", ""),
            _ => text.clone(),
        };
        let work = find(&rest, WORKS);
        match (source, work) {
            (None, None) if text.contains("engrenage") || text.contains("gear") => {
                Ok(Self::GearTrain)
            }
            (None, None) => Err(format!(
                "« {text} » : aucune machine reconnue. Donner une source (moulin à eau, roue dans \
                 une rivière, moulin à vent, moteur électrique, moteur thermique, manivelle) et \
                 un travail (scie, scie droite, meule, treuil, ventilateur, dynamo), ou l'une de \
                 ces machines : grue, vérin, horloge, engrenages 12, 36, 60"
            )),
            (s, w) => {
                let source = s.unwrap_or(Source::Motor);
                let usual = match source {
                    Source::Windmill => Work::Tool(ToolKind::Millstone),
                    Source::Handle => Work::Winch,
                    Source::Motor | Source::Engine => Work::Tool(ToolKind::Fan),
                    _ => Work::Tool(ToolKind::Saw),
                };
                Ok(Self::Mill(source, w.unwrap_or(usual)))
            }
        }
    }

    /// Nom en clair.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Mill(source, _) => match source {
                Source::WaterWheel => "moulin à eau",
                Source::River => "roue au fil de l'eau",
                Source::Windmill => "moulin à vent",
                Source::Motor => "machine à moteur électrique",
                Source::Engine => "machine à moteur thermique",
                Source::Handle => "machine à manivelle",
            },
            Self::Crane => "grue",
            Self::Jack => "vérin",
            Self::Clock => "horloge",
            Self::GearTrain => "train d'engrenages",
        }
    }
}

/// Pièces qu'on pose une à une : nom, libellé, et mesures d'une pièce courante.
pub const PARTS: [(&str, &str, &str); 30] = [
    ("motor", "Moteur électrique", r#"{"watts":1500,"rpm":1500}"#),
    ("engine", "Moteur thermique", r#"{"watts":5000,"rpm":3000}"#),
    ("handle", "Manivelle", r#"{"radius":0.35,"force":120}"#),
    (
        "water_wheel",
        "Roue à eau",
        r#"{"radius":2,"width":1,"flow":0.15}"#,
    ),
    ("windmill", "Ailes de moulin", r#"{"radius":4,"blades":4}"#),
    ("spring", "Ressort", r#"{"torque":2,"rate":0.5,"turns":10}"#),
    (
        "gear",
        "Engrenage",
        r#"{"teeth":24,"module":0.02,"width":0.08}"#,
    ),
    (
        "worm",
        "Vis sans fin",
        r#"{"starts":1,"module":0.02,"radius":0.08}"#,
    ),
    (
        "planetary",
        "Train planétaire",
        r#"{"sun":18,"ring":54,"module":0.01,"hold":"ring"}"#,
    ),
    ("wheel", "Poulie", r#"{"radius":0.2,"width":0.1}"#),
    (
        "sprocket",
        "Pignon de chaîne",
        r#"{"teeth":20,"pitch":0.0254}"#,
    ),
    ("rack", "Crémaillère", r#"{"teeth":30,"module":0.02}"#),
    ("screw", "Vis", r#"{"pitch":0.01,"radius":0.03}"#),
    ("crank", "Vilebrequin", r#"{"radius":0.2,"rod":0.8}"#),
    ("cam", "Came", r#"{"radius":0.1,"lift":0.06}"#),
    ("slider", "Coulisseau", r#"{"stroke":0.4,"mass":10}"#),
    ("ratchet", "Rochet", r#"{"teeth":24,"radius":0.15}"#),
    ("brake", "Frein", r#"{"radius":0.2,"torque":300,"on":0}"#),
    ("flywheel", "Volant", r#"{"radius":0.5,"width":0.08}"#),
    ("shaft", "Arbre", r#"{"radius":0.03,"length":1}"#),
    (
        "escapement",
        "Échappement",
        r#"{"teeth":30,"pendulum":0.994}"#,
    ),
    (
        "drum",
        "Tambour de treuil",
        r#"{"radius":0.12,"width":0.4}"#,
    ),
    (
        "pump",
        "Pompe à huile",
        r#"{"displacement":8,"max_bar":160}"#,
    ),
    ("valve", "Distributeur", r#"{"open":0,"check":true}"#),
    (
        "cylinder",
        "Vérin",
        r#"{"bore":0.05,"rod":0.028,"stroke":0.6}"#,
    ),
    (
        "saw",
        "Scie",
        r#"{"kind":"saw","radius":0.4,"watts":1000,"rpm":400}"#,
    ),
    (
        "millstone",
        "Meule",
        r#"{"kind":"millstone","radius":0.6,"watts":1500,"rpm":110}"#,
    ),
    (
        "fan",
        "Ventilateur",
        r#"{"kind":"fan","radius":0.5,"watts":500,"rpm":300}"#,
    ),
    (
        "generator",
        "Dynamo",
        r#"{"kind":"generator","radius":0.2,"watts":1000,"rpm":1000}"#,
    ),
    (
        "bevel",
        "Engrenage conique",
        r#"{"teeth":24,"module":0.02,"width":0.06,"bevel":45}"#,
    ),
];

/// Pièce courante du genre `kind`, avec les mesures de `with` à la place des siennes.
///
/// # Errors
/// Genre inconnu, ou mesure impossible.
pub fn part_of(kind: &str, with: &Map<String, Value>) -> Result<PartKind, String> {
    let Some((_, _, usual)) = PARTS.iter().find(|(name, ..)| *name == kind) else {
        let names: Vec<&str> = PARTS.iter().map(|p| p.0).collect();
        return Err(format!(
            "pièce « {kind} » inconnue ; genres : {}",
            names.join(", ")
        ));
    };
    let mut size: Map<String, Value> = serde_json::from_str(usual).map_err(|e| e.to_string())?;
    size.extend(with.iter().map(|(k, v)| (k.clone(), v.clone())));
    // Un engrenage conique est un engrenage qui a un cône ; une scie, un outil parmi quatre.
    let kind = match kind {
        "bevel" => "gear",
        "saw" | "millstone" | "fan" | "generator" => "tool",
        kind => kind,
    };
    let part: PartKind =
        serde_json::from_value(json!({ kind: size })).map_err(|e| format!("{kind} : {e}"))?;
    crate::build::check(&part)?;
    Ok(part)
}

/// Machine en construction.
struct Kit<'a> {
    next: &'a mut dyn FnMut() -> EntityId,
    /// Repère du monde, puis repère courant.
    origin: (DVec3, DQuat),
    frame: (DVec3, DQuat),
    out: Vec<Object>,
    parent: Option<EntityId>,
}

/// Eau d'un canal, au jour.
const WATER: [f32; 4] = [0.1, 0.22, 0.24, 1.0];
const WOOD: [f32; 4] = [0.42, 0.27, 0.14, 1.0];
const DARK: [f32; 4] = [0.2, 0.21, 0.23, 1.0];
const YELLOW: [f32; 4] = [0.85, 0.55, 0.05, 1.0];

fn degrees(q: Quat) -> Vec3 {
    let (y, x, z) = q.to_euler(EulerRot::YXZ);
    Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees())
}

/// Demi-tour qui retourne l'axe d'une pièce.
fn flipped(way: f64) -> DQuat {
    if way < 0.0 {
        DQuat::from_rotation_x(PI)
    } else {
        DQuat::IDENTITY
    }
}

impl Kit<'_> {
    fn pose(&self, at: DVec3, turn: DQuat) -> (DVec3, DQuat) {
        let (o, q) = self.frame;
        let (p, r) = (o + q * at, q * turn);
        let (o, q) = self.origin;
        (o + q * p, q * r)
    }

    fn put(&mut self, name: &str, at: DVec3, turn: DQuat, scale: Vec3) -> EntityId {
        let id = (self.next)();
        let (p, q) = self.pose(at, turn);
        let mut c = Map::new();
        c.insert("Name".into(), json!(name));
        c.insert(
            "Transform3d".into(),
            json!({ "translation": p.to_array(), "rotation": degrees(q.as_quat()).to_array(),
                    "scale": scale.to_array() }),
        );
        if let Some(parent) = self.parent {
            c.insert("Parent".into(), json!({ "id": parent }));
        }
        self.out.push((id, c));
        id
    }

    fn set(&mut self, id: EntityId, component: &str, value: Value) {
        if let Some((_, c)) = self.out.iter_mut().find(|(i, _)| *i == id) {
            c.insert(component.into(), value);
        }
    }

    fn part(&mut self, name: &str, part: PartKind, at: DVec3) -> EntityId {
        self.turned(name, MachinePart::new(part), at, DQuat::IDENTITY)
    }

    fn turned(&mut self, name: &str, spec: MachinePart, at: DVec3, turn: DQuat) -> EntityId {
        let id = self.put(name, at, turn, Vec3::ONE);
        self.set(id, "MachinePart", json!(spec));
        id
    }

    /// Relie une pièce déjà posée à une autre.
    fn link(&mut self, id: EntityId, to: EntityId, by: LinkKind) {
        if let Some((_, c)) = self.out.iter_mut().find(|(i, _)| *i == id)
            && let Some(spec) = c.get_mut("MachinePart").and_then(Value::as_object_mut)
            && let Some(links) = spec
                .entry("links")
                .or_insert_with(|| json!([]))
                .as_array_mut()
        {
            links.push(json!(PartLink::new(to, by)));
        }
    }

    fn cube(&mut self, name: &str, at: DVec3, size: Vec3, tint: [f32; 4]) -> EntityId {
        let id = self.put(name, at, DQuat::IDENTITY, size);
        self.set(id, "Model3d", json!({ "model": "@cube", "tint": tint }));
        id
    }

    /// Montant du sol à un palier.
    fn post(&mut self, at: DVec3) {
        // Dans un repère couché, le sol n'est plus sous la pièce : le palier pend à la charpente.
        let (o, q) = self.frame;
        let p = o + q * at;
        if p.y > 0.15 && (q * DVec3::Y).y > 0.9 {
            let size = Vec3::new(0.14, p.y as f32, 0.14);
            self.cube("montant", at - DVec3::Y * 0.5 * p.y, size, WOOD);
        }
    }
}

/// Module (m) et largeur (m) d'une paire de roues : trois fois la résistance qu'il faut.
fn sized(torque: f64, teeth: u32) -> (f64, f64) {
    // Une denture six fois plus large que son module ; Lewis : F = σ · 6m · m · Y.
    let shape = 0.484 - 2.87 / f64::from(teeth.max(10));
    let m = (3.0 * 2.0 * torque / (6.0 * f64::from(teeth) * laws::STEEL.yields * shape)).cbrt();
    let m = (m * 1000.0).ceil() / 1000.0;
    let m = m.clamp(0.008, 0.1);
    (m, 6.0 * m)
}

fn gear(teeth: u32, module: f64, width: f64) -> PartKind {
    PartKind::Gear {
        teeth,
        module: module as f32,
        width: width as f32,
        bevel: 0.0,
        ring: false,
    }
}

/// Puissance (W) et régime (rad/s) de travail d'une source, et la pièce.
fn source(kind: Source) -> (f64, f64, PartKind) {
    match kind {
        Source::WaterWheel => (
            4800.0,
            0.78,
            PartKind::WaterWheel {
                radius: 2.0,
                width: 1.0,
                flow: Some(0.15),
            },
        ),
        Source::River => (
            350.0,
            0.25,
            PartKind::WaterWheel {
                radius: 2.0,
                width: 1.5,
                flow: None,
            },
        ),
        Source::Windmill => (
            3000.0,
            2.6,
            PartKind::Windmill {
                radius: 5.0,
                blades: 4,
            },
        ),
        Source::Motor => (
            2200.0,
            1500.0 * TAU / 60.0,
            PartKind::Motor {
                watts: 2200.0,
                rpm: 1500.0,
                on: 1.0,
            },
        ),
        Source::Engine => (
            5000.0,
            3000.0 * TAU / 60.0,
            PartKind::Engine {
                watts: 5000.0,
                rpm: 3000.0,
                throttle: 1.0,
            },
        ),
        Source::Handle => (
            110.0,
            0.5 * TAU,
            PartKind::Handle {
                radius: 0.35,
                force: 120.0,
                turn: 1.0,
            },
        ),
    }
}

/// Construit `recipe` à `origin`, tournée de `yaw` radians. `next` donne les identifiants. La
/// première pièce rendue est celle qu'on règle : la source.
#[must_use]
pub fn build(
    recipe: Recipe,
    origin: DVec3,
    yaw: f64,
    next: &mut dyn FnMut() -> EntityId,
) -> Vec<Object> {
    let mut kit = Kit {
        next,
        origin: (origin, DQuat::from_rotation_y(yaw)),
        frame: (DVec3::ZERO, DQuat::IDENTITY),
        out: Vec::new(),
        parent: None,
    };
    match recipe {
        Recipe::Mill(source, work) => mill(&mut kit, source, work),
        Recipe::Crane => crane(&mut kit),
        Recipe::Jack => jack(&mut kit),
        Recipe::Clock => clock(&mut kit),
        Recipe::GearTrain => gear_train(&mut kit),
    }
    kit.out
}

/// Arbre en cours : où il est, la pièce qui le mène, son sens et sa vitesse.
#[derive(Clone, Copy)]
struct Arbor {
    at: DVec3,
    on: EntityId,
    way: f64,
    speed: f64,
    torque: f64,
}

fn mill(kit: &mut Kit<'_>, from: Source, work: Work) {
    let (watts, speed, part) = source(from);
    let reach = f64::from(part.reach());
    let height = match from {
        Source::Windmill => reach + 1.5,
        Source::River => 0.75 * reach,
        _ if work == Work::Winch => 3.0_f64.max(reach + 0.3),
        _ => (reach + 0.3).max(1.2),
    };
    let hub = DVec3::Y * height;
    let first = kit.part(
        match from {
            Source::WaterWheel | Source::River => "roue à eau",
            Source::Windmill => "ailes",
            Source::Motor | Source::Engine => "moteur",
            Source::Handle => "manivelle",
        },
        part.clone(),
        hub,
    );
    let half = match part {
        PartKind::WaterWheel { width, .. } => 0.5 * f64::from(width),
        _ => 0.12,
    };
    if from == Source::WaterWheel {
        let top = hub + DVec3::new(1.4, reach + 0.2, 0.0);
        kit.cube("canal", top, Vec3::new(3.2, 0.12, 0.9), WOOD);
        for (x, z) in [(1.0, -0.4), (1.0, 0.4), (1.5, -0.4), (1.5, 0.4)] {
            kit.post(top + DVec3::new(x, -0.06, z));
        }
        // La lame d'eau, qui tombe dans les augets.
        let sheet = kit.cube(
            "eau",
            top + DVec3::new(-0.03, 0.08, 0.0),
            Vec3::new(3.2, 0.05, 0.8),
            [1.0; 4],
        );
        let fall = kit.cube(
            "eau",
            top + DVec3::new(-1.64, -0.12, 0.0),
            Vec3::new(0.05, 0.42, 0.8),
            [1.0; 4],
        );
        for id in [sheet, fall] {
            kit.set(
                id,
                "Material3d",
                json!({ "base_color": WATER, "roughness": 0.06 }),
            );
        }
    }
    let mut arbor = Arbor {
        at: hub + DVec3::Z * (half + 0.25),
        on: first,
        way: 1.0,
        speed,
        torque: watts / speed,
    };
    kit.post(hub - DVec3::Z * (half + 0.12));
    if from == Source::Windmill {
        arbor = down(kit, arbor);
    }
    // Vitesse de l'outil, et ce qu'on lui demande : six dixièmes de la source. Un petit treuil lève
    // des sacs, pas des tonnes.
    let ask = match work {
        Work::Winch => (0.6 * watts).min(700.0),
        _ => 0.6 * watts,
    };
    let aim = match work {
        Work::Tool(ToolKind::Saw) => 420.0 * TAU / 60.0,
        Work::Tool(ToolKind::Millstone) => 110.0 * TAU / 60.0,
        Work::Tool(ToolKind::Fan) => 300.0 * TAU / 60.0,
        Work::Tool(ToolKind::Generator) => 1000.0 * TAU / 60.0,
        Work::FrameSaw => 90.0 * TAU / 60.0,
        Work::Winch if from == Source::Handle => 0.15 / DRUM,
        Work::Winch => 0.4 / DRUM,
    };
    let belt = !matches!(work, Work::FrameSaw | Work::Tool(ToolKind::Millstone));
    let whole: f64 = aim / speed;
    // Une courroie au bout, qui patine si l'outil se bloque ; des dents pour le reste.
    let strap = if belt { whole.clamp(0.4, 2.0) } else { 1.0 };
    let geared = whole / strap;
    let stages = (geared.ln().abs() / 5.5_f64.ln()).ceil() as i32;
    for left in (1..=stages).rev() {
        let now = aim / strap / arbor.speed;
        arbor = stage(kit, arbor, now.powf(1.0 / f64::from(left)));
    }
    if belt {
        arbor = strapped(kit, arbor, strap, ask, work != Work::Winch);
    }
    let speed = arbor.speed;
    let behind = arbor.at + DVec3::Z * 0.25;
    match work {
        Work::Tool(kind) => {
            // À la main, une petite lame : une grande mettrait des minutes à se lancer.
            let size = (ask / 1300.0).powf(0.3).clamp(0.3, 1.0);
            let radius = size as f32
                * match kind {
                    ToolKind::Saw => 0.45,
                    ToolKind::Millstone => 0.6,
                    ToolKind::Fan => 0.5,
                    ToolKind::Generator => 0.2,
                };
            let tool = kit.part(
                kind.label(),
                PartKind::Tool {
                    kind,
                    radius,
                    watts: ask as f32,
                    rpm: (speed * 60.0 / TAU) as f32,
                    load: 1.0,
                },
                behind,
            );
            kit.link(tool, arbor.on, LinkKind::Shaft);
            let near = behind + DVec3::Z * 0.2;
            if kind == ToolKind::Saw && kit.frame.1 == DQuat::IDENTITY {
                saw_bench(kit, behind, radius.into());
            } else {
                kit.post(near);
            }
        }
        Work::FrameSaw => frame_saw(kit, arbor, ask),
        Work::Winch => winch(kit, arbor, ask),
    }
}

/// Rayon du tambour d'un petit treuil (m).
const DRUM: f64 = 0.12;

/// Renvoi vers le bas par deux roues coniques : le repère se couche, l'axe devient vertical.
fn down(kit: &mut Kit<'_>, a: Arbor) -> Arbor {
    let teeth = 40;
    let (module, width) = sized(a.torque, teeth);
    let r = 0.5 * f64::from(teeth) * module;
    let cone = PartKind::Gear {
        teeth,
        module: module as f32,
        width: width as f32,
        bevel: 45.0,
        ring: false,
    };
    let big = kit.part("rouet", cone.clone(), a.at);
    kit.link(big, a.on, LinkKind::Shaft);
    let apex = a.at + DVec3::Z * r;
    let low = DQuat::from_rotation_x(-FRAC_PI_2);
    let small = kit.turned("lanterne", MachinePart::new(cone), apex - DVec3::Y * r, low);
    // L'arbre vertical descend jusqu'à un mètre du sol.
    kit.frame = (DVec3::new(apex.x, 1.0, apex.z), low);
    let foot = kit.part(
        "grand arbre",
        PartKind::Shaft {
            radius: 0.06,
            length: 0.3,
        },
        DVec3::ZERO,
    );
    kit.link(foot, small, LinkKind::Shaft);
    Arbor {
        at: DVec3::Z * -0.3,
        on: foot,
        way: -a.way,
        ..a
    }
}

/// Une paire de roues dentées qui multiplie la vitesse par `ratio` environ.
fn stage(kit: &mut Kit<'_>, a: Arbor, ratio: f64) -> Arbor {
    let (up, times) = (ratio >= 1.0, ratio.max(1.0 / ratio));
    let small = 16_u32;
    let large = (16.0 * times).round() as u32;
    let (own, other) = if up { (large, small) } else { (small, large) };
    let slow = if up { a.torque } else { a.torque * times };
    let (module, width) = sized(slow, large);
    let one = kit.part(&format!("roue de {own}"), gear(own, module, width), a.at);
    kit.link(one, a.on, LinkKind::Shaft);
    let across = 0.5 * f64::from(own + other) * module;
    let at = a.at + DVec3::X * across;
    let two = kit.part(&format!("roue de {other}"), gear(other, module, width), at);
    kit.post(at + DVec3::Z * (0.5 * width + 0.1));
    let ratio = f64::from(own) / f64::from(other);
    Arbor {
        at: at - DVec3::Z * (1.5 * width + 0.05),
        on: two,
        way: -a.way,
        speed: a.speed * ratio,
        torque: a.torque / ratio,
    }
}

/// Une courroie qui multiplie la vitesse par `ratio` et passe `watts` ; `low` descend l'arbre mené
/// à hauteur de travail.
fn strapped(kit: &mut Kit<'_>, a: Arbor, ratio: f64, watts: f64, low: bool) -> Arbor {
    let torque = watts / a.speed;
    let small = (torque / 900.0).clamp(0.12, 0.5);
    let (r, s) = if ratio >= 1.0 {
        (small * ratio, small)
    } else {
        (small, small / ratio)
    };
    // Trois fois la traction qu'il faut : au-delà, elle patine et protège les dents.
    let pull = torque / r;
    let width = (3.0 * pull / laws::belt(1.0, 2.6, laws::BELT_FRICTION)).clamp(0.04, 0.6);
    let wheel = |radius: f64| PartKind::Wheel {
        radius: radius as f32,
        width: width as f32,
    };
    let at = a.at + DVec3::Z * 0.5 * width;
    let one = kit.part("poulie", wheel(r), at);
    kit.link(one, a.on, LinkKind::Shaft);
    // L'outil arrive à hauteur de travail, un mètre au-dessus du sol.
    let far = 2.5 * (r + s) + 0.6;
    let (o, q) = kit.frame;
    let height = (o + q * at).y;
    let down = if low && (q * DVec3::Y).y > 0.9 {
        (height - 1.0).clamp(0.0, 1.5 * far)
    } else {
        0.0
    };
    let there = at + DVec3::new(far, -down, 0.0);
    let two = kit.part("poulie menée", wheel(s), there);
    kit.link(two, one, LinkKind::Belt);
    kit.post(there - DVec3::Z * (0.5 * width + 0.12));
    Arbor {
        at: there + DVec3::Z * 0.5 * width,
        on: two,
        speed: a.speed * ratio,
        torque: a.torque / ratio,
        ..a
    }
}

/// Établi d'une scie circulaire : deux plateaux de part et d'autre de la lame, et une planche.
fn saw_bench(kit: &mut Kit<'_>, at: DVec3, radius: f64) {
    let top = at.y + 0.3 * radius;
    let (long, deep) = (3.6 * radius, 1.1 * radius);
    for side in [-1.0, 1.0] {
        let z = at.z + side * (0.5 * deep + 0.03);
        kit.cube(
            "établi",
            DVec3::new(at.x, top - 0.03, z),
            Vec3::new(long as f32, 0.06, deep as f32),
            WOOD,
        );
        for end in [-1.0, 1.0] {
            kit.cube(
                "pied d'établi",
                DVec3::new(
                    at.x + end * (0.5 * long - 0.06),
                    0.5 * (top - 0.06),
                    z + side * 0.3 * deep,
                ),
                Vec3::new(0.09, top as f32 - 0.06, 0.09),
                WOOD,
            );
        }
    }
    kit.cube(
        "planche",
        DVec3::new(at.x + 1.35 * radius, top + 0.02, at.z + 0.1),
        Vec3::new(1.9 * radius as f32, 0.04, 0.5 * radius as f32),
        [0.6, 0.42, 0.24, 1.0],
    );
}

fn frame_saw(kit: &mut Kit<'_>, a: Arbor, watts: f64) {
    let fly = kit.part(
        "volant",
        PartKind::Flywheel {
            radius: 0.5,
            width: 0.08,
        },
        a.at + DVec3::Z * 0.1,
    );
    kit.link(fly, a.on, LinkKind::Shaft);
    let at = a.at + DVec3::Z * 0.3;
    let crank = kit.part(
        "vilebrequin",
        PartKind::Crank {
            radius: 0.25,
            rod: 1.0,
        },
        at,
    );
    kit.link(crank, fly, LinkKind::Shaft);
    let down = DQuat::from_rotation_z(-FRAC_PI_2);
    // La scie monte et descend sous le vilebrequin s'il y a la place, sinon à côté.
    let (place, turn) = if at.y > 1.6 {
        (at - DVec3::Y, down)
    } else {
        (at + DVec3::X, DQuat::IDENTITY)
    };
    let frame = kit.turned(
        "cadre",
        MachinePart::new(PartKind::Slider {
            stroke: 0.5,
            mass: 25.0,
        }),
        place,
        turn,
    );
    kit.link(frame, crank, LinkKind::Rod);
    let saw = kit.turned(
        "lame",
        MachinePart::new(PartKind::Tool {
            kind: ToolKind::Saw,
            radius: 0.35,
            watts: watts as f32,
            rpm: (a.speed * 60.0 / TAU) as f32,
            load: 1.0,
        }),
        place,
        turn,
    );
    kit.link(saw, frame, LinkKind::Shaft);
}

fn winch(kit: &mut Kit<'_>, a: Arbor, watts: f64) {
    let at = a.at + DVec3::Z * 0.45;
    let turn = flipped(a.way);
    let lift = a.speed * DRUM;
    let mass = (watts / lift / laws::G).clamp(20.0, 5000.0);
    let side = (mass / 400.0).cbrt();
    let height = kit.frame.0.y + at.y;
    let rope = (kit.next)();
    let drum = kit.turned(
        "tambour",
        MachinePart::new(PartKind::Drum {
            radius: DRUM as f32,
            width: 0.4,
            rope: Some(rope),
            lines: 1,
            sheaves: 0,
            sheave_loss: 0.05,
        }),
        at,
        turn,
    );
    kit.link(drum, a.on, LinkKind::Shaft);
    let ratchet = kit.turned(
        "rochet",
        MachinePart::new(PartKind::Ratchet {
            teeth: 24,
            radius: 0.16,
            lifted: false,
        }),
        at + DVec3::Z * 0.35,
        turn,
    );
    kit.link(ratchet, drum, LinkKind::Shaft);
    kit.post(at + DVec3::Z * 0.5);
    let below = at + DVec3::X * DRUM - DVec3::Y * (height - 0.5 * side);
    let load = kit.put("caisse", below, DQuat::IDENTITY, Vec3::splat(side as f32));
    kit.set(load, "Model3d", json!({ "model": "@cube", "tint": WOOD }));
    kit.set(load, "RigidBody3d", json!({ "linear_damping": 0.3 }));
    kit.set(
        load,
        "Collider3d",
        json!({ "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } },
                "density": mass / side.powi(3) }),
    );
    cable(
        kit,
        rope,
        json!({ "from": drum, "from_anchor": [DRUM, 0.0, 0.0], "to": load,
                "to_anchor": [0.0, 0.5, 0.0], "winch_min": 0.6 }),
        at,
    );
}

fn cable(kit: &mut Kit<'_>, id: EntityId, mut rope: Value, at: DVec3) {
    rope["kind"] = json!("steel_cable");
    let (p, _) = kit.pose(at, DQuat::IDENTITY);
    let mut c = Map::new();
    c.insert("Name".into(), json!("câble"));
    c.insert("Transform3d".into(), json!({ "translation": p.to_array() }));
    c.insert("Rope".into(), rope);
    kit.out.push((id, c));
}

/// Grue sur un châssis de six tonnes : vis sans fin, tambour et moufle à quatre brins.
fn crane(kit: &mut Kit<'_>) {
    let (reach, tall) = (5.0, 7.0);
    let base = kit.cube("châssis", DVec3::Y * 0.4, Vec3::new(3.0, 0.8, 3.0), YELLOW);
    kit.set(base, "RigidBody3d", json!({}));
    kit.set(
        base,
        "Collider3d",
        json!({ "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } }, "density": 6000.0 / 7.2 }),
    );
    let rope = (kit.next)();
    kit.parent = Some(base);
    let foot = DVec3::new(-1.0, 1.4, -0.6);
    let motor = kit.turned(
        "moteur du treuil",
        MachinePart::new(PartKind::Motor {
            watts: 5500.0,
            rpm: 1500.0,
            on: 0.0,
        }),
        foot + DVec3::new(-0.55, 0.17, 0.0),
        DQuat::from_rotation_y(-FRAC_PI_2),
    );
    let worm = kit.turned(
        "vis sans fin",
        MachinePart::new(PartKind::Worm {
            starts: 1,
            module: 0.006,
            radius: 0.05,
        }),
        foot + DVec3::new(0.0, 0.17, 0.0),
        DQuat::from_rotation_y(-FRAC_PI_2),
    );
    kit.link(worm, motor, LinkKind::Shaft);
    let wheel = kit.part("roue de vis", gear(40, 0.006, 0.05), foot);
    let drum = kit.part(
        "tambour",
        PartKind::Drum {
            radius: 0.12,
            width: 0.6,
            rope: Some(rope),
            lines: 1,
            sheaves: 0,
            sheave_loss: 0.05,
        },
        foot + DVec3::Z * 0.6,
    );
    kit.link(drum, wheel, LinkKind::Shaft);
    // Le treuil repose sur son bâti, et le tambour entre deux paliers.
    for (at, size) in [
        ([-1.2, 1.12, -0.15], [1.0, 0.12, 1.3]),
        ([-1.15, 0.93, -0.15], [0.6, 0.26, 1.0]),
        ([-1.55, 1.3, -0.6], [0.3, 0.26, 0.24]),
        ([-1.0, 1.32, 0.36], [0.12, 0.3, 0.06]),
        ([-1.0, 1.32, -0.42], [0.12, 0.3, 0.06]),
    ] {
        kit.cube("bâti du treuil", DVec3::from(at), Vec3::from(size), DARK);
    }
    kit.cube(
        "mât",
        DVec3::new(0.0, 0.8 + 0.5 * tall, 0.0),
        Vec3::new(0.4, tall as f32, 0.4),
        YELLOW,
    );
    kit.cube(
        "flèche",
        DVec3::new(0.5 * reach - 0.3, 0.8 + tall, 0.0),
        Vec3::new(reach as f32 + 0.9, 0.3, 0.3),
        YELLOW,
    );
    let sheave = |kit: &mut Kit<'_>, at: DVec3| {
        let id = kit.put("poulie", at, DQuat::IDENTITY, Vec3::ONE);
        kit.set(id, "Pulley", json!({ "radius": 0.15 }));
        let lying = DQuat::from_rotation_x(FRAC_PI_2);
        let disc = kit.put("réa", at, lying, Vec3::new(0.29, 0.05, 0.29));
        kit.set(
            disc,
            "Model3d",
            json!({ "model": "@cylindre", "tint": DARK }),
        );
        id
    };
    let top = 0.8 + tall - 0.4;
    let high = [-0.32, 0.0].map(|x| sheave(kit, DVec3::new(reach + x, top, 0.0)));
    let end = DVec3::new(reach + 0.32, top, 0.0);
    kit.parent = None;
    let block = kit.cube(
        "crochet",
        DVec3::new(reach, 1.5, 0.0),
        Vec3::new(0.7, 0.3, 0.3),
        DARK,
    );
    kit.set(
        block,
        "RigidBody3d",
        json!({ "linear_damping": 1.0, "angular_damping": 2.0 }),
    );
    kit.set(
        block,
        "Collider3d",
        json!({ "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } }, "density": 80.0 / 0.063 }),
    );
    kit.parent = Some(block);
    let low = [-0.16, 0.16].map(|x| sheave(kit, DVec3::new(reach + x, 1.75, 0.0)));
    kit.parent = None;
    // Une tonne : la caisse est posée au sol, prise au crochet par une élingue.
    let load = kit.cube("caisse", DVec3::new(reach, 0.5, 0.0), Vec3::ONE, WOOD);
    kit.set(load, "RigidBody3d", json!({ "linear_damping": 2.0 }));
    kit.set(
        load,
        "Collider3d",
        json!({ "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } }, "density": 1000.0 }),
    );
    let sling = (kit.next)();
    cable(
        kit,
        sling,
        json!({ "from": block, "from_anchor": [0.0, -0.5, 0.0], "to": load,
                "to_anchor": [0.0, 0.5, 0.0], "length": 0.4 }),
        DVec3::new(reach, 1.2, 0.0),
    );
    // `end` est sur la flèche, dans le repère du châssis.
    let local = (end - DVec3::Y * 0.4) / DVec3::new(3.0, 0.8, 3.0);
    cable(
        kit,
        rope,
        json!({ "from": drum, "from_anchor": [0.0, 0.12, 0.0], "to": base,
                "to_anchor": local.to_array(),
                "via": [high[0], low[0], high[1], low[1]], "winch_min": 13.0 }),
        foot,
    );
}

/// Centrale, distributeur et vérin de 50 mm sous un plateau guidé.
fn jack(kit: &mut Kit<'_>) {
    let motor = kit.part(
        "moteur de la pompe",
        PartKind::Motor {
            watts: 3000.0,
            rpm: 1500.0,
            on: 1.0,
        },
        DVec3::new(2.0, 0.4, -0.3),
    );
    let pump = kit.part(
        "pompe",
        PartKind::Pump {
            displacement: 8.0,
            max_bar: 120.0,
        },
        DVec3::new(2.0, 0.4, 0.1),
    );
    kit.link(pump, motor, LinkKind::Shaft);
    let valve = kit.part(
        "distributeur",
        PartKind::Valve {
            open: 1.0,
            check: true,
        },
        DVec3::new(1.4, 0.6, 0.1),
    );
    kit.link(valve, pump, LinkKind::Hose);
    kit.cube(
        "socle",
        DVec3::new(2.0, 0.13, -0.15),
        Vec3::new(0.4, 0.26, 0.75),
        DARK,
    );
    kit.post(DVec3::new(1.4, 0.53, 0.1));
    let stroke = 0.8;
    let top = crate::system::CLOSED * stroke;
    let table = kit.cube(
        "plateau",
        DVec3::Y * (top + 0.05),
        Vec3::new(1.6, 0.1, 1.6),
        YELLOW,
    );
    kit.set(table, "RigidBody3d", json!({}));
    kit.set(
        table,
        "Collider3d",
        json!({ "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } }, "density": 1000.0 / 0.256 }),
    );
    kit.set(
        table,
        "Joints3d",
        json!({ "links": [{ "kind": "slider", "axis": [0, 1, 0], "limits": [0.0, stroke] }] }),
    );
    let mut spec = MachinePart::new(PartKind::Cylinder {
        bore: 0.05,
        rod: 0.028,
        stroke: stroke as f32,
        leak: 0.0,
    });
    spec.moves = Some(table);
    let up = DQuat::from_rotation_z(FRAC_PI_2);
    let cylinder = kit.turned("vérin", spec, DVec3::ZERO, up);
    kit.link(cylinder, valve, LinkKind::Hose);
}

fn gear_train(kit: &mut Kit<'_>) {
    let at = DVec3::Y * 1.0;
    let (module, width) = (0.012, 0.06);
    let motor = kit.part(
        "moteur",
        PartKind::Motor {
            watts: 1500.0,
            rpm: 300.0,
            on: 1.0,
        },
        at - DVec3::Z * 0.4,
    );
    let first = kit.part("roue de 12", gear(12, module, width), at);
    kit.link(first, motor, LinkKind::Shaft);
    let x = [24.0 * module, 72.0 * module];
    kit.part("roue de 36", gear(36, module, width), at + DVec3::X * x[0]);
    let last = kit.part("roue de 60", gear(60, module, width), at + DVec3::X * x[1]);
    let out = kit.part(
        "dynamo",
        PartKind::Tool {
            kind: ToolKind::Generator,
            radius: 0.2,
            watts: 1200.0,
            rpm: 60.0,
            load: 1.0,
        },
        at + DVec3::new(x[1], 0.0, 0.4),
    );
    kit.link(out, last, LinkKind::Shaft);
    for x in [0.0, x[0], x[1]] {
        kit.post(at + DVec3::new(x, 0.0, -0.15));
    }
}

/// Vingt roues, dix paires : du ressort à l'échappement, puis les heures, les jours, la semaine et
/// la lune.
fn clock(kit: &mut Kit<'_>) {
    /// Arbre de départ, dents, arbre d'arrivée, dents, direction (degrés).
    const PAIRS: [(usize, u32, usize, u32, f64); 10] = [
        // Barillet, heures, renvoi, minutes, renvoi, échappement.
        (0, 60, 1, 15, 80.0),
        (1, 48, 2, 12, 60.0),
        (2, 45, 3, 15, 110.0),
        (3, 75, 4, 10, 20.0),
        (4, 80, 5, 10, 70.0),
        // Jour (deux tours d'heures), semaine, lune en deux paires, minuterie à l'envers.
        (1, 15, 6, 30, 180.0),
        (6, 10, 7, 70, 200.0),
        (6, 10, 8, 59, 110.0),
        (8, 12, 9, 60, 150.0),
        (3, 30, 10, 30, 0.0),
    ];
    let (module, width) = (0.003, 0.008);
    let mut at = [None::<DVec3>; 11];
    let mut on = [None::<EntityId>; 11];
    at[0] = Some(DVec3::new(0.0, 0.8, 0.0));
    let spring = kit.part(
        "ressort",
        PartKind::Spring {
            torque: 20.0,
            rate: 2.0,
            turns: 8.0,
        },
        DVec3::new(0.0, 0.8, -0.05),
    );
    on[0] = Some(spring);
    const NAMES: [&str; 11] = [
        "barillet",
        "heures",
        "renvoi des heures",
        "minutes",
        "renvoi des minutes",
        "secondes",
        "jour",
        "semaine",
        "renvoi de la lune",
        "lune",
        "minuterie",
    ];
    for (k, (a, x, b, y, toward)) in PAIRS.into_iter().enumerate() {
        let Some(from) = at[a] else { continue };
        let across = 0.5 * f64::from(x + y) * module;
        let (sin, cos) = toward.to_radians().sin_cos();
        let layer = 0.015 * k as f64;
        let to = DVec3::new(from.x + across * cos, from.y + across * sin, 0.0);
        at[b] = Some(to);
        let mut wheel = |arbor: usize, teeth: u32, p: DVec3| {
            let name = format!("{} ({teeth} dents)", NAMES[arbor]);
            let id = kit.part(&name, gear(teeth, module, width), p.with_z(layer));
            match on[arbor] {
                Some(first) => kit.link(id, first, LinkKind::Shaft),
                None => on[arbor] = Some(id),
            }
        };
        wheel(a, x, from);
        wheel(b, y, to);
    }
    if let (Some(p), Some(seconds)) = (at[5], on[5]) {
        let beat = kit.part(
            "échappement",
            PartKind::Escapement {
                teeth: 30,
                pendulum: 0.994,
            },
            p.with_z(-0.05),
        );
        kit.link(beat, seconds, LinkKind::Shaft);
    }
    // Le fond du boîtier, du sol au-dessus des roues.
    let places = || at.iter().flatten();
    let (left, right) = places().fold((0.0_f64, 0.0_f64), |(l, r), p| (l.min(p.x), r.max(p.x)));
    let top = places().fold(0.0_f64, |y, p| y.max(p.y)) + 0.3;
    kit.cube(
        "boîtier",
        DVec3::new(0.5 * (left + right), 0.5 * top, -0.16),
        Vec3::new((right - left) as f32 + 0.5, top as f32, 0.04),
        WOOD,
    );
    kit.cube(
        "pied du boîtier",
        DVec3::new(0.5 * (left + right), 0.04, 0.0),
        Vec3::new((right - left) as f32 + 0.6, 0.08, 0.45),
        WOOD,
    );
    // Aiguilles : elles tournent avec leur roue.
    for (arbor, long) in [(1, 0.09), (3, 0.13), (5, 0.1)] {
        if let (Some(p), Some(wheel)) = (at[arbor], on[arbor]) {
            kit.parent = Some(wheel);
            let place = p.with_z(0.19) + DVec3::Y * 0.4 * long;
            kit.cube(
                "aiguille",
                place,
                Vec3::new(0.008, long as f32, 0.004),
                DARK,
            );
            kit.parent = None;
        }
    }
}
