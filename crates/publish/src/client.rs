//! Envoi d'un jeu à un service de publication. Seules les données absentes du service partent :
//! corriger le titre d'un jeu n'envoie pas de nouveau son archive.

use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{PageSheet, PublishError, Visibility};

/// Taille maximale d'une réponse lue.
const MAX_RESPONSE: u64 = 4 * 1024 * 1024;

/// Demande de publication d'une version. Les fichiers sont nommés par leur empreinte SHA-256.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Upload {
    /// Jeu à mettre à jour ; absent : nouveau jeu.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game: Option<String>,
    /// Page du jeu.
    pub sheet: PageSheet,
    /// Version du jeu, écrite par son auteur.
    pub game_version: String,
    /// Moteur dont le jeu a besoin.
    pub engine: String,
    /// Le jeu demande WebGPU.
    pub three_d: bool,
    /// Archive du jeu.
    pub pak: String,
    /// Image de la page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// Licences du jeu et du moteur.
    pub licences: String,
}

/// Version d'un jeu publié.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionInfo {
    /// Numéro, à partir de 1.
    pub number: u32,
    /// Version écrite par l'auteur.
    pub game_version: String,
    /// Date d'envoi (secondes depuis 1970).
    pub created: u64,
    /// Taille de l'archive (octets).
    pub bytes: u64,
}

/// Jeu publié, vu par son auteur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Published {
    /// Identifiant du jeu : il ne change jamais.
    pub game: String,
    /// Titre.
    pub title: String,
    /// Lien à donner aux joueurs.
    pub link: String,
    /// Qui peut trouver le jeu.
    pub visibility: Visibility,
    /// `online`, `review` (public, en attente de relecture), `hidden` (signalé, en attente de
    /// relecture) ou `removed`.
    pub state: String,
    /// Raison d'un retrait.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
    /// Version jouée en ce moment.
    pub live: u32,
    /// Versions gardées.
    pub versions: Vec<VersionInfo>,
}

/// Accès à un service de publication.
#[derive(Debug, Clone)]
pub struct Service {
    agent: ureq::Agent,
    url: String,
    token: Option<String>,
}

/// Empreinte SHA-256 et taille d'un fichier, sans le garder en mémoire.
pub(crate) fn file_hash(path: &Path) -> Result<(String, u64), PublishError> {
    use sha2::Digest;
    use std::fmt::Write as _;
    let mut file = File::open(path).map_err(|e| PublishError::file(path, e))?;
    let mut hash = sha2::Sha256::new();
    let mut buffer = vec![0; 1 << 16];
    let mut size = 0;
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|e| PublishError::file(path, e))?;
        if read == 0 {
            break;
        }
        hash.update(&buffer[..read]);
        size += read as u64;
    }
    let mut text = String::with_capacity(64);
    for byte in hash.finalize() {
        let _ = write!(text, "{byte:02x}");
    }
    Ok((text, size))
}

impl Service {
    /// Accès au service `url` (`https://`, ou `http://` sur ce PC). N'ouvre aucune connexion.
    ///
    /// # Errors
    /// Adresse refusée.
    pub fn new(url: &str, token: Option<&str>) -> Result<Self, PublishError> {
        Ok(Self {
            agent: ureq::Agent::config_builder()
                // Un envoi de 200 Mo à 5 Mbit/s prend 6 minutes.
                .timeout_connect(Some(Duration::from_secs(15)))
                .timeout_global(Some(Duration::from_secs(30 * 60)))
                .http_status_as_error(false)
                // Un « oui » donné pour un service ne vaut pas pour un autre.
                .max_redirects(0)
                .user_agent("SimpleEngine")
                .build()
                .into(),
            url: se_creator::check_url(url)?,
            token: token.map(str::to_owned),
        })
    }

    /// Adresse du service.
    #[must_use]
    pub fn url(&self) -> &str {
        &self.url
    }

    fn fail(&self, reason: impl std::fmt::Display) -> PublishError {
        PublishError::Service {
            url: self.url.clone(),
            reason: reason.to_string(),
        }
    }

    fn send(
        &self,
        method: &str,
        path: &str,
        body: impl ureq::AsSendBody,
    ) -> Result<(u16, Value), PublishError> {
        let mut request = ureq::http::Request::builder()
            .method(method)
            .uri(format!("{}{path}", self.url));
        if let Some(token) = &self.token {
            request = request.header("Authorization", format!("Bearer {token}"));
        }
        // Un fichier refusé (trop gros, service plein) l'est avant de partir, pas au milieu.
        if method == "PUT" {
            request = request.header("Expect", "100-continue");
        }
        let request = request.body(body).map_err(|e| self.fail(e))?;
        let mut response = self.agent.run(request).map_err(|e| self.fail(e))?;
        let status = response.status().as_u16();
        let bytes = response
            .body_mut()
            .with_config()
            .limit(MAX_RESPONSE)
            .read_to_vec()
            .map_err(|e| self.fail(e))?;
        Ok((
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        ))
    }

    /// Réponse d'un appel réussi.
    pub(crate) fn json(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value, PublishError> {
        let body = body.map(Value::to_string).unwrap_or_default();
        let (status, value) = self.send(method, path, body)?;
        self.accepted(status, value)
    }

    fn accepted(&self, status: u16, value: Value) -> Result<Value, PublishError> {
        if (200..300).contains(&status) {
            return Ok(value);
        }
        Err(self.fail(match value["error"].as_str() {
            Some(reason) => reason.to_owned(),
            None => format!("réponse inattendue ({status})"),
        }))
    }

    fn read<T: serde::de::DeserializeOwned>(&self, value: Value) -> Result<T, PublishError> {
        serde_json::from_value(value).map_err(|e| self.fail(format!("réponse illisible : {e}")))
    }

    /// Ouvre un compte sans adresse ni mot de passe et rend sa clé.
    ///
    /// # Errors
    /// Service injoignable.
    pub fn open_account(&self) -> Result<String, PublishError> {
        let value = self.json("POST", "/v1/comptes", None)?;
        value["key"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| self.fail("pas de clé de compte"))
    }

    /// Efface le compte et tous ses jeux.
    ///
    /// # Errors
    /// Service injoignable ou clé refusée.
    pub fn close_account(&self) -> Result<(), PublishError> {
        self.json("DELETE", "/v1/comptes", None).map(|_| ())
    }

    /// Publie `upload` : envoie l'archive `pak` et l'image si le service ne les a pas déjà.
    ///
    /// # Errors
    /// Refus du service (limite, moteur inconnu, compte) ou réseau coupé.
    pub fn publish(
        &self,
        upload: &Upload,
        pak: &Path,
        image: Option<&[u8]>,
    ) -> Result<Published, PublishError> {
        let body = serde_json::to_string(upload).map_err(|e| self.fail(e))?;
        // Deux tours suffisent : ce qui manque part après la première réponse.
        for last in [false, true] {
            let (status, value) = self.send("POST", "/v1/jeux", body.as_str())?;
            let missing: Vec<String> =
                serde_json::from_value(value["missing"].clone()).unwrap_or_default();
            if missing.is_empty() || last {
                return self.read(self.accepted(status, value)?);
            }
            for hash in missing {
                let path = format!("/v1/objets/{hash}");
                let (status, value) = if hash == upload.pak {
                    let file = File::open(pak).map_err(|e| PublishError::file(pak, e))?;
                    self.send("PUT", &path, file)?
                } else {
                    self.send("PUT", &path, image.unwrap_or_default())?
                };
                self.accepted(status, value)?;
            }
        }
        Err(self.fail("envoi incomplet"))
    }

    /// Jeux publiés avec ce compte.
    ///
    /// # Errors
    /// Service injoignable ou clé refusée.
    pub fn games(&self) -> Result<Vec<Published>, PublishError> {
        self.read(self.json("GET", "/v1/jeux", None)?["games"].take())
    }

    /// Un jeu de ce compte.
    ///
    /// # Errors
    /// Jeu inconnu, avec la liste des jeux du compte.
    pub fn game(&self, id: &str) -> Result<Published, PublishError> {
        let games = self.games()?;
        let known: Vec<String> = games
            .iter()
            .map(|g| format!("{} ({})", g.game, g.title))
            .collect();
        games.into_iter().find(|g| g.game == id).ok_or_else(|| {
            self.fail(format!(
                "jeu « {id} » introuvable ; jeux de ce compte : {}",
                known.join(", ")
            ))
        })
    }

    /// Remet en ligne la version `number` d'un jeu, au même lien.
    ///
    /// # Errors
    /// Version inconnue.
    pub fn roll_back(&self, game: &str, number: u32) -> Result<Published, PublishError> {
        let body = json!({ "version": number });
        self.read(self.json("POST", &format!("/v1/jeux/{game}/version"), Some(&body))?)
    }

    /// Change qui peut trouver le jeu. Le lien change : l'ancien ne répond plus.
    ///
    /// # Errors
    /// Jeu inconnu.
    pub fn set_visibility(&self, game: &str, to: Visibility) -> Result<Published, PublishError> {
        let body = json!({ "visibility": to });
        self.read(self.json("POST", &format!("/v1/jeux/{game}/visibilite"), Some(&body))?)
    }

    /// Efface un jeu et toutes ses versions.
    ///
    /// # Errors
    /// Jeu inconnu.
    pub fn delete(&self, game: &str) -> Result<(), PublishError> {
        self.json("DELETE", &format!("/v1/jeux/{game}"), None)
            .map(|_| ())
    }
}
