//! Outils de debug et de performance (phase 63) : profileur, temps GPU, rapports de crash,
//! golden images, régressions de perf. Tout est pilotable par l'IA.
//!
//! Fichiers du projet (dossier parent des assets) :
//! - `golden/<nom>.png` (référence) + `golden/<nom>.json` (paramètres de capture),
//!   `golden/<nom>.diff.png` (image de diff, écrite quand la comparaison échoue) ;
//! - `perf/<nom>.seperf` (référence de performance) ;
//! - `profiles/<nom>.json` (trace Chrome, ouvrable dans <https://ui.perfetto.dev>).
//!
//! Le profileur est la ressource [`se_debug::ProfilerHandle`] du monde : l'éditeur et le
//! client y notent leurs images ; ces outils la créent au besoin.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use se_command::Command;
use se_debug::{GoldenTolerance, PerfBaseline, PerfReport, ProfilerHandle, crash, golden};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, arg_str, confirmed, json_text, screenshot_request};
use crate::tools::{ToolDef, object};
use crate::{Permission, ScreenshotRequest, ToolContent, ToolHints};

fn name_prop(what: &str) -> Value {
    json!({ "type": "string", "description": format!("Nom {what} (lettres, chiffres, « - », « _ »)") })
}

/// Définitions des outils de debug.
#[must_use]
#[allow(clippy::too_many_lines)]
pub(crate) fn defs() -> Vec<ToolDef> {
    use Permission::{Read, Run};
    let capture_props = json!({
        "name": name_prop("de la référence"),
        "width": { "type": "integer", "minimum": 16, "maximum": 4096 },
        "height": { "type": "integer", "minimum": 16, "maximum": 4096 },
        "center": { "type": "array", "items": { "type": "number" }, "description": "[x, y] en mètres" },
        "view_height": { "type": "number" },
        "eye": { "type": "array", "items": { "type": "number" } },
        "look_at": { "type": "array", "items": { "type": "number" } },
        "confirm": { "type": "boolean" },
    });
    vec![
        ToolDef {
            name: "profile_start",
            description: "Lance le profileur CPU/GPU : chaque image de l'éditeur ou du jeu est enregistrée avec ses portées (logique, rendu, interface…) et son temps GPU. Vide l'enregistrement précédent. Laisser tourner (run) puis profile_stop.",
            schema: object(json!({}), &[]),
            permission: Run,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "profile_stop",
            description: "Arrête le profileur et renvoie les statistiques par portée (moyenne, 95e centile, max en ms ; « frame » = image entière, « gpu » = temps GPU).",
            schema: object(json!({}), &[]),
            permission: Run,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "get_profile",
            description: "Statistiques du profileur (en cours ou dernier enregistrement). `frames: n` ajoute le détail des n dernières images. Une image mesurée est un tour du jeu, qui peut en montrer plusieurs à l'écran : pour les FPS vus par le joueur, `performance_report`.",
            schema: object(
                json!({ "frames": { "type": "integer", "minimum": 0, "maximum": 600 } }),
                &[],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "export_profile",
            description: "Écrit l'enregistrement du profileur en trace Chrome JSON dans `profiles/<name>.json` (ouvrable dans https://ui.perfetto.dev ou chrome://tracing). `confirm: true` pour remplacer. Annulable.",
            schema: object(
                json!({ "name": name_prop("de la trace"), "confirm": { "type": "boolean" } }),
                &["name"],
            ),
            permission: Run,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "gpu_timings",
            description: "Temps GPU des dernières images (horodatages wgpu) : dernier, moyenne, max, et si l'adaptateur les gère.",
            schema: object(json!({}), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "list_crashes",
            description: "Liste les rapports de crash .secrash (application, date, message, emplacement), du plus récent au plus ancien.",
            schema: object(json!({}), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "read_crash",
            description: "Lit un rapport de crash : message, fichier:ligne, pile d'appels, derniers logs, scène ouverte, OS et version.",
            schema: object(
                json!({ "file": { "type": "string", "description": "Nom donné par list_crashes" } }),
                &["file"],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "golden_capture",
            description: "Capture la scène et l'enregistre comme image de référence `golden/<name>.png` (avec ses paramètres de capture et une copie de la scène, que `fidelity_check` redessine). Mêmes options que screenshot. `confirm: true` pour remplacer une référence. Annulable.",
            schema: object(capture_props, &["name"]),
            permission: Run,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "golden_check",
            description: "Recapture la scène avec les paramètres de la référence `golden/<name>.png` et compare pixel à pixel. Renvoie conforme / différent, le nombre de pixels, la zone touchée et, si différent, l'image de diff (pixels changés en rouge, aussi écrite dans golden/<name>.diff.png). Tolérances : `channel_tolerance` (0-255, défaut 8), `max_ratio` (part de pixels, défaut 0.0002).",
            schema: object(
                json!({
                    "name": name_prop("de la référence"),
                    "channel_tolerance": { "type": "integer", "minimum": 0, "maximum": 255 },
                    "max_ratio": { "type": "number", "minimum": 0, "maximum": 1 },
                }),
                &["name"],
            ),
            permission: Read,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "perf_baseline",
            description: "Enregistre une référence de performance `perf/<name>.seperf`. Avec `ticks: n`, mesure n ticks de logique (la simulation avance de n ticks, uniquement en pause) ; sinon reprend le dernier enregistrement du profileur. `confirm: true` pour remplacer. Annulable.",
            schema: object(
                json!({
                    "name": name_prop("de la référence"),
                    "ticks": { "type": "integer", "minimum": 1, "maximum": 10000 },
                    "confirm": { "type": "boolean" },
                }),
                &["name"],
            ),
            permission: Run,
            hints: ToolHints::DESTROY,
        },
        ToolDef {
            name: "perf_check",
            description: "Mesure à nouveau (mêmes règles que perf_baseline) et compare à `perf/<name>.seperf` : une métrique régresse si sa moyenne monte de plus de `threshold_pct` % (défaut 15) et d'au moins 0,05 ms. Renvoie le détail par métrique.",
            schema: object(
                json!({
                    "name": name_prop("de la référence"),
                    "ticks": { "type": "integer", "minimum": 1, "maximum": 10000 },
                    "threshold_pct": { "type": "number", "minimum": 0 },
                }),
                &["name"],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
    ]
}

fn project_root(assets_root: &Path) -> PathBuf {
    assets_root.parent().unwrap_or(Path::new(".")).to_path_buf()
}

/// Image clé gardée par `golden_capture`, avec de quoi la redessiner.
#[derive(Debug, Clone)]
pub struct GoldenShot {
    /// Nom de la référence.
    pub name: String,
    /// Image gardée.
    pub png: PathBuf,
    /// Copie de la scène au moment de la capture ; absente des images d'avant la phase 192.
    pub scene: PathBuf,
    /// Cadrage de la capture.
    pub request: ScreenshotRequest,
}

/// Images clés du projet `project`, par nom.
///
/// # Errors
/// Réglages d'une image illisibles.
pub fn golden_shots(project: &Path) -> Result<Vec<GoldenShot>, String> {
    let dir = project.join("golden");
    let mut out = Vec::new();
    for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let png = entry.path();
        let Some(name) = png
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_suffix(".png"))
            .filter(|n| !n.ends_with(".diff"))
        else {
            continue;
        };
        let file = dir.join(format!("{name}.json"));
        let params: Map<String, Value> = match std::fs::read_to_string(&file) {
            Ok(text) => {
                serde_json::from_str(&text).map_err(|e| format!("{} : {e}", file.display()))?
            }
            Err(_) => Map::new(),
        };
        out.push(GoldenShot {
            name: name.to_owned(),
            scene: dir.join(format!("{name}.sescene")),
            request: screenshot_request(&params)?,
            png,
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

fn checked_name(args: &Map<String, Value>) -> Result<&str, String> {
    let name = arg_str(args, "name")?;
    let ok = !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
    if ok {
        Ok(name)
    } else {
        Err(format!(
            "nom « {name} » refusé : lettres, chiffres, « - », « _ » seulement (64 au plus)"
        ))
    }
}

fn files_with_ext(dir: &Path, ext: &str) -> String {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .filter_map(|e| {
                    let path = e.path();
                    let stem = path.file_stem()?.to_string_lossy().into_owned();
                    (path.extension()? == ext && !stem.ends_with(".diff")).then_some(stem)
                })
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    if names.is_empty() {
        "aucune".to_owned()
    } else {
        names.join(", ")
    }
}

impl ToolContext<'_> {
    fn profiler(&mut self) -> ProfilerHandle {
        self.engine
            .world
            .get_resource_or_insert_with(ProfilerHandle::default)
            .clone()
    }

    fn debug_write_file(
        &mut self,
        client: &str,
        tool: &str,
        path: &Path,
        contents: Vec<u8>,
    ) -> Result<(), String> {
        self.execute(
            client,
            tool,
            Command::WriteFile {
                path: path.display().to_string(),
                contents: Some(contents),
            },
        )
        .map(|_| ())
    }

    fn profile_start(&mut self) -> Out {
        let profiler = self.profiler();
        profiler.start();
        let summary = "profileur lancé : les images sont enregistrées (600 au plus) ; \
                       laisser tourner puis profile_stop"
            .to_owned();
        Ok((vec![ToolContent::Text(summary.clone())], summary))
    }

    fn profile_stop(&mut self) -> Out {
        let profiler = self.profiler();
        profiler.stop();
        let value = profiler.lock().summary();
        let summary = format!(
            "profileur arrêté : {} image(s) enregistrée(s)",
            value["frames"]
        );
        Ok((
            vec![json_text(&value), ToolContent::Text(summary.clone())],
            summary,
        ))
    }

    fn get_profile(&mut self, args: &Map<String, Value>) -> Out {
        let profiler = self.profiler();
        let prof = profiler.lock();
        let mut value = prof.summary();
        let detail = args
            .get("frames")
            .and_then(Value::as_u64)
            .and_then(|n| usize::try_from(n).ok())
            .unwrap_or(0);
        if detail > 0 {
            let frames = prof.frames();
            let start = frames.len().saturating_sub(detail);
            value["last_frames"] = serde_json::to_value(&frames[start..]).unwrap_or_default();
        }
        let summary = if prof.frame_count() == 0 {
            "aucune image enregistrée : lancer profile_start puis run".to_owned()
        } else {
            format!("{} image(s) enregistrée(s)", prof.frame_count())
        };
        drop(prof);
        Ok((
            vec![json_text(&value), ToolContent::Text(summary.clone())],
            summary,
        ))
    }

    fn export_profile(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let name = checked_name(args)?;
        let profiler = self.profiler();
        let (trace, frames) = {
            let prof = profiler.lock();
            (prof.chrome_trace(), prof.frame_count())
        };
        if frames == 0 {
            return Err("aucune image enregistrée : lancer profile_start puis run".to_owned());
        }
        let rel = format!("profiles/{name}.json");
        let path = project_root(self.assets_root).join(&rel);
        if path.exists() && !confirmed(args) {
            return Err(format!(
                "confirmation requise : « {rel} » existe déjà. Rappelez export_profile avec \"confirm\": true"
            ));
        }
        let text = serde_json::to_string(&trace).map_err(|e| e.to_string())?;
        self.debug_write_file(client, "export_profile", &path, text.into_bytes())?;
        let summary = format!(
            "trace de {frames} image(s) écrite dans « {rel} » (ouvrir dans https://ui.perfetto.dev)"
        );
        Ok((vec![ToolContent::Text(summary.clone())], summary))
    }

    fn gpu_timings(&mut self) -> Out {
        let profiler = self.profiler();
        let prof = profiler.lock();
        let history = prof.gpu_history();
        let supported = prof.gpu_supported();
        drop(prof);
        let metric = se_debug::PerfMetric::from_samples(&history);
        let value = json!({
            "supported": supported,
            "samples": history.len(),
            "last_ms": history.last(),
            "stats": metric,
            "recent_ms": history.iter().rev().take(30).rev().collect::<Vec<_>>(),
        });
        let summary = match (supported, history.last()) {
            (_, Some(last)) => format!(
                "temps GPU : dernier {last:.3} ms, moyenne {:.3} ms sur {} image(s)",
                metric.as_ref().map_or(0.0, |m| m.mean_ms),
                history.len()
            ),
            (Some(false), None) => {
                "temps GPU indisponible : l'adaptateur ne gère pas les horodatages \
                 (TIMESTAMP_QUERY)"
                    .to_owned()
            }
            _ => "aucun temps GPU mesuré pour l'instant (pas encore d'image rendue)".to_owned(),
        };
        Ok((
            vec![json_text(&value), ToolContent::Text(summary.clone())],
            summary,
        ))
    }

    fn crash_dir(&self) -> PathBuf {
        crash::installed_dir().unwrap_or_else(|| crash::default_dir("simpleengine"))
    }

    fn list_crashes(&mut self) -> Out {
        let dir = self.crash_dir();
        let list = crash::list_crashes(&dir);
        let summary = format!(
            "{} rapport(s) de crash dans « {} »",
            list.len(),
            dir.display()
        );
        let value = json!({ "dir": dir.display().to_string(), "crashes": list });
        Ok((
            vec![json_text(&value), ToolContent::Text(summary.clone())],
            summary,
        ))
    }

    fn read_crash(&mut self, args: &Map<String, Value>) -> Out {
        let file = arg_str(args, "file")?;
        let report = crash::read_crash(&self.crash_dir(), file).map_err(|e| e.to_string())?;
        let summary = format!(
            "crash de « {} » : {} ({})",
            report.app,
            report.message,
            report.location.as_deref().unwrap_or("emplacement inconnu")
        );
        let value = serde_json::to_value(&report).unwrap_or_default();
        Ok((
            vec![json_text(&value), ToolContent::Text(summary.clone())],
            summary,
        ))
    }

    fn debug_capture(&mut self, args: &Map<String, Value>) -> Result<Vec<u8>, String> {
        let request = screenshot_request(args)?;
        let Some(capture) = self.screenshot.as_mut() else {
            return Err(
                "capture indisponible : ce moteur tourne sans rendu (pas de GPU)".to_owned(),
            );
        };
        capture(self.engine, &request)
    }

    fn golden_capture(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let name = checked_name(args)?;
        let dir = project_root(self.assets_root).join("golden");
        let png_path = dir.join(format!("{name}.png"));
        if png_path.exists() && !confirmed(args) {
            return Err(format!(
                "confirmation requise : la référence « golden/{name}.png » existe déjà. \
                 Rappelez golden_capture avec \"confirm\": true"
            ));
        }
        let png = self.debug_capture(args)?;
        let mut params: Map<String, Value> = args
            .iter()
            .filter(|(k, _)| {
                matches!(
                    k.as_str(),
                    "width" | "height" | "center" | "view_height" | "eye" | "look_at"
                )
            })
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        params.insert("version".into(), json!(1));
        let params_text = serde_json::to_string_pretty(&params).map_err(|e| e.to_string())?;
        // La scène gardée avec l'image : le tableau de fidélité la redessine telle quelle.
        let scene = se_core::scene_to_string(&mut self.engine.world, &self.engine.registry)
            .map_err(|e| e.to_string())?;
        let bytes = png.len();
        self.execute(
            client,
            "golden_capture",
            Command::Batch {
                label: format!("référence golden « {name} »"),
                commands: vec![
                    Command::WriteFile {
                        path: png_path.display().to_string(),
                        contents: Some(png.clone()),
                    },
                    Command::WriteFile {
                        path: dir.join(format!("{name}.json")).display().to_string(),
                        contents: Some(params_text.into_bytes()),
                    },
                    Command::WriteFile {
                        path: dir.join(format!("{name}.sescene")).display().to_string(),
                        contents: Some(scene.into_bytes()),
                    },
                ],
            },
        )?;
        let summary = format!("référence « golden/{name}.png » enregistrée ({bytes} octets)");
        Ok((
            vec![ToolContent::Png(png), ToolContent::Text(summary.clone())],
            summary,
        ))
    }

    fn golden_check(&mut self, args: &Map<String, Value>) -> Out {
        let name = checked_name(args)?;
        let dir = project_root(self.assets_root).join("golden");
        let png_path = dir.join(format!("{name}.png"));
        if !png_path.is_file() {
            return Err(format!(
                "référence « golden/{name}.png » introuvable ; références existantes : {}. \
                 La créer avec golden_capture",
                files_with_ext(&dir, "png")
            ));
        }
        let params: Map<String, Value> = std::fs::read_to_string(dir.join(format!("{name}.json")))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        let mut tolerance = GoldenTolerance::default();
        if let Some(c) = args.get("channel_tolerance").and_then(Value::as_u64) {
            tolerance.channel = u8::try_from(c)
                .map_err(|_| "« channel_tolerance » doit être entre 0 et 255".to_owned())?;
        }
        if let Some(r) = args.get("max_ratio").and_then(Value::as_f64) {
            if !(0.0..=1.0).contains(&r) {
                return Err("« max_ratio » doit être entre 0 et 1".to_owned());
            }
            tolerance.max_ratio = r;
        }
        let png = self.debug_capture(&params)?;
        let diff_path = dir.join(format!("{name}.diff.png"));
        let result = golden::check_file(&png_path, &png, tolerance, Some(&diff_path))
            .map_err(|e| e.to_string())?;
        let summary = format!("golden « {name} » : {}", result.summary());
        let mut value = serde_json::to_value(&result).unwrap_or_default();
        let mut content = Vec::new();
        if !result.passed {
            value["diff_file"] = json!(format!("golden/{name}.diff.png"));
            content.push(ToolContent::Png(
                result.diff_png().map_err(|e| e.to_string())?,
            ));
        }
        content.insert(0, json_text(&value));
        content.push(ToolContent::Text(summary.clone()));
        Ok((content, summary))
    }

    /// Mesures pour perf_baseline / perf_check : ticks chronométrés ou profileur.
    fn perf_samples(
        &mut self,
        args: &Map<String, Value>,
    ) -> Result<BTreeMap<String, Vec<f64>>, String> {
        if let Some(n) = args.get("ticks").and_then(Value::as_u64) {
            if !(1..=10_000).contains(&n) {
                return Err(format!("ticks = {n} hors limites (1 à 10000)"));
            }
            if !self.run.paused {
                return Err(
                    "mesure par ticks possible uniquement en pause : appelez d'abord pause"
                        .to_owned(),
                );
            }
            let mut ticks = Vec::new();
            for _ in 0..n {
                let start = Instant::now();
                self.engine.tick();
                ticks.push(start.elapsed().as_secs_f64() * 1000.0);
            }
            return Ok(BTreeMap::from([("tick".to_owned(), ticks)]));
        }
        let profiler = self.profiler();
        let samples = profiler.lock().samples();
        if samples.is_empty() {
            return Err(
                "aucune mesure : passer « ticks: n » (en pause) ou enregistrer avec \
                 profile_start / run / profile_stop"
                    .to_owned(),
            );
        }
        Ok(samples)
    }

    fn perf_baseline(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let name = checked_name(args)?.to_owned();
        let rel = format!("perf/{name}.{}", se_debug::PERF_EXTENSION);
        let path = project_root(self.assets_root).join(&rel);
        if path.exists() && !confirmed(args) {
            return Err(format!(
                "confirmation requise : « {rel} » existe déjà. Rappelez perf_baseline avec \"confirm\": true"
            ));
        }
        let samples = self.perf_samples(args)?;
        let baseline = PerfBaseline::from_samples(&name, &samples);
        let text = serde_json::to_string_pretty(&baseline).map_err(|e| e.to_string())? + "\n";
        self.debug_write_file(client, "perf_baseline", &path, text.into_bytes())?;
        let summary = format!(
            "référence « {rel} » enregistrée : {}",
            baseline
                .metrics
                .iter()
                .map(|(k, m)| format!("{k} {:.3} ms", m.mean_ms))
                .collect::<Vec<_>>()
                .join(", ")
        );
        let value = serde_json::to_value(&baseline).unwrap_or_default();
        Ok((
            vec![json_text(&value), ToolContent::Text(summary.clone())],
            summary,
        ))
    }

    fn perf_check(&mut self, args: &Map<String, Value>) -> Out {
        let name = checked_name(args)?.to_owned();
        let dir = project_root(self.assets_root).join("perf");
        let path = dir.join(format!("{name}.{}", se_debug::PERF_EXTENSION));
        if !path.is_file() {
            return Err(format!(
                "référence « perf/{name}.seperf » introuvable ; références existantes : {}. \
                 La créer avec perf_baseline",
                files_with_ext(&dir, se_debug::PERF_EXTENSION)
            ));
        }
        let baseline = PerfBaseline::load(&path).map_err(|e| e.to_string())?;
        let threshold = args
            .get("threshold_pct")
            .and_then(Value::as_f64)
            .unwrap_or(se_debug::perf::DEFAULT_THRESHOLD_PCT);
        let samples = self.perf_samples(args)?;
        let current = PerfBaseline::from_samples("mesure", &samples);
        let report = PerfReport::compare(&baseline, &current, threshold);
        let summary = report.summary();
        let value = serde_json::to_value(&report).unwrap_or_default();
        Ok((
            vec![json_text(&value), ToolContent::Text(summary.clone())],
            summary,
        ))
    }

    /// Outils de debug ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_debug(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "profile_start" => self.profile_start(),
            "profile_stop" => self.profile_stop(),
            "get_profile" => self.get_profile(args),
            "export_profile" => self.export_profile(client, args),
            "gpu_timings" => self.gpu_timings(),
            "list_crashes" => self.list_crashes(),
            "read_crash" => self.read_crash(args),
            "golden_capture" => self.golden_capture(client, args),
            "golden_check" => self.golden_check(args),
            "perf_baseline" => self.perf_baseline(client, args),
            "perf_check" => self.perf_check(args),
            _ => return None,
        })
    }
}
