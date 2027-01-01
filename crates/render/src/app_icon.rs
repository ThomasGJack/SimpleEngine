//! Logo du moteur sur les fenêtres : barre de titre, barre des tâches, changement de fenêtre.

use winit::window::{Icon, WindowAttributes};

/// Coin de la fenêtre sous Windows (16 points, soit 32 pixels sur un écran à 200 %).
#[cfg(any(windows, test))]
const SMALL: &[u8] = include_bytes!("../../../assets/branding/png/icone_tuile/icone_tuile_32.png");
/// Barre des tâches.
const LARGE: &[u8] = include_bytes!("../../../assets/branding/png/icone_tuile/icone_tuile_64.png");

/// Donne le logo SimpleEngine à une fenêtre. Sans cela, Windows affiche son icône de programme
/// inconnu, même si l'exécutable contient la bonne. macOS et Wayland prennent l'icône de
/// l'application installée.
///
/// Créer la fenêtre cachée (`with_visible(false)`), puis la montrer : `winit` pose l'icône après
/// la création, et la barre des tâches de Windows garde l'icône blanche d'une fenêtre déjà visible.
pub fn with_app_icon(attributes: WindowAttributes) -> WindowAttributes {
    #[cfg(windows)]
    {
        use winit::platform::windows::WindowAttributesExtWindows;
        attributes
            .with_window_icon(decode(SMALL))
            .with_taskbar_icon(decode(LARGE))
    }
    #[cfg(not(windows))]
    attributes.with_window_icon(decode(LARGE))
}

/// `None` si l'image est illisible : une icône ne doit jamais empêcher d'ouvrir la fenêtre.
fn decode(png: &[u8]) -> Option<Icon> {
    let image = image::load_from_memory(png).ok()?.into_rgba8();
    let (width, height) = image.dimensions();
    Icon::from_rgba(image.into_raw(), width, height).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_icons_are_readable() {
        assert!(decode(SMALL).is_some());
        assert!(decode(LARGE).is_some());
        assert!(
            with_app_icon(WindowAttributes::default())
                .window_icon
                .is_some()
        );
    }

    #[test]
    fn unreadable_icon_is_ignored() {
        assert!(decode(b"pas une image").is_none());
    }
}
