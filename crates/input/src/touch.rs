//! Commandes tactiles (phases 147 et 132) : manches, boutons et zones de visée posés sur l'écran d'un
//! téléphone. Elles produisent les mêmes entrées qu'un clavier ou une manette ([`Binding`]) :
//! un jeu n'a rien à changer dans ses scripts.
//!
//! La disposition vient d'`assets/touch.toml` ([`TouchLayout::load`]) ou, sans ce fichier, des
//! liaisons de manette d'`input.toml` ([`TouchLayout::from_map`]).
//!
//! ```toml
//! version = 1
//!
//! [[control]]
//! kind = "stick"
//! zone = [0.0, 0.3, 0.45, 1.0]
//! left = "PadAxis:LeftStickX-"
//! right = "PadAxis:LeftStickX+"
//!
//! [[control]]
//! kind = "button"
//! at = [0.9, 0.78]
//! label = "Sauter"
//! binding = "Pad:South"
//!
//! [[control]]
//! kind = "look"                     # glisser tourne la vue, un toucher bref tire
//! zone = [0.45, 0.0, 1.0, 1.0]
//! tap = "Mouse:Left"
//!
//! [settings]                        # au départ ; le joueur les change ensuite chez lui
//! gyro = "off"
//! ```

use std::collections::BTreeMap;
use std::path::Path;

use gilrs::{Axis, Button};
use serde::{Deserialize, Serialize};

use crate::cover::ScreenCover;
use crate::gesture::Gestures;
use crate::{Binding, Gesture, InputError, InputMap, InputState, Motion, PhysicalInput};

/// Fichier des commandes tactiles, relatif aux assets.
pub const TOUCH_FILE: &str = "touch.toml";
/// Commandes tactiles d'une partie en ligne (facultatif), relatif aux assets.
pub const TOUCH_ONLINE_FILE: &str = "touch_online.toml";
/// Version du format.
pub const TOUCH_VERSION: u32 = 1;

/// Course du manche jusqu'à la valeur maximale, en part de la hauteur de l'écran.
const STICK_RADIUS: f32 = 0.13;
/// Au-delà de cette part de la course, une direction liée à une touche ou un bouton est enfoncée.
const PRESS_THRESHOLD: f32 = 0.35;
/// Rotation de la vue quand un doigt traverse toute la hauteur de l'écran (degrés).
const LOOK_DEGREES: f32 = 140.0;
/// Durée pendant laquelle un toucher bref garde sa touche enfoncée (s) : au moins un tick.
const TAP_PRESS: f32 = 0.1;
/// Un doigt posé moins longtemps, sans bouger, est un toucher bref (s, part de la hauteur).
const TAP_SECS: f32 = 0.25;
const TAP_STILL: f32 = 0.03;
/// Taille d'un bouton sans `size`, en part de la hauteur de l'écran.
const BUTTON_SIZE: f32 = 0.16;
/// Un doigt un peu à côté d'un bouton l'enfonce quand même.
const BUTTON_MARGIN: f32 = 1.25;

/// Une commande sur l'écran. Positions en parts de la largeur et de la hauteur (0 à 1, depuis
/// le coin en haut à gauche), tailles en parts de la hauteur.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum TouchControl {
    /// Manche qui se centre là où le doigt se pose.
    Stick {
        /// Zone où le doigt peut se poser : gauche, haut, droite, bas.
        zone: [f32; 4],
        /// Liaison de chaque direction (absente : direction ignorée).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        left: Option<String>,
        /// Vers la droite.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        right: Option<String>,
        /// Vers le haut.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        up: Option<String>,
        /// Vers le bas.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        down: Option<String>,
    },
    /// Bouton rond.
    Button {
        /// Centre.
        at: [f32; 2],
        /// Diamètre.
        #[serde(default = "default_button_size")]
        size: f32,
        /// Texte court.
        #[serde(default)]
        label: String,
        /// Ce que le bouton enfonce.
        binding: String,
    },
    /// Zone de visée : le doigt fait tourner la vue, comme la souris.
    Look {
        /// Zone où le doigt peut se poser : gauche, haut, droite, bas.
        zone: [f32; 4],
        /// Degrés tournés quand le doigt parcourt la hauteur de l'écran.
        #[serde(default = "default_look_degrees")]
        degrees: f32,
        /// Ce qu'enfonce un toucher bref dans la zone.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tap: Option<String>,
    },
}

fn default_look_degrees() -> f32 {
    LOOK_DEGREES
}

/// Quand le gyroscope tourne la vue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GyroMode {
    /// Jamais.
    #[default]
    Off,
    /// Toujours.
    On,
    /// Tant qu'un doigt tient la zone de visée : le lever permet de se recaler.
    Touching,
}

/// Réglages tactiles : ceux du jeu (`[settings]` de `touch.toml`), puis ceux du joueur.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TouchSettings {
    /// Taille des commandes (0,5 à 2).
    pub scale: f32,
    /// Opacité des commandes (0 : invisibles, 1 : normales, jusqu'à 2).
    pub opacity: f32,
    /// Gaucher : gauche et droite échangées.
    pub left_handed: bool,
    /// Vitesse de la visée au doigt (0,1 à 5).
    pub look_sensitivity: f32,
    /// Inverse le haut et le bas de la visée au doigt et au gyroscope.
    pub invert_look_y: bool,
    /// Gyroscope.
    pub gyro: GyroMode,
    /// Degrés de vue par degré du téléphone (0,1 à 10).
    pub gyro_sensitivity: f32,
    /// Boutons déplacés, par liaison (`"Pad:South"`) : nouveau centre.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub places: BTreeMap<String, [f32; 2]>,
}

impl Default for TouchSettings {
    fn default() -> Self {
        Self {
            scale: 1.0,
            opacity: 1.0,
            left_handed: false,
            look_sensitivity: 1.0,
            invert_look_y: false,
            gyro: GyroMode::Off,
            gyro_sensitivity: 1.0,
            places: BTreeMap::new(),
        }
    }
}

impl TouchSettings {
    /// Vérifie les bornes.
    ///
    /// # Errors
    /// Réglage hors bornes, avec les bornes.
    pub fn check(&self) -> Result<(), String> {
        for (name, value, min, max) in [
            ("scale", self.scale, 0.5, 2.0),
            ("opacity", self.opacity, 0.0, 2.0),
            ("look_sensitivity", self.look_sensitivity, 0.1, 5.0),
            ("gyro_sensitivity", self.gyro_sensitivity, 0.1, 10.0),
        ] {
            if !(min..=max).contains(&value) {
                return Err(format!(
                    "réglage tactile {name} = {value} : attendu de {min} à {max}"
                ));
            }
        }
        for (name, at) in &self.places {
            if !at.iter().all(|v| (0.0..=1.0).contains(v)) {
                return Err(format!(
                    "bouton « {name} » placé en {at:?} : positions attendues de 0 à 1"
                ));
            }
        }
        Ok(())
    }

    /// Lit les réglages gardés par le joueur.
    ///
    /// # Errors
    /// Fichier illisible, réglage inconnu ou hors bornes.
    pub fn load(path: &Path) -> Result<Self, InputError> {
        let invalid = |reason: String| InputError::Parse {
            path: path.to_path_buf(),
            reason,
        };
        let text = std::fs::read_to_string(path).map_err(|e| InputError::Io {
            path: path.to_path_buf(),
            reason: e.to_string(),
        })?;
        let settings: Self = toml::from_str(&text).map_err(|e| invalid(e.to_string()))?;
        settings.check().map_err(invalid)?;
        Ok(settings)
    }
}

fn default_button_size() -> f32 {
    BUTTON_SIZE
}

/// Disposition des commandes tactiles.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TouchLayout {
    /// Version du format ([`TOUCH_VERSION`]).
    pub version: u32,
    /// Commandes, dans l'ordre du dessin.
    #[serde(default, rename = "control")]
    pub controls: Vec<TouchControl>,
    /// Réglages de départ.
    #[serde(default, skip_serializing_if = "TouchLayout::ordinary")]
    pub settings: TouchSettings,
}

impl TouchLayout {
    fn ordinary(settings: &TouchSettings) -> bool {
        *settings == TouchSettings::default()
    }

    /// Lit `touch.toml`.
    ///
    /// # Errors
    /// Fichier illisible, version inconnue ou liaison invalide.
    pub fn load(path: &Path) -> Result<Self, InputError> {
        let text = std::fs::read_to_string(path).map_err(|e| InputError::Io {
            path: path.to_path_buf(),
            reason: e.to_string(),
        })?;
        Self::from_toml_str(&text, path)
    }

    /// Lit une disposition ; `origin` sert aux messages d'erreur.
    ///
    /// # Errors
    /// TOML invalide, version inconnue ou liaison invalide.
    pub fn from_toml_str(text: &str, origin: &Path) -> Result<Self, InputError> {
        let invalid = |reason: String| InputError::Parse {
            path: origin.to_path_buf(),
            reason,
        };
        let layout: Self = toml::from_str(text).map_err(|e| invalid(e.to_string()))?;
        if layout.version != TOUCH_VERSION {
            return Err(invalid(format!(
                "version {} inconnue ; version lue : {TOUCH_VERSION}",
                layout.version
            )));
        }
        layout.settings.check().map_err(invalid)?;
        for (index, control) in layout.controls.iter().enumerate() {
            if !control.on_screen() {
                return Err(invalid(format!(
                    "commande {} hors de l'écran : positions entre 0 et 1, zone dans l'ordre gauche, haut, droite, bas, taille positive",
                    index + 1
                )));
            }
            for text in control.binding_texts() {
                text.parse::<Binding>()
                    .map_err(|e| invalid(e.to_string()))?;
            }
        }
        Ok(layout)
    }

    /// Disposition déduite des liaisons de manette d'un jeu : un manche pour se déplacer, un
    /// pour regarder, un bouton par action. `None` si le jeu n'a ni liaison de manette ni geste.
    /// Les boutons portent le nom français des actions ([`crate::action_name`]).
    #[must_use]
    pub fn from_map(map: &InputMap) -> Option<Self> {
        Self::from_map_named(map, &|action| crate::action_name(action, true))
    }

    /// Comme [`TouchLayout::from_map`], avec le texte que `name` donne à chaque action.
    #[must_use]
    pub fn from_map_named(map: &InputMap, name: &dyn Fn(&str) -> String) -> Option<Self> {
        let actions: Vec<(&str, Vec<Binding>)> = map
            .actions()
            .map(|action| {
                let found = map
                    .contexts()
                    .map(|(name, _)| Some(name))
                    .chain([None])
                    .flat_map(|context| map.bindings_in(context, action).to_vec())
                    .collect();
                (action, found)
            })
            .collect();
        let bound = |wanted: &Binding| actions.iter().any(|(_, b)| b.contains(wanted));
        let direction = |axis: Axis, positive: bool, pad: Option<Button>| {
            [
                Some(Binding::PadAxis { axis, positive }),
                pad.map(Binding::PadButton),
            ]
            .into_iter()
            .flatten()
            .find(|b| bound(b))
            .map(|b| b.to_string())
        };
        // La croix remplace un manche, elle ne le complète pas : « phares » en haut de la croix
        // n'a rien à faire sur le manche qui tourne le volant.
        let steers = [Axis::LeftStickX, Axis::LeftStickY]
            .into_iter()
            .any(|axis| {
                [true, false].map(|positive| bound(&Binding::PadAxis { axis, positive }))
                    != [false; 2]
            });
        let cross = |button: Button| {
            let (action, _) = actions
                .iter()
                .find(|(_, b)| b.contains(&Binding::PadButton(button)))?;
            (!steers
                || ["up", "down", "left", "right", "forward", "back"]
                    .iter()
                    .any(|d| action.ends_with(d)))
            .then_some(button)
        };
        let stick = |zone, sides: [Option<String>; 4]| {
            let [left, right, up, down] = sides;
            [&left, &right, &up, &down]
                .iter()
                .any(|s| s.is_some())
                .then_some(TouchControl::Stick {
                    zone,
                    left,
                    right,
                    up,
                    down,
                })
        };
        // Les boutons sont essayés avant les manches : la zone de droite peut les entourer.
        let mut controls: Vec<TouchControl> = [
            stick(
                [0.0, 0.25, 0.45, 1.0],
                [
                    direction(Axis::LeftStickX, false, cross(Button::DPadLeft)),
                    direction(Axis::LeftStickX, true, cross(Button::DPadRight)),
                    direction(Axis::LeftStickY, true, cross(Button::DPadUp)),
                    direction(Axis::LeftStickY, false, cross(Button::DPadDown)),
                ],
            ),
            // Une visée à la souris se fait au doigt, bien plus précis qu'un manche.
            if looks_around(map) {
                Some(TouchControl::Look {
                    zone: [0.45, 0.0, 1.0, 1.0],
                    degrees: LOOK_DEGREES,
                    tap: None,
                })
            } else {
                stick(
                    [0.45, 0.15, 1.0, 1.0],
                    [
                        direction(Axis::RightStickX, false, None),
                        direction(Axis::RightStickX, true, None),
                        direction(Axis::RightStickY, true, None),
                        direction(Axis::RightStickY, false, None),
                    ],
                )
            },
        ]
        .into_iter()
        .flatten()
        .collect();
        // Une action a un seul bouton, et une place un seul bouton : gâchettes et boutons de
        // tranche partagent la leur.
        let on_stick: Vec<String> = controls
            .iter()
            .flat_map(TouchControl::binding_texts)
            .map(str::to_owned)
            .collect();
        let mut placed: Vec<(&str, [f32; 2])> = Vec::new();
        for (button, at) in BUTTON_PLACES {
            let binding = Binding::PadButton(button);
            let text = binding.to_string();
            let Some((action, bindings)) = actions.iter().find(|(_, b)| b.contains(&binding))
            else {
                continue;
            };
            let steered = bindings.iter().any(|b| on_stick.contains(&b.to_string()));
            if steered || placed.iter().any(|(a, p)| a == action || *p == at) {
                continue;
            }
            placed.push((action, at));
            controls.push(TouchControl::Button {
                at,
                size: BUTTON_SIZE,
                label: name(action),
                binding: text,
            });
        }
        // Un jeu fait seulement de gestes n'a rien à afficher, mais écoute les doigts.
        (!controls.is_empty() || binds(map, |b| matches!(b, Binding::Touch(_)))).then_some(Self {
            version: TOUCH_VERSION,
            controls,
            settings: TouchSettings::default(),
        })
    }
}

/// `true` si le jeu vise à la souris (une action liée à `MouseAxis`).
fn looks_around(map: &InputMap) -> bool {
    binds(map, |b| matches!(b, Binding::MouseAxis { .. }))
}

fn binds(map: &InputMap, wanted: impl Fn(&Binding) -> bool) -> bool {
    map.contexts()
        .map(|(name, _)| Some(name))
        .chain([None])
        .any(|context| {
            map.actions()
                .any(|a| map.bindings_in(context, a).iter().any(&wanted))
        })
}

/// Place des boutons d'une manette sur l'écran, sous le pouce droit.
const BUTTON_PLACES: [(Button, [f32; 2]); 12] = [
    (Button::South, [0.86, 0.84]),
    (Button::East, [0.945, 0.68]),
    (Button::West, [0.765, 0.72]),
    (Button::North, [0.85, 0.52]),
    (Button::RightTrigger2, [0.945, 0.40]),
    (Button::RightTrigger, [0.945, 0.40]),
    (Button::LeftTrigger2, [0.055, 0.22]),
    (Button::LeftTrigger, [0.055, 0.22]),
    (Button::Start, [0.94, 0.12]),
    (Button::Select, [0.83, 0.12]),
    (Button::DPadUp, [0.72, 0.12]),
    (Button::DPadDown, [0.61, 0.12]),
];

impl TouchControl {
    fn binding_texts(&self) -> impl Iterator<Item = &str> {
        let (sides, button) = match self {
            Self::Stick {
                left,
                right,
                up,
                down,
                ..
            } => ([left, right, up, down].map(Option::as_deref), None),
            Self::Button { binding, .. } => ([None; 4], Some(binding.as_str())),
            Self::Look { tap, .. } => ([None; 4], tap.as_deref()),
        };
        sides.into_iter().flatten().chain(button)
    }

    /// `true` si la commande tient dans l'écran.
    fn on_screen(&self) -> bool {
        let inside = |v: &f32| (0.0..=1.0).contains(v);
        match self {
            Self::Look { degrees, .. } if !(1.0..=2000.0).contains(degrees) => false,
            Self::Stick { zone, .. } | Self::Look { zone, .. } => {
                zone.iter().all(inside) && zone[0] < zone[2] && zone[1] < zone[3]
            }
            Self::Button { at, size, .. } => at.iter().all(inside) && *size > 0.0 && *size <= 1.0,
        }
    }

    /// La commande telle que le joueur la veut : taille, côté, place.
    fn adjusted(&self, settings: &TouchSettings) -> Self {
        let mut control = self.clone();
        match &mut control {
            Self::Stick { zone, .. } | Self::Look { zone, .. } => {
                if settings.left_handed {
                    *zone = [1.0 - zone[2], zone[1], 1.0 - zone[0], zone[3]];
                }
            }
            Self::Button {
                at, size, binding, ..
            } => {
                *size *= settings.scale;
                if let Some(place) = settings.places.get(binding.as_str()) {
                    *at = *place;
                } else if settings.left_handed {
                    at[0] = 1.0 - at[0];
                }
            }
        }
        control
    }

    /// Distance du doigt au bouton (0 au centre, 1 au bord), ou présence dans la zone.
    fn grabs(&self, at: [f32; 2], aspect: f32) -> bool {
        match self {
            Self::Stick { zone, .. } | Self::Look { zone, .. } => {
                (zone[0]..=zone[2]).contains(&at[0]) && (zone[1]..=zone[3]).contains(&at[1])
            }
            Self::Button {
                at: center, size, ..
            } => {
                let (dx, dy) = ((at[0] - center[0]) * aspect, at[1] - center[1]);
                dx.hypot(dy) <= size * 0.5 * BUTTON_MARGIN
            }
        }
    }
}

/// Entrée produite par les commandes tactiles.
#[derive(Debug, Clone, PartialEq)]
pub enum TouchOutput {
    /// Touche ou bouton enfoncé (`true`) ou relâché.
    Press(PhysicalInput, bool),
    /// Axe de manette (-1 à 1).
    Axis(Axis, f32),
    /// Rotation de la vue en degrés : droite, haut.
    Aim(f32, f32),
    /// Geste, et son ampleur.
    Gesture(Gesture, f32),
}

impl TouchOutput {
    /// Transmet l'entrée aux actions d'un joueur.
    pub fn apply(&self, state: &mut InputState) {
        match self {
            Self::Press(input, true) => state.press(input.clone()),
            Self::Press(input, false) => state.release(input),
            Self::Axis(axis, value) => state.set_axis(*axis, *value),
            Self::Aim(right, up) => state.aim(*right, *up),
            Self::Gesture(gesture, amount) => state.gesture(*gesture, *amount),
        }
        state.used_touch();
    }

    /// Nom de la touche pour `input.key_down` des scripts (`KeyW` → `w`, `ArrowUp` → `arrowup`).
    #[must_use]
    pub fn key(&self) -> Option<(String, bool)> {
        let Self::Press(PhysicalInput::Key(code), pressed) = self else {
            return None;
        };
        let name = code
            .strip_prefix("Key")
            .or_else(|| code.strip_prefix("Digit"))
            .unwrap_or(code);
        Some((name.to_lowercase(), *pressed))
    }
}

#[derive(Debug, Clone, Copy)]
struct Finger {
    id: u64,
    control: usize,
    origin: [f32; 2],
    at: [f32; 2],
    since: f32,
    /// Le doigt s'est écarté de son point de départ : ce n'est plus un toucher bref.
    strayed: bool,
}

/// État d'une commande, pour la dessiner.
#[derive(Debug, Clone, PartialEq)]
pub enum TouchShape {
    /// Manche tenu : centre et position du pouce.
    Stick {
        /// Centre.
        center: [f32; 2],
        /// Pouce, limité à la course du manche.
        thumb: [f32; 2],
        /// Rayon, en part de la hauteur.
        radius: f32,
    },
    /// Bouton.
    Button {
        /// Centre.
        at: [f32; 2],
        /// Diamètre, en part de la hauteur.
        size: f32,
        /// Texte.
        label: String,
        /// Tenu.
        held: bool,
    },
}

/// Commandes tactiles en cours d'utilisation : suit chaque doigt.
#[derive(Debug, Clone)]
pub struct TouchControls {
    layout: TouchLayout,
    settings: TouchSettings,
    /// Commandes à leur place, selon les réglages.
    controls: Vec<TouchControl>,
    /// Commandes sans effet dans le contexte en cours : ni dessinées, ni touchées.
    hidden: Vec<bool>,
    /// Ce que l'affichage du jeu couvre : les boutons se posent à côté.
    cover: ScreenCover,
    /// Les boutons sont à replacer.
    crowded: bool,
    /// Le joueur déplace ses boutons.
    editing: bool,
    fingers: Vec<Finger>,
    gestures: Gestures,
    /// Temps écoulé (s).
    now: f32,
    /// Visée pas encore envoyée (degrés, droite et haut).
    aim: [f32; 2],
    /// Touchers brefs : touche enfoncée jusqu'à ce moment.
    taps: Vec<(String, f32)>,
    /// Entrées tenues, pour n'envoyer que les changements.
    held: Vec<PhysicalInput>,
    axes: Vec<(Axis, f32)>,
}

impl TouchControls {
    /// Commandes d'une disposition.
    #[must_use]
    pub fn new(layout: TouchLayout) -> Self {
        let settings = layout.settings.clone();
        let controls: Vec<_> = layout
            .controls
            .iter()
            .map(|c| c.adjusted(&settings))
            .collect();
        Self {
            hidden: vec![false; controls.len()],
            cover: ScreenCover::default(),
            crowded: false,
            layout,
            settings,
            controls,
            editing: false,
            fingers: Vec::new(),
            gestures: Gestures::default(),
            now: 0.0,
            aim: [0.0; 2],
            taps: Vec::new(),
            held: Vec::new(),
            axes: Vec::new(),
        }
    }

    /// Réglages en place.
    #[must_use]
    pub fn settings(&self) -> &TouchSettings {
        &self.settings
    }

    /// Réglages de départ du jeu.
    #[must_use]
    pub fn game_settings(&self) -> &TouchSettings {
        &self.layout.settings
    }

    /// Change les réglages. Les doigts posés lâchent leur commande.
    pub fn set_settings(&mut self, settings: TouchSettings) {
        if settings == self.settings {
            return;
        }
        self.controls = self
            .layout
            .controls
            .iter()
            .map(|c| c.adjusted(&settings))
            .collect();
        self.settings = settings;
        self.crowded = true;
        self.release_all();
    }

    /// Ne garde que les commandes dont une liaison sert en ce moment : un bouton de tir n'a
    /// rien à faire dans un menu.
    pub fn show_only(&mut self, useful: impl Fn(&Binding) -> bool) {
        let look = [true, false].into_iter().any(|horizontal| {
            useful(&Binding::MouseAxis {
                horizontal,
                positive: true,
            })
        });
        self.show_where(|c| {
            c.binding_texts()
                .any(|t| t.parse::<Binding>().is_ok_and(|b| useful(&b)))
                || (look && matches!(c, TouchControl::Look { .. }))
        });
    }

    /// Ne garde que les commandes choisies par `keep`.
    pub fn show_where(&mut self, keep: impl Fn(&TouchControl) -> bool) {
        let hidden = self.controls.iter().map(|c| !keep(c)).collect();
        self.crowded |= self.hidden != hidden;
        self.hidden = hidden;
        let hidden = &self.hidden;
        self.fingers.retain(|f| !hidden[f.control]);
    }

    /// Dit ce que l'affichage du jeu montre (gauche, haut, droite, bas, en parts de l'écran),
    /// `dt` secondes après la dernière fois. Un bouton posé dessus se décale à la place libre la
    /// plus proche ; ceux que le joueur a placés ne bougent pas, ni aucun tant qu'un doigt en
    /// tient un.
    pub fn avoid(&mut self, shown: &[[f32; 4]], aspect: f32, dt: f32) {
        self.crowded |= self.cover.read(shown, aspect, dt);
        let is_button = |c: &TouchControl| matches!(c, TouchControl::Button { .. });
        let pressing = self
            .fingers
            .iter()
            .any(|f| is_button(&self.controls[f.control]));
        if !self.crowded || self.editing || pressing {
            return;
        }
        self.crowded = false;
        let (visible, wanted): (Vec<usize>, Vec<_>) = self
            .layout
            .controls
            .iter()
            .enumerate()
            .filter(|(i, _)| !self.hidden[*i])
            .filter_map(|(i, control)| match control.adjusted(&self.settings) {
                TouchControl::Button {
                    at, size, binding, ..
                } => Some((i, (at, size, !self.settings.places.contains_key(&binding)))),
                _ => None,
            })
            .unzip();
        for (i, place) in visible.into_iter().zip(self.cover.arrange(&wanted)) {
            if let TouchControl::Button { at, .. } = &mut self.controls[i] {
                *at = place;
            }
        }
    }

    /// Le joueur déplace ses boutons du doigt (`true`), ou joue de nouveau.
    pub fn set_editing(&mut self, editing: bool) {
        if self.editing != editing {
            self.editing = editing;
            self.release_all();
        }
    }

    /// Le joueur déplace ses boutons.
    #[must_use]
    pub fn is_editing(&self) -> bool {
        self.editing
    }

    /// Doigts posés, où qu'ils soient : numéro et place.
    #[must_use]
    pub fn touches(&self) -> Vec<(u64, [f32; 2])> {
        let mut all: Vec<_> = self
            .fingers
            .iter()
            .map(|f| (f.id, f.at))
            .chain(self.gestures.fingers())
            .collect();
        all.sort_by_key(|(id, _)| *id);
        all
    }

    /// Ce que tient un doigt : `stick`, `look` ou le texte du bouton.
    #[must_use]
    pub fn held_by(&self, id: u64) -> Option<&str> {
        let finger = self.fingers.iter().find(|f| f.id == id)?;
        Some(match &self.controls[finger.control] {
            TouchControl::Stick { .. } => "stick",
            TouchControl::Look { .. } => "look",
            TouchControl::Button { label, binding, .. } if label.is_empty() => binding,
            TouchControl::Button { label, .. } => label,
        })
    }

    /// Un doigt tient la zone de visée.
    #[must_use]
    pub fn is_looking(&self) -> bool {
        self.fingers
            .iter()
            .any(|f| matches!(self.controls[f.control], TouchControl::Look { .. }))
    }

    /// Visée du gyroscope pour ce mouvement, en degrés (droite, haut) ; `None` : il ne sert pas.
    #[must_use]
    pub fn gyro_aim(&self, motion: &Motion, dt: f32) -> Option<TouchOutput> {
        let wanted = match self.settings.gyro {
            GyroMode::Off => false,
            GyroMode::On => true,
            GyroMode::Touching => self.is_looking(),
        };
        let looks = self
            .controls
            .iter()
            .zip(&self.hidden)
            .any(|(c, hidden)| matches!(c, TouchControl::Look { .. }) && !hidden);
        if !wanted || !looks || self.editing {
            return None;
        }
        let [right, up] = motion.aim(dt).map(|v| v * self.settings.gyro_sensitivity);
        Some(TouchOutput::Aim(right, self.upward(up)))
    }

    fn upward(&self, up: f32) -> f32 {
        if self.settings.invert_look_y { -up } else { up }
    }

    /// Un doigt se pose en `at` (parts de l'écran). `false` : aucune commande à cet endroit,
    /// le doigt sert de souris.
    pub fn start(&mut self, id: u64, at: [f32; 2], aspect: f32) -> bool {
        // Fin jamais reçue : l'ancien doigt resterait appuyé pour toujours.
        self.cancel(id);
        let free = |i: usize| !self.fingers.iter().any(|f| f.control == i);
        let is_button = |c: &TouchControl| matches!(c, TouchControl::Button { .. });
        let hit = |buttons: bool, wanted: &dyn Fn(usize) -> bool| {
            self.controls
                .iter()
                .enumerate()
                .find(|(i, c)| {
                    is_button(c) == buttons && self.usable(*i) && wanted(*i) && c.grabs(at, aspect)
                })
                .map(|(i, _)| i)
        };
        if self.editing && hit(true, &free).is_none() {
            // Le doigt reste une souris : il peut toucher « Terminé » dans un menu.
            return false;
        }
        let Some(control) = hit(true, &free).or_else(|| hit(false, &free)) else {
            // Un doigt de trop dans une zone déjà tenue ne fait rien, surtout pas un clic.
            if hit(false, &|_| true).is_some() {
                return true;
            }
            self.gestures.start(id, at, self.now);
            return false;
        };
        self.fingers.push(Finger {
            id,
            control,
            origin: at,
            at,
            since: self.now,
            strayed: false,
        });
        true
    }

    /// Un doigt bouge. `true` s'il tient une commande.
    pub fn moved(&mut self, id: u64, at: [f32; 2], aspect: f32) -> bool {
        let Some(finger) = self.fingers.iter_mut().find(|f| f.id == id) else {
            self.gestures.moved(id, at, aspect);
            return false;
        };
        let (x, y) = ((at[0] - finger.at[0]) * aspect, at[1] - finger.at[1]);
        finger.at = at;
        let away = ((at[0] - finger.origin[0]) * aspect).hypot(at[1] - finger.origin[1]);
        finger.strayed |= away > TAP_STILL;
        match &mut self.controls[finger.control] {
            TouchControl::Look { degrees, .. } => {
                let turn = *degrees * self.settings.look_sensitivity;
                self.aim[0] += x * turn;
                self.aim[1] -= y * turn;
            }
            TouchControl::Button {
                at: place, binding, ..
            } if self.editing => {
                *place = at.map(|v| v.clamp(0.0, 1.0));
                self.settings.places.insert(binding.clone(), *place);
            }
            _ => {}
        }
        true
    }

    /// Un doigt se lève. `true` s'il tenait une commande.
    pub fn end(&mut self, id: u64, aspect: f32) -> bool {
        let Some(place) = self.fingers.iter().position(|f| f.id == id) else {
            self.gestures.end(id, self.now, aspect);
            return false;
        };
        let finger = self.fingers.remove(place);
        if let TouchControl::Look { tap: Some(tap), .. } = &self.controls[finger.control]
            && !finger.strayed
            && self.now - finger.since <= TAP_SECS
        {
            self.taps.push((tap.clone(), self.now + TAP_PRESS));
        }
        true
    }

    /// Le système a repris ce doigt (volet des notifications, geste « Retour », paume) : sa
    /// commande est lâchée, sans toucher bref ni geste. `true` s'il tenait une commande.
    pub fn cancel(&mut self, id: u64) -> bool {
        self.gestures.cancel(id);
        let before = self.fingers.len();
        self.fingers.retain(|f| f.id != id);
        self.fingers.len() != before
    }

    /// Relâche tout (jeu mis en arrière-plan).
    pub fn release_all(&mut self) {
        self.fingers.clear();
        self.gestures.clear();
        self.taps.clear();
        self.aim = [0.0; 2];
    }

    /// Changements depuis le dernier appel, il y a `dt` secondes, à appliquer aux actions.
    pub fn outputs(&mut self, aspect: f32, dt: f32) -> Vec<TouchOutput> {
        let now = self.now;
        self.taps.retain(|(_, until)| *until > now);
        self.now += dt.max(0.0);
        let mut held: Vec<PhysicalInput> = Vec::new();
        let mut axes: Vec<(Axis, f32)> = Vec::new();
        for (tap, _) in &self.taps {
            push(tap, 1.0, &mut held, &mut axes);
        }
        for finger in self.fingers.iter().filter(|_| !self.editing) {
            match &self.controls[finger.control] {
                TouchControl::Look { .. } => {}
                TouchControl::Button { binding, .. } => {
                    push(binding, 1.0, &mut held, &mut axes);
                }
                TouchControl::Stick {
                    left,
                    right,
                    up,
                    down,
                    ..
                } => {
                    let [x, y] = stick_value(finger, aspect, self.stick_radius());
                    for (side, value) in [(left, -x), (right, x), (up, -y), (down, y)] {
                        if let Some(binding) = side
                            && value > 0.0
                        {
                            push(binding, value, &mut held, &mut axes);
                        }
                    }
                }
            }
        }
        let mut out = Vec::new();
        for input in &self.held {
            if !held.contains(input) {
                out.push(TouchOutput::Press(input.clone(), false));
            }
        }
        for input in &held {
            if !self.held.contains(input) {
                out.push(TouchOutput::Press(input.clone(), true));
            }
        }
        for (axis, _) in &self.axes {
            if !axes.iter().any(|(a, _)| a == axis) {
                out.push(TouchOutput::Axis(*axis, 0.0));
            }
        }
        for change in &axes {
            if !self.axes.contains(change) {
                out.push(TouchOutput::Axis(change.0, change.1));
            }
        }
        let [right, up] = std::mem::take(&mut self.aim);
        if right != 0.0 || up != 0.0 {
            out.push(TouchOutput::Aim(right, self.upward(up)));
        }
        out.extend(
            self.gestures
                .take(self.now, aspect)
                .into_iter()
                .map(|(gesture, amount)| TouchOutput::Gesture(gesture, amount)),
        );
        self.held = held;
        self.axes = axes;
        out
    }

    /// La commande sert en ce moment ; toutes se montrent pour être déplacées.
    fn usable(&self, control: usize) -> bool {
        self.editing || !self.hidden[control]
    }

    fn stick_radius(&self) -> f32 {
        STICK_RADIUS * self.settings.scale
    }

    /// Ce qu'il faut dessiner : les boutons, et les manches tenus.
    #[must_use]
    pub fn shapes(&self, aspect: f32) -> Vec<TouchShape> {
        let finger = |i: usize| self.fingers.iter().find(|f| f.control == i);
        let reach = self.stick_radius();
        self.controls
            .iter()
            .enumerate()
            .filter(|(i, _)| self.usable(*i))
            .filter_map(|(i, control)| match control {
                TouchControl::Look { .. } => None,
                TouchControl::Button {
                    at, size, label, ..
                } => Some(TouchShape::Button {
                    at: *at,
                    size: *size,
                    label: label.clone(),
                    held: self.editing || finger(i).is_some(),
                }),
                TouchControl::Stick { .. } => finger(i).map(|f| {
                    let [x, y] = stick_value(f, aspect, reach);
                    TouchShape::Stick {
                        center: f.origin,
                        thumb: [f.origin[0] + x * reach / aspect, f.origin[1] + y * reach],
                        radius: reach,
                    }
                }),
            })
            .collect()
    }
}

/// Position du manche, de -1 à 1 (y vers le bas), dans un cercle.
fn stick_value(finger: &Finger, aspect: f32, radius: f32) -> [f32; 2] {
    let x = (finger.at[0] - finger.origin[0]) * aspect / radius;
    let y = (finger.at[1] - finger.origin[1]) / radius;
    let length = x.hypot(y).max(1.0);
    [x / length, y / length]
}

fn push(binding: &str, value: f32, held: &mut Vec<PhysicalInput>, axes: &mut Vec<(Axis, f32)>) {
    let input = match binding.parse::<Binding>() {
        Ok(Binding::PadAxis { axis, positive }) => {
            axes.push((axis, if positive { value } else { -value }));
            return;
        }
        Ok(Binding::Key(name)) => PhysicalInput::Key(name),
        Ok(Binding::PadButton(button)) => PhysicalInput::PadButton(button),
        Ok(Binding::MouseButton(button)) => PhysicalInput::MouseButton(button),
        // Souris et molette : sans sens pour une commande tenue.
        _ => return,
    };
    if value >= PRESS_THRESHOLD && !held.contains(&input) {
        held.push(input);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    const ASPECT: f32 = 2.0;

    fn game() -> InputMap {
        InputMap::from_toml_str(
            r#"version = 1
[actions]
left = ["Key:KeyA", "PadAxis:LeftStickX-"]
right = ["Key:KeyD", "PadAxis:LeftStickX+"]
up = ["Pad:DPadUp"]
jump = ["Key:Space", "Pad:South"]
"#,
            Path::new("input.toml"),
        )
        .unwrap()
    }

    #[test]
    fn a_pad_game_is_playable_without_a_touch_file() {
        let layout = TouchLayout::from_map(&game()).unwrap();
        assert_eq!(layout.controls.len(), 2, "{layout:#?}");
        let mut touch = TouchControls::new(layout);
        let mut state = InputState::new(game());
        let mut step = |touch: &mut TouchControls| {
            for o in touch.outputs(ASPECT, 0.02) {
                o.apply(&mut state);
            }
            state.update();
            (
                (state.value("right") * 100.0).round() / 100.0,
                state.pressed("up"),
                state.pressed("jump"),
            )
        };
        // Deux pouces à la fois : courir à droite et sauter.
        assert!(touch.start(1, [0.2, 0.7], ASPECT));
        assert!(touch.start(2, [0.86, 0.84], ASPECT));
        assert!(touch.moved(1, [0.2 + STICK_RADIUS / ASPECT, 0.7], ASPECT));
        assert_eq!(step(&mut touch), (1.0, false, true));
        assert!(touch.moved(1, [0.2, 0.7 - STICK_RADIUS], ASPECT));
        assert!(touch.end(2, ASPECT));
        assert_eq!(step(&mut touch), (0.0, true, false));
        assert!(touch.end(1, ASPECT));
        assert_eq!(step(&mut touch), (0.0, false, false));
        // Au milieu de l'écran : pas de commande, le doigt reste une souris.
        assert!(!touch.start(3, [0.5, 0.1], ASPECT));
    }

    /// Le jeu de course : chaque action a un bouton lisible, seul à sa place, et le manche ne
    /// commande que le volant.
    #[test]
    fn a_race_has_readable_buttons_side_by_side() {
        let map = include_str!("../../race/src/input.toml");
        let map = InputMap::from_toml_str(map, Path::new("input.toml")).unwrap();
        let layout = TouchLayout::from_map(&map).unwrap();
        let mut places = Vec::new();
        let mut labels = Vec::new();
        for control in &layout.controls {
            match control {
                TouchControl::Button { at, label, .. } => {
                    assert!(!label.contains('_'), "nom brut : {label}");
                    assert!(!places.contains(at), "{label} sur un autre bouton");
                    assert!(!labels.contains(label), "{label} deux fois");
                    places.push(*at);
                    labels.push(label.clone());
                }
                TouchControl::Stick { zone, up, down, .. } if zone[0] == 0.0 => {
                    assert_eq!((up, down), (&None, &None));
                }
                _ => {}
            }
        }
        for wanted in [
            "Gaz",
            "Freiner",
            "Frein à main",
            "Vue",
            "Replacer",
            "Klaxon",
            "Phares",
        ] {
            assert!(labels.iter().any(|l| l == wanted), "{wanted} : {labels:?}");
        }
        // Le classement en haut à gauche : le klaxon se met à côté, et le doigt l'y trouve.
        let mut touch = TouchControls::new(layout.clone());
        let ranking = [[0.0, 0.0, 0.2, 0.42]];
        touch.avoid(&ranking, ASPECT, 0.0);
        let place = |touch: &TouchControls| {
            touch.shapes(ASPECT).into_iter().find_map(|s| match s {
                TouchShape::Button { at, label, .. } if label == "Klaxon" => Some(at),
                _ => None,
            })
        };
        let moved = place(&touch).unwrap();
        assert!(
            moved[0] - 0.08 / ASPECT >= 0.19 || moved[1] - 0.08 >= 0.4,
            "{moved:?}"
        );
        assert!(touch.start(1, moved, ASPECT));
        assert_eq!(touch.held_by(1), Some("Klaxon"));
        assert!(touch.end(1, ASPECT));
        // Le joueur l'a posé là lui-même : il y reste.
        let mut mine = layout.settings.clone();
        mine.places.insert("Pad:LeftTrigger".to_owned(), [0.1, 0.1]);
        touch.set_settings(mine);
        touch.avoid(&ranking, ASPECT, 1.0);
        assert_eq!(place(&touch), Some([0.1, 0.1]));
    }

    #[test]
    fn a_file_can_drive_plain_keys() {
        let layout = TouchLayout::from_toml_str(
            "version = 1\n[[control]]\nkind = \"stick\"\nzone = [0.0, 0.0, 0.5, 1.0]\n\
             up = \"Key:KeyW\"\ndown = \"Key:KeyS\"\n",
            Path::new(TOUCH_FILE),
        )
        .unwrap();
        let mut touch = TouchControls::new(layout);
        touch.start(7, [0.2, 0.5], ASPECT);
        touch.moved(7, [0.2, 0.4], ASPECT);
        let keys = |o: Vec<TouchOutput>| o.iter().filter_map(TouchOutput::key).collect::<Vec<_>>();
        assert_eq!(keys(touch.outputs(ASPECT, 0.02)), [("w".to_owned(), true)]);
        assert!(
            touch.outputs(ASPECT, 0.02).is_empty(),
            "seuls les changements"
        );
        touch.release_all();
        assert_eq!(keys(touch.outputs(ASPECT, 0.02)), [("w".to_owned(), false)]);
    }

    fn shooter() -> TouchControls {
        let layout = TouchLayout::from_toml_str(
            r#"version = 1
[[control]]
kind = "stick"
zone = [0.0, 0.3, 0.45, 1.0]
up = "Key:KeyW"
[[control]]
kind = "look"
zone = [0.45, 0.0, 1.0, 1.0]
degrees = 100.0
tap = "Mouse:Left"
[[control]]
kind = "button"
at = [0.9, 0.8]
binding = "Key:Space"
"#,
            Path::new(TOUCH_FILE),
        )
        .unwrap();
        TouchControls::new(layout)
    }

    fn aim(out: &[TouchOutput]) -> [f32; 2] {
        out.iter().fold([0.0; 2], |sum, o| match o {
            TouchOutput::Aim(x, y) => [sum[0] + x, sum[1] + y],
            _ => sum,
        })
    }

    #[test]
    fn a_finger_taken_by_the_system_neither_fires_nor_sticks() {
        let mut touch = shooter();
        touch.start(1, [0.6, 0.5], ASPECT);
        assert!(touch.cancel(1));
        assert!(!touch.end(1, ASPECT));
        assert!(touch.outputs(ASPECT, 0.05).is_empty(), "un tir est parti");

        // Fin jamais reçue, puis le même numéro ailleurs : un seul doigt tient quelque chose.
        touch.start(1, [0.6, 0.5], ASPECT);
        touch.start(1, [0.7, 0.4], ASPECT);
        assert_eq!(touch.touches(), [(1, [0.7, 0.4])]);
        touch.end(1, ASPECT);
        assert!(touch.touches().is_empty());

        // Un geste interrompu n'est pas un toucher.
        let mut free = Gestures::default();
        free.start(1, [0.5, 0.5], 0.0);
        free.cancel(1);
        free.end(1, 0.1, ASPECT);
        assert!(free.take(0.1, ASPECT).is_empty());
    }

    #[test]
    fn a_finger_turns_the_view_and_a_tap_fires() {
        let mut touch = shooter();
        assert!(touch.start(1, [0.6, 0.5], ASPECT));
        // Un second doigt dans la même zone ne clique pas au milieu de la visée.
        assert!(touch.start(2, [0.7, 0.5], ASPECT));
        assert!(!touch.end(2, ASPECT));
        touch.moved(1, [0.65, 0.4], ASPECT);
        let [right, up] = aim(&touch.outputs(ASPECT, 0.02));
        assert!((right - 10.0).abs() < 0.01 && (up - 10.0).abs() < 0.01);
        assert_eq!(
            aim(&touch.outputs(ASPECT, 0.02)),
            [0.0; 2],
            "une seule fois"
        );
        touch.end(1, ASPECT);
        assert!(
            touch.outputs(ASPECT, 0.02).is_empty(),
            "viser n'est pas tirer"
        );
        // Toucher bref : le bouton de souris s'enfonce, reste un tick, puis se relâche.
        touch.start(1, [0.6, 0.5], ASPECT);
        touch.outputs(ASPECT, 0.05);
        touch.end(1, ASPECT);
        let left = PhysicalInput::MouseButton(crate::MouseButton::Left);
        assert_eq!(
            touch.outputs(ASPECT, 0.05),
            [TouchOutput::Press(left.clone(), true)]
        );
        assert!(touch.outputs(ASPECT, 0.06).is_empty());
        assert_eq!(
            touch.outputs(ASPECT, 0.05),
            [TouchOutput::Press(left, false)]
        );
    }

    #[test]
    fn the_player_sizes_mirrors_and_moves_the_controls() {
        let mut touch = shooter();
        let button = |t: &TouchControls| match &t.shapes(ASPECT)[0] {
            TouchShape::Button { at, size, .. } => (*at, *size),
            other => panic!("{other:?}"),
        };
        touch.set_settings(TouchSettings {
            scale: 1.5,
            left_handed: true,
            look_sensitivity: 2.0,
            invert_look_y: true,
            ..TouchSettings::default()
        });
        let (at, size) = button(&touch);
        assert!((at[0] - 0.1).abs() < 1e-6 && (size - 0.24).abs() < 1e-6);
        touch.start(1, [0.3, 0.2], ASPECT);
        touch.moved(1, [0.35, 0.1], ASPECT);
        let [right, up] = aim(&touch.outputs(ASPECT, 0.02));
        assert!((right - 20.0).abs() < 0.01 && (up + 20.0).abs() < 0.01);
        // Déplacer un bouton du doigt : rien n'est enfoncé, la place est retenue.
        touch.set_editing(true);
        assert!(touch.start(3, [0.1, 0.8], ASPECT));
        touch.moved(3, [0.2, 0.5], ASPECT);
        assert!(touch.outputs(ASPECT, 0.02).is_empty());
        touch.set_editing(false);
        assert_eq!(touch.settings().places["Key:Space"], [0.2, 0.5]);
        assert_eq!(button(&touch).0, [0.2, 0.5]);
        assert!(
            TouchSettings {
                scale: 9.0,
                ..TouchSettings::default()
            }
            .check()
            .unwrap_err()
            .contains("0.5 à 2")
        );
    }

    #[test]
    fn controls_without_effect_disappear() {
        let mut touch = shooter();
        touch.show_only(|b| b.to_string() == "Key:Space");
        assert_eq!(touch.shapes(ASPECT).len(), 1);
        assert!(!touch.start(1, [0.2, 0.7], ASPECT), "plus de manche");
        touch.show_only(|b| matches!(b, Binding::MouseAxis { .. }));
        assert!(touch.shapes(ASPECT).is_empty());
        assert!(touch.start(2, [0.6, 0.5], ASPECT), "la visée reste");
    }

    #[test]
    fn the_gyroscope_aims_only_when_wanted() {
        let mut touch = shooter();
        let motion = Motion {
            turned: [0.0, -0.1, 0.0],
            up: [0.0, 9.8, 0.0],
        };
        assert_eq!(touch.gyro_aim(&motion, 0.02), None);
        touch.set_settings(TouchSettings {
            gyro: GyroMode::Touching,
            gyro_sensitivity: 2.0,
            ..TouchSettings::default()
        });
        assert_eq!(touch.gyro_aim(&motion, 0.02), None);
        touch.start(1, [0.6, 0.5], ASPECT);
        let Some(TouchOutput::Aim(right, _)) = touch.gyro_aim(&motion, 0.02) else {
            panic!("pas de visée");
        };
        assert!((right - 11.46).abs() < 0.01, "{right}");
    }

    #[test]
    fn swipes_and_mouse_aim_reach_the_actions() {
        let map = InputMap::from_toml_str(
            r#"version = 1
[actions]
look_right = ["MouseAxis:X+"]
look_up = ["MouseAxis:Y+"]
dodge = ["Key:KeyC", "Touch:SwipeLeft"]
zoom = ["Touch:PinchOut"]
"#,
            Path::new("input.toml"),
        )
        .unwrap();
        // Une visée à la souris donne une zone de visée, même sans fichier.
        let layout = TouchLayout::from_map(&map).unwrap();
        assert!(matches!(layout.controls[..], [TouchControl::Look { .. }]));
        let mut touch = TouchControls::new(layout);
        let mut state = InputState::new(map);
        touch.start(1, [0.6, 0.5], ASPECT);
        touch.moved(1, [0.7, 0.5], ASPECT);
        touch.start(2, [0.4, 0.5], ASPECT);
        touch
            .outputs(ASPECT, 0.1)
            .iter()
            .for_each(|o| o.apply(&mut state));
        touch.moved(2, [0.1, 0.5], ASPECT);
        touch.end(2, ASPECT);
        touch
            .outputs(ASPECT, 0.1)
            .iter()
            .for_each(|o| o.apply(&mut state));
        state.advance(0.1);
        assert!((state.motion("look_right") - 28.0).abs() < 0.01);
        assert!(state.motion("look_up").abs() < 1e-6);
        assert!(state.just_pressed("dodge"));
        assert_eq!(state.last_device(), crate::InputDevice::Touch);
        state.advance(0.1);
        assert!(!state.pressed("dodge"));
    }

    #[test]
    fn errors_name_the_file_and_the_problem() {
        for text in [
            "version = 9\n",
            "version = 1\n[[control]]\nkind = \"button\"\nat = [0.5, 0.5]\nbinding = \"Pad:Zut\"\n",
        ] {
            let e = TouchLayout::from_toml_str(text, Path::new(TOUCH_FILE)).unwrap_err();
            assert!(e.to_string().contains(TOUCH_FILE), "{e}");
        }
    }
}
