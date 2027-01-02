//! Phase 228 : outils MCP de la boîte noire du moteur ([`se_debug::blackbox`]).
//!
//! Une IA relit ce qui s'est passé pendant qu'on jouait : images par seconde, processeur, mémoire,
//! carte graphique, et ce qui remplissait la mémoire au moment où le jeu a ralenti.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use se_debug::BlackBox;
use se_debug::blackbox::{
    self, Activity, MemoryContent, Metric, Moment, Recording, compare, diagnose, folder_of,
    memory_growth, round2, summary,
};
use se_debug::machine::{MachineReader, largest_programs};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, arg_str, json_text};
use crate::tools::object;
use crate::{Permission, ToolDef, ToolHints};

/// Noms des outils de ce module.
pub(crate) const TOOLS: &[&str] = &[
    "performance_report",
    "performance_timeline",
    "performance_memory",
    "performance_compare",
    "performance_recordings",
    "performance_record",
    "get_hardware",
];

/// Lignes d'une chronologie quand le pas n'est pas donné.
const USUAL_ROWS: f64 = 60.0;
/// Lignes au plus.
const MAX_ROWS: usize = 400;
/// Valeurs montrées sans `metrics`.
const USUAL: &[Metric] = &[
    Metric::Fps,
    Metric::WorstMs,
    Metric::CpuProgramPct,
    Metric::GpuMs,
    Metric::GpuPct,
    Metric::RamProgramMb,
    Metric::RamPct,
    Metric::VramMb,
];

const NOTHING: &str = "aucune mesure : la boîte noire tourne dans la fenêtre de l'éditeur et dans \
    un jeu lancé avec --mcp. Lancer la partie (run), jouer quelques secondes, puis rappeler";

fn recording_prop() -> Value {
    json!({
        "type": "string",
        "description": "Quoi lire : `live` (en cours), `last` (dernière partie) ou un nom donné par performance_recordings. Par défaut : la partie en cours, sinon la dernière, sinon l'éditeur."
    })
}

fn second(text: &str) -> Value {
    json!({ "type": "number", "minimum": 0, "description": text })
}

#[allow(clippy::too_many_lines)]
pub(crate) fn defs() -> Vec<ToolDef> {
    let from = || second("Début du passage, en secondes depuis le début (défaut : 0)");
    let to = || second("Fin du passage, en secondes depuis le début (défaut : la fin)");
    vec![
        ToolDef {
            name: "performance_report",
            description: "À appeler en premier quand le jeu rame : dit pourquoi, d'après ce que le moteur a enregistré tout seul pendant qu'on jouait ou qu'on testait. `findings` : constats du plus grave au moins grave, avec leurs nombres, leur moment (`when`, en secondes) et l'outil à appeler ensuite (RAM pleine au moment où les FPS tombent, carte graphique ou logique qui limite, à-coups et leur cause, mémoire qui monte sans redescendre, autre programme qui prend le processeur). `summary` : FPS moyen, médian, 1 % le plus lent, pire et meilleur moment, puis moyenne, minimum, maximum de chaque valeur. `slow_moments` : ce qui change quand le jeu ralentit. `moves_with_frame_time` : valeurs qui suivent la durée des images, de -1 à 1 ; un lien, pas une preuve. Donne aussi le matériel, les étapes et passes les plus longues, le contenu de la mémoire et les événements. Rien à lancer avant : l'enregistrement est permanent.",
            schema: object(
                json!({ "recording": recording_prop(), "from": from(), "to": to() }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "performance_timeline",
            description: "Valeurs du moteur et de la machine au fil du temps : FPS, ms, processeur, RAM, mémoire vidéo, carte graphique, objets, physique. `rows` donne une ligne par pas de temps, dans l'ordre de `columns`, avec les événements et les à-coups du passage. Avec `at`, détaille plutôt un instant : toutes ses valeurs, les étapes de logique et passes graphiques les plus longues, la place de la caméra, le contenu de la mémoire, et les secondes autour. Une valeur absente n'est pas mesurable sur cette machine. Un pas qui couvre plusieurs mesures montre le pire FPS et la pire image, et la moyenne des autres valeurs.",
            schema: object(
                json!({
                    "recording": recording_prop(),
                    "metrics": {
                        "type": "array",
                        "items": { "type": "string", "enum": Metric::ALL.iter().map(|m| m.name()).collect::<Vec<_>>() },
                        "description": "Valeurs voulues (défaut : fps, worst_ms, cpu_program_pct, gpu_ms, gpu_pct, ram_program_mb, ram_pct, vram_mb)"
                    },
                    "from": from(),
                    "to": to(),
                    "step": { "type": "number", "minimum": 0.5, "description": "Secondes par ligne (défaut : de quoi tenir en 60 lignes ; une mesure dure 0,5 s)" },
                    "at": second("Instant à détailler, en secondes depuis le début"),
                }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "performance_memory",
            description: "Ce qui remplit la RAM et la mémoire vidéo du jeu, du plus gros au plus petit, avec les plus gros éléments de chaque famille (modèles et textures par fichier, sons, objets du monde par composant, scripts, animations). `growth` : montées brusques de la mémoire et l'événement juste avant. « moteur et pilote graphique, à l'ouverture » : ce qu'occupait le moteur ouvert, hors contenu nommé. « non détaillé » : apparu depuis, sans que le moteur sache le nommer. En mémoire vidéo, « réservé d'avance, libre » est demandé au pilote et pas encore rempli. `shaders_compiled` : programmes graphiques compilés pendant cet enregistrement, que le pilote garde en RAM sans dire combien. `programs: true` ajoute les autres programmes ouverts sur l'ordinateur, utile si la RAM est pleine sans que le moteur en soit la cause.",
            schema: object(
                json!({
                    "recording": recording_prop(),
                    "at": second("Instant voulu, en secondes depuis le début (défaut : le dernier relevé ; il y en a un toutes les 5 s)"),
                    "programs": { "type": "boolean", "description": "true : lister aussi les 10 programmes de l'ordinateur qui prennent le plus de RAM en ce moment (défaut false)" }
                }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "performance_compare",
            description: "Compare deux parties enregistrées, pour savoir si un changement a accéléré ou ralenti le jeu : chaque valeur qui a bougé d'au moins 5 %, avant et après. Jouer la même chose dans les deux parties. Pour une mesure sans joueur, perf_baseline puis perf_check.",
            schema: object(
                json!({
                    "before": { "type": "string", "description": "Nom donné par performance_recordings (défaut : la partie juste avant `after`)" },
                    "after": { "type": "string", "description": "Nom, `live` ou `last` (défaut : la dernière partie)" },
                }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "performance_recordings",
            description: "Liste les parties enregistrées du projet, de la plus récente à la plus ancienne : nom, scène, début, machine. Les 20 dernières sont gardées dans `.simpleengine/boite-noire/`, en fichiers .seblackbox (une ligne JSON par mesure).",
            schema: object(json!({}), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "performance_record",
            description: "Pose un repère dans l'enregistrement des performances, ou l'éteint et le rallume. Il est déjà allumé : rien à faire pour mesurer. `mark` note un texte à l'instant présent (« avant d'ajouter la foule ») ; il apparaît dans les événements du rapport.",
            schema: object(
                json!({
                    "mark": { "type": "string", "maxLength": 200, "description": "Texte du repère, 200 caractères au plus" },
                    "on": { "type": "boolean", "description": "true : enregistrer, false : arrêter jusqu'au prochain lancement du moteur (défaut : ne rien changer)" }
                }),
                &[],
            ),
            permission: Permission::Run,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "get_hardware",
            description: "Matériel de l'ordinateur qui fait tourner le moteur : système, processeur et ses cœurs, RAM (Mo), carte graphique et sa mémoire (Mo), avec leur occupation du moment.",
            schema: object(json!({}), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
    ]
}

fn number(args: &Map<String, Value>, name: &str) -> Option<f64> {
    args.get(name).and_then(Value::as_f64)
}

fn activity(activity: Activity) -> &'static str {
    match activity {
        Activity::Editing => "édition",
        Activity::Playing => "partie dans l'éditeur",
        Activity::Game => "jeu lancé seul",
    }
}

fn about(which: &str, rec: &Recording) -> Value {
    json!({
        "recording": which,
        "activity": activity(rec.header.activity),
        "scene": rec.header.scene,
        "started_unix": rec.header.started_unix,
        "seconds": round2(rec.seconds()),
        "engine": rec.header.engine,
        "debug_build": rec.header.debug_build,
    })
}

/// Étapes ou passes les plus longues sur tout l'enregistrement : nom, ms en moyenne.
fn longest(rec: &Recording, list: impl Fn(&Moment) -> &[(String, f64)]) -> Value {
    let mut sums = std::collections::BTreeMap::<&str, (f64, u32)>::new();
    for (name, ms) in rec.moments.iter().flat_map(list) {
        let sum = sums.entry(name).or_default();
        sum.0 += ms;
        sum.1 += 1;
    }
    let mut all: Vec<(&str, f64)> = (sums.into_iter())
        .map(|(name, (sum, count))| (name, round2(sum / f64::from(count))))
        .collect();
    all.sort_by(|a, b| b.1.total_cmp(&a.1));
    all.truncate(8);
    json!(
        all.iter()
            .map(|(name, ms)| json!({ "name": name, "ms": ms }))
            .collect::<Vec<_>>()
    )
}

/// Moment le plus proche de `t`.
fn nearest(rec: &Recording, t: f64) -> Option<&Moment> {
    (rec.moments.iter()).min_by(|a, b| (a.t - t).abs().total_cmp(&(b.t - t).abs()))
}

fn memory_at(rec: &Recording, t: Option<f64>) -> Option<&MemoryContent> {
    match t {
        None => rec.memory.last(),
        Some(t) => (rec.memory.iter()).min_by(|a, b| (a.t - t).abs().total_cmp(&(b.t - t).abs())),
    }
}

/// Une ligne de chronologie : le pire pour les images, la moyenne pour le reste.
fn row(moments: &[&Moment], metric: Metric) -> Value {
    let values = moments.iter().filter_map(|m| m.values.get(metric));
    let value = match metric {
        Metric::Fps => values.reduce(f64::min),
        Metric::WorstMs => values.reduce(f64::max),
        _ => {
            let (sum, count) = values.fold((0.0, 0u32), |(s, n), v| (s + v, n + 1));
            (count > 0).then(|| round2(sum / f64::from(count)))
        }
    };
    json!(value)
}

impl ToolContext<'_> {
    fn recorder(&self) -> Option<&BlackBox> {
        self.engine.world.get_resource::<BlackBox>()
    }

    fn recordings_folder(&self) -> PathBuf {
        self.recorder()
            .and_then(BlackBox::folder)
            .unwrap_or_else(|| folder_of(self.assets_root))
    }

    /// Enregistrement demandé, et ce qu'il est.
    fn recording(&self, wanted: Option<&str>) -> Result<(String, Recording), String> {
        let named = |name: &str, rec: Recording| (name.to_owned(), rec);
        let live = || self.recorder().and_then(BlackBox::live);
        let last = || {
            (self.recorder().and_then(BlackBox::last_game))
                .map(Arc::unwrap_or_clone)
                .or_else(|| {
                    let folder = self.recordings_folder();
                    // Le plus récent est peut-être la partie en cours.
                    let playing = live().is_some_and(|r| r.header.activity != Activity::Editing);
                    let name = blackbox::list(&folder)
                        .into_iter()
                        .nth(usize::from(playing))?;
                    blackbox::load(&folder, &name).ok()
                })
                .filter(|r| !r.moments.is_empty())
        };
        let found = match wanted {
            Some("live") => live().map(|r| named("live", r)),
            Some("last") => last().map(|r| named("last", r)),
            Some(name) => {
                let rec =
                    blackbox::load(&self.recordings_folder(), name).map_err(|e| e.to_string())?;
                Some(named(name, rec))
            }
            None => live()
                .filter(|r| r.header.activity != Activity::Editing && !r.moments.is_empty())
                .map(|r| named("live", r))
                .or_else(|| last().map(|r| named("last", r)))
                .or_else(|| live().map(|r| named("live", r))),
        };
        let (name, rec) = found.ok_or(NOTHING)?;
        if rec.moments.is_empty() {
            return Err(NOTHING.to_owned());
        }
        Ok((name, rec))
    }

    /// Le passage demandé par `from` et `to`.
    fn passage(args: &Map<String, Value>, rec: &Recording) -> Result<Recording, String> {
        let end = rec.seconds();
        let from = number(args, "from").unwrap_or(0.0);
        let to = number(args, "to").unwrap_or(end);
        let part = rec.between(from, to);
        if part.moments.is_empty() {
            return Err(format!(
                "aucune mesure entre {from} et {to} s ; l'enregistrement va de 0 à {end} s"
            ));
        }
        Ok(part)
    }

    fn performance_report(&self, args: &Map<String, Value>) -> Out {
        let (which, rec) = self.recording(args.get("recording").and_then(Value::as_str))?;
        let part = Self::passage(args, &rec)?;
        let diagnosis = diagnose(&part);
        let mut numbers = summary(&part);
        let mut hitches = part.hitches.clone();
        hitches.sort_by(|a, b| b.ms.total_cmp(&a.ms));
        let worst: Vec<_> = hitches.iter().take(5).collect();
        let events: Vec<_> = part.events.iter().rev().take(30).rev().collect();
        let sentence = diagnosis.findings.first().map_or_else(
            || {
                format!(
                    "{} images/s en moyenne, rien d'anormal",
                    numbers["fps"]["mean"]
                )
            },
            |f| f.text.clone(),
        );
        let value = json!({
            "about": about(&which, &rec),
            "findings": diagnosis.findings,
            "summary": numbers.take(),
            "slow_moments": diagnosis.slow_moments,
            "moves_with_frame_time": diagnosis.moves_with_frame_time,
            "longest_logic": longest(&part, |m| &m.systems),
            "longest_gpu_passes": longest(&part, |m| &m.passes),
            "memory": part.memory.last(),
            "worst_hitches": worst,
            "events": events,
            "hardware": rec.header.hardware,
        });
        Ok((vec![json_text(&value)], sentence))
    }

    fn performance_timeline(&self, args: &Map<String, Value>) -> Out {
        let (which, rec) = self.recording(args.get("recording").and_then(Value::as_str))?;
        let metrics: Vec<Metric> = match args.get("metrics").and_then(Value::as_array) {
            None => USUAL.to_vec(),
            Some(names) => names
                .iter()
                .map(|n| {
                    let name = n.as_str().unwrap_or_default();
                    Metric::parse(name).ok_or_else(|| {
                        format!(
                            "valeur « {name} » inconnue ; existantes : {}",
                            Metric::names()
                        )
                    })
                })
                .collect::<Result<_, String>>()?,
        };
        let at = number(args, "at");
        let part = match at {
            Some(t) if number(args, "from").is_none() && number(args, "to").is_none() => {
                rec.between(t - 5.0, t + 5.0)
            }
            _ => Self::passage(args, &rec)?,
        };
        let start = part.moments.first().map_or(0.0, |m| m.t - m.seconds);
        let length = part.seconds() - start;
        let asked = number(args, "step").unwrap_or_else(|| (length / USUAL_ROWS).max(0.5));
        #[allow(clippy::cast_precision_loss)]
        let step = asked.max(length / MAX_ROWS as f64);
        let mut rows: Vec<Value> = Vec::new();
        let mut group: Vec<&Moment> = Vec::new();
        let mut until = start + step;
        let mut close = |group: &mut Vec<&Moment>| {
            if let Some(last) = group.last() {
                let mut line = vec![json!(last.t)];
                line.extend(metrics.iter().map(|m| row(group, *m)));
                rows.push(Value::Array(line));
                group.clear();
            }
        };
        for m in &part.moments {
            // Une mesure dure un peu plus d'une demi-seconde.
            if m.t > until + 0.1 && !group.is_empty() {
                close(&mut group);
                until = until.max(m.t - m.seconds) + step;
            }
            group.push(m);
        }
        close(&mut group);
        let mut columns = vec!["t"];
        columns.extend(metrics.iter().map(|m| m.name()));
        let legend: Map<String, Value> = (metrics.iter())
            .map(|m| {
                let unit = m.unit();
                let unit = if unit.is_empty() {
                    String::new()
                } else {
                    format!(" ({unit})")
                };
                (m.name().to_owned(), json!(format!("{}{unit}", m.help())))
            })
            .collect();
        let count = rows.len();
        let mut value = json!({
            "about": about(&which, &rec),
            "columns": columns,
            "legend": legend,
            "rows": rows,
            "events": part.events,
            "hitches": part.hitches,
        });
        let mut sentence = format!("{count} lignes, {} s", round2(length));
        if let Some(t) = at {
            let moment = nearest(&rec, t).ok_or(NOTHING)?;
            value["moment"] = json!(moment);
            value["memory"] = json!(memory_at(&rec, at));
            sentence = format!(
                "à {} s : {} images/s",
                moment.t,
                moment.values.get(Metric::Fps).unwrap_or(0.0)
            );
        }
        Ok((vec![json_text(&value)], sentence))
    }

    fn performance_memory(&self, args: &Map<String, Value>) -> Out {
        let (which, rec) = self.recording(args.get("recording").and_then(Value::as_str))?;
        let content = memory_at(&rec, number(args, "at")).ok_or(NOTHING)?;
        let moment = nearest(&rec, content.t).ok_or(NOTHING)?;
        let get = |m| moment.values.get(m);
        let growth: Vec<Value> = (memory_growth(&rec).into_iter().take(5))
            .map(|(when, mb, after)| json!({ "when": when, "mb": mb, "just_after": after }))
            .collect();
        let shaders: f64 = (rec.moments.iter().take_while(|m| m.t <= content.t))
            .filter_map(|m| m.values.get(Metric::Pipelines))
            .sum();
        let hardware = &rec.header.hardware;
        let mut value = json!({
            "about": about(&which, &rec),
            "at": content.t,
            "unit": "Mo",
            "ram": {
                "engine": get(Metric::RamProgramMb),
                "all_programs": get(Metric::RamUsedMb),
                "installed": hardware.ram_mb,
                "full_pct": get(Metric::RamPct),
                "swap": get(Metric::SwapMb),
                "filled_by": content.ram,
                "shaders_compiled": shaders,
            },
            "video": {
                "used": get(Metric::VramMb),
                "installed": hardware.vram_mb,
                "full_pct": get(Metric::VramPct),
                "filled_by": content.video,
                "largest_models": content.video_models,
            },
            "growth": growth,
        });
        if args.get("programs").and_then(Value::as_bool) == Some(true) {
            value["programs"] = json!(largest_programs(10));
        }
        let top = content.ram.iter().find(|h| {
            ![
                blackbox::UNKNOWN_HOLDER,
                blackbox::BASE_HOLDER,
                blackbox::SHARED_HOLDER,
            ]
            .contains(&h.name.as_str())
        });
        let sentence = format!(
            "moteur : {} Mo de RAM{}",
            get(Metric::RamProgramMb).unwrap_or(0.0),
            top.map_or_else(String::new, |h| format!(
                ", surtout {} ({} Mo)",
                h.name, h.mb
            ))
        );
        Ok((vec![json_text(&value)], sentence))
    }

    fn performance_compare(&self, args: &Map<String, Value>) -> Out {
        let text = |name| args.get(name).and_then(Value::as_str);
        let names = blackbox::list(&self.recordings_folder());
        let (after_name, after) = self.recording(text("after").or(Some("last")))?;
        let started = after.header.started_unix;
        let (before_name, before) = match text("before") {
            Some(name) => self.recording(Some(name))?,
            None => (names.iter())
                .filter_map(|n| Some((n, blackbox::load(&self.recordings_folder(), n).ok()?)))
                .find(|(_, r)| r.header.started_unix < started && !r.moments.is_empty())
                .map(|(n, r)| (n.clone(), r))
                .ok_or("une seule partie enregistrée : en jouer une autre pour comparer")?,
        };
        let changes = compare(&before, &after);
        let mut notes = Vec::new();
        if before.header.scene != after.header.scene {
            notes.push("les deux parties n'ont pas la même scène de départ");
        }
        if before.header.hardware.gpu != after.header.hardware.gpu
            || before.header.hardware.cpu != after.header.hardware.cpu
        {
            notes.push("les deux parties ne viennent pas du même ordinateur");
        }
        let (b, a) = (summary(&before), summary(&after));
        let sentence = format!(
            "{} images/s avant, {} après",
            b["fps"]["mean"], a["fps"]["mean"]
        );
        let value = json!({
            "before": { "about": about(&before_name, &before), "fps": b["fps"], "frame_ms": b["frame_ms"] },
            "after": { "about": about(&after_name, &after), "fps": a["fps"], "frame_ms": a["frame_ms"] },
            "changes": changes,
            "notes": notes,
        });
        Ok((vec![json_text(&value)], sentence))
    }

    fn performance_recordings(&self) -> Out {
        let folder = self.recordings_folder();
        let list: Vec<Value> = (blackbox::list(&folder).into_iter())
            .map(|name| match blackbox::header(&folder, &name) {
                Ok(h) => json!({
                    "name": name,
                    "activity": activity(h.activity),
                    "scene": h.scene,
                    "started_unix": h.started_unix,
                    "gpu": h.hardware.gpu,
                    "debug_build": h.debug_build,
                }),
                Err(e) => json!({ "name": name, "error": e.to_string() }),
            })
            .collect();
        let live = self.recorder().and_then(BlackBox::live);
        let value = json!({
            "on": self.recorder().is_some_and(BlackBox::is_on),
            "live": live.map(|r| about("live", &r)),
            "folder": folder.display().to_string(),
            "recordings": list,
        });
        let sentence = format!("{} parties enregistrées", list.len());
        Ok((vec![json_text(&value)], sentence))
    }

    fn performance_record(&self, args: &Map<String, Value>) -> Out {
        let recorder = self.recorder().ok_or(NOTHING)?;
        let on = args.get("on").and_then(Value::as_bool);
        let mark = args
            .get("mark")
            .map(|_| arg_str(args, "mark"))
            .transpose()?;
        if on.is_none() && mark.is_none() {
            return Err("rien à faire : donner `mark` (texte) ou `on` (true ou false)".to_owned());
        }
        match on {
            Some(true) if !recorder.is_on() => recorder.start(recorder.folder()),
            Some(false) => recorder.stop(),
            _ => {}
        }
        if let Some(mark) = mark {
            if recorder.activity().is_none() {
                return Err(
                    "repère non posé : aucun enregistrement en cours ; `on: true` le rallume, il \
                     reprend à l'image suivante"
                        .to_owned(),
                );
            }
            recorder.event(format!("repère : {mark}"));
        }
        let on = recorder.is_on();
        let sentence = if on {
            "boîte noire allumée"
        } else {
            "boîte noire éteinte"
        };
        Ok((
            vec![json_text(&json!({ "on": on, "mark": mark }))],
            sentence.to_owned(),
        ))
    }

    fn get_hardware(&self) -> Out {
        let live = self.recorder().and_then(BlackBox::live);
        let now = live.as_ref().and_then(|r| r.moments.last());
        let known = live.as_ref().map(|r| r.header.hardware.clone());
        let hardware = match known.filter(|h| h.ram_mb > 0.0) {
            Some(known) => known,
            // Serveur ou éditeur sans fenêtre : la machine est lue sur le moment.
            None => MachineReader::new()
                .map(|reader| reader.hardware())
                .ok_or("matériel illisible sur ce système")?,
        };
        let used: Map<String, Value> = [
            Metric::CpuTotalPct,
            Metric::CpuProgramPct,
            Metric::RamUsedMb,
            Metric::RamProgramMb,
            Metric::GpuPct,
            Metric::VramMb,
        ]
        .into_iter()
        .filter_map(|m| Some((m.name().to_owned(), json!(now?.values.get(m)?))))
        .collect();
        let sentence = format!(
            "{}, {} fils, {} Mo de RAM, {}",
            hardware.cpu, hardware.threads, hardware.ram_mb, hardware.gpu
        );
        Ok((
            vec![json_text(&json!({ "hardware": hardware, "now": used }))],
            sentence,
        ))
    }

    /// Outils de ce module ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_blackbox(&mut self, tool: &str, args: &Map<String, Value>) -> Option<Out> {
        Some(match tool {
            "performance_report" => self.performance_report(args),
            "performance_timeline" => self.performance_timeline(args),
            "performance_memory" => self.performance_memory(args),
            "performance_compare" => self.performance_compare(args),
            "performance_recordings" => self.performance_recordings(),
            "performance_record" => self.performance_record(args),
            "get_hardware" => self.get_hardware(),
            _ => return None,
        })
    }
}

/// Note dans la boîte noire l'outil qui vient de changer quelque chose : il explique souvent la
/// mesure qui suit.
pub(crate) fn note_tool(world: &se_ecs::world::World, tool: &str, summary: &str) {
    let Some(recorder) = world.get_resource::<BlackBox>() else {
        return;
    };
    static READS: OnceLock<HashSet<&'static str>> = OnceLock::new();
    let reads = READS.get_or_init(|| {
        let all = crate::tool_defs().into_iter();
        all.filter(|d| d.hints.read_only).map(|d| d.name).collect()
    });
    if !reads.contains(tool) && !TOOLS.contains(&tool) {
        let short: String = summary.chars().take(120).collect();
        recorder.event(format!("IA, {tool} : {short}"));
    }
}
