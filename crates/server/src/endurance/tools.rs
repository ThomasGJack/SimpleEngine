//! Outils MCP de l'essai d'endurance : le lancer, le suivre, l'arrêter. L'essai est un
//! processus à part ; il continue si le serveur qui l'a lancé redémarre.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use se_mcp::{Permission, ToolContent, ToolDef, ToolHints};
use serde_json::{Map, Value, json};

use super::{EndurancePlan, EnduranceReport, STOP_FILE};

type Out = Result<(Vec<ToolContent>, String), String>;

/// Dossier des essais lancés par MCP.
const ROOT: &str = ".simpleengine/endurance";
/// Binaire du serveur à utiliser (tests) ; par défaut, celui qui tourne.
const SERVER_ENV: &str = "SE_ENDURANCE_SERVER";

/// Outils de ce module.
#[must_use]
pub fn tool_defs() -> Vec<ToolDef> {
    let count = |max: u64| json!({ "type": "integer", "minimum": 0, "maximum": max });
    vec![
        ToolDef {
            name: "endurance_start",
            description: "Lance un essai d'endurance : un serveur témoin séparé (la partie en cours n'est pas touchée) avec `bots` bots (défaut 1000) et `players` vrais joueurs témoins (défaut 50) qui gagnent un objet par seconde, pendant `hours` heures (défaut 24 ; 0.02 = un peu plus d'une minute pour essayer). Le réseau, la base et le serveur sont coupés à tour de rôle toutes les `cut_every` secondes, avec `restarts` redémarrages (défaut 3). Il faut une base PostgreSQL : SE_DATABASE_URL du serveur, ou `database` ; elle est coupée par un relais, pas arrêtée, et les joueurs témoins en sont effacés à la fin. Répond tout de suite avec `dir`, le dossier du rapport ; suivre avec endurance_status.",
            schema: json!({ "type": "object", "properties": {
                "hours": { "type": "number", "minimum": 0.0167, "maximum": 744 },
                "bots": count(5000),
                "players": { "type": "integer", "minimum": 1, "maximum": 500 },
                "cut_every": { "type": "integer", "minimum": EndurancePlan::MIN_CUT_EVERY },
                "restarts": count(1000),
                "database": { "type": "string" }
            } }),
            permission: Permission::Run,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "endurance_status",
            description: "État d'un essai d'endurance, pendant ou après : verdict par critère (mémoire stable, aucune perte d'inventaire, ticks sous 50 ms, retour des joueurs), objets gagnés et perdus, coupures et temps de retour, mémoire par vie du serveur, anomalies. `passed` : tous les critères sont remplis sur la durée prévue ; `null` = pas fini ou pas jugeable (la mémoire demande 90 minutes sans redémarrage, le tick un serveur compilé en release). `dir` : un essai précis (défaut : le dernier lancé). `points: true` ajoute les courbes. Le même rapport est dans `dir`/rapport.html.",
            schema: json!({ "type": "object", "properties": {
                "dir": { "type": "string" }, "points": { "type": "boolean" }
            } }),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "endurance_stop",
            description: "Arrête un essai d'endurance avant la fin : le serveur témoin sauvegarde, la base est vérifiée et le rapport est terminé (jusqu'à 2 minutes). `dir` : un essai précis (défaut : le dernier lancé).",
            schema: json!({ "type": "object", "properties": { "dir": { "type": "string" } } }),
            permission: Permission::Run,
            hints: ToolHints::SET,
        },
    ]
}

/// Exécute un outil de ce module ; `None` si `tool` n'en fait pas partie.
pub fn call(tool: &str, args: &Map<String, Value>) -> Option<Out> {
    match tool {
        "endurance_start" => Some(start(args)),
        "endurance_status" => Some(status(args)),
        "endurance_stop" => Some(stop(args)),
        _ => None,
    }
}

fn whole(args: &Map<String, Value>, key: &str) -> Result<Option<u64>, String> {
    args.get(key).map_or(Ok(None), |v| {
        v.as_u64()
            .map(Some)
            .ok_or_else(|| format!("argument « {key} » invalide : entier attendu, reçu {v}"))
    })
}

fn start(args: &Map<String, Value>) -> Out {
    let hours = match args.get("hours") {
        None => 24.0,
        Some(v) => v
            .as_f64()
            .filter(|h| h.is_finite() && *h > 0.0)
            .ok_or_else(|| format!("argument « hours » invalide : nombre attendu, reçu {v}"))?,
    };
    let database = args
        .get("database")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| std::env::var(se_persist::DATABASE_URL_ENV).ok())
        .filter(|url| !url.trim().is_empty())
        .ok_or_else(|| {
            format!(
                "aucune base : donner `database` (postgres://utilisateur:motdepasse@hôte:port/base) \
                 ou lancer le serveur avec {} ; en local, scripts/dev-postgres.sh start en crée une",
                se_persist::DATABASE_URL_ENV
            )
        })?;
    let server = match std::env::var_os(SERVER_ENV) {
        Some(path) => PathBuf::from(path),
        None => std::env::current_exe().map_err(|e| format!("binaire introuvable : {e}"))?,
    };
    let root = std::path::absolute(ROOT).map_err(|e| e.to_string())?;
    let dir = root.join(format!("essai-{}", se_persist::now_millis()));
    let mut plan = EndurancePlan::new((hours * 3600.0).round() as u64, dir.clone(), server);
    let size = |n: u64| usize::try_from(n).unwrap_or(usize::MAX);
    if let Some(n) = whole(args, "bots")? {
        plan.bots = size(n);
    }
    if let Some(n) = whole(args, "players")? {
        plan.players = size(n);
    }
    if let Some(n) = whole(args, "cut_every")? {
        plan.cut_every = n;
    }
    if let Some(n) = whole(args, "restarts")? {
        plan.restarts = size(n);
    }
    plan.check()?;
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("dossier « {} » impossible à créer : {e}", dir.display()))?;
    let log = std::fs::File::create(dir.join("essai.log")).map_err(|e| e.to_string())?;
    let errors = log.try_clone().map_err(|e| e.to_string())?;
    let mut child = Command::new(&plan.server)
        .arg("--endurance")
        .arg(&dir)
        .args(["--endurance-seconds", &plan.seconds.to_string()])
        .args(["--endurance-players", &plan.players.to_string()])
        .args(["--endurance-cut-every", &plan.cut_every.to_string()])
        .args(["--endurance-restarts", &plan.restarts.to_string()])
        .args(["--bots", &plan.bots.to_string()])
        .env(se_persist::DATABASE_URL_ENV, database)
        .stdin(Stdio::null())
        .stdout(log)
        .stderr(errors)
        .spawn()
        .map_err(|e| format!("essai impossible à lancer : {e}"))?;
    let _ = std::thread::Builder::new()
        .name("endurance".to_owned())
        .spawn(move || child.wait());
    let value = json!({
        "dir": dir,
        "plan": plan,
        "cuts_planned": plan.schedule().len(),
        "report": dir.join("rapport.html"),
    });
    let summary = format!(
        "essai de {} s lancé : {} bots, {} joueurs, rapport dans « {} »",
        plan.seconds,
        plan.bots,
        plan.players,
        dir.display()
    );
    Ok((vec![ToolContent::Json(value)], summary))
}

fn trials() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::path::absolute(ROOT)
        .and_then(std::fs::read_dir)
        .into_iter()
        .flatten()
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    dirs
}

/// Dossier demandé, parmi les essais de [`ROOT`] ; par défaut le dernier.
fn dir_of(args: &Map<String, Value>) -> Result<PathBuf, String> {
    let known = trials();
    let Some(name) = args.get("dir").and_then(Value::as_str) else {
        return known
            .last()
            .cloned()
            .ok_or_else(|| "aucun essai lancé : endurance_start d'abord".to_owned());
    };
    let wanted = Path::new(name).file_name();
    known
        .iter()
        .find(|d| d.file_name() == wanted)
        .cloned()
        .ok_or_else(|| {
            let names: Vec<String> = known
                .iter()
                .filter_map(|d| Some(d.file_name()?.to_string_lossy().into_owned()))
                .collect();
            format!(
                "essai « {name} » introuvable ; essais existants : {}",
                if names.is_empty() {
                    "aucun".to_owned()
                } else {
                    names.join(", ")
                }
            )
        })
}

fn status(args: &Map<String, Value>) -> Out {
    let dir = dir_of(args)?;
    let Ok(text) = std::fs::read(dir.join("rapport.json")) else {
        let log = std::fs::read_to_string(dir.join("essai.log")).unwrap_or_default();
        let last: Vec<&str> = log.lines().rev().take(5).collect();
        return Err(format!(
            "pas encore de rapport dans « {} » ; dernières lignes de l'essai : {}",
            dir.display(),
            last.into_iter().rev().collect::<Vec<_>>().join(" | ")
        ));
    };
    let mut report: EnduranceReport =
        serde_json::from_slice(&text).map_err(|e| format!("rapport illisible : {e}"))?;
    let summary = report.summary();
    if args.get("points").and_then(Value::as_bool) != Some(true) {
        report.points.clear();
    }
    let mut value = serde_json::to_value(&report).map_err(|e| e.to_string())?;
    value["dir"] = json!(dir);
    value["summary"] = json!(summary);
    Ok((vec![ToolContent::Json(value)], summary))
}

fn stop(args: &Map<String, Value>) -> Out {
    let dir = dir_of(args)?;
    std::fs::write(dir.join(STOP_FILE), b"")
        .map_err(|e| format!("demande d'arrêt impossible : {e}"))?;
    let summary = format!("arrêt demandé : « {} »", dir.display());
    Ok((
        vec![ToolContent::Json(json!({ "dir": dir, "stopping": true }))],
        summary,
    ))
}
