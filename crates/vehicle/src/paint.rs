//! Couleurs nommées des véhicules, en français et en anglais, accordées ou non.

/// Couleurs nommées.
pub const COLORS: [(&str, &str); 23] = [
    ("rouge", "#c8161d"),
    ("red", "#c8161d"),
    ("bleu", "#1f5fd0"),
    ("blue", "#1f5fd0"),
    ("vert", "#1c9b57"),
    ("green", "#1c9b57"),
    ("jaune", "#f2b01e"),
    ("yellow", "#f2b01e"),
    ("orange", "#ef6c12"),
    ("violet", "#7a35c4"),
    ("purple", "#7a35c4"),
    ("rose", "#e0559a"),
    ("pink", "#e0559a"),
    ("noir", "#17191d"),
    ("black", "#17191d"),
    ("blanc", "#f4f4f2"),
    ("white", "#f4f4f2"),
    ("gris", "#8a939c"),
    ("grey", "#8a939c"),
    ("gray", "#8a939c"),
    ("marron", "#6b3f1d"),
    ("brown", "#6b3f1d"),
    ("turquoise", "#2aa7a0"),
];

/// Couleur nommée par un mot en minuscules, accordé ou non (« noire », « blanches »,
/// « violette »). « vertigineux » n'en est pas une.
#[must_use]
pub fn color_word(word: &str) -> Option<&'static str> {
    COLORS.iter().find_map(|(name, hex)| {
        let end = word.strip_prefix(name)?;
        ["", "s", "e", "es", "he", "hes", "te", "tes"]
            .contains(&end)
            .then_some(*hex)
    })
}

/// Couleur `#rrggbb` d'un nom (« rouge ») ou d'une valeur déjà écrite ainsi.
///
/// # Errors
/// Couleur inconnue, avec la liste des noms.
pub fn color_of(text: &str) -> Result<String, String> {
    let text = text.trim().to_lowercase();
    if parse_color(&text).is_some() {
        return Ok(text);
    }
    color_word(&text).map(str::to_owned).ok_or_else(|| {
        format!(
            "couleur « {text} » inconnue ; écrire #rrggbb ou : {}",
            COLORS.map(|c| c.0).join(", ")
        )
    })
}

/// Octets rouge, vert et bleu de `#rrggbb`.
#[must_use]
pub fn parse_color(text: &str) -> Option<[u8; 3]> {
    let hex = text.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}

/// Couleur linéaire d'un matériau (glTF) pour un octet sRGB.
#[must_use]
pub fn linear(byte: u8) -> f32 {
    let c = f32::from(byte) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_agree_and_errors_list_them() {
        assert_eq!(color_word("blanches"), Some("#f4f4f2"));
        assert_eq!(color_word("vertigineux"), None);
        assert_eq!(color_of(" #A0b0C0 ").unwrap(), "#a0b0c0");
        assert!(color_of("#12345g").unwrap_err().contains("rouge"));
        assert!((linear(255) - 1.0).abs() < 1e-6);
    }
}
