//! Cible de déploiement : fichier `.sedeploy` (TOML versionné, sans secret).
//!
//! ```toml
//! version = 1
//! name = "local"
//! kind = "docker"                # "docker" (local ou hôte distant) ou "ssh"
//! game_dir = "assets"            # assets du jeu, avec son .seserver (relatif au projet)
//! probe_host = ""                # adresse testée après le déploiement (défaut : déduite)
//!
//! [docker]
//! image = "simpleengine-server:latest"
//! container = "simpleengine-server"
//! host = ""                      # DOCKER_HOST, ex. "ssh://deploy@vps.exemple.fr" ; vide = local
//! port = 5000                    # port UDP publié
//! admin_port = 7900              # console d'administration, sur 127.0.0.1 de la machine (0 = non)
//! volume = "simpleengine-data"   # volume des sauvegardes (/data)
//! build = true                   # reconstruire l'image avant de la lancer
//! build_network = ""             # "host" si le build doit passer par un proxy local
//! ca_file = ""                   # certificat d'un proxy d'entreprise pour Cargo (facultatif)
//! pass_env = ["SE_S3_ENDPOINT", "SE_S3_BUCKET", "SE_S3_ACCESS_KEY", "SE_S3_SECRET_KEY"]
//! server_args = []               # options ajoutées au serveur (ex. ["--backup-every", "60"])
//!
//! [ssh]
//! host = "deploy@vps.exemple.fr"
//! port = 22
//! identity = ""                  # clé privée (facultatif)
//! prefix = "/opt/simpleengine"
//! ```
//!
//! Les secrets (clés S3, URL de base) ne sont jamais écrits ici : `pass_env` donne seulement
//! les **noms** des variables transmises au conteneur depuis l'environnement de l'éditeur.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::DeployError;

/// Version du format `.sedeploy`.
pub const DEPLOY_TARGET_VERSION: u32 = 1;
/// Extension des cibles de déploiement.
pub const DEPLOY_TARGET_EXTENSION: &str = "sedeploy";

/// Variables transmises par défaut au conteneur (si elles existent chez l'éditeur).
pub const DEFAULT_PASS_ENV: [&str; 7] = [
    "SE_S3_ENDPOINT",
    "SE_S3_BUCKET",
    "SE_S3_REGION",
    "SE_S3_ACCESS_KEY",
    "SE_S3_SECRET_KEY",
    "SE_S3_PREFIX",
    "SE_DATABASE_URL",
];

/// Type de cible.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetKind {
    /// Image Docker lancée sur le Docker local ou distant (`DOCKER_HOST`).
    Docker,
    /// Binaire + script `deploy-linux.sh` copiés par SSH, service systemd.
    Ssh,
}

/// Section `[docker]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct DockerSettings {
    /// Nom de l'image.
    pub image: String,
    /// Nom du conteneur.
    pub container: String,
    /// `DOCKER_HOST` (vide = Docker local).
    pub host: String,
    /// Port UDP publié.
    pub port: u16,
    /// Port de la console d'administration, publié sur le `127.0.0.1` de la machine quand le
    /// jeu a un `admin.toml` (0 = jamais).
    pub admin_port: u16,
    /// Volume monté sur `/data`.
    pub volume: String,
    /// Reconstruire l'image.
    pub build: bool,
    /// Réseau du build (`host` derrière un proxy local).
    pub build_network: String,
    /// Certificat de proxy transmis au build (secret BuildKit `ca`).
    pub ca_file: String,
    /// Noms des variables d'environnement transmises au conteneur.
    pub pass_env: Vec<String>,
    /// Options ajoutées au serveur.
    pub server_args: Vec<String>,
}

impl Default for DockerSettings {
    fn default() -> Self {
        Self {
            image: "simpleengine-server:latest".into(),
            container: "simpleengine-server".into(),
            host: String::new(),
            port: 5000,
            admin_port: 7900,
            volume: "simpleengine-data".into(),
            build: true,
            build_network: String::new(),
            ca_file: String::new(),
            pass_env: DEFAULT_PASS_ENV.iter().map(|s| (*s).to_owned()).collect(),
            server_args: Vec::new(),
        }
    }
}

/// Section `[ssh]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SshSettings {
    /// `utilisateur@hôte`.
    pub host: String,
    /// Port SSH.
    pub port: u16,
    /// Clé privée (facultatif).
    pub identity: String,
    /// Dossier d'installation distant.
    pub prefix: String,
    /// Port UDP du serveur (pour le test final).
    pub game_port: u16,
}

impl Default for SshSettings {
    fn default() -> Self {
        Self {
            host: String::new(),
            port: 22,
            identity: String::new(),
            prefix: "/opt/simpleengine".into(),
            game_port: 5000,
        }
    }
}

/// Contenu d'un fichier `.sedeploy`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeployTarget {
    /// Version du format ([`DEPLOY_TARGET_VERSION`]).
    pub version: u32,
    /// Nom affiché.
    #[serde(default = "DeployTarget::default_name")]
    pub name: String,
    /// Type de cible.
    pub kind: TargetKind,
    /// Dossier du jeu côté serveur (son `.seserver` + scènes), relatif au projet.
    #[serde(default = "DeployTarget::default_game_dir")]
    pub game_dir: String,
    /// Hôte testé après déploiement (vide = déduit de la cible).
    #[serde(default)]
    pub probe_host: String,
    /// Réglages Docker.
    #[serde(default)]
    pub docker: DockerSettings,
    /// Réglages SSH.
    #[serde(default)]
    pub ssh: SshSettings,
}

impl DeployTarget {
    fn default_name() -> String {
        "local".into()
    }
    fn default_game_dir() -> String {
        "assets".into()
    }

    /// Cible Docker locale par défaut (port 5000).
    #[must_use]
    pub fn local_docker() -> Self {
        Self {
            version: DEPLOY_TARGET_VERSION,
            name: Self::default_name(),
            kind: TargetKind::Docker,
            game_dir: Self::default_game_dir(),
            probe_host: String::new(),
            docker: DockerSettings::default(),
            ssh: SshSettings::default(),
        }
    }

    /// Lit et valide un texte `.sedeploy`.
    ///
    /// # Errors
    /// [`DeployError::Target`] : TOML invalide, champ inconnu, version, valeurs manquantes.
    pub fn from_toml(text: &str, path_for_errors: &str) -> Result<Self, DeployError> {
        let err = |reason: String| DeployError::Target {
            path: path_for_errors.to_owned(),
            reason,
        };
        let t: Self = toml::from_str(text).map_err(|e| err(e.to_string()))?;
        if t.version != DEPLOY_TARGET_VERSION {
            return Err(err(format!(
                "version {} non gérée ; version attendue : {DEPLOY_TARGET_VERSION}",
                t.version
            )));
        }
        let safe = !t.game_dir.is_empty()
            && Path::new(&t.game_dir)
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)));
        if !safe {
            return Err(err(format!(
                "game_dir = « {} » : chemin relatif au projet attendu, sans « .. »",
                t.game_dir
            )));
        }
        match t.kind {
            TargetKind::Docker => {
                if t.docker.image.is_empty() || t.docker.container.is_empty() {
                    return Err(err(
                        "[docker] image et container ne peuvent pas être vides".into()
                    ));
                }
                if t.docker.port == 0 {
                    return Err(err(
                        "[docker] port = 0 : choisir un port UDP (ex. 5000)".into()
                    ));
                }
            }
            TargetKind::Ssh => {
                if t.ssh.host.is_empty() {
                    return Err(err(
                        "[ssh] host manquant (ex. host = \"deploy@vps.exemple.fr\")".into(),
                    ));
                }
                if t.ssh.host.starts_with('-') || t.ssh.prefix.starts_with('-') {
                    return Err(err(
                        "[ssh] host / prefix ne peuvent pas commencer par « - »".into(),
                    ));
                }
            }
        }
        Ok(t)
    }

    /// Charge un fichier `.sedeploy`.
    ///
    /// # Errors
    /// [`DeployError::Target`] si le fichier est illisible ou invalide.
    pub fn load(path: &Path) -> Result<Self, DeployError> {
        let shown = path.display().to_string();
        let text = std::fs::read_to_string(path).map_err(|e| DeployError::Target {
            path: shown.clone(),
            reason: format!("lecture impossible : {e}"),
        })?;
        Self::from_toml(&text, &shown)
    }

    /// Texte TOML.
    ///
    /// # Errors
    /// [`DeployError::Target`] si la sérialisation échoue.
    pub fn to_toml(&self) -> Result<String, DeployError> {
        toml::to_string_pretty(self).map_err(|e| DeployError::Target {
            path: self.name.clone(),
            reason: e.to_string(),
        })
    }

    /// Dossier du jeu à envoyer : celui du projet ouvert, sinon celui des sources du moteur
    /// (jeu qu'on y avait copié).
    ///
    /// # Errors
    /// [`DeployError::Target`] : dossier absent, ou sans `.seserver`.
    pub fn find_game(&self, project: &Path, workspace: &Path) -> Result<PathBuf, DeployError> {
        let err = |reason: String| DeployError::Target {
            path: self.name.clone(),
            reason,
        };
        let candidates = [project.join(&self.game_dir), workspace.join(&self.game_dir)];
        let game = candidates.iter().find(|d| d.is_dir()).ok_or_else(|| {
            err(format!(
                "game_dir = « {} » introuvable dans le projet « {} »",
                self.game_dir,
                project.display()
            ))
        })?;
        se_net::ServerConfig::find_in(game).map_err(|e| err(e.to_string()))?;
        Ok(std::path::absolute(game).unwrap_or_else(|_| game.clone()))
    }

    /// Vérifie que les sources du moteur sont là, quand la cible doit compiler le serveur.
    ///
    /// # Errors
    /// [`DeployError::Target`] avec le moyen de mettre en ligne sans les sources.
    pub fn check_sources(&self, workspace: &Path) -> Result<(), DeployError> {
        let builds = self.kind == TargetKind::Ssh || self.docker.build;
        if !builds || workspace.join("Cargo.toml").is_file() {
            return Ok(());
        }
        Err(DeployError::Target {
            path: self.name.clone(),
            reason: format!(
                "le serveur se compile depuis les sources du moteur, absentes de « {} » ; sans \
                 elles, le bouton Build crée un dossier « serveur » prêt à copier et à lancer \
                 sur la machine qui accueille la partie",
                workspace.display()
            ),
        })
    }

    /// Port UDP du serveur déployé.
    #[must_use]
    pub fn game_port(&self) -> u16 {
        match self.kind {
            TargetKind::Docker => self.docker.port,
            TargetKind::Ssh => self.ssh.game_port,
        }
    }

    /// Hôte à tester après déploiement.
    #[must_use]
    pub fn probe_host(&self) -> String {
        if !self.probe_host.is_empty() {
            return self.probe_host.clone();
        }
        let from = match self.kind {
            TargetKind::Docker if self.docker.host.is_empty() => return "127.0.0.1".into(),
            TargetKind::Docker => self.docker.host.as_str(),
            TargetKind::Ssh => self.ssh.host.as_str(),
        };
        let rest = from.split_once("://").map_or(from, |(_, r)| r);
        let rest = rest.rsplit_once('@').map_or(rest, |(_, h)| h);
        let host = rest.split(['/', ':']).next().unwrap_or(rest);
        host.to_owned()
    }
}

/// Fichiers `.sedeploy` d'un dossier, triés.
#[must_use]
pub fn list_targets(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == DEPLOY_TARGET_EXTENSION))
                .collect()
        })
        .unwrap_or_default();
    found.sort();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_defaults_and_errors() {
        let t = DeployTarget::from_toml("version = 1\nkind = \"docker\"", "a.sedeploy").unwrap();
        assert_eq!(t.docker.port, 5000);
        assert_eq!(t.probe_host(), "127.0.0.1");
        assert!(t.docker.pass_env.iter().any(|v| v == "SE_S3_BUCKET"));
        let back = DeployTarget::from_toml(&t.to_toml().unwrap(), "b").unwrap();
        assert_eq!(back, t);

        let t = DeployTarget::from_toml(
            "version = 1\nkind = \"docker\"\n[docker]\nhost = \"ssh://deploy@vps.exemple.fr:2222\"",
            "a",
        )
        .unwrap();
        assert_eq!(t.probe_host(), "vps.exemple.fr");
        let t = DeployTarget::from_toml(
            "version = 1\nkind = \"ssh\"\n[ssh]\nhost = \"root@10.0.0.5\"",
            "a",
        )
        .unwrap();
        assert_eq!(t.probe_host(), "10.0.0.5");

        for (text, needle) in [
            ("version = 2\nkind = \"docker\"", "version 2"),
            ("version = 1\nkind = \"ftp\"", "ftp"),
            ("version = 1\nkind = \"ssh\"", "host manquant"),
            (
                "version = 1\nkind = \"docker\"\ngame_dir = \"../x\"",
                "game_dir",
            ),
            ("version = 1\nkind = \"docker\"\n[docker]\nprot = 1", "prot"),
        ] {
            let e = DeployTarget::from_toml(text, "c.sedeploy")
                .unwrap_err()
                .to_string();
            assert!(e.contains(needle) && e.contains("c.sedeploy"), "{e}");
        }
    }
}
