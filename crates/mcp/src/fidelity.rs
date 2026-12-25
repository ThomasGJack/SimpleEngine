//! Phase 192 : le tableau de fidélité par MCP.
//!
//! - `fidelity_check` lance les mesures dans leur propre fil et rend la main tout de suite ;
//! - `fidelity_board` rend le tableau : verdict par sujet, lignes rouges et leur cause probable ;
//! - `fidelity_accept` garde exprès un écart qui a grandi.
//!
//! La ressource [`Desk`] est partagée avec le panneau « Fidélité » de l'éditeur. Sans elle
//! (serveur sans rendu), les bancs de calcul tournent quand même.

use std::path::{Path, PathBuf};

use bevy_ecs::world::World;
use se_fidelity::{Checked, Defect, Desk, History, Mode, Options, Row, Status, history_file};
use serde_json::{Map, Value, json};

use crate::tools::object;
use crate::{Permission, ToolContent, ToolDef, ToolHints};

type Out = Result<(Vec<ToolContent>, String), String>;

/// Images jointes au plus à une réponse.
const PICTURES: usize = 6;

pub(crate) fn defs() -> Vec<ToolDef> {
    vec![
        ToolDef {
            name: "fidelity_check",
            description: "Le moteur est-il toujours fidèle à la réalité ? Compare le moteur à toutes ses références (lois de la physique, voiture, sons, liquides, lumière, images, vitesse) en arrière-plan et rend la main tout de suite ; lire le résultat avec fidelity_board. `mode` : short (d'office, pour tous les jours) ou full (avant une version : essais longs et toutes les qualités, plusieurs minutes). `subject` : un seul sujet. `qualities` : préréglages à mesurer (low, medium, high, ultra). `defect` : défaut simulé (friction, lamp, sound) pour vérifier que le tableau le voit ; rien n'est alors gardé.",
            schema: object(
                json!({
                    "mode": { "type": "string", "enum": ["short", "full"] },
                    "subject": { "type": "string" },
                    "qualities": { "type": "array", "items": { "type": "string", "enum": ["low", "medium", "high", "ultra"] } },
                    "defect": { "type": "string", "enum": ["friction", "lamp", "sound"] }
                }),
                &[],
            ),
            permission: Permission::Run,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "fidelity_board",
            description: "Dernier tableau de fidélité : un verdict par sujet (fidèle, proche, à revoir) en une phrase, puis chaque ligne rouge avec sa valeur attendue, sa source, sa mesure, son écart, son coût et les commits qui l'ont probablement causée. Pendant une mesure, dit où elle en est. `subject` : toutes les lignes d'un sujet, avec leurs courbes ; `images: true` y joint les images comparées.",
            schema: object(
                json!({
                    "subject": { "type": "string" },
                    "images": { "type": "boolean" }
                }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "fidelity_accept",
            description: "Accepte exprès l'écart d'aujourd'hui de la ligne `line` (identifiant donné par fidelity_board) : ses mesures passées sont oubliées, et une ligne rouge parce que son écart avait grandi redevient juste. Une ligne hors de sa tolérance reste rouge : c'est le moteur qu'il faut corriger. `reason` : pourquoi, à recopier dans docs/decisions.md. Demande `confirm: true`.",
            schema: object(
                json!({
                    "line": { "type": "string" },
                    "reason": { "type": "string" },
                    "confirm": { "type": "boolean" }
                }),
                &["line", "reason"],
            ),
            permission: Permission::Run,
            hints: ToolHints::DESTROY,
        },
    ]
}

/// Appelle un outil du tableau ; `None` si `tool` n'en est pas un.
pub(crate) fn call(
    world: &mut World,
    assets_root: &Path,
    tool: &str,
    args: &Map<String, Value>,
) -> Option<Out> {
    let project = assets_root.parent().unwrap_or(Path::new(".")).to_path_buf();
    Some(match tool {
        "fidelity_check" => start(world, project, args),
        "fidelity_board" => board(world, args),
        "fidelity_accept" => accept(world, &project, args),
        _ => return None,
    })
}

fn text_arg<'a>(args: &'a Map<String, Value>, name: &str) -> Result<Option<&'a str>, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_str()
            .map(Some)
            .ok_or_else(|| format!("« {name} » : texte attendu, reçu {v}")),
    }
}

fn options(args: &Map<String, Value>) -> Result<Options, String> {
    let mode = match text_arg(args, "mode")? {
        None | Some("short") => Mode::Short,
        Some("full") => Mode::Full,
        Some(other) => return Err(format!("mode « {other} » inconnu ; modes : short, full")),
    };
    let subject = text_arg(args, "subject")?.map(str::to_owned);
    let qualities = match args.get("qualities") {
        None | Some(Value::Null) => Vec::new(),
        Some(v) => serde_json::from_value::<Vec<se_ecs::RenderQuality>>(v.clone())
            .map_err(|_| {
                format!("« qualities » : liste de low, medium, high ou ultra attendue, reçu {v}")
            })?
            .into_iter()
            .filter_map(|q| Some(serde_json::to_value(q).ok()?.as_str()?.to_owned()))
            .collect(),
    };
    Ok(Options {
        mode,
        subject,
        qualities,
        defect: text_arg(args, "defect")?.map(Defect::parse).transpose()?,
        assets: None,
    })
}

fn start(world: &mut World, project: PathBuf, args: &Map<String, Value>) -> Out {
    let options = options(args)?;
    let mode = options.mode;
    let desk = world.get_resource_or_init::<Desk>().clone();
    desk.start(project, options)?;
    let summary = format!(
        "mesures lancées ({}) ; lire le résultat avec fidelity_board",
        match mode {
            Mode::Short => "mode court, quelques minutes au plus",
            Mode::Full => "mode complet, plusieurs minutes",
        }
    );
    Ok((vec![ToolContent::Text(summary.clone())], summary))
}

/// L'essentiel d'une ligne ; tout, pour une ligne rouge.
fn row(r: &Row, curves: bool) -> Value {
    let mut out = json!({
        "id": r.id,
        "title": r.title,
        "status": r.status.text(),
        "unit": r.unit,
        "expected": r.expected,
        "measured": r.measured,
        "tolerance_used": r.used,
        "cost": r.cost,
    });
    if let Some(range) = r.accept {
        out["accept"] = json!(range);
    }
    if let Some(note) = &r.note {
        out["note"] = json!(note);
    }
    if let Some(phase) = r.phase {
        out["phase"] = json!(phase);
    }
    if r.status.red() || curves {
        out["gap"] = json!(r.gap);
        out["gap_percent"] = json!(r.gap_percent);
        out["source"] = json!(r.source);
        out["change"] = json!(r.change);
    }
    if curves {
        out["curve"] = json!(r.curve);
    }
    if r.status.red() {
        out["probable_cause"] = json!(r.cause());
    }
    out
}

fn report(checked: &Checked, args: &Map<String, Value>) -> Out {
    let subject = text_arg(args, "subject")?;
    let images = args.get("images").and_then(Value::as_bool) == Some(true);
    let report = &checked.report;
    let mut content = Vec::new();
    let value = if let Some(id) = subject {
        let found = report.subjects.iter().find(|s| s.id == id).ok_or_else(|| {
            let known: Vec<&str> = report.subjects.iter().map(|s| s.id.as_str()).collect();
            format!(
                "sujet « {id} » absent de ce tableau ; sujets mesurés : {}",
                known.join(", ")
            )
        })?;
        if images {
            // Les lignes rouges d'abord.
            let mut rows: Vec<&Row> = found.rows.iter().collect();
            rows.sort_by_key(|r| !r.status.red());
            content.extend(
                rows.iter()
                    .flat_map(|r| &r.pictures)
                    .take(PICTURES)
                    .map(|p| ToolContent::Png(p.png.clone())),
            );
        }
        json!({
            "subject": found.id,
            "title": found.title,
            "verdict": found.verdict.text(),
            "sentence": found.sentence,
            "sheet": found.sheet,
            "lines": found.rows.iter().map(|r| row(r, true)).collect::<Vec<_>>(),
        })
    } else {
        json!({
            "summary": report.summary(),
            "mode": report.mode,
            "defect": report.defect,
            "seconds": report.seconds,
            "machine": checked.machine,
            "version": checked.version,
            "subjects": report.subjects.iter().map(|s| json!({
                "id": s.id,
                "title": s.title,
                "verdict": s.verdict.text(),
                "sentence": s.sentence,
                "lines": s.rows.len(),
                "measured": s.rows.iter().filter(|r| r.status.measured()).count(),
            })).collect::<Vec<_>>(),
            "red_lines": report.red().map(|r| row(r, false)).collect::<Vec<_>>(),
        })
    };
    content.insert(
        0,
        ToolContent::Text(serde_json::to_string_pretty(&value).unwrap_or_default()),
    );
    let mut summary = report.summary();
    if let Some(defect) = report.defect {
        summary.push_str(&format!(" (défaut simulé : {})", defect.name()));
    }
    Ok((content, summary))
}

fn board(world: &mut World, args: &Map<String, Value>) -> Out {
    let progress = world.get_resource_or_init::<Desk>().progress();
    if let Some((step, seconds)) = progress.running {
        let summary = format!("mesures en cours depuis {seconds:.0} s : {step}");
        let value = json!({ "running": true, "step": step, "seconds": seconds });
        return Ok((vec![ToolContent::Text(value.to_string())], summary));
    }
    if let Some(error) = progress.error {
        return Err(format!("dernières mesures en échec : {error}"));
    }
    let last = progress
        .last
        .ok_or("aucun tableau pour l'instant : le remplir avec fidelity_check")?;
    report(&last, args)
}

fn accept(world: &mut World, project: &Path, args: &Map<String, Value>) -> Out {
    let line = text_arg(args, "line")?.unwrap_or_default();
    let reason = text_arg(args, "reason")?.unwrap_or_default().trim();
    if reason.is_empty() {
        return Err("« reason » : dire pourquoi cet écart est voulu".to_owned());
    }
    let progress = world.get_resource_or_init::<Desk>().progress();
    if progress.running.is_some() {
        return Err("mesures en cours : attendre leur fin".to_owned());
    }
    let last = progress
        .last
        .ok_or("aucun tableau pour l'instant : le remplir avec fidelity_check")?;
    let row =
        last.report.rows().find(|r| r.id == line).ok_or_else(|| {
            format!("ligne « {line} » absente du dernier tableau (fidelity_board)")
        })?;
    if row.status != Status::Worse {
        return Err(format!(
            "ligne « {line} » : {} ; seul un écart en hausse peut être accepté",
            row.status.text()
        ));
    }
    if args.get("confirm").and_then(Value::as_bool) != Some(true) {
        return Err(format!(
            "confirmation requise : les mesures passées de « {line} » seront oubliées. Rappelez fidelity_accept avec \"confirm\": true"
        ));
    }
    let file = history_file(project);
    let mut history = History::load(&file, &last.machine).map_err(|e| e.to_string())?;
    history.accept(line);
    history.save(&file).map_err(|e| e.to_string())?;
    let summary = format!(
        "écart accepté pour « {line} » : la prochaine mesure devient sa référence. À noter dans docs/decisions.md : {reason}"
    );
    Ok((vec![ToolContent::Text(summary.clone())], summary))
}
