//! Presse-papiers du système : copier le lien d'une invitation, le coller dans un champ.

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
mod system {
    use std::sync::{Mutex, PoisonError};

    use arboard::Clipboard;

    /// Sous Linux, le texte copié disparaît avec le programme qui le tient : il reste ouvert.
    static OPEN: Mutex<Option<Clipboard>> = Mutex::new(None);

    pub(super) fn with<T>(
        job: impl FnOnce(&mut Clipboard) -> Result<T, arboard::Error>,
    ) -> Result<T, String> {
        let mut open = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
        let clipboard = match &mut *open {
            Some(clipboard) => clipboard,
            empty => empty.insert(Clipboard::new().map_err(|e| e.to_string())?),
        };
        job(clipboard).map_err(|e| e.to_string())
    }
}

/// Met `text` dans le presse-papiers.
///
/// # Errors
/// Presse-papiers absent (téléphone, page web, machine sans écran) ou pris par un autre programme.
pub fn copy(text: &str) -> Result<(), String> {
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    return system::with(|c| c.set_text(text));
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    Err(format!(
        "pas de presse-papiers ici ({} caractères)",
        text.chars().count()
    ))
}

/// Texte du presse-papiers. `None` : vide, illisible, ou autre chose que du texte.
#[must_use]
pub fn paste() -> Option<String> {
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    return system::with(|c| c.get_text())
        .ok()
        .filter(|t| !t.is_empty());
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    None
}
