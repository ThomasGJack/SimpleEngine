//! Rang des fils : l'image en cours passe avant les chargements.
//!
//! Windows partage le processeur entre tous les fils prêts. Un décodage d'image ou un shader en
//! préparation pouvait donc prendre la place du fil qui dessine, et l'image arrivait en retard.
//! Les fils du jeu montent d'un cran, ceux des chargements descendent d'un cran : ils gardent
//! tout le temps que le jeu laisse libre.
//!
//! Ailleurs que sous Windows, rien ne change : monter y demande des droits d'administrateur.
//! `SE_FILS=egaux` coupe ce rangement, pour comparer.

#[cfg(windows)]
use std::sync::OnceLock;
#[cfg(windows)]
use std::sync::atomic::{AtomicBool, Ordering};

/// Ce programme montre un jeu : ses fils de calcul suivent le rang de l'image.
#[cfg(windows)]
static PLAYING: AtomicBool = AtomicBool::new(false);

/// Le fil courant fait avancer ou dessine un jeu à l'écran.
pub fn game() {
    #[cfg(windows)]
    {
        PLAYING.store(true, Ordering::Relaxed);
        rank(thread_priority::WinAPIThreadPriority::AboveNormal);
    }
}

/// Le fil courant aide à calculer l'image ou le tick : le fil du jeu l'attend, il a le même rang
/// que lui. Sans jeu à l'écran (serveur, outil), il garde le rang ordinaire.
pub fn helper() {
    #[cfg(windows)]
    if PLAYING.load(Ordering::Relaxed) {
        rank(thread_priority::WinAPIThreadPriority::AboveNormal);
    }
}

/// Le fil courant prépare quelque chose que le jeu n'attend pas tout de suite.
pub fn background() {
    #[cfg(windows)]
    rank(thread_priority::WinAPIThreadPriority::BelowNormal);
}

/// Un refus du système laisse le rang ordinaire : le jeu marche comme avant.
#[cfg(windows)]
fn rank(priority: thread_priority::WinAPIThreadPriority) {
    static EQUAL: OnceLock<bool> = OnceLock::new();
    if *EQUAL.get_or_init(|| std::env::var_os("SE_FILS").is_some_and(|v| v == "egaux")) {
        return;
    }
    let _ =
        thread_priority::set_winapi_thread_priority(thread_priority::thread_native_id(), priority);
}

#[cfg(all(test, windows))]
mod tests {
    use thread_priority::{ThreadPriority, WinAPIThreadPriority, get_current_thread_priority};

    fn rank_after(change: fn()) -> ThreadPriority {
        std::thread::spawn(move || {
            change();
            get_current_thread_priority().unwrap()
        })
        .join()
        .unwrap()
    }

    fn named(priority: WinAPIThreadPriority) -> ThreadPriority {
        ThreadPriority::Os(priority.into())
    }

    /// Un seul essai : les deux moitiés partagent l'état du programme.
    #[test]
    fn the_game_passes_before_its_loading() {
        let ordinary = rank_after(super::helper);
        assert_eq!(
            rank_after(super::background),
            named(WinAPIThreadPriority::BelowNormal)
        );
        assert_eq!(
            rank_after(super::game),
            named(WinAPIThreadPriority::AboveNormal)
        );
        assert_ne!(rank_after(super::helper), ordinary);
    }
}
