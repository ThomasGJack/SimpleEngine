//! Bureau de publication de ce PC : il vérifie le jeu, montre ce qui va partir, attend le « oui »
//! puis envoie. L'éditeur et le MCP partagent le même : une demande faite par une IA s'affiche
//! dans la fenêtre, et c'est la personne qui répond.

use std::collections::BTreeMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::Serialize;

use crate::client::file_hash;
use crate::engine::Engine;
use crate::error::{read, write};
use crate::server::PublishServer;
use crate::sheet::Place;
use crate::{
    CheckReport, Package, PageSheet, PublishError, Published, Service, Trial, Upload, Visibility,
    check,
};

/// Nom du service d'essai dans une fiche : il tourne sur ce PC et n'est joignable que de lui.
pub const LOCAL_SERVICE: &str = "local";
/// Port du service d'essai.
const LOCAL_PORT: u16 = 7960;
/// Clés de compte, hors des projets : un projet partagé n'ouvre pas le compte de son auteur.
const KEYS_FILE: &str = "comptes-publication.json";

/// Ce qui part si la personne dit oui.
#[derive(Debug, Clone, Serialize)]
pub struct Plan {
    /// Numéro de la demande : le « oui » vaut pour elle seule.
    pub id: String,
    /// Titre de la page.
    pub title: String,
    /// Service qui reçoit le jeu : [`LOCAL_SERVICE`] ou une adresse.
    pub service: String,
    /// Qui pourra trouver le jeu.
    pub visibility: Visibility,
    /// Le jeu est déjà publié : son lien et les parties des joueurs restent.
    pub update: bool,
    /// Vérification.
    pub check: CheckReport,
}

impl Plan {
    /// Ce que la personne accepte.
    #[must_use]
    pub fn summary(&self) -> String {
        let place = if self.service == LOCAL_SERVICE {
            "sur ce PC, pour un essai : le lien ne marche que depuis cet ordinateur".to_owned()
        } else {
            format!("sur {}", self.service)
        };
        let what = if self.update {
            "Mettre à jour"
        } else {
            "Publier"
        };
        format!(
            "{what} « {} » ({}) {place}. {}. En disant oui, tu confirmes avoir le droit de \
             publier ce que le jeu contient.",
            self.title,
            crate::size_text(self.check.game_bytes),
            self.visibility.label(),
        )
    }
}

/// Où en est la publication.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum State {
    /// Rien en cours.
    #[default]
    Idle,
    /// Le jeu est emballé et essayé.
    Checking,
    /// Vérification finie. Le jeu attend le « oui », ou ses problèmes l'arrêtent.
    Waiting {
        /// Ce qui partirait.
        plan: Plan,
    },
    /// Envoi en cours.
    Sending {
        /// Ce qui part.
        plan: Plan,
    },
    /// Publié.
    Done {
        /// Jeu et lien.
        game: Published,
    },
    /// La publication n'a pas abouti.
    Failed {
        /// Cause.
        reason: String,
    },
}

/// Jeu emballé, en attente du « oui ».
struct Pending {
    project: PathBuf,
    sheet: PageSheet,
    package: Package,
    engine: Engine,
    pak: PathBuf,
}

struct Inner {
    dir: PathBuf,
    root: PathBuf,
    asks_in_window: AtomicBool,
    state: Mutex<(State, Option<Pending>)>,
    server: Mutex<Option<PublishServer>>,
}

/// Bureau de publication. Le copier donne le même.
#[derive(Clone)]
pub struct Desk(Arc<Inner>);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Programme qui joue le jeu sans fenêtre : le runtime de l'installation, ou celui que l'on vient
/// de compiler.
fn player(root: &Path) -> Option<PathBuf> {
    let name = format!("client{}", std::env::consts::EXE_SUFFIX);
    let beside = std::env::current_exe().ok()?;
    // Un test tourne depuis `target/debug/deps`.
    let beside = beside
        .ancestors()
        .skip(1)
        .take(2)
        .map(|dir| dir.join(&name));
    se_build::bundled_runtime(root)
        .into_iter()
        .chain(beside)
        .chain(["release", "debug"].map(|p| root.join("target").join(p).join(&name)))
        .find(|p| p.is_file())
}

impl Desk {
    /// Bureau rangé dans `dir` (dossier de l'utilisateur), pour le moteur installé dans `root`.
    #[must_use]
    pub fn new(dir: &Path, root: &Path) -> Self {
        Self(Arc::new(Inner {
            dir: dir.to_path_buf(),
            root: root.to_path_buf(),
            asks_in_window: AtomicBool::new(false),
            state: Mutex::default(),
            server: Mutex::default(),
        }))
    }

    /// Le « oui » se donne dans une fenêtre, pas par MCP.
    #[must_use]
    pub fn asks_in_window(&self) -> bool {
        self.0.asks_in_window.load(Ordering::Relaxed)
    }

    /// Une fenêtre affiche désormais les demandes et reçoit le « oui ».
    pub fn ask_in_window(&self) {
        self.0.asks_in_window.store(true, Ordering::Relaxed);
    }

    /// Moteur installé pour lequel ce bureau publie.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.0.root
    }

    /// Où en est la publication.
    #[must_use]
    pub fn state(&self) -> State {
        lock(&self.0.state).0.clone()
    }

    fn set(&self, state: State) {
        lock(&self.0.state).0 = state;
    }

    /// Abandonne la demande en attente ou le dernier bilan. Un envoi commencé va au bout.
    pub fn cancel(&self) {
        let mut state = lock(&self.0.state);
        if !matches!(state.0, State::Sending { .. } | State::Checking) {
            *state = (State::Idle, None);
        }
    }

    /// Emballe et vérifie `project` en arrière-plan. Rien ne part : [`Self::confirm`] envoie.
    ///
    /// # Errors
    /// Fiche refusée, moteur pour navigateur absent, ou publication déjà en cours.
    pub fn prepare(
        &self,
        project: &Path,
        sheet: &PageSheet,
        service: Option<&str>,
    ) -> Result<(), PublishError> {
        sheet.validate()?;
        let engine = Engine::find(&self.0.root)?;
        let service = match service.or(sheet.published.as_ref().map(|p| p.service.as_str())) {
            None | Some(LOCAL_SERVICE) => LOCAL_SERVICE.to_owned(),
            Some(url) => se_creator::check_url(url)?,
        };
        {
            let mut state = lock(&self.0.state);
            if matches!(state.0, State::Checking | State::Sending { .. }) {
                return Err(PublishError::Blocked(
                    "une publication est déjà en cours".to_owned(),
                ));
            }
            *state = (State::Checking, None);
        }
        let (desk, project, sheet) = (self.clone(), project.to_path_buf(), sheet.clone());
        self.work(move || {
            let pak = desk.0.dir.join("envoi").join("data.sepak");
            let trial = player(&desk.0.root).map(|player| Trial { player });
            let (report, package) = check(&project, &sheet, &desk.0.root, &pak, trial.as_ref());
            let plan = Plan {
                id: se_creator::random_id(8)?,
                title: sheet.title.clone(),
                update: sheet
                    .published
                    .as_ref()
                    .is_some_and(|p| p.service == service),
                service,
                visibility: sheet.visibility,
                check: report,
            };
            let pending = package.map(|package| Pending {
                project,
                sheet,
                package,
                engine,
                pak,
            });
            *lock(&desk.0.state) = (State::Waiting { plan }, pending);
            Ok(())
        });
        Ok(())
    }

    /// La personne a dit oui à la demande `id` : le jeu part, en arrière-plan.
    ///
    /// # Errors
    /// Demande remplacée ou absente, ou jeu arrêté par la vérification.
    pub fn confirm(&self, id: &str) -> Result<(), PublishError> {
        let (plan, pending) = {
            let mut state = lock(&self.0.state);
            let State::Waiting { plan } = &state.0 else {
                return Err(PublishError::Blocked(
                    "aucune publication n'attend de réponse ; préparer le jeu d'abord".to_owned(),
                ));
            };
            if plan.id != id {
                return Err(PublishError::Blocked(format!(
                    "la demande « {id} » n'est plus la bonne : le jeu a été préparé de nouveau"
                )));
            }
            if !plan.check.ready() {
                return Err(PublishError::Blocked(plan.check.blockers()));
            }
            let plan = plan.clone();
            let pending = state
                .1
                .take()
                .ok_or_else(|| PublishError::Blocked("archive du jeu absente".to_owned()))?;
            state.0 = State::Sending { plan: plan.clone() };
            (plan, pending)
        };
        let desk = self.clone();
        self.work(move || {
            let game = desk.send(&plan, pending)?;
            desk.set(State::Done { game });
            Ok(())
        });
        Ok(())
    }

    /// Travail en arrière-plan ; son erreur devient l'état du bureau.
    fn work(&self, job: impl FnOnce() -> Result<(), PublishError> + Send + 'static) {
        let desk = self.clone();
        let run = move || {
            if let Err(e) = job() {
                desk.set(State::Failed {
                    reason: e.to_string(),
                });
            }
        };
        if let Err(e) = std::thread::Builder::new()
            .name("publication".into())
            .spawn(run)
        {
            self.set(State::Failed {
                reason: e.to_string(),
            });
        }
    }

    fn send(&self, plan: &Plan, pending: Pending) -> Result<Published, PublishError> {
        let Pending {
            project,
            mut sheet,
            package,
            engine,
            pak,
        } = pending;
        let service = self.service(&plan.service)?;
        if plan.service == LOCAL_SERVICE
            && let Some(server) = &*lock(&self.0.server)
        {
            server.install(&engine, player(&self.0.root).as_deref())?;
        }
        // Un jeu effacé du service depuis repart comme un nouveau jeu.
        let known = sheet.published.take().filter(|p| p.service == plan.service);
        let game = match known {
            Some(place) => {
                let games = service.games()?;
                games
                    .into_iter()
                    .find(|g| g.game == place.game)
                    .map(|g| g.game)
            }
            None => None,
        };
        let image = sheet.read_image(&project)?;
        let upload = Upload {
            game,
            sheet: sheet.clone(),
            game_version: package.project.game_version,
            engine: engine.id().to_owned(),
            three_d: package.three_d,
            pak: file_hash(&pak)?.0,
            image: image.as_deref().map(se_creator::sha256_hex),
            licences: package.licences,
        };
        let published = service.publish(&upload, &pak, image.as_deref())?;
        sheet.published = Some(Place {
            service: plan.service.clone(),
            game: published.game.clone(),
        });
        sheet.save(&project)?;
        let _ = std::fs::remove_file(&pak);
        Ok(published)
    }

    /// Accès au service `name` ([`LOCAL_SERVICE`] ou une adresse) avec le compte de ce PC, ouvert
    /// au premier envoi.
    fn service(&self, name: &str) -> Result<Service, PublishError> {
        let url = if name == LOCAL_SERVICE {
            self.start_local()?
        } else {
            name.to_owned()
        };
        let path = self.0.dir.join(KEYS_FILE);
        let mut keys: BTreeMap<String, String> = read(&path)?.unwrap_or_default();
        if let Some(key) = keys.get(name) {
            return Service::new(&url, Some(key));
        }
        let key = Service::new(&url, None)?.open_account()?;
        keys.insert(name.to_owned(), key.clone());
        write(&path, &keys)?;
        Service::new(&url, Some(&key))
    }

    /// Service d'essai de ce PC. Il s'arrête avec le programme ; ses jeux restent.
    fn start_local(&self) -> Result<String, PublishError> {
        let mut server = lock(&self.0.server);
        if server.is_none() {
            let root = self.0.dir.join("publication-essai");
            let bind = |port| SocketAddr::from((Ipv4Addr::LOCALHOST, port));
            // Un autre éditeur ouvert tient déjà le port habituel.
            let started = PublishServer::start(&root, bind(LOCAL_PORT), None)
                .or_else(|_| PublishServer::start(&root, bind(0), None))?;
            *server = Some(started);
        }
        Ok(server.as_ref().map_or(String::new(), PublishServer::url))
    }

    /// Le jeu publié du projet, et le service qui le tient.
    ///
    /// # Errors
    /// Jeu jamais publié, ou service injoignable.
    pub fn published(&self, project: &Path) -> Result<(Service, Published), PublishError> {
        let place = PageSheet::open(project)?
            .published
            .ok_or_else(|| PublishError::Blocked("ce jeu n'est pas encore publié".to_owned()))?;
        let service = self.service(&place.service)?;
        let game = service.game(&place.game)?;
        Ok((service, game))
    }

    /// Retire le jeu du projet de son service, avec toutes ses versions.
    ///
    /// # Errors
    /// Jeu jamais publié, ou service injoignable.
    pub fn unpublish(&self, project: &Path) -> Result<Published, PublishError> {
        let (service, game) = self.published(project)?;
        service.delete(&game.game)?;
        let mut sheet = PageSheet::open(project)?;
        sheet.published = None;
        sheet.save(project)?;
        self.cancel();
        Ok(game)
    }
}
