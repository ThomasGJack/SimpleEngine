//! Le code d'invitation : six caractères à lire à voix haute, et le lien (ou code QR) qui le
//! porte avec un secret en plus.
//!
//! Le code seul se devine en théorie : le relais compte donc les essais ([`crate::limits`]).
//! Le lien contient [`LinkSecret`], que le relais ne voit jamais : qui l'ouvre a forcément reçu
//! l'invitation, et n'a pas besoin de l'accord de l'hôte.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::InviteError;
use crate::crypto::random_bytes;

/// Sans 0, 1, I, L, O ni U : aucun caractère ne se confond avec un autre à l'écran.
const LETTERS: &[u8; 30] = b"ABCDEFGHJKMNPQRSTVWXYZ23456789";
/// Longueur d'un code.
pub const CODE_LENGTH: usize = 6;
/// Longueur du secret d'un lien : 2⁵⁸ possibilités.
const SECRET_LENGTH: usize = 12;
/// Début d'un lien sans page web.
pub const LINK_SCHEME: &str = "simpleengine://rejoindre/";

fn draw<const N: usize>() -> [u8; N] {
    let mut out = [0; N];
    let mut filled = 0;
    while filled < N {
        for byte in random_bytes::<32>() {
            // 240 = 8 × 30 : au-delà, les premières lettres sortiraient plus souvent.
            if byte < 240 && filled < N {
                out[filled] = LETTERS[usize::from(byte % 30)];
                filled += 1;
            }
        }
    }
    out
}

fn text(letters: &[u8]) -> &str {
    std::str::from_utf8(letters).unwrap_or_default()
}

/// Code d'invitation.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct InviteCode([u8; CODE_LENGTH]);

impl InviteCode {
    /// Nouveau code au hasard.
    #[must_use]
    pub fn random() -> Self {
        Self(draw())
    }

    /// Les six caractères.
    #[must_use]
    pub fn as_str(&self) -> &str {
        text(&self.0)
    }

    /// Pour l'écran : `K7M 4XR`.
    #[must_use]
    pub fn spaced(&self) -> String {
        let (a, b) = self.as_str().split_at(CODE_LENGTH / 2);
        format!("{a} {b}")
    }

    /// À lire au téléphone : `Kilo 7 Mike 4 X-ray Roméo`.
    #[must_use]
    pub fn spoken(&self) -> String {
        let words: Vec<String> = self.0.iter().map(|c| spoken_letter(*c)).collect();
        words.join(" ")
    }

    /// `true` si `typed` ressemble à un code ou à un lien plutôt qu'à une adresse de serveur.
    #[must_use]
    pub fn looks_like(typed: &str) -> bool {
        let typed = typed.trim();
        if typed.contains(LINK_SCHEME) || typed.contains("code=") {
            return true;
        }
        let kept = typed.chars().filter(|c| !is_filler(*c)).count();
        kept == CODE_LENGTH
            && typed
                .chars()
                .all(|c| is_filler(c) || c.is_ascii_alphanumeric())
    }
}

fn is_filler(c: char) -> bool {
    c.is_whitespace() || c == '-' || c == '_'
}

fn spoken_letter(letter: u8) -> String {
    const WORDS: [&str; 26] = [
        "Alpha", "Bravo", "Charlie", "Delta", "Écho", "Foxtrot", "Golf", "Hôtel", "India",
        "Juliette", "Kilo", "Lima", "Mike", "Novembre", "Oscar", "Papa", "Québec", "Roméo",
        "Sierra", "Tango", "Uniforme", "Victor", "Whisky", "X-ray", "Yankee", "Zoulou",
    ];
    if letter.is_ascii_uppercase() {
        WORDS[usize::from(letter - b'A')].to_owned()
    } else {
        char::from(letter).to_string()
    }
}

fn read<const N: usize>(typed: &str) -> Result<[u8; N], InviteError> {
    let mut out = [0; N];
    let mut count = 0;
    for c in typed.chars().filter(|c| !is_filler(*c)) {
        let upper = c.to_ascii_uppercase();
        if !upper.is_ascii() || !LETTERS.contains(&(upper as u8)) {
            return Err(InviteError::BadCode(if upper.is_ascii_alphanumeric() {
                format!(
                    "« {c} » ne sert jamais dans un code (ni 0, 1, I, L, O, U) : relire le code."
                )
            } else {
                format!("« {c} » n'a pas sa place dans un code : six lettres ou chiffres.")
            }));
        }
        if count < N {
            out[count] = upper as u8;
        }
        count += 1;
    }
    if count != N {
        return Err(InviteError::BadCode(format!(
            "Un code a {N} caractères, celui-ci en a {count}."
        )));
    }
    Ok(out)
}

impl FromStr for InviteCode {
    type Err = InviteError;

    fn from_str(typed: &str) -> Result<Self, InviteError> {
        read(typed).map(Self)
    }
}

impl TryFrom<String> for InviteCode {
    type Error = InviteError;

    fn try_from(typed: String) -> Result<Self, InviteError> {
        typed.parse()
    }
}

impl From<InviteCode> for String {
    fn from(code: InviteCode) -> Self {
        code.as_str().to_owned()
    }
}

impl fmt::Display for InviteCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Un code ouvre une partie : il ne s'écrit pas dans un journal par mégarde.
impl fmt::Debug for InviteCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("InviteCode(……)")
    }
}

/// Secret porté par le lien, jamais envoyé au relais.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct LinkSecret([u8; SECRET_LENGTH]);

impl LinkSecret {
    /// Nouveau secret au hasard.
    #[must_use]
    pub fn random() -> Self {
        Self(draw())
    }

    /// Octets à mêler à la clé de la connexion.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Debug for LinkSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("LinkSecret(……)")
    }
}

impl TryFrom<String> for LinkSecret {
    type Error = InviteError;

    fn try_from(typed: String) -> Result<Self, InviteError> {
        read(&typed).map(Self)
    }
}

impl From<LinkSecret> for String {
    fn from(secret: LinkSecret) -> Self {
        text(&secret.0).to_owned()
    }
}

/// Ce qu'un ami tape, colle ou photographie.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Invitation {
    /// Code court.
    pub code: InviteCode,
    /// Secret, si l'invitation vient d'un lien ou d'un code QR.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret: Option<LinkSecret>,
}

impl Invitation {
    /// Lien complet. `page` : page web du jeu, s'il se joue aussi dans un navigateur. Le secret
    /// suit un `#` : un navigateur ne l'envoie pas au site.
    #[must_use]
    pub fn link(&self, page: Option<&str>) -> String {
        let secret = self
            .secret
            .map(|s| format!("#{}", String::from(s)))
            .unwrap_or_default();
        match page.map(str::trim).filter(|p| !p.is_empty()) {
            Some(page) => {
                let page = page.split('#').next().unwrap_or(page);
                let join = if page.contains('?') { '&' } else { '?' };
                format!("{page}{join}code={}{secret}", self.code)
            }
            None => format!("{LINK_SCHEME}{}{secret}", self.code),
        }
    }
}

impl FromStr for Invitation {
    type Err = InviteError;

    /// Un code, avec ou sans espaces, ou un lien.
    fn from_str(typed: &str) -> Result<Self, InviteError> {
        let typed = typed.trim();
        let after = [LINK_SCHEME, "?code=", "&code="]
            .iter()
            .find_map(|mark| typed.split_once(mark).map(|(_, rest)| rest));
        let Some(rest) = after else {
            return Ok(Self {
                code: typed.parse()?,
                secret: None,
            });
        };
        let (before, secret) = match rest.split_once('#') {
            Some((code, secret)) => (code, Some(secret)),
            None => (rest, None),
        };
        let code = before.split(['&', '/', '?']).next().unwrap_or(before);
        Ok(Self {
            code: code.parse()?,
            secret: secret
                .filter(|s| !s.is_empty())
                .map(|s| read(s).map(LinkSecret))
                .transpose()?,
        })
    }
}

/// Code QR de `text` : un carré de modules, `true` = noir, sans la marge blanche.
///
/// # Errors
/// Texte trop long (plus de 2 000 caractères environ).
pub fn qr(text: &str) -> Result<Vec<Vec<bool>>, InviteError> {
    let code = qrcodegen::QrCode::encode_text(text, qrcodegen::QrCodeEcc::Medium)
        .map_err(|e| InviteError::system("code QR", format!("{e:?}")))?;
    let size = code.size();
    Ok((0..size)
        .map(|y| (0..size).map(|x| code.get_module(x, y)).collect())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_is_read_as_people_type_it() {
        let code: InviteCode = "K7M4XR".parse().unwrap();
        for typed in ["k7m4xr", " K7M 4XR ", "k7m-4xr", "K 7 M 4 X R"] {
            assert_eq!(typed.parse::<InviteCode>().unwrap(), code, "{typed}");
        }
        assert_eq!(code.spaced(), "K7M 4XR");
        assert_eq!(code.spoken(), "Kilo 7 Mike 4 X-ray Roméo");
    }

    #[test]
    fn a_wrong_code_says_why() {
        let error = |typed: &str| typed.parse::<InviteCode>().unwrap_err().to_string();
        assert!(error("K7M4X").contains("celui-ci en a 5"));
        assert!(error("K7M4X0").contains("« 0 » ne sert jamais"));
        assert!(error("K7M4é2").contains("« é »"));
        assert!(error("").contains("celui-ci en a 0"));
    }

    #[test]
    fn codes_and_addresses_are_told_apart() {
        for code in [
            "K7M4XR",
            "k7m 4xr",
            "K7M4X0",
            "simpleengine://rejoindre/K7M4XR",
        ] {
            assert!(InviteCode::looks_like(code), "{code}");
        }
        for address in ["192.168.1.20", "jeu.fr", "10.0.0.1:5000", "localhost", ""] {
            assert!(!InviteCode::looks_like(address), "{address}");
        }
    }

    #[test]
    fn a_link_carries_the_code_and_the_secret() {
        let invitation = Invitation {
            code: InviteCode::random(),
            secret: Some(LinkSecret::random()),
        };
        let pages = [
            None,
            Some("https://jeu.fr/"),
            Some("https://jeu.fr/?langue=fr"),
        ];
        for page in pages {
            let link = invitation.link(page);
            assert_eq!(link.parse::<Invitation>().unwrap(), invitation, "{link}");
        }
        let bare = invitation.code.as_str().parse::<Invitation>().unwrap();
        assert_eq!((bare.code, bare.secret), (invitation.code, None));
    }

    #[test]
    fn every_letter_comes_out_as_often() {
        let mut seen = std::collections::BTreeMap::new();
        for _ in 0..20_000 {
            for c in InviteCode::random().0 {
                *seen.entry(c).or_insert(0u32) += 1;
            }
        }
        assert_eq!(seen.len(), LETTERS.len());
        // 4 000 attendus par lettre, écart type 62.
        assert!(
            seen.values().all(|n| (3_600..4_400).contains(n)),
            "{seen:?}"
        );
    }

    #[test]
    fn a_code_never_shows_in_a_log() {
        let code: InviteCode = "K7M4XR".parse().unwrap();
        assert!(!format!("{code:?}").contains("K7M"));
    }

    #[test]
    fn the_qr_code_is_a_square() {
        let modules = qr("simpleengine://rejoindre/K7M4XR").unwrap();
        assert!(modules.len() >= 21 && modules.iter().all(|row| row.len() == modules.len()));
        // Repère du coin : sept modules noirs.
        assert!(modules[0][..7].iter().all(|m| *m));
    }
}
