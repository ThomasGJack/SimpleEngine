//! Essai chiffré des actions instantanées : un joueur témoin se connecte au serveur avec une
//! latence simulée, ouvre une porte et tire, et mesure ce qu'il voit image par image.
//!
//! Il tourne sur son propre fil, comme un joueur sur sa machine : le serveur ne l'attend
//! jamais. C'est l'hôte (`server`) qui pose la porte et la cible d'essai, puis les retire.

use std::net::SocketAddr;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use glam::Vec3;
use se_combat::BodyAt;
use se_ecs::world::World;
use se_ecs::{ComponentRegistry, PointLight, Transform3d};
use se_net::{BodyPart, ClientOptions, ClientState, LagSettings, MoveInput, NetClient};
use serde::Serialize;

use crate::client::{ActionClient, ShotState};
use crate::components::register_action_components;
use crate::protocol::Action;

/// Durée d'une image du joueur témoin.
const FRAME: Duration = Duration::from_millis(16);
/// Au-delà, l'essai est abandonné.
const TIMEOUT: Duration = Duration::from_secs(20);
/// Images sans effet visible après lesquelles un geste est jugé sans réaction.
const MAX_FRAMES: u32 = 60;

/// Réglages de l'essai.
#[derive(Debug, Clone)]
pub struct ProbeSettings {
    /// Adresse du serveur.
    pub server: SocketAddr,
    /// Nom du joueur témoin.
    pub name: String,
    /// Latence aller-retour simulée.
    pub latency: Duration,
    /// Gestes sur la porte.
    pub doors: u32,
    /// Tirs.
    pub shots: u32,
    /// Jeton de connexion d'un serveur sécurisé.
    pub connect_token: Option<Vec<u8>>,
}

/// Identifiants réseau de la porte et de la cible posées par le serveur.
#[derive(Debug, Clone, Copy)]
pub struct ProbeTargets {
    /// Porte à portée de main.
    pub door: u32,
    /// Cible qui bouge.
    pub dummy: u32,
}

/// Un geste mesuré.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProbeGesture {
    /// « open », « close » ou « shoot ».
    pub action: &'static str,
    /// Images entre le geste et son effet à l'écran (1 : dès l'image suivante).
    pub frames: u32,
    /// Même délai (ms).
    pub shown_ms: f32,
    /// Délai de la réponse du serveur (ms).
    pub confirmed_ms: Option<f32>,
    /// Le serveur a accepté (porte), ou touché la même partie du corps que vue (tir).
    pub agreed: bool,
    /// Partie du corps vue touchée par le joueur.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seen: Option<BodyPart>,
    /// Partie du corps touchée selon le serveur.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub judged: Option<BodyPart>,
    /// Raison du refus.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Résultat de l'essai.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ProbeReport {
    /// Latence aller-retour simulée (ms).
    pub latency_ms: f32,
    /// Latence aller-retour mesurée (ms), traitement compris.
    pub measured_rtt_ms: f32,
    /// Plus longue image du joueur témoin (ms), une fois l'essai commencé. Bien plus qu'une image :
    /// l'ordinateur s'est figé, et l'essai est à refaire.
    pub longest_frame_ms: f32,
    /// Gestes, dans l'ordre.
    pub gestures: Vec<ProbeGesture>,
}

impl ProbeReport {
    /// Plus long délai, en images, entre un geste et son effet à l'écran.
    #[must_use]
    pub fn worst_frames(&self) -> u32 {
        self.gestures.iter().map(|g| g.frames).max().unwrap_or(0)
    }

    /// Gestes sur lesquels le joueur et le serveur sont d'accord.
    #[must_use]
    pub fn agreed(&self) -> usize {
        self.gestures.iter().filter(|g| g.agreed).count()
    }

    /// Critère de la phase 141 : tout se voit dès l'image suivante, et le serveur confirme.
    #[must_use]
    pub fn passed(&self) -> bool {
        !self.gestures.is_empty()
            && self.worst_frames() == 1
            && self.agreed() == self.gestures.len()
    }
}

/// Ce que le joueur témoin annonce.
#[derive(Debug)]
pub enum ProbeEvent {
    /// En jeu, avec cet avatar : le serveur peut poser la porte et la cible.
    Joined(u32),
    /// Fini.
    Done(Result<ProbeReport, String>),
}

/// Joueur témoin en cours d'essai.
#[derive(Debug)]
pub struct Probe {
    events: Receiver<ProbeEvent>,
    targets: Sender<ProbeTargets>,
}

impl Probe {
    /// Connecte le joueur témoin, sur son propre fil.
    ///
    /// # Errors
    /// Fil d'exécution impossible à créer.
    pub fn start(settings: ProbeSettings) -> std::io::Result<Self> {
        let (event_tx, events) = channel();
        let (targets, target_rx) = channel();
        std::thread::Builder::new()
            .name("essai-actions".to_owned())
            .spawn(move || {
                let result = run(&settings, &event_tx, &target_rx);
                // Personne n'écoute plus : le serveur s'est arrêté.
                let _ = event_tx.send(ProbeEvent::Done(result));
            })?;
        Ok(Self { events, targets })
    }

    /// Prochaine annonce, sans attendre.
    pub fn poll(&self) -> Option<ProbeEvent> {
        match self.events.try_recv() {
            Ok(event) => Some(event),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(ProbeEvent::Done(Err(
                "le joueur témoin s'est arrêté sans résultat".to_owned(),
            ))),
        }
    }

    /// Donne au joueur témoin la porte et la cible posées pour lui.
    pub fn send_targets(&self, targets: ProbeTargets) {
        // Fil déjà fini : `poll` rendra son résultat.
        let _ = self.targets.send(targets);
    }
}

/// Machine du joueur témoin : réseau, monde affiché, gestes.
struct Player {
    net: NetClient,
    world: World,
    registry: ComponentRegistry,
    actions: ActionClient,
    last: Instant,
    longest: Duration,
    end: Instant,
}

impl Player {
    /// Une image, à cadence fixe.
    fn frame(&mut self) -> Result<(), String> {
        let next = self.last + FRAME;
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
        let now = Instant::now();
        let dt = now - self.last;
        self.last = now;
        self.longest = self.longest.max(dt);
        self.net.update(dt, MoveInput::default());
        self.net.sync_world(&mut self.world, &self.registry);
        self.actions
            .apply(&mut self.net, &mut self.world, dt.as_secs_f32());
        if let ClientState::Rejected(m) | ClientState::Disconnected(m) = self.net.state() {
            return Err(format!("le serveur a refusé le joueur témoin : {m}"));
        }
        if now > self.end {
            return Err(format!(
                "essai abandonné après {} s : le serveur ne répond pas assez vite",
                TIMEOUT.as_secs()
            ));
        }
        Ok(())
    }

    /// Tourne pendant `duration`.
    fn wait(&mut self, duration: Duration) -> Result<(), String> {
        let end = Instant::now() + duration;
        while Instant::now() < end {
            self.frame()?;
        }
        Ok(())
    }

    fn position(&self, id: u32) -> Option<Transform3d> {
        let entity = self.net.mirror_entity(id)?;
        self.world.get::<Transform3d>(entity).copied()
    }

    /// Ouvre ou ferme la porte.
    fn door(&mut self, id: u32, open: bool) -> Result<ProbeGesture, String> {
        let before = self.position(id).ok_or("la porte d'essai a disparu")?;
        let begin = Instant::now();
        let count = self.actions.outcomes().count();
        let action = Action::Door { target: id, open };
        self.actions.perform(&mut self.net, &mut self.world, action);
        let mut frames = 0;
        let mut shown_ms = 0.0;
        let mut seen = false;
        while !seen && frames < MAX_FRAMES {
            self.frame()?;
            frames += 1;
            shown_ms = begin.elapsed().as_secs_f32() * 1000.0;
            seen = self.position(id).is_some_and(|now| {
                now.translation.distance(before.translation) > 1e-3
                    || now.rotation.distance(before.rotation) > 1e-2
            });
        }
        while self.actions.outcomes().count() == count {
            self.frame()?;
        }
        let outcome = self.actions.outcomes().next_back().cloned();
        // Le battant va jusqu'au bout avant le geste suivant.
        self.wait(Duration::from_millis(900))?;
        let reason = outcome.as_ref().and_then(|o| o.reason.clone());
        Ok(ProbeGesture {
            action: if open { "open" } else { "close" },
            frames,
            shown_ms,
            confirmed_ms: outcome.as_ref().map(|o| o.after * 1000.0),
            agreed: reason.is_none(),
            seen: None,
            judged: None,
            reason,
        })
    }

    /// Tire sur la partie `part` de la cible, là où elle est affichée.
    fn shoot(&mut self, id: u32, part: BodyPart) -> Result<ProbeGesture, String> {
        // L'arme est prête, avec de quoi ne pas tirer deux fois dans la même image.
        let cooldown = self
            .actions
            .weapon(&self.net, &self.world)
            .map_or(0.0, |w| w.cooldown_ticks as f32 * self.net.step_seconds());
        self.wait(Duration::from_secs_f32(cooldown) + FRAME * 3)?;
        let entity = self
            .net
            .mirror_entity(id)
            .ok_or("la cible d'essai a disparu")?;
        let shown = self.position(id).ok_or("la cible d'essai a disparu")?;
        let at = BodyAt {
            position: shown.translation,
            yaw: shown.rotation.y,
            clip: None,
            back: 0.0,
        };
        let aim = se_combat::body_zones(&self.world, entity, &at)
            .into_iter()
            .find(|z| z.part == part)
            .map_or(shown.translation + Vec3::Y, |z| (z.a + z.b) * 0.5);
        let flashes = |world: &mut World| world.query::<&PointLight>().iter(world).count();
        let before = flashes(&mut self.world);
        let begin = Instant::now();
        let seq = self.actions.fire(&mut self.net, &mut self.world, aim)?;
        let mut frames = 0;
        let mut shown_ms = 0.0;
        let mut seen = false;
        while !seen && frames < MAX_FRAMES {
            self.frame()?;
            frames += 1;
            shown_ms = begin.elapsed().as_secs_f32() * 1000.0;
            seen = flashes(&mut self.world) > before;
        }
        let shot = loop {
            let shot = self.actions.shots().find(|s| s.seq == seq).cloned();
            match shot {
                Some(s) if s.event.is_none() && s.age < 2.0 => self.frame()?,
                Some(s) => break s,
                None => return Err(format!("tir {seq} oublié par le joueur témoin")),
            }
        };
        let judged = shot.event.as_ref().and_then(|e| e.part);
        let target = shot.event.as_ref().and_then(|e| e.target);
        let predicted = shot.predicted;
        Ok(ProbeGesture {
            action: "shoot",
            frames,
            shown_ms,
            confirmed_ms: shot.confirmed_after.map(|s| s * 1000.0),
            agreed: shot.state == ShotState::Hit
                && predicted.map(|p| p.0) == target
                && predicted.map(|p| p.1) == judged,
            seen: predicted.map(|p| p.1),
            judged,
            reason: match shot.state {
                ShotState::Hit => None,
                ShotState::Missed(reason) => Some(reason),
                ShotState::Predicted => Some("pas de réponse du serveur".to_owned()),
            },
        })
    }
}

fn run(
    settings: &ProbeSettings,
    events: &Sender<ProbeEvent>,
    targets: &Receiver<ProbeTargets>,
) -> Result<ProbeReport, String> {
    let mut options = ClientOptions::new(settings.server, settings.name.clone());
    options.lag = LagSettings {
        latency: settings.latency / 2,
        ..LagSettings::default()
    };
    options.reconnect_for = Duration::ZERO;
    options.connect_token.clone_from(&settings.connect_token);
    let mut registry = ComponentRegistry::with_base_components();
    register_action_components(&mut registry).map_err(|e| e.to_string())?;
    se_physics::register_physics3d_components(&mut registry).map_err(|e| e.to_string())?;
    let mut p = Player {
        net: NetClient::connect(options).map_err(|e| e.to_string())?,
        world: World::new(),
        registry,
        actions: ActionClient::new(),
        last: Instant::now(),
        longest: Duration::ZERO,
        end: Instant::now() + TIMEOUT,
    };
    let me = loop {
        p.frame()?;
        if let Some(id) = p.net.player()
            && p.net.mirror_entity(id).is_some()
        {
            break id;
        }
    };
    events
        .send(ProbeEvent::Joined(me))
        .map_err(|e| e.to_string())?;
    let targets = loop {
        p.frame()?;
        match targets.try_recv() {
            Ok(t) => break t,
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => return Err("essai annulé par le serveur".into()),
        }
    };
    while p.position(targets.door).is_none()
        || p.position(targets.dummy).is_none()
        || p.actions.weapon(&p.net, &p.world).is_none()
    {
        p.frame()?;
    }
    // Le temps que l'horloge du serveur et l'interpolation se calent.
    p.wait(Duration::from_millis(800))?;
    p.longest = Duration::ZERO;

    let mut report = ProbeReport {
        latency_ms: settings.latency.as_secs_f32() * 1000.0,
        ..ProbeReport::default()
    };
    for i in 0..settings.doors {
        let gesture = p.door(targets.door, i % 2 == 0)?;
        report.gestures.push(gesture);
    }
    for i in 0..settings.shots {
        let part = BodyPart::ALL[i as usize % BodyPart::ALL.len()];
        let gesture = p.shoot(targets.dummy, part)?;
        report.gestures.push(gesture);
    }
    report.measured_rtt_ms = (p.net.rtt() * 1000.0) as f32;
    report.longest_frame_ms = p.longest.as_secs_f32() * 1000.0;
    p.net.disconnect();
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gesture(frames: u32, agreed: bool) -> ProbeGesture {
        ProbeGesture {
            action: "open",
            frames,
            shown_ms: 16.0,
            confirmed_ms: Some(200.0),
            agreed,
            seen: None,
            judged: None,
            reason: None,
        }
    }

    #[test]
    fn one_late_or_refused_gesture_fails_the_probe() {
        let report = |gestures| ProbeReport {
            gestures,
            ..ProbeReport::default()
        };
        assert!(report(vec![gesture(1, true), gesture(1, true)]).passed());
        assert!(!report(vec![gesture(1, true), gesture(2, true)]).passed());
        assert!(!report(vec![gesture(1, true), gesture(1, false)]).passed());
        assert!(!report(Vec::new()).passed(), "rien d'essayé");
    }
}
