//! Casque et manettes : état d'une image, interface d'un casque (`XrDevice`) et casque
//! simulé (tests, serveur sans écran, essais sans matériel).

use glam::{Vec2, Vec3};
use se_input::InputState;
use se_input::gilrs::{Axis, Button};
use serde::{Deserialize, Serialize};

use crate::{EyeFov, XrError, XrPose};

/// Main gauche ou droite.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hand {
    /// Main gauche.
    Left,
    /// Main droite.
    Right,
}

impl Hand {
    /// Les deux mains.
    pub const BOTH: [Self; 2] = [Self::Left, Self::Right];

    /// 0 pour la gauche, 1 pour la droite.
    #[must_use]
    pub fn index(self) -> usize {
        match self {
            Self::Left => 0,
            Self::Right => 1,
        }
    }
}

/// Bouton d'une manette VR (A/B à droite, X/Y à gauche sur la plupart des manettes).
pub const BUTTON_PRIMARY: u8 = 1;
/// Second bouton (B ou Y).
pub const BUTTON_SECONDARY: u8 = 1 << 1;
/// Clic du stick.
pub const BUTTON_STICK: u8 = 1 << 2;
/// Menu.
pub const BUTTON_MENU: u8 = 1 << 3;

/// État d'une manette sur une image.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ControllerState {
    /// Manette suivie (sinon la pose est la dernière connue).
    pub tracked: bool,
    /// Pose de la main (paume) dans l'espace de jeu.
    pub pose: XrPose,
    /// Stick (x à droite, y vers l'avant), −1 à 1.
    pub stick: Vec2,
    /// Gâchette, 0 à 1.
    pub trigger: f32,
    /// Poignée (saisie), 0 à 1.
    pub grip: f32,
    /// Boutons tenus (`BUTTON_*`).
    pub buttons: u8,
}

/// Un œil tel que le runtime du casque le donne.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TrackedEye {
    /// Pose de l'œil dans l'espace de jeu.
    pub pose: XrPose,
    /// Champ de vision réel de l'écran de cet œil.
    pub fov: EyeFov,
}

/// Ce que le casque donne à chaque image, dans l'espace de jeu (origine au sol, au centre
/// de la zone du joueur).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct XrFrame {
    /// Casque suivi.
    pub head_tracked: bool,
    /// Pose du milieu des yeux.
    pub head: XrPose,
    /// Manettes (gauche, droite).
    pub controllers: [ControllerState; 2],
    /// Yeux (gauche, droit) donnés par le runtime. `None` (casque simulé) : calculés depuis
    /// la tête, l'écart des yeux de `xr.toml` et un champ typique.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eyes: Option<[TrackedEye; 2]>,
}

impl XrFrame {
    /// Manette d'une main.
    #[must_use]
    pub fn hand(&self, hand: Hand) -> &ControllerState {
        &self.controllers[hand.index()]
    }
}

/// Un casque : OpenXR (Steam Frame et autres) ou simulé.
pub trait XrDevice: Send {
    /// Nom du casque et de son runtime (montré dans l'éditeur et à l'IA).
    fn name(&self) -> String;

    /// Lit l'image suivante (poses prédites pour l'affichage, manettes).
    ///
    /// # Errors
    /// Casque débranché, session perdue.
    fn poll(&mut self) -> Result<XrFrame, XrError>;

    /// Retour haptique (vibration) d'une main, 0 à 1 pendant `seconds`.
    fn haptic(&mut self, hand: Hand, strength: f32, seconds: f32);
}

/// Casque simulé : poses et manettes réglées par le code (tests, IA, essais sans casque).
#[derive(Debug, Clone, Default)]
pub struct SimulatedHeadset {
    /// Prochaine image renvoyée par `poll`.
    pub frame: XrFrame,
    /// Vibrations demandées (main, force, durée).
    pub haptics: Vec<(Hand, f32, f32)>,
}

impl SimulatedHeadset {
    /// Joueur debout de `height` m, mains devant lui, tout suivi.
    #[must_use]
    pub fn standing(height: f32) -> Self {
        let eyes = height - 0.1;
        let hand = |x: f32| ControllerState {
            tracked: true,
            pose: XrPose::at(Vec3::new(x, eyes - 0.45, -0.3), 0.0),
            ..ControllerState::default()
        };
        Self {
            frame: XrFrame {
                head_tracked: true,
                head: XrPose::at(Vec3::new(0.0, eyes, 0.0), 0.0),
                controllers: [hand(-0.2), hand(0.2)],
                eyes: None,
            },
            haptics: Vec::new(),
        }
    }

    /// Manette d'une main (modifiable).
    pub fn hand_mut(&mut self, hand: Hand) -> &mut ControllerState {
        &mut self.frame.controllers[hand.index()]
    }
}

impl XrDevice for SimulatedHeadset {
    fn name(&self) -> String {
        "casque simulé (SimpleEngine)".into()
    }

    fn poll(&mut self) -> Result<XrFrame, XrError> {
        Ok(self.frame)
    }

    fn haptic(&mut self, hand: Hand, strength: f32, seconds: f32) {
        self.haptics
            .push((hand, strength.clamp(0.0, 1.0), seconds.max(0.0)));
    }
}

/// Seuil au-delà duquel une gâchette ou une poignée compte comme un bouton appuyé.
pub const PRESS_THRESHOLD: f32 = 0.5;

/// Branche les manettes VR sur les actions `se_input` : elles se présentent comme une
/// manette classique, donc chaque action d'`input.toml` liée à la manette marche en VR
/// sans rien changer. Stick gauche → `LeftStick`, stick droit → `RightStick`, A / B →
/// `South` / `East`, X / Y → `West` / `North`, menu → `Start`, gâchettes → `LeftTrigger2`
/// / `RightTrigger2`, poignées → `LeftTrigger` / `RightTrigger`, clics de stick →
/// `LeftThumb` / `RightThumb`.
pub fn apply_to_input(frame: &XrFrame, input: &mut InputState) {
    let [left, right] = frame.controllers;
    input.set_axis(Axis::LeftStickX, left.stick.x);
    input.set_axis(Axis::LeftStickY, left.stick.y);
    input.set_axis(Axis::RightStickX, right.stick.x);
    input.set_axis(Axis::RightStickY, right.stick.y);
    let buttons = [
        (Button::South, right.buttons & BUTTON_PRIMARY != 0),
        (Button::East, right.buttons & BUTTON_SECONDARY != 0),
        (Button::West, left.buttons & BUTTON_PRIMARY != 0),
        (Button::North, left.buttons & BUTTON_SECONDARY != 0),
        (
            Button::Start,
            (left.buttons | right.buttons) & BUTTON_MENU != 0,
        ),
        (Button::LeftThumb, left.buttons & BUTTON_STICK != 0),
        (Button::RightThumb, right.buttons & BUTTON_STICK != 0),
        (Button::LeftTrigger2, left.trigger > PRESS_THRESHOLD),
        (Button::RightTrigger2, right.trigger > PRESS_THRESHOLD),
        (Button::LeftTrigger, left.grip > PRESS_THRESHOLD),
        (Button::RightTrigger, right.grip > PRESS_THRESHOLD),
    ];
    for (button, pressed) in buttons {
        input.handle_pad_button(button, pressed);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use se_input::InputMap;

    #[test]
    fn vr_controllers_drive_existing_actions() {
        let map = InputMap::from_toml_str(
            r#"
version = 1
[actions]
jump = ["Key:Space", "Pad:South"]
use = ["Key:KeyE", "Pad:RightTrigger"]
move_x = ["PadAxis:LeftStickX+"]
"#,
            std::path::Path::new("input.toml"),
        )
        .unwrap();
        let mut input = InputState::new(map);
        let mut headset = SimulatedHeadset::standing(1.8);
        headset.hand_mut(Hand::Right).buttons = BUTTON_PRIMARY;
        headset.hand_mut(Hand::Right).grip = 0.9;
        headset.hand_mut(Hand::Left).stick = Vec2::new(0.8, 0.0);
        let frame = headset.poll().unwrap();
        apply_to_input(&frame, &mut input);
        input.update();
        assert!(input.pressed("jump"));
        assert!(input.pressed("use"));
        assert!(input.value("move_x") > 0.7, "{}", input.value("move_x"));
        headset.hand_mut(Hand::Right).buttons = 0;
        apply_to_input(&headset.poll().unwrap(), &mut input);
        input.update();
        assert!(!input.pressed("jump"));
        headset.haptic(Hand::Left, 2.0, 0.1);
        assert_eq!(headset.haptics, vec![(Hand::Left, 1.0, 0.1)]);
    }
}
