//! Modèles de démonstration : captures d'écran (`--screenshot`) et tests de rendu,
//! sans fenêtre, sans réseau et sans rien installer.

use std::collections::VecDeque;
use std::path::PathBuf;

use super::model::{ComponentRow, Fetch, Model, RowState, Screen, Work};
use crate::pack::standard_components;
use crate::payload::{FileEntry, PayloadManifest};
use crate::releases::{Asset, Release};
use crate::state::{InstallState, InstalledVersion, SystemOptions};

/// Écrans disponibles pour `--screenshot`.
pub const SCREENS: [&str; 13] = [
    "accueil",
    "nouvelle-version",
    "hors-ligne",
    "ouverture",
    "braise",
    "options",
    "atelier",
    "mise-a-jour",
    "hub",
    "projets",
    "confirm",
    "message",
    "erreur",
];

const MB: u64 = 1024 * 1024;

fn manifest() -> PayloadManifest {
    let f = |path: &str, comp: &str, mb: u64| FileEntry {
        path: path.into(),
        sha256: "0".repeat(64),
        size: mb * MB,
        component: comp.into(),
    };
    PayloadManifest {
        version: 1,
        product: crate::PRODUCT.into(),
        engine_version: crate::SETUP_VERSION.into(),
        target: "windows-x64".into(),
        components: standard_components(),
        files: vec![
            f("bin/editor.exe", "editor", 210),
            f("assets/pack.sepak", "editor", 52),
            f("bin/client.exe", "client", 26),
            f("bin/server.exe", "server", 46),
            f("examples/pong.zip", "examples", 38),
            f("tools/blender/village.py", "blender", 40),
        ],
        main_exe: "bin/editor.exe".into(),
    }
}

fn root() -> PathBuf {
    PathBuf::from(r"C:\Users\joueur\AppData\Local\Programs\SimpleEngine")
}

fn release(tag: &str, name: &str, date: &str, pre: bool) -> Release {
    let v = tag.trim_start_matches('v');
    Release {
        tag_name: tag.into(),
        name: Some(name.into()),
        prerelease: pre,
        draft: false,
        published_at: Some(format!("{date}T12:00:00Z")),
        body: None,
        html_url: format!(
            "https://github.com/{}/releases/tag/{tag}",
            crate::GITHUB_REPO
        ),
        assets: vec![Asset {
            name: format!("SimpleEngine-{v}-{}.zip", crate::current_target()),
            browser_download_url: String::new(),
            size: 96 * MB,
        }],
    }
}

/// Versions publiées, de la plus récente à la plus ancienne.
pub fn releases() -> Vec<Release> {
    vec![
        release(
            "v0.2.0",
            "SimpleEngine 0.2.0 — Ombres en cascades, GI par sondes",
            "2027-01-15",
            false,
        ),
        release(
            "v0.1.0",
            "SimpleEngine 0.1.0 — Première version publique",
            "2026-12-20",
            false,
        ),
    ]
}

fn recent() -> Vec<se_starter::RecentProject> {
    ["Mon jeu", "L'île", "Pong"]
        .map(|name| se_starter::RecentProject {
            name: name.into(),
            path: PathBuf::from(format!(r"C:\Users\joueur\Documents\SimpleEngine\{name}")),
            opened: 0,
        })
        .to_vec()
}

/// Un modèle prêt à dessiner pour l'écran `name` (voir [`SCREENS`]).
pub fn model(name: &str) -> Option<Model> {
    let state = InstallState {
        current: Some("0.1.0".into()),
        system: SystemOptions::default(),
        versions: vec![InstalledVersion {
            version: "0.1.0".into(),
            dir: "versions/0.1.0".into(),
            components: vec![
                "editor".into(),
                "client".into(),
                "server".into(),
                "examples".into(),
            ],
            size: 412 * MB,
            installed_at: 0,
            main_exe: "bin/editor.exe".into(),
        }],
        ..InstallState::default()
    };
    let mut m = match name {
        "braise" | "options" | "atelier" | "erreur" => Model::new(Some(manifest()), root(), None),
        "accueil" | "nouvelle-version" | "hors-ligne" | "ouverture" | "hub" | "confirm"
        | "message" | "projets" | "mise-a-jour" => Model::new(None, root(), Some(state)),
        _ => return None,
    };
    match name {
        "options" => m.show_options = true,
        "atelier" | "erreur" => {
            m.screen = Screen::Atelier;
            let mut w = Work::new("Installation en cours", "0.1.0");
            w.total = 320 * MB;
            w.done = 205 * MB;
            w.elapsed = 70.0;
            let row = |id: &str, name: &str, done: u64, state| ComponentRow {
                id: id.into(),
                name: name.into(),
                done,
                total: 46 * MB,
                state,
            };
            w.rows = vec![
                row("editor", "Éditeur", 0, RowState::Verified),
                row("client", "Runtime client", 0, RowState::Verified),
                row(
                    "server",
                    "Serveur headless",
                    18 * MB + MB / 2,
                    RowState::Running,
                ),
                row("examples", "Exemples", 0, RowState::Waiting),
            ];
            w.log = VecDeque::from(vec![
                "sha256   bin/editor.exe  ok".to_string(),
                "sha256   bin/client.exe  ok".to_string(),
                "extrait  bin/server.exe  18,4 / 46 Mo".to_string(),
            ]);
            if name == "erreur" {
                w.error = Some(
                    "fichier corrompu : bin/server.exe (SHA-256 attendu 9f2c…, obtenu 41d0…). \
                     Relance l'installation ou télécharge à nouveau l'installeur"
                        .into(),
                );
            }
            m.work = w;
            m.time = 2.0;
        }
        "mise-a-jour" => {
            m.screen = Screen::Atelier;
            m.work = Work::download("0.2.0", "SimpleEngine-0.2.0-windows-x64.zip".into());
            m.work.downloaded(135 * MB, 281 * MB);
            m.work.elapsed = 8.0;
        }
        "projets" => {
            m.screen = Screen::Projects;
            m.projects.recent = recent();
        }
        "accueil" | "nouvelle-version" | "hors-ligne" | "ouverture" => {
            m.screen = Screen::Home;
            m.projects.recent = recent();
            m.time = 2.0;
            m.releases = match name {
                "nouvelle-version" => Fetch::Ready(releases()),
                "hors-ligne" => Fetch::Failed("connexion impossible".into()),
                _ => Fetch::Ready(releases().split_off(1)),
            };
            m.opening = (name == "ouverture").then(|| "« L'île »".into());
        }
        "hub" | "confirm" | "message" => {
            m.screen = Screen::Hub;
            m.releases = Fetch::Ready(releases());
            m.shortcuts_missing = name == "hub";
            if name == "confirm" {
                m.confirm = Some(super::app::uninstall_confirm());
            }
            if name == "message" {
                m.confirm = Some(super::model::Confirm::message(
                    "Projet impossible à ouvrir",
                    "ce projet vient de SimpleEngine 0.3.0, plus récent que les versions \
                     installées (0.1.0). Installe la 0.3.0 avec « SimpleEngine Setup », puis \
                     ouvre à nouveau le projet",
                ));
            }
        }
        _ => {}
    }
    Some(m)
}
