//! Bibliothèques du système sans lesquelles aucune fenêtre ne s'ouvre sous Linux.
//!
//! `winit` les charge au démarrage et s'arrête net, en anglais, quand il en manque une. On les
//! cherche donc avant lui, pour dire laquelle installer et avec quelle commande.

/// Bibliothèque du système absente, et ses paquets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error(
    "il manque la bibliothèque système « {file} », sans laquelle aucune fenêtre ne s'ouvre. \
     Installe-la, puis relance : `sudo apt install {debian}` (Debian, Ubuntu, Mint), \
     `sudo dnf install {fedora}` (Fedora) ou `sudo pacman -S {fedora}` (Arch, SteamOS)"
)]
pub struct MissingLibrary {
    /// Fichier cherché.
    pub file: &'static str,
    /// Paquet de Debian et de ses dérivées.
    pub debian: &'static str,
    /// Paquet de Fedora et d'Arch.
    pub fedora: &'static str,
}

/// Clavier, sous Wayland et X11.
#[cfg(any(target_os = "linux", test))]
const KEYBOARD: MissingLibrary = MissingLibrary {
    file: "libxkbcommon.so.0",
    debian: "libxkbcommon0",
    fedora: "libxkbcommon",
};

/// Clavier, sous X11 seulement.
#[cfg(any(target_os = "linux", test))]
const KEYBOARD_X11: MissingLibrary = MissingLibrary {
    file: "libxkbcommon-x11.so.0",
    debian: "libxkbcommon-x11-0",
    fedora: "libxkbcommon-x11",
};

/// Première bibliothèque absente ; `wayland` : la fenêtre s'ouvrira sous Wayland.
#[cfg(any(target_os = "linux", test))]
fn first_missing(wayland: bool, keyboard: bool, keyboard_x11: bool) -> Option<MissingLibrary> {
    if !keyboard {
        Some(KEYBOARD)
    } else if !wayland && !keyboard_x11 {
        Some(KEYBOARD_X11)
    } else {
        None
    }
}

/// À appeler avant d'ouvrir une fenêtre. Ne fait rien hors de Linux.
///
/// # Errors
/// [`MissingLibrary`] s'il manque une bibliothèque du système.
pub fn check_window_libraries() -> Result<(), MissingLibrary> {
    #[cfg(target_os = "linux")]
    {
        // Même choix que `winit` : Wayland s'il est là, sinon X11.
        let set = |name: &str| std::env::var_os(name).is_some_and(|v| !v.is_empty());
        let wayland = set("WAYLAND_DISPLAY") || set("WAYLAND_SOCKET");
        // Sans écran du tout, `winit` a son propre message.
        if !wayland && !set("DISPLAY") {
            return Ok(());
        }
        let missing = first_missing(
            wayland,
            xkbcommon_dl::xkbcommon_option().is_some(),
            wayland || xkbcommon_dl::x11::xkbcommon_x11_option().is_some(),
        );
        if let Some(missing) = missing {
            return Err(missing);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_message_names_the_library_and_the_command() {
        assert_eq!(first_missing(false, true, true), None);
        assert_eq!(first_missing(true, true, false), None);
        assert_eq!(first_missing(true, false, false), Some(KEYBOARD));
        let text = first_missing(false, true, false).unwrap().to_string();
        assert!(text.contains("libxkbcommon-x11.so.0"), "{text}");
        assert!(
            text.contains("sudo apt install libxkbcommon-x11-0`"),
            "{text}"
        );
    }
}
