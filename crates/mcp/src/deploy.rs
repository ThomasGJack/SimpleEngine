//! Outils de déploiement (phase 40) : l'IA met un serveur en ligne et gère ses sauvegardes.
//!
//! - `set_deploy_target` (`run`) : écrit une cible `.sedeploy` (confirmation pour remplacer).
//! - `deploy_server` (`run`) : lance le déploiement en arrière-plan (ou le simule).
//! - `deploy_status` (`read`) : étapes, journal, durée, adresse « en ligne ».
//! - `backup_now` (`run`) : archive le dossier de sauvegarde et l'envoie sur S3 (`SE_S3_*`).
//! - `list_backups` (`read`) : archives locales et distantes.
//!
//! L'état du déploiement vit dans une ressource du monde ([`DeployJobs`]), partagée avec
//! le bouton « Déployer » de l'éditeur.

use std::path::{Component, Path, PathBuf};

use bevy_ecs::prelude::Resource;
use bevy_ecs::world::World;
use se_deploy::{
    BackupOptions, DeployJob, DeployStatus, DeployTarget, S3Client, S3Config, list_targets,
};
use serde_json::{Map, Value, json};

use crate::tools::object;
use crate::{Permission, ToolContent, ToolDef, ToolHints};

/// Déploiement lancé par l'IA ou l'éditeur (ressource du monde).
#[derive(Resource, Clone, Default)]
pub struct DeployJobs(pub DeployJob);

/// Dossier de sauvegarde par défaut, relatif au projet.
pub const DEFAULT_SAVE_DIR: &str = ".simpleengine/save";

type Out = Result<(Vec<ToolContent>, String), String>;

fn text(value: &Value) -> ToolContent {
    ToolContent::Text(serde_json::to_string_pretty(value).unwrap_or_default())
}

pub(crate) fn defs() -> Vec<ToolDef> {
    vec![
        ToolDef {
            name: "set_deploy_target",
            description: "Écrit une cible de déploiement `<file>` (.sedeploy, TOML versionné, dossier projet) depuis `target` (JSON) : {\"version\": 1, \"name\": \"prod\", \"kind\": \"docker\" | \"ssh\", \"game_dir\": \"assets\", \"docker\": {\"port\": 5000, \"host\": \"ssh://user@vps\" (vide = Docker local), \"image\", \"container\", \"admin_port\": 7900 (console d'administration, sur 127.0.0.1 de la machine ; 0 = non), \"volume\", \"build\": true, \"server_args\": [\"--backup-every\", \"60\"], \"pass_env\": [noms de variables transmises, ex. SE_S3_BUCKET]}, \"ssh\": {\"host\": \"user@vps\", \"port\": 22, \"prefix\": \"/opt/simpleengine\", \"game_port\": 5000}}. Aucun secret dans ce fichier. Remplacer un fichier existant demande `confirm: true`.",
            schema: object(
                json!({
                    "file": { "type": "string", "description": "ex. prod.sedeploy" },
                    "target": { "type": "object" },
                    "confirm": { "type": "boolean" }
                }),
                &["file", "target"],
            ),
            permission: Permission::Run,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "deploy_server",
            description: "Déploie le serveur de jeu en arrière-plan et rend la main tout de suite (suivre avec deploy_status). Cible Docker : construit l'image (Dockerfile du moteur), remplace le conteneur, publie le port UDP, puis vérifie par un vrai handshake réseau que le serveur est en ligne. Cible SSH : compile, copie le binaire + scripts/deploy-linux.sh, installe le service systemd. `target` : fichier .sedeploy du dossier projet (facultatif : s'il n'y en a aucun, Docker local sur le port 5000) ; `dry_run: true` liste les commandes sans rien exécuter.",
            schema: object(
                json!({
                    "target": { "type": "string" },
                    "dry_run": { "type": "boolean" }
                }),
                &[],
            ),
            permission: Permission::Run,
            hints: ToolHints::DESTROY.online(),
        },
        ToolDef {
            name: "deploy_status",
            description: "État du déploiement : idle, running (étape en cours), online (adresse UDP du serveur), planned (simulation) ou failed (étape et erreur). Donne chaque étape (commande, état, durée), la durée totale et les dernières lignes du journal (`log_lines`, défaut 30).",
            schema: object(
                json!({ "log_lines": { "type": "integer", "minimum": 0, "maximum": 400 } }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "backup_now",
            description: "Sauvegarde tout de suite : archive zip du dossier `save_dir` (défaut .simpleengine/save du projet ; + dump PostgreSQL si SE_DATABASE_URL et pg_dump), gardée en local (<save_dir>/../backups) et envoyée vers le stockage S3 décrit par les variables SE_S3_ENDPOINT, SE_S3_BUCKET, SE_S3_ACCESS_KEY, SE_S3_SECRET_KEY (SE_S3_REGION, SE_S3_PREFIX facultatives). Rétention : garde les `keep` dernières (défaut 10). Sur un serveur déployé, la commande console `backup` ou `--backup-every` fait la même chose.",
            schema: object(
                json!({
                    "save_dir": { "type": "string" },
                    "server_name": { "type": "string" },
                    "keep": { "type": "integer", "minimum": 1 }
                }),
                &[],
            ),
            permission: Permission::Run,
            hints: ToolHints::DESTROY.online(),
        },
        ToolDef {
            name: "list_backups",
            description: "Liste les archives de sauvegarde (locales et S3 si SE_S3_* est défini), de la plus ancienne à la plus récente : nom, taille, emplacement, chemin ou clé.",
            schema: object(
                json!({
                    "save_dir": { "type": "string" },
                    "server_name": { "type": "string" }
                }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ.online(),
        },
    ]
}

/// Appelle un outil de déploiement ; `None` si `tool` n'en est pas un.
pub(crate) fn call(
    world: &mut World,
    assets_root: &Path,
    tool: &str,
    args: &Map<String, Value>,
) -> Option<Out> {
    let root = project_root(assets_root);
    Some(match tool {
        "set_deploy_target" => set_target(&root, args),
        "deploy_server" => deploy(world, &root, args),
        "deploy_status" => status(world, args),
        "backup_now" => backup_now(&root, args),
        "list_backups" => backups(&root, args),
        _ => return None,
    })
}

fn project_root(assets_root: &Path) -> PathBuf {
    assets_root.parent().unwrap_or(Path::new(".")).to_path_buf()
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

fn names(paths: &[PathBuf]) -> String {
    if paths.is_empty() {
        return "aucune".to_owned();
    }
    paths
        .iter()
        .filter_map(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Cible choisie : fichier donné, seul `.sedeploy` du projet, ou Docker local par défaut.
pub(crate) fn resolve_target(root: &Path, file: Option<&str>) -> Result<DeployTarget, String> {
    let found = list_targets(root);
    match file {
        Some(f) => {
            let path = relative(root, f, "cible")?;
            DeployTarget::load(&path)
                .map_err(|e| format!("{e} ; cibles disponibles : {}", names(&found)))
        }
        None => match found.as_slice() {
            [] => Ok(DeployTarget::local_docker()),
            [only] => DeployTarget::load(only).map_err(|e| e.to_string()),
            _ => Err(format!(
                "plusieurs cibles, préciser « target » parmi : {}",
                names(&found)
            )),
        },
    }
}

fn set_target(root: &Path, args: &Map<String, Value>) -> Out {
    let file = args
        .get("file")
        .and_then(Value::as_str)
        .ok_or("argument « file » manquant (ex. \"prod.sedeploy\")")?;
    if !file.ends_with(".sedeploy") {
        return Err(format!("« {file} » : l'extension doit être .sedeploy"));
    }
    let path = relative(root, file, "fichier")?;
    let value = args
        .get("target")
        .cloned()
        .ok_or("argument « target » manquant (objet JSON de la cible)")?;
    let target: DeployTarget =
        serde_json::from_value(value).map_err(|e| format!("cible invalide : {e}"))?;
    let toml = target.to_toml().map_err(|e| e.to_string())?;
    // Revalide le texte écrit (mêmes règles qu'à la lecture).
    DeployTarget::from_toml(&toml, file).map_err(|e| e.to_string())?;
    let confirm = args.get("confirm").and_then(Value::as_bool) == Some(true);
    if path.exists() && !confirm {
        return Err(format!(
            "confirmation requise : « {file} » existe déjà et sera remplacé. Rappelez \
             set_deploy_target avec \"confirm\": true"
        ));
    }
    std::fs::write(&path, &toml).map_err(|e| format!("écriture de « {file} » impossible : {e}"))?;
    let summary = format!("cible « {} » écrite dans {file}", target.name);
    Ok((
        vec![ToolContent::Text(format!("{summary}\n\n{toml}"))],
        summary,
    ))
}

/// Lance un déploiement (outil `deploy_server` et bouton « Déployer »).
///
/// # Errors
/// Cible introuvable ou invalide, déploiement déjà en cours.
pub fn start_deploy(
    world: &mut World,
    assets_root: &Path,
    target: Option<&str>,
    dry_run: bool,
) -> Result<String, String> {
    start_in(world, &project_root(assets_root), target, dry_run)
}

fn start_in(
    world: &mut World,
    root: &Path,
    target: Option<&str>,
    dry_run: bool,
) -> Result<String, String> {
    let target = resolve_target(root, target)?;
    let jobs = world.get_resource_or_init::<DeployJobs>().clone();
    let name = target.name.clone();
    let kind = format!("{:?}", target.kind).to_lowercase();
    let port = target.game_port();
    jobs.0
        .start(target, &se_build::default_workspace(), root, dry_run)?;
    Ok(if dry_run {
        format!("simulation du déploiement « {name} » ({kind}) : voir deploy_status")
    } else {
        format!(
            "déploiement « {name} » ({kind}, port UDP {port}) lancé ; suivre avec deploy_status \
             (premier build de l'image : plusieurs minutes, ensuite quelques secondes)"
        )
    })
}

fn deploy(world: &mut World, root: &Path, args: &Map<String, Value>) -> Out {
    let target = args.get("target").and_then(Value::as_str);
    let dry_run = args
        .get("dry_run")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let summary = start_in(world, root, target, dry_run)?;
    Ok((vec![ToolContent::Text(summary.clone())], summary))
}

/// État du déploiement (copie), `None` si aucun n'a été lancé.
#[must_use]
pub fn deploy_status(world: &World) -> Option<DeployStatus> {
    world.get_resource::<DeployJobs>().map(|j| j.0.status())
}

fn status(world: &mut World, args: &Map<String, Value>) -> Out {
    let s = world.get_resource_or_init::<DeployJobs>().0.status();
    let lines = args
        .get("log_lines")
        .and_then(Value::as_u64)
        .map_or(30, |n| usize::try_from(n.min(400)).unwrap_or(30));
    let mut value = serde_json::to_value(&s).map_err(|e| e.to_string())?;
    if let Some(log) = value.get_mut("log").and_then(Value::as_array_mut) {
        let excess = log.len().saturating_sub(lines);
        log.drain(..excess);
    }
    if let Some(obj) = value.as_object_mut() {
        obj.insert("summary".into(), json!(s.summary()));
    }
    let summary = s.summary();
    Ok((vec![text(&value)], summary))
}

fn backup_options(root: &Path, args: &Map<String, Value>) -> Result<BackupOptions, String> {
    let save = args
        .get("save_dir")
        .and_then(Value::as_str)
        .unwrap_or(DEFAULT_SAVE_DIR);
    let save_dir = relative(root, save, "dossier de sauvegarde")?;
    let name = args.get("server_name").and_then(Value::as_str).map_or_else(
        || {
            root.file_name().map_or_else(
                || "serveur".to_owned(),
                |n| n.to_string_lossy().into_owned(),
            )
        },
        str::to_owned,
    );
    let mut options = BackupOptions::new(save_dir, &name);
    if let Some(keep) = args.get("keep").and_then(Value::as_u64) {
        options.keep = usize::try_from(keep.max(1)).unwrap_or(1);
    }
    options.database_url = std::env::var("SE_DATABASE_URL")
        .ok()
        .filter(|v| !v.trim().is_empty());
    Ok(options)
}

fn s3() -> Result<Option<S3Client>, String> {
    S3Config::from_env()
        .map(|c| c.map(S3Client::new))
        .map_err(|e| e.to_string())
}

fn backup_now(root: &Path, args: &Map<String, Value>) -> Out {
    let options = backup_options(root, args)?;
    if !options.save_dir.is_dir() {
        return Err(format!(
            "dossier de sauvegarde « {} » introuvable ; le serveur l'écrit avec --save-dir \
             (commande « backup » ou mise à jour), ou préciser « save_dir »",
            options.save_dir.display()
        ));
    }
    let report = se_deploy::run_backup(&options, s3()?.as_ref()).map_err(|e| e.to_string())?;
    let summary = report.summary();
    let value = serde_json::to_value(&report).map_err(|e| e.to_string())?;
    Ok((vec![text(&value)], summary))
}

fn backups(root: &Path, args: &Map<String, Value>) -> Out {
    let options = backup_options(root, args)?;
    let list = se_deploy::list_backups(&options, s3()?.as_ref()).map_err(|e| e.to_string())?;
    let summary = format!("{} archive(s) de sauvegarde", list.len());
    Ok((vec![text(&json!({ "backups": list }))], summary))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_dry_run_and_backups() {
        let root = std::env::temp_dir().join(format!("se_mcp_deploy_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let assets = root.join("assets");
        std::fs::create_dir_all(&assets).unwrap();
        let mut world = World::new();

        // Sans cible : Docker local par défaut.
        assert_eq!(resolve_target(&root, None).unwrap().docker.port, 5000);

        let mut args = Map::new();
        args.insert("file".into(), json!("vps.sedeploy"));
        args.insert(
            "target".into(),
            json!({ "version": 1, "name": "vps", "kind": "ssh", "ssh": { "host": "deploy@vps.exemple.fr" } }),
        );
        call(&mut world, &assets, "set_deploy_target", &args)
            .unwrap()
            .unwrap();
        let err = call(&mut world, &assets, "set_deploy_target", &args)
            .unwrap()
            .unwrap_err();
        assert!(err.contains("confirm"), "{err}");

        let mut args = Map::new();
        args.insert("dry_run".into(), json!(true));
        // Jeu solo : rien à mettre en ligne, et surtout pas la démo du moteur.
        let err = call(&mut world, &assets, "deploy_server", &args)
            .unwrap()
            .unwrap_err();
        assert!(err.contains("make_multiplayer"), "{err}");
        std::fs::write(assets.join("serveur.seserver"), "version = 1").unwrap();
        let (_, summary) = call(&mut world, &assets, "deploy_server", &args)
            .unwrap()
            .unwrap();
        assert!(summary.contains("simulation"), "{summary}");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let (_, s) = call(&mut world, &assets, "deploy_status", &Map::new())
                .unwrap()
                .unwrap();
            if s.contains("rien n'a été exécuté") {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "{s}");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        let mut args = Map::new();
        args.insert("target".into(), json!("../x.sedeploy"));
        let err = call(&mut world, &assets, "deploy_server", &args)
            .unwrap()
            .unwrap_err();
        assert!(err.contains("refusé"), "{err}");

        // Sauvegarde locale (aucun SE_S3_* dans l'environnement des tests).
        if std::env::var("SE_S3_BUCKET").is_err() {
            let err = call(&mut world, &assets, "backup_now", &Map::new())
                .unwrap()
                .unwrap_err();
            assert!(err.contains("introuvable"), "{err}");
            std::fs::create_dir_all(root.join(DEFAULT_SAVE_DIR)).unwrap();
            std::fs::write(root.join(DEFAULT_SAVE_DIR).join("world.sescene"), "{}").unwrap();
            let (_, s) = call(&mut world, &assets, "backup_now", &Map::new())
                .unwrap()
                .unwrap();
            assert!(s.contains("1 fichier"), "{s}");
            let (_, s) = call(&mut world, &assets, "list_backups", &Map::new())
                .unwrap()
                .unwrap();
            assert!(s.starts_with("1 archive"), "{s}");
        }
        assert!(call(&mut world, &assets, "autre", &Map::new()).is_none());
        let _ = std::fs::remove_dir_all(&root);
    }
}
