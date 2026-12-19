//! Phase 62 : modération (bannissements relus à chaud) et annonce à l'annuaire de serveurs.

use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::{Context, Result};
use se_community::{
    DEFAULT_HEARTBEAT, DirectoryClient, Heartbeat, ModerationList, ModerationWatcher, ServerEntry,
    unix_now,
};
use se_net::NetServer;

/// Modération et annuaire branchés sur un [`crate::GameServer`].
#[derive(Default)]
pub struct Community {
    watcher: Option<ModerationWatcher>,
    list: Arc<Mutex<ModerationList>>,
    heartbeat: Option<Heartbeat>,
    players: Arc<AtomicU32>,
}

impl Community {
    /// Lit `path` (`moderation.json`) et refuse les joueurs bannis à la connexion.
    ///
    /// # Errors
    /// Fichier présent mais invalide.
    pub fn enable_moderation(&mut self, net: &mut NetServer, path: &Path) -> Result<()> {
        let watcher = ModerationWatcher::new(path)
            .with_context(|| format!("modération « {} »", path.display()))?;
        *self.list.lock().unwrap_or_else(PoisonError::into_inner) = watcher.list().clone();
        self.watcher = Some(watcher);
        let list = Arc::clone(&self.list);
        net.set_admission_check(Box::new(move |name| {
            list.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .refusal(name, unix_now())
        }));
        Ok(())
    }

    /// Annonce le serveur à l'annuaire `url` toutes les 10 s (retiré à l'arrêt).
    ///
    /// # Errors
    /// Fil impossible à créer.
    pub fn announce(&mut self, url: &str, mut entry: ServerEntry) -> Result<()> {
        let players = Arc::clone(&self.players);
        let beat = Heartbeat::start(
            DirectoryClient::new(url),
            DEFAULT_HEARTBEAT,
            Box::new(move || {
                entry.players = players.load(Ordering::Relaxed);
                entry.clone()
            }),
        )?;
        self.heartbeat = Some(beat);
        Ok(())
    }

    /// Erreur du dernier battement vers l'annuaire.
    #[must_use]
    pub fn directory_error(&self) -> Option<String> {
        self.heartbeat.as_ref().and_then(Heartbeat::last_error)
    }

    /// Bannissements actuels.
    #[must_use]
    pub fn moderation(&self) -> ModerationList {
        self.list
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// À appeler à chaque boucle : relit le fichier de modération s'il a changé et expulse
    /// les joueurs connectés nouvellement bannis. Renvoie le nombre d'expulsés.
    pub fn poll(&mut self, net: &mut NetServer, world: &mut bevy_ecs::world::World) -> usize {
        self.players.store(
            u32::try_from(net.player_count()).unwrap_or(u32::MAX),
            Ordering::Relaxed,
        );
        let Some(watcher) = self.watcher.as_mut() else {
            return 0;
        };
        if !watcher.poll() {
            return 0;
        }
        let list = watcher.list().clone();
        let now = unix_now();
        let mut kicked = 0;
        for ban in &list.bans {
            if let Some(message) = list.refusal(&ban.player, now) {
                kicked += net.kick_player(&ban.player, &message, world);
            }
        }
        *self.list.lock().unwrap_or_else(PoisonError::into_inner) = list;
        if kicked > 0 {
            println!("modération : {kicked} joueur(s) expulsé(s)");
        }
        kicked
    }
}
