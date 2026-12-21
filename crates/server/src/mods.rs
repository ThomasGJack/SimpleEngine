//! Phase 88 (Greffe 3) : mods imposés par le serveur.
//!
//! Le serveur publie ses mods (archives `.semod` + `mods.json`) sur un serveur d'assets
//! HTTP ; un client les télécharge par hash avant de rejoindre. Au handshake, le serveur
//! compare l'empreinte de chaque mod annoncé ([`se_net::HelloMod`]) à la sienne : un mod
//! manquant, modifié ou non autorisé est refusé avec un message qui le nomme. Les scripts
//! `server/` et `shared/` des mods tournent dans un [`se_mods::ModRuntime`] séparé.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::{Context, Result};
use se_assets::AssetServer;
use se_mods::{ModPolicy, ModRuntime, ModRuntimeConfig, ModSide, ServerMods};
use se_net::HelloMod;

use crate::GameServer;

/// Mods publiés et vérifiés par un serveur.
pub struct ServerModsHost {
    /// Mods publiés (liste, paquets, ordre).
    pub mods: ServerMods,
    /// URL du serveur d'assets qui sert les mods (`http://…`).
    pub url: String,
    /// Règles de vérification partagées avec le handshake (modifiées par le kill switch).
    pub policy: Arc<Mutex<ModPolicy>>,
    assets: AssetServer,
}

impl ServerModsHost {
    /// Coupe un mod (kill switch) : les clients qui l'annoncent sont refusés et ses
    /// scripts serveur sont arrêtés.
    pub fn kill(&self, game_runtime: Option<&mut ModRuntime>, id: &str, reason: &str) {
        self.policy
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .killed
            .insert(id.to_owned(), reason.to_owned());
        if let Some(runtime) = game_runtime {
            runtime.disable(id, reason);
        }
    }

    /// Adresse du serveur d'assets des mods.
    #[must_use]
    pub fn addr(&self) -> SocketAddr {
        self.assets.addr()
    }

    /// Résumé lisible (« 10 mods, 3,2 Mo »).
    #[must_use]
    pub fn summary(&self) -> String {
        self.mods.list.join_summary(&|_| false)
    }
}

/// Publie les mods de `mods_dir`, ouvre leur serveur d'assets sur `bind`, branche la
/// vérification du handshake et lance leurs scripts serveur.
///
/// `granted` et `hooks` : permissions et hooks ouverts par le créateur du jeu.
///
/// # Errors
/// Mod invalide ou non signé (si `verified_only`), liste blanche mal formée, port pris.
pub fn install_server_mods(
    game: &mut GameServer,
    mods_dir: &Path,
    work_dir: &Path,
    bind: SocketAddr,
    granted: Vec<String>,
    hooks: Vec<String>,
) -> Result<Vec<String>> {
    let config = game.net.config().mods.clone();
    let publish = work_dir.join("publie");
    let mods = se_mods::publish_server_mods(
        mods_dir,
        &publish,
        &work_dir.join("cache"),
        config.verified_only,
        &config.mirrors,
    )
    .map_err(|e| anyhow::anyhow!("{e}"))?;
    let whitelist =
        ModPolicy::parse_whitelist(&config.client_whitelist).map_err(anyhow::Error::msg)?;
    let mut rules = mods.policy(whitelist, config.ranked);
    // Phase 90 : un serveur avec anti-triche refuse tout mod natif.
    rules.refuse_native = game.admin.config.anticheat.enabled;
    let policy = Arc::new(Mutex::new(rules));
    let check = Arc::clone(&policy);
    game.net.set_mod_check(Box::new(move |client: &[HelloMod]| {
        let list: Vec<se_mods::ClientMod> = client
            .iter()
            .map(|m| (m.id.clone(), m.version.clone(), m.hash.clone()))
            .collect();
        let native: Vec<String> = client
            .iter()
            .filter(|m| m.native)
            .map(|m| m.id.clone())
            .collect();
        let policy = check.lock().unwrap_or_else(PoisonError::into_inner);
        policy
            .check_native(&native)
            .and_then(|()| policy.check(&list))
            .err()
    }));
    let assets = AssetServer::start(&publish, bind)
        .with_context(|| format!("serveur d'assets des mods sur {bind}"))?;
    let url = assets.url();
    let mut lines = vec![format!(
        "mods imposés : {} ({url})",
        mods.list.join_summary(&|_| false)
    )];
    let mut runtime = ModRuntime::new(
        &work_dir.join("scripts"),
        game.engine.registry.clone(),
        ModRuntimeConfig {
            side: ModSide::Server,
            granted,
            hooks,
        },
    )
    .map_err(|e| anyhow::anyhow!("{e}"))?;
    lines.extend(
        runtime
            .load(&mods.packages, &mods.order)
            .into_iter()
            .map(|r| format!("mod « {} » refusé : {}", r.id, r.reason)),
    );
    if runtime.has_scripts() {
        lines.push(format!(
            "scripts serveur des mods : {}",
            runtime.active().join(", ")
        ));
        game.engine.world.insert_non_send(runtime);
        game.engine.add_fixed_systems(se_mods::run_mods);
    }
    game.mods = Some(ServerModsHost {
        mods,
        url,
        policy,
        assets,
    });
    Ok(lines)
}

/// Prévient les joueurs qu'une mise à jour des mods arrive (niveau 3 : sauvegarde,
/// écran de mise à jour, reconnexion par jeton). Renvoie le nombre de joueurs prévenus.
pub fn announce_mods_update(
    game: &mut GameServer,
    seconds: f32,
    changes: &BTreeMap<String, String>,
) -> usize {
    let detail = changes
        .iter()
        .map(|(id, v)| format!("{id} {v}"))
        .collect::<Vec<_>>()
        .join(", ");
    game.net
        .announce_update(seconds, &format!("Mise à jour des mods : {detail}"))
}
