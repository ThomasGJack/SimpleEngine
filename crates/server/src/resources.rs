//! Ressources de la phase 11 côté serveur : scripts `server/` + `shared/` exécutés ici,
//! paquets `client/` + `shared/` envoyés aux joueurs (à leur arrivée et à chaque
//! redémarrage à chaud), console `restart <ressource>`.

use std::path::Path;

use anyhow::Result;
use se_core::Engine;
use se_net::NetServer;
use se_resources::{ConsoleCommand, ResourceManager, Side};
use se_script::{ScriptHost, register_script_component, run_scripts};

/// Démarre les ressources de `dir` côté serveur et installe leurs scripts. Ceux que la scène
/// nomme hors ressources viennent de `assets/scripts`, comme en solo et dans l'éditeur.
///
/// # Errors
/// Dossier illisible, hôte de scripts impossible à créer.
pub fn start_resources(engine: &mut Engine, dir: &Path, assets: &Path) -> Result<ResourceManager> {
    register_script_component(&mut engine.registry)?;
    let mut manager = ResourceManager::scan(dir, Side::Server)?;
    let mut host = ScriptHost::new(dir, engine.registry.clone())?;
    let loose = assets.join("scripts");
    if loose.is_dir() {
        host.set_loose_folder(loose);
    }
    host.watch()?;
    manager.install_filter(&mut host);
    for report in manager.start_all(&mut host) {
        say!("{}", report.summary("démarrée"));
    }
    for info in manager.list() {
        if let Some(e) = info.error {
            say!("ressource « {} » : {e}", info.name);
        }
    }
    // Les joueurs reçoivent les paquets à leur arrivée : rien à diffuser maintenant.
    manager.drain_outbox();
    engine.world.insert_non_send(host);
    se_script::add_session_hooks(&mut engine.world);
    engine.add_fixed_systems(run_scripts);
    say!(
        "ressources : « {} » ({} démarrée(s)) — console : « help »",
        dir.display(),
        manager.started().len()
    );
    Ok(manager)
}

/// Sans dossier de ressources : exécute les scripts posés dans la scène (composant `Script`)
/// depuis `assets/scripts`, comme en solo et dans l'éditeur.
///
/// # Errors
/// Hôte de scripts impossible à créer.
pub fn start_scene_scripts(engine: &mut Engine, assets: &Path) -> Result<()> {
    let dir = assets.join("scripts");
    if !dir.is_dir() {
        return Ok(());
    }
    if !engine.registry.contains("Script") {
        register_script_component(&mut engine.registry)?;
    }
    let mut host = ScriptHost::new(&dir, engine.registry.clone())?;
    if let Err(e) = host.watch() {
        say!("scripts : pas de rechargement à chaud ({e})");
    }
    engine.world.insert_non_send(host);
    se_script::add_session_hooks(&mut engine.world);
    engine.add_fixed_systems(run_scripts);
    Ok(())
}

/// Exécute une ligne de console sur les ressources.
pub fn console_line(engine: &mut Engine, manager: &mut ResourceManager, line: &str) -> String {
    if line.trim().is_empty() {
        return String::new();
    }
    let command = match ConsoleCommand::parse(line) {
        Ok(c) => c,
        Err(e) => return e,
    };
    let Some(mut host) = engine.world.get_non_send_mut::<ScriptHost>() else {
        return "scripts désactivés".to_owned();
    };
    command
        .execute(manager, &mut host)
        .unwrap_or_else(|e| format!("erreur : {e}"))
}

/// Diffuse aux joueurs les paquets préparés par un (re)démarrage.
pub fn broadcast_bundles(net: &mut NetServer, manager: &mut ResourceManager) {
    for bundle in manager.drain_outbox() {
        let value = serde_json::to_value(&bundle).unwrap_or_default();
        let n = net.broadcast_resource(&value);
        say!(
            "ressource « {} » envoyée à {n} joueur(s) ({} o)",
            bundle.resource,
            bundle.byte_len()
        );
    }
}

/// Envoie à un nouveau joueur les scripts de toutes les ressources démarrées.
pub fn send_all_bundles(net: &mut NetServer, manager: &mut ResourceManager, client_id: u64) {
    for name in manager.started() {
        match manager.client_bundle(&name) {
            Ok(bundle) => {
                let value = serde_json::to_value(&bundle).unwrap_or_default();
                net.send_resource(client_id, &value);
            }
            Err(e) => eprintln!("ressource « {name} » : {e}"),
        }
    }
}
