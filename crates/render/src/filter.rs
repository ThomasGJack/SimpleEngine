//! Filtrage des textures 2D : `nearest` (pixel art) ou `linear` (HD).

use std::fmt;
use std::str::FromStr;

use crate::RenderError;

/// Mode de filtrage d'une texture, tel qu'écrit dans un `.seproj` (`filter = "nearest"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TextureFilter {
    /// Pixels nets, sans lissage : pixel art.
    #[default]
    Nearest,
    /// Interpolation bilinéaire : images HD.
    Linear,
}

impl TextureFilter {
    /// Les deux modes, dans l'ordre de leur index interne.
    pub const ALL: [TextureFilter; 2] = [TextureFilter::Nearest, TextureFilter::Linear];

    /// Renvoie l'autre mode (bascule nearest ↔ linear).
    #[must_use]
    pub fn toggled(self) -> Self {
        match self {
            Self::Nearest => Self::Linear,
            Self::Linear => Self::Nearest,
        }
    }

    /// Nom tel qu'écrit dans les fichiers de configuration.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Nearest => "nearest",
            Self::Linear => "linear",
        }
    }

    pub(crate) fn index(self) -> usize {
        match self {
            Self::Nearest => 0,
            Self::Linear => 1,
        }
    }

    pub(crate) fn to_wgpu(self) -> wgpu::FilterMode {
        match self {
            Self::Nearest => wgpu::FilterMode::Nearest,
            Self::Linear => wgpu::FilterMode::Linear,
        }
    }
}

impl fmt::Display for TextureFilter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for TextureFilter {
    type Err = RenderError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "nearest" => Ok(Self::Nearest),
            "linear" => Ok(Self::Linear),
            _ => Err(RenderError::UnknownFilter(s.to_owned())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_config_values() {
        assert_eq!(
            "nearest".parse::<TextureFilter>().unwrap(),
            TextureFilter::Nearest
        );
        assert_eq!(
            " Linear ".parse::<TextureFilter>().unwrap(),
            TextureFilter::Linear
        );
    }

    #[test]
    fn unknown_value_lists_valid_ones() {
        let err = "bilinear".parse::<TextureFilter>().unwrap_err();
        assert!(err.to_string().contains("\"nearest\", \"linear\""));
    }

    #[test]
    fn toggle_and_display_round_trip() {
        for filter in TextureFilter::ALL {
            assert_eq!(filter.toggled().toggled(), filter);
            assert_eq!(filter.to_string().parse::<TextureFilter>().unwrap(), filter);
        }
        assert_ne!(TextureFilter::Nearest.toggled(), TextureFilter::Nearest);
    }
}
