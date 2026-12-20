//! Comptes joueurs : identifiant stable « fournisseur:id », preuve envoyée par le client,
//! fournisseurs d'identité (dev, Steam, Discord) et vérification en arrière-plan.
//!
//! Le client joint une [`AccountProof`] à son `hello` ; le serveur la confie à un
//! [`Authenticator`] (fil dédié : la vérification Steam / Discord peut prendre une
//! seconde et ne doit pas bloquer le tick) puis lit le résultat au tick suivant.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;

use serde::{Deserialize, Serialize};

use crate::LobbyError;

/// Longueur maximale d'un identifiant de compte.
pub const MAX_ACCOUNT_LEN: usize = 96;

/// Identifiant stable d'un compte : `fournisseur:id` (ex. `steam:76561198000000000`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct AccountId(String);

impl AccountId {
    /// Construit un identifiant à partir du fournisseur et de l'id chez ce fournisseur.
    ///
    /// # Errors
    /// [`LobbyError::InvalidAccount`] si l'un des deux est vide ou contient des caractères
    /// interdits (espaces, `:` dans le fournisseur…).
    pub fn new(provider: &str, id: &str) -> Result<Self, LobbyError> {
        Self::parse(&format!("{provider}:{id}"))
    }

    /// Lit `fournisseur:id`.
    ///
    /// # Errors
    /// [`LobbyError::InvalidAccount`] avec la raison.
    pub fn parse(text: &str) -> Result<Self, LobbyError> {
        let text = text.trim();
        let invalid = |reason: &str| LobbyError::InvalidAccount {
            id: text.to_owned(),
            reason: reason.to_owned(),
        };
        let Some((provider, id)) = text.split_once(':') else {
            return Err(invalid("« : » manquant"));
        };
        if provider.is_empty() || id.is_empty() {
            return Err(invalid("fournisseur ou id vide"));
        }
        if text.len() > MAX_ACCOUNT_LEN {
            return Err(invalid(&format!("plus de {MAX_ACCOUNT_LEN} caractères")));
        }
        if !provider
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        {
            return Err(invalid(
                "le fournisseur ne contient que des minuscules, chiffres et _",
            ));
        }
        if id.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(invalid(
                "l'id contient un espace ou un caractère de contrôle",
            ));
        }
        Ok(Self(text.to_owned()))
    }

    /// Texte complet `fournisseur:id`.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Fournisseur (`steam`, `discord`, `dev`…).
    #[must_use]
    pub fn provider(&self) -> &str {
        self.0.split_once(':').map_or("", |(p, _)| p)
    }

    /// Id chez le fournisseur.
    #[must_use]
    pub fn local_id(&self) -> &str {
        self.0.split_once(':').map_or("", |(_, id)| id)
    }

    /// Clé de session persistée liée à ce compte (phase 10 : `se_persist` range les joueurs
    /// par jeton). Le serveur ne l'accepte en reprise que si le compte a été vérifié.
    #[must_use]
    pub fn session_key(&self) -> String {
        format!("account:{}", self.0)
    }
}

impl fmt::Display for AccountId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl TryFrom<String> for AccountId {
    type Error = LobbyError;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(&value)
    }
}

impl From<AccountId> for String {
    fn from(value: AccountId) -> Self {
        value.0
    }
}

/// Preuve d'identité jointe au `hello` du client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountProof {
    /// Fournisseur : `steam`, `discord`, `dev`.
    pub provider: String,
    /// Steam : ticket de session en hexadécimal ; Discord : jeton d'accès OAuth2 ;
    /// dev : secret partagé (vide si le serveur n'en demande pas).
    pub credential: String,
    /// Steam : SteamID64 annoncé ; dev : nom du compte. Ignoré par Discord.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
}

impl AccountProof {
    /// Preuve du fournisseur de développement (aucune vérification réelle).
    #[must_use]
    pub fn dev(user: &str) -> Self {
        Self {
            provider: "dev".into(),
            credential: String::new(),
            user: Some(user.to_owned()),
        }
    }
}

/// Compte vérifié.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    /// Identifiant stable.
    pub id: AccountId,
    /// Nom affiché chez le fournisseur.
    pub display_name: String,
}

/// Fournisseur d'identité : vérifie une preuve et renvoie le compte. Appelé sur le fil de
/// l'[`Authenticator`], peut bloquer (requête HTTP, attente d'un rappel Steam).
pub trait IdentityProvider: Send {
    /// Nom du fournisseur (`steam`, `discord`, `dev`), identique à [`AccountProof::provider`].
    fn name(&self) -> &'static str;
    /// Vérifie la preuve.
    ///
    /// # Errors
    /// [`LobbyError::AuthRejected`] (preuve fausse, expirée) ou [`LobbyError::Http`].
    fn verify(&mut self, proof: &AccountProof) -> Result<Account, LobbyError>;
}

/// Fournisseur de développement : le client choisit son nom (`dev:<nom>`), avec un secret
/// partagé optionnel. À n'utiliser qu'en local ou entre testeurs de confiance.
#[derive(Debug, Clone, Default)]
pub struct DevProvider {
    secret: Option<String>,
}

impl DevProvider {
    /// Sans secret : tout nom est accepté.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Exige `credential == secret`.
    #[must_use]
    pub fn with_secret(secret: impl Into<String>) -> Self {
        Self {
            secret: Some(secret.into()),
        }
    }
}

impl IdentityProvider for DevProvider {
    fn name(&self) -> &'static str {
        "dev"
    }

    fn verify(&mut self, proof: &AccountProof) -> Result<Account, LobbyError> {
        let reject = |reason: &str| LobbyError::AuthRejected {
            provider: "dev".into(),
            reason: reason.into(),
        };
        if let Some(secret) = &self.secret
            && &proof.credential != secret
        {
            return Err(reject("secret de développement incorrect"));
        }
        let user = proof
            .user
            .as_deref()
            .map(str::trim)
            .filter(|u| !u.is_empty())
            .ok_or_else(|| reject("nom de compte (`user`) manquant"))?;
        Ok(Account {
            id: AccountId::new("dev", user)?,
            display_name: user.to_owned(),
        })
    }
}

/// Ensemble des fournisseurs actifs d'un serveur.
#[derive(Default)]
pub struct Accounts {
    providers: BTreeMap<&'static str, Box<dyn IdentityProvider>>,
}

impl fmt::Debug for Accounts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Accounts")
            .field("providers", &self.names())
            .finish()
    }
}

impl Accounts {
    /// Aucun fournisseur.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Ajoute (ou remplace) un fournisseur.
    #[must_use]
    pub fn with(mut self, provider: impl IdentityProvider + 'static) -> Self {
        self.add(Box::new(provider));
        self
    }

    /// Ajoute (ou remplace) un fournisseur.
    pub fn add(&mut self, provider: Box<dyn IdentityProvider>) {
        self.providers.insert(provider.name(), provider);
    }

    /// Noms des fournisseurs actifs.
    #[must_use]
    pub fn names(&self) -> Vec<&'static str> {
        self.providers.keys().copied().collect()
    }

    /// Vérifie une preuve avec le bon fournisseur.
    ///
    /// # Errors
    /// [`LobbyError::UnknownProvider`] ou l'erreur du fournisseur.
    pub fn verify(&mut self, proof: &AccountProof) -> Result<Account, LobbyError> {
        let known = self.names().join(", ");
        let provider = self
            .providers
            .get_mut(proof.provider.as_str())
            .ok_or_else(|| LobbyError::UnknownProvider {
                provider: proof.provider.clone(),
                known: if known.is_empty() {
                    "aucun".into()
                } else {
                    known
                },
            })?;
        provider.verify(proof)
    }
}

/// Résultat d'une vérification : (numéro de demande, compte ou erreur lisible).
pub type AuthOutcome = (u64, Result<Account, String>);

/// Vérifie les preuves sur un fil dédié. `submit` ne bloque jamais ; `poll` rend les
/// résultats arrivés.
pub struct Authenticator {
    requests: Option<Sender<(u64, AccountProof)>>,
    results: Receiver<AuthOutcome>,
    providers: Vec<&'static str>,
    thread: Option<JoinHandle<()>>,
}

impl fmt::Debug for Authenticator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Authenticator")
            .field("providers", &self.providers)
            .finish()
    }
}

impl Authenticator {
    /// Lance le fil de vérification.
    ///
    /// # Errors
    /// [`LobbyError::Config`] si le fil ne peut pas être créé.
    pub fn start(mut accounts: Accounts) -> Result<Self, LobbyError> {
        let providers = accounts.names();
        let (tx, rx) = channel::<(u64, AccountProof)>();
        let (out_tx, results) = channel::<AuthOutcome>();
        let thread = std::thread::Builder::new()
            .name("se_lobby.auth".into())
            .spawn(move || {
                while let Ok((id, proof)) = rx.recv() {
                    let outcome = accounts.verify(&proof).map_err(|e| e.to_string());
                    if out_tx.send((id, outcome)).is_err() {
                        break;
                    }
                }
            })
            .map_err(|e| LobbyError::Config(format!("fil d'authentification : {e}")))?;
        Ok(Self {
            requests: Some(tx),
            results,
            providers,
            thread: Some(thread),
        })
    }

    /// Fournisseurs actifs.
    #[must_use]
    pub fn providers(&self) -> &[&'static str] {
        &self.providers
    }

    /// Demande la vérification de `proof` ; le résultat portera `id`.
    pub fn submit(&self, id: u64, proof: AccountProof) {
        if let Some(tx) = &self.requests {
            let _ = tx.send((id, proof));
        }
    }

    /// Résultats arrivés depuis le dernier appel.
    pub fn poll(&self) -> Vec<AuthOutcome> {
        self.results.try_iter().collect()
    }
}

impl Drop for Authenticator {
    fn drop(&mut self) {
        self.requests = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_ids() {
        let id = AccountId::parse("steam:76561198000000000").unwrap();
        assert_eq!(id.provider(), "steam");
        assert_eq!(id.local_id(), "76561198000000000");
        assert_eq!(id.session_key(), "account:steam:76561198000000000");
        assert!(AccountId::parse("steam").is_err());
        assert!(AccountId::parse("Steam:1").is_err());
        let err = AccountId::parse("dev:a b").unwrap_err().to_string();
        assert!(err.contains("fournisseur:id"), "{err}");
        let json = serde_json::to_string(&id).unwrap();
        assert_eq!(json, "\"steam:76561198000000000\"");
        assert!(serde_json::from_str::<AccountId>("\"nope\"").is_err());
    }

    #[test]
    fn dev_provider_and_dispatch() {
        let mut accounts = Accounts::new().with(DevProvider::with_secret("s3"));
        let mut proof = AccountProof::dev("alice");
        let err = accounts.verify(&proof).unwrap_err().to_string();
        assert!(err.contains("secret"), "{err}");
        proof.credential = "s3".into();
        assert_eq!(accounts.verify(&proof).unwrap().id.as_str(), "dev:alice");
        proof.provider = "discord".into();
        let err = accounts.verify(&proof).unwrap_err().to_string();
        assert!(err.contains("fournisseurs actifs : dev"), "{err}");
    }

    #[test]
    fn authenticator_thread() {
        let auth = Authenticator::start(Accounts::new().with(DevProvider::new())).unwrap();
        auth.submit(7, AccountProof::dev("bob"));
        auth.submit(8, AccountProof::dev(""));
        let mut got = Vec::new();
        for _ in 0..200 {
            got.extend(auth.poll());
            if got.len() == 2 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].0, 7);
        assert_eq!(got[0].1.as_ref().unwrap().id.as_str(), "dev:bob");
        assert!(got[1].1.is_err());
    }
}
