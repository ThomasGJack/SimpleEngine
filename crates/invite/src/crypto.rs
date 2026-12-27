//! Chiffrement : échange de clés X25519, puis ChaCha20-Poly1305.
//!
//! Deux liaisons s'en servent de la même façon : un joueur et le relais (codes, noms), un
//! joueur et l'hôte (toute la partie, que le relais transporte sans pouvoir la lire).
//!
//! L'appelant connaît la clé publique de l'appelé. Chacun tire en plus une clé jetable : un
//! enregistrement du trafic reste illisible même si la clé de l'appelé est volée plus tard.

use chacha20poly1305::aead::{Aead, KeyInit, OsRng, Payload, rand_core::RngCore};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use curve25519_dalek::MontgomeryPoint;
use sha2::{Digest, Sha256};

/// Octets d'une clé publique.
pub const KEY_BYTES: usize = 32;
/// Ce que [`Channel::seal`] ajoute à un message : compteur et sceau.
pub const SEAL_BYTES: usize = 8 + 16;

/// Octets au hasard, du générateur du système.
#[must_use]
pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut out = [0; N];
    OsRng.fill_bytes(&mut out);
    out
}

/// Clé publique X25519.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct PublicKey(pub [u8; KEY_BYTES]);

impl std::fmt::Debug for PublicKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "PublicKey({:02x}{:02x}…)", self.0[0], self.0[1])
    }
}

/// Paire de clés X25519.
#[derive(Clone)]
pub struct KeyPair {
    secret: [u8; KEY_BYTES],
    public: PublicKey,
}

impl std::fmt::Debug for KeyPair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "KeyPair({:?})", self.public)
    }
}

impl KeyPair {
    /// Nouvelle paire au hasard.
    #[must_use]
    pub fn random() -> Self {
        Self::from_secret(random_bytes())
    }

    /// Paire d'une clé secrète gardée dans un fichier.
    #[must_use]
    pub fn from_secret(secret: [u8; KEY_BYTES]) -> Self {
        let public = PublicKey(MontgomeryPoint::mul_base_clamped(secret).to_bytes());
        Self { secret, public }
    }

    /// Clé publique.
    #[must_use]
    pub fn public(&self) -> PublicKey {
        self.public
    }

    /// Clé secrète, à garder dans un fichier privé.
    #[must_use]
    pub fn secret(&self) -> [u8; KEY_BYTES] {
        self.secret
    }

    /// Secret commun avec `other`. `None` pour une clé piégée, qui donnerait toujours zéro.
    fn shared(&self, other: &PublicKey) -> Option<[u8; KEY_BYTES]> {
        let point = MontgomeryPoint(other.0).mul_clamped(self.secret).to_bytes();
        (point != [0; KEY_BYTES]).then_some(point)
    }
}

/// Qui parle : l'appelant ou l'appelé. Chacun a sa clé, un paquet renvoyé à son auteur est rejeté.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// Celui qui a ouvert la liaison.
    Caller,
    /// Celui qui a répondu.
    Callee,
}

/// Clé de 32 octets tirée de `parts`, propre à `purpose`. Chaque partie est précédée de sa
/// longueur : deux listes différentes ne donnent jamais la même suite d'octets.
fn derive(purpose: &str, parts: &[&[u8]]) -> [u8; 32] {
    let mut hash = Sha256::new();
    for part in std::iter::once(purpose.as_bytes()).chain(parts.iter().copied()) {
        hash.update((part.len() as u64).to_le_bytes());
        hash.update(part);
    }
    hash.finalize().into()
}

/// Empreinte de `parts` pour l'usage `purpose` (témoin anti-usurpation du relais).
#[must_use]
pub fn fingerprint(purpose: &str, parts: &[&[u8]]) -> [u8; 32] {
    derive(purpose, parts)
}

/// Liaison chiffrée entre deux programmes.
pub struct Channel {
    outgoing: ChaCha20Poly1305,
    incoming: ChaCha20Poly1305,
    /// Numéro du prochain message envoyé.
    next: u64,
    /// Plus grand numéro reçu, et un bit pour chacun des 64 précédents déjà vus.
    seen: Option<(u64, u64)>,
    id: u32,
}

impl std::fmt::Debug for Channel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Channel({:08x}, {} envoyés)", self.id, self.next)
    }
}

/// Clés de l'échange : la clé fixe de l'appelé et les deux clés jetables.
#[derive(Debug, Clone, Copy)]
pub struct Keys {
    /// Clé jetable de l'appelant.
    pub caller: PublicKey,
    /// Clé fixe de l'appelé.
    pub callee: PublicKey,
    /// Clé jetable de l'appelé.
    pub fresh: PublicKey,
}

impl Channel {
    fn new(side: Side, keys: &Keys, first: &[u8], second: &[u8], extra: &[u8]) -> Self {
        let parts = [
            &keys.caller.0[..],
            &keys.callee.0[..],
            &keys.fresh.0[..],
            first,
            second,
            extra,
        ];
        let cipher = |purpose| ChaCha20Poly1305::new(Key::from_slice(&derive(purpose, &parts)));
        let (to_callee, to_caller) = (cipher("se-invite 1 aller"), cipher("se-invite 1 retour"));
        let name = derive("se-invite 1 nom", &parts);
        let (outgoing, incoming) = match side {
            Side::Caller => (to_callee, to_caller),
            Side::Callee => (to_caller, to_callee),
        };
        Self {
            outgoing,
            incoming,
            next: 0,
            seen: None,
            id: u32::from_le_bytes([name[0], name[1], name[2], name[3]]),
        }
    }

    /// Côté appelant, quand la clé jetable de l'appelé est arrivée. `extra` : secret connu des
    /// deux (celui du lien d'invitation), vide sinon.
    #[must_use]
    pub fn caller(
        mine: &KeyPair,
        callee: PublicKey,
        fresh: PublicKey,
        extra: &[u8],
    ) -> Option<Self> {
        let keys = Keys {
            caller: mine.public(),
            callee,
            fresh,
        };
        let (first, second) = (mine.shared(&callee)?, mine.shared(&fresh)?);
        Some(Self::new(Side::Caller, &keys, &first, &second, extra))
    }

    /// Côté appelé.
    #[must_use]
    pub fn callee(
        fixed: &KeyPair,
        fresh: &KeyPair,
        caller: PublicKey,
        extra: &[u8],
    ) -> Option<Self> {
        let keys = Keys {
            caller,
            callee: fixed.public(),
            fresh: fresh.public(),
        };
        let (first, second) = (fixed.shared(&caller)?, fresh.shared(&caller)?);
        Some(Self::new(Side::Callee, &keys, &first, &second, extra))
    }

    /// Nom de la liaison, le même des deux côtés : il ouvre chaque paquet direct.
    #[must_use]
    pub fn id(&self) -> u32 {
        self.id
    }

    /// Scelle `message` à la suite de `out`. `header` n'est pas chiffré, mais protégé.
    pub fn seal(&mut self, header: &[u8], message: &[u8], out: &mut Vec<u8>) {
        let number = self.next;
        self.next += 1;
        let payload = Payload {
            msg: message,
            aad: header,
        };
        // N'échoue que pour un message de plus de 256 Go.
        let Ok(sealed) = self.outgoing.encrypt(&nonce(number), payload) else {
            return;
        };
        out.extend_from_slice(&number.to_le_bytes());
        out.extend_from_slice(&sealed);
    }

    /// Ouvre un message scellé par l'autre côté. `None` : faux, abîmé, ou déjà reçu.
    pub fn open(&mut self, header: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
        let (number, body) = sealed.split_first_chunk::<8>()?;
        let number = u64::from_le_bytes(*number);
        if self.already_seen(number) {
            return None;
        }
        let payload = Payload {
            msg: body,
            aad: header,
        };
        let message = self.incoming.decrypt(&nonce(number), payload).ok()?;
        self.mark_seen(number);
        Some(message)
    }

    fn already_seen(&self, number: u64) -> bool {
        match self.seen {
            None => false,
            Some((highest, _)) if number > highest => false,
            Some((highest, before)) => match highest - number {
                0 => true,
                age @ 1..=64 => before >> (age - 1) & 1 == 1,
                _ => true,
            },
        }
    }

    fn mark_seen(&mut self, number: u64) {
        self.seen = Some(match self.seen {
            None => (number, 0),
            Some((highest, before)) if number > highest => {
                let ahead = number - highest;
                let shifted = match ahead {
                    1..=63 => before << ahead,
                    _ => 0,
                };
                let last = if ahead <= 64 { 1 << (ahead - 1) } else { 0 };
                (number, shifted | last)
            }
            Some((highest, before)) => (highest, before | 1 << (highest - number - 1)),
        });
    }
}

fn nonce(number: u64) -> Nonce {
    let mut bytes = [0; 12];
    bytes[4..].copy_from_slice(&number.to_le_bytes());
    Nonce::from(bytes)
}

/// Scelle un premier message, avant que l'appelé ait répondu : seule sa clé fixe protège.
/// Une paire `mine` ne doit sceller qu'un seul contenu (il peut être renvoyé tel quel).
#[must_use]
pub fn seal_first(mine: &KeyPair, callee: &PublicKey, message: &[u8]) -> Option<Vec<u8>> {
    let key = derive(
        "se-invite 1 premier",
        &[&mine.public().0, &callee.0, &mine.shared(callee)?],
    );
    ChaCha20Poly1305::new(Key::from_slice(&key))
        .encrypt(&nonce(0), message)
        .ok()
}

/// Ouvre un message de [`seal_first`].
#[must_use]
pub fn open_first(fixed: &KeyPair, caller: &PublicKey, sealed: &[u8]) -> Option<Vec<u8>> {
    let key = derive(
        "se-invite 1 premier",
        &[&caller.0, &fixed.public().0, &fixed.shared(caller)?],
    );
    ChaCha20Poly1305::new(Key::from_slice(&key))
        .decrypt(&nonce(0), sealed)
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(caller_extra: &[u8], callee_extra: &[u8]) -> (Channel, Channel) {
        let (caller, fixed, fresh) = (KeyPair::random(), KeyPair::random(), KeyPair::random());
        (
            Channel::caller(&caller, fixed.public(), fresh.public(), caller_extra).unwrap(),
            Channel::callee(&fixed, &fresh, caller.public(), callee_extra).unwrap(),
        )
    }

    #[test]
    fn x25519_matches_the_published_example() {
        // RFC 7748, 5.2 (multiplication) puis 6.1 (clé publique de Bob).
        let hex = |s: &str| -> [u8; 32] {
            std::array::from_fn(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap())
        };
        let mine = KeyPair::from_secret(hex(
            "a546e36bf0527c9d3b16154b82465edd62144c0ac1fc5a18506a2244ba449ac4",
        ));
        let other = PublicKey(hex(
            "e6db6867583030db3594c1a424b15f7c726624ec26b3353b10a903a6d0ab1c4c",
        ));
        let shared = hex("c3da55379de9c6908e94ea4df28d084f32eccf03491c71f754b4075577a28552");
        assert_eq!(mine.shared(&other), Some(shared));
        let bob = KeyPair::from_secret(hex(
            "5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb",
        ));
        let public = hex("de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f");
        assert_eq!(bob.public(), PublicKey(public));
    }

    #[test]
    fn both_sides_understand_each_other() {
        let (mut a, mut b) = pair(b"", b"");
        assert_eq!(a.id(), b.id());
        for message in [&b"bonjour"[..], b"", &[7; 1200]] {
            let mut packet = Vec::new();
            a.seal(b"tete", message, &mut packet);
            assert_eq!(packet.len(), message.len() + SEAL_BYTES);
            assert_eq!(b.open(b"tete", &packet).as_deref(), Some(message));
            let mut back = Vec::new();
            b.seal(b"", message, &mut back);
            assert_eq!(a.open(b"", &back).as_deref(), Some(message));
        }
    }

    #[test]
    fn nothing_false_gets_in() {
        let (mut a, mut b) = pair(b"", b"");
        let mut packet = Vec::new();
        a.seal(b"tete", b"payer 10", &mut packet);
        assert!(b.open(b"autre", &packet).is_none(), "en-tête changé");
        assert!(a.open(b"tete", &packet).is_none(), "renvoyé à son auteur");
        for i in 0..packet.len() {
            let mut damaged = packet.clone();
            damaged[i] ^= 1;
            assert!(b.open(b"tete", &damaged).is_none(), "octet {i}");
            assert!(b.open(b"tete", &packet[..i]).is_none(), "coupé à {i}");
        }
        assert!(b.open(b"tete", &packet).is_some());
        assert!(b.open(b"tete", &packet).is_none(), "rejoué");
        // Un secret de lien différent donne une autre liaison.
        let (mut a, mut b) = pair(b"secret", b"");
        let mut packet = Vec::new();
        a.seal(b"", b"x", &mut packet);
        assert!(b.open(b"", &packet).is_none());
    }

    #[test]
    fn late_packets_pass_once() {
        let (mut a, mut b) = pair(b"", b"");
        let packets: Vec<Vec<u8>> = (0..200u8)
            .map(|i| {
                let mut p = Vec::new();
                a.seal(b"", &[i], &mut p);
                p
            })
            .collect();
        let mut seen = std::collections::BTreeSet::new();
        for i in [
            0, 5, 3, 64, 1, 63, 64, 3, 129, 65, 66, 64, 199, 135, 134, 198,
        ] {
            let highest = seen.last().copied().unwrap_or(0);
            let expected = !seen.contains(&i) && (i > highest || highest - i <= 64);
            assert_eq!(b.open(b"", &packets[i]).is_some(), expected, "paquet {i}");
            if expected {
                seen.insert(i);
            }
        }
    }

    #[test]
    fn trapped_keys_are_refused() {
        let mine = KeyPair::random();
        assert!(seal_first(&mine, &PublicKey([0; 32]), b"x").is_none());
        let fresh = KeyPair::random();
        assert!(Channel::callee(&mine, &fresh, PublicKey([0; 32]), b"").is_none());
    }

    #[test]
    fn a_first_message_is_only_for_the_callee() {
        let (caller, callee, other) = (KeyPair::random(), KeyPair::random(), KeyPair::random());
        let sealed = seal_first(&caller, &callee.public(), b"Lea").unwrap();
        assert_eq!(
            open_first(&callee, &caller.public(), &sealed).as_deref(),
            Some(&b"Lea"[..])
        );
        assert!(open_first(&other, &caller.public(), &sealed).is_none());
    }
}
