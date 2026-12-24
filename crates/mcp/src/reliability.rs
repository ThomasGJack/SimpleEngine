//! Outils MCP de la phase 111 (cœur increvable) : systèmes et paniques (`system_list`,
//! `system_enable`, `test_panic`), conversion des anciens fichiers (`upgrade_files`) et parties
//! rejouables (`session_record`, `session_stop`, `session_replay`). Phase 112 : `tick_threads`
//! (tick sur plusieurs cœurs, et preuve que le résultat n'en dépend pas).

use bevy_ecs::world::World;
use se_command::Command;
use se_core::{
    DEFAULT_SESSION_TICKS, FileKind, ParallelSystems, ReplayOptions, SESSION_EXTENSION, Session,
    SessionReport, SystemFault, TickPlan, upgrade_text,
};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, arg_str, confirmed, json_text, safe_path};
use crate::tools::{ToolDef, object};
use crate::{Permission, ToolContent, ToolContext, ToolHints};

/// Graine des tirages au sort d'une partie enregistrée.
const DEFAULT_SEED: u64 = 111;

/// Définitions des outils de fiabilité.
#[must_use]
pub(crate) fn defs() -> Vec<ToolDef> {
    use Permission::{Read, Run, Scenes};
    vec![
        ToolDef {
            name: "system_list",
            description: "Liste les systèmes de la logique dans l'ordre d'exécution, avec leur état, et les dernières paniques attrapées (système, tick, message). Un système qui panique est désactivé et le reste du jeu continue : appeler cet outil quand quelque chose ne bouge plus. Lecture seule.",
            schema: object(json!({}), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "system_enable",
            description: "Relance (`enabled: true`, défaut) ou arrête (`enabled: false`) un système de la logique par son nom (voir system_list). À utiliser après avoir corrigé la cause d'une panique.",
            schema: object(
                json!({ "name": { "type": "string" }, "enabled": { "type": "boolean" } }),
                &["name"],
            ),
            permission: Run,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "tick_threads",
            description: "Répartition du tick sur les cœurs du processeur : fils utilisés, systèmes qui peuvent tourner en même temps (`waves`, une ligne par vague) et durée du tick. Sans argument : lecture. `threads` : 0 = tous les cœurs (défaut), 1 = un seul. `systems` : « auto » (défaut), « always » ou « never » lance ensemble les systèmes sans conflit. Le résultat du jeu ne dépend jamais de ces réglages ; `check_ticks` le prouve : joue autant de ticks avec tous les cœurs, les rejoue sur un seul fil et compare l'état à chaque tick, puis remet le monde comme avant.",
            schema: object(
                json!({
                    "threads": { "type": "integer", "minimum": 0, "maximum": 256 },
                    "systems": { "type": "string", "enum": ["auto", "always", "never"] },
                    "check_ticks": { "type": "integer", "minimum": 1, "maximum": MAX_CHECK_TICKS }
                }),
                &[],
            ),
            permission: Run,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "test_panic",
            description: "Vérifie que le jeu survit à une panique : ajoute un système d'essai qui panique au prochain tick, exécute 2 ticks, puis rend le rapport (le système « provoked_panic » doit être désactivé et les ticks doivent continuer). Ne touche pas aux entités.",
            schema: object(json!({}), &[]),
            permission: Run,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "upgrade_files",
            description: "Convertit les anciens fichiers du projet (.sescene, .seprefab) vers la version courante, en un seul lot annulable. `dry_run: true` : liste seulement. `path` : un seul fichier. Un ancien fichier s'ouvre aussi sans cet outil ; il est converti à l'enregistrement. Pour tout un projet avec ses scripts et une sauvegarde : upgrade_project.",
            schema: object(
                json!({ "path": { "type": "string" }, "dry_run": { "type": "boolean" } }),
                &[],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "session_record",
            description: "Enregistre une partie rejouable à l'identique (.sesession) : état de départ, entrées et modifications de chaque tick, empreinte de l'état. Avec `ticks` : avance la simulation d'autant et écrit le fichier. Sans `ticks` : enregistre en continu jusqu'à session_stop (limite `max_ticks`, 12000 par défaut = 10 minutes). Pour l'image du jeu, voir replay_record.",
            schema: object(
                json!({
                    "path": { "type": "string", "description": "Fichier .sesession, relatif aux assets (obligatoire avec `ticks`)" },
                    "ticks": { "type": "integer", "minimum": 1, "maximum": 12000 },
                    "max_ticks": { "type": "integer", "minimum": 1 },
                    "seed": { "type": "integer", "minimum": 0 },
                    "confirm": { "type": "boolean" }
                }),
                &[],
            ),
            permission: Run,
            hints: ToolHints::DESTROY,
        },
        ToolDef {
            name: "session_stop",
            description: "Termine l'enregistrement lancé par session_record et écrit le fichier .sesession (annulable).",
            schema: object(
                json!({ "path": { "type": "string" }, "confirm": { "type": "boolean" } }),
                &["path"],
            ),
            permission: Run,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "session_replay",
            description: "Rejoue une partie .sesession et compare l'empreinte de l'état à chaque tick : `identical`, sinon le premier tick différent et les composants en cause, plus les paniques rencontrées. Le monde d'avant est remis, sauf avec `keep: true` : le monde reste au dernier tick rejoué (`ticks`) pour l'examiner juste avant un bug.",
            schema: object(
                json!({
                    "path": { "type": "string" },
                    "ticks": { "type": "integer", "minimum": 1 },
                    "keep": { "type": "boolean" }
                }),
                &["path"],
            ),
            permission: Run,
            hints: ToolHints::OVERWRITE,
        },
    ]
}

/// Ticks au plus dans la comparaison de `tick_threads`.
const MAX_CHECK_TICKS: u64 = 600;

/// Système d'essai de l'outil `test_panic`.
fn provoked_panic(_world: &mut World) {
    std::panic::panic_any("panique provoquée par l'outil test_panic".to_owned());
}

fn fault_json(fault: &SystemFault) -> Value {
    json!({
        "seq": fault.seq,
        "system": fault.system,
        "tick": fault.tick,
        "message": fault.message,
        "disabled": fault.disabled,
    })
}

impl ToolContext<'_> {
    pub(crate) fn call_reliability(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "system_list" => Ok(self.system_list()),
            "system_enable" => self.system_enable(args),
            "tick_threads" => self.tick_threads(args),
            "test_panic" => self.test_panic(),
            "upgrade_files" => self.upgrade_files(client, args),
            "session_record" => self.session_record(client, args),
            "session_stop" => self.session_stop(client, args),
            "session_replay" => self.session_replay(args),
            _ => return None,
        })
    }

    /// Paniques attrapées, pour `get_logs` et `system_list`.
    pub(crate) fn faults_json(&self, limit: usize) -> Vec<Value> {
        let faults = self.engine.faults();
        let mut out: Vec<Value> = faults.iter().rev().take(limit).map(fault_json).collect();
        out.reverse();
        out
    }

    fn system_list(&mut self) -> (Vec<ToolContent>, String) {
        let systems = self.engine.systems();
        let off: Vec<&str> = systems
            .iter()
            .filter(|s| !s.enabled)
            .map(|s| s.name.as_str())
            .collect();
        let summary = if off.is_empty() {
            format!("{} systèmes, tous actifs", systems.len())
        } else {
            format!(
                "{} systèmes, {} désactivé(s) : {} (system_enable pour relancer)",
                systems.len(),
                off.len(),
                off.join(", ")
            )
        };
        let value = json!({
            "summary": summary,
            "systems": systems,
            "faults": self.faults_json(20),
        });
        (vec![json_text(&value)], summary)
    }

    fn system_enable(&mut self, args: &Map<String, Value>) -> Out {
        let name = arg_str(args, "name")?;
        let enabled = args.get("enabled").and_then(Value::as_bool).unwrap_or(true);
        let changed = self
            .engine
            .enable_system(name, enabled)
            .map_err(|e| e.to_string())?;
        let summary = match (enabled, changed) {
            (true, true) => format!("système « {name} » relancé au prochain tick"),
            (false, true) => format!("système « {name} » arrêté"),
            (true, false) => format!("système « {name} » déjà actif"),
            (false, false) => format!("système « {name} » déjà arrêté"),
        };
        Ok((vec![ToolContent::Text(summary.clone())], summary))
    }

    fn tick_threads(&mut self, args: &Map<String, Value>) -> Out {
        let mode = args
            .get("systems")
            .map(|v| {
                serde_json::from_value::<ParallelSystems>(v.clone()).map_err(|_| {
                    format!("systems : {v} inconnu ; valeurs : \"auto\", \"always\", \"never\"")
                })
            })
            .transpose()?;
        let threads = args
            .get("threads")
            .map(|v| {
                v.as_u64()
                    .and_then(|n| usize::try_from(n).ok())
                    .filter(|n| *n <= 256)
                    .ok_or_else(|| format!("threads : {v} refusé ; entier de 0 (tous) à 256"))
            })
            .transpose()?;
        if let Some(mode) = mode {
            self.engine.set_parallel_systems(mode);
        }
        if let Some(threads) = threads {
            se_core::set_worker_threads(threads);
        }
        let check = match args.get("check_ticks").and_then(Value::as_u64) {
            Some(n) => Some(self.check_threads(n.clamp(1, MAX_CHECK_TICKS))?),
            None => None,
        };
        // Le plan existe dès que l'ordre est construit, même avant le premier tick.
        let systems = self.engine.systems().len();
        let plan = self
            .engine
            .world
            .get_resource::<TickPlan>()
            .cloned()
            .unwrap_or_default();
        let tick = self.engine.tick_profile().report().total;
        let together = plan.waves.iter().filter(|w| w.len() > 1).count();
        let mut summary = format!(
            "{} fil(s), {systems} systèmes, {together} groupe(s) sans conflit, tick {:.2} ms en moyenne",
            se_core::worker_threads(),
            tick.mean_ms
        );
        if let Some(report) = &check {
            summary += &match &report.divergence {
                None => format!(
                    " ; {} tick(s) comparés : état identique avec 1 ou {} fil(s)",
                    report.ticks,
                    se_core::worker_threads()
                ),
                Some(d) => format!(
                    " ; ÉTAT DIFFÉRENT au tick {} : {}",
                    d.tick,
                    d.components.join(", ")
                ),
            };
        }
        let value = json!({
            "summary": summary,
            "threads": se_core::worker_threads(),
            "systems": self.engine.parallel_systems(),
            "running_together": plan.parallel,
            "waves": plan.waves,
            "tick_ms": { "last": tick.last_ms, "mean": tick.mean_ms, "p95": tick.p95_ms },
            "check": check,
        });
        Ok((vec![json_text(&value)], summary))
    }

    /// Joue `ticks` ticks avec les réglages en cours, les rejoue sur un seul fil et compare ; le
    /// monde d'avant est remis.
    fn check_threads(&mut self, ticks: u64) -> Result<SessionReport, String> {
        let count = usize::try_from(ticks).unwrap_or(usize::MAX);
        self.engine
            .start_recording(count, DEFAULT_SEED)
            .map_err(|e| e.to_string())?;
        self.engine.run_ticks(ticks);
        let session = self.engine.stop_recording().map_err(|e| e.to_string())?;
        let (mode, threads) = (
            self.engine.parallel_systems(),
            se_core::chosen_worker_threads(),
        );
        self.engine.set_parallel_systems(ParallelSystems::Never);
        se_core::set_worker_threads(1);
        let report = self
            .engine
            .replay_session(&session, ReplayOptions::default());
        se_core::set_worker_threads(threads);
        self.engine.set_parallel_systems(mode);
        // Retour au départ de la partie.
        self.engine
            .replay_session(
                &session,
                ReplayOptions {
                    ticks: Some(0),
                    keep: true,
                    past_divergence: false,
                },
            )
            .map_err(|e| e.to_string())?;
        report.map_err(|e| e.to_string())
    }

    fn test_panic(&mut self) -> Out {
        const NAME: &str = "provoked_panic";
        let known = self.engine.systems().iter().any(|s| s.name == NAME);
        if known {
            self.engine
                .enable_system(NAME, true)
                .map_err(|e| e.to_string())?;
        } else {
            self.engine.add_fixed_systems(provoked_panic);
        }
        let before = self.engine.faults().total();
        let tick = self.engine.tick_count();
        self.engine.run_ticks(2);
        let faults = self.engine.faults();
        let caught = faults.since(before).find(|f| f.system == NAME);
        let survived = self.engine.tick_count() == tick + 2;
        let summary = match caught {
            Some(f) if survived && f.disabled => format!(
                "panique attrapée au tick {}, système « {NAME} » désactivé, le jeu continue",
                f.tick
            ),
            _ => return Err("la panique d'essai n'a pas été isolée".to_owned()),
        };
        let value = json!({
            "summary": summary,
            "fault": caught.map(fault_json),
            "ticks_after": self.engine.tick_count() - tick,
        });
        Ok((vec![json_text(&value)], summary))
    }

    fn upgrade_files(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let dry_run = args.get("dry_run").and_then(Value::as_bool) == Some(true);
        let files: Vec<String> = match args.get("path").and_then(Value::as_str) {
            Some(path) => vec![path.to_owned()],
            None => se_assetpipe::refs::list_files(self.assets_root).map_err(|e| e.to_string())?,
        };
        let single = args.contains_key("path");
        let mut upgraded = Vec::new();
        let mut errors = Vec::new();
        let mut commands = Vec::new();
        let mut checked = 0;
        for rel in files {
            let extension = rel.rsplit_once('.').map_or("", |(_, e)| e);
            let Some(kind) = FileKind::from_extension(extension) else {
                if single {
                    return Err(format!(
                        "« {rel} » : seuls les fichiers {} se convertissent (les autres formats n'ont qu'une version)",
                        FileKind::ALL
                            .map(|k| format!(".{}", k.extension()))
                            .join(", ")
                    ));
                }
                continue;
            };
            checked += 1;
            let path = safe_path(self.assets_root, &rel, extension)?;
            let result = std::fs::read_to_string(&path)
                .map_err(|e| e.to_string())
                .and_then(|text| {
                    upgrade_text(kind, &text, &format!("« {rel} »")).map_err(|e| e.to_string())
                });
            match result {
                Ok(None) => {}
                Ok(Some((text, done))) => {
                    upgraded.push(json!({
                        "path": rel, "from": done.from, "to": done.to, "changes": done.changes
                    }));
                    commands.push(Command::WriteFile {
                        path: path.to_string_lossy().into_owned(),
                        contents: Some(text.into_bytes()),
                    });
                }
                Err(error) if single => return Err(format!("« {rel} » : {error}")),
                Err(error) => errors.push(json!({ "path": rel, "error": error })),
            }
        }
        let count = commands.len();
        if !dry_run && count > 0 {
            self.execute(
                client,
                "upgrade_files",
                Command::Batch {
                    label: format!("convertir {count} fichier(s)"),
                    commands,
                },
            )?;
        }
        let summary = format!(
            "{checked} fichier(s) lus, {count} {}{}",
            if dry_run { "à convertir" } else { "convertis" },
            if errors.is_empty() {
                String::new()
            } else {
                format!(", {} illisible(s)", errors.len())
            }
        );
        let value = json!({ "summary": summary, "files": upgraded, "errors": errors });
        Ok((vec![json_text(&value)], summary))
    }

    fn session_record(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let ticks = args.get("ticks").and_then(Value::as_u64);
        let seed = args
            .get("seed")
            .and_then(Value::as_u64)
            .unwrap_or(DEFAULT_SEED);
        let max = args
            .get("max_ticks")
            .and_then(Value::as_u64)
            .map_or(DEFAULT_SESSION_TICKS, |n| {
                usize::try_from(n).unwrap_or(usize::MAX)
            });
        if ticks.is_some() {
            // Vérifié avant d'avancer la simulation.
            self.session_path(args, "session_record")?;
        }
        self.engine
            .start_recording(
                ticks.map_or(max, |n| usize::try_from(n).unwrap_or(usize::MAX)),
                seed,
            )
            .map_err(|e| e.to_string())?;
        let Some(ticks) = ticks else {
            let summary = format!(
                "enregistrement de la partie lancé (limite {max} ticks) ; session_stop pour l'écrire"
            );
            return Ok((vec![ToolContent::Text(summary.clone())], summary));
        };
        self.engine.run_ticks(ticks);
        self.write_session(client, "session_record", args)
    }

    fn session_stop(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        self.session_path(args, "session_stop")?;
        self.write_session(client, "session_stop", args)
    }

    fn session_path(&self, args: &Map<String, Value>, tool: &str) -> Result<String, String> {
        let rel = arg_str(args, "path")?;
        let path = safe_path(self.assets_root, rel, SESSION_EXTENSION)?;
        if path.exists() && !confirmed(args) {
            return Err(format!(
                "confirmation requise : « {rel} » existe déjà. Rappelez {tool} avec \"confirm\": true pour l'écraser"
            ));
        }
        Ok(path.to_string_lossy().into_owned())
    }

    fn write_session(&mut self, client: &str, tool: &str, args: &Map<String, Value>) -> Out {
        let path = self.session_path(args, tool)?;
        let status = self.engine.recording();
        let session = self.engine.stop_recording().map_err(|e| e.to_string())?;
        let text = session.to_json().map_err(|e| e.to_string())?;
        let size = text.len() / 1024;
        self.execute(
            client,
            tool,
            Command::WriteFile {
                path,
                contents: Some(text.into_bytes()),
            },
        )?;
        let stopped = status
            .and_then(|s| s.stopped)
            .map_or(String::new(), |why| format!(" ({why})"));
        let summary = format!(
            "partie « {} » : {} tick(s) à partir du tick {}, {size} Ko{stopped}",
            arg_str(args, "path")?,
            session.ticks.len(),
            session.start_tick,
        );
        Ok((vec![ToolContent::Text(summary.clone())], summary))
    }

    fn session_replay(&mut self, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?;
        let path = safe_path(self.assets_root, rel, SESSION_EXTENSION)?;
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("partie « {rel} » illisible : {e}"))?;
        let session =
            Session::from_json(&text, &format!("« {rel} »")).map_err(|e| e.to_string())?;
        let options = ReplayOptions {
            ticks: args
                .get("ticks")
                .and_then(Value::as_u64)
                .map(|n| usize::try_from(n).unwrap_or(usize::MAX)),
            keep: args.get("keep").and_then(Value::as_bool) == Some(true),
            past_divergence: false,
        };
        let report = self
            .engine
            .replay_session(&session, options)
            .map_err(|e| e.to_string())?;
        let summary = match &report.divergence {
            None => format!(
                "{} tick(s) rejoués, état identique à chaque tick",
                report.ticks
            ),
            Some(d) => format!(
                "état différent au tick {} (n° {} de la partie) : {}",
                d.tick,
                d.index,
                d.components.join(", ")
            ),
        };
        let mut value = serde_json::to_value(&report).map_err(|e| e.to_string())?;
        value["summary"] = json!(summary);
        Ok((vec![json_text(&value)], summary))
    }
}
