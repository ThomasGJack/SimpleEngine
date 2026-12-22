//! Côté client VR : transforme chaque image du casque en vues stéréo, en entrée de
//! déplacement et en message de pose pour le serveur, avec les options de confort.

use glam::{Quat, Vec3};
use se_input::InputState;
use se_net::{MoveInput, NetClient};

use crate::comfort::{
    Locomotion, SnapTurn, XrSettings, smooth_move, teleport_target, vignette_amount,
};
use crate::device::apply_to_input;
use crate::pose::{EyeFov, EyeView, eye_view, eye_views};
use crate::rig::{RIG_MESSAGE_KIND, RigMessage, USE_MESSAGE_KIND, UseMessage};
use crate::{Eye, XrFrame, XrPose};

/// Plans de découpe des vues VR (m).
pub const XR_NEAR: f32 = 0.05;
/// Plan lointain (m).
pub const XR_FAR: f32 = 2000.0;

/// Résultat d'une image VR.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct XrUpdate {
    /// Entrée de déplacement à donner à `NetClient::update` (prédiction comprise).
    pub movement: MoveInput,
    /// Message de pose à envoyer au serveur.
    pub rig: RigMessage,
    /// Vues des deux yeux (rendu stéréo).
    pub eyes: [EyeView; 2],
    /// Force de la vignette de confort (0 à 1).
    pub vignette: f32,
    /// Point visé par l'arc de téléportation (à dessiner), s'il y en a un.
    pub teleport_aim: Option<Vec3>,
}

/// État VR du client.
#[derive(Debug, Clone, Default)]
pub struct XrClient {
    /// Réglages (`xr.toml`).
    pub settings: XrSettings,
    /// Rotation de l'espace de jeu (rad), changée par la rotation par crans.
    pub playspace_yaw: f32,
    snap: SnapTurn,
    tick: u32,
    aiming: Option<Vec3>,
    use_seq: u32,
}

impl XrClient {
    /// Client VR avec ces réglages.
    #[must_use]
    pub fn new(settings: XrSettings) -> Self {
        Self {
            settings,
            ..Self::default()
        }
    }

    /// Pose de l'espace de jeu → pose relative à l'avatar (rotation par crans, mode assis).
    fn to_avatar(&self, pose: &XrPose, lift: f32) -> XrPose {
        let space = XrPose {
            position: Vec3::Y * lift,
            orientation: Quat::from_rotation_y(self.playspace_yaw),
        };
        pose.in_space(&space)
    }

    /// Traite une image du casque. `input` reçoit les manettes (actions `se_input`),
    /// `avatar` est la position affichée de son avatar, `ground(x, z)` la hauteur du sol.
    pub fn update(
        &mut self,
        frame: &XrFrame,
        input: Option<&mut InputState>,
        avatar: Vec3,
        ground: &dyn Fn(f32, f32) -> f32,
        dt: f32,
    ) -> XrUpdate {
        if let Some(input) = input {
            apply_to_input(frame, input);
        }
        self.tick = self.tick.wrapping_add(1);
        let [left, right] = frame.controllers;
        let turn = self.snap.update(&self.settings, right.stick.x, dt);
        self.playspace_yaw = crate::wrap(self.playspace_yaw + turn);
        let lift = if self.settings.seated {
            (self.settings.standing_height - frame.head.position.y).max(0.0)
        } else {
            0.0
        };
        let head = self.to_avatar(&frame.head, lift);
        let hands = [
            self.to_avatar(&left.pose, lift),
            self.to_avatar(&right.pose, lift),
        ];
        let head_world = XrPose {
            position: avatar + head.position,
            orientation: head.orientation,
        };
        let mut teleport = None;
        let mut teleport_aim = None;
        let movement = match self.settings.locomotion {
            Locomotion::Smooth => smooth_move(left.stick, head_world.yaw()),
            Locomotion::Teleport => {
                let hand = self.settings.dominant_hand;
                let stick = frame.hand(hand).stick;
                if stick.y > 0.7 {
                    let aim = XrPose {
                        position: avatar + hands[hand.index()].position,
                        orientation: hands[hand.index()].orientation,
                    };
                    self.aiming = teleport_target(&aim, self.settings.teleport_range, ground);
                    teleport_aim = self.aiming;
                } else if stick.y < 0.3 {
                    teleport = self.aiming.take();
                }
                MoveInput::default()
            }
        };
        let speed = if movement == MoveInput::default() {
            0.0
        } else {
            4.0
        };
        let vignette = vignette_amount(&self.settings, speed, turn / dt.max(1e-4));
        let eyes = match frame.eyes {
            Some(eyes) => [Eye::Left, Eye::Right].map(|eye| {
                let tracked = &eyes[usize::from(eye == Eye::Right)];
                let local = self.to_avatar(&tracked.pose, lift);
                let pose = XrPose {
                    position: avatar + local.position,
                    orientation: local.orientation,
                };
                eye_view(eye, pose, tracked.fov, XR_NEAR, XR_FAR)
            }),
            None => {
                let fovs = [EyeFov::typical(Eye::Left), EyeFov::typical(Eye::Right)];
                eye_views(&head_world, self.settings.ipd, fovs, XR_NEAR, XR_FAR)
            }
        };
        XrUpdate {
            movement,
            rig: RigMessage {
                tick: self.tick,
                head,
                hands,
                grip: [left.grip, right.grip],
                teleport,
            },
            eyes,
            vignette,
            teleport_aim,
        }
    }

    /// Envoie la pose au serveur. `false` si non connecté.
    pub fn send(&self, net: &mut NetClient, update: &XrUpdate) -> bool {
        serde_json::to_value(update.rig).is_ok_and(|v| net.send_extension(RIG_MESSAGE_KIND, v))
    }

    /// Bouton « use » d'un joueur (PC ou VR) : prendre ou donner un objet.
    pub fn send_use(&mut self, net: &mut NetClient) -> bool {
        self.use_seq = self.use_seq.wrapping_add(1);
        send_use(net, self.use_seq)
    }
}

/// « use » d'un joueur PC (sans casque) : prendre l'objet tendu ou posé près de lui, ou
/// donner celui qu'il porte à une main VR tendue.
pub fn send_use(net: &mut NetClient, seq: u32) -> bool {
    serde_json::to_value(UseMessage { seq }).is_ok_and(|v| net.send_extension(USE_MESSAGE_KIND, v))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Hand, SimulatedHeadset, XrDevice};
    use glam::Vec2;

    #[test]
    fn teleport_is_sent_on_release_and_snap_turn_rotates_hands() {
        let mut client = XrClient::new(XrSettings::default());
        let mut headset = SimulatedHeadset::standing(1.8);
        headset.hand_mut(Hand::Right).pose.orientation = Quat::from_rotation_x(0.4);
        headset.hand_mut(Hand::Right).stick = Vec2::new(0.0, 1.0);
        let frame = headset.poll().unwrap_or_default();
        let aim = client.update(&frame, None, Vec3::ZERO, &|_, _| 0.0, 0.05);
        assert!(aim.teleport_aim.is_some() && aim.rig.teleport.is_none());
        headset.hand_mut(Hand::Right).stick = Vec2::ZERO;
        let frame = headset.poll().unwrap_or_default();
        let sent = client.update(&frame, None, Vec3::ZERO, &|_, _| 0.0, 0.05);
        let to = sent.rig.teleport.unwrap_or_default();
        assert!(to.z < -2.0, "{to}");
        // Cran à droite : le monde tourne, la main droite (à +0,2 m en X) recule.
        headset.hand_mut(Hand::Right).stick = Vec2::new(1.0, 0.0);
        let frame = headset.poll().unwrap_or_default();
        let turned = client.update(&frame, None, Vec3::ZERO, &|_, _| 0.0, 0.05);
        assert!((client.playspace_yaw + 30f32.to_radians()).abs() < 1e-5);
        assert!(
            turned.rig.hands[1].position.z > -0.2,
            "{:?}",
            turned.rig.hands[1]
        );
        assert!(turned.vignette > 0.0);
        let gap = turned.eyes[1].pose.position - turned.eyes[0].pose.position;
        assert!((gap.length() - client.settings.ipd).abs() < 1e-5);
    }

    #[test]
    fn runtime_eyes_follow_the_avatar_and_the_snap_turn() {
        let mut client = XrClient::new(XrSettings::default());
        client.playspace_yaw = std::f32::consts::FRAC_PI_2;
        let mut headset = SimulatedHeadset::standing(1.8);
        let eye = |x: f32| crate::TrackedEye {
            pose: XrPose::at(Vec3::new(x, 1.7, 0.0), 0.0),
            fov: EyeFov::symmetric(90.0, 80.0),
        };
        headset.frame.eyes = Some([eye(-0.03), eye(0.03)]);
        let frame = headset.poll().unwrap_or_default();
        let avatar = Vec3::new(5.0, 0.0, 2.0);
        let u = client.update(&frame, None, avatar, &|_, _| 0.0, 0.05);
        // Espace de jeu tourné de 90° à gauche : l'œil gauche (−X) passe en +Z.
        let left = u.eyes[0].pose.position;
        assert!(left.distance(Vec3::new(5.0, 1.7, 2.03)) < 1e-4, "{left}");
        assert_eq!(u.eyes[1].fov, EyeFov::symmetric(90.0, 80.0));
    }

    #[test]
    fn seated_mode_lifts_the_head() {
        let settings = XrSettings {
            seated: true,
            ..XrSettings::default()
        };
        let mut client = XrClient::new(settings);
        let mut headset = SimulatedHeadset::standing(1.3);
        let frame = headset.poll().unwrap_or_default();
        let u = client.update(&frame, None, Vec3::ZERO, &|_, _| 0.0, 0.05);
        assert!((u.rig.head.position.y - 1.65).abs() < 1e-4);
    }
}
