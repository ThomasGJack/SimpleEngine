//! Build d'un jeu en ligne (phase 108) : `multijoueur.toml` à côté du jeu, qui rejoint alors
//! directement son serveur, et dossier `serveur/` prêt à lancer d'un double-clic.
//!
//! ```text
//! <sortie>/
//!   game/multijoueur.toml
//!   serveur/
//!     server.exe
//!     Lancer le serveur.bat   (lancer-serveur.sh sous Linux et macOS)
//!     LISEZ-MOI.txt
//!     assets/                 scènes, règles (resources/) et configuration .seserver
//! ```

use std::path::{Path, PathBuf};

use crate::BuildError;
use crate::dist::{copy, create_dir};
use crate::project::MultiplayerSettings;
use crate::resources::RESOURCES_DIR;

/// Fichier lu par le client au lancement (`client::net_game::LAUNCH_FILE`).
pub const LAUNCH_FILE: &str = "multijoueur.toml";
/// Dossier du serveur, dans la sortie du build et hors du dossier du jeu.
pub const SERVER_DIR: &str = "serveur";

/// Binaire du serveur livré avec le runtime : `bin/server` pour `bin/runtime/client`
/// (installation), ou à côté du runtime (dépôt).
pub(crate) fn find_server(runtime: &Path) -> Option<PathBuf> {
    let extension = runtime
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    let name = format!("server{extension}");
    let dir = runtime.parent()?;
    [Some(dir), dir.parent()]
        .into_iter()
        .flatten()
        .map(|d| d.join(&name))
        .find(|p| p.is_file())
}

fn write(path: &Path, text: &str) -> Result<(), BuildError> {
    std::fs::write(path, text).map_err(|e| BuildError::io(path, &e))
}

fn copy_tree(from: &Path, to: &Path) -> Result<(), BuildError> {
    create_dir(to)?;
    for entry in std::fs::read_dir(from).map_err(|e| BuildError::io(from, &e))? {
        let entry = entry.map_err(|e| BuildError::io(from, &e))?;
        let name = entry.file_name();
        // Fichiers cachés (dont `.simpleengine/` et son jeton) : jamais distribués.
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let (source, target) = (entry.path(), to.join(&name));
        if source.is_dir() {
            copy_tree(&source, &target)?;
        } else {
            copy(&source, &target)?;
        }
    }
    Ok(())
}

/// Assets que le serveur peut montrer aux joueurs sans qu'une scène du jeu les cite : ceux de
/// ses réglages (`scene`, `player_sprite`…) et de ses scripts. Les scripts et les réglages du
/// serveur n'en font pas partie : ils restent chez lui.
pub(crate) fn served_assets(
    settings: &MultiplayerSettings,
    assets: &Path,
) -> Result<Vec<String>, BuildError> {
    let config = std::fs::read_to_string(assets.join(&settings.server)).unwrap_or_default();
    let mut sources: Vec<String> = config
        .parse::<toml::Table>()
        .unwrap_or_default()
        .values()
        .filter_map(toml::Value::as_str)
        .filter(|name| !name.is_empty() && assets.join(name).is_file())
        .map(str::to_owned)
        .collect();
    let server_only = format!("{RESOURCES_DIR}/");
    sources.extend(
        crate::pak::list_files(assets)?
            .into_iter()
            .filter(|file| file.starts_with(&server_only)),
    );
    let usage = se_assetpipe::analyze(assets, &sources).map_err(|e| BuildError::Pak {
        path: assets.display().to_string(),
        reason: format!("assets montrés par le serveur : {e}"),
    })?;
    Ok(usage
        .used
        .into_keys()
        .filter(|file| !file.starts_with(&server_only) && *file != settings.server)
        .collect())
}

/// Ce que fait un joueur, une fois l'adresse écrite, quand le jeu ne rejoint pas seul le serveur.
fn how_to_join(settings: &MultiplayerSettings) -> &'static str {
    if settings.menu {
        "4. Dans le jeu, chaque joueur choisit la partie en ligne dans le menu.\n"
    } else if settings.friends {
        "4. Dans le jeu, chaque joueur clique sur « Rejoindre le serveur du jeu ». Ce bouton\n   \
            n'apparaît qu'avec l'adresse d'un autre ordinateur que 127.0.0.1.\n\n\
         Pour une partie entre amis, ce serveur est inutile : « Inviter des amis », dans le jeu,\n\
         donne un code à leur dicter.\n"
    } else {
        ""
    }
}

/// Écrit `multijoueur.toml` dans `beside` et, si un binaire de serveur accompagne `runtime`,
/// le dossier `serveur/` dans `out`.
pub(crate) fn write_multiplayer(
    title: &str,
    settings: &MultiplayerSettings,
    assets: &Path,
    runtime: &Path,
    beside: &Path,
    out: &Path,
) -> Result<(Option<PathBuf>, Option<PathBuf>), BuildError> {
    let config = assets.join(&settings.server);
    if !config.is_file() {
        return Err(BuildError::Missing {
            what: "configuration du serveur ([multiplayer] server)".to_owned(),
            path: config.display().to_string(),
            hint: "créer le fichier .seserver ou corriger son chemin dans le .seproj".to_owned(),
        });
    }
    let launch = beside.join(LAUNCH_FILE);
    write(
        &launch,
        &format!(
            "# Serveur du jeu : remplacer l'adresse par celle de l'ordinateur qui l'héberge.\n\
             version = 1\n\
             connect = {}\n\
             title = {}\n{}",
            toml::Value::String(settings.address.clone()),
            toml::Value::String(title.to_owned()),
            if settings.menu {
                "# Le jeu s'ouvre en solo ; son menu propose la partie en ligne.\nmenu = true\n"
            } else if settings.friends {
                "# Le jeu s'ouvre sur « Jouer entre amis ». Avec l'adresse d'un autre ordinateur, cet\n\
                 # écran propose aussi « Rejoindre le serveur du jeu ».\nmenu = true\n"
            } else {
                "# Le jeu le rejoint dès son lancement.\n"
            }
        ),
    )?;

    let Some(server) = find_server(runtime) else {
        return Ok((Some(launch), None));
    };
    let dir = out.join(SERVER_DIR);
    copy_tree(assets, &dir.join("assets"))?;
    let exe = server.file_name().map_or_else(
        || "server".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    );
    copy(&server, &dir.join(&exe))?;
    let mut args = format!("--config \"assets/{}\"", settings.server);
    if assets.join(RESOURCES_DIR).is_dir() {
        args.push_str(&format!(" --resources \"assets/{RESOURCES_DIR}\""));
    }
    let script = if exe.ends_with(".exe") {
        write(
            &dir.join("Lancer le serveur.bat"),
            &format!("@echo off\r\ncd /d \"%~dp0\"\r\n{exe} {args}\r\npause\r\n"),
        )?;
        "Lancer le serveur.bat"
    } else {
        let path = dir.join("lancer-serveur.sh");
        write(
            &path,
            &format!("#!/bin/sh\ncd \"$(dirname \"$0\")\" || exit 1\nexec ./{exe} {args}\n"),
        )?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
                .map_err(|e| BuildError::io(&path, &e))?;
        }
        "lancer-serveur.sh"
    };
    write(
        &dir.join("LISEZ-MOI.txt"),
        &format!(
            "Serveur du jeu\n\
             ==============\n\n\
             1. Lancer « {script} ». La fenêtre reste ouverte tant que la partie est en ligne.\n\
             2. Donner aux joueurs le dossier « game ». Son fichier « {LAUNCH_FILE} » contient\n   \
                l'adresse du serveur, actuellement {address}.\n\
             3. Pour jouer sur un réseau local, y mettre l'adresse de cet ordinateur : le serveur\n   \
                l'affiche au lancement. Pour jouer par Internet, louer un serveur ou ouvrir le\n   \
                port UDP sur la box.\n{how}",
            address = settings.address,
            how = how_to_join(settings),
        ),
    )?;
    Ok((Some(launch), Some(dir)))
}
