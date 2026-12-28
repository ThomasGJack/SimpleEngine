//! Partie en réseau dans un casque : `client --connect IP:PORT --vr`.
//!
//! Le serveur reste seul juge : le client envoie ses poses 20 fois par seconde et ses
//! entrées de déplacement ; saisies, dons et téléportations reviennent par la réplication.

use std::time::Duration;

use anyhow::Result;
use glam::Vec3;
use se_core::Engine;
use se_ecs::Transform3d;
use se_net::{ClientState, MoveInput};
use se_xr::{
    BUTTON_PRIMARY, BUTTON_SECONDARY, BUTTON_STICK, Hand, Held, HoldSlot, PRESS_THRESHOLD,
    XrClient, XrFrame, XrUpdate,
};

use super::{VrFrame, VrHost};
use crate::net_game::NetSession;

/// Intervalle entre deux envois de poses (le tick du serveur).
const SEND_INTERVAL: Duration = Duration::from_millis(50);

/// Partie en réseau jouée en VR.
pub struct NetVr {
    /// La session (la même qu'à l'écran).
    pub session: NetSession,
    audio: Option<se_audio::AudioEngine>,
    since_send: Duration,
    /// Téléportation demandée, gardée jusqu'au prochain envoi.
    teleport: Option<Vec3>,
    /// Cap du véhicule à l'image précédente (rad) : la cabine tourne, le joueur avec.
    vehicle_yaw: Option<f32>,
}

impl NetVr {
    /// Met `session` dans le casque.
    #[must_use]
    pub fn new(session: NetSession) -> Self {
        Self {
            session,
            audio: None,
            since_send: SEND_INTERVAL,
            teleport: None,
            vehicle_yaw: None,
        }
    }

    /// L'espace de jeu tourne avec le véhicule conduit.
    fn turn_with_vehicle(&mut self, xr: &mut XrClient) {
        let yaw = self
            .session
            .vehicles
            .display_transform(&self.session.net)
            .map(|t| t.rotation.y.to_radians());
        if let (Some(now), Some(before)) = (yaw, self.vehicle_yaw) {
            xr.playspace_yaw = se_xr::wrap(xr.playspace_yaw + se_xr::wrap(now - before));
        }
        self.vehicle_yaw = yaw;
    }

    /// Objets que ce joueur tient dans ses mains : dessinés dans la main de cette image,
    /// sans attendre l'aller-retour du serveur.
    fn carry_held_objects(&mut self, avatar: Vec3, update: &XrUpdate) {
        let Some(me) = self.session.net.player() else {
            return;
        };
        let world = &mut self.session.engine.world;
        let mut held = world.query::<(&Held, &mut Transform3d)>();
        for (held, mut transform) in held.iter_mut(world) {
            if let (true, HoldSlot::Hand(hand)) = (held.holder == me, held.slot) {
                transform.translation = avatar + update.rig.hands[hand.index()].position;
            }
        }
    }
}

/// Entrée de conduite : stick gauche brut (avant = gaz), sans tenir compte du regard.
fn drive(frame: &XrFrame) -> MoveInput {
    let stick = frame.hand(Hand::Left).stick;
    let axis = |v: f32| i8::from(v > 0.4) - i8::from(v < -0.4);
    MoveInput::new(axis(stick.x), axis(stick.y))
}

/// Boutons du gameplay : A saute (ou frein à main), X monte et descend d'un véhicule, clic
/// du stick gauche court, Y et B pour le palonnier d'un avion, clic du stick droit
/// pour ses volets ou un parachute.
fn buttons(frame: &XrFrame) -> u8 {
    use se_vehicle::controls as c;
    let [left, right] = [frame.hand(Hand::Left), frame.hand(Hand::Right)];
    [
        (right.buttons & BUTTON_PRIMARY != 0, c::BUTTON_JUMP),
        (left.buttons & BUTTON_PRIMARY != 0, c::BUTTON_USE),
        (left.buttons & BUTTON_STICK != 0, c::BUTTON_SPRINT),
        (left.buttons & BUTTON_SECONDARY != 0, c::BUTTON_YAW_LEFT),
        (right.buttons & BUTTON_SECONDARY != 0, c::BUTTON_YAW_RIGHT),
        (right.buttons & BUTTON_STICK != 0, c::BUTTON_CONFIG),
        (left.trigger > PRESS_THRESHOLD, c::BUTTON_SLOW),
    ]
    .into_iter()
    .filter_map(|(held, bit)| held.then_some(bit))
    .fold(0, |all, bit| all | bit)
}

impl VrHost for NetVr {
    fn frame(&mut self, xr: &mut XrClient, image: &XrFrame, dt: Duration) -> Result<VrFrame> {
        self.turn_with_vehicle(xr);
        let avatar = self.session.player_position_3d().unwrap_or_default();
        let ground = se_vehicle::WorldGround::new(&self.session.engine.world, None);
        let mut update = xr.update(
            image,
            None,
            avatar,
            &|x, z| se_vehicle::Ground::height_from(&ground, x, z, avatar.y),
            dt.as_secs_f32(),
        );
        let driving = self.vehicle_yaw.is_some();
        if driving {
            update.movement = drive(image);
            update.teleport_aim = None;
            update.rig.teleport = None;
        }
        // Au volant, la gâchette droite klaxonne.
        let horn = driving && image.hand(Hand::Right).trigger > PRESS_THRESHOLD;
        let movement = update.movement.with_buttons(buttons(image)).with_horn(horn);
        self.session.advance(dt, movement);
        self.session.play_audio(&mut self.audio, dt);
        // Une téléportation ne dure qu'une image : elle attend le prochain envoi.
        self.teleport = update.rig.teleport.or(self.teleport);
        self.since_send += dt;
        if self.since_send >= SEND_INTERVAL {
            let mut message = update;
            message.rig.teleport = self.teleport;
            if xr.send(&mut self.session.net, &message) {
                self.teleport = None;
                self.since_send = Duration::ZERO;
            }
        }
        self.carry_held_objects(avatar, &update);
        let entity = self
            .session
            .net
            .player()
            .and_then(|id| self.session.net.mirror_entity(id));
        Ok(VrFrame {
            update,
            avatar,
            entity,
        })
    }

    fn engine(&mut self) -> &mut Engine {
        &mut self.session.engine
    }

    fn holding(&mut self) -> [bool; 2] {
        let Some(me) = self.session.net.player() else {
            return [false; 2];
        };
        let world = &mut self.session.engine.world;
        let mut out = [false; 2];
        for held in world.query::<&Held>().iter(world) {
            if let (true, HoldSlot::Hand(hand)) = (held.holder == me, held.slot) {
                out[hand.index()] = true;
            }
        }
        out
    }

    fn finished(&self) -> bool {
        self.session.finished() || matches!(self.session.net.state(), ClientState::Rejected(_))
    }
}
