//! Serveur maître SimpleEngine (liste de serveurs).
//!
//! ```text
//! cargo run -p se_lobby --bin semaster -- [--bind 0.0.0.0:7800] [--ttl 30]
//! ```
//!
//! Les serveurs de jeu s'enregistrent avec `server --master http://hote:7800` ; les
//! lanceurs et l'outil MCP `list_servers` interrogent `GET /v1/servers?…`.

use std::net::SocketAddr;
use std::process::ExitCode;
use std::time::Duration;

use se_lobby::MasterServer;
use se_lobby::master::DEFAULT_TTL;

fn run() -> Result<(), String> {
    let mut bind: SocketAddr = SocketAddr::from(([0, 0, 0, 0], 7800));
    let mut ttl = DEFAULT_TTL;
    let mut seconds: Option<u64> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = |flag: &str| args.next().ok_or(format!("{flag} attend une valeur"));
        match arg.as_str() {
            "--bind" => {
                let v = value("--bind")?;
                bind = v
                    .parse()
                    .map_err(|_| format!("--bind : « {v} » n'est pas une adresse ip:port"))?;
            }
            "--ttl" => {
                let v = value("--ttl")?;
                ttl = Duration::from_secs(
                    v.parse()
                        .map_err(|_| format!("--ttl : « {v} » n'est pas un nombre de secondes"))?,
                );
            }
            "--seconds" => {
                let v = value("--seconds")?;
                seconds = Some(
                    v.parse()
                        .map_err(|_| format!("--seconds : « {v} » n'est pas un nombre"))?,
                );
            }
            other => {
                return Err(format!(
                    "option inconnue « {other} » ; options : --bind, --ttl, --seconds"
                ));
            }
        }
    }
    let master = MasterServer::start(bind, ttl).map_err(|e| e.to_string())?;
    println!(
        "serveur maître sur {} (durée de vie {} s) — GET /v1/servers, POST /v1/heartbeat",
        master.url(),
        ttl.as_secs()
    );
    let started = std::time::Instant::now();
    loop {
        std::thread::sleep(Duration::from_secs(10));
        println!("{} serveurs listés", master.server_count());
        if seconds.is_some_and(|s| started.elapsed().as_secs() >= s) {
            return Ok(());
        }
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("semaster : {e}");
            ExitCode::FAILURE
        }
    }
}
