//! Outils `build_game` / `build_status` : l'IA lance le build de distribution (phase 16),
//! pour PC ou pour le navigateur (`platform: "web"`, phase 38).
//!
//! La compilation release prend plusieurs minutes : elle tourne dans un fil à part et
//! `build_game` rend la main tout de suite ; l'IA suit l'avancement avec `build_status`.
//! L'état vit dans une ressource du monde ECS ([`BuildJobs`]), pas dans le contexte des
//! outils.

use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use bevy_ecs::prelude::Resource;
use bevy_ecs::world::World;
use se_build::{BuildOptions, ProjectFile, build};
use serde_json::{Map, Value, json};

use crate::ToolContent;

/// État du build en cours ou du dernier build.
#[derive(Debug, Clone)]
enum JobState {
    Idle,
    Running {
        project: String,
        started: Instant,
    },
    Done {
        project: String,
        seconds: f64,
        result: Result<Value, String>,
        /// Numéro du build terminé (1, 2…), pour que l'éditeur n'annonce chaque fin qu'une fois.
        seq: u64,
    },
}

/// Compteur des builds terminés.
static FINISHED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Build de distribution lancé par l'IA (ressource du monde, partagée avec le fil de build).
#[derive(Resource, Clone)]
pub struct BuildJobs(Arc<Mutex<JobState>>);

impl Default for BuildJobs {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(JobState::Idle)))
    }
}

/// Phase 146 : exécutable du jeu déjà compilé, à la place de la compilation du runtime
/// (ressource du monde, facultative).
#[derive(Resource, Debug, Clone)]
pub struct BuildRuntime(pub PathBuf);

impl BuildJobs {
    fn get(&self) -> JobState {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn set(&self, state: JobState) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = state;
    }
}

type Out = Result<(Vec<ToolContent>, String), String>;

fn text(value: &Value) -> ToolContent {
    ToolContent::Text(serde_json::to_string_pretty(value).unwrap_or_default())
}

fn relative(root: &Path, rel: &str, what: &str) -> Result<PathBuf, String> {
    let ok = !rel.is_empty()
        && Path::new(rel)
            .components()
            .all(|c| matches!(c, Component::Normal(_)));
    if ok {
        Ok(root.join(rel))
    } else {
        Err(format!(
            "{what} « {rel} » refusé : chemin relatif à « {} », sans « .. » ni racine",
            root.display()
        ))
    }
}

/// Fichiers `.seproj` du dossier projet.
fn list_projects(root: &Path) -> Vec<String> {
    let mut found: Vec<String> = std::fs::read_dir(root)
        .map(|entries| {
            entries
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.ends_with(".seproj"))
                .collect()
        })
        .unwrap_or_default();
    found.sort();
    found
}

/// `build_game` : lance le build en arrière-plan (PC, ou navigateur avec
/// `"platform": "web"`, phase 38).
pub(crate) fn start(world: &mut World, assets_root: &Path, args: &Map<String, Value>) -> Out {
    let root = assets_root.parent().unwrap_or(Path::new(".")).to_path_buf();
    let projects = list_projects(&root);
    let web = args.get("platform").and_then(Value::as_str) == Some("web");
    let android = args.get("platform").and_then(Value::as_str) == Some("android");
    let mobile = args.get("platform").and_then(Value::as_str) == Some("mobile");
    let rel = match args.get("project").and_then(Value::as_str) {
        Some(p) => Some(p.to_owned()),
        None => match projects.as_slice() {
            [only] => Some(only.clone()),
            // Le build navigateur n'a besoin du projet que pour le titre de la page.
            [] if web => None,
            [] => {
                return Err(format!(
                    "aucun fichier .seproj dans « {} » ; en créer un (name, start_scene…)",
                    root.display()
                ));
            }
            _ => {
                return Err(format!(
                    "plusieurs projets, préciser « project » parmi : {}",
                    projects.join(", ")
                ));
            }
        },
    };
    let loaded = match &rel {
        Some(rel) => {
            let path = relative(&root, rel, "projet")?;
            let project = ProjectFile::load(&path).map_err(|e| {
                format!(
                    "{e} ; projets disponibles : {}",
                    if projects.is_empty() {
                        "aucun".to_owned()
                    } else {
                        projects.join(", ")
                    }
                )
            })?;
            Some((path, project))
        }
        None => None,
    };
    let out_rel = match args.get("out").and_then(Value::as_str) {
        Some(o) => o.to_owned(),
        None if web => "dist/web".to_owned(),
        // À côté de la version PC, pas à sa place.
        None if android => "dist/android".to_owned(),
        None => match &loaded {
            Some((_, project)) if mobile => format!("dist/{}-mobile", project.executable_name()),
            Some((_, project)) => format!("dist/{}", project.executable_name()),
            None => "dist/jeu".to_owned(),
        },
    };
    let out = relative(&root, &out_rel, "dossier de sortie")?;
    let confirm = args.get("confirm").and_then(Value::as_bool) == Some(true);
    if out.exists() && !confirm {
        return Err(format!(
            "confirmation requise : « {out_rel} » existe déjà et sera remplacé. Rappelez \
             build_game avec \"confirm\": true"
        ));
    }
    let steam = args.get("steam").and_then(Value::as_bool).unwrap_or(false);
    // « web » : version navigateur (phase 38) ; « pc » : la machine actuelle ; sinon une
    // plateforme de distribution (phase 61).
    let platform = match args.get("platform").and_then(Value::as_str) {
        Some("web" | "pc" | "mobile") | None => None,
        Some(name) => Some(
            se_build::DistPlatform::from_name(name)
                .map_err(|e| format!("{e} ; ou web (version navigateur), mobile (assets seuls)"))?,
        ),
    };
    let optimize = args
        .get("optimize")
        .and_then(Value::as_bool)
        .unwrap_or(true);

    let jobs = world.get_resource_or_init::<BuildJobs>().clone();
    if let JobState::Running { project, started } = jobs.get() {
        return Err(format!(
            "un build de « {project} » tourne déjà depuis {:.0} s ; suivre avec build_status",
            started.elapsed().as_secs_f64()
        ));
    }
    let name = loaded
        .as_ref()
        .map_or_else(|| "SimpleEngine".to_owned(), |(_, p)| p.name.clone());
    jobs.set(JobState::Running {
        project: name.clone(),
        started: Instant::now(),
    });
    let job: Box<dyn FnOnce() -> Result<Value, String> + Send> = if web {
        let options = se_build::WebBuildOptions {
            project: loaded.map(|(path, _)| path),
            out,
            workspace: se_build::default_workspace(),
            wasm: None,
            default_server: args
                .get("server")
                .and_then(Value::as_str)
                .map(str::to_owned),
        };
        Box::new(move || {
            se_build::build_web(&options)
                .map(|r| {
                    json!({
                        "platform": "web",
                        "out": r.out.display().to_string(),
                        "files": r.files.iter().map(|f| f.display().to_string()).collect::<Vec<_>>(),
                        "wasm_bytes": r.wasm_bytes,
                        "assets": r.assets,
                        "server": r.server,
                        "advice": r.advice,
                        "summary": r.summary(),
                    })
                })
                .map_err(|e| e.to_string())
        })
    } else {
        let Some((project_path, _)) = loaded else {
            jobs.set(JobState::Idle);
            return Err("aucun projet à construire".to_owned());
        };
        if mobile {
            let options = se_build::MobileBuildOptions {
                project: project_path,
                out,
                workspace: se_build::default_workspace(),
                textures: args
                    .get("mobile_textures")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
            };
            Box::new(move || {
                se_build::build_mobile(&options)
                    .map(|r| {
                        json!({
                            "platform": "mobile",
                            "out": r.out.display().to_string(),
                            "pak": r.pak_path.display().to_string(),
                            "pak_files": r.pak.files.len(),
                            "pak_bytes": r.pak.pak_bytes,
                            "pak_hash": r.pak.hash,
                            "textures": r.pipeline.textures,
                            "summary": r.summary(),
                        })
                    })
                    .map_err(|e| e.to_string())
            })
        } else {
            let options = BuildOptions {
                project: project_path,
                out,
                steam,
                target: None,
                platform,
                // Le runtime de remplacement est celui de cette machine, pas d'un téléphone.
                runtime: world
                    .get_resource::<BuildRuntime>()
                    .filter(|_| !android)
                    .map(|r| r.0.clone()),
                workspace: se_build::default_workspace(),
                optimize,
            };
            Box::new(move || {
                build(&options)
                .map(|r| {
                    json!({
                        "game_dir": r.game_dir.display().to_string(),
                        "executable": r.executable.display().to_string(),
                        "platform": r.platform.name(),
                        "platform_files": r.platform_files.iter().map(|f| f.display().to_string()).collect::<Vec<_>>(),
                        "pak_files": r.pak.files.len(),
                        "pak_bytes": r.pak.pak_bytes,
                        "pak_hash": r.pak.hash,
                        "steam_files": r.steam_files.iter().map(|f| f.display().to_string()).collect::<Vec<_>>(),
                        "textures": r.pipeline.as_ref().map(|p| &p.textures),
                        "summary": r.summary(),
                    })
                })
                .map_err(|e| e.to_string())
            })
        }
    };
    let thread_jobs = jobs.clone();
    let thread_name = name.clone();
    let spawned = std::thread::Builder::new()
        .name("se-build".to_owned())
        .spawn(move || {
            let started = Instant::now();
            let result = job();
            thread_jobs.set(JobState::Done {
                project: thread_name,
                seconds: started.elapsed().as_secs_f64(),
                result,
                seq: FINISHED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1,
            });
        });
    if let Err(e) = spawned {
        jobs.set(JobState::Idle);
        return Err(format!("fil de build impossible à créer : {e}"));
    }
    if mobile {
        let summary = format!(
            "paquet mobile de « {name} » lancé vers « {out_rel} » ; suivre avec build_status"
        );
        return Ok((vec![ToolContent::Text(summary.clone())], summary));
    }
    let summary = format!(
        "build {}de « {name} » lancé vers « {out_rel} »{} ; compilation release de quelques \
         minutes, suivre avec build_status",
        if web {
            "navigateur (WebGPU) "
        } else if android {
            "Android "
        } else {
            ""
        },
        if steam && !web { " (avec Steam)" } else { "" }
    );
    Ok((vec![ToolContent::Text(summary.clone())], summary))
}

/// Bouton « Build » de l'éditeur : même chemin que l'outil `build_game` (projet unique du
/// dossier, sortie `dist/<exécutable>` remplacée). Renvoie le message à afficher.
///
/// # Errors
/// Pas de `.seproj`, projet invalide, build déjà en cours.
pub fn start_build(world: &mut World, assets_root: &Path, steam: bool) -> Result<String, String> {
    let mut args = Map::new();
    args.insert("confirm".into(), json!(true));
    args.insert("steam".into(), json!(steam));
    start(world, assets_root, &args).map(|(_, summary)| summary)
}

/// Bouton « Build web » de l'éditeur (phase 38) : `build_game` avec `platform: "web"`,
/// sortie `dist/web` remplacée.
///
/// # Errors
/// Projet invalide, build déjà en cours.
pub fn start_web_build(world: &mut World, assets_root: &Path) -> Result<String, String> {
    let mut args = Map::new();
    args.insert("confirm".into(), json!(true));
    args.insert("platform".into(), json!("web"));
    start(world, assets_root, &args).map(|(_, summary)| summary)
}

/// Bouton « Build Android » de l'éditeur (phase 147) : `build_game` avec
/// `platform: "android"`, sortie `dist/android` remplacée.
///
/// # Errors
/// Projet invalide, build déjà en cours.
pub fn start_android_build(world: &mut World, assets_root: &Path) -> Result<String, String> {
    let mut args = Map::new();
    args.insert("confirm".into(), json!(true));
    args.insert("platform".into(), json!("android"));
    start(world, assets_root, &args).map(|(_, summary)| summary)
}

/// Jeu produit par un build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltGame {
    /// Dossier à distribuer.
    pub dir: PathBuf,
    /// Programme à lancer.
    pub executable: PathBuf,
}

/// Jeu produit par le dernier build, s'il a réussi (hors build navigateur).
#[must_use]
pub fn last_build_output(world: &World) -> Option<BuiltGame> {
    let JobState::Done { result, .. } = world.get_resource::<BuildJobs>()?.get() else {
        return None;
    };
    let result = result.ok()?;
    let path = |key: &str| result.get(key)?.as_str().map(PathBuf::from);
    Some(BuiltGame {
        dir: path("game_dir")?,
        executable: path("executable")?,
    })
}

/// Dernier build terminé : `(numéro, Ok(résumé) | Err(erreur))`, `None` si aucun.
#[must_use]
pub fn last_build(world: &World) -> Option<(u64, Result<String, String>)> {
    let jobs = world.get_resource::<BuildJobs>()?;
    match jobs.get() {
        JobState::Done { result, seq, .. } => Some((
            seq,
            result.map(|r| {
                r.get("summary")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim_end()
                    .to_owned()
            }),
        )),
        _ => None,
    }
}

/// `true` si un build tourne.
#[must_use]
pub fn build_running(world: &World) -> bool {
    world
        .get_resource::<BuildJobs>()
        .is_some_and(|j| matches!(j.get(), JobState::Running { .. }))
}

/// `build_status` : état du build en cours ou du dernier build.
pub(crate) fn status(world: &mut World) -> Out {
    let jobs = world.get_resource_or_init::<BuildJobs>().clone();
    let (value, summary) = match jobs.get() {
        JobState::Idle => (
            json!({ "state": "idle" }),
            "aucun build lancé (outil build_game)".to_owned(),
        ),
        JobState::Running { project, started } => {
            let s = started.elapsed().as_secs_f64();
            (
                json!({ "state": "running", "project": project, "seconds": s }),
                format!("build de « {project} » en cours depuis {s:.0} s"),
            )
        }
        JobState::Done {
            project,
            seconds,
            result: Ok(report),
            ..
        } => (
            json!({ "state": "done", "project": project, "seconds": seconds, "report": report }),
            format!("build de « {project} » terminé en {seconds:.0} s"),
        ),
        JobState::Done {
            project,
            seconds,
            result: Err(e),
            ..
        } => (
            json!({ "state": "failed", "project": project, "seconds": seconds, "error": e }),
            format!("build de « {project} » échoué : {e}"),
        ),
    };
    Ok((vec![text(&value)], summary))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_confined_and_errors_list_projects() {
        let root = std::env::temp_dir().join(format!("se_mcp_build_{}", std::process::id()));
        let assets = root.join("assets");
        std::fs::create_dir_all(&assets).unwrap();
        std::fs::write(root.join("a.seproj"), "x").unwrap();
        std::fs::write(root.join("b.seproj"), "x").unwrap();
        let mut world = World::new();

        let err = start(&mut world, &assets, &Map::new()).unwrap_err();
        assert!(err.contains("a.seproj, b.seproj"), "{err}");

        let mut args = Map::new();
        args.insert("project".into(), json!("../x.seproj"));
        assert!(
            start(&mut world, &assets, &args)
                .unwrap_err()
                .contains("refusé")
        );

        let (_, summary) = status(&mut world).unwrap();
        assert!(summary.contains("aucun build"), "{summary}");
        let _ = std::fs::remove_dir_all(&root);
    }
}
