//! Serveur d'essai : vraies connexions chiffrées sur 127.0.0.1.
#![allow(dead_code, clippy::unwrap_used)]

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU16, AtomicU32, Ordering};

use se_team::client::{SavedConnection, ServerAddress, TeamClient};
use se_team::{Team, TeamConfig, TeamError, TeamServer};
use serde_json::{Value, json};

pub const PASSWORD: &str = "tortue-parapluie-42";

pub struct Lab {
    pub root: PathBuf,
    pub server: Option<TeamServer>,
    /// Serveur de jeu des serveurs de test.
    pub game_server: Option<PathBuf>,
}

pub fn folder(name: &str) -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("se_team_{name}_{}_{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

impl Lab {
    pub fn empty(name: &str) -> Self {
        Self::empty_with(name, None)
    }

    fn empty_with(name: &str, game_server: Option<PathBuf>) -> Self {
        let mut lab = Self {
            root: folder(name),
            server: None,
            game_server,
        };
        lab.start();
        lab
    }

    /// Serveur installé, avec l'administrateur « Thomas ».
    pub fn new(name: &str) -> (Self, TeamClient) {
        Self::set_up(Self::empty(name))
    }

    /// Comme [`Self::new`], avec un serveur de jeu à lancer.
    pub fn with_game(name: &str, program: &str) -> (Self, TeamClient) {
        Self::set_up(Self::empty_with(name, Some(program.into())))
    }

    fn set_up(lab: Self) -> (Self, TeamClient) {
        let code = lab.team().new_setup_code().unwrap();
        let body =
            json!({ "code": code, "team": "Studio", "name": "Thomas", "password": PASSWORD });
        lab.client().call("POST", "/setup", Some(&body)).unwrap();
        let admin = lab.sign_in("Thomas");
        (lab, admin)
    }

    pub fn start(&mut self) {
        static LABS: AtomicU16 = AtomicU16::new(0);
        let ports = 29_100 + 10 * (LABS.fetch_add(1, Ordering::Relaxed) % 50);
        let config = TeamConfig {
            address: "127.0.0.1".into(),
            bind: [127, 0, 0, 1].into(),
            port: 0,
            // À chaque serveur d'équipe ses ports : les essais tournent ensemble.
            trial_ports: (ports, ports + 9),
            game_server: self.game_server.clone(),
            ..TeamConfig::default()
        };
        let team = Arc::new(Team::open(&self.root).unwrap());
        self.server = Some(TeamServer::start(team, config).unwrap());
    }

    pub fn stop(&mut self) {
        self.server = None;
    }

    pub fn server(&self) -> &TeamServer {
        self.server.as_ref().unwrap()
    }

    pub fn team(&self) -> &Team {
        self.server().team()
    }

    pub fn address(&self) -> ServerAddress {
        ServerAddress::parse(&self.server().addr().to_string()).unwrap()
    }

    pub fn client(&self) -> TeamClient {
        TeamClient::connect(&self.address(), self.server().fingerprint()).unwrap()
    }

    pub fn sign_in(&self, name: &str) -> TeamClient {
        self.sign_in_saved(name).0
    }

    pub fn sign_in_saved(&self, name: &str) -> (TeamClient, SavedConnection) {
        let mut c = self.client();
        let saved = c.sign_in(name, PASSWORD, "", "essai").unwrap();
        (c, saved)
    }

    /// Crée un compte par invitation, comme le ferait la personne.
    pub fn person(&self, admin: &TeamClient, name: &str) -> TeamClient {
        let made = post(admin, "/accounts", json!({ "name": name })).unwrap();
        let mut c = self.client();
        c.accept(made["code"].as_str().unwrap(), PASSWORD, "essai")
            .unwrap();
        c
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        self.server = None;
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

pub fn post(c: &TeamClient, path: &str, body: Value) -> Result<Value, TeamError> {
    c.call("POST", path, Some(&body))
}

pub fn put(c: &TeamClient, path: &str, body: Value) -> Result<Value, TeamError> {
    c.call("PUT", path, Some(&body))
}
