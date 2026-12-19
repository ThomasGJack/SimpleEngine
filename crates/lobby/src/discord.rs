//! Comptes Discord (OAuth2, portée `identify`).
//!
//! Côté client (lanceur) : [`DiscordOAuth::authorize_url`] → le joueur accepte dans son
//! navigateur → Discord renvoie un `code` sur `redirect_uri` → [`DiscordOAuth::exchange_code`]
//! donne un jeton d'accès, joint au `hello` dans une [`AccountProof`] `discord`.
//! Côté serveur : [`DiscordProvider`] lit `GET /users/@me` avec ce jeton et en tire le
//! compte `discord:<id>`. Le secret de l'application ne quitte jamais le lanceur / backend.

use std::sync::Arc;

use serde::Deserialize;

use crate::LobbyError;
use crate::account::{Account, AccountId, AccountProof, IdentityProvider};
use crate::http::{HttpClient, url_encode};

/// Base de l'API Discord.
pub const DISCORD_API: &str = "https://discord.com/api/v10";
/// Page d'autorisation OAuth2.
pub const DISCORD_AUTHORIZE: &str = "https://discord.com/oauth2/authorize";

/// Application Discord (portail développeur) pour le flux OAuth2.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscordOAuth {
    /// Identifiant de l'application.
    pub client_id: String,
    /// Secret de l'application (jamais envoyé au serveur de jeu).
    pub client_secret: String,
    /// URL de retour déclarée dans le portail (ex. `http://127.0.0.1:53134/callback`).
    pub redirect_uri: String,
    /// Base de l'API (remplaçable pour les tests).
    pub api_base: String,
    /// Page d'autorisation (remplaçable pour les tests).
    pub authorize_base: String,
}

/// Jetons renvoyés par l'échange du code.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DiscordTokens {
    /// Jeton d'accès (à mettre dans [`AccountProof::credential`]).
    pub access_token: String,
    /// Type (`Bearer`).
    pub token_type: String,
    /// Durée de validité (s).
    pub expires_in: u64,
    /// Jeton de renouvellement.
    #[serde(default)]
    pub refresh_token: Option<String>,
    /// Portées accordées.
    #[serde(default)]
    pub scope: String,
}

/// Utilisateur Discord (`GET /users/@me`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DiscordUser {
    /// Snowflake (id stable).
    pub id: String,
    /// Nom d'utilisateur.
    pub username: String,
    /// Nom affiché.
    #[serde(default)]
    pub global_name: Option<String>,
}

impl DiscordUser {
    /// Compte SimpleEngine correspondant.
    ///
    /// # Errors
    /// [`LobbyError::InvalidAccount`] si l'id est vide.
    pub fn account(&self) -> Result<Account, LobbyError> {
        Ok(Account {
            id: AccountId::new("discord", &self.id)?,
            display_name: self
                .global_name
                .clone()
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| self.username.clone()),
        })
    }
}

fn reject(reason: impl Into<String>) -> LobbyError {
    LobbyError::AuthRejected {
        provider: "discord".into(),
        reason: reason.into(),
    }
}

/// Lit l'utilisateur à partir d'un jeton d'accès.
///
/// # Errors
/// [`LobbyError::AuthRejected`] (jeton invalide, 401) ou [`LobbyError::Http`].
pub fn fetch_user(
    http: &dyn HttpClient,
    api_base: &str,
    access_token: &str,
) -> Result<DiscordUser, LobbyError> {
    if access_token.trim().is_empty() {
        return Err(reject("jeton d'accès vide"));
    }
    let url = format!("{}/users/@me", api_base.trim_end_matches('/'));
    let auth = format!("Bearer {access_token}");
    let response = http.get(&url, &[("Authorization", auth.as_str())])?;
    if response.status == 401 {
        return Err(reject(
            "jeton d'accès refusé par Discord (expiré ou révoqué) : reconnecte-toi",
        ));
    }
    if !response.is_success() {
        return Err(LobbyError::Http {
            url,
            reason: format!("statut {} : {}", response.status, response.body),
        });
    }
    serde_json::from_str(&response.body)
        .map_err(|e| reject(format!("réponse /users/@me illisible : {e}")))
}

impl DiscordOAuth {
    /// Application avec les URL officielles de Discord.
    #[must_use]
    pub fn new(
        client_id: impl Into<String>,
        client_secret: impl Into<String>,
        redirect_uri: impl Into<String>,
    ) -> Self {
        Self {
            client_id: client_id.into(),
            client_secret: client_secret.into(),
            redirect_uri: redirect_uri.into(),
            api_base: DISCORD_API.into(),
            authorize_base: DISCORD_AUTHORIZE.into(),
        }
    }

    /// URL à ouvrir dans le navigateur du joueur (`state` : valeur aléatoire anti-CSRF,
    /// à comparer au retour).
    #[must_use]
    pub fn authorize_url(&self, state: &str) -> String {
        format!(
            "{}?response_type=code&client_id={}&scope=identify&state={}&redirect_uri={}&prompt=none",
            self.authorize_base,
            url_encode(&self.client_id),
            url_encode(state),
            url_encode(&self.redirect_uri)
        )
    }

    /// Échange le `code` reçu sur `redirect_uri` contre des jetons.
    ///
    /// # Errors
    /// [`LobbyError::AuthRejected`] (code invalide ou déjà utilisé) ou [`LobbyError::Http`].
    pub fn exchange_code(
        &self,
        http: &dyn HttpClient,
        code: &str,
    ) -> Result<DiscordTokens, LobbyError> {
        let url = format!("{}/oauth2/token", self.api_base.trim_end_matches('/'));
        let form = [
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", self.redirect_uri.as_str()),
            ("client_id", self.client_id.as_str()),
            ("client_secret", self.client_secret.as_str()),
        ];
        let response = http.post_form(
            &url,
            &[("Content-Type", "application/x-www-form-urlencoded")],
            &form,
        )?;
        if response.status == 400 || response.status == 401 {
            return Err(reject(format!(
                "échange du code refusé ({}) : code expiré, déjà utilisé ou redirect_uri différente de celle du portail ; réponse : {}",
                response.status, response.body
            )));
        }
        if !response.is_success() {
            return Err(LobbyError::Http {
                url,
                reason: format!("statut {} : {}", response.status, response.body),
            });
        }
        serde_json::from_str(&response.body)
            .map_err(|e| reject(format!("réponse /oauth2/token illisible : {e}")))
    }

    /// Lit l'utilisateur connecté avec ce jeton.
    ///
    /// # Errors
    /// Voir [`fetch_user`].
    pub fn fetch_user(
        &self,
        http: &dyn HttpClient,
        access_token: &str,
    ) -> Result<DiscordUser, LobbyError> {
        fetch_user(http, &self.api_base, access_token)
    }
}

/// Fournisseur d'identité Discord côté serveur.
pub struct DiscordProvider {
    http: Arc<dyn HttpClient>,
    api_base: String,
}

impl DiscordProvider {
    /// Avec ce client HTTP et l'API officielle.
    #[must_use]
    pub fn new(http: Arc<dyn HttpClient>) -> Self {
        Self::with_api(http, DISCORD_API)
    }

    /// Avec une autre base d'API (tests).
    #[must_use]
    pub fn with_api(http: Arc<dyn HttpClient>, api_base: impl Into<String>) -> Self {
        Self {
            http,
            api_base: api_base.into(),
        }
    }
}

impl IdentityProvider for DiscordProvider {
    fn name(&self) -> &'static str {
        "discord"
    }

    fn verify(&mut self, proof: &AccountProof) -> Result<Account, LobbyError> {
        fetch_user(self.http.as_ref(), &self.api_base, &proof.credential)?.account()
    }
}
