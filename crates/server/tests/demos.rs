//! Les démos techniques (`demos/`) suivent le moteur : leurs serveurs démarrent, leurs scripts
//! tournent sans erreur et chaque fichier cité par une scène existe.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use se_net::ServerConfig;
use se_script::{LogLevel, ScriptHost};
use server::{GameServer, ServerSetup};

/// Durée jouée par serveur : 3 s à 20 Hz.
const TICKS: u64 = 60;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Démarre le serveur `config` (chemin depuis `demos/`) et le fait tourner. Renvoie les erreurs.
fn serve(config: &str, resources: Option<&Path>) -> Vec<String> {
    let file = root().join("demos").join(config);
    let settings = ServerConfig {
        port: 0,
        ..ServerConfig::load(&file).unwrap()
    };
    let setup = ServerSetup {
        resources,
        ..ServerSetup::default()
    };
    let mut server = match GameServer::with_setup(&settings, setup) {
        Ok(server) => server,
        Err(e) => return vec![format!("{config} : {e:#}")],
    };
    // La limite d'un appel (250 ms à l'horloge) vise les boucles infinies d'un vrai serveur. En
    // debug, un script est environ 50 fois plus lent : le premier appel de « eau » y prend 150 ms au
    // calme, et une machine chargée dépassait la limite sans défaut.
    if let Some(mut host) = (server.engine.world).get_non_send_mut::<ScriptHost>() {
        host.set_budget(Duration::from_secs(10));
    }
    for _ in 0..TICKS {
        server.tick();
    }
    let Some(host) = server.engine.world.get_non_send::<ScriptHost>() else {
        return Vec::new();
    };
    host.logs
        .entries()
        .filter(|l| l.level == LogLevel::Error)
        .map(|l| format!("{config} : {l}"))
        .collect()
}

#[test]
fn the_race_server_runs() {
    let found = serve("dernier-virage/assets/course.seserver", None);
    assert!(found.is_empty(), "{}", found.join("\n"));
}

#[test]
fn the_cevenne_cup_server_runs() {
    let found = serve("circuit-cevenne/assets/course.seserver", None);
    assert!(found.is_empty(), "{}", found.join("\n"));
}

#[test]
fn the_open_map_runs_with_all_its_zones() {
    let zones = root().join("demos/dernier-virage/zones");
    let found = serve("dernier-virage/assets/demo.seserver", Some(&zones));
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// Chemins de fichiers cités n'importe où dans une scène.
fn cited(value: &serde_json::Value, out: &mut BTreeSet<String>) {
    match value {
        serde_json::Value::String(s) => {
            let known = ["glb", "ogg", "wav", "png", "seterrain", "seui", "setalk"];
            let extension = Path::new(s).extension().and_then(|e| e.to_str());
            if s.contains('/') && !s.contains(' ') && extension.is_some_and(|e| known.contains(&e))
            {
                out.insert(s.clone());
            }
        }
        serde_json::Value::Array(all) => all.iter().for_each(|v| cited(v, out)),
        serde_json::Value::Object(all) => all.values().for_each(|v| cited(v, out)),
        _ => {}
    }
}

#[test]
fn every_file_cited_by_a_demo_scene_exists() {
    let engine = root().join("assets");
    let mut missing = Vec::new();
    for scene in [
        "circuit-cevenne/assets/scenes/course.sescene",
        "dernier-virage/assets/scenes/course.sescene",
        "dernier-virage/assets/scenes/demo.sescene",
        "essais-physique/assets/scenes/09_portance_decollage.sescene",
        "essais-physique/assets/scenes/10_decrochage.sescene",
        "maison-electrique/assets/scenes/maison.sescene",
        "piste-essais/assets/scenes/piste.sescene",
        "voiture-reference/assets/scenes/acceleration.sescene",
        "voiture-reference/assets/scenes/braquage.sescene",
        "voiture-reference/assets/scenes/dos_dane.sescene",
        "voiture-reference/assets/scenes/freinage.sescene",
        "voiture-reference/assets/scenes/virages.sescene",
    ] {
        let file = root().join("demos").join(scene);
        let own = file.ancestors().nth(2).unwrap().to_owned();
        let text = std::fs::read_to_string(&file).unwrap();
        let mut files = BTreeSet::new();
        cited(&serde_json::from_str(&text).unwrap(), &mut files);
        for f in files {
            let places = [&own, &engine, &own.join("audio"), &engine.join("audio")];
            if !places.iter().any(|dir| dir.join(&f).exists()) {
                missing.push(format!("{scene} : {f}"));
            }
        }
    }
    assert!(missing.is_empty(), "{}", missing.join("\n"));
}
