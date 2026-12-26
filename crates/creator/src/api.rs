//! Client HTTP du serveur du créateur : envois du jeu, lecture par l'éditeur.

use std::time::Duration;

use serde_json::Value;

use crate::group::CrashUpload;
use crate::{CreatorError, PlaySession};

/// Taille maximale d'une réponse lue.
const MAX_RESPONSE: u64 = 64 * 1024 * 1024;

/// Vérifie l'adresse d'un serveur : `https://`, ou `http://` sur cette machine. Renvoie
/// l'adresse sans « / » final.
///
/// # Errors
/// [`CreatorError::Url`].
pub fn check_url(url: &str) -> Result<String, CreatorError> {
    let url = url.trim().trim_end_matches('/');
    let refused = || CreatorError::Url(url.to_owned());
    let host_of = |rest: &str| {
        let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
        // « http://127.0.0.1@ailleurs.example » n'est pas cette machine.
        (!host.is_empty() && !host.contains(['@', ' '])).then(|| host.to_owned())
    };
    if let Some(rest) = url.strip_prefix("https://") {
        return host_of(rest).map(|_| url.to_owned()).ok_or_else(refused);
    }
    let host = url
        .strip_prefix("http://")
        .and_then(host_of)
        .ok_or_else(refused)?;
    let name = host
        .rsplit_once(':')
        .map_or(host.as_str(), |(name, _)| name);
    if matches!(name, "127.0.0.1" | "localhost" | "[::1]") {
        Ok(url.to_owned())
    } else {
        Err(refused())
    }
}

/// Accès à un serveur pour un jeu.
#[derive(Debug, Clone)]
pub struct CreatorApi {
    agent: ureq::Agent,
    url: String,
    game: String,
    /// Jeton du créateur, ou clé du compte de sauvegarde.
    token: Option<String>,
}

impl CreatorApi {
    /// Accès au serveur `url` pour `game`. N'ouvre aucune connexion.
    ///
    /// # Errors
    /// Adresse ou nom de jeu refusés.
    pub fn new(url: &str, game: &str, token: Option<&str>) -> Result<Self, CreatorError> {
        crate::check_game(game)?;
        Ok(Self {
            agent: ureq::Agent::config_builder()
                .timeout_global(Some(Duration::from_secs(20)))
                .http_status_as_error(false)
                // Un accord donné pour un serveur ne vaut pas pour un autre.
                .max_redirects(0)
                .user_agent("SimpleEngine")
                .build()
                .into(),
            url: check_url(url)?,
            game: game.to_owned(),
            token: token.map(str::to_owned),
        })
    }

    /// Le même serveur avec un autre jeton.
    #[must_use]
    pub fn with_token(&self, token: &str) -> Self {
        Self {
            token: Some(token.to_owned()),
            ..self.clone()
        }
    }

    pub(crate) fn call(
        &self,
        method: &str,
        path: &str,
        body: Option<&[u8]>,
    ) -> Result<(u16, Vec<u8>), CreatorError> {
        let url = format!("{}/v1/jeux/{}{path}", self.url, self.game);
        let network = |reason: String| CreatorError::Network {
            url: self.url.clone(),
            reason,
        };
        let mut request = ureq::http::Request::builder().method(method).uri(&url);
        if let Some(token) = &self.token {
            request = request.header("Authorization", format!("Bearer {token}"));
        }
        let request = request
            .body(body.unwrap_or_default().to_vec())
            .map_err(|e| network(e.to_string()))?;
        let mut response = self
            .agent
            .run(request)
            .map_err(|e| network(e.to_string()))?;
        let status = response.status().as_u16();
        let bytes = response
            .body_mut()
            .with_config()
            .limit(MAX_RESPONSE)
            .read_to_vec()
            .map_err(|e| network(e.to_string()))?;
        Ok((status, bytes))
    }

    pub(crate) fn json(
        &self,
        method: &str,
        path: &str,
        body: Option<&[u8]>,
    ) -> Result<Value, CreatorError> {
        let (status, bytes) = self.call(method, path, body)?;
        let value: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        if (200..300).contains(&status) {
            return Ok(value);
        }
        Err(CreatorError::Refused {
            status,
            reason: value["error"]
                .as_str()
                .map_or_else(|| "réponse inattendue".to_owned(), str::to_owned),
        })
    }

    /// Envoie un rapport de plantage.
    ///
    /// # Errors
    /// Serveur injoignable ou rapport refusé.
    pub fn send_crash(&self, crash: &CrashUpload) -> Result<(), CreatorError> {
        let body = serde_json::to_vec(crash).unwrap_or_default();
        self.json("POST", "/plantages", Some(&body)).map(|_| ())
    }

    /// Envoie (ou remplace) une partie.
    ///
    /// # Errors
    /// Serveur injoignable ou partie refusée.
    pub fn send_session(&self, session: &PlaySession) -> Result<(), CreatorError> {
        let body = serde_json::to_vec(session).unwrap_or_default();
        self.json("POST", "/parties", Some(&body)).map(|_| ())
    }

    /// Tout ce que le serveur garde d'un joueur.
    ///
    /// # Errors
    /// Serveur injoignable.
    pub fn player_data(&self, player: &str) -> Result<Value, CreatorError> {
        self.json("GET", &format!("/joueurs/{player}"), None)
    }

    /// Efface tout ce que le serveur garde d'un joueur.
    ///
    /// # Errors
    /// Serveur injoignable.
    pub fn erase_player(&self, player: &str) -> Result<Value, CreatorError> {
        self.json("DELETE", &format!("/joueurs/{player}"), None)
    }

    /// Tableau de bord (jeton du créateur).
    ///
    /// # Errors
    /// Serveur injoignable ou jeton refusé.
    pub fn dashboard(&self, days: u32, inactive_days: u32) -> Result<Value, CreatorError> {
        self.json(
            "GET",
            &format!("/tableau?jours={days}&inactif={inactive_days}"),
            None,
        )
    }

    /// Fiches de plantage (jeton du créateur).
    ///
    /// # Errors
    /// Serveur injoignable ou jeton refusé.
    pub fn crashes(&self) -> Result<Value, CreatorError> {
        self.json("GET", "/plantages", None)
    }

    /// Une fiche complète, avec sa pile d'appels (jeton du créateur).
    ///
    /// # Errors
    /// Serveur injoignable, jeton refusé ou fiche inconnue.
    pub fn crash(&self, id: &str) -> Result<Value, CreatorError> {
        self.json("GET", &format!("/plantages/{id}"), None)
    }

    /// Marque une fiche corrigée ou non (jeton du créateur).
    ///
    /// # Errors
    /// Serveur injoignable, jeton refusé ou fiche inconnue.
    pub fn set_fixed(&self, id: &str, fixed: bool) -> Result<Value, CreatorError> {
        let body = serde_json::json!({ "fixed": fixed }).to_string();
        self.json("POST", &format!("/plantages/{id}"), Some(body.as_bytes()))
    }

    /// Adresse GitHub qui ouvre la tâche d'une fiche, déjà remplie, ou retrouve celle qui existe
    /// (jeton du créateur). `again` : en refaire une.
    ///
    /// # Errors
    /// Serveur injoignable, jeton refusé, fiche inconnue ou dépôt non réglé.
    pub fn issue(&self, id: &str, again: bool) -> Result<Value, CreatorError> {
        let body = serde_json::json!({ "again": again }).to_string();
        let path = format!("/plantages/{id}/tache");
        self.json("POST", &path, Some(body.as_bytes()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_https_leaves_the_machine() {
        for ok in [
            "https://jeu.example/stats/",
            "http://127.0.0.1:7950",
            "http://localhost",
            "http://[::1]:80",
        ] {
            assert!(check_url(ok).is_ok(), "{ok}");
        }
        for refused in [
            "http://jeu.example",
            "http://127.0.0.1.example",
            "http://127.0.0.1@jeu.example",
            "http://localhost:1@jeu.example",
            "ftp://127.0.0.1",
            "https://",
            "",
        ] {
            assert!(check_url(refused).is_err(), "{refused}");
        }
    }
}
