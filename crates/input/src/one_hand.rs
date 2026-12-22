//! Jouer d'une seule main : les actions hors de portée passent sur des entrées à portée.
//!
//! La disposition se calcule depuis les liaisons du jeu, sans rien demander à son créateur :
//! les déplacements et la visée gardent quatre directions groupées, chaque action garde sa
//! touche si la main l'atteint, les autres prennent la touche symétrique ou la première libre.
//! S'il n'y a plus de place, une touche fait passer à un second jeu de commandes.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use crate::{Binding, Hand, InputMap};

/// Disposition pour une seule main.
#[derive(Debug, Clone, PartialEq)]
pub struct OneHandLayout {
    /// Commandes de départ.
    pub first: InputMap,
    /// Commandes après la touche de changement (les mêmes que `first` si tout tient).
    pub second: InputMap,
    /// Touches qui passent d'un jeu de commandes à l'autre (vide si tout tient).
    pub switch: Vec<Binding>,
    /// Actions qui n'ont pas trouvé de place.
    pub left_out: Vec<String>,
}

/// Quatre directions : haut, bas, gauche, droite.
type Quad = [&'static str; 4];

const LEFT_STICK: Quad = [
    "PadAxis:LeftStickY+",
    "PadAxis:LeftStickY-",
    "PadAxis:LeftStickX-",
    "PadAxis:LeftStickX+",
];
const RIGHT_STICK: Quad = [
    "PadAxis:RightStickY+",
    "PadAxis:RightStickY-",
    "PadAxis:RightStickX-",
    "PadAxis:RightStickX+",
];
const DPAD: Quad = [
    "Pad:DPadUp",
    "Pad:DPadDown",
    "Pad:DPadLeft",
    "Pad:DPadRight",
];
const FACE: Quad = ["Pad:North", "Pad:South", "Pad:West", "Pad:East"];
const MOUSE: Quad = [
    "MouseAxis:Y+",
    "MouseAxis:Y-",
    "MouseAxis:X-",
    "MouseAxis:X+",
];
const WASD: Quad = ["Key:KeyW", "Key:KeyS", "Key:KeyA", "Key:KeyD"];
const RFQE: Quad = ["Key:KeyR", "Key:KeyF", "Key:KeyQ", "Key:KeyE"];
const IJKL: Quad = ["Key:KeyI", "Key:KeyK", "Key:KeyJ", "Key:KeyL"];
const ARROWS: Quad = [
    "Key:ArrowUp",
    "Key:ArrowDown",
    "Key:ArrowLeft",
    "Key:ArrowRight",
];

/// Ce qu'une main atteint sur un appareil.
struct Reach {
    gamepad: bool,
    /// Groupes de quatre directions à portée, du plus commode au moins commode.
    quads: &'static [Quad],
    /// Groupes hors de portée, à replacer.
    away: &'static [Quad],
    /// Entrées à portée, de la plus commode à la moins commode.
    spare: &'static [&'static str],
    /// Entrée qui change de jeu de commandes quand il en faut deux.
    switch: &'static str,
}

/// Entrées symétriques d'une manette.
const PAD_MIRROR: [(&str, &str); 10] = [
    ("Pad:LeftTrigger2", "Pad:RightTrigger2"),
    ("Pad:LeftTrigger", "Pad:RightTrigger"),
    ("Pad:LeftThumb", "Pad:RightThumb"),
    ("Pad:Select", "Pad:Start"),
    ("Pad:DPadUp", "Pad:North"),
    ("Pad:DPadDown", "Pad:South"),
    ("Pad:DPadLeft", "Pad:West"),
    ("Pad:DPadRight", "Pad:East"),
    ("Pad:LeftTrigger2", "PadAxis:RightZ+"),
    ("PadAxis:LeftZ+", "Pad:RightTrigger2"),
];

/// Entrées les plus utilisées d'abord : ces actions choisissent leur place en premier.
const IMPORTANCE: [&str; 14] = [
    "Mouse:Left",
    "Pad:RightTrigger2",
    "Key:Space",
    "Pad:South",
    "Mouse:Right",
    "Pad:LeftTrigger2",
    "Key:KeyE",
    "Pad:West",
    "Pad:East",
    "Pad:North",
    "Pad:RightTrigger",
    "Pad:LeftTrigger",
    "Key:ShiftLeft",
    "Pad:RightThumb",
];

const PAD_LEFT: Reach = Reach {
    gamepad: true,
    quads: &[LEFT_STICK, DPAD],
    away: &[RIGHT_STICK],
    spare: &[
        "Pad:LeftTrigger2",
        "Pad:LeftTrigger",
        "Pad:DPadDown",
        "Pad:DPadRight",
        "Pad:DPadLeft",
        "Pad:DPadUp",
        "Pad:Select",
        "Pad:LeftThumb",
    ],
    switch: "Pad:LeftThumb",
};
const PAD_RIGHT: Reach = Reach {
    gamepad: true,
    quads: &[RIGHT_STICK, FACE],
    away: &[LEFT_STICK],
    spare: &[
        "Pad:RightTrigger2",
        "Pad:RightTrigger",
        "Pad:South",
        "Pad:East",
        "Pad:West",
        "Pad:North",
        "Pad:Start",
        "Pad:RightThumb",
    ],
    switch: "Pad:RightThumb",
};
const KEYS_LEFT: Reach = Reach {
    gamepad: false,
    quads: &[WASD, RFQE],
    away: &[ARROWS, IJKL, MOUSE],
    spare: &[
        "Key:Space",
        "Key:KeyE",
        "Key:KeyF",
        "Key:KeyR",
        "Key:KeyQ",
        "Key:KeyC",
        "Key:KeyX",
        "Key:KeyV",
        "Key:KeyZ",
        "Key:KeyG",
        "Key:KeyT",
        "Key:KeyB",
        "Key:Digit1",
        "Key:Digit2",
        "Key:Digit3",
        "Key:Digit4",
        "Key:Digit5",
        "Key:Tab",
        "Key:Escape",
        "Key:ShiftLeft",
        "Key:ControlLeft",
        "Key:Backquote",
        "Key:F1",
        "Key:F2",
        "Key:F3",
        "Key:F4",
        "Key:F5",
        "Key:KeyW",
        "Key:KeyA",
        "Key:KeyS",
        "Key:KeyD",
    ],
    switch: "Key:Backquote",
};
const KEYS_RIGHT: Reach = Reach {
    gamepad: false,
    quads: &[ARROWS, IJKL],
    away: &[WASD, MOUSE],
    spare: &[
        "Key:Enter",
        "Key:KeyO",
        "Key:KeyU",
        "Key:KeyP",
        "Key:Period",
        "Key:Comma",
        "Key:KeyM",
        "Key:KeyN",
        "Key:KeyH",
        "Key:KeyY",
        "Key:Backspace",
        "Key:ShiftRight",
        "Key:Digit0",
        "Key:Digit9",
        "Key:Digit8",
        "Key:Digit7",
        "Key:Digit6",
        "Key:Slash",
        "Key:Minus",
        "Key:Equal",
        "Key:ControlRight",
        "Key:F12",
        "Key:F11",
        "Key:F10",
        "Key:F9",
        "Key:F8",
        "Key:KeyI",
        "Key:KeyJ",
        "Key:KeyK",
        "Key:KeyL",
        "Key:Space",
        "Key:Backslash",
    ],
    switch: "Key:Backslash",
};

/// Action d'une couche : `None` = valable partout, sinon le contexte.
type Slot = (Option<String>, String);

/// Placement sur un appareil.
#[derive(Default)]
struct Placement {
    first: BTreeMap<Slot, Vec<String>>,
    second: BTreeMap<Slot, Vec<String>>,
    /// Directions restées sur le stick (ou sa croix de touches) : les mêmes dans les deux jeux.
    steady: BTreeSet<Slot>,
    overflow: bool,
    left_out: BTreeSet<String>,
}

impl InputMap {
    /// Disposition pour jouer d'une seule main ; `None` avec les deux mains.
    #[must_use]
    pub fn one_handed(&self, hand: Hand) -> Option<OneHandLayout> {
        let devices = match hand {
            Hand::Both => return None,
            Hand::Left => [KEYS_LEFT, PAD_LEFT],
            Hand::Right => [KEYS_RIGHT, PAD_RIGHT],
        };
        let mut first = self.clone();
        let mut second = self.clone();
        let mut switch = Vec::new();
        let mut left_out = BTreeSet::new();
        let placements: Vec<(bool, Placement)> = devices
            .iter()
            .map(|reach| {
                let mut placed = place(self, reach, false);
                if placed.overflow {
                    placed = place(self, reach, true);
                    switch.extend(reach.switch.parse::<Binding>());
                }
                left_out.append(&mut placed.left_out);
                (reach.gamepad, placed)
            })
            .collect();
        for (slot, original) in slots(self) {
            let bindings = |second: bool| -> Vec<Binding> {
                let mut list: Vec<Binding> = Vec::new();
                for (gamepad, placed) in &placements {
                    let own = if second {
                        &placed.second
                    } else {
                        &placed.first
                    };
                    list.extend(
                        own.get(&slot)
                            .into_iter()
                            .flatten()
                            .filter_map(|b| b.parse().ok()),
                    );
                    // La souris reste utilisable : elle ne prend la place de rien.
                    if !gamepad {
                        list.extend(original.iter().filter(|b| is_mouse(b)).cloned());
                    }
                }
                list
            };
            first.replace_bindings(slot.0.as_deref(), &slot.1, bindings(false));
            second.replace_bindings(slot.0.as_deref(), &slot.1, bindings(true));
        }
        Some(OneHandLayout {
            first,
            second,
            switch,
            left_out: left_out.into_iter().collect(),
        })
    }
}

fn is_mouse(binding: &Binding) -> bool {
    matches!(
        binding,
        Binding::MouseButton(_) | Binding::MouseAxis { .. } | Binding::Wheel(_)
    )
}

fn slots(map: &InputMap) -> Vec<(Slot, Vec<Binding>)> {
    std::iter::once(None)
        .chain(map.contexts().map(|(name, _)| Some(name.to_owned())))
        .flat_map(|context| {
            let names: Vec<String> = match &context {
                None => map.global_actions().map(str::to_owned).collect(),
                Some(c) => map
                    .context(c)
                    .map(|c| c.actions().map(str::to_owned).collect())
                    .unwrap_or_default(),
            };
            names.into_iter().map(move |action| {
                let bindings = map.bindings_in(context.as_deref(), &action).to_vec();
                ((context.clone(), action), bindings)
            })
        })
        .collect()
}

/// Liaisons actives en même temps qu'une couche : `[actions]` l'est avec tous les contextes.
fn together(a: Option<&str>, b: Option<&str>) -> bool {
    a.is_none() || b.is_none() || a == b
}

/// Entrées déjà prises, avec la couche qui les prend.
#[derive(Default)]
struct Taken(Vec<(Option<String>, String)>);

impl Taken {
    fn free(&self, context: Option<&str>, input: &str) -> bool {
        !self
            .0
            .iter()
            .any(|(c, i)| i == input && together(c.as_deref(), context))
    }

    fn take(&mut self, context: Option<&str>, input: &str) {
        self.0.push((context.map(str::to_owned), input.to_owned()));
    }
}

fn place(map: &InputMap, reach: &Reach, with_switch: bool) -> Placement {
    let mut actions: Vec<(Slot, Vec<String>)> = slots(map)
        .into_iter()
        .map(|(slot, bindings)| {
            // Une action sans rien sur manette n'y est pas ajoutée ; la souris compte comme
            // le clavier, car une seule main ne tient pas les deux.
            let own = bindings
                .iter()
                .filter(|b| b.is_gamepad() == reach.gamepad)
                .map(ToString::to_string)
                .collect();
            (slot, own)
        })
        .filter(|(_, own): &(Slot, Vec<String>)| !own.is_empty())
        .collect();
    let rank = |own: &[String]| {
        own.iter()
            .filter_map(|b| IMPORTANCE.iter().position(|i| i == b))
            .min()
            .unwrap_or(IMPORTANCE.len())
    };
    actions.sort_by_key(|(slot, own)| (rank(own), slot.clone()));

    let mut out = Placement::default();
    let mut taken = Taken::default();
    if with_switch {
        taken.take(None, reach.switch);
    }
    place_quads(&actions, reach, &mut taken, &mut out);

    // Ce que la main atteint déjà ne bouge pas.
    let mut waiting = Vec::new();
    for (slot, own) in &actions {
        if out.first.contains_key(slot) {
            continue;
        }
        let kept: Vec<String> = own
            .iter()
            .filter(|b| reach.spare.contains(&b.as_str()) && taken.free(slot.0.as_deref(), b))
            .cloned()
            .collect();
        if kept.is_empty() {
            waiting.push((slot, own));
        } else {
            for b in &kept {
                taken.take(slot.0.as_deref(), b);
            }
            out.first.insert(slot.clone(), kept);
        }
    }
    // Les autres : la touche symétrique, sinon la première libre.
    let find = |taken: &Taken, slot: &Slot, own: &[String]| -> Option<String> {
        let mirrored = own.iter().flat_map(|b| {
            PAD_MIRROR.iter().filter_map(move |(l, r)| {
                if b == l {
                    Some(*r)
                } else if b == r {
                    Some(*l)
                } else {
                    None
                }
            })
        });
        own.iter()
            .map(String::as_str)
            .chain(mirrored)
            .filter(|b| reach.spare.contains(b))
            .chain(reach.spare.iter().copied())
            .find(|b| taken.free(slot.0.as_deref(), b))
            .map(str::to_owned)
    };
    let mut later = Vec::new();
    for (slot, own) in waiting {
        if let Some(input) = find(&taken, slot, own) {
            taken.take(slot.0.as_deref(), &input);
            out.first.insert(slot.clone(), vec![input]);
        } else {
            later.push((slot, own));
        }
    }
    out.overflow = !later.is_empty();
    // Second jeu de commandes : le stick et ce qui est valable partout y restent ; la croix,
    // qui remplaçait l'autre stick, y porte des actions.
    out.second = out
        .first
        .iter()
        .filter(|(slot, _)| slot.0.is_none() || out.steady.contains(*slot))
        .map(|(s, b)| (s.clone(), b.clone()))
        .collect();
    let mut taken_second = Taken::default();
    taken_second.take(None, reach.switch);
    for (slot, bindings) in &out.second {
        for b in bindings {
            taken_second.take(slot.0.as_deref(), b);
        }
    }
    for (slot, own) in later {
        if let Some(input) = find(&taken_second, slot, own) {
            taken_second.take(slot.0.as_deref(), &input);
            out.second.insert(slot.clone(), vec![input]);
        } else {
            out.left_out.insert(slot.1.clone());
        }
    }
    if !out.overflow {
        out.second = out.first.clone();
    }
    out
}

/// Place les déplacements et la visée : quatre directions vont ensemble.
fn place_quads(
    actions: &[(Slot, Vec<String>)],
    reach: &Reach,
    taken: &mut Taken,
    out: &mut Placement,
) {
    let contexts: BTreeSet<&Option<String>> = actions.iter().map(|(s, _)| &s.0).collect();
    for context in contexts {
        // Les croix de boutons ne sont un groupe qu'une fois choisies : d'ordinaire, leurs
        // boutons portent des actions sans rapport.
        let own = reach
            .quads
            .iter()
            .filter(|q| **q != DPAD && **q != FACE && **q != RFQE)
            .map(|q| (q, true));
        for (quad, near) in own.chain(reach.away.iter().map(|q| (q, false))) {
            let members: Vec<(usize, &Slot)> = quad
                .iter()
                .enumerate()
                .flat_map(|(i, input)| {
                    actions
                        .iter()
                        .filter(move |(slot, own)| {
                            slot.0 == *context && own.iter().any(|b| b == input)
                        })
                        .map(move |(slot, _)| (i, slot))
                })
                .filter(|(_, slot)| !out.first.contains_key(*slot))
                .collect();
            let directions: HashSet<usize> = members.iter().map(|(i, _)| *i).collect();
            if directions.len() < 2 {
                continue;
            }
            let target = if near {
                Some(quad)
            } else {
                reach.quads.iter().find(|q| {
                    directions
                        .iter()
                        .all(|&i| taken.free(context.as_deref(), q[i]))
                })
            };
            let Some(target) = target else {
                continue;
            };
            for (i, slot) in members {
                let list = out.first.entry(slot.clone()).or_default();
                if !list.iter().any(|b| b == target[i]) {
                    list.push(target[i].to_owned());
                }
                if *target == reach.quads[0] {
                    out.steady.insert(slot.clone());
                }
            }
            for i in directions {
                taken.take(context.as_deref(), target[i]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    const GAME: &str = r#"
version = 2
[actions]
pause = ["Key:Escape", "Pad:Start"]
[contexts.game.actions]
move_up = ["Key:KeyW", "PadAxis:LeftStickY+"]
move_down = ["Key:KeyS", "PadAxis:LeftStickY-"]
move_left = ["Key:KeyA", "PadAxis:LeftStickX-"]
move_right = ["Key:KeyD", "PadAxis:LeftStickX+"]
look_up = ["MouseAxis:Y+", "PadAxis:RightStickY+"]
look_down = ["MouseAxis:Y-", "PadAxis:RightStickY-"]
look_left = ["MouseAxis:X-", "PadAxis:RightStickX-"]
look_right = ["MouseAxis:X+", "PadAxis:RightStickX+"]
fire = ["Mouse:Left", "Pad:RightTrigger2"]
aim = ["Mouse:Right", "Pad:LeftTrigger2"]
jump = ["Key:Space", "Pad:South"]
use = ["Key:KeyE", "Pad:West"]
reload = ["Key:KeyR", "Pad:North"]
crouch = ["Key:ControlLeft", "Pad:East"]
next = ["Wheel:Up", "Pad:RightTrigger"]
map = ["Key:KeyM", "Pad:Select"]
"#;

    fn game() -> InputMap {
        InputMap::from_toml_str(GAME, Path::new("input.toml")).unwrap()
    }

    /// Entrées à portée d'une main, écrites à part du code testé.
    fn within(hand: Hand, b: &Binding) -> bool {
        let name = b.to_string();
        if is_mouse(b) {
            return true;
        }
        let left = [
            "Left",
            "ShiftLeft",
            "ControlLeft",
            "DPad",
            "Select",
            "KeyQ",
            "KeyW",
            "KeyE",
            "KeyR",
            "KeyT",
            "KeyA",
            "KeyS",
            "KeyD",
            "KeyF",
            "KeyG",
            "KeyZ",
            "KeyX",
            "KeyC",
            "KeyV",
            "KeyB",
            "Digit1",
            "Digit2",
            "Digit3",
            "Digit4",
            "Digit5",
            "Tab",
            "Space",
            "Escape",
            "Backquote",
            "F1",
            "F2",
            "F3",
            "F4",
            "F5",
        ];
        let input = name.split(':').nth(1).unwrap();
        let is_left = !name.starts_with("Key:Arrow")
            && left.iter().any(|l| {
                if l.starts_with('F') {
                    input == *l
                } else {
                    input.starts_with(l)
                }
            });
        match hand {
            Hand::Left => is_left,
            Hand::Right => !is_left || input == "Space",
            Hand::Both => true,
        }
    }

    #[test]
    fn every_action_is_reachable_with_either_hand() {
        let map = game();
        assert!(map.one_handed(Hand::Both).is_none());
        for hand in [Hand::Left, Hand::Right] {
            let layout = map.one_handed(hand).unwrap();
            assert!(layout.left_out.is_empty(), "{hand:?} {:?}", layout.left_out);
            for action in map.actions() {
                for gamepad in [false, true] {
                    let all: Vec<&Binding> = layout
                        .first
                        .bindings(action)
                        .iter()
                        .chain(layout.second.bindings(action))
                        .filter(|b| b.is_gamepad() == gamepad && !is_mouse(b))
                        .collect();
                    assert!(!all.is_empty(), "{hand:?} « {action} » manette={gamepad}");
                    for b in all {
                        assert!(within(hand, b), "{hand:?} « {action} » sur {b}");
                    }
                }
            }
            // Jamais deux actions sur la même entrée d'un même jeu de commandes.
            for map in [&layout.first, &layout.second] {
                let mut seen = HashSet::new();
                for (_, bindings) in map.active(Some("game")) {
                    for b in bindings {
                        assert!(seen.insert(b.to_string()), "{hand:?} : {b} pris deux fois");
                        assert!(!layout.switch.contains(b), "{b} change de commandes");
                    }
                }
            }
        }
    }

    #[test]
    fn directions_stay_together() {
        let left = game().one_handed(Hand::Left).unwrap();
        let on = |map: &InputMap, action: &str| -> Vec<String> {
            map.bindings(action)
                .iter()
                .map(ToString::to_string)
                .collect()
        };
        assert_eq!(
            on(&left.first, "move_up"),
            ["Key:KeyW", "PadAxis:LeftStickY+"]
        );
        assert_eq!(
            on(&left.first, "look_up"),
            ["Key:KeyR", "MouseAxis:Y+", "Pad:DPadUp"]
        );
        assert_eq!(
            on(&left.first, "look_left"),
            ["Key:KeyQ", "MouseAxis:X-", "Pad:DPadLeft"]
        );
        // Tout ne tient pas sur une demi-manette : L3 passe au second jeu, où l'on se
        // déplace encore.
        assert_eq!(left.switch.len(), 1);
        assert_eq!(left.switch[0].to_string(), "Pad:LeftThumb");
        assert!(on(&left.second, "move_up").contains(&"PadAxis:LeftStickY+".to_owned()));
        assert!(on(&left.first, "aim").contains(&"Pad:LeftTrigger2".to_owned()));
        assert!(on(&left.first, "fire").contains(&"Pad:LeftTrigger".to_owned()));
        let right = game().one_handed(Hand::Right).unwrap();
        assert_eq!(on(&right.first, "move_up")[0], "Key:ArrowUp");
        assert!(on(&right.first, "look_up").contains(&"PadAxis:RightStickY+".to_owned()));
        assert!(on(&right.first, "move_up").contains(&"Pad:North".to_owned()));
    }

    #[test]
    fn a_simple_game_needs_no_second_set() {
        let map = InputMap::from_toml_str(
            "version = 1\n[actions]\nleft = [\"Key:ArrowLeft\", \"Pad:DPadLeft\"]\nright = [\"Key:ArrowRight\", \"Pad:DPadRight\"]\njump = [\"Key:Space\", \"Pad:South\"]\n",
            Path::new("input.toml"),
        )
        .unwrap();
        let left = map.one_handed(Hand::Left).unwrap();
        assert!(left.switch.is_empty() && left.first == left.second);
        assert_eq!(left.first.bindings("left")[0].to_string(), "Key:KeyA");
        let right = map.one_handed(Hand::Right).unwrap();
        assert_eq!(right.first.bindings("left")[0].to_string(), "Key:ArrowLeft");
        assert!(right.left_out.is_empty());
    }
}
