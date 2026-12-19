//! Sérialisation du contenu de [`crate::Command::WriteFile`] : texte lisible quand c'est de
//! l'UTF-8 (`{"text": "…"}`), base64 sinon (`{"base64": "…"}`, images PNG).

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
enum Repr {
    Text(String),
    Base64(String),
}

#[allow(clippy::ref_option)]
pub(crate) fn serialize<S: Serializer>(
    value: &Option<Vec<u8>>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let repr = value
        .as_ref()
        .map(|bytes| match std::str::from_utf8(bytes) {
            Ok(text) => Repr::Text(text.to_owned()),
            Err(_) => Repr::Base64(STANDARD.encode(bytes)),
        });
    repr.serialize(serializer)
}

pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Vec<u8>>, D::Error> {
    match Option::<Repr>::deserialize(deserializer)? {
        None => Ok(None),
        Some(Repr::Text(text)) => Ok(Some(text.into_bytes())),
        Some(Repr::Base64(data)) => STANDARD
            .decode(data)
            .map(Some)
            .map_err(|e| serde::de::Error::custom(format!("base64 invalide : {e}"))),
    }
}
