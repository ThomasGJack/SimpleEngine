//! Validation phase 40 : « un serveur neuf en ligne en moins de 5 minutes depuis
//! l'éditeur ». Passe par le bouton « Déployer » (`EditorState::deploy`, même chemin que
//! l'outil MCP `deploy_server`) : build de l'image Docker, conteneur, port UDP publié,
//! vrai handshake `se_net`, puis `HEALTHCHECK` Docker « healthy ».
//!
//! Ignoré par défaut (il faut Docker) :
//!
//! ```text
//! ./scripts/test-deploy-local.sh            # image en cache puis --from-scratch possible
//! cargo test -p editor --test deploy_docker -- --ignored --nocapture
//! ```
//!
//! Variables facultatives : `SE_DEPLOY_PORT` (défaut 5099), `SE_DEPLOY_BUILD_NETWORK`
//! (`host` derrière un proxy local), `SE_DEPLOY_CA_FILE` (certificat du proxy pour Cargo),
//! `SE_DEPLOY_KEEP=1` (laisser le conteneur tourner après le test).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::{Duration, Instant};

use editor::state::EditorState;
use se_deploy::{DeployPhase, DeployTarget, probe_server, resolve};

const CONTAINER: &str = "se-p40-validation";

fn docker(args: &[&str]) -> String {
    let out = std::process::Command::new("docker")
        .args(args)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

#[test]
#[ignore = "demande Docker : cargo test -p editor --test deploy_docker -- --ignored"]
fn new_server_online_in_under_five_minutes_from_editor() {
    let port: u16 = std::env::var("SE_DEPLOY_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(5099);
    // Le jeu d'un débutant : le modèle « arène multijoueur », avec ses règles.
    let tmp = std::env::temp_dir().join(format!("se_p40_project_{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let project = se_starter::create_project("Mon arène", &tmp, "arene-multijoueur")
        .unwrap()
        .dir;
    let assets = project.join("assets");
    let mut target = DeployTarget::local_docker();
    target.name = "validation".into();
    target.docker.port = port;
    target.docker.container = CONTAINER.into();
    target.docker.image = "simpleengine-server:validation".into();
    target.docker.volume = format!("{CONTAINER}-data");
    target.docker.build_network = std::env::var("SE_DEPLOY_BUILD_NETWORK").unwrap_or_default();
    target.docker.ca_file = std::env::var("SE_DEPLOY_CA_FILE").unwrap_or_default();
    std::fs::write(project.join("local.sedeploy"), target.to_toml().unwrap()).unwrap();

    let config = project.join("mcp.toml");
    let mut state = EditorState::new(&assets, &config).unwrap();
    let started = Instant::now();
    state.deploy(Some("local.sedeploy"), false);
    let mut last_step = String::new();
    let status = loop {
        state.update(Duration::from_millis(50));
        let s = state.deploy_status().unwrap();
        let current = s
            .steps
            .iter()
            .find(|st| st.state == se_deploy::StepState::Running)
            .map(|st| st.name.clone())
            .unwrap_or_default();
        if current != last_step && !current.is_empty() {
            println!("[{:6.1} s] {current}", started.elapsed().as_secs_f64());
            last_step = current;
        }
        if s.phase != DeployPhase::Running {
            break s;
        }
        assert!(
            started.elapsed() < Duration::from_secs(900),
            "déploiement bloqué"
        );
        std::thread::sleep(Duration::from_millis(50));
    };
    let total = started.elapsed();
    for st in &status.steps {
        println!("  {:?} {:<32} {:6.1} s", st.state, st.name, st.seconds);
    }
    if status.phase != DeployPhase::Online {
        for line in &status.log {
            println!("    {line}");
        }
    }
    assert_eq!(status.phase, DeployPhase::Online, "{}", status.summary());
    println!(
        "{} — temps total depuis le clic : {:.1} s",
        status.summary(),
        total.as_secs_f64()
    );
    assert!(
        total < Duration::from_secs(300),
        "critère de la phase 40 : en ligne en moins de 5 min (mesuré : {:.0} s)",
        total.as_secs_f64()
    );

    // Un vrai joueur peut se connecter (deuxième handshake indépendant).
    let addr = resolve("127.0.0.1", port).unwrap();
    let probe = probe_server(addr, Duration::from_secs(10)).unwrap();
    assert!(probe.rejected.is_none(), "{probe:?}");

    // Le HEALTHCHECK de l'image passe à « healthy » (fichier de santé réécrit par la boucle).
    let deadline = Instant::now() + Duration::from_secs(60);
    let health = loop {
        let h = docker(&["inspect", "-f", "{{.State.Health.Status}}", CONTAINER]);
        if h == "healthy" || Instant::now() > deadline {
            break h;
        }
        std::thread::sleep(Duration::from_millis(500));
    };
    assert_eq!(health, "healthy");
    println!("conteneur {CONTAINER} : {health}");
    println!("{}", docker(&["logs", "--tail", "8", CONTAINER]));

    if std::env::var("SE_DEPLOY_KEEP").is_err() {
        docker(&["rm", "-f", CONTAINER]);
        docker(&["volume", "rm", &format!("{CONTAINER}-data")]);
    }
    let _ = std::fs::remove_dir_all(&tmp);
}
