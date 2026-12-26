//! Double authentification : codes à six chiffres qui changent toutes les 30 s (RFC 6238),
//! lus par toutes les applications d'authentification.

use sha1::{Digest, Sha1};

const STEP: u64 = 30;
const BASE32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

fn hmac_sha1(key: &[u8], data: &[u8]) -> [u8; 20] {
    let mut block = [0u8; 64];
    if key.len() > 64 {
        block[..20].copy_from_slice(&Sha1::digest(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let inner = Sha1::new()
        .chain_update(block.map(|b| b ^ 0x36))
        .chain_update(data)
        .finalize();
    Sha1::new()
        .chain_update(block.map(|b| b ^ 0x5c))
        .chain_update(inner)
        .finalize()
        .into()
}

fn code(secret: &[u8], step: u64) -> String {
    let h = hmac_sha1(secret, &step.to_be_bytes());
    let at = usize::from(h[19] & 15);
    let n = u32::from_be_bytes([h[at] & 0x7f, h[at + 1], h[at + 2], h[at + 3]]);
    format!("{:06}", n % 1_000_000)
}

/// Code valable à l'instant `now` (secondes Unix) pour `secret` en base 32 ; vide si le secret
/// est illisible. Sert aux essais : c'est normalement le téléphone qui le calcule.
#[must_use]
pub fn code_at(secret: &str, now: u64) -> String {
    from_base32(secret).map_or_else(String::new, |s| code(&s, now / STEP))
}

/// Vérifie `given` à `now`, avec une période de tolérance de chaque côté. Renvoie la période
/// utilisée : un code ne sert qu'une fois, donc elle doit dépasser `last`.
pub fn verify(secret: &str, given: &str, now: u64, last: u64) -> Option<u64> {
    let secret = from_base32(secret)?;
    let given: String = given.chars().filter(char::is_ascii_digit).collect();
    let step = now / STEP;
    (step.saturating_sub(1)..=step + 1).find(|s| *s > last && code(&secret, *s) == given)
}

pub fn to_base32(data: &[u8]) -> String {
    let mut out = String::new();
    let (mut acc, mut bits) = (0u32, 0);
    for b in data {
        acc = (acc << 8) | u32::from(*b);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(char::from(BASE32[(acc >> bits) as usize & 31]));
        }
    }
    if bits > 0 {
        out.push(char::from(BASE32[(acc << (5 - bits)) as usize & 31]));
    }
    out
}

fn from_base32(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0);
    for c in text.bytes() {
        let v = BASE32.iter().position(|b| *b == c.to_ascii_uppercase())?;
        acc = (acc << 5) | u32::try_from(v).ok()?;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Valeurs de l'annexe B de la RFC 6238 (six derniers chiffres).
    #[test]
    fn valeurs_de_la_norme() {
        let secret = to_base32(b"12345678901234567890");
        assert_eq!(secret, "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ");
        for (t, want) in [
            (59, "287082"),
            (1_111_111_109, "081804"),
            (1_234_567_890, "005924"),
            (20_000_000_000, "353130"),
        ] {
            assert_eq!(code_at(&secret, t), want);
        }
    }

    #[test]
    fn un_code_ne_sert_qu_une_fois() {
        let s = to_base32(b"12345678901234567890");
        let c = code_at(&s, 1000);
        let used = verify(&s, &c, 1000, 0).unwrap();
        assert!(verify(&s, &c, 1000, used).is_none());
        assert!(
            verify(&s, &c, 1025, 0).is_some(),
            "horloge en retard de 30 s"
        );
        assert!(verify(&s, &c, 1100, 0).is_none());
    }
}
