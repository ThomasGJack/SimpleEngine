//! Le tableau lancé pendant que le moteur tourne : une mesure à la fois, dans son propre fil,
//! que l'éditeur et l'IA suivent. Rien ne tourne, et rien ne coûte, tant qu'on ne demande rien.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use se_ecs::bevy_ecs;
use se_ecs::bevy_ecs::prelude::Resource;
use se_vcs::Repo;

use crate::board::{Board, Options, Report};
use crate::error::FidelityError;
use crate::history::History;

/// Dossier des mesures propres à une machine, dans le projet, comme `perf_check`.
pub const PERF_FOLDER: &str = "perf";
/// Commits cités au plus pour une ligne rouge.
const SUSPECTS: usize = 5;

/// De quoi remplir un tableau.
pub struct Setup {
    /// Références et sondes.
    pub board: Board,
    /// Assets du moteur ; le dépôt qui les contient donne les commits à citer.
    pub assets: PathBuf,
    /// Système et carte graphique.
    pub machine: String,
}

/// Résultat complet : le tableau, la machine et la version mesurée.
#[derive(Debug, Clone)]
pub struct Checked {
    /// Tableau.
    pub report: Report,
    /// Système et carte graphique.
    pub machine: String,
    /// Commit mesuré, ou version du moteur hors d'un dépôt.
    pub version: String,
}

/// Système et processeur de cette machine.
#[must_use]
pub fn system() -> String {
    format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)
}

/// Où sont gardées les mesures passées de cette machine. Un moteur compilé sans optimisation a
/// les siennes : ses temps n'ont rien à voir.
#[must_use]
pub fn history_file(project: &Path) -> PathBuf {
    let build = if cfg!(debug_assertions) { "-debug" } else { "" };
    project.join(PERF_FOLDER).join(format!(
        "fidelite-{}-{}{build}.json",
        std::env::consts::OS,
        std::env::consts::ARCH
    ))
}

/// Remplit le tableau, le compare aux mesures passées de cette machine et garde les siennes.
///
/// # Errors
/// Historique illisible, sujet inconnu.
pub fn check(
    mut setup: Setup,
    project: &Path,
    options: &Options,
    progress: impl FnMut(&str),
) -> Result<Checked, FidelityError> {
    let mut report = setup.board.run(options, progress)?;
    // Le code du moteur, pas celui du jeu ouvert.
    let repo = Repo::open(&setup.assets).ok();
    let version = repo
        .as_ref()
        .and_then(|r| r.log(1).ok())
        .and_then(|l| l.into_iter().next())
        .map_or_else(|| report.engine.clone(), |c| c.hash);
    let file = history_file(project);
    let mut history = History::load(&file, &setup.machine)?;
    history.compare(&mut report, |from, folders| {
        repo.as_ref()
            .map(|r| suspects(r, from, &version, folders))
            .unwrap_or_default()
    });
    history.record(&report, &version);
    history.save(&file)?;
    Ok(Checked {
        report,
        machine: setup.machine,
        version,
    })
}

/// Commits qui ont touché `folders` depuis `from`, et changements pas encore validés.
fn suspects(repo: &Repo, from: &str, now: &str, folders: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(status) = repo.status() {
        let changed: Vec<&str> = status
            .files
            .iter()
            .map(|f| f.path.as_str())
            .filter(|p| folders.iter().any(|folder| p.starts_with(folder.as_str())))
            .take(3)
            .collect();
        if !changed.is_empty() {
            out.push(format!("changements non validés : {}", changed.join(", ")));
        }
    }
    if out.is_empty() && from == now {
        return vec![format!(
            "la version {now} a aussi donné une mesure juste : relancez le tableau, ordinateur au repos"
        )];
    }
    let commits = repo.since(from, folders).unwrap_or_default();
    out.extend(
        commits
            .iter()
            .take(SUSPECTS)
            .map(|c| format!("{} {}", c.hash, c.subject)),
    );
    if commits.len() > SUSPECTS {
        out.push(format!("et {} autres commits", commits.len() - SUSPECTS));
    }
    out
}

type Factory = dyn Fn(&Path) -> Result<Setup, FidelityError> + Send + Sync;

/// Où en est le tableau.
#[derive(Debug, Clone, Default)]
pub struct Progress {
    /// Essai en cours et temps passé (s) ; `None` si rien ne tourne.
    pub running: Option<(String, f64)>,
    /// Dernier tableau terminé.
    pub last: Option<Arc<Checked>>,
    /// Erreur de la dernière demande.
    pub error: Option<String>,
}

#[derive(Default)]
struct State {
    running: Option<(String, Instant)>,
    last: Option<Arc<Checked>>,
    error: Option<String>,
}

/// Tableau partagé par l'éditeur et l'IA (ressource du monde).
#[derive(Resource, Clone)]
pub struct Desk {
    factory: Arc<Factory>,
    state: Arc<Mutex<State>>,
}

impl Default for Desk {
    /// Sans rendu : les sondes de la lumière, des images et de la vitesse manquent.
    fn default() -> Self {
        Self::new(|project| {
            let mut board = Board::builtin()?;
            board.add_folder(&project.join("fidelity"))?;
            Ok(Setup {
                board,
                assets: project.join("assets"),
                machine: system(),
            })
        })
    }
}

impl Desk {
    /// Tableau préparé par `factory`, qui reçoit le dossier du projet.
    #[must_use]
    pub fn new(
        factory: impl Fn(&Path) -> Result<Setup, FidelityError> + Send + Sync + 'static,
    ) -> Self {
        Self {
            factory: Arc::new(factory),
            state: Arc::default(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Lance les mesures dans leur propre fil.
    ///
    /// # Errors
    /// Des mesures sont déjà en cours, ou le système refuse un fil de plus.
    pub fn start(&self, project: PathBuf, options: Options) -> Result<(), String> {
        {
            let mut state = self.lock();
            if let Some((step, since)) = &state.running {
                return Err(format!(
                    "des mesures sont déjà en cours depuis {:.0} s ({step})",
                    since.elapsed().as_secs_f64()
                ));
            }
            state.running = Some(("préparation".to_owned(), Instant::now()));
            state.error = None;
        }
        let desk = self.clone();
        let spawned = std::thread::Builder::new()
            .name("fidelity".to_owned())
            .spawn(move || {
                // Une panique d'un banc ne doit pas laisser le tableau « en cours » à jamais.
                let _done = Done(&desk);
                let result = (desk.factory)(&project).and_then(|setup| {
                    check(setup, &project, &options, |step| {
                        if let Some(running) = &mut desk.lock().running {
                            step.clone_into(&mut running.0);
                        }
                    })
                });
                let mut state = desk.lock();
                match result {
                    Ok(checked) => state.last = Some(Arc::new(checked)),
                    Err(e) => state.error = Some(e.to_string()),
                }
            });
        spawned.map(drop).map_err(|e| {
            self.lock().running = None;
            format!("mesures impossibles à lancer : {e}")
        })
    }

    /// Où en est le tableau.
    #[must_use]
    pub fn progress(&self) -> Progress {
        let state = self.lock();
        Progress {
            running: state
                .running
                .as_ref()
                .map(|(step, since)| (step.clone(), since.elapsed().as_secs_f64())),
            last: state.last.clone(),
            error: state.error.clone(),
        }
    }
}

/// Fin des mesures, même après une panique.
struct Done<'a>(&'a Desk);

impl Drop for Done<'_> {
    fn drop(&mut self) {
        let mut state = self.0.lock();
        state.running = None;
        if std::thread::panicking() {
            state.error = Some("les mesures se sont arrêtées sur une panique".to_owned());
        }
    }
}
