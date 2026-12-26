//! `serelais` : le relais des parties entre amis.
//!
//! ```text
//! serelais [--port 4700] [--bind IP] [--key FICHIER] [--name NOM] [--web wss://…]
//! ```
//!
//! Au premier lancement, il crée sa clé dans FICHIER (`serelais.key`), puis écrit l'adresse à
//! mettre dans le projet (`[multiplayer] relay`). Il ne garde rien d'autre sur disque et
//! n'affiche jamais l'adresse d'un joueur.

use std::path::{Path, PathBuf};

use se_invite::crypto::{KeyPair, random_bytes};
use se_invite::relay::RelaySettings;
use se_invite::server::RelayServer;
use se_invite::wire::{key_from_hex, key_to_hex};
use se_invite::{InviteError, RelayAddress, address::RELAY_PORT};

struct Options {
    port: u16,
    bind: Option<std::net::IpAddr>,
    key: PathBuf,
    name: String,
    web: Option<String>,
}

fn options() -> Result<Options, String> {
    let mut options = Options {
        port: RELAY_PORT,
        bind: None,
        key: PathBuf::from("serelais.key"),
        name: "127.0.0.1".to_owned(),
        web: None,
    };
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        let mut value = || args.next().ok_or(format!("{flag} : valeur manquante"));
        let bad = |v: String| format!("{flag} : valeur « {v} » invalide");
        match flag.as_str() {
            "--port" => options.port = value().and_then(|v| v.parse().map_err(|_| bad(v)))?,
            "--bind" => options.bind = Some(value().and_then(|v| v.parse().map_err(|_| bad(v)))?),
            "--key" => options.key = value()?.into(),
            "--name" => options.name = value()?,
            "--web" => options.web = Some(value()?),
            _ => {
                return Err(format!(
                    "option inconnue « {flag} » ; options : --port, --bind, --key, --name, --web"
                ));
            }
        }
    }
    Ok(options)
}

/// Clé du fichier, créée au premier lancement et lisible du seul propriétaire.
fn load_key(path: &Path) -> Result<KeyPair, String> {
    let failed = |e: std::io::Error| format!("clé {} : {e}", path.display());
    match std::fs::read_to_string(path) {
        Ok(text) => key_from_hex(text.trim())
            .map(KeyPair::from_secret)
            .ok_or_else(|| format!("clé {} : 64 chiffres hexadécimaux attendus", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            use std::io::Write;
            let secret = random_bytes();
            let mut file = std::fs::OpenOptions::new();
            file.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut file, 0o600);
            let mut file = file.open(path).map_err(failed)?;
            writeln!(file, "{}", key_to_hex(&secret)).map_err(failed)?;
            Ok(KeyPair::from_secret(secret))
        }
        Err(e) => Err(failed(e)),
    }
}

fn run() -> Result<(), String> {
    let options = options()?;
    let keys = load_key(&options.key)?;
    let key = keys.public();
    let runtime = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
    runtime.block_on(async {
        let server = RelayServer::bind(options.bind, options.port, keys, RelaySettings::default())
            .await
            .map_err(|e: InviteError| e.to_string())?;
        let address = RelayAddress {
            host: options.name,
            port: server.port(),
            key,
            web: options.web,
        };
        println!("relais ouvert sur le port {} (UDP et TCP)", server.port());
        println!("à mettre dans le projet, section [multiplayer] :\nrelay = \"{address}\"");
        let mut last = String::new();
        let report = |status| {
            let line = serde_json::to_string(&status).unwrap_or_default();
            if line != last {
                println!("{line}");
                last = line;
            }
        };
        tokio::select! {
            () = server.run(report) => {}
            _ = tokio::signal::ctrl_c() => {}
        }
        Ok(())
    })
}

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("serelais : {e}");
            std::process::ExitCode::FAILURE
        }
    }
}
