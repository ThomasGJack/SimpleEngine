//! Vérifie qu'un serveur répond : vrai handshake UDP `se_net` (netcode + `Hello` /
//! `Welcome`), puis déconnexion.

use std::net::{SocketAddr, ToSocketAddrs};
use std::time::{Duration, Instant};

use se_net::{ClientOptions, ClientState, MoveInput, NetClient};

use crate::DeployError;

/// Nom du joueur utilisé par la sonde (visible dans le journal du serveur).
pub const PROBE_PLAYER_NAME: &str = "sonde-deploiement";

/// Résultat d'une sonde réussie.
#[derive(Debug, Clone, PartialEq)]
pub struct ProbeReport {
    /// Adresse jointe.
    pub addr: SocketAddr,
    /// Temps jusqu'au handshake réussi (dernier essai).
    pub handshake: Duration,
    /// Essais nécessaires.
    pub attempts: u32,
    /// `Some(message)` si le serveur a répondu par un refus (il est donc en ligne).
    pub rejected: Option<String>,
}

/// Résout `hôte:port`.
///
/// # Errors
/// [`DeployError::Probe`] si l'hôte est inconnu.
pub fn resolve(host: &str, port: u16) -> Result<SocketAddr, DeployError> {
    let text = format!("{host}:{port}");
    text.to_socket_addrs()
        .map_err(|e| DeployError::Probe {
            addr: text.clone(),
            reason: format!("adresse introuvable : {e}"),
        })?
        .find(SocketAddr::is_ipv4)
        .ok_or_else(|| DeployError::Probe {
            addr: text.clone(),
            reason: "aucune adresse IPv4".into(),
        })
}

/// Essaie le handshake jusqu'à `timeout` (le serveur peut être encore en démarrage).
///
/// # Errors
/// [`DeployError::Probe`] si aucun handshake n'a réussi à temps.
pub fn probe_server(addr: SocketAddr, timeout: Duration) -> Result<ProbeReport, DeployError> {
    let started = Instant::now();
    let mut attempts = 0;
    let mut last = String::from("aucune réponse");
    while started.elapsed() < timeout {
        attempts += 1;
        let mut options = ClientOptions::new(addr, PROBE_PLAYER_NAME);
        options.reconnect_for = Duration::ZERO;
        let mut client = NetClient::connect(options).map_err(|e| DeployError::Probe {
            addr: addr.to_string(),
            reason: e.to_string(),
        })?;
        let attempt = Instant::now();
        let step = Duration::from_millis(10);
        while attempt.elapsed() < Duration::from_secs(4) && started.elapsed() < timeout {
            client.update(step, MoveInput::default());
            match client.state() {
                ClientState::Connected => {
                    let handshake = attempt.elapsed();
                    client.disconnect();
                    // Laisse partir le paquet de déconnexion.
                    for _ in 0..5 {
                        client.update(step, MoveInput::default());
                        std::thread::sleep(step);
                    }
                    return Ok(ProbeReport {
                        addr,
                        handshake,
                        attempts,
                        rejected: None,
                    });
                }
                ClientState::Rejected(message) => {
                    return Ok(ProbeReport {
                        addr,
                        handshake: attempt.elapsed(),
                        attempts,
                        rejected: Some(message.clone()),
                    });
                }
                ClientState::Disconnected(reason) | ClientState::Reconnecting(reason) => {
                    last.clone_from(reason);
                    break;
                }
                ClientState::Connecting => {}
            }
            std::thread::sleep(step);
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    Err(DeployError::Probe {
        addr: addr.to_string(),
        reason: format!(
            "pas de handshake en {:.0} s ({attempts} essais, dernier état : {last}) ; vérifier que \
             le port UDP est publié/ouvert et que le serveur a démarré (docker logs)",
            timeout.as_secs_f64()
        ),
    })
}
