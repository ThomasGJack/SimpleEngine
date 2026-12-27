//! Liaison d'un joueur avec un relais, vue du joueur.

use std::time::Duration;

use crate::arq::Reliable;
use crate::crypto::{Channel, KeyPair, PublicKey};
use crate::wire::{
    COOKIE, COOKIE_BYTES, FromRelay, HELLO, HELLO_BYTES, INVITE_VERSION, SERVICE, ToRelay, WELCOME,
    json, u32_at,
};

/// Répétition du bonjour.
const HELLO_EVERY: Duration = Duration::from_millis(250);
/// Signe de vie. Un hôte muet trois secondes est remplacé : six pertes de suite.
const ALIVE_EVERY: Duration = Duration::from_millis(500);
/// Un relais muet depuis ce délai est rappelé depuis le début.
const SILENCE: Duration = Duration::from_secs(5);

/// Ce qui arrive sur la liaison.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum LinkEvent {
    /// Liaison ouverte (ou rouverte) : le relais attend une demande.
    Ready,
    /// Relais muet.
    Lost,
    /// Le relais parle une autre version.
    Version,
    /// Message du relais.
    Message(FromRelay),
}

#[derive(Debug)]
pub(crate) struct RelayLink {
    relay: PublicKey,
    mine: KeyPair,
    cookie: [u8; COOKIE_BYTES],
    channel: Option<Channel>,
    reliable: Reliable,
    heard: Duration,
    sent: Option<Duration>,
    /// Partie déjà demandée sur cette liaison (relais de la maison).
    pub(crate) asked: bool,
    /// Demande à refaire à cet instant.
    pub(crate) retry: Option<Duration>,
    /// Adresse publique de ce joueur, vue par le relais.
    pub(crate) seen: Option<String>,
}

impl RelayLink {
    pub(crate) fn new(relay: PublicKey) -> Self {
        Self {
            relay,
            mine: KeyPair::random(),
            cookie: [0; COOKIE_BYTES],
            channel: None,
            reliable: Reliable::default(),
            heard: Duration::ZERO,
            sent: None,
            asked: false,
            retry: None,
            seen: None,
        }
    }

    pub(crate) fn relay(&self) -> PublicKey {
        self.relay
    }

    pub(crate) fn is_ready(&self) -> bool {
        self.channel.is_some()
    }

    pub(crate) fn send(&mut self, message: &ToRelay) {
        self.reliable.send(json(message));
    }

    fn hello(&mut self, now: Duration) -> Vec<u8> {
        self.sent = Some(now);
        let mut packet = vec![HELLO, INVITE_VERSION];
        packet.extend_from_slice(&self.mine.public().0);
        packet.extend_from_slice(&self.cookie);
        packet.resize(HELLO_BYTES, 0);
        packet
    }

    fn service(&mut self, frame: &[u8], now: Duration) -> Option<Vec<u8>> {
        let channel = self.channel.as_mut()?;
        self.sent = Some(now);
        let mut packet = vec![SERVICE];
        packet.extend_from_slice(&channel.id().to_le_bytes());
        let header = packet.clone();
        channel.seal(&header, frame, &mut packet);
        Some(packet)
    }

    /// Paquets à envoyer au relais maintenant.
    pub(crate) fn tick(&mut self, now: Duration) -> (Option<Vec<u8>>, Option<LinkEvent>) {
        let mut event = None;
        if self.channel.is_some() && now.saturating_sub(self.heard) >= SILENCE {
            let seen = self.seen.take();
            *self = Self::new(self.relay);
            self.seen = seen;
            event = Some(LinkEvent::Lost);
        }
        let waited = |every| self.sent.is_none_or(|at| now.saturating_sub(at) >= every);
        if self.channel.is_none() {
            let packet = waited(HELLO_EVERY).then(|| self.hello(now));
            return (packet, event);
        }
        let quiet = waited(ALIVE_EVERY);
        let frame = match self.reliable.poll(now) {
            None if quiet => Some(self.reliable.frame(now)),
            frame => frame,
        };
        (frame.and_then(|frame| self.service(&frame, now)), event)
    }

    /// Lit un paquet du relais (hors parties transportées).
    pub(crate) fn receive(
        &mut self,
        packet: &[u8],
        now: Duration,
    ) -> (Option<Vec<u8>>, Vec<LinkEvent>) {
        let echo = |bytes: Option<&[u8]>, mine: &KeyPair| bytes == Some(&mine.public().0[..8]);
        match packet.first() {
            Some(&COOKIE) if self.channel.is_none() && echo(packet.get(2..10), &self.mine) => {
                if packet[1] != INVITE_VERSION {
                    return (None, vec![LinkEvent::Version]);
                }
                let Some(cookie) = packet[10..].first_chunk::<COOKIE_BYTES>() else {
                    return (None, Vec::new());
                };
                if self.cookie == *cookie {
                    return (None, Vec::new());
                }
                self.cookie = *cookie;
                (Some(self.hello(now)), Vec::new())
            }
            Some(&WELCOME) if self.channel.is_none() && echo(packet.get(2..10), &self.mine) => {
                let Some((fresh, sealed)) = packet[10..].split_first_chunk::<32>() else {
                    return (None, Vec::new());
                };
                let fresh = PublicKey(*fresh);
                let Some(channel) = Channel::caller(&self.mine, self.relay, fresh, b"") else {
                    return (None, Vec::new());
                };
                self.seen = crate::relay::seen_address(&self.mine, &fresh, sealed);
                self.channel = Some(channel);
                self.heard = now;
                (None, vec![LinkEvent::Ready])
            }
            Some(&SERVICE) => {
                let Some(channel) = self.channel.as_mut() else {
                    return (None, Vec::new());
                };
                if u32_at(packet, 1) != Some(channel.id()) {
                    return (None, Vec::new());
                }
                let Some(frame) = channel.open(&packet[..5], &packet[5..]) else {
                    return (None, Vec::new());
                };
                self.heard = now;
                let events = self
                    .reliable
                    .receive(&frame)
                    .iter()
                    .filter_map(|m| serde_json::from_slice(m).ok())
                    .map(LinkEvent::Message)
                    .collect();
                let answer = self
                    .reliable
                    .poll(now)
                    .and_then(|frame| self.service(&frame, now));
                (answer, events)
            }
            _ => (None, Vec::new()),
        }
    }
}
