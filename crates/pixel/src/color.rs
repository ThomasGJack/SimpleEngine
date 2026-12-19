//! Couleur RGBA 8 bits, écrite en hexadécimal dans les fichiers (`"#ff8800"`, `"#ff880080"`).

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::PixelError;

/// Couleur RGBA non prémultipliée.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, PartialOrd, Ord)]
pub struct Rgba(pub [u8; 4]);

impl Rgba {
    /// Transparent (toujours `#00000000`, quelle que soit la couleur d'origine).
    pub const TRANSPARENT: Self = Self([0, 0, 0, 0]);
    /// Noir opaque.
    pub const BLACK: Self = Self([0, 0, 0, 255]);
    /// Blanc opaque.
    pub const WHITE: Self = Self([255, 255, 255, 255]);

    /// Couleur opaque.
    #[must_use]
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self([r, g, b, 255])
    }

    /// Alpha (0 = transparent).
    #[must_use]
    pub const fn alpha(self) -> u8 {
        self.0[3]
    }

    /// Ramène toute couleur d'alpha nul à [`Rgba::TRANSPARENT`].
    #[must_use]
    pub const fn normalized(self) -> Self {
        if self.0[3] == 0 {
            Self::TRANSPARENT
        } else {
            self
        }
    }

    /// Lit `#rgb`, `#rrggbb`, `#rrggbbaa` (le `#` est facultatif) ou `transparent`.
    ///
    /// # Errors
    /// [`PixelError::BadColor`].
    pub fn parse(text: &str) -> Result<Self, PixelError> {
        let t = text.trim();
        if t.eq_ignore_ascii_case("transparent") || t.eq_ignore_ascii_case("none") {
            return Ok(Self::TRANSPARENT);
        }
        let hex = t.strip_prefix('#').unwrap_or(t);
        let bad = || PixelError::BadColor(text.to_owned());
        if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(bad());
        }
        let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).map_err(|_| bad());
        let color = match hex.len() {
            3 => {
                let nib = |i: usize| {
                    u8::from_str_radix(&hex[i..=i], 16)
                        .map(|v| v * 17)
                        .map_err(|_| bad())
                };
                Self([nib(0)?, nib(1)?, nib(2)?, 255])
            }
            6 => Self([byte(0)?, byte(2)?, byte(4)?, 255]),
            8 => Self([byte(0)?, byte(2)?, byte(4)?, byte(6)?]),
            _ => return Err(bad()),
        };
        Ok(color.normalized())
    }

    /// `#rrggbb` si opaque, `#rrggbbaa` sinon.
    #[must_use]
    pub fn to_hex(self) -> String {
        let [r, g, b, a] = self.0;
        if a == 255 {
            format!("#{r:02x}{g:02x}{b:02x}")
        } else {
            format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
        }
    }

    /// `self` posé sur `below` avec une opacité supplémentaire `opacity` (0–255).
    #[must_use]
    pub fn over(self, below: Self, opacity: u8) -> Self {
        let sa = u32::from(self.0[3]) * u32::from(opacity) / 255;
        if sa == 0 {
            return below;
        }
        let da = u32::from(below.0[3]);
        let out_a = sa + da * (255 - sa) / 255;
        if out_a == 0 {
            return Self::TRANSPARENT;
        }
        let mut out = [0u8; 4];
        for (i, slot) in out.iter_mut().take(3).enumerate() {
            let s = u32::from(self.0[i]) * sa;
            let d = u32::from(below.0[i]) * da * (255 - sa) / 255;
            *slot = u8::try_from((s + d) / out_a).unwrap_or(255);
        }
        out[3] = u8::try_from(out_a).unwrap_or(255);
        Self(out)
    }
}

impl std::fmt::Display for Rgba {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_hex())
    }
}

impl std::str::FromStr for Rgba {
    type Err = PixelError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl Serialize for Rgba {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for Rgba {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_format() {
        assert_eq!(Rgba::parse("#ff8800").unwrap(), Rgba::rgb(255, 136, 0));
        assert_eq!(Rgba::parse("f80").unwrap(), Rgba::rgb(255, 136, 0));
        assert_eq!(Rgba::parse("#ff880080").unwrap().to_hex(), "#ff880080");
        assert_eq!(Rgba::parse("#12345600").unwrap(), Rgba::TRANSPARENT);
        assert_eq!(Rgba::parse("transparent").unwrap(), Rgba::TRANSPARENT);
        let err = Rgba::parse("rouge").unwrap_err().to_string();
        assert!(err.contains("rouge") && err.contains("#rrggbb"), "{err}");
    }

    #[test]
    fn blending() {
        let red = Rgba::rgb(255, 0, 0);
        assert_eq!(red.over(Rgba::WHITE, 255), red);
        assert_eq!(Rgba::TRANSPARENT.over(red, 255), red);
        let half = red.over(Rgba::WHITE, 128);
        assert_eq!(half.0[3], 255);
        assert!(half.0[1] > 100 && half.0[1] < 140, "{half:?}");
        assert_eq!(red.over(Rgba::TRANSPARENT, 255), red);
    }
}
