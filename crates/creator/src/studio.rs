//! Côté créateur, sur son PC : jetons d'accès de ses jeux et serveur d'essai local.
//!
//! Les jetons restent dans le dossier de l'utilisateur, jamais dans le projet : un `.seproj`
//! partagé ou publié n'ouvre donc pas le tableau de bord.

use std::collections::BTreeMap;
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::error::{read_json, write_json};
use crate::server::CreatorServer;
use crate::{CreatorApi, CreatorConfig, CreatorError, check_url};

/// Port du serveur d'essai.
pub const LOCAL_PORT: u16 = 7950;

const ACCESS_FILE: &str = "acces.json";

/// Accès du créateur à ses jeux, sur ce PC.
pub struct Studio {
    dir: PathBuf,
    server: Option<CreatorServer>,
}

fn key(url: &str, game: &str) -> String {
    format!("{url} {game}")
}

/// `true` pour une adresse de cette machine.
fn local_addr(url: &str) -> Option<SocketAddr> {
    let addr: SocketAddr = url.strip_prefix("http://")?.parse().ok()?;
    addr.ip().is_loopback().then_some(addr)
}

impl Studio {
    /// Accès rangés dans `dir` (dossier de l'utilisateur).
    #[must_use]
    pub fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_path_buf(),
            server: None,
        }
    }

    fn tokens(&self) -> Result<BTreeMap<String, String>, CreatorError> {
        Ok(read_json(&self.dir.join(ACCESS_FILE))?.unwrap_or_default())
    }

    /// Garde le jeton donné par le serveur `url` pour `game`.
    ///
    /// # Errors
    /// Adresse refusée ou disque plein.
    pub fn keep_token(&self, url: &str, game: &str, token: &str) -> Result<(), CreatorError> {
        let mut tokens = self.tokens()?;
        tokens.insert(key(&check_url(url)?, game), token.trim().to_owned());
        write_json(&self.dir.join(ACCESS_FILE), &tokens)
    }

    /// Démarre le serveur d'essai de ce PC, y inscrit `game` et renvoie son adresse. Il n'est
    /// joignable que depuis cette machine et s'arrête avec l'éditeur ; ses données restent.
    ///
    /// # Errors
    /// Port déjà pris par un autre programme, ou données illisibles.
    pub fn start_local(&mut self, game: &str, port: u16) -> Result<String, CreatorError> {
        let wanted = |s: &CreatorServer| port == 0 || s.addr().port() == port;
        if !self.server.as_ref().is_some_and(wanted) {
            self.server = None;
            let bind = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
            self.server = Some(CreatorServer::start(&self.dir.join("local"), bind)?);
        }
        let Some(server) = &self.server else {
            return Err(CreatorError::Server("arrêté".to_owned()));
        };
        let url = server.url();
        // Un seul dossier de données : le jeton vaut quel que soit le port.
        let known = self.tokens()?.get(&key("local", game)).cloned();
        let token = match known {
            Some(token) if server.accepts(game, &token) => token,
            _ => {
                let token = server.register(game)?;
                let mut tokens = self.tokens()?;
                tokens.insert(key("local", game), token.clone());
                write_json(&self.dir.join(ACCESS_FILE), &tokens)?;
                token
            }
        };
        self.keep_token(&url, game, &token)?;
        Ok(url)
    }

    /// Accès du créateur au serveur de `config`. Le serveur d'essai de ce PC est relancé s'il
    /// est arrêté.
    ///
    /// # Errors
    /// Pas de serveur dans le projet, ou jeton absent de ce PC.
    pub fn api(&mut self, config: &CreatorConfig) -> Result<CreatorApi, CreatorError> {
        if !config.check()? {
            return Err(CreatorError::Server(
                "ce jeu n'est relié à aucun serveur, ses joueurs n'envoient rien. Un serveur \
                 d'essai sur ce PC suffit pour commencer (MCP : creator_setup avec \"local\": true)"
                    .to_owned(),
            ));
        }
        let url = check_url(&config.url)?;
        if let Some(addr) = local_addr(&url)
            && TcpStream::connect_timeout(&addr, Duration::from_millis(500)).is_err()
        {
            self.start_local(&config.game, addr.port())?;
        }
        let tokens = self.tokens()?;
        let token = tokens.get(&key(&url, &config.game)).ok_or_else(|| {
            CreatorError::Server(format!(
                "jeton du jeu « {} » absent de ce PC pour {url} ; le serveur l'a donné avec \
                 « se_creator --add {} », le transmettre à creator_setup (token)",
                config.game, config.game
            ))
        })?;
        CreatorApi::new(&url, &config.game, Some(token))
    }
}
