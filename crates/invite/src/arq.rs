//! Petits messages sûrs et dans l'ordre, par-dessus des paquets qui se perdent.
//!
//! Sert aux échanges de service (codes, arrivées, changement d'hôte). Le jeu a son propre canal
//! fiable, qui ne passe pas par ici.

use std::collections::VecDeque;
use std::time::Duration;

/// Attente avant de renvoyer ce qui n'a pas été reçu.
const RESEND: Duration = Duration::from_millis(200);
/// Contenu d'un paquet, au plus : il reste sous la taille que tous les réseaux acceptent.
const FRAME_BYTES: usize = 1_050;
/// Taille d'un message, au plus.
pub const MESSAGE_BYTES: usize = FRAME_BYTES - HEAD - 2;
/// Messages en attente, au plus : au-delà, l'autre ne répond plus.
const WAITING: usize = 512;
const HEAD: usize = 8;

/// Une extrémité de l'échange.
#[derive(Debug, Default)]
pub struct Reliable {
    /// Envoyés et pas encore reçus, le premier porte le numéro `base`.
    waiting: VecDeque<Vec<u8>>,
    base: u32,
    /// Messages de `waiting` déjà partis au moins une fois.
    sent: usize,
    sent_at: Option<Duration>,
    /// Numéro du prochain message attendu.
    expected: u32,
    owes_ack: bool,
}

impl Reliable {
    /// Met `message` en file. `false` s'il est trop gros, ou si l'autre ne répond plus.
    pub fn send(&mut self, message: Vec<u8>) -> bool {
        let fits = message.len() <= MESSAGE_BYTES && self.waiting.len() < WAITING;
        if fits {
            self.waiting.push_back(message);
        }
        fits
    }

    /// Tout est arrivé.
    #[must_use]
    pub fn is_idle(&self) -> bool {
        self.waiting.is_empty()
    }

    /// Paquet à envoyer maintenant, s'il y a lieu.
    pub fn poll(&mut self, now: Duration) -> Option<Vec<u8>> {
        let late = !self.waiting.is_empty()
            && self
                .sent_at
                .is_none_or(|at| now.saturating_sub(at) >= RESEND);
        let fresh = self.sent < self.waiting.len();
        (late || fresh || self.owes_ack).then(|| self.frame(now))
    }

    /// Paquet à envoyer, même vide : il dit « je suis là ».
    pub fn frame(&mut self, now: Duration) -> Vec<u8> {
        self.owes_ack = false;
        let mut frame = Vec::with_capacity(64);
        frame.extend_from_slice(&self.expected.to_le_bytes());
        frame.extend_from_slice(&self.base.to_le_bytes());
        let mut count = 0;
        for message in &self.waiting {
            if frame.len() + 2 + message.len() > FRAME_BYTES {
                break;
            }
            frame.extend_from_slice(&(message.len() as u16).to_le_bytes());
            frame.extend_from_slice(message);
            count += 1;
        }
        self.sent = self.sent.max(count);
        if count > 0 {
            self.sent_at = Some(now);
        }
        frame
    }

    /// Lit un paquet de l'autre côté : les nouveaux messages, dans l'ordre.
    pub fn receive(&mut self, frame: &[u8]) -> Vec<Vec<u8>> {
        let number = |at: usize| {
            let bytes = frame.get(at..at + 4)?;
            Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
        };
        let (Some(ack), Some(first)) = (number(0), number(4)) else {
            return Vec::new();
        };
        let received = ack.wrapping_sub(self.base) as usize;
        if received <= self.waiting.len() {
            self.waiting.drain(..received);
            self.base = ack;
            self.sent = self.sent.saturating_sub(received);
            if received > 0 {
                // La suite n'attend pas le délai de renvoi.
                self.sent_at = None;
            }
        }
        let (mut rest, mut index) = (&frame[HEAD..], first);
        let mut fresh = Vec::new();
        while let Some((length, after)) = rest.split_first_chunk::<2>() {
            let length = usize::from(u16::from_le_bytes(*length));
            let Some((message, next)) = after.split_at_checked(length) else {
                break;
            };
            self.owes_ack = true;
            if index == self.expected {
                self.expected = self.expected.wrapping_add(1);
                fresh.push(message.to_vec());
            }
            index = index.wrapping_add(1);
            rest = next;
        }
        fresh
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_arrives_once_and_in_order_on_a_bad_link() {
        let (mut a, mut b) = (Reliable::default(), Reliable::default());
        let mut dice = 7u32;
        let mut lost = || {
            dice = dice.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            dice >> 30 == 0
        };
        let (mut from_a, mut from_b) = (Vec::new(), Vec::new());
        let mut held: Option<Vec<u8>> = None;
        for step in 0..3_000u32 {
            let now = Duration::from_millis(u64::from(step) * 20);
            if step < 300 {
                assert!(a.send(step.to_le_bytes().to_vec()));
                assert!(b.send(vec![step as u8; (step % 900) as usize]));
            }
            if let Some(frame) = a.poll(now)
                && !lost()
            {
                // Un paquet sur deux arrive après le suivant, et deux fois.
                if let Some(late) = held.replace(frame.clone()) {
                    from_a.extend(b.receive(&frame));
                    from_a.extend(b.receive(&late));
                    held = None;
                }
            }
            if let Some(frame) = b.poll(now)
                && !lost()
            {
                from_b.extend(a.receive(&frame));
            }
        }
        let sent: Vec<Vec<u8>> = (0..300u32).map(|i| i.to_le_bytes().to_vec()).collect();
        assert_eq!(from_a, sent);
        assert_eq!(from_b.len(), 300);
        assert!(a.is_idle() && b.is_idle());
        assert!(
            a.poll(Duration::from_secs(9_999)).is_none(),
            "plus rien à dire"
        );
    }

    #[test]
    fn a_broken_packet_breaks_nothing() {
        let mut a = Reliable::default();
        for length in 0..40 {
            assert!(a.receive(&vec![0xff; length]).is_empty());
        }
        assert!(!a.send(vec![0; MESSAGE_BYTES + 1]));
        assert!(a.send(vec![0; MESSAGE_BYTES]));
        assert!(
            a.poll(Duration::ZERO)
                .is_some_and(|f| f.len() <= FRAME_BYTES)
        );
    }
}
