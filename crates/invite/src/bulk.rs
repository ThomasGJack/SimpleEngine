//! Gros envois découpés (copie de la partie pour le successeur), sans gêner le jeu : le débit est
//! réglé, et seuls les morceaux perdus repartent.

use std::time::Duration;

use crate::limits::Bucket;

/// Contenu d'un morceau.
const PIECE: usize = 1_000;
/// Morceaux en route, au plus : le nombre de bits d'un accusé.
const WINDOW: usize = 512;
/// Un envoi reçu fait au plus cette taille.
const LARGEST: usize = 64 * 1024 * 1024;
const RESEND: Duration = Duration::from_millis(300);
/// Accusé au moins tous les tant de morceaux.
const ACK_EVERY: usize = 16;
const ACK_WAIT: Duration = Duration::from_millis(20);

/// Envoi en cours.
#[derive(Debug)]
pub(crate) struct Sender {
    number: u32,
    bytes: Vec<u8>,
    /// Premier morceau pas encore reçu.
    base: usize,
    received: Vec<bool>,
    sent: Vec<Option<Duration>>,
    pace: Bucket,
}

impl Sender {
    /// `rate` : octets par seconde.
    pub(crate) fn new(number: u32, bytes: Vec<u8>, rate: f64) -> Self {
        let count = bytes.len().div_ceil(PIECE).max(1);
        Self {
            number,
            bytes,
            base: 0,
            received: vec![false; count],
            sent: vec![None; count],
            pace: Bucket::new((rate / 10.0).max(4_000.0), rate),
        }
    }

    pub(crate) fn is_done(&self) -> bool {
        self.base >= self.received.len()
    }

    /// Morceaux à envoyer maintenant.
    pub(crate) fn poll(&mut self, ping: Duration, now: Duration) -> Vec<Vec<u8>> {
        let late = RESEND.max(ping * 3);
        let count = self.received.len();
        let mut out = Vec::new();
        for index in self.base..count.min(self.base + WINDOW) {
            let waits = self.sent[index].is_some_and(|at| now.saturating_sub(at) < late);
            if self.received[index] || waits {
                continue;
            }
            let from = index * PIECE;
            let piece = &self.bytes[from..self.bytes.len().min(from + PIECE)];
            if !self.pace.take(piece.len() as f64 + 60.0, now) {
                break;
            }
            self.sent[index] = Some(now);
            let mut packet = Vec::with_capacity(piece.len() + 12);
            for n in [self.number, index as u32, count as u32] {
                packet.extend_from_slice(&n.to_le_bytes());
            }
            packet.extend_from_slice(piece);
            out.push(packet);
        }
        out
    }

    /// Lit un accusé.
    pub(crate) fn acked(&mut self, packet: &[u8]) {
        let (Some(number), Some(base)) = (number(packet, 0), number(packet, 4)) else {
            return;
        };
        let base = base as usize;
        if number != self.number || base > self.received.len() {
            return;
        }
        self.received[..base].fill(true);
        for (byte, bits) in packet[8..].iter().enumerate() {
            for bit in (0..8).filter(|bit| bits >> bit & 1 == 1) {
                if let Some(got) = self.received.get_mut(base + byte * 8 + bit) {
                    *got = true;
                }
            }
        }
        while self.received.get(self.base) == Some(&true) {
            self.base += 1;
        }
    }
}

/// Réception en cours.
#[derive(Debug, Default)]
pub(crate) struct Receiver {
    number: Option<u32>,
    pieces: Vec<Option<Vec<u8>>>,
    base: usize,
    done: bool,
    owed: usize,
    since: Option<Duration>,
}

impl Receiver {
    /// Lit un morceau. Rend l'envoi quand il est complet, une seule fois.
    pub(crate) fn take(&mut self, packet: &[u8], now: Duration) -> Option<Vec<u8>> {
        let (given, index) = (number(packet, 0)?, number(packet, 4)? as usize);
        let count = number(packet, 8)? as usize;
        let piece = packet.get(12..)?;
        if count == 0 || index >= count || count * PIECE > LARGEST || piece.len() > PIECE {
            return None;
        }
        if self.number != Some(given) {
            // Un retardataire de l'envoi précédent ne remplace pas celui en cours.
            if self
                .number
                .is_some_and(|n| given.wrapping_sub(n) > u32::MAX / 2)
            {
                return None;
            }
            *self = Self {
                number: Some(given),
                pieces: vec![None; count],
                ..Self::default()
            };
        }
        self.owed += 1;
        self.since.get_or_insert(now);
        if self.done || self.pieces.len() != count {
            return None;
        }
        self.pieces[index].get_or_insert_with(|| piece.to_vec());
        while self.pieces.get(self.base).is_some_and(Option::is_some) {
            self.base += 1;
        }
        if self.base < count {
            return None;
        }
        self.done = true;
        Some(self.pieces.drain(..).flatten().flatten().collect())
    }

    /// Accusé à envoyer, s'il y a lieu.
    pub(crate) fn ack(&mut self, now: Duration) -> Option<Vec<u8>> {
        let number = self.number?;
        let waited = self
            .since
            .is_some_and(|at| now.saturating_sub(at) >= ACK_WAIT);
        if self.owed < ACK_EVERY && !waited && !(self.done && self.owed > 0) {
            return None;
        }
        (self.owed, self.since) = (0, None);
        let mut packet = Vec::with_capacity(8 + WINDOW / 8);
        packet.extend_from_slice(&number.to_le_bytes());
        packet.extend_from_slice(&(self.base as u32).to_le_bytes());
        let ahead = self.pieces.iter().skip(self.base).take(WINDOW);
        let mut bits = vec![0_u8; WINDOW / 8];
        for (n, _) in ahead.enumerate().filter(|(_, piece)| piece.is_some()) {
            bits[n / 8] |= 1 << (n % 8);
        }
        while bits.last() == Some(&0) {
            bits.pop();
        }
        packet.extend_from_slice(&bits);
        Some(packet)
    }
}

fn number(packet: &[u8], at: usize) -> Option<u32> {
    crate::wire::u32_at(packet, at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_big_parcel_arrives_whole_on_a_bad_link() {
        let bytes: Vec<u8> = (0..700_123_u32).map(|n| (n * 7 % 251) as u8).collect();
        let mut sender = Sender::new(5, bytes.clone(), 1_000_000.0);
        let mut receiver = Receiver::default();
        let mut dice = 99_u64;
        let mut lost = move || {
            dice ^= dice << 13;
            dice ^= dice >> 7;
            dice ^= dice << 17;
            dice.is_multiple_of(10)
        };
        let (mut got, mut now) = (Vec::new(), Duration::ZERO);
        while !sender.is_done() {
            now += Duration::from_millis(5);
            assert!(now < Duration::from_secs(20), "envoi bloqué");
            for packet in sender.poll(Duration::from_millis(40), now) {
                if !lost() {
                    got.extend(receiver.take(&packet, now));
                }
            }
            if let Some(ack) = receiver.ack(now)
                && !lost()
            {
                sender.acked(&ack);
            }
        }
        assert_eq!(got, [bytes]);
    }

    #[test]
    fn the_pace_is_kept_and_nonsense_is_ignored() {
        let mut sender = Sender::new(1, vec![0; 100_000], 10_000.0);
        let mut sent = 0;
        for n in 0..1_000 {
            let now = Duration::from_millis(5 * n);
            sent += sender
                .poll(Duration::ZERO, now)
                .iter()
                .map(Vec::len)
                .sum::<usize>();
        }
        assert!((40_000..60_000).contains(&sent), "{sent} octets en 5 s");
        let mut receiver = Receiver::default();
        for bad in [&[][..], &[1; 11], &[255; 12], &[0; 12]] {
            assert_eq!(receiver.take(bad, Duration::ZERO), None);
            sender.acked(bad);
        }
    }

    #[test]
    fn an_empty_parcel_arrives_too() {
        let mut sender = Sender::new(1, Vec::new(), 1_000.0);
        let mut receiver = Receiver::default();
        let packets = sender.poll(Duration::ZERO, Duration::ZERO);
        let got = receiver.take(&packets[0], Duration::ZERO);
        assert_eq!(got, Some(Vec::new()));
        sender.acked(&receiver.ack(Duration::ZERO).unwrap());
        assert!(sender.is_done());
    }
}
