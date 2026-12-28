//! Rôle d'une pièce mécanique, d'après le nom de son objet (`engine.piston_2`).

use crate::damage::Role;
use crate::damage::parts::{Named, named};

/// Arbre à cames : admission ou échappement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Cams {
    /// Admission.
    Intake,
    /// Échappement.
    Exhaust,
}

/// Pédale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[allow(missing_docs)]
pub enum Pedal {
    Gas,
    Brake,
    Clutch,
}

/// Bras de suspension ou de direction : du châssis au porte-moyeu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Link {
    /// Triangle ou bras tiré ; à l'avant, sa rotule porte l'axe de pivot de la roue.
    Arm,
    /// Bras qui porte le ressort arrière.
    Spring,
    /// Bras supérieur.
    Upper,
    /// Barre de pince.
    Toe,
    /// Biellette de direction : son bout intérieur suit la crémaillère.
    Steering,
}

/// Rôle d'une pièce. Les numéros de cylindre, de rapport et de roue partent de 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Part {
    /// Vilebrequin, volant moteur, poulies et courroies qui tournent avec lui.
    Crank,
    /// Bielle ; origine sur le maneton.
    Rod(u8),
    /// Piston ; origine sur son axe.
    Piston(u8),
    /// Arbre à cames.
    Camshaft(Cams),
    /// Soupapes d'un cylindre ; axe dans le sens de l'ouverture.
    Valve(Cams, u8),
    /// Poulie d'accessoire, entraînée par celle du vilebrequin.
    Pulley,
    /// Poulie du vilebrequin.
    CrankPulley,
    /// Arbre du turbo.
    Turbo,
    /// Ventilateur du radiateur.
    Fan,
    /// Arbre primaire de la boîte.
    ShaftIn,
    /// Arbre secondaire.
    ShaftOut,
    /// Pignon fou d'un rapport.
    Gear(u8),
    /// Crabot entre deux rapports ; le plus petit des deux.
    Dog(u8),
    /// Fourchette du même crabot.
    Fork(u8),
    /// Couronne et différentiel.
    Differential,
    /// Carter : transparent en vue éclatée.
    Casing,
    /// Pièce interne ou accessoire qui suit le moteur.
    Block,
    /// Crémaillère.
    Rack,
    /// Pignon ou arbre de la colonne de direction.
    Column,
    /// Bras vers la roue.
    Link(Link, u8),
    /// Ressort.
    Spring(u8),
    /// Corps d'amortisseur, tenu par la roue.
    Damper(u8),
    /// Tige d'amortisseur, tenue par la caisse.
    Strut(u8),
    /// Arbre de transmission.
    Driveshaft(u8),
    /// Pièce fixe du châssis, visible en vue éclatée.
    Frame,
    /// Pédale.
    Pedal(Pedal),
    /// Levier de vitesses.
    GearLever,
    /// Frein à main.
    Handbrake,
    /// Manette du volant : gauche (clignotants) ou droite (essuie-glaces).
    Stalk(bool),
    /// Bouton, qui s'enfonce.
    Button,
    /// Bouton qui tourne.
    Knob,
    /// Écran que le jeu dessine.
    Screen,
    /// Vitre d'une portière.
    Window(u8),
    /// Poignée d'une portière.
    Handle(u8),
    /// Essuie-glace du pare-brise.
    Wiper,
    /// Essuie-glace de la lunette.
    RearWiper,
    /// Corps d'un vérin de capot (`false`) ou de coffre (`true`).
    GasTube(bool),
    /// Tige d'un vérin.
    GasRod(bool),
    /// Courroie d'accessoires.
    Belt,
    /// Maillon d'une chaîne de distribution : chaîne, rang.
    Chain(u8, u8),
    /// Arbre intermédiaire d'une boîte à trois arbres.
    ShaftCounter,
    /// Pignon de renvoi de la marche arrière.
    Idler,
    /// Satellite du différentiel ; son axe tourne avec la couronne.
    Satellite(u8),
    /// Planétaire, lié à la roue.
    SideGear(u8),
    /// Arbre de transmission et pignon d'attaque, qui suivent la sortie de boîte.
    Propshaft,
    /// Bague extérieure du roulement d'une roue.
    OuterRace(u8),
    /// Bague intérieure, qui tourne avec la roue.
    InnerRace(u8),
    /// Cage des billes.
    Cage(u8),
    /// Bille : roue, rang.
    Ball(u8, u8),
    /// Ligne d'échappement, qui suit un peu le moteur.
    Exhaust,
}

impl Part {
    /// Cylindre dont la pièce fait partie, à partir de 0.
    #[must_use]
    pub fn cylinder(self) -> Option<usize> {
        match self {
            Self::Piston(i) | Self::Rod(i) | Self::Valve(_, i) => Some(i.into()),
            _ => None,
        }
    }

    /// Caché par les carters : dessiné seulement en vue éclatée.
    #[must_use]
    pub fn inside(self) -> bool {
        matches!(
            self,
            Self::Crank
                | Self::Rod(_)
                | Self::Piston(_)
                | Self::Camshaft(_)
                | Self::Valve(..)
                | Self::Turbo
                | Self::ShaftIn
                | Self::ShaftOut
                | Self::Gear(_)
                | Self::Dog(_)
                | Self::Fork(_)
                | Self::Differential
                | Self::Chain(..)
                | Self::ShaftCounter
                | Self::Idler
                | Self::Satellite(_)
                | Self::SideGear(_)
        )
    }

    /// Tourne sur elle-même quand la voiture roule ou que le moteur tourne.
    #[must_use]
    pub fn spins(self) -> bool {
        matches!(
            self,
            Self::Crank
                | Self::CrankPulley
                | Self::Pulley
                | Self::Camshaft(_)
                | Self::Turbo
                | Self::Fan
                | Self::ShaftIn
                | Self::ShaftOut
                | Self::ShaftCounter
                | Self::Idler
                | Self::Gear(_)
                | Self::Dog(_)
                | Self::Differential
                | Self::SideGear(_)
                | Self::Propshaft
                | Self::Driveshaft(_)
                | Self::InnerRace(_)
                | Self::Cage(_)
        )
    }

    /// Pièce du groupe moteur, qui bascule avec lui.
    #[must_use]
    pub fn on_engine(self) -> bool {
        self.inside()
            || matches!(
                self,
                Self::Casing | Self::Block | Self::Pulley | Self::CrankPulley | Self::Belt
            )
    }

    /// Pièce de la carrosserie, transparente avec elle en vue éclatée.
    #[must_use]
    pub fn on_body(self) -> bool {
        matches!(
            self,
            Self::Casing
                | Self::Window(_)
                | Self::Handle(_)
                | Self::Wiper
                | Self::RearWiper
                | Self::Button
        )
    }

    /// Ne bouge pas par elle-même.
    #[must_use]
    pub fn is_still(self) -> bool {
        matches!(
            self,
            Self::Casing | Self::Block | Self::Frame | Self::Screen
        )
    }

    /// Distance (m) jusqu'à laquelle on la dessine.
    #[must_use]
    pub fn seen_from(self) -> f32 {
        match self {
            Self::Pedal(_)
            | Self::GearLever
            | Self::Handbrake
            | Self::Stalk(_)
            | Self::Button
            | Self::Knob => 14.0,
            Self::Window(_) | Self::Handle(_) => f32::INFINITY,
            _ => 40.0,
        }
    }
}

/// Moteur, boîte, pont ou ligne d'échappement d'un seul bloc, sans pièce qui bouge : la mécanique
/// calculée le remplace quand elle se montre.
#[must_use]
pub fn stand_in(name: &str) -> bool {
    let (owner, text) = name.split_once('.').unwrap_or((name, ""));
    let digits = |t: &str| t.bytes().all(|b| b.is_ascii_digit());
    let text = text.split('.').next().unwrap_or(text);
    if owner == "engine" {
        return digits(text);
    }
    let whole = ["engine", "gearbox", "exhaust", "propshaft", "axle"];
    owner == "chassis" && whole.contains(&text)
}

/// Début du nom d'une pièce, sans son groupe, et texte qui la nomme à l'écran
/// (`engine.mechanics.<texte>`). Le premier qui convient l'emporte.
const LABELS: [(&str, &str); 51] = [
    ("crankshaft", "crankshaft"),
    ("flywheel", "flywheel"),
    ("piston", "piston"),
    ("rod", "rod"),
    ("valve_in", "valve_in"),
    ("valve_ex", "valve_ex"),
    ("camshaft", "camshaft"),
    ("timing_chain", "timing"),
    ("sprocket", "timing"),
    ("block", "block"),
    ("head", "head"),
    ("rocker", "cover"),
    ("case", "case"),
    ("sump", "sump"),
    ("belt", "belt"),
    ("pulley_alternator", "alternator"),
    ("pulley_water", "water_pump"),
    ("pulley_ac", "air_compressor"),
    ("pulley_crank", "crankshaft"),
    ("pulley_blower", "supercharger"),
    ("accessories", "accessories"),
    ("fan", "fan"),
    ("intake", "intake"),
    ("manifold", "manifold"),
    ("turbo", "turbo"),
    ("supercharger", "supercharger"),
    ("stator", "stator"),
    ("shaft_in", "clutch_shaft"),
    ("shaft_counter", "countershaft"),
    ("shaft_out", "output_shaft"),
    ("gear_r", "reverse"),
    ("gearbox", "gearbox"),
    ("gear_", "gear"),
    ("idler", "idler"),
    ("dog", "dog"),
    ("fork", "fork"),
    ("rails", "fork"),
    ("lever", "lever"),
    ("differential", "differential"),
    ("satellite", "satellite"),
    ("side_gear", "side_gear"),
    ("halfshaft", "halfshaft"),
    ("pinion_drive", "propshaft"),
    ("propshaft", "propshaft"),
    ("axle", "axle"),
    ("bearing", "bearing"),
    ("catalyst", "catalyst"),
    ("resonator", "resonator"),
    ("silencer", "silencer"),
    ("exhaust", "exhaust"),
    ("engine", "block"),
];

/// Texte et numéro d'une pièce calculée, pour l'écrire sur l'image. Seuls les pistons et les
/// rapports ont un numéro : les autres pièces d'une même sorte partagent leur nom.
#[must_use]
pub fn label(name: &str) -> Option<(&'static str, Option<u8>)> {
    let text = name.split_once('.').map_or(name, |n| n.1);
    let (_, key) = LABELS.iter().find(|(start, _)| text.starts_with(start))?;
    let counted = matches!(*key, "piston" | "gear");
    let number = text.rsplit('_').next().and_then(|n| n.parse().ok());
    Some((key, number.filter(|_| counted)))
}

/// Roue dite par la fin d'un nom : `fl`, `fr`, `rl`, `rr` ; `l` et `r` : à l'avant.
fn wheel(word: &str) -> Option<u8> {
    match word {
        "fl" | "l" => Some(0),
        "fr" | "r" => Some(1),
        "rl" => Some(2),
        "rr" => Some(3),
        _ => None,
    }
}

/// Numéro écrit à partir de 1, rendu à partir de 0.
fn number(word: &str, most: u8) -> Option<u8> {
    let n: u8 = word.parse().ok()?;
    (1..=most).contains(&n).then(|| n - 1)
}

fn cams(word: &str) -> Option<Cams> {
    // `in_2` : arbre de la seconde rangée d'un V.
    match word.split('_').next()? {
        "in" => Some(Cams::Intake),
        "ex" => Some(Cams::Exhaust),
        _ => None,
    }
}

fn engine(text: &str) -> Part {
    let (word, rest) = text.split_once('_').unwrap_or((text, ""));
    let found = match word {
        "crankshaft" | "flywheel" => Some(Part::Crank),
        "rod" => number(rest, 16).map(Part::Rod),
        "piston" => number(rest, 16).map(Part::Piston),
        "camshaft" => cams(rest).map(Part::Camshaft),
        "valve" => rest
            .split_once('_')
            .and_then(|(side, n)| Some(Part::Valve(cams(side)?, number(n, 16)?))),
        "pulley" if rest == "crank" => Some(Part::CrankPulley),
        "pulley" => Some(Part::Pulley),
        "turbo" if rest == "shaft" => Some(Part::Turbo),
        "fan" => Some(Part::Fan),
        "shaft" if rest == "in" => Some(Part::ShaftIn),
        "shaft" if rest == "out" => Some(Part::ShaftOut),
        "shaft" if rest == "counter" => Some(Part::ShaftCounter),
        "gear" if rest == "r" => Some(Part::Gear(8)),
        "gear" => number(rest, 8).map(Part::Gear),
        // `dog_34` : entre la troisième et la quatrième.
        "dog" if rest == "r" => Some(Part::Dog(8)),
        "fork" if rest == "r" => Some(Part::Fork(8)),
        "dog" => rest.get(..1).and_then(|n| number(n, 8)).map(Part::Dog),
        "fork" => rest.get(..1).and_then(|n| number(n, 8)).map(Part::Fork),
        "differential" => Some(Part::Differential),
        "belt" => Some(Part::Belt),
        "idler" => Some(Part::Idler),
        "block" | "head" | "rocker" | "sump" | "timing" | "cover" | "gearbox" | "case"
            if rest != "belt" =>
        {
            Some(Part::Casing)
        }
        _ => None,
    };
    found.unwrap_or(Part::Block)
}

fn chassis(text: &str) -> Part {
    let (word, rest) = text.rsplit_once('_').unwrap_or((text, ""));
    let at = |make: fn(u8) -> Part| wheel(rest).map(make);
    let found = match word {
        "arm" => at(|w| Part::Link(Link::Arm, w)),
        "link" => at(|w| Part::Link(Link::Spring, w)),
        "upper" => at(|w| Part::Link(Link::Upper, w)),
        "toe" => at(|w| Part::Link(Link::Toe, w)),
        "tie_rod" => at(|w| Part::Link(Link::Steering, w)),
        "spring" => at(Part::Spring),
        "damper" => at(Part::Damper),
        "strut" => at(Part::Strut),
        "driveshaft" => at(Part::Driveshaft),
        "column" => Some(Part::Column),
        "pinion" => Some(Part::Column),
        "rack" if rest.is_empty() => Some(Part::Rack),
        _ => None,
    };
    found.unwrap_or(Part::Frame)
}

/// Rôle mécanique désigné par le nom d'un objet ; `None` : il suit sa pièce de carrosserie.
#[must_use]
pub fn part(name: &str) -> Option<Part> {
    let (owner, text) = name.split_once('.')?;
    // Blender numérote les doubles : `piston_1.001`.
    let text = text.split('.').next().unwrap_or(text);
    if owner.eq_ignore_ascii_case("chassis") {
        return Some(chassis(text));
    }
    let Named::One(role) = named(owner)? else {
        return None;
    };
    if let Some(name) = text.strip_prefix("button_") {
        return (!name.is_empty()).then_some(Part::Button);
    }
    match role {
        Role::Engine => Some(engine(text)),
        Role::Interior => match text {
            "pedal_gas" => Some(Part::Pedal(Pedal::Gas)),
            "pedal_brake" => Some(Part::Pedal(Pedal::Brake)),
            "pedal_clutch" => Some(Part::Pedal(Pedal::Clutch)),
            "gear_lever" => Some(Part::GearLever),
            "handbrake" => Some(Part::Handbrake),
            "stalk_l" => Some(Part::Stalk(false)),
            "stalk_r" => Some(Part::Stalk(true)),
            "screen" => Some(Part::Screen),
            _ => text
                .strip_prefix("knob_")
                .filter(|n| !n.is_empty())
                .map(|_| Part::Knob),
        },
        Role::Trunk if text == "wiper" => Some(Part::RearWiper),
        Role::Body => {
            if matches!(text, "wiper" | "wiper_l" | "wiper_r") {
                Some(Part::Wiper)
            } else if let Some(rest) = text.strip_prefix("gas_tube_") {
                Some(Part::GasTube(rest.starts_with("trunk")))
            } else {
                text.strip_prefix("gas_rod_")
                    .map(|rest| Part::GasRod(rest.starts_with("trunk")))
            }
        }
        r if r.is_door() && text == "handle" => Some(Part::Handle(r as u8 - Role::DoorFl as u8)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_name_has_its_role() {
        for (name, wanted) in [
            ("engine.crankshaft", Part::Crank),
            ("engine.flywheel", Part::Crank),
            ("engine.piston_4", Part::Piston(3)),
            ("moteur.rod_1.001", Part::Rod(0)),
            ("engine.camshaft_ex", Part::Camshaft(Cams::Exhaust)),
            ("engine.valve_in_2", Part::Valve(Cams::Intake, 1)),
            ("engine.pulley_crank", Part::CrankPulley),
            ("engine.pulley_ac", Part::Pulley),
            ("engine.turbo", Part::Block),
            ("engine.turbo_shaft", Part::Turbo),
            ("engine.gear_6", Part::Gear(5)),
            ("engine.dog_34", Part::Dog(2)),
            ("engine.shaft_out", Part::ShaftOut),
            ("engine.gearbox_case", Part::Casing),
            ("engine.timing_cover", Part::Casing),
            ("engine.timing_belt", Part::Block),
            ("engine.springs", Part::Block),
            ("chassis.tie_rod_l", Part::Link(Link::Steering, 0)),
            ("chassis.arm_fr", Part::Link(Link::Arm, 1)),
            ("chassis.link_rl", Part::Link(Link::Spring, 2)),
            ("chassis.spring_rr", Part::Spring(3)),
            ("chassis.driveshaft_fl", Part::Driveshaft(0)),
            ("chassis.column_2", Part::Column),
            ("chassis.rack", Part::Rack),
            ("chassis.rack_housing", Part::Frame),
            ("chassis.exhaust", Part::Frame),
            ("interior.gear_lever", Part::GearLever),
            ("interior.button_sport", Part::Button),
            ("door_fl.button_window_rr", Part::Button),
            ("interior.knob_volume", Part::Knob),
            ("door_rr.handle", Part::Handle(3)),
            ("body.wiper_l", Part::Wiper),
            ("trunk.wiper", Part::RearWiper),
            ("body.gas_rod_trunk_l", Part::GasRod(true)),
            ("body.gas_tube_hood_r", Part::GasTube(false)),
        ] {
            assert_eq!(part(name), Some(wanted), "{name}");
        }
        for name in [
            "engine",
            "body.floor",
            "interior",
            "interior.dial",
            "interior.steering_wheel",
            "door_fl.panel",
            "body.wipers",
            "wheel_fl",
            "trunk.brake",
        ] {
            assert_eq!(part(name), None, "{name}");
        }
    }
}
