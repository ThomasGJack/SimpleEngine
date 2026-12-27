//! Vérification d'un jeu avant l'envoi : ce qui empêcherait de jouer arrête la publication, avec
//! la cause et quoi faire. L'archive essayée est celle qui part.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use se_access::audit::{Severity, audit_project};
use serde::Serialize;

use crate::{Package, PageSheet, pack};

/// Taille la plus grande d'un jeu publié (octets).
pub const MAX_GAME_BYTES: u64 = 200 * 1024 * 1024;
/// Au-delà, la première image dépasse 10 s avec une connexion à 50 Mbit/s.
const SLOW_BYTES: u64 = 45 * 1024 * 1024;
const MAX_FILES: usize = 5000;
/// Ticks joués par l'essai : 3 secondes de jeu.
const TRIAL_TICKS: u32 = 60;
/// Un jeu qui n'a pas joué ces ticks à temps est arrêté.
const TRIAL_LIMIT: Duration = Duration::from_secs(120);
/// Constats listés par règle ; les suivants sont comptés.
const MAX_LISTED: usize = 20;

/// Problème trouvé.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Issue {
    /// `true` : le jeu ne part pas.
    pub blocking: bool,
    /// Règle : `page`, `online`, `scene`, `file`, `start`, `script`, `size`, `licence` ou
    /// `access`.
    pub rule: &'static str,
    /// Fichier ou réglage concerné.
    pub place: String,
    /// Ce qui ne va pas.
    pub problem: String,
    /// Comment le corriger.
    pub fix: String,
}

/// Bilan d'une vérification.
#[derive(Debug, Clone, Default, Serialize)]
pub struct CheckReport {
    /// Problèmes, ceux qui arrêtent l'envoi d'abord.
    pub issues: Vec<Issue>,
    /// Taille de l'archive (octets).
    pub game_bytes: u64,
    /// Fichiers dans l'archive.
    pub files: usize,
    /// Le jeu a été lancé et a joué ses premières secondes.
    pub started: bool,
}

impl CheckReport {
    /// Le jeu peut partir.
    #[must_use]
    pub fn ready(&self) -> bool {
        !self.issues.iter().any(|i| i.blocking)
    }

    /// Ce qui arrête l'envoi, en une ligne par cause.
    #[must_use]
    pub fn blockers(&self) -> String {
        let lines = self.issues.iter().filter(|i| i.blocking);
        lines
            .map(|i| format!("{} : {} ({})", i.place, i.problem, i.fix))
            .collect::<Vec<_>>()
            .join(" ; ")
    }

    fn add(&mut self, blocking: bool, rule: &'static str, place: &str, what: (String, &str)) {
        self.issues.push(Issue {
            blocking,
            rule,
            place: place.to_owned(),
            problem: what.0,
            fix: what.1.to_owned(),
        });
    }
}

/// Lance le jeu pour de vrai, sans fenêtre.
#[derive(Debug, Clone)]
pub struct Trial {
    /// Programme du jeu (`client`, ou le runtime livré avec l'installation).
    pub player: PathBuf,
}

/// Vérifie `project` et écrit son archive dans `pak`. Sans `trial`, le jeu n'est pas lancé et le
/// bilan le dit. L'archive n'est rendue que si elle a pu être écrite.
#[must_use]
pub fn check(
    project: &Path,
    sheet: &PageSheet,
    workspace: &Path,
    pak: &Path,
    trial: Option<&Trial>,
) -> (CheckReport, Option<Package>) {
    let mut report = CheckReport::default();
    let name = project
        .file_name()
        .map_or(String::new(), |n| n.to_string_lossy().into_owned());
    if let Err(e) = sheet.validate() {
        report.add(
            true,
            "page",
            crate::SHEET_FILE,
            (e.to_string(), "corriger la page du jeu"),
        );
    }
    match sheet.read_image(project) {
        Ok(Some(_)) => {}
        Ok(None) => report.add(
            false,
            "page",
            crate::SHEET_FILE,
            (
                "pas d'image".to_owned(),
                "en prendre une dans le jeu : elle s'affiche avec le lien",
            ),
        ),
        Err(e) => report.add(
            true,
            "page",
            &sheet.image,
            (e.to_string(), "choisir une autre image PNG ou JPEG"),
        ),
    }
    let package = match pack(project, workspace, pak) {
        Ok(package) => package,
        Err(e) => {
            let _ = std::fs::remove_file(pak);
            report.add(true, "scene", &name, (e.to_string(), "corriger le projet"));
            return (report, None);
        }
    };
    report.game_bytes = package.bytes;
    report.files = package.files.len();
    let online = package.project.multiplayer.as_ref();
    if online.is_some_and(|m| !m.menu) {
        report.add(
            true,
            "online",
            &name,
            (
                "ce jeu rejoint un serveur au lancement : dans une page, personne ne peut y jouer"
                    .to_owned(),
                "publier un jeu solo, ou ouvrir le jeu sur sa scène en solo ([multiplayer] menu = true)",
            ),
        );
    }
    check_files(project, &package, &mut report);
    check_size(&package, &name, &mut report);
    check_licences(project, &package, workspace, &mut report);
    check_access(project, &package, &mut report);
    if report
        .issues
        .iter()
        .any(|i| i.rule == "online" && i.blocking)
    {
        // Rien à lancer sans serveur.
    } else if let Some(trial) = trial {
        report.started = try_game(trial, pak, &name, &mut report);
    } else {
        report.add(
            true,
            "start",
            &name,
            (
                "le jeu n'a pas pu être essayé : programme du jeu introuvable".to_owned(),
                "réparer l'installation depuis le hub, ou « cargo build -p client »",
            ),
        );
    }
    report.issues.sort_by_key(|i| !i.blocking);
    (report, Some(package))
}

fn check_files(project: &Path, package: &Package, report: &mut CheckReport) {
    let assets = crate::sheet::assets_of(project, &package.project);
    let used = |file: &str| package.files.iter().any(|f| f == file);
    let broken = match se_assetpipe::ids::broken_links(&assets) {
        Ok(broken) => broken,
        Err(e) => {
            report.add(
                true,
                "file",
                &package.project.assets,
                (e.to_string(), "réparer ce fichier"),
            );
            return;
        }
    };
    let broken: Vec<_> = broken.iter().filter(|b| used(&b.file)).collect();
    for link in broken.iter().take(MAX_LISTED) {
        let fix = match link.similar.first() {
            Some(similar) => format!("remettre le fichier, ou choisir « {similar} »"),
            None => "remettre le fichier, ou retirer ce qui s'en sert".to_owned(),
        };
        report.add(
            true,
            "file",
            &link.file,
            (format!("« {} » est absent", link.link), &fix),
        );
    }
    if broken.len() > MAX_LISTED {
        report.add(
            true,
            "file",
            &package.project.assets,
            (
                format!("et {} autres fichiers absents", broken.len() - MAX_LISTED),
                "voir les liens cassés dans l'explorateur de fichiers",
            ),
        );
    }
}

fn check_size(package: &Package, name: &str, report: &mut CheckReport) {
    let mb = package.bytes.div_ceil(1024 * 1024);
    if package.bytes > MAX_GAME_BYTES {
        report.add(
            true,
            "size",
            name,
            (
                format!("le jeu pèse {mb} Mo, {} au plus", MAX_GAME_BYTES >> 20),
                "alléger les textures, les sons et les modèles les plus gros",
            ),
        );
    } else if package.bytes > SLOW_BYTES {
        report.add(
            false,
            "size",
            name,
            (
                format!("le jeu pèse {mb} Mo : il met plus de 10 s à s'ouvrir"),
                "alléger les textures, les sons et les modèles les plus gros",
            ),
        );
    }
    if package.files.len() > MAX_FILES {
        report.add(
            true,
            "size",
            name,
            (
                format!("{} fichiers, {MAX_FILES} au plus", package.files.len()),
                "retirer les fichiers qui ne servent pas ([pipeline] keep)",
            ),
        );
    }
}

/// Images, sons, modèles et polices venus d'ailleurs, quand le projet ne cite aucun auteur.
fn check_licences(project: &Path, package: &Package, workspace: &Path, report: &mut CheckReport) {
    if project.with_file_name(se_build::LICENCES_FILE).is_file() {
        return;
    }
    let assets = crate::sheet::assets_of(project, &package.project);
    let ours = |file: &str| {
        let (own, shipped) = (assets.join(file), workspace.join("assets").join(file));
        match (std::fs::metadata(&own), std::fs::metadata(&shipped)) {
            (Ok(a), Ok(b)) => {
                a.len() == b.len() && std::fs::read(own).ok() == std::fs::read(shipped).ok()
            }
            _ => false,
        }
    };
    let media: Vec<&String> = package
        .files
        .iter()
        .filter(|f| {
            let ext = f
                .rsplit('.')
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase();
            matches!(
                ext.as_str(),
                "png" | "jpg" | "jpeg" | "ogg" | "wav" | "mp3" | "glb" | "ttf" | "otf"
            )
        })
        .filter(|f| assets.join(f).is_file() && !ours(f))
        .collect();
    let Some(first) = media.first() else { return };
    report.add(
        false,
        "licence",
        first,
        (
            match media.len() {
                1 => "aucun auteur cité pour ce fichier".to_owned(),
                count => format!("aucun auteur cité, comme pour {} autres fichiers", count - 1),
            },
            "s'ils ne sont pas de toi, vérifier que leur licence permet de les publier et citer leurs \
             auteurs dans LICENCES.txt, à côté du projet",
        ),
    );
}

fn check_access(project: &Path, package: &Package, report: &mut CheckReport) {
    let found = audit_project(&crate::sheet::assets_of(project, &package.project));
    let found = found
        .into_iter()
        .filter(|f| f.severity != Severity::Advice)
        .filter(|f| {
            package
                .files
                .iter()
                .any(|p| f.place.starts_with(p.as_str()))
        });
    for finding in found.take(MAX_LISTED) {
        // Un éclat rapide peut déclencher une crise d'épilepsie chez un joueur inconnu.
        let blocking = finding.rule == "flash" && finding.severity == Severity::Error;
        report.add(
            blocking,
            "access",
            &finding.place,
            (finding.problem, &finding.fix),
        );
    }
}

/// Joue les premières secondes. Rend `true` si le jeu est allé au bout.
fn try_game(trial: &Trial, pak: &Path, name: &str, report: &mut CheckReport) -> bool {
    let output = match play(&trial.player, pak) {
        Ok(output) => output,
        Err(reason) => {
            report.add(
                true,
                "start",
                name,
                (
                    format!("le jeu ne démarre pas : {reason}"),
                    "lancer le jeu depuis l'éditeur",
                ),
            );
            return false;
        }
    };
    let mut seen: Vec<&str> = Vec::new();
    for line in output.text.lines() {
        let error = line.trim().strip_prefix("[erreur] ");
        let fault = line.trim().starts_with("système « ").then_some(line.trim());
        if let Some(text) = error.or(fault)
            && !seen.contains(&text)
            && seen.len() < MAX_LISTED
        {
            seen.push(text);
            // « fichier.luau:12 : message »
            let (place, problem) = text.split_once(" : ").unwrap_or((name, text));
            report.add(
                true,
                "script",
                place,
                (
                    problem.to_owned(),
                    "corriger le script, puis publier de nouveau",
                ),
            );
        }
    }
    if !output.success {
        let last = output.text.lines().rev().find(|l| !l.trim().is_empty());
        report.add(
            true,
            "start",
            name,
            (
                format!(
                    "le jeu s'arrête au lancement : {}",
                    last.unwrap_or("sans message").trim()
                ),
                "lancer le jeu depuis l'éditeur pour voir la cause",
            ),
        );
    }
    output.success
}

struct Output {
    success: bool,
    text: String,
}

fn play(player: &Path, pak: &Path) -> Result<Output, String> {
    let home = pak.with_extension("essai");
    let mut command = Command::new(player);
    command
        .arg("--pak")
        .arg(pak)
        .args(["--headless", "--fast", "--ticks", &TRIAL_TICKS.to_string()])
        // L'essai ne touche ni aux parties de la personne, ni au jeu exporté qu'elle a ouvert.
        .envs(["LOCALAPPDATA", "XDG_DATA_HOME"].map(|name| (name, &home)))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Pas de console noire devant l'éditeur.
        command.creation_flags(0x0800_0000);
    }
    let mut child = command
        .spawn()
        .map_err(|e| format!("« {} » : {e}", player.display()))?;
    // Les deux sorties sont lues pendant le jeu : pleines, elles le bloqueraient.
    let out = child.stdout.take().map(reader);
    let err = child.stderr.take().map(reader);
    let end = Instant::now() + TRIAL_LIMIT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(20)),
            Ok(None) => break Err(format!("rien au bout de {} s", TRIAL_LIMIT.as_secs())),
            Err(e) => break Err(e.to_string()),
        }
    };
    if status.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let _ = std::fs::remove_dir_all(&home);
    let text = [out, err]
        .into_iter()
        .flatten()
        .filter_map(|r| r.join().ok())
        .collect::<Vec<_>>()
        .join("\n");
    status.map(|status| Output {
        success: status.success(),
        text,
    })
}

fn reader(mut from: impl Read + Send + 'static) -> std::thread::JoinHandle<String> {
    /// Un jeu bavard ne remplit pas la mémoire.
    const MAX_TEXT: u64 = 4 * 1024 * 1024;
    std::thread::spawn(move || {
        let mut data = Vec::new();
        let _ = from.by_ref().take(MAX_TEXT).read_to_end(&mut data);
        let _ = std::io::copy(&mut from, &mut std::io::sink());
        String::from_utf8_lossy(&data).into_owned()
    })
}
