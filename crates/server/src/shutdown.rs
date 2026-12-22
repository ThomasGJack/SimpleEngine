//! Arrêt propre du serveur sur signal du système.
//!
//! Ctrl+C, `docker stop`, `systemctl stop` ou `kill` envoient SIGINT / SIGTERM (sous Windows :
//! Ctrl+C, Ctrl+Pause ou fermeture de la console). Sans gestionnaire, le processus est tué
//! net et la dernière sauvegarde des joueurs et du monde est perdue. [`StopSignal::install`]
//! lance un petit fil qui attend ces signaux et lève un drapeau : la boucle de jeu le lit à
//! chaque tour, sort proprement et enregistre tout. Un second signal force l'arrêt immédiat
//! (code 130), pour ne jamais rester bloqué.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

/// Attente au plus de la mise en place de l'écoute, au démarrage du serveur.
const READY_WAIT: Duration = Duration::from_secs(5);

/// Drapeau d'arrêt demandé par le système.
#[derive(Debug, Clone, Default)]
pub struct StopSignal(Arc<AtomicBool>);

impl StopSignal {
    /// Drapeau seul, sans écoute des signaux (tests, serveur intégré).
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Écoute SIGINT et SIGTERM (Ctrl+C, Ctrl+Pause et fermeture de console sous Windows)
    /// dans un fil dédié. Si l'écoute est impossible, le serveur marche quand même : un
    /// message le dit et seul l'arrêt par la console ou `--ticks` reste propre.
    ///
    /// Au retour, l'écoute est en place : un signal reçu juste après ne tue plus le serveur net.
    #[must_use]
    pub fn install() -> Self {
        let stop = Self::new();
        let flag = stop.clone();
        let (ready, listening) = channel();
        let spawned = std::thread::Builder::new()
            .name("signaux".into())
            .spawn(move || listen(&flag, ready));
        if let Err(e) = spawned {
            eprintln!("arrêt propre sur Ctrl+C / SIGTERM indisponible (fil impossible : {e})");
        }
        // Écoute impossible : le fil lâche son bout du canal et l'attente s'arrête aussitôt.
        let _ = listening.recv_timeout(READY_WAIT);
        stop
    }

    /// Demande l'arrêt (comme un signal).
    pub fn request(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    /// `true` une fois l'arrêt demandé.
    #[must_use]
    pub fn requested(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

fn listen(flag: &StopSignal, ready: Sender<()>) {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("arrêt propre sur Ctrl+C / SIGTERM indisponible : {e}");
            return;
        }
    };
    runtime.block_on(async {
        if let Err(e) = wait_signal(Some(ready)).await {
            eprintln!("arrêt propre sur Ctrl+C / SIGTERM indisponible : {e}");
            // Ne pas lever le drapeau : l'écoute a échoué, aucun signal reçu.
            std::future::pending::<()>().await;
        }
        flag.request();
        eprintln!("arrêt demandé : sauvegarde en cours (signal suivant = arrêt immédiat)");
        let _ = wait_signal(None).await;
        eprintln!("second signal : arrêt immédiat sans attendre la sauvegarde");
        std::process::exit(130);
    });
}

/// Dit à [`StopSignal::install`] que les signaux sont désormais écoutés.
fn announce(ready: Option<Sender<()>>) {
    if let Some(ready) = ready {
        let _ = ready.send(());
    }
}

#[cfg(unix)]
async fn wait_signal(ready: Option<Sender<()>>) -> std::io::Result<()> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut term = signal(SignalKind::terminate())?;
    let mut int = signal(SignalKind::interrupt())?;
    announce(ready);
    tokio::select! {
        _ = term.recv() => {}
        _ = int.recv() => {}
    }
    Ok(())
}

#[cfg(windows)]
async fn wait_signal(ready: Option<Sender<()>>) -> std::io::Result<()> {
    use tokio::signal::windows::{ctrl_break, ctrl_c, ctrl_close, ctrl_shutdown};
    let mut c = ctrl_c()?;
    let mut brk = ctrl_break()?;
    let mut close = ctrl_close()?;
    let mut shutdown = ctrl_shutdown()?;
    announce(ready);
    tokio::select! {
        _ = c.recv() => {}
        _ = brk.recv() => {}
        _ = close.recv() => {}
        _ = shutdown.recv() => {}
    }
    Ok(())
}

#[cfg(not(any(unix, windows)))]
async fn wait_signal(ready: Option<Sender<()>>) -> std::io::Result<()> {
    announce(ready);
    tokio::signal::ctrl_c().await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_is_seen_by_clones() {
        let stop = StopSignal::new();
        let seen = stop.clone();
        assert!(!seen.requested());
        stop.request();
        assert!(seen.requested());
    }
}
