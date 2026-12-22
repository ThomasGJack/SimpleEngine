//! Détection de l'appareil (phase 61) : système (Windows, Linux, macOS, Android), Steam Deck
//! et téléphone, puis
//! profil recommandé (taille de fenêtre, échelle du texte, manette d'abord, préréglage de rendu).
//!
//! La détection lit seulement des sources sans effet de bord, réunies dans [`DeviceProbe`]
//! pour être testable :
//! - variable `SE_DEVICE` (`steam_deck`, `mobile` ou `desktop`) : force un profil (tests, IA) ;
//! - variable `SteamDeck=1`, posée par Steam sur le Deck ;
//! - `/etc/os-release` (`ID=steamos`) ;
//! - DMI : fabricant `Valve`, produit `Jupiter` (LCD) ou `Galileo` (OLED).

use serde::Serialize;

/// Système d'exploitation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Os {
    /// Windows.
    Windows,
    /// Linux (dont SteamOS).
    Linux,
    /// macOS.
    MacOs,
    /// Android (phase 147).
    Android,
    /// iOS (phase 147).
    Ios,
    /// Autre système (non pris en charge officiellement).
    Other,
}

impl Os {
    /// Système de la machine actuelle.
    #[must_use]
    pub fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else if cfg!(target_os = "linux") {
            Self::Linux
        } else if cfg!(target_os = "android") {
            Self::Android
        } else if cfg!(target_os = "ios") {
            Self::Ios
        } else {
            Self::Other
        }
    }

    /// Nom court : `windows`, `linux`, `macos`, `android`, `ios`, `other`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Windows => "windows",
            Self::Linux => "linux",
            Self::MacOs => "macos",
            Self::Android => "android",
            Self::Ios => "ios",
            Self::Other => "other",
        }
    }
}

/// Sources lues pour détecter l'appareil.
#[derive(Debug, Clone, Default)]
pub struct DeviceProbe {
    /// Système.
    pub os: Option<Os>,
    /// Valeur de `SE_DEVICE`.
    pub forced: Option<String>,
    /// Valeur de `SteamDeck`.
    pub steam_deck_env: Option<String>,
    /// Contenu de `/etc/os-release`.
    pub os_release: Option<String>,
    /// `/sys/devices/virtual/dmi/id/board_vendor` (ou `sys_vendor`).
    pub vendor: Option<String>,
    /// `/sys/devices/virtual/dmi/id/product_name` (ou `board_name`).
    pub product: Option<String>,
}

impl DeviceProbe {
    /// Lit les sources de la machine actuelle.
    #[must_use]
    pub fn current() -> Self {
        let env = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
        let read = |path: &str| {
            std::fs::read_to_string(path)
                .ok()
                .map(|s| s.trim().to_owned())
        };
        let linux = cfg!(target_os = "linux");
        let dmi = |a: &str, b: &str| {
            if linux {
                read(&format!("/sys/devices/virtual/dmi/id/{a}"))
                    .or_else(|| read(&format!("/sys/devices/virtual/dmi/id/{b}")))
            } else {
                None
            }
        };
        Self {
            os: Some(Os::current()),
            forced: env("SE_DEVICE"),
            steam_deck_env: env("SteamDeck"),
            os_release: if linux { read("/etc/os-release") } else { None },
            vendor: dmi("board_vendor", "sys_vendor"),
            product: dmi("product_name", "board_name"),
        }
    }
}

/// Appareil détecté.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeviceInfo {
    /// Système.
    pub os: Os,
    /// `true` sur un Steam Deck (ou profil forcé).
    pub steam_deck: bool,
    /// `true` sous SteamOS (Deck, ou SteamOS sur une autre machine).
    pub steam_os: bool,
    /// `true` sur un téléphone ou une tablette (ou profil forcé).
    pub mobile: bool,
    /// Ce qui a décidé (lisible par l'IA).
    pub reason: String,
}

/// Modèles de Steam Deck reconnus par la DMI.
const DECK_PRODUCTS: [&str; 2] = ["Jupiter", "Galileo"];

/// Détecte l'appareil à partir des sources.
#[must_use]
pub fn detect(probe: &DeviceProbe) -> DeviceInfo {
    let os = probe.os.unwrap_or_else(Os::current);
    let steam_os = probe.os_release.as_deref().is_some_and(|text| {
        text.lines()
            .filter_map(|l| l.strip_prefix("ID="))
            .any(|id| id.trim_matches('"') == "steamos")
    });
    let info = |steam_deck: bool, reason: String| DeviceInfo {
        os,
        steam_deck,
        steam_os,
        mobile: !steam_deck && matches!(os, Os::Android | Os::Ios),
        reason,
    };
    match probe.forced.as_deref() {
        Some("steam_deck") => return info(true, "profil forcé par SE_DEVICE=steam_deck".into()),
        Some("mobile") => {
            return DeviceInfo {
                mobile: true,
                ..info(false, "profil forcé par SE_DEVICE=mobile".into())
            };
        }
        Some("desktop") => return info(false, "profil forcé par SE_DEVICE=desktop".into()),
        _ => {}
    }
    if probe.steam_deck_env.as_deref() == Some("1") {
        return info(true, "variable SteamDeck=1 posée par Steam".into());
    }
    let valve = probe
        .vendor
        .as_deref()
        .is_some_and(|v| v.eq_ignore_ascii_case("valve"));
    if let Some(product) = probe.product.as_deref()
        && valve
        && DECK_PRODUCTS
            .iter()
            .any(|p| p.eq_ignore_ascii_case(product))
    {
        return info(true, format!("matériel Valve « {product} »"));
    }
    let reason = match (probe.forced.as_deref(), steam_os) {
        (Some(other), _) => format!(
            "SE_DEVICE=« {other} » inconnu (valeurs : steam_deck, mobile, desktop) ; ordinateur {}",
            os.name()
        ),
        (None, _) if matches!(os, Os::Android | Os::Ios) => {
            format!("téléphone ou tablette {}", os.name())
        }
        (None, true) => "SteamOS hors Steam Deck".to_owned(),
        (None, false) => format!("ordinateur {}", os.name()),
    };
    info(false, reason)
}

/// Profil d'affichage et de contrôle recommandé pour un appareil.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DeviceProfile {
    /// Nom : `desktop`, `steam_deck` ou `mobile`.
    pub name: &'static str,
    /// Taille de fenêtre en pixels physiques.
    pub width: u32,
    /// Hauteur de fenêtre.
    pub height: u32,
    /// Plein écran (sans bordure).
    pub fullscreen: bool,
    /// Échelle minimale du texte de l'UI (1.0 = taille prévue en 720p).
    pub min_text_scale: f32,
    /// Menus pensés pour la manette (focus visible, pas de souris requise).
    pub gamepad_first: bool,
    /// Préréglage de rendu conseillé (`bas`, `moyen`, `haut`, `ultra`).
    pub render_preset: &'static str,
    /// Limite d'images par seconde conseillée (`None` : libre, vsync).
    pub fps_cap: Option<u32>,
}

/// Résolution de l'écran du Steam Deck (LCD et OLED).
pub const STEAM_DECK_RESOLUTION: (u32, u32) = (1280, 800);

impl DeviceProfile {
    /// Ordinateur de bureau.
    #[must_use]
    pub fn desktop() -> Self {
        Self {
            name: "desktop",
            width: 1280,
            height: 720,
            fullscreen: false,
            min_text_scale: 1.0,
            gamepad_first: false,
            render_preset: "haut",
            fps_cap: None,
        }
    }

    /// Steam Deck : écran 7" 1280×800, manette intégrée, APU modeste.
    #[must_use]
    pub fn steam_deck() -> Self {
        Self {
            name: "steam_deck",
            width: STEAM_DECK_RESOLUTION.0,
            height: STEAM_DECK_RESOLUTION.1,
            fullscreen: true,
            // Texte lisible à 30 cm sur 7" : au moins 1,25× la taille prévue en 720p.
            min_text_scale: 1.25,
            gamepad_first: true,
            render_preset: "bas",
            fps_cap: Some(60),
        }
    }

    /// Téléphone ou tablette : plein écran, commandes tactiles, texte agrandi.
    #[must_use]
    pub fn mobile() -> Self {
        Self {
            name: "mobile",
            width: 1280,
            height: 720,
            fullscreen: true,
            min_text_scale: 1.4,
            gamepad_first: false,
            render_preset: "bas",
            fps_cap: Some(60),
        }
    }

    /// Profil de l'appareil détecté.
    #[must_use]
    pub fn for_device(device: &DeviceInfo) -> Self {
        if device.steam_deck {
            Self::steam_deck()
        } else if device.mobile {
            Self::mobile()
        } else {
            Self::desktop()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn linux() -> DeviceProbe {
        DeviceProbe {
            os: Some(Os::Linux),
            ..DeviceProbe::default()
        }
    }

    #[test]
    fn desktop_by_default() {
        let d = detect(&linux());
        assert!(!d.steam_deck && !d.steam_os);
        assert_eq!(DeviceProfile::for_device(&d).name, "desktop");
    }

    #[test]
    fn deck_by_env_dmi_or_forced() {
        let env = DeviceProbe {
            steam_deck_env: Some("1".into()),
            ..linux()
        };
        assert!(detect(&env).steam_deck);
        let dmi = DeviceProbe {
            vendor: Some("Valve".into()),
            product: Some("Galileo".into()),
            os_release: Some("NAME=\"SteamOS\"\nID=steamos\n".into()),
            ..linux()
        };
        let d = detect(&dmi);
        assert!(d.steam_deck && d.steam_os, "{d:?}");
        assert!(d.reason.contains("Galileo"));
        let p = DeviceProfile::for_device(&d);
        assert_eq!((p.width, p.height), STEAM_DECK_RESOLUTION);
        assert!(p.gamepad_first && p.fullscreen);
        let forced = DeviceProbe {
            forced: Some("steam_deck".into()),
            os: Some(Os::Windows),
            ..DeviceProbe::default()
        };
        assert!(detect(&forced).steam_deck);
    }

    #[test]
    fn phones_get_the_mobile_profile() {
        let phone = DeviceProbe {
            os: Some(Os::Android),
            ..DeviceProbe::default()
        };
        let forced = DeviceProbe {
            forced: Some("mobile".into()),
            ..linux()
        };
        for probe in [phone, forced] {
            let d = detect(&probe);
            assert!(d.mobile && !d.steam_deck, "{d:?}");
            assert_eq!(DeviceProfile::for_device(&d).name, "mobile");
        }
    }

    #[test]
    fn steamos_without_deck_and_bad_override() {
        let probe = DeviceProbe {
            os_release: Some("ID=steamos".into()),
            vendor: Some("Valve".into()),
            product: Some("Autre".into()),
            ..linux()
        };
        let d = detect(&probe);
        assert!(!d.steam_deck && d.steam_os);
        let bad = DeviceProbe {
            forced: Some("console".into()),
            ..linux()
        };
        assert!(detect(&bad).reason.contains("steam_deck, mobile, desktop"));
    }
}
