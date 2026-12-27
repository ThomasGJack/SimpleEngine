//! Un test lancé pendant que l'éditeur reste utilisable : un seul à la fois, dans son propre fil,
//! suivi par la personne et par l'IA.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::error::TesterError;
use crate::game::Workshop;
use crate::report::{Report, State as Outcome};
use crate::run::{Options, Outside, Status, check, test};

/// Durée d'une vérification après une correction.
const CHECK: Duration = Duration::from_secs(90);

/// Où en est le testeur.
#[derive(Debug, Clone, Default)]
pub struct Progress {
    /// Travail en cours, et temps passé.
    pub running: Option<(Status, Duration)>,
    /// Dernier rapport.
    pub report: Option<Arc<Report>>,
    /// Erreur de la dernière demande.
    pub error: Option<String>,
}

#[derive(Default)]
struct State {
    running: Option<(Status, Instant)>,
    report: Option<Arc<Report>>,
    folder: Option<PathBuf>,
    error: Option<String>,
    stop: Arc<AtomicBool>,
}

/// Le testeur, partagé par le bouton de l'éditeur et les outils de l'IA.
#[derive(Clone, Default)]
pub struct Desk(Arc<Mutex<State>>);

/// Fin du travail, même après une panique.
struct Done(Desk);

impl Drop for Done {
    fn drop(&mut self) {
        let mut state = self.0.lock();
        state.running = None;
        if std::thread::panicking() {
            state.error = Some("le test s'est arrêté sur une panique".to_owned());
        }
    }
}

impl Desk {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn begin(&self, stage: &str) -> Result<Arc<AtomicBool>, String> {
        let mut state = self.lock();
        if let Some((status, since)) = &state.running {
            return Err(format!(
                "un test est déjà en cours depuis {} s ({})",
                since.elapsed().as_secs(),
                status.stage
            ));
        }
        let status = Status {
            stage: stage.to_owned(),
            ..Status::default()
        };
        state.running = Some((status, Instant::now()));
        state.error = None;
        state.stop = Arc::default();
        Ok(state.stop.clone())
    }

    fn work(
        &self,
        job: impl FnOnce(&Self) -> Result<(), TesterError> + Send + 'static,
    ) -> Result<(), String> {
        let desk = self.clone();
        std::thread::Builder::new()
            .name("testeur".to_owned())
            .spawn(move || {
                let done = Done(desk);
                if let Err(e) = job(&done.0) {
                    done.0.lock().error = Some(e.to_string());
                }
            })
            .map(drop)
            .map_err(|e| {
                self.lock().running = None;
                format!("test impossible à lancer : {e}")
            })
    }

    fn tell(&self, status: Status) {
        if let Some(running) = &mut self.lock().running {
            running.0 = status;
        }
    }

    /// Lance un test ; le rapport s'écrit dans le dossier du testeur du projet.
    ///
    /// # Errors
    /// Un test est déjà en cours.
    pub fn start(
        &self,
        workshop: Arc<dyn Workshop>,
        game: String,
        options: Options,
    ) -> Result<(), String> {
        let stop = self.begin("Le testeur prend le jeu en main")?;
        let folder = Report::folder(&workshop.assets());
        self.work(move |desk| {
            let outside = Outside {
                folder: &folder,
                game: &game,
                progress: &|status| desk.tell(status),
                stop: &stop,
            };
            let report = test(workshop.as_ref(), &options, &outside)?;
            let mut state = desk.lock();
            state.report = Some(Arc::new(report));
            state.folder = Some(folder.clone());
            Ok(())
        })
    }

    /// Rejoue la partie d'un défaut dans le jeu corrigé, et note le résultat dans le rapport.
    ///
    /// # Errors
    /// Un test est déjà en cours, pas de rapport, ou numéro inconnu.
    pub fn recheck(&self, workshop: Arc<dyn Workshop>, number: usize) -> Result<(), String> {
        let assets = workshop.assets();
        let report = self.report(&assets).ok_or_else(no_report)?;
        let defect = report.defect(number).map_err(|e| e.to_string())?.clone();
        let stop = self.begin(&format!("Le testeur rejoue la partie du défaut {number}"))?;
        self.work(move |desk| {
            let folder = Report::folder(&assets);
            let outside = Outside {
                folder: &folder,
                game: &report.game,
                progress: &|status| desk.tell(status),
                stop: &stop,
            };
            let options = Options {
                budget: CHECK,
                stop_when_quiet: false,
                ..Options::default()
            };
            let state = check(workshop.as_ref(), &defect, &options, &outside)?;
            desk.mark(&assets, number, state)
        })
    }

    /// Note où en est un défaut.
    ///
    /// # Errors
    /// Rapport impossible à enregistrer.
    pub fn mark(&self, assets: &Path, number: usize, outcome: Outcome) -> Result<(), TesterError> {
        let Some(report) = self.report(assets) else {
            return Ok(());
        };
        let mut report = (*report).clone();
        if let Some(defect) = report.defects.iter_mut().find(|d| d.number == number) {
            defect.state = outcome;
        }
        report.save(&Report::folder(assets))?;
        self.lock().report = Some(Arc::new(report));
        Ok(())
    }

    /// Demande l'arrêt : ce qui est déjà trouvé est vérifié, puis le rapport s'écrit.
    pub fn stop(&self) -> bool {
        let state = self.lock();
        state.stop.store(true, Ordering::Relaxed);
        state.running.is_some()
    }

    /// Dernier rapport de ce projet, relu sur le disque au besoin.
    #[must_use]
    pub fn report(&self, assets: &Path) -> Option<Arc<Report>> {
        let folder = Report::folder(assets);
        let mut state = self.lock();
        if state.folder.as_ref() != Some(&folder) {
            state.report = Report::load(&folder).ok().map(Arc::new);
            state.folder = Some(folder);
        }
        state.report.clone()
    }

    /// Où en est le testeur, pour ce projet.
    #[must_use]
    pub fn progress(&self, assets: &Path) -> Progress {
        let report = self.report(assets);
        let state = self.lock();
        Progress {
            running: state
                .running
                .as_ref()
                .map(|(status, since)| (status.clone(), since.elapsed())),
            report,
            error: state.error.clone(),
        }
    }
}

/// Message quand rien n'a encore été testé.
#[must_use]
pub fn no_report() -> String {
    "pas encore de rapport pour ce projet : lancer tester_play d'abord".to_owned()
}
