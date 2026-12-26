//! Mots de passe (Argon2id) et codes tirés au hasard.

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};

use crate::TeamError;

/// Longueur minimale d'un mot de passe.
pub const MIN_PASSWORD: usize = 10;
const MAX_PASSWORD: usize = 256;

/// Réglage conseillé par l'OWASP : 19 Mio, 2 passages, 1 fil.
fn argon() -> Result<Argon2<'static>, TeamError> {
    let params = Params::new(19_456, 2, 1, None)
        .map_err(|e| TeamError::Invalid(format!("réglage Argon2id : {e}")))?;
    Ok(Argon2::new(Algorithm::Argon2id, Version::V0x13, params))
}

/// Suite de 32 octets au hasard, en hexadécimal.
pub fn random_token() -> Result<String, TeamError> {
    Ok(crate::hex(&random_bytes::<32>()?))
}

pub fn random_bytes<const N: usize>() -> Result<[u8; N], TeamError> {
    let mut b = [0; N];
    getrandom::getrandom(&mut b)
        .map_err(|e| TeamError::Invalid(format!("hasard du système indisponible : {e}")))?;
    Ok(b)
}

/// Lettres d'un code à recopier : sans I, L, O, U, 0 ni 1, qui se confondent.
const LETTERS: &[u8; 30] = b"ABCDEFGHJKMNPQRSTVWXYZ23456789";

/// Code lisible de `groups` groupes de quatre lettres (`K7QF-9MXA-…`), près de 20 bits par
/// groupe.
pub fn random_code(groups: usize) -> Result<String, TeamError> {
    let mut out = String::new();
    for i in 0..groups {
        if i > 0 {
            out.push('-');
        }
        let mut n = 0;
        while n < 4 {
            let [b] = random_bytes::<1>()?;
            // Un tirage hors des trente lettres est refait : aucune n'est favorisée.
            if let Some(c) = LETTERS.get(usize::from(b & 31)) {
                out.push(char::from(*c));
                n += 1;
            }
        }
    }
    Ok(out)
}

/// Code saisi à la main : majuscules, sans espaces ni tirets.
pub fn normalize_code(code: &str) -> String {
    code.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

/// Empreinte d'un code ou d'un jeton. Ils sont longs et tirés au hasard : SHA-256 suffit.
pub fn hash_code(code: &str) -> String {
    crate::sha256_hex(normalize_code(code).as_bytes())
}

/// Vérifie qu'un mot de passe est acceptable.
pub fn check_password(name: &str, password: &str) -> Result<(), TeamError> {
    let n = password.chars().count();
    if n < MIN_PASSWORD {
        return Err(TeamError::Invalid(format!(
            "mot de passe trop court : {MIN_PASSWORD} caractères au moins (trois ou quatre mots \
             suffisent)"
        )));
    }
    if n > MAX_PASSWORD {
        return Err(TeamError::Invalid(format!(
            "mot de passe trop long : {MAX_PASSWORD} caractères au plus"
        )));
    }
    let lower = password.to_lowercase();
    let first = password.chars().next();
    let common = [
        "motdepasse",
        "password",
        "azertyuiop",
        "qwertyuiop",
        "1234567890",
        "simpleengine",
    ];
    if password.chars().all(|c| Some(c) == first)
        || common
            .iter()
            .any(|c| lower.trim_end_matches(|x: char| !x.is_alphabetic()) == *c || lower == *c)
        || lower == name.to_lowercase()
    {
        return Err(TeamError::Invalid(
            "mot de passe trop facile à deviner : en choisir un autre".to_owned(),
        ));
    }
    Ok(())
}

pub fn hash_password(password: &str) -> Result<String, TeamError> {
    let err = |e: argon2::password_hash::Error| TeamError::Invalid(format!("mot de passe : {e}"));
    let salt = SaltString::encode_b64(&random_bytes::<16>()?).map_err(err)?;
    Ok(argon()?
        .hash_password(password.as_bytes(), &salt)
        .map_err(err)?
        .to_string())
}

/// Vérifie `password`. Sans empreinte (compte inconnu), fait le même travail puis refuse : le
/// temps de réponse ne dit pas si le compte existe.
pub fn verify_password(hash: Option<&str>, password: &str) -> bool {
    const NOBODY: &str = "$argon2id$v=19$m=19456,t=2,p=1$c2ltcGxlZW5naW5lLXNl$FvGd5OYDcVpZrNkaBE8vZ5kFzV6gM2q5r9c8mJ0b3Xk";
    if password.chars().count() > MAX_PASSWORD {
        return false;
    }
    let ok = PasswordHash::new(hash.unwrap_or(NOBODY))
        .ok()
        .zip(argon().ok())
        .is_some_and(|(h, a)| a.verify_password(password.as_bytes(), &h).is_ok());
    ok && hash.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mot_de_passe_hache_et_verifie() {
        let h = hash_password("cheval agrafe pile").unwrap();
        assert!(h.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"), "{h}");
        assert!(verify_password(Some(&h), "cheval agrafe pile"));
        assert!(!verify_password(Some(&h), "cheval agrafe pil"));
        assert!(!verify_password(None, "cheval agrafe pile"));
        assert_ne!(h, hash_password("cheval agrafe pile").unwrap(), "sel");
    }

    #[test]
    fn compte_inconnu_coute_autant() {
        // L'empreinte de remplacement doit rester lisible, sinon le refus serait immédiat.
        let h = hash_password("cheval agrafe pile").unwrap();
        let time = |hash: Option<&str>| {
            let t = std::time::Instant::now();
            verify_password(hash, "autre mot de passe");
            t.elapsed().as_secs_f64()
        };
        time(None);
        let (known, unknown) = (time(Some(&h)), time(None));
        assert!(unknown > known * 0.3, "{unknown} contre {known}");
    }

    #[test]
    fn mots_de_passe_faciles_refuses() {
        for bad in [
            "court",
            "aaaaaaaaaaaa",
            "motdepasse123",
            "Password2026",
            "leaaaaaaaaaab",
        ] {
            assert!(check_password("leaaaaaaaaaab", bad).is_err(), "{bad}");
        }
        assert!(check_password("lea", "cheval agrafe pile").is_ok());
    }

    #[test]
    fn code_lisible_et_tolerant() {
        let c = random_code(4).unwrap();
        assert_eq!(c.len(), 19, "{c}");
        assert_eq!(
            hash_code(&c),
            hash_code(&c.to_lowercase().replace('-', " "))
        );
    }
}
