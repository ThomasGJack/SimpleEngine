use std::collections::{HashMap, HashSet};

use gilrs::{Axis, Button};
use winit::event::{ElementState, KeyEvent, MouseScrollDelta};
use winit::keyboard::PhysicalKey;

use crate::assist::AssistState;
use crate::{Binding, Gesture, InputMap, MouseButton, OneHandLayout, PhysicalInput};

/// Zone morte des sticks : en dessous, l'axe vaut 0.
pub const DEFAULT_DEADZONE: f32 = 0.25;
/// Au-delà de cette valeur, une action est « enfoncée ».
pub(crate) const PRESS_THRESHOLD: f32 = 0.5;
/// Un axe doit dépasser cette valeur pour être choisi comme nouvelle liaison.
const CAPTURE_THRESHOLD: f32 = 0.7;
/// Points de défilement (pavé tactile) qui valent un cran de molette.
const PIXELS_PER_NOTCH: f32 = 40.0;

/// Dernier type de périphérique utilisé (pour afficher les bonnes icônes d'aide).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InputDevice {
    /// Clavier et souris.
    #[default]
    Keyboard,
    /// Manette.
    Gamepad,
    /// Écran tactile.
    Touch,
}

/// Écoute de la prochaine entrée (le joueur choisit une touche).
#[derive(Debug, Clone, PartialEq)]
pub enum Capture {
    /// Entrée choisie.
    Chosen(Binding),
    /// Abandon (touche Échap).
    Cancelled,
}

/// État des entrées physiques et des actions d'un joueur. Alimenter avec les événements, puis
/// appeler [`InputState::advance`] (ou [`InputState::update`]) une fois par image avant de lire
/// les actions.
#[derive(Debug, Clone)]
pub struct InputState {
    map: InputMap,
    /// Disposition pour une seule main, si le joueur l'a choisie.
    one_hand: Option<OneHandLayout>,
    /// Second jeu de commandes de cette disposition en cours.
    second_set: bool,
    assist: AssistState,
    context: Option<String>,
    held: HashSet<PhysicalInput>,
    /// Entrées appuyées puis relâchées avant la mise à jour : elles comptent une fois.
    tapped: HashSet<PhysicalInput>,
    /// Entrées tenues au changement de contexte : muettes jusqu'à ce qu'on les relâche.
    muted: HashSet<PhysicalInput>,
    axes: HashMap<Axis, f32>,
    /// Demi-axes pris par un menu : muets jusqu'au retour du stick au centre.
    taken_axes: HashSet<(Axis, bool)>,
    /// Mouvement de la souris depuis la dernière mise à jour (droite, haut).
    mouse: [f32; 2],
    /// Crans de molette depuis la dernière mise à jour (vers le haut).
    wheel: f32,
    /// Visée déjà en degrés depuis la dernière mise à jour (droite, haut) : doigt, gyroscope.
    aim: [f32; 2],
    /// Gestes depuis la dernière mise à jour.
    gestures: HashMap<Gesture, f32>,
    values: HashMap<String, f32>,
    motions: HashMap<String, f32>,
    pressed: HashSet<String>,
    previous: HashSet<String>,
    deadzone: f32,
    last_device: InputDevice,
    /// Écoute en cours : axes déjà poussés à son début (ignorés).
    listening: Option<HashSet<Axis>>,
    captured: Option<Capture>,
}

impl InputState {
    /// État vide pour une carte d'actions, dans son contexte de départ.
    #[must_use]
    pub fn new(map: InputMap) -> Self {
        Self {
            context: map.start_context().map(str::to_owned),
            deadzone: map.settings().deadzone,
            one_hand: map.one_handed(map.assist().one_hand),
            second_set: false,
            assist: AssistState::default(),
            map,
            held: HashSet::new(),
            tapped: HashSet::new(),
            muted: HashSet::new(),
            axes: HashMap::new(),
            taken_axes: HashSet::new(),
            mouse: [0.0; 2],
            wheel: 0.0,
            aim: [0.0; 2],
            gestures: HashMap::new(),
            values: HashMap::new(),
            motions: HashMap::new(),
            pressed: HashSet::new(),
            previous: HashSet::new(),
            last_device: InputDevice::Keyboard,
            listening: None,
            captured: None,
        }
    }

    /// Carte d'actions choisie par le joueur (avant l'adaptation à une seule main).
    #[must_use]
    pub fn map(&self) -> &InputMap {
        &self.map
    }

    /// Carte réellement jouée : celle du joueur, ou sa disposition pour une seule main.
    /// C'est elle qu'il faut montrer à l'écran.
    #[must_use]
    pub fn active_map(&self) -> &InputMap {
        match &self.one_hand {
            Some(layout) if self.second_set => &layout.second,
            Some(layout) => &layout.first,
            None => &self.map,
        }
    }

    /// Disposition pour une seule main en cours.
    #[must_use]
    pub fn one_hand(&self) -> Option<&OneHandLayout> {
        self.one_hand.as_ref()
    }

    /// Le second jeu de commandes d'une main est actif.
    #[must_use]
    pub fn second_set(&self) -> bool {
        self.second_set
    }

    /// Passe à l'autre jeu de commandes. Une touche tenue dont l'action change se tait
    /// jusqu'à ce qu'on la relâche ; celles des déplacements continuent.
    fn switch_set(&mut self) {
        let Some(layout) = &self.one_hand else {
            return;
        };
        let actions = |map: &InputMap, input: &PhysicalInput| -> Vec<String> {
            let binding = Binding::from(input.clone());
            map.active(self.context.as_deref())
                .filter(|(_, b)| b.contains(&binding))
                .map(|(a, _)| a.clone())
                .collect()
        };
        let changed: Vec<PhysicalInput> = self
            .held
            .iter()
            .filter(|i| actions(&layout.first, i) != actions(&layout.second, i))
            .cloned()
            .collect();
        self.muted.extend(changed);
        self.second_set = !self.second_set;
    }

    /// Remplace la carte (rechargement d'`input.toml`) en gardant l'état physique, et le
    /// contexte s'il existe encore.
    pub fn set_map(&mut self, map: InputMap) {
        self.deadzone = map.settings().deadzone;
        if map != self.map {
            self.one_hand = map.one_handed(map.assist().one_hand);
            self.second_set = false;
            self.assist.clear();
        }
        self.map = map;
        if self
            .context
            .as_deref()
            .is_none_or(|c| self.map.context(c).is_none())
        {
            self.context = self.map.start_context().map(str::to_owned);
        }
    }

    /// Contexte actif.
    #[must_use]
    pub fn context(&self) -> Option<&str> {
        self.context.as_deref()
    }

    /// Change de contexte. Les touches encore tenues restent muettes jusqu'à ce qu'on les
    /// relâche : la touche qui fait monter en voiture n'en fait pas redescendre aussitôt.
    ///
    /// # Errors
    /// Contexte inconnu, avec la liste des contextes.
    pub fn set_context(&mut self, name: &str) -> Result<(), String> {
        if self.context.as_deref() == Some(name) {
            return Ok(());
        }
        if self.map.context(name).is_none() {
            let known: Vec<&str> = self.map.contexts().map(|(n, _)| n).collect();
            return Err(format!(
                "contexte d'entrées « {name} » inconnu ; contextes d'input.toml : {}",
                if known.is_empty() {
                    "aucun".to_owned()
                } else {
                    known.join(", ")
                }
            ));
        }
        self.context = Some(name.to_owned());
        self.muted.extend(self.held.iter().cloned());
        self.tapped.clear();
        self.second_set = false;
        self.assist.clear();
        Ok(())
    }

    /// Entrées qu'un menu ouvert prend pour lui, à donner avant chaque [`Self::advance`]
    /// (vide : aucun menu). Celles qui sont encore tenues à sa fermeture restent muettes
    /// jusqu'à ce qu'on les relâche : valider « Reprendre » ne fait pas sauter le héros.
    pub fn reserve<'a>(&mut self, taken: impl IntoIterator<Item = &'a Binding>) {
        let mut axes = HashSet::new();
        for binding in taken {
            let input = match binding {
                Binding::Key(k) => PhysicalInput::Key(k.clone()),
                Binding::MouseButton(b) => PhysicalInput::MouseButton(*b),
                Binding::PadButton(b) => PhysicalInput::PadButton(*b),
                Binding::PadAxis { axis, positive } => {
                    axes.insert((*axis, *positive));
                    continue;
                }
                Binding::MouseAxis { .. } | Binding::Wheel(_) | Binding::Touch(_) => continue,
            };
            self.tapped.remove(&input);
            if self.held.contains(&input) {
                self.muted.insert(input);
            }
        }
        let still = |(axis, positive): &(Axis, bool)| {
            signed(self.axes.get(axis).copied().unwrap_or(0.0), *positive) > self.deadzone
        };
        self.taken_axes.retain(still);
        self.taken_axes.extend(axes);
    }

    /// Le contexte actif garde la souris dans la fenêtre.
    #[must_use]
    pub fn wants_mouse_capture(&self) -> bool {
        self.context
            .as_deref()
            .and_then(|c| self.map.context(c))
            .is_some_and(|c| c.capture_mouse)
    }

    /// Change la zone morte des sticks (0 à 0,9).
    pub fn set_deadzone(&mut self, deadzone: f32) {
        self.deadzone = deadzone.clamp(0.0, 0.9);
    }

    /// Une entrée physique vient d'être enfoncée.
    pub fn press(&mut self, input: PhysicalInput) {
        self.last_device = device_of(&input);
        if self.listening.is_some() {
            let escape = matches!(&input, PhysicalInput::Key(k) if k == "Escape");
            let binding = Binding::from(input.clone());
            // Une touche sans nom dans `input.toml` ne pourrait pas être relue : ignorée.
            if escape {
                self.finish_capture(Capture::Cancelled);
            } else if binding.to_string().parse::<Binding>().is_ok() {
                self.finish_capture(Capture::Chosen(binding));
            }
            self.muted.insert(input.clone());
            self.held.insert(input);
            return;
        }
        if self.held.insert(input.clone()) && !self.muted.contains(&input) {
            let switches = self
                .one_hand
                .as_ref()
                .is_some_and(|o| o.switch.contains(&Binding::from(input.clone())));
            if switches {
                self.switch_set();
            } else {
                self.tapped.insert(input);
            }
        }
    }

    /// Une entrée physique vient d'être relâchée.
    pub fn release(&mut self, input: &PhysicalInput) {
        self.held.remove(input);
        self.muted.remove(input);
    }

    /// Valeur d'un axe de manette (-1 à 1).
    pub fn set_axis(&mut self, axis: Axis, value: f32) {
        let value = value.clamp(-1.0, 1.0);
        if value.abs() > self.deadzone {
            self.last_device = InputDevice::Gamepad;
        }
        self.axes.insert(axis, value);
        if let Some(ignored) = &mut self.listening {
            if value.abs() < CAPTURE_THRESHOLD {
                if value.abs() <= self.deadzone {
                    ignored.remove(&axis);
                }
            } else if !ignored.contains(&axis) {
                self.finish_capture(Capture::Chosen(Binding::PadAxis {
                    axis,
                    positive: value > 0.0,
                }));
            }
        }
    }

    /// Mouvement de la souris, en unités du système (`right` vers la droite, `down` vers le
    /// bas, comme `winit`).
    pub fn move_mouse(&mut self, right: f32, down: f32) {
        if right.is_finite() && down.is_finite() && self.listening.is_none() {
            self.mouse[0] += right;
            self.mouse[1] -= down;
            if right != 0.0 || down != 0.0 {
                self.last_device = InputDevice::Keyboard;
            }
        }
    }

    /// Molette : `notches` crans vers le haut (négatif : vers le bas).
    pub fn scroll(&mut self, notches: f32) {
        if !notches.is_finite() || notches == 0.0 {
            return;
        }
        self.last_device = InputDevice::Keyboard;
        if self.listening.is_some() {
            self.finish_capture(Capture::Chosen(Binding::Wheel(notches > 0.0)));
        } else {
            self.wheel += notches;
        }
    }

    /// Tourne la vue de `right` degrés vers la droite et `up` vers le haut : comme la souris
    /// (liaisons `MouseAxis`), sans passer par sa sensibilité.
    pub fn aim(&mut self, right: f32, up: f32) {
        if right.is_finite() && up.is_finite() && self.listening.is_none() {
            self.aim[0] += right;
            self.aim[1] += up;
        }
    }

    /// Un geste vient d'être fait ; `amount` : crans d'un pincement, sinon 1.
    pub fn gesture(&mut self, gesture: Gesture, amount: f32) {
        if amount.is_finite() && self.listening.is_none() {
            *self.gestures.entry(gesture).or_default() += amount.max(0.0);
        }
    }

    /// Le joueur se sert de l'écran tactile.
    pub fn used_touch(&mut self) {
        self.last_device = InputDevice::Touch;
    }

    /// Relâche tout (perte de focus de la fenêtre, déconnexion de manette).
    pub fn release_all(&mut self) {
        self.held.clear();
        self.tapped.clear();
        self.muted.clear();
        self.axes.clear();
        self.taken_axes.clear();
        self.assist.clear();
        self.mouse = [0.0; 2];
        self.wheel = 0.0;
        self.aim = [0.0; 2];
        self.gestures.clear();
    }

    /// Relâche la manette seulement (débranchée) : le clavier et la souris restent tenus.
    pub fn release_gamepad(&mut self) {
        let keep = |i: &PhysicalInput| !matches!(i, PhysicalInput::PadButton(_));
        self.held.retain(keep);
        self.tapped.retain(keep);
        self.muted.retain(keep);
        self.axes.clear();
    }

    /// Traite un événement clavier `winit` (les répétitions automatiques sont ignorées).
    pub fn handle_key_event(&mut self, event: &KeyEvent) {
        if event.repeat {
            return;
        }
        let PhysicalKey::Code(code) = event.physical_key else {
            return;
        };
        self.set_held(PhysicalInput::Key(format!("{code:?}")), event.state);
    }

    /// Traite un bouton de souris `winit` (les boutons sans nom sont ignorés).
    pub fn handle_mouse_button(&mut self, button: winit::event::MouseButton, state: ElementState) {
        if let Some(button) = MouseButton::from_winit(button) {
            self.set_held(PhysicalInput::MouseButton(button), state);
        }
    }

    /// Traite la molette `winit`.
    pub fn handle_scroll(&mut self, delta: MouseScrollDelta) {
        self.scroll(match delta {
            MouseScrollDelta::LineDelta(_, y) => y,
            MouseScrollDelta::PixelDelta(p) => p.y as f32 / PIXELS_PER_NOTCH,
        });
    }

    fn set_held(&mut self, input: PhysicalInput, state: ElementState) {
        match state {
            ElementState::Pressed => self.press(input),
            ElementState::Released => self.release(&input),
        }
    }

    /// Traite un bouton de manette.
    pub fn handle_pad_button(&mut self, button: Button, pressed: bool) {
        let input = PhysicalInput::PadButton(button);
        if pressed {
            self.press(input);
        } else {
            self.release(&input);
        }
    }

    /// Attend la prochaine entrée du joueur pour en faire une liaison ; les actions ne la
    /// voient pas. Résultat : [`Self::take_captured`].
    pub fn listen(&mut self) {
        let pushed = self
            .axes
            .iter()
            .filter(|(_, v)| v.abs() > self.deadzone)
            .map(|(a, _)| *a)
            .collect();
        self.listening = Some(pushed);
        self.captured = None;
    }

    /// Une écoute est en cours.
    #[must_use]
    pub fn is_listening(&self) -> bool {
        self.listening.is_some()
    }

    /// Arrête l'écoute sans résultat.
    pub fn stop_listening(&mut self) {
        self.listening = None;
        self.captured = None;
    }

    /// Entrée choisie pendant l'écoute, une seule fois.
    pub fn take_captured(&mut self) -> Option<Capture> {
        self.captured.take()
    }

    fn finish_capture(&mut self, capture: Capture) {
        self.listening = None;
        self.captured = Some(capture);
    }

    /// Recalcule les actions sans durée écoulée : [`Self::motion`] ne compte alors que la
    /// souris. Voir [`Self::advance`].
    pub fn update(&mut self) {
        self.advance(0.0);
    }

    /// Recalcule les actions à partir de l'état physique, `dt` secondes après l'appel
    /// précédent. À appeler une fois par image.
    pub fn advance(&mut self, dt: f32) {
        self.previous = std::mem::take(&mut self.pressed);
        let mut values = std::mem::take(&mut self.values);
        let mut motions = std::mem::take(&mut self.motions);
        let mut pressed = HashSet::new();
        values.clear();
        motions.clear();
        let settings = self.map.settings();
        let assist = self.map.assist_ref().filter(|a| a.filters());
        let mut memory = std::mem::take(&mut self.assist);
        for (action, bindings) in self.active_map().active(self.context.as_deref()) {
            let mut button = 0.0_f32;
            let mut value = 0.0_f32;
            let mut moved = 0.0_f32;
            let mut notches = 0.0_f32;
            for b in bindings {
                match b {
                    Binding::MouseAxis {
                        horizontal,
                        positive,
                    } => {
                        let turn = self.mouse_turn(*horizontal);
                        moved += signed(turn, *positive).max(0.0);
                    }
                    Binding::Wheel(up) => notches += signed(self.wheel, *up).max(0.0),
                    Binding::Touch(g) => {
                        notches += self.gestures.get(g).copied().unwrap_or(0.0);
                    }
                    axis @ Binding::PadAxis { .. } => value = value.max(self.binding_value(axis)),
                    other => button = button.max(self.binding_value(other)),
                }
            }
            value = match assist {
                Some(assist) => memory.apply(assist, action, button > 0.0, value, dt),
                None => value.max(button),
            };
            moved += notches + value * settings.stick_speed * dt.max(0.0);
            if notches > 0.0 {
                value = 1.0;
            }
            if moved > 0.0 {
                *motions.entry(action.clone()).or_default() += moved;
            }
            if value > 0.0 {
                let slot = values.entry(action.clone()).or_default();
                *slot = slot.max(value);
            }
            if value >= PRESS_THRESHOLD {
                pressed.insert(action.clone());
            }
        }
        self.values = values;
        self.motions = motions;
        self.pressed = pressed;
        self.assist = memory;
        self.tapped.clear();
        self.mouse = [0.0; 2];
        self.wheel = 0.0;
        self.aim = [0.0; 2];
        self.gestures.clear();
    }

    /// Degrés tournés par la souris ([`Self::aim`] compris) depuis le dernier [`Self::advance`].
    fn mouse_turn(&self, horizontal: bool) -> f32 {
        let settings = self.map.settings();
        let raw = if horizontal {
            self.mouse[0]
        } else if settings.invert_mouse_y {
            -self.mouse[1]
        } else {
            self.mouse[1]
        };
        raw * settings.mouse_sensitivity + self.aim[usize::from(!horizontal)]
    }

    /// Mouvement de souris que le prochain [`Self::advance`] donnera à `action` (degrés) : pour
    /// montrer un geste sans attendre la logique.
    #[must_use]
    pub fn waiting_motion(&self, action: &str) -> f32 {
        self.active_map()
            .active(self.context.as_deref())
            .filter(|(name, _)| name.as_str() == action)
            .flat_map(|(_, bindings)| bindings)
            .map(|b| match b {
                Binding::MouseAxis {
                    horizontal,
                    positive,
                } => signed(self.mouse_turn(*horizontal), *positive).max(0.0),
                _ => 0.0,
            })
            .sum()
    }

    fn is_down(&self, input: &PhysicalInput) -> bool {
        self.tapped.contains(input) || (self.held.contains(input) && !self.muted.contains(input))
    }

    fn binding_value(&self, binding: &Binding) -> f32 {
        let button = |input: PhysicalInput| if self.is_down(&input) { 1.0 } else { 0.0 };
        match binding {
            Binding::Key(k) => button(PhysicalInput::Key(k.clone())),
            Binding::MouseButton(b) => button(PhysicalInput::MouseButton(*b)),
            Binding::PadButton(b) => button(PhysicalInput::PadButton(*b)),
            Binding::PadAxis { axis, positive } => {
                let raw = self.axes.get(axis).copied().unwrap_or(0.0);
                let signed = signed(raw, *positive);
                if signed <= self.deadzone || self.taken_axes.contains(&(*axis, *positive)) {
                    0.0
                } else {
                    // Remise à l'échelle : la zone morte vaut 0, la butée vaut 1.
                    ((signed - self.deadzone) / (1.0 - self.deadzone)).min(1.0)
                }
            }
            // Mouvements : voir `advance`.
            Binding::MouseAxis { .. } | Binding::Wheel(_) | Binding::Touch(_) => 0.0,
        }
    }

    /// L'action est enfoncée.
    #[must_use]
    pub fn pressed(&self, action: &str) -> bool {
        self.pressed.contains(action)
    }

    /// L'action vient d'être enfoncée (à cette mise à jour).
    #[must_use]
    pub fn just_pressed(&self, action: &str) -> bool {
        self.pressed.contains(action) && !self.previous.contains(action)
    }

    /// L'action vient d'être relâchée.
    #[must_use]
    pub fn just_released(&self, action: &str) -> bool {
        !self.pressed.contains(action) && self.previous.contains(action)
    }

    /// Valeur analogique de l'action (0 à 1).
    #[must_use]
    pub fn value(&self, action: &str) -> f32 {
        self.values.get(action).copied().unwrap_or(0.0)
    }

    /// Mouvement de l'action pendant cette mise à jour, sans plafond : degrés pour la souris
    /// (`mouse_sensitivity`), le stick et les touches (`stick_speed`), crans pour la molette.
    #[must_use]
    pub fn motion(&self, action: &str) -> f32 {
        self.motions.get(action).copied().unwrap_or(0.0)
    }

    /// Axe composé de deux actions : `positive - negative` (-1 à 1).
    #[must_use]
    pub fn axis(&self, negative: &str, positive: &str) -> f32 {
        self.value(positive) - self.value(negative)
    }

    /// Dernier périphérique utilisé.
    #[must_use]
    pub fn last_device(&self) -> InputDevice {
        self.last_device
    }
}

fn signed(value: f32, positive: bool) -> f32 {
    if positive { value } else { -value }
}

fn device_of(input: &PhysicalInput) -> InputDevice {
    match input {
        PhysicalInput::Key(_) | PhysicalInput::MouseButton(_) => InputDevice::Keyboard,
        PhysicalInput::PadButton(_) => InputDevice::Gamepad,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::InputAssist;

    fn state() -> InputState {
        let map = InputMap::new()
            .with(
                "up",
                [
                    Binding::Key("ArrowUp".into()),
                    Binding::PadButton(Button::DPadUp),
                    Binding::PadAxis {
                        axis: Axis::LeftStickY,
                        positive: true,
                    },
                ],
            )
            .with(
                "down",
                [Binding::PadAxis {
                    axis: Axis::LeftStickY,
                    positive: false,
                }],
            );
        InputState::new(map)
    }

    #[test]
    fn a_menu_keeps_its_keys_until_they_are_released() {
        let mut s = state();
        let stick = Binding::PadAxis {
            axis: Axis::LeftStickY,
            positive: true,
        };
        let menu = [Binding::Key("ArrowUp".into()), stick];
        let up = PhysicalInput::Key("ArrowUp".into());
        s.press(up.clone());
        s.update();
        assert!(s.pressed("up"));
        // Le menu s'ouvre : la touche tenue, puis le stick, ne pilotent plus le jeu.
        s.reserve(&menu);
        s.set_axis(Axis::LeftStickY, 1.0);
        s.update();
        assert!(!s.pressed("up"));
        // Le menu se ferme, touche et stick encore tenus : toujours rien.
        s.reserve([]);
        s.update();
        assert!(!s.pressed("up"));
        s.release(&up);
        s.set_axis(Axis::LeftStickY, 0.0);
        s.reserve([]);
        s.set_axis(Axis::LeftStickY, 1.0);
        s.update();
        assert!(s.pressed("up"));
        // Une autre touche que celles du menu reste au jeu.
        s.set_axis(Axis::LeftStickY, 0.0);
        s.reserve(&menu);
        s.press(PhysicalInput::PadButton(Button::DPadUp));
        s.update();
        assert!(s.pressed("up"));
    }

    #[test]
    fn edges_follow_updates() {
        let mut s = state();
        s.press(PhysicalInput::Key("ArrowUp".into()));
        s.update();
        assert!(s.pressed("up") && s.just_pressed("up"));
        s.update();
        assert!(s.pressed("up") && !s.just_pressed("up"));
        s.release(&PhysicalInput::Key("ArrowUp".into()));
        s.update();
        assert!(!s.pressed("up") && s.just_released("up"));
        assert_eq!(s.last_device(), InputDevice::Keyboard);
    }

    #[test]
    fn stick_deadzone_and_axis() {
        let mut s = state();
        s.set_axis(Axis::LeftStickY, 0.2);
        s.update();
        assert_eq!(s.value("up"), 0.0, "zone morte");
        s.set_axis(Axis::LeftStickY, -1.0);
        s.update();
        assert!(s.pressed("down"));
        assert_eq!(s.axis("down", "up"), -1.0);
        assert_eq!(s.last_device(), InputDevice::Gamepad);
        s.release_all();
        s.update();
        assert!(s.just_released("down"));
    }

    #[test]
    fn keyboard_and_pad_share_action() {
        let mut s = state();
        s.handle_pad_button(Button::DPadUp, true);
        s.update();
        assert!(s.just_pressed("up"));
        assert!(!s.pressed("absent"));
    }

    fn car_game() -> InputState {
        let map = InputMap::from_toml_str(
            r#"
version = 2
start = "on_foot"
[actions]
pause = ["Key:Escape"]
[contexts.on_foot]
capture_mouse = true
[contexts.on_foot.actions]
enter = ["Key:KeyE"]
fire = ["Mouse:Left"]
look_left = ["MouseAxis:X-", "PadAxis:RightStickX-"]
look_right = ["MouseAxis:X+", "PadAxis:RightStickX+"]
look_up = ["MouseAxis:Y+"]
next = ["Wheel:Up"]
[contexts.driving.actions]
leave = ["Key:KeyE"]
"#,
            std::path::Path::new("input.toml"),
        )
        .unwrap();
        InputState::new(map)
    }

    #[test]
    fn mouse_turns_and_shoots() {
        let mut s = car_game();
        assert!(s.wants_mouse_capture());
        s.press(PhysicalInput::MouseButton(MouseButton::Left));
        s.move_mouse(30.0, -10.0);
        s.move_mouse(20.0, 0.0);
        assert!((s.waiting_motion("look_right") - 5.0).abs() < 1e-5);
        assert_eq!(s.waiting_motion("look_left"), 0.0);
        s.advance(0.016);
        assert_eq!(s.waiting_motion("look_right"), 0.0);
        assert!(s.just_pressed("fire"));
        assert!((s.motion("look_right") - 5.0).abs() < 1e-5, "50 × 0,1°");
        assert!((s.motion("look_up") - 1.0).abs() < 1e-5);
        assert_eq!(s.motion("look_left"), 0.0);
        // Le mouvement ne dure pas : souris arrêtée, plus rien.
        s.advance(0.016);
        assert_eq!(s.motion("look_right"), 0.0);
        // Le stick à fond tourne à `stick_speed` degrés par seconde.
        s.set_axis(Axis::RightStickX, 1.0);
        s.advance(0.5);
        assert!((s.motion("look_right") - 90.0).abs() < 1e-3);
        s.scroll(2.0);
        s.advance(0.016);
        assert!(s.just_pressed("next") && s.motion("next") >= 2.0);
        s.advance(0.016);
        assert!(s.just_released("next"));
    }

    #[test]
    fn a_click_shorter_than_a_frame_counts_once() {
        let mut s = car_game();
        s.press(PhysicalInput::MouseButton(MouseButton::Left));
        s.release(&PhysicalInput::MouseButton(MouseButton::Left));
        s.update();
        assert!(s.just_pressed("fire"));
        s.update();
        assert!(s.just_released("fire"));
    }

    #[test]
    fn held_key_does_not_leak_into_the_next_context() {
        let mut s = car_game();
        let e = PhysicalInput::Key("KeyE".into());
        s.press(e.clone());
        s.update();
        assert!(s.just_pressed("enter"));
        s.set_context("driving").unwrap();
        s.update();
        assert!(!s.pressed("leave") && !s.pressed("enter"));
        assert!(!s.wants_mouse_capture());
        s.release(&e);
        s.press(e);
        s.update();
        assert!(s.just_pressed("leave"));
        // Les actions communes répondent partout.
        s.press(PhysicalInput::Key("Escape".into()));
        s.update();
        assert!(s.pressed("pause"));
        let err = s.set_context("nage").unwrap_err();
        assert!(err.contains("driving, on_foot"), "{err}");
    }

    #[test]
    fn listening_captures_the_next_input_only() {
        let mut s = car_game();
        s.set_axis(Axis::LeftStickX, 0.9);
        s.listen();
        // Stick déjà poussé : ignoré tant qu'il n'est pas revenu au centre.
        s.set_axis(Axis::LeftStickX, 1.0);
        assert!(s.is_listening());
        s.press(PhysicalInput::MouseButton(MouseButton::Left));
        s.update();
        assert!(!s.pressed("fire"), "l'entrée choisie n'agit pas");
        assert_eq!(
            s.take_captured(),
            Some(Capture::Chosen(Binding::MouseButton(MouseButton::Left)))
        );
        assert_eq!(s.take_captured(), None);
        s.listen();
        s.press(PhysicalInput::Key("MediaPlayPause".into()));
        assert!(s.is_listening(), "touche sans nom : ignorée");
        s.press(PhysicalInput::Key("Escape".into()));
        assert_eq!(s.take_captured(), Some(Capture::Cancelled));
        s.listen();
        s.set_axis(Axis::RightZ, -0.8);
        assert_eq!(
            s.take_captured().map(|c| match c {
                Capture::Chosen(b) => b.to_string(),
                Capture::Cancelled => String::new(),
            }),
            Some("PadAxis:RightZ-".to_owned())
        );
    }

    fn assisted(assist: InputAssist) -> InputState {
        let mut map = InputMap::new()
            .with("aim", [Binding::MouseButton(MouseButton::Right)])
            .with("fire", ["Key:KeyF".parse().unwrap()]);
        map.set_assist(assist).unwrap();
        InputState::new(map)
    }

    fn step(s: &mut InputState, action: &str, frames: usize) -> Vec<bool> {
        (0..frames)
            .map(|_| {
                s.advance(0.05);
                s.pressed(action)
            })
            .collect()
    }

    #[test]
    fn a_toggled_action_holds_itself() {
        let right = PhysicalInput::MouseButton(MouseButton::Right);
        let mut s = assisted(InputAssist {
            toggle: vec!["aim".into()],
            ..InputAssist::default()
        });
        for expected in [true, false, true] {
            s.press(right.clone());
            assert_eq!(step(&mut s, "aim", 2), [expected; 2]);
            s.release(&right);
            assert_eq!(step(&mut s, "aim", 3), [expected; 3]);
        }
        s.release_all();
        assert_eq!(
            step(&mut s, "aim", 1),
            [false],
            "fenêtre quittée : tout relâché"
        );
    }

    #[test]
    fn brushed_and_bouncing_buttons_are_ignored() {
        let f = PhysicalInput::Key("KeyF".into());
        let mut s = assisted(InputAssist {
            hold_delay: 0.12,
            ignore_repeat: 0.3,
            ..InputAssist::default()
        });
        s.press(f.clone());
        assert_eq!(step(&mut s, "fire", 2), [false; 2], "frôlement");
        s.release(&f);
        step(&mut s, "fire", 1);
        s.press(f.clone());
        assert_eq!(step(&mut s, "fire", 5), [false, false, false, true, true]);
        s.release(&f);
        assert_eq!(step(&mut s, "fire", 2), [false; 2]);
        s.press(f.clone());
        assert!(!step(&mut s, "fire", 8).contains(&true), "rebond");
        s.release(&f);
        step(&mut s, "fire", 1);
        s.press(f);
        assert!(step(&mut s, "fire", 4)[3], "un nouvel appui compte");
    }

    #[test]
    fn a_held_button_repeats() {
        let f = PhysicalInput::Key("KeyF".into());
        let mut s = assisted(InputAssist {
            auto_repeat: vec!["fire".into()],
            repeat_rate: 5.0,
            ..InputAssist::default()
        });
        s.press(f);
        let mut shots = 0;
        for _ in 0..20 {
            s.advance(0.05);
            shots += usize::from(s.just_pressed("fire"));
        }
        assert_eq!(shots, 5, "5 par seconde");
    }

    #[test]
    fn one_hand_switches_sets_without_stopping_the_walk() {
        let mut map = InputMap::from_toml_str(
            r#"
version = 2
[actions]
up = ["PadAxis:LeftStickY+"]
down = ["PadAxis:LeftStickY-"]
look_up = ["PadAxis:RightStickY+"]
look_down = ["PadAxis:RightStickY-"]
look_left = ["PadAxis:RightStickX-"]
look_right = ["PadAxis:RightStickX+"]
[contexts.game.actions]
a = ["Pad:South"]
b = ["Pad:East"]
c = ["Pad:West"]
d = ["Pad:North"]
e = ["Pad:RightTrigger"]
"#,
            std::path::Path::new("input.toml"),
        )
        .unwrap();
        map.set_assist(InputAssist {
            one_hand: crate::Hand::Left,
            ..InputAssist::default()
        })
        .unwrap();
        let mut s = InputState::new(map);
        let last = s.one_hand().unwrap().second.bindings("d").to_vec();
        assert_eq!(last.len(), 1, "« d » est dans le second jeu");
        let Binding::PadButton(button) = last[0] else {
            panic!("{last:?}");
        };
        s.set_axis(Axis::LeftStickY, 1.0);
        s.handle_pad_button(button, true);
        s.update();
        assert!(
            s.pressed("up") && !s.pressed("d"),
            "{button:?} {:?}",
            s.pressed
        );
        s.handle_pad_button(button, false);
        s.handle_pad_button(Button::LeftThumb, true);
        s.handle_pad_button(Button::LeftThumb, false);
        s.handle_pad_button(button, true);
        s.update();
        assert!(s.second_set() && s.pressed("up") && s.pressed("d"));
        assert_eq!(s.active_map().bindings("d"), last);
    }
}
