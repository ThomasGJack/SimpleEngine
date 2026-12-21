//! Portail de mods en ligne de commande (déploiement sur un serveur, derrière HTTPS).
//!
//! ```text
//! cargo run -p se_portal -- --root /srv/portail --bind 127.0.0.1:7900
//! ```
//! Le jeton des modérateurs vient de `SE_PORTAL_ADMIN_TOKEN` ; les règles par jeu de
//! `<root>/jeux.toml` (`[demo] paid_mods = true`), s'il existe.

use std::net::SocketAddr;
use std::path::PathBuf;

use se_portal::{GamePolicy, PortalConfig, PortalServer};

fn main() -> Result<(), String> {
    let mut root = PathBuf::from("portail");
    let mut bind: SocketAddr = "127.0.0.1:7900"
        .parse()
        .map_err(|e| format!("adresse : {e}"))?;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--root" => root = args.next().ok_or("--root attend un dossier")?.into(),
            "--bind" => {
                let v = args.next().ok_or("--bind attend ip:port")?;
                bind = v.parse().map_err(|e| format!("--bind « {v} » : {e}"))?;
            }
            other => {
                return Err(format!(
                    "option « {other} » inconnue ; options : --root, --bind"
                ));
            }
        }
    }
    let admin_token = std::env::var("SE_PORTAL_ADMIN_TOKEN")
        .ok()
        .filter(|t| t.len() >= 16)
        .ok_or("SE_PORTAL_ADMIN_TOKEN manquant ou trop court (16 caractères au moins)")?;
    let games_path = root.join("jeux.toml");
    let games: std::collections::BTreeMap<String, GamePolicy> = if games_path.is_file() {
        let text = std::fs::read_to_string(&games_path).map_err(|e| e.to_string())?;
        toml::from_str(&text).map_err(|e| format!("{} : {e}", games_path.display()))?
    } else {
        std::collections::BTreeMap::new()
    };
    let portal = PortalServer::start(
        &root,
        PortalConfig {
            admin_token,
            games,
            report_threshold: 3,
        },
        bind,
    )
    .map_err(|e| e.to_string())?;
    println!(
        "portail de mods sur {} (données : {})",
        portal.url(),
        root.display()
    );
    loop {
        std::thread::park();
    }
}
