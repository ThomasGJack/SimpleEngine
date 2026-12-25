//! `se_vcs` — Git intégré à l'éditeur et au MCP (phase 58).
//!
//! Appelle le binaire `git` en ligne de commande (aucune dépendance) : statut, diff,
//! historique, commit, branche courante. Les erreurs disent ce qui manque
//! (« git introuvable dans le PATH », « pas un dépôt git : … »).

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Serialize;

/// Erreurs Git, lisibles par une IA.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum VcsError {
    /// Le binaire `git` n'est pas installé.
    #[error("git introuvable dans le PATH : installez Git (https://git-scm.com) puis relancez")]
    GitMissing,
    /// Le dossier n'est pas dans un dépôt.
    #[error("pas un dépôt git : « {0} » (lancez `git init` dans le dossier du projet)")]
    NotARepo(String),
    /// Rien à valider.
    #[error("rien à valider : aucun fichier modifié{0}")]
    NothingToCommit(String),
    /// Message de commit vide.
    #[error("message de commit vide : décrivez le changement en une phrase")]
    EmptyMessage,
    /// Fichier hors du dépôt ou chemin refusé.
    #[error("chemin « {0} » refusé : chemin relatif au dépôt, sans « .. »")]
    BadPath(String),
    /// Commande git en échec.
    #[error("git {command} a échoué : {message}")]
    Failed {
        /// Sous-commande.
        command: String,
        /// Sortie d'erreur de git.
        message: String,
    },
}

/// État d'un fichier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FileState {
    /// Modifié.
    Modified,
    /// Ajouté à l'index.
    Added,
    /// Supprimé.
    Deleted,
    /// Renommé.
    Renamed,
    /// Jamais suivi.
    Untracked,
    /// En conflit.
    Conflict,
}

impl FileState {
    /// Libellé français.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Modified => "modifié",
            Self::Added => "ajouté",
            Self::Deleted => "supprimé",
            Self::Renamed => "renommé",
            Self::Untracked => "non suivi",
            Self::Conflict => "conflit",
        }
    }
}

/// Un fichier du statut.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileStatus {
    /// Chemin relatif au dépôt.
    pub path: String,
    /// État.
    pub state: FileState,
    /// Déjà dans l'index (prêt à valider) ?
    pub staged: bool,
}

/// Statut du dépôt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RepoStatus {
    /// Branche courante (ou « (détachée) »).
    pub branch: String,
    /// Fichiers changés.
    pub files: Vec<FileStatus>,
}

/// Un commit de l'historique.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CommitInfo {
    /// Hash court.
    pub hash: String,
    /// Auteur.
    pub author: String,
    /// Date ISO 8601.
    pub date: String,
    /// Première ligne du message.
    pub subject: String,
}

/// Un dépôt Git (dossier de travail).
#[derive(Debug, Clone)]
pub struct Repo {
    root: PathBuf,
}

fn run(dir: &Path, args: &[&str]) -> Result<String, VcsError> {
    let output = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .output()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                VcsError::GitMissing
            } else {
                VcsError::Failed {
                    command: args.first().copied().unwrap_or("").to_owned(),
                    message: e.to_string(),
                }
            }
        })?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        let err = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        let out = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        Err(VcsError::Failed {
            command: args.first().copied().unwrap_or("").to_owned(),
            message: if err.is_empty() { out } else { err },
        })
    }
}

fn check_rel(path: &str) -> Result<(), VcsError> {
    let p = Path::new(path);
    if path.is_empty()
        || !p
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
    {
        return Err(VcsError::BadPath(path.to_owned()));
    }
    Ok(())
}

impl Repo {
    /// Ouvre le dépôt qui contient `dir`.
    ///
    /// # Errors
    /// [`VcsError::GitMissing`], [`VcsError::NotARepo`].
    pub fn open(dir: impl AsRef<Path>) -> Result<Self, VcsError> {
        let dir = dir.as_ref();
        match run(dir, &["rev-parse", "--show-toplevel"]) {
            Ok(top) => Ok(Self {
                root: PathBuf::from(top.trim()),
            }),
            Err(VcsError::GitMissing) => Err(VcsError::GitMissing),
            Err(_) => Err(VcsError::NotARepo(dir.display().to_string())),
        }
    }

    /// Crée un dépôt dans `dir` (`git init`).
    ///
    /// # Errors
    /// [`VcsError::GitMissing`] ou l'échec de git.
    pub fn init(dir: impl AsRef<Path>) -> Result<Self, VcsError> {
        let dir = dir.as_ref();
        run(dir, &["init", "-q"])?;
        Self::open(dir)
    }

    /// Racine du dossier de travail.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Branche courante.
    ///
    /// # Errors
    /// Échec de git.
    pub fn branch(&self) -> Result<String, VcsError> {
        let b = run(&self.root, &["branch", "--show-current"])?;
        let b = b.trim();
        Ok(if b.is_empty() {
            "(détachée)".to_owned()
        } else {
            b.to_owned()
        })
    }

    /// Fichiers modifiés, ajoutés, supprimés et non suivis.
    ///
    /// # Errors
    /// Échec de git.
    pub fn status(&self) -> Result<RepoStatus, VcsError> {
        let out = run(&self.root, &["status", "--porcelain=v1", "-z", "-uall"])?;
        let mut files = Vec::new();
        let mut parts = out.split('\0');
        while let Some(entry) = parts.next() {
            if entry.len() < 4 {
                continue;
            }
            let (x, y) = (entry.as_bytes()[0], entry.as_bytes()[1]);
            let path = entry[3..].to_owned();
            let state = match (x, y) {
                (b'?', b'?') => FileState::Untracked,
                (b'U', _) | (_, b'U') | (b'A', b'A') | (b'D', b'D') => FileState::Conflict,
                (b'R', _) => {
                    parts.next(); // ancien nom
                    FileState::Renamed
                }
                (b'A', _) => FileState::Added,
                (b'D', _) | (_, b'D') => FileState::Deleted,
                _ => FileState::Modified,
            };
            let staged = x != b' ' && x != b'?';
            files.push(FileStatus {
                path,
                state,
                staged,
            });
        }
        Ok(RepoStatus {
            branch: self.branch()?,
            files,
        })
    }

    /// Différences non validées (index + dossier de travail) d'un fichier ou de tout.
    /// Les fichiers non suivis sont montrés en entier.
    ///
    /// # Errors
    /// [`VcsError::BadPath`] ou échec de git.
    pub fn diff(&self, path: Option<&str>) -> Result<String, VcsError> {
        let has_head = run(&self.root, &["rev-parse", "--verify", "-q", "HEAD"]).is_ok();
        let mut args = vec!["diff", "--no-color"];
        if has_head {
            args.push("HEAD");
        } else {
            args.push("--cached");
        }
        if let Some(p) = path {
            check_rel(p)?;
            args.push("--");
            args.push(p);
        }
        let mut out = run(&self.root, &args)?;
        // Fichiers non suivis : diff contre /dev/null.
        for file in self.status()?.files {
            if file.state != FileState::Untracked || path.is_some_and(|p| p != file.path) {
                continue;
            }
            let text = std::fs::read_to_string(self.root.join(&file.path)).unwrap_or_default();
            out.push_str(&format!(
                "diff --git a/{0} b/{0}\nnew file\n--- /dev/null\n+++ b/{0}\n",
                file.path
            ));
            for line in text.lines() {
                out.push('+');
                out.push_str(line);
                out.push('\n');
            }
        }
        Ok(out)
    }

    /// Les `n` derniers commits (vide si aucun commit).
    ///
    /// # Errors
    /// Échec de git.
    pub fn log(&self, n: usize) -> Result<Vec<CommitInfo>, VcsError> {
        if run(&self.root, &["rev-parse", "--verify", "-q", "HEAD"]).is_err() {
            return Ok(Vec::new());
        }
        self.commits(&[&format!("-{}", n.max(1))])
    }

    /// Commits faits depuis `from` dans `folders` (vide : partout), du plus récent au plus
    /// ancien.
    ///
    /// # Errors
    /// `from` inconnu, ou échec de git.
    pub fn since(&self, from: &str, folders: &[String]) -> Result<Vec<CommitInfo>, VcsError> {
        // `from` vient d'un fichier : jamais lu comme une option.
        if !from.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err(VcsError::BadPath(from.to_owned()));
        }
        let range = format!("{from}..HEAD");
        let mut args = vec![range.as_str(), "--"];
        args.extend(folders.iter().map(String::as_str));
        self.commits(&args)
    }

    /// `git log` avec ces arguments.
    fn commits(&self, more: &[&str]) -> Result<Vec<CommitInfo>, VcsError> {
        let mut args = vec!["log", "--format=%h%x1f%an%x1f%aI%x1f%s%x1e"];
        args.extend(more);
        let out = run(&self.root, &args)?;
        Ok(out
            .split('\x1e')
            .filter_map(|rec| {
                let mut f = rec.trim().split('\x1f');
                Some(CommitInfo {
                    hash: f.next()?.to_owned(),
                    author: f.next()?.to_owned(),
                    date: f.next()?.to_owned(),
                    subject: f.next()?.to_owned(),
                })
            })
            .collect())
    }

    /// Valide `files` (ou tous les changements si vide) avec `message`. Renvoie le commit.
    /// Si aucun auteur n'est configuré, utilise « SimpleEngine <editeur@simpleengine.local> ».
    ///
    /// # Errors
    /// [`VcsError::EmptyMessage`], [`VcsError::NothingToCommit`], [`VcsError::BadPath`],
    /// échec de git.
    pub fn commit(&self, message: &str, files: &[String]) -> Result<CommitInfo, VcsError> {
        if message.trim().is_empty() {
            return Err(VcsError::EmptyMessage);
        }
        if files.is_empty() {
            run(&self.root, &["add", "-A"])?;
        } else {
            for f in files {
                check_rel(f)?;
            }
            let mut args = vec!["add", "-A", "--"];
            args.extend(files.iter().map(String::as_str));
            run(&self.root, &args)?;
        }
        let staged = run(&self.root, &["diff", "--cached", "--name-only"])?;
        if staged.trim().is_empty() {
            let hint = if files.is_empty() {
                String::new()
            } else {
                format!(" parmi : {}", files.join(", "))
            };
            return Err(VcsError::NothingToCommit(hint));
        }
        let mut args = vec!["commit", "-q", "-m", message];
        let has_name = run(&self.root, &["config", "user.name"]).is_ok();
        let has_mail = run(&self.root, &["config", "user.email"]).is_ok();
        let mut cfg = Vec::new();
        if !has_name {
            cfg.push("user.name=SimpleEngine".to_owned());
        }
        if !has_mail {
            cfg.push("user.email=editeur@simpleengine.local".to_owned());
        }
        let mut full: Vec<&str> = Vec::new();
        for c in &cfg {
            full.push("-c");
            full.push(c);
        }
        full.append(&mut args);
        run(&self.root, &full)?;
        self.log(1)?
            .into_iter()
            .next()
            .ok_or_else(|| VcsError::Failed {
                command: "log".to_owned(),
                message: "commit introuvable après validation".to_owned(),
            })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("se_vcs_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn full_cycle() {
        let dir = temp("cycle");
        assert!(matches!(Repo::open(&dir), Err(VcsError::NotARepo(_))));
        let repo = Repo::init(&dir).unwrap();
        assert!(repo.log(5).unwrap().is_empty());
        std::fs::write(dir.join("a.luau"), "print(1)\n").unwrap();
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        std::fs::write(dir.join("scenes/b.sescene"), "{}\n").unwrap();
        let st = repo.status().unwrap();
        assert_eq!(st.files.len(), 2);
        assert!(st.files.iter().all(|f| f.state == FileState::Untracked));
        assert!(repo.diff(Some("a.luau")).unwrap().contains("+print(1)"));
        assert_eq!(repo.commit(" ", &[]).unwrap_err(), VcsError::EmptyMessage);
        let c = repo
            .commit("premier commit", &["a.luau".to_owned()])
            .unwrap();
        assert_eq!(c.subject, "premier commit");
        let st = repo.status().unwrap();
        assert_eq!(st.files.len(), 1);
        assert_eq!(st.files[0].path, "scenes/b.sescene");

        std::fs::write(dir.join("a.luau"), "print(2)\n").unwrap();
        let d = repo.diff(None).unwrap();
        assert!(d.contains("-print(1)") && d.contains("+print(2)"), "{d}");
        let st = repo.status().unwrap();
        assert!(
            st.files
                .iter()
                .any(|f| f.path == "a.luau" && f.state == FileState::Modified)
        );
        repo.commit("tout", &[]).unwrap();
        assert!(repo.status().unwrap().files.is_empty());
        assert!(matches!(
            repo.commit("rien", &[]),
            Err(VcsError::NothingToCommit(_))
        ));
        let log = repo.log(10).unwrap();
        assert_eq!(log.len(), 2);
        assert_eq!(log[0].subject, "tout");
        std::fs::remove_file(dir.join("a.luau")).unwrap();
        let st = repo.status().unwrap();
        assert_eq!(st.files[0].state, FileState::Deleted);
        assert!(matches!(repo.diff(Some("../x")), Err(VcsError::BadPath(_))));
        assert!(!repo.branch().unwrap().is_empty());
    }
}
