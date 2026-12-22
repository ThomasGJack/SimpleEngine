//! Routage serveur de la voix : chaque trame n'est envoyée qu'aux auditeurs concernés,
//! avec un gain calculé par le serveur (autoritaire).
//!
//! - **Proximité** : auditeurs trouvés par la grille AOI de `se_net` (cellules voisines),
//!   gain selon la distance ([`VoiceConfig::gain_at`]), rien au-delà du rayon.
//! - **Radio** : drapeau [`FLAG_RADIO`] + même fréquence → pleine voix partout.
//! - **Téléphone** : appel 1 à 1, l'autre entend toujours, pleine voix.
//! - **Canal** : drapeau [`FLAG_CHANNEL`] + même canal nommé → pleine voix.
//!
//! Un auditeur reçoit au plus `max_streams_per_listener` voix par tick (les plus fortes) :
//! le débit reste borné au milieu d'une foule qui parle. Ordre déterministe (`BTreeMap`).

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use glam::Vec2;
use se_net::AoiGrid;
use serde::Serialize;

use crate::codec::FRAME_MS;
use crate::config::VoiceConfig;
use crate::frame::{DownFrame, FLAG_CHANNEL, FLAG_RADIO, UpFrame, VoiceMode, gain_to_u8};

/// Trames d'avance qu'un orateur peut envoyer d'un coup (une demi-seconde de voix, arrivée en
/// retard d'une coupure du réseau).
const SPEECH_BURST: f32 = 25.0;
/// Marge sur le débit normal : l'horloge d'un joueur peut aller un peu plus vite.
const SPEECH_MARGIN: f32 = 1.1;

/// État vocal d'un participant.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct VoiceMember {
    /// Fréquence radio réglée (kHz, ex. 101 500 pour 101,5 MHz).
    pub radio: Option<u32>,
    /// Interlocuteur au téléphone.
    pub phone: Option<u32>,
    /// Canal vocal nommé.
    pub channel: Option<String>,
    /// Micro coupé par le serveur (modération).
    pub muted: bool,
}

/// Mesures du routage.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct VoiceStats {
    /// Ticks routés.
    pub ticks: u64,
    /// Orateurs au dernier tick.
    pub speakers: usize,
    /// Trames reçues au dernier tick.
    pub frames_in: usize,
    /// Trames envoyées au dernier tick.
    pub frames_out: usize,
    /// Octets de voix envoyés au dernier tick (tous auditeurs).
    pub bytes_out: usize,
    /// Voix écartées au dernier tick par la limite par auditeur.
    pub capped: usize,
    /// Trames refusées depuis le début : plus de voix qu'un micro n'en produit.
    pub flooded: u64,
    /// Durée du routage au dernier tick (µs).
    pub route_us: f64,
    /// Durée maximale observée (µs).
    pub route_us_max: f64,
    /// Moyenne glissante (µs).
    pub route_us_avg: f64,
    /// Débit voix moyen par auditeur sur la dernière fenêtre (octets/s, auditeurs ayant reçu).
    pub bytes_per_listener_avg: f64,
    /// Débit voix maximal d'un auditeur sur la dernière fenêtre (octets/s).
    pub bytes_per_listener_max: f64,
}

/// Routeur de voix (côté serveur).
#[derive(Debug, Clone)]
pub struct VoiceRouter {
    config: VoiceConfig,
    members: BTreeMap<u32, VoiceMember>,
    /// Trames que chaque orateur peut encore envoyer ; absent : la réserve est pleine.
    allowance: BTreeMap<u32, f32>,
    grid: AoiGrid,
    stats: VoiceStats,
    window: BTreeMap<u32, usize>,
    window_ticks: u32,
    window_len: u32,
}

impl VoiceRouter {
    /// Routeur ; `ticks_per_second` sert à convertir les débits mesurés en octets/s.
    #[must_use]
    pub fn new(config: VoiceConfig, ticks_per_second: u32) -> Self {
        let cell = config.proximity_radius.max(se_net::DEFAULT_CELL_SIZE / 2.0);
        Self {
            config,
            members: BTreeMap::new(),
            allowance: BTreeMap::new(),
            grid: AoiGrid::new(cell),
            stats: VoiceStats::default(),
            window: BTreeMap::new(),
            window_ticks: 0,
            window_len: ticks_per_second.max(1),
        }
    }

    /// Réglages actuels.
    #[must_use]
    pub fn config(&self) -> &VoiceConfig {
        &self.config
    }

    /// Remplace les réglages (outil MCP `set_voice_range`).
    pub fn set_config(&mut self, config: VoiceConfig) {
        self.grid = AoiGrid::new(config.proximity_radius.max(se_net::DEFAULT_CELL_SIZE / 2.0));
        self.config = config;
    }

    /// Mesures.
    #[must_use]
    pub fn stats(&self) -> &VoiceStats {
        &self.stats
    }

    /// État d'un participant (créé au besoin).
    pub fn member_mut(&mut self, id: u32) -> &mut VoiceMember {
        self.members.entry(id).or_default()
    }

    /// État d'un participant.
    #[must_use]
    pub fn member(&self, id: u32) -> Option<&VoiceMember> {
        self.members.get(&id)
    }

    /// Oublie un participant (déconnexion) et raccroche son appel.
    pub fn remove(&mut self, id: u32) {
        self.hang_up(id);
        self.members.remove(&id);
    }

    /// Garde seulement les participants de `alive` (entités encore présentes).
    pub fn retain(&mut self, alive: &BTreeSet<u32>) {
        let gone: Vec<u32> = self
            .members
            .keys()
            .filter(|id| !alive.contains(id))
            .copied()
            .collect();
        for id in gone {
            self.remove(id);
        }
    }

    /// Règle la radio (`None` : éteinte).
    pub fn set_radio(&mut self, id: u32, frequency_khz: Option<u32>) {
        self.member_mut(id).radio = frequency_khz;
    }

    /// Rejoint un canal (`None` : le quitte).
    pub fn set_channel(&mut self, id: u32, channel: Option<String>) {
        self.member_mut(id).channel = channel;
    }

    /// Met en relation `a` et `b` (raccroche leurs appels précédents).
    pub fn call(&mut self, a: u32, b: u32) {
        if a == b {
            return;
        }
        self.hang_up(a);
        self.hang_up(b);
        self.member_mut(a).phone = Some(b);
        self.member_mut(b).phone = Some(a);
    }

    /// Raccroche (les deux côtés). Renvoie l'interlocuteur.
    pub fn hang_up(&mut self, id: u32) -> Option<u32> {
        let other = self.members.get_mut(&id).and_then(|m| m.phone.take())?;
        if let Some(m) = self.members.get_mut(&other)
            && m.phone == Some(id)
        {
            m.phone = None;
        }
        Some(other)
    }

    /// Route les trames d'un tick. `positions` : toutes les entités qui peuvent entendre
    /// (joueurs et bots). Renvoie les trames à envoyer, par auditeur, dans un ordre stable.
    pub fn route(
        &mut self,
        frames: &[(u32, UpFrame)],
        positions: &[(u32, Vec2)],
    ) -> Vec<(u32, DownFrame)> {
        let begin = Instant::now();
        self.grid.clear();
        let mut where_is: BTreeMap<u32, Vec2> = BTreeMap::new();
        for (id, pos) in positions {
            self.grid.insert(*id, *pos);
            where_is.insert(*id, *pos);
        }
        let refill = 1000.0 / FRAME_MS as f32 / self.window_len as f32 * SPEECH_MARGIN;
        self.allowance.retain(|_, left| {
            *left += refill;
            *left < SPEECH_BURST
        });
        let mut by_speaker: BTreeMap<u32, Vec<&UpFrame>> = BTreeMap::new();
        for (speaker, frame) in frames {
            if self.members.get(speaker).is_some_and(|m| m.muted) {
                continue;
            }
            // Chaque trame part vers tous ceux qui entendent : un joueur modifié qui en envoie
            // des milliers saturerait leur connexion.
            let left = self.allowance.entry(*speaker).or_insert(SPEECH_BURST);
            if *left < 1.0 {
                self.stats.flooded += 1;
                continue;
            }
            *left -= 1.0;
            by_speaker.entry(*speaker).or_default().push(frame);
        }
        // Index radio / canal construits une fois par tick.
        let mut radio: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        let mut channels: BTreeMap<&str, Vec<u32>> = BTreeMap::new();
        for (id, m) in &self.members {
            if let Some(f) = m.radio {
                radio.entry(f).or_default().push(*id);
            }
            if let Some(c) = &m.channel {
                channels.entry(c.as_str()).or_default().push(*id);
            }
        }
        let radius = self.config.proximity_radius;
        let reach = (radius / self.grid.cell_size()).ceil() as i32;
        // Candidats par auditeur : (orateur → (gain, mode)), on garde le meilleur mode.
        let mut heard: BTreeMap<u32, BTreeMap<u32, (f32, VoiceMode)>> = BTreeMap::new();
        let mut offer = |listener: u32, speaker: u32, gain: f32, mode: VoiceMode| {
            let slot = heard
                .entry(listener)
                .or_default()
                .entry(speaker)
                .or_insert((0.0, mode));
            if gain > slot.0 {
                *slot = (gain, mode);
            }
        };
        for (speaker, list) in &by_speaker {
            let flags = list.iter().fold(0u8, |acc, f| acc | f.flags);
            let member = self.members.get(speaker);
            if let Some(pos) = where_is.get(speaker) {
                let cell = self.grid.cell_of(*pos);
                for (listener, lpos) in self.grid.around(cell, reach) {
                    if listener == *speaker {
                        continue;
                    }
                    let gain = self.config.gain_at(pos.distance(lpos));
                    if gain >= self.config.min_gain {
                        offer(listener, *speaker, gain, VoiceMode::Proximity);
                    }
                }
            }
            let Some(member) = member else { continue };
            if flags & FLAG_RADIO != 0
                && let Some(freq) = member.radio
            {
                for listener in radio.get(&freq).into_iter().flatten() {
                    if listener != speaker {
                        offer(*listener, *speaker, 1.0, VoiceMode::Radio);
                    }
                }
            }
            if let Some(other) = member.phone {
                offer(other, *speaker, 1.0, VoiceMode::Phone);
            }
            if flags & FLAG_CHANNEL != 0
                && let Some(channel) = &member.channel
            {
                for listener in channels.get(channel.as_str()).into_iter().flatten() {
                    if listener != speaker {
                        offer(*listener, *speaker, 1.0, VoiceMode::Channel);
                    }
                }
            }
        }
        let mut out = Vec::new();
        let mut capped = 0;
        let mut bytes_out = 0;
        let cap = self.config.max_streams_per_listener;
        for (listener, speakers) in heard {
            let mut list: Vec<(u32, f32, VoiceMode)> =
                speakers.into_iter().map(|(s, (g, m))| (s, g, m)).collect();
            // Plus fort d'abord ; à gain égal, plus petit ID (déterministe).
            list.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
            if list.len() > cap {
                capped += list.len() - cap;
                list.truncate(cap);
            }
            let mut listener_bytes = 0;
            for (speaker, gain, mode) in list {
                for frame in by_speaker.get(&speaker).into_iter().flatten() {
                    let down = DownFrame {
                        speaker,
                        seq: frame.seq,
                        mode,
                        gain: gain_to_u8(gain),
                        audio: frame.audio.clone(),
                    };
                    listener_bytes += down.encoded_len() + 1;
                    out.push((listener, down));
                }
            }
            bytes_out += listener_bytes;
            *self.window.entry(listener).or_default() += listener_bytes;
        }
        self.window_ticks += 1;
        if self.window_ticks >= self.window_len {
            let scale = f64::from(self.window_len) / f64::from(self.window_ticks);
            let n = self.window.len().max(1) as f64;
            let total: usize = self.window.values().sum();
            self.stats.bytes_per_listener_avg = total as f64 / n * scale;
            self.stats.bytes_per_listener_max =
                self.window.values().max().copied().unwrap_or(0) as f64 * scale;
            self.window.clear();
            self.window_ticks = 0;
        }
        let us = begin.elapsed().as_secs_f64() * 1e6;
        let s = &mut self.stats;
        s.ticks += 1;
        s.speakers = by_speaker.len();
        s.frames_in = frames.len();
        s.frames_out = out.len();
        s.bytes_out = bytes_out;
        s.capped = capped;
        s.route_us = us;
        s.route_us_max = s.route_us_max.max(us);
        s.route_us_avg = if s.ticks == 1 {
            us
        } else {
            s.route_us_avg * 0.95 + us * 0.05
        };
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synth::BotVoices;

    fn frame(flags: u8) -> UpFrame {
        UpFrame {
            seq: 0,
            flags,
            audio: BotVoices::default().frame(1, 0).unwrap(),
        }
    }

    #[test]
    fn proximity_radio_phone_channel() {
        let mut r = VoiceRouter::new(VoiceConfig::default(), 20);
        let positions = vec![
            (1, Vec2::ZERO),
            (2, Vec2::new(5.0, 0.0)),
            (3, Vec2::new(500.0, 0.0)),
            (4, Vec2::new(-900.0, 0.0)),
            (5, Vec2::new(0.0, 800.0)),
        ];
        r.set_radio(1, Some(101_500));
        r.set_radio(3, Some(101_500));
        r.call(1, 4);
        r.set_channel(1, Some("police".into()));
        r.set_channel(5, Some("police".into()));
        // Sans drapeau : proximité (2) + téléphone (4).
        let out = r.route(&[(1, frame(0))], &positions);
        let got: Vec<(u32, VoiceMode)> = out.iter().map(|(l, f)| (*l, f.mode)).collect();
        assert_eq!(got, vec![(2, VoiceMode::Proximity), (4, VoiceMode::Phone)]);
        assert!(out[0].1.gain < 255 && out[0].1.gain > 0);
        // Radio + canal.
        let out = r.route(&[(1, frame(FLAG_RADIO | FLAG_CHANNEL))], &positions);
        let got: Vec<(u32, VoiceMode, u8)> =
            out.iter().map(|(l, f)| (*l, f.mode, f.gain)).collect();
        assert_eq!(
            got,
            vec![
                (2, VoiceMode::Proximity, got[0].2),
                (3, VoiceMode::Radio, 255),
                (4, VoiceMode::Phone, 255),
                (5, VoiceMode::Channel, 255)
            ]
        );
        assert_eq!(r.hang_up(4), Some(1));
        assert_eq!(r.member(1).unwrap().phone, None);
    }

    #[test]
    fn cap_keeps_the_loudest() {
        let mut r = VoiceRouter::new(VoiceConfig::default(), 20);
        let mut positions = vec![(0, Vec2::ZERO)];
        let mut frames = Vec::new();
        for i in 1..=10u32 {
            positions.push((i, Vec2::new(i as f32, 0.0)));
            frames.push((i, frame(0)));
        }
        let out = r.route(&frames, &positions);
        let to_zero: Vec<u32> = out
            .iter()
            .filter(|(l, _)| *l == 0)
            .map(|(_, f)| f.speaker)
            .collect();
        assert_eq!(to_zero, vec![1, 2, 3, 4]);
        assert!(r.stats().capped > 0);
    }

    #[test]
    fn a_flood_of_frames_stays_at_the_pace_of_a_microphone() {
        let mut r = VoiceRouter::new(VoiceConfig::default(), 20);
        let positions = vec![(1, Vec2::ZERO), (2, Vec2::X), (3, Vec2::Y)];
        let flood: Vec<(u32, UpFrame)> = (0..1000).map(|_| (1, frame(0))).collect();
        let mut heard = 0;
        for _ in 0..200 {
            let out = r.route(&flood, &positions);
            heard += out.iter().filter(|(listener, _)| *listener == 2).count();
        }
        // Dix secondes : 500 trames pour un vrai micro.
        assert!((500..600).contains(&heard), "{heard} trames relayées");
        assert!(r.stats().flooded > 100_000);
        // Un joueur honnête (cinq trames tous les deux ticks) n'en perd aucune.
        let mut heard = 0;
        for tick in 0..400 {
            let count = if tick % 2 == 0 { 5 } else { 0 };
            let voice: Vec<(u32, UpFrame)> = (0..count).map(|_| (3, frame(0))).collect();
            let out = r.route(&voice, &positions);
            heard += out.iter().filter(|(listener, _)| *listener == 2).count();
        }
        assert_eq!(heard, 1000);
    }
}
