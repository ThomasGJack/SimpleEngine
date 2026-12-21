//! Compression **zstd** des paquets (phase 35), avec un **dictionnaire intégré**.
//!
//! - Messages fiables : les messages JSON d'un tick (apparitions, mises à jour,
//!   disparitions) sont regroupés en un **lot** (une ligne JSON par message) puis
//!   compressés si le lot dépasse [`COMPRESS_THRESHOLD`] et que la compression gagne. Un
//!   lot compressé commence par le nombre magique zstd (`28 B5 2F FD`), impossible au début
//!   d'un JSON : le client reconnaît l'un ou l'autre sans changer de canal.
//! - Instantanés : ils sont déjà compacts ([`crate::packed`]) ; ils ne sont compressés
//!   (type [`KIND_COMPRESSED`]) que si zstd gagne au moins [`MIN_GAIN_PERCENT`] %.
//!
//! Le dictionnaire ([`DICTIONARY`]) est **entraîné** (phase 100) par `zstd` sur le vrai
//! trafic du serveur (apparitions et mises à jour 2D et 3D, correctifs, mobilier d'une ville,
//! combat, chat…) : `cargo run --release -p server --example train_net_dictionary` le
//! régénère dans `crates/net/data/reliable.zdict`. Même un petit message isolé se compresse
//! bien. Serveur et client utilisent le même ; le changer impose d'incrémenter
//! `PROTOCOL_VERSION`. L'ancien dictionnaire écrit à la main (phase 35) reste disponible
//! ([`LEGACY_DICTIONARY`]) pour comparer.

use zstd::bulk::{Compressor, Decompressor};
use zstd::zstd_safe::CParameter;

use crate::NetError;

/// Nombre magique d'une trame zstd.
pub const ZSTD_MAGIC: [u8; 4] = [0x28, 0xB5, 0x2F, 0xFD];
/// Type de paquet non fiable « instantané compressé » (suivi d'une trame zstd).
pub const KIND_COMPRESSED: u8 = 5;
/// Taille en dessous de laquelle on ne tente pas de compresser (octets).
pub const COMPRESS_THRESHOLD: usize = 96;
/// Gain minimal (en %) pour garder la version compressée d'un instantané.
pub const MIN_GAIN_PERCENT: usize = 5;
/// Taille maximale acceptée après décompression (protection contre les bombes).
pub const MAX_DECOMPRESSED: usize = 8 * 1024 * 1024;
/// Niveau zstd (1 : le plus rapide ; le serveur compresse pour 1000 clients par tick).
pub const LEVEL: i32 = 1;

/// Dictionnaire entraîné partagé par le serveur et le client (phase 100).
pub const DICTIONARY: &[u8] = include_bytes!("../data/reliable.zdict");

/// Dictionnaire brut écrit à la main de la phase 35 (comparaison seulement).
pub const LEGACY_DICTIONARY: &[u8] = concat!(
    r#"{"despawn":{"net_id":1}}"#,
    "\n",
    r#"{"update":{"net_id":12,"components":{"Sprite":{"image":"net/player_16.png","size":[1.0,1.0],"color":[1.0,1.0,1.0,1.0]}}}}"#,
    "\n",
    r#"{"update":{"net_id":7,"components":{"Health":{"current":100.0,"max":100.0}}}}"#,
    "\n",
    r#"{"spawn":{"net_id":104,"components":{"Name":"bot_0001","Sprite":{"image":"net/player_16.png","size":[1.0,1.0],"color":[0.75,0.75,0.8,1.0]},"Transform":{"translation":[-3.0,1.5],"rotation":0.0,"scale":[1.0,1.0]}}}}"#,
    "\n",
    r#"{"spawn":{"net_id":5,"components":{"Name":"Joueur","Sprite":{"image":"net/tile_16.png","size":[1.0,1.0],"color":[1.0,1.0,1.0,1.0]},"Transform":{"translation":[0.0,0.0],"rotation":0.0,"scale":[1.0,1.0]},"Health":{"current":100.0,"max":100.0}}}}"#,
    "\n",
    r#"{"spawn":{"net_id":1037,"components":{"Name":"bot_0937","Sprite":{"image":"net/player_16.png","size":[1.0,1.0],"color":[0.75,0.75,0.8,1.0]},"Transform":{"translation":[12.25,-30.5],"rotation":0.0,"scale":[1.0,1.0]}}}}"#,
    "\n",
    r#"{"combat":{"shooter":3,"seq":1,"target":4,"hit":true,"damage":25.0,"health_left":75.0,"killed":false,"rewind_ms":175.0,"reason":null}}"#,
)
.as_bytes();

fn io_err(what: &'static str) -> impl Fn(std::io::Error) -> NetError {
    move |e| NetError::Decode {
        what,
        reason: format!("zstd : {e}"),
    }
}

/// Compresseur + décompresseur zstd réutilisables (dictionnaire chargé une fois).
pub struct PacketCodec {
    compressor: Option<Compressor<'static>>,
    decompressor: Option<Decompressor<'static>>,
}

impl std::fmt::Debug for PacketCodec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PacketCodec")
            .field("ready", &self.compressor.is_some())
            .finish()
    }
}

impl Default for PacketCodec {
    fn default() -> Self {
        Self::new()
    }
}

impl PacketCodec {
    /// Prépare les contextes zstd. Si zstd ne peut pas s'initialiser (mémoire), le codec
    /// reste utilisable : il ne compresse plus rien et la décompression échoue proprement.
    #[must_use]
    pub fn new() -> Self {
        Self::with_dictionary(DICTIONARY)
    }

    /// Codec avec un autre dictionnaire (comparaisons, entraînement).
    #[must_use]
    pub fn with_dictionary(dictionary: &'static [u8]) -> Self {
        let compressor = Compressor::with_dictionary(LEVEL, dictionary)
            .and_then(|mut c| {
                c.set_parameter(CParameter::DictIdFlag(false))?;
                c.set_parameter(CParameter::ChecksumFlag(false))?;
                c.set_parameter(CParameter::ContentSizeFlag(true))?;
                Ok(c)
            })
            .ok();
        let decompressor = Decompressor::with_dictionary(dictionary).ok();
        Self {
            compressor,
            decompressor,
        }
    }

    /// Compresse `data` ; `None` si zstd est indisponible.
    pub fn compress(&mut self, data: &[u8]) -> Option<Vec<u8>> {
        self.compressor.as_mut()?.compress(data).ok()
    }

    /// Décompresse une trame zstd (au plus [`MAX_DECOMPRESSED`] octets).
    ///
    /// # Errors
    /// [`NetError::Decode`] : trame invalide ou trop grande.
    pub fn decompress(&mut self, frame: &[u8]) -> Result<Vec<u8>, NetError> {
        let Some(d) = self.decompressor.as_mut() else {
            return Err(NetError::Decode {
                what: "paquet compressé",
                reason: "zstd indisponible sur ce client".into(),
            });
        };
        d.decompress(frame, MAX_DECOMPRESSED)
            .map_err(io_err("paquet compressé"))
    }

    /// Regroupe des messages JSON fiables en un seul message (compressé si cela gagne).
    /// Renvoie `(message, octets avant compression)`.
    pub fn pack_reliable(&mut self, messages: &[Vec<u8>]) -> (Vec<u8>, usize) {
        let raw_len =
            messages.iter().map(Vec::len).sum::<usize>() + messages.len().saturating_sub(1);
        if messages.len() == 1 && raw_len < COMPRESS_THRESHOLD {
            return (messages[0].clone(), raw_len);
        }
        let mut batch = Vec::with_capacity(raw_len);
        for (i, m) in messages.iter().enumerate() {
            if i > 0 {
                batch.push(b'\n');
            }
            batch.extend_from_slice(m);
        }
        if raw_len >= COMPRESS_THRESHOLD
            && let Some(compressed) = self.compress(&batch)
            && compressed.len() < batch.len()
        {
            return (compressed, raw_len);
        }
        (batch, raw_len)
    }

    /// Sépare un message fiable reçu en messages JSON (décompresse si besoin).
    ///
    /// # Errors
    /// Trame zstd invalide.
    pub fn unpack_reliable(&mut self, bytes: &[u8]) -> Result<Vec<Vec<u8>>, NetError> {
        let owned;
        let text = if is_zstd_frame(bytes) {
            owned = self.decompress(bytes)?;
            &owned[..]
        } else {
            bytes
        };
        Ok(text
            .split(|b| *b == b'\n')
            .filter(|line| !line.is_empty())
            .map(<[u8]>::to_vec)
            .collect())
    }

    /// Compresse un instantané si le gain dépasse [`MIN_GAIN_PERCENT`] % (sinon le rend tel quel).
    pub fn pack_unreliable(&mut self, snapshot: Vec<u8>) -> Vec<u8> {
        if snapshot.len() < COMPRESS_THRESHOLD {
            return snapshot;
        }
        match self.compress(&snapshot) {
            Some(c) if (c.len() + 1) * 100 <= snapshot.len() * (100 - MIN_GAIN_PERCENT) => {
                let mut out = Vec::with_capacity(c.len() + 1);
                out.push(KIND_COMPRESSED);
                out.extend_from_slice(&c);
                out
            }
            _ => snapshot,
        }
    }

    /// Rend l'instantané contenu dans un paquet non fiable (décompressé si besoin).
    ///
    /// # Errors
    /// Trame zstd invalide.
    pub fn unpack_unreliable(&mut self, bytes: &[u8]) -> Result<Vec<u8>, NetError> {
        match bytes.split_first() {
            Some((&KIND_COMPRESSED, frame)) => self.decompress(frame),
            _ => Ok(bytes.to_vec()),
        }
    }
}

/// `true` si `bytes` commence par le nombre magique zstd.
#[must_use]
pub fn is_zstd_frame(bytes: &[u8]) -> bool {
    bytes.starts_with(&ZSTD_MAGIC)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spawn(i: u32) -> Vec<u8> {
        format!(
            r#"{{"spawn":{{"net_id":{},"components":{{"Name":"bot_{:04}","Sprite":{{"image":"net/player_16.png","size":[1.0,1.0],"color":[0.75,0.75,0.8,1.0]}},"Transform":{{"translation":[{}.5,-{}.25],"rotation":0.0,"scale":[1.0,1.0]}}}}}}}}"#,
            100 + i,
            i,
            i % 40,
            i % 33
        )
        .into_bytes()
    }

    #[test]
    fn reliable_batch_round_trip_and_ratio() {
        let mut codec = PacketCodec::new();
        let messages: Vec<Vec<u8>> = (0..20).map(spawn).collect();
        let (packed, raw) = codec.pack_reliable(&messages);
        assert!(is_zstd_frame(&packed));
        println!("20 apparitions : {raw} o → {} o", packed.len());
        assert!(packed.len() * 4 < raw, "ratio ≥ 4 attendu");
        assert_eq!(codec.unpack_reliable(&packed).unwrap(), messages);
        // Un seul message isolé profite aussi du dictionnaire.
        let one = spawn(3);
        let (p, _) = codec.pack_reliable(std::slice::from_ref(&one));
        assert!(p.len() * 2 < one.len(), "{} → {}", one.len(), p.len());
        assert_eq!(codec.unpack_reliable(&p).unwrap(), vec![one]);
        // Petit message : JSON brut, lisible.
        let small = br#"{"despawn":{"net_id":4}}"#.to_vec();
        let (p, _) = codec.pack_reliable(std::slice::from_ref(&small));
        assert_eq!(p, small);
        assert_eq!(codec.unpack_reliable(&p).unwrap(), vec![small]);
    }

    fn spawn_3d(i: u32) -> Vec<u8> {
        format!(
            r#"{{"spawn":{{"net_id":{},"components":{{"Animator":{{"clip":"repos","speed":1.0,"looping":true}},"Model3d":{{"model":"models/personnage.glb","tint":[0.8,0.75,0.7,1.0]}},"Name":"bot_{:04}","Transform3d":{{"translation":[{}.25,0.0,-{}.5],"rotation":[0.0,{}.0,0.0],"scale":[1.0,1.0,1.0]}}}}}}}}"#,
            1000 + i,
            i,
            i % 90,
            i % 70,
            i * 7 % 360
        )
        .into_bytes()
    }

    #[test]
    fn trained_dictionary_beats_handwritten() {
        // Phase 100 : sur des apparitions 3D (avatars animés), que le dictionnaire écrit à la
        // main en phase 35 ne connaissait pas, le dictionnaire entraîné gagne nettement.
        let mut trained = PacketCodec::new();
        let mut legacy = PacketCodec::with_dictionary(LEGACY_DICTIONARY);
        let one = vec![spawn_3d(11)];
        let lot: Vec<Vec<u8>> = (40..50).map(spawn_3d).collect();
        for messages in [&one, &lot] {
            let (t, raw) = trained.pack_reliable(messages);
            let (l, _) = legacy.pack_reliable(messages);
            println!("{raw} o : entraîné {} o, phase 35 {} o", t.len(), l.len());
            assert!(t.len() * 10 < l.len() * 9, "{} vs {}", t.len(), l.len());
            assert_eq!(trained.unpack_reliable(&t).unwrap(), *messages);
        }
    }

    #[test]
    fn corrupt_frame_is_an_error() {
        let mut codec = PacketCodec::new();
        let mut bad = ZSTD_MAGIC.to_vec();
        bad.extend_from_slice(&[1, 2, 3, 4, 5]);
        let err = codec.unpack_reliable(&bad).unwrap_err().to_string();
        assert!(err.contains("zstd"), "{err}");
        assert!(codec.unpack_unreliable(&[KIND_COMPRESSED, 9, 9]).is_err());
        assert_eq!(codec.unpack_unreliable(&[4, 2, 1]).unwrap(), vec![4, 2, 1]);
    }
}
