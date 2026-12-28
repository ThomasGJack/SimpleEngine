//! Rapports de crash `.secrash`.
//!
//! [`install`] pose un crochet de panique : à chaque panique, un rapport JSON versionné
//! est écrit dans le dossier des crashs (version du moteur, OS, message, emplacement,
//! pile d'appels, derniers messages de log, scène ouverte), puis le crochet précédent
//! s'exécute (message habituel dans la console). L'IA lit les rapports avec
//! [`list_crashes`] / [`read_crash`] (outils MCP `list_crashes`, `read_crash`).
//!
//! Le contexte joint au rapport se remplit pendant l'exécution : [`note`] (log récent,
//! 50 lignes gardées) et [`set_scene`].

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::DebugError;
use crate::error::{check_name, list_or_none};

/// Version du format `.secrash`.
pub const CRASH_VERSION: u32 = 1;
/// Extension des rapports de crash.
pub const CRASH_EXTENSION: &str = "secrash";
/// Nombre de lignes de log gardées pour le rapport.
pub const RECENT_LOG_LINES: usize = 50;

/// Rapport de crash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrashReport {
    /// Version du format ([`CRASH_VERSION`]).
    pub version: u32,
    /// Application (« client », « server », « editor »…).
    pub app: String,
    /// Version de l'application ou du moteur.
    pub app_version: String,
    /// Date (secondes Unix).
    pub time_unix: u64,
    /// Système (« linux », « windows », « macos »).
    pub os: String,
    /// Architecture (« x86_64 », « aarch64 »).
    pub arch: String,
    /// Fil qui a paniqué.
    pub thread: String,
    /// Message de la panique.
    pub message: String,
    /// Fichier:ligne:colonne de la panique.
    pub location: Option<String>,
    /// Pile d'appels.
    pub backtrace: String,
    /// Derniers messages de log notés avec [`note`].
    pub recent_logs: Vec<String>,
    /// Scène ouverte au moment du crash.
    pub scene: Option<String>,
    /// Jeu lancé, si le programme en ouvre un (phase 164 : le rapport part à son créateur).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game: Option<String>,
    /// Carte graphique.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu: Option<String>,
    /// Dernières étapes notées avec [`step`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<String>,
}

/// Résumé d'un rapport (pour une liste).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CrashSummary {
    /// Nom du fichier.
    pub file: String,
    /// Application.
    pub app: String,
    /// Date (secondes Unix).
    pub time_unix: u64,
    /// Message de la panique.
    pub message: String,
    /// Emplacement.
    pub location: Option<String>,
}

struct Context {
    app: String,
    app_version: String,
    dir: Option<PathBuf>,
    logs: VecDeque<String>,
    scene: Option<String>,
    game: Option<String>,
    gpu: Option<String>,
    steps: VecDeque<(u64, &'static str)>,
}

static CONTEXT: Mutex<Context> = Mutex::new(Context {
    app: String::new(),
    app_version: String::new(),
    dir: None,
    logs: VecDeque::new(),
    scene: None,
    game: None,
    gpu: None,
    steps: VecDeque::new(),
});

fn context() -> std::sync::MutexGuard<'static, Context> {
    CONTEXT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Dossier des crashs par défaut : `<dossier utilisateur du jeu>/crashes`.
#[must_use]
pub fn default_dir(app: &str) -> PathBuf {
    se_platform::paths::user_data_dir(app).join("crashes")
}

/// Dossier des crashs choisi par [`install`] (ou `None` si rien n'est installé).
#[must_use]
pub fn installed_dir() -> Option<PathBuf> {
    context().dir.clone()
}

/// Installe le crochet de panique. Appeler une fois au démarrage ; un second appel
/// change seulement l'application et le dossier.
pub fn install(app: &str, app_version: &str, dir: &Path) {
    let first = {
        let mut ctx = context();
        let first = ctx.dir.is_none();
        app.clone_into(&mut ctx.app);
        app_version.clone_into(&mut ctx.app_version);
        ctx.dir = Some(dir.to_path_buf());
        first
    };
    if !first {
        return;
    }
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let report = report_from_panic(info);
        match write_report(&report) {
            Ok(Some(path)) => eprintln!("rapport de crash écrit : {}", path.display()),
            Ok(None) => {}
            Err(e) => eprintln!("rapport de crash impossible : {e}"),
        }
        previous(info);
    }));
}

/// Note une ligne de log pour le prochain rapport (les 50 dernières sont gardées).
pub fn note(line: impl Into<String>) {
    let mut ctx = context();
    if ctx.logs.len() == RECENT_LOG_LINES {
        ctx.logs.pop_front();
    }
    ctx.logs.push_back(line.into());
}

/// Note une étape de l'utilisation du moteur (« scène ouverte », nom d'un outil).
///
/// Le texte est écrit dans le code du moteur (`'static`) : il ne peut contenir ni nom, ni chemin,
/// ni bout de projet. C'est le seul journal joint à un rapport envoyé à l'équipe (phase 226).
pub fn step(what: &'static str) {
    let mut ctx = context();
    if ctx.steps.back().is_some_and(|(_, last)| *last == what) {
        return;
    }
    if ctx.steps.len() == RECENT_LOG_LINES {
        ctx.steps.pop_front();
    }
    ctx.steps.push_back((now_unix(), what));
}

/// Note la carte graphique.
pub fn set_gpu(gpu: &str) {
    context().gpu = Some(gpu.to_owned());
}

/// Note la scène ouverte (`None` : aucune).
pub fn set_scene(scene: Option<&str>) {
    context().scene = scene.map(str::to_owned);
}

/// Note le jeu lancé et sa version : la version remplace celle du moteur dans le rapport.
pub fn set_game(name: &str, version: &str) {
    let mut ctx = context();
    ctx.game = Some(name.to_owned());
    version.clone_into(&mut ctx.app_version);
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Construit le rapport d'une panique.
#[must_use]
pub fn report_from_panic(info: &std::panic::PanicHookInfo<'_>) -> CrashReport {
    let payload = info.payload();
    let message = payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "panique sans message".to_owned());
    let location = info
        .location()
        .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()));
    build_report(message, location)
}

/// Construit un rapport à partir du contexte courant (aussi utile hors panique).
#[must_use]
pub fn build_report(message: String, location: Option<String>) -> CrashReport {
    let backtrace = std::backtrace::Backtrace::force_capture().to_string();
    let thread = std::thread::current()
        .name()
        .unwrap_or("sans nom")
        .to_owned();
    let now = now_unix();
    let ctx = context();
    CrashReport {
        version: CRASH_VERSION,
        app: if ctx.app.is_empty() {
            "inconnu".to_owned()
        } else {
            ctx.app.clone()
        },
        app_version: ctx.app_version.clone(),
        time_unix: now,
        os: std::env::consts::OS.to_owned(),
        arch: std::env::consts::ARCH.to_owned(),
        thread,
        message,
        location,
        backtrace,
        recent_logs: ctx.logs.iter().cloned().collect(),
        scene: ctx.scene.clone(),
        game: ctx.game.clone(),
        gpu: ctx.gpu.clone(),
        steps: ctx
            .steps
            .iter()
            .map(|(time, what)| format!("{} s avant : {what}", now.saturating_sub(*time)))
            .collect(),
    }
}

/// Écrit le rapport dans le dossier installé. `Ok(None)` si [`install`] n'a pas été appelé.
///
/// # Errors
/// Dossier ou fichier impossible à écrire.
pub fn write_report(report: &CrashReport) -> Result<Option<PathBuf>, DebugError> {
    let Some(dir) = installed_dir() else {
        return Ok(None);
    };
    write_report_to(&dir, report).map(Some)
}

/// Écrit le rapport dans `dir` ; renvoie le chemin du fichier.
///
/// # Errors
/// Dossier ou fichier impossible à écrire.
pub fn write_report_to(dir: &Path, report: &CrashReport) -> Result<PathBuf, DebugError> {
    std::fs::create_dir_all(dir).map_err(|e| DebugError::io(dir, &e))?;
    let app: String = report
        .app
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    // Une page web n'a pas de numéro de programme.
    #[cfg(target_arch = "wasm32")]
    let process = 0;
    #[cfg(not(target_arch = "wasm32"))]
    let process = std::process::id();
    let mut n = 0u32;
    let path = loop {
        let suffix = if n == 0 {
            String::new()
        } else {
            format!("-{n}")
        };
        let candidate = dir.join(format!(
            "{app}-{}-{}{suffix}.{CRASH_EXTENSION}",
            report.time_unix, process
        ));
        if !candidate.exists() {
            break candidate;
        }
        n += 1;
    };
    let text = serde_json::to_string_pretty(report).map_err(|e| DebugError::json(&path, &e))?;
    std::fs::write(&path, text).map_err(|e| DebugError::io(&path, &e))?;
    Ok(path)
}

fn crash_files(dir: &Path) -> Vec<String> {
    let mut files: Vec<String> = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| {
                    Path::new(n)
                        .extension()
                        .is_some_and(|e| e == CRASH_EXTENSION)
                })
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    files
}

/// Lit un rapport par son nom de fichier.
///
/// # Errors
/// Rapport introuvable (avec la liste de ceux qui existent), JSON invalide, mauvaise version.
pub fn read_crash(dir: &Path, file: &str) -> Result<CrashReport, DebugError> {
    check_name(file)?;
    let path = dir.join(file);
    if !path.is_file() {
        return Err(DebugError::NotFound {
            what: "rapport de crash",
            name: file.to_owned(),
            available: list_or_none(&crash_files(dir)),
        });
    }
    let text = std::fs::read_to_string(&path).map_err(|e| DebugError::io(&path, &e))?;
    let report: CrashReport =
        serde_json::from_str(&text).map_err(|e| DebugError::json(&path, &e))?;
    if report.version != CRASH_VERSION {
        return Err(DebugError::Version {
            path: path.display().to_string(),
            found: report.version,
            expected: CRASH_VERSION,
        });
    }
    Ok(report)
}

/// Résumés des rapports de `dir`, du plus récent au plus ancien.
#[must_use]
pub fn list_crashes(dir: &Path) -> Vec<CrashSummary> {
    let mut list: Vec<CrashSummary> = crash_files(dir)
        .into_iter()
        .filter_map(|file| {
            let report = read_crash(dir, &file).ok()?;
            Some(CrashSummary {
                file,
                app: report.app,
                time_unix: report.time_unix,
                message: report.message,
                location: report.location,
            })
        })
        .collect();
    list.sort_by(|a, b| b.time_unix.cmp(&a.time_unix).then(b.file.cmp(&a.file)));
    list
}
