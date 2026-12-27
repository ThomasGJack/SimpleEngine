//! Serveur du créateur en ligne de commande (chez soi, ou en ligne derrière HTTPS).
//!
//! ```text
//! cargo run -p se_creator --features server -- --root createur --add mon-jeu
//! cargo run -p se_creator --features server -- --root createur --bind 127.0.0.1:7950
//! ```
//!
//! Serveur de l'équipe du moteur (phase 226) : `--moteur` à la place de `--add` inscrit
//! `simpleengine` avec ses limites et sa conservation ; les fiches se lisent sur `/equipe`.

use std::net::SocketAddr;
use std::path::PathBuf;

use se_creator::ENGINE_GAME;
use se_creator::server::{CreatorServer, Rules, games, register_game, set_rules};

fn main() -> Result<(), String> {
    let mut root = PathBuf::from("createur");
    let mut bind = "127.0.0.1:7950".to_owned();
    let mut add = None;
    let mut engine = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("{arg} attend une valeur"));
        match arg.as_str() {
            "--root" => root = value()?.into(),
            "--bind" => bind = value()?,
            "--moteur" => {
                engine = true;
                add = Some(ENGINE_GAME.to_owned());
            }
            "--add" => add = Some(value()?),
            other => {
                return Err(format!(
                    "option « {other} » inconnue ; options : --root, --bind, --add, --moteur"
                ));
            }
        }
    }
    if let Some(game) = add {
        if engine {
            set_rules(&root, &game, &Rules::engine()).map_err(|e| e.to_string())?;
        }
        let token = register_game(&root, &game).map_err(|e| e.to_string())?;
        println!("jeu « {game} » inscrit ; jeton du créateur, montré une seule fois :\n{token}");
        return Ok(());
    }
    let bind: SocketAddr = bind
        .parse()
        .map_err(|e| format!("--bind « {bind} » : {e}"))?;
    let server = CreatorServer::start(&root, bind).map_err(|e| e.to_string())?;
    let mut names: Vec<String> = games(&root)
        .map_err(|e| e.to_string())?
        .into_iter()
        .collect();
    names.sort();
    println!(
        "serveur du créateur sur {} (données : {} ; jeux : {})",
        server.url(),
        root.display(),
        if names.is_empty() {
            "aucun, en inscrire un avec --add".to_owned()
        } else {
            names.join(", ")
        }
    );
    loop {
        std::thread::park();
    }
}
