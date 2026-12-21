//! Comptes Steam : validation du ticket de session du joueur.
//!
//! Deux voies :
//! - [`SteamWebApiProvider`] : API Web `ISteamUserAuth/AuthenticateUserTicket` (clé
//!   d'éditeur, HTTP injectable → testée sans réseau) ;
//! - `SteamworksProvider` (feature `steam`) : SDK Steamworks côté serveur
//!   (`BeginAuthSession` + rappel `ValidateAuthTicketResponse`).
//!
//! SimpleEngine est un moteur : tous les tests utilisent l'App ID **480** (Spacewar,
//! l'application de test publique de Valve). Le jeu final met son propre App ID.

use std::sync::Arc;

use serde_json::Value;

use crate::LobbyError;
use crate::account::{Account, AccountId, AccountProof, IdentityProvider};
use crate::http::{HttpClient, url_encode};

/// App ID de test (Spacewar) utilisé par le moteur et ses tests.
pub const STEAM_TEST_APP_ID: u32 = 480;
/// API Web partenaire de Steam.
pub const STEAM_WEB_API: &str = "https://partner.steam-api.com";

fn reject(reason: impl Into<String>) -> LobbyError {
    LobbyError::AuthRejected {
        provider: "steam".into(),
        reason: reason.into(),
    }
}

/// Vérifie qu'un SteamID64 est plausible (17 chiffres, univers public `7656…`).
///
/// # Errors
/// [`LobbyError::AuthRejected`] sinon.
pub fn parse_steam_id(text: &str) -> Result<u64, LobbyError> {
    let id: u64 = text.trim().parse().map_err(|_| {
        reject(format!(
            "SteamID64 « {text} » illisible (17 chiffres attendus)"
        ))
    })?;
    if !(76_561_197_960_265_728..76_561_202_255_233_023).contains(&id) {
        return Err(reject(format!(
            "SteamID64 {id} hors de l'univers public (7656119…)"
        )));
    }
    Ok(id)
}

/// Encode un ticket en hexadécimal (pour [`AccountProof::credential`]).
#[must_use]
pub fn ticket_to_hex(ticket: &[u8]) -> String {
    ticket.iter().map(|b| format!("{b:02x}")).collect()
}

/// Décode un ticket hexadécimal.
///
/// # Errors
/// [`LobbyError::AuthRejected`] si le texte n'est pas de l'hexadécimal pair.
pub fn ticket_from_hex(hex: &str) -> Result<Vec<u8>, LobbyError> {
    let hex = hex.trim();
    if hex.is_empty() || !hex.len().is_multiple_of(2) || hex.len() > 4096 {
        return Err(reject(
            "ticket de session vide ou mal formé (hexadécimal pair attendu)",
        ));
    }
    (0..hex.len())
        .step_by(2)
        .map(|i| {
            u8::from_str_radix(&hex[i..i + 2], 16)
                .map_err(|_| reject("ticket de session : caractère non hexadécimal"))
        })
        .collect()
}

/// Validation par l'API Web de Steam (clé d'éditeur nécessaire).
pub struct SteamWebApiProvider {
    http: Arc<dyn HttpClient>,
    key: String,
    app_id: u32,
    api_base: String,
    identity: Option<String>,
}

impl SteamWebApiProvider {
    /// Avec la clé d'éditeur `key` et l'App ID (480 pour les tests).
    #[must_use]
    pub fn new(http: Arc<dyn HttpClient>, key: impl Into<String>, app_id: u32) -> Self {
        Self {
            http,
            key: key.into(),
            app_id,
            api_base: STEAM_WEB_API.into(),
            identity: None,
        }
    }

    /// Autre base d'API (tests).
    #[must_use]
    pub fn with_api(mut self, api_base: impl Into<String>) -> Self {
        self.api_base = api_base.into();
        self
    }

    /// Identité attendue dans le ticket (`GetAuthTicketForWebApi("…")`).
    #[must_use]
    pub fn with_identity(mut self, identity: impl Into<String>) -> Self {
        self.identity = Some(identity.into());
        self
    }
}

impl IdentityProvider for SteamWebApiProvider {
    fn name(&self) -> &'static str {
        "steam"
    }

    fn verify(&mut self, proof: &AccountProof) -> Result<Account, LobbyError> {
        ticket_from_hex(&proof.credential)?;
        let mut url = format!(
            "{}/ISteamUserAuth/AuthenticateUserTicket/v1/?key={}&appid={}&ticket={}",
            self.api_base.trim_end_matches('/'),
            url_encode(&self.key),
            self.app_id,
            url_encode(proof.credential.trim())
        );
        if let Some(identity) = &self.identity {
            url.push_str(&format!("&identity={}", url_encode(identity)));
        }
        let response = self.http.get(&url, &[])?;
        if response.status == 403 {
            return Err(reject(
                "clé d'API Web refusée (403) : il faut une clé d'éditeur de l'App ID visé",
            ));
        }
        let json: Value = serde_json::from_str(&response.body).map_err(|e| {
            reject(format!(
                "réponse AuthenticateUserTicket illisible (statut {}) : {e}",
                response.status
            ))
        })?;
        let root = &json["response"];
        if let Some(error) = root.get("error") {
            return Err(reject(format!(
                "ticket refusé par Steam : {} (code {})",
                error["errordesc"].as_str().unwrap_or("?"),
                error["errorcode"]
            )));
        }
        let params = &root["params"];
        if params["result"].as_str() != Some("OK") {
            return Err(reject(format!("résultat inattendu : {params}")));
        }
        if params["vacbanned"].as_bool() == Some(true)
            || params["publisherbanned"].as_bool() == Some(true)
        {
            return Err(reject("compte banni (VAC ou éditeur)"));
        }
        let steam_id = params["steamid"]
            .as_str()
            .ok_or_else(|| reject("steamid absent de la réponse"))?;
        let id = parse_steam_id(steam_id)?;
        if let Some(claimed) = &proof.user
            && parse_steam_id(claimed)? != id
        {
            return Err(reject(format!(
                "le ticket appartient à {id}, pas à {claimed}"
            )));
        }
        Ok(Account {
            id: AccountId::new("steam", &id.to_string())?,
            display_name: proof.user.clone().unwrap_or_else(|| id.to_string()),
        })
    }
}

#[cfg(feature = "steam")]
pub use sdk::{SteamworksProvider, client_proof};

#[cfg(feature = "steam")]
mod sdk {
    use std::sync::mpsc::{Receiver, channel};
    use std::time::{Duration, Instant};

    use steamworks::{CallbackHandle, Server, SteamId, ValidateAuthTicketResponse};

    use super::{parse_steam_id, reject, ticket_from_hex, ticket_to_hex};
    use crate::LobbyError;
    use crate::account::{Account, AccountId, AccountProof, IdentityProvider};

    /// Validation par le SDK Steamworks (serveur de jeu Steam initialisé).
    pub struct SteamworksProvider {
        server: Server,
        responses: Receiver<ValidateAuthTicketResponse>,
        _callback: CallbackHandle,
        timeout: Duration,
    }

    impl SteamworksProvider {
        /// Branche le fournisseur sur un serveur Steam déjà initialisé
        /// (`steamworks::Server::init`).
        #[must_use]
        pub fn new(server: Server) -> Self {
            let (tx, responses) = channel();
            let callback = server.register_callback(move |r: ValidateAuthTicketResponse| {
                let _ = tx.send(r);
            });
            Self {
                server,
                responses,
                _callback: callback,
                timeout: Duration::from_secs(5),
            }
        }
    }

    impl IdentityProvider for SteamworksProvider {
        fn name(&self) -> &'static str {
            "steam"
        }

        fn verify(&mut self, proof: &AccountProof) -> Result<Account, LobbyError> {
            let ticket = ticket_from_hex(&proof.credential)?;
            let claimed = proof
                .user
                .as_deref()
                .ok_or_else(|| reject("SteamID64 (`user`) manquant"))?;
            let id = parse_steam_id(claimed)?;
            let steam_id = SteamId::from_raw(id);
            self.server
                .begin_authentication_session(steam_id, &ticket)
                .map_err(|e| reject(format!("BeginAuthSession : {e}")))?;
            let deadline = Instant::now() + self.timeout;
            while Instant::now() < deadline {
                self.server.run_callbacks();
                while let Ok(response) = self.responses.try_recv() {
                    if response.steam_id.raw() != id {
                        continue;
                    }
                    return match response.response {
                        Ok(()) => Ok(Account {
                            id: AccountId::new("steam", &id.to_string())?,
                            display_name: id.to_string(),
                        }),
                        Err(e) => {
                            self.server.end_authentication_session(steam_id);
                            Err(reject(format!("ticket refusé par Steam : {e}")))
                        }
                    };
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            self.server.end_authentication_session(steam_id);
            Err(reject(format!(
                "pas de réponse de Steam en {} s",
                self.timeout.as_secs()
            )))
        }
    }

    /// Preuve à joindre au `hello`, côté client Steam (`server` : SteamID du serveur visé,
    /// ou celui du joueur s'il est inconnu).
    #[must_use]
    pub fn client_proof(client: &steamworks::Client, server: SteamId) -> AccountProof {
        let user = client.user();
        let (_ticket, bytes) = user.authentication_session_ticket_with_steam_id(server);
        AccountProof {
            provider: "steam".into(),
            credential: ticket_to_hex(&bytes),
            user: Some(user.steam_id().raw().to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_and_ids() {
        assert_eq!(
            ticket_from_hex(&ticket_to_hex(&[0, 255, 16])).unwrap(),
            vec![0, 255, 16]
        );
        assert!(ticket_from_hex("abc").is_err());
        assert!(ticket_from_hex("zz").is_err());
        assert_eq!(
            parse_steam_id("76561198000000000").unwrap(),
            76_561_198_000_000_000
        );
        assert!(parse_steam_id("42").is_err());
    }
}
