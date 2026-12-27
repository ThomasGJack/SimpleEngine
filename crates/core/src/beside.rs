//! Travail confié à un fil à côté du jeu.
//!
//! Une page web n'a qu'un fil (phase 214) : le travail y est fait sur-le-champ, et son résultat
//! attend d'être repris au même endroit que sur PC.

use std::io;

/// Travail en cours ou fini.
#[cfg(not(target_arch = "wasm32"))]
pub struct Job<T>(std::thread::JoinHandle<T>);

/// Travail fini.
#[cfg(target_arch = "wasm32")]
pub struct Job<T>(T);

/// Lance `work` sur un fil nommé `name`.
///
/// # Errors
/// Le système ne donne plus de fil.
#[cfg(not(target_arch = "wasm32"))]
pub fn spawn<T: Send + 'static>(
    name: &str,
    work: impl FnOnce() -> T + Send + 'static,
) -> io::Result<Job<T>> {
    std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(work)
        .map(Job)
}

/// Fait `work` tout de suite.
///
/// # Errors
/// Aucune : même signature que sur PC.
#[cfg(target_arch = "wasm32")]
#[allow(clippy::unnecessary_wraps)]
pub fn spawn<T>(_name: &str, work: impl FnOnce() -> T) -> io::Result<Job<T>> {
    Ok(Job(work()))
}

/// Numéro de ce programme, pour nommer un fichier temporaire. Une page n'en a pas, et le demander
/// l'arrêterait.
#[must_use]
pub fn process_number() -> u32 {
    #[cfg(not(target_arch = "wasm32"))]
    return std::process::id();
    #[cfg(target_arch = "wasm32")]
    0
}

impl<T> Job<T> {
    /// Le résultat est prêt : [`Self::join`] n'attend pas.
    pub fn is_finished(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        return self.0.is_finished();
        #[cfg(target_arch = "wasm32")]
        true
    }

    /// Résultat, attendu s'il le faut.
    ///
    /// # Errors
    /// Le travail s'est arrêté net.
    #[cfg_attr(target_arch = "wasm32", allow(clippy::unnecessary_wraps))]
    pub fn join(self) -> std::thread::Result<T> {
        #[cfg(not(target_arch = "wasm32"))]
        return self.0.join();
        #[cfg(target_arch = "wasm32")]
        Ok(self.0)
    }
}
