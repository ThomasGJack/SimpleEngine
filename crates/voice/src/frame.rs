//! Trames de voix sur le canal non fiable (l'octet de type est ajouté par `se_net`).
//!
//! - Montante (client → serveur) : `seq u16`, `flags u8`, ADPCM (83 octets).
//! - Descendante (serveur → client) : `speaker u32`, `seq u16`, `mode u8`, `gain u8`, ADPCM.
//!
//! Le gain (0–255 = 0.0–1.0) est calculé par le serveur (distance, radio…) ; le client le
//! multiplie au mixage. Petit-boutiste.

use crate::VoiceError;
use crate::codec::ENCODED_FRAME_BYTES;

/// Drapeau montant : le joueur appuie sur « parler à la radio ».
pub const FLAG_RADIO: u8 = 1;
/// Drapeau montant : le joueur parle dans son canal (groupe, équipe…).
pub const FLAG_CHANNEL: u8 = 2;

/// Octets d'en-tête d'une trame montante.
pub const UP_HEADER_BYTES: usize = 3;
/// Octets d'en-tête d'une trame descendante.
pub const DOWN_HEADER_BYTES: usize = 8;

/// Mode par lequel un auditeur entend une trame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VoiceMode {
    /// Voix de proximité (atténuée par la distance).
    Proximity = 0,
    /// Radio (même fréquence, pleine voix à toute distance, effet « talkie »).
    Radio = 1,
    /// Téléphone (appel 1 à 1, pleine voix, filtre téléphonique).
    Phone = 2,
    /// Canal nommé (groupe), pleine voix.
    Channel = 3,
}

impl VoiceMode {
    /// Lit un mode.
    ///
    /// # Errors
    /// [`VoiceError::UnknownMode`].
    pub fn from_u8(v: u8) -> Result<Self, VoiceError> {
        match v {
            0 => Ok(Self::Proximity),
            1 => Ok(Self::Radio),
            2 => Ok(Self::Phone),
            3 => Ok(Self::Channel),
            other => Err(VoiceError::UnknownMode(other)),
        }
    }

    /// Nom court.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Proximity => "proximity",
            Self::Radio => "radio",
            Self::Phone => "phone",
            Self::Channel => "channel",
        }
    }
}

/// Trame envoyée par un client (ou un bot).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpFrame {
    /// Numéro de trame (croît de 1 toutes les 20 ms).
    pub seq: u16,
    /// [`FLAG_RADIO`], [`FLAG_CHANNEL`].
    pub flags: u8,
    /// Audio encodé (ADPCM).
    pub audio: Vec<u8>,
}

impl UpFrame {
    /// Encode (sans l'octet de type).
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(UP_HEADER_BYTES + self.audio.len());
        out.extend_from_slice(&self.seq.to_le_bytes());
        out.push(self.flags);
        out.extend_from_slice(&self.audio);
        out
    }

    /// Décode.
    ///
    /// # Errors
    /// [`VoiceError::Truncated`].
    pub fn decode(bytes: &[u8]) -> Result<Self, VoiceError> {
        let min = UP_HEADER_BYTES + ENCODED_FRAME_BYTES;
        if bytes.len() < min {
            return Err(VoiceError::Truncated {
                what: "trame de voix montante",
                expected: min,
                got: bytes.len(),
            });
        }
        Ok(Self {
            seq: u16::from_le_bytes([bytes[0], bytes[1]]),
            flags: bytes[2],
            audio: bytes[UP_HEADER_BYTES..min].to_vec(),
        })
    }
}

/// Trame reçue par un auditeur.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownFrame {
    /// Entité qui parle.
    pub speaker: u32,
    /// Numéro de trame de l'orateur.
    pub seq: u16,
    /// Comment l'auditeur l'entend.
    pub mode: VoiceMode,
    /// Gain 0–255 (= 0.0–1.0).
    pub gain: u8,
    /// Audio encodé (ADPCM).
    pub audio: Vec<u8>,
}

impl DownFrame {
    /// Gain linéaire (0.0 à 1.0).
    #[must_use]
    pub fn gain_f32(&self) -> f32 {
        f32::from(self.gain) / 255.0
    }

    /// Taille encodée (octets, sans l'octet de type).
    #[must_use]
    pub fn encoded_len(&self) -> usize {
        DOWN_HEADER_BYTES + self.audio.len()
    }

    /// Encode (sans l'octet de type).
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.encoded_len());
        out.extend_from_slice(&self.speaker.to_le_bytes());
        out.extend_from_slice(&self.seq.to_le_bytes());
        out.push(self.mode as u8);
        out.push(self.gain);
        out.extend_from_slice(&self.audio);
        out
    }

    /// Décode.
    ///
    /// # Errors
    /// [`VoiceError::Truncated`], [`VoiceError::UnknownMode`].
    pub fn decode(bytes: &[u8]) -> Result<Self, VoiceError> {
        let min = DOWN_HEADER_BYTES + ENCODED_FRAME_BYTES;
        if bytes.len() < min {
            return Err(VoiceError::Truncated {
                what: "trame de voix descendante",
                expected: min,
                got: bytes.len(),
            });
        }
        Ok(Self {
            speaker: u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            seq: u16::from_le_bytes([bytes[4], bytes[5]]),
            mode: VoiceMode::from_u8(bytes[6])?,
            gain: bytes[7],
            audio: bytes[DOWN_HEADER_BYTES..min].to_vec(),
        })
    }
}

/// Gain linéaire → octet.
#[must_use]
pub fn gain_to_u8(gain: f32) -> u8 {
    (gain.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_roundtrip() {
        let up = UpFrame {
            seq: 513,
            flags: FLAG_RADIO,
            audio: vec![7; ENCODED_FRAME_BYTES],
        };
        assert_eq!(UpFrame::decode(&up.encode()).unwrap(), up);
        let down = DownFrame {
            speaker: 70_000,
            seq: 9,
            mode: VoiceMode::Phone,
            gain: 128,
            audio: vec![3; ENCODED_FRAME_BYTES],
        };
        assert_eq!(DownFrame::decode(&down.encode()).unwrap(), down);
        assert_eq!(down.encoded_len(), 91);
        let mut bad = down.encode();
        bad[6] = 9;
        assert!(
            DownFrame::decode(&bad)
                .unwrap_err()
                .to_string()
                .contains("radio")
        );
        assert!(UpFrame::decode(&[1, 2]).is_err());
    }
}
