//! Phase 58 : outils MCP du débogueur Luau.
//!
//! `debug_lines`, `debug_set_breakpoint`, `debug_clear_breakpoint`, `debug_state`,
//! `debug_continue`, `debug_step`, `debug_eval`. Ils marchent sur tout moteur qui porte un
//! [`ScriptHost`] : éditeur, client, **serveur de jeu** (`server --mcp`).

use se_script::ScriptHost;
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, arg_str, json_text};
use crate::tools::object;
use crate::{Permission, ToolDef, ToolHints};

/// Définitions des outils du débogueur.
#[must_use]
pub(crate) fn debugger_tool_defs() -> Vec<ToolDef> {
    use Permission::{Read, Run, Scripts};
    let path =
        json!({ "type": "string", "description": "Script .luau relatif au dossier des scripts" });
    vec![
        ToolDef {
            name: "debug_lines",
            description: "Lignes d'un script Luau où un point d'arrêt est possible (instructions).",
            schema: object(json!({ "path": path }), &["path"]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "debug_set_breakpoint",
            description: "Pose un point d'arrêt à `line` du script `path` (le script passe en mode débogage, sans perte d'état). Quand une ligne est atteinte, TOUS les scripts s'arrêtent jusqu'à debug_continue / debug_step ; le reste du moteur continue. Ligne sans instruction : l'erreur donne les lignes possibles.",
            schema: object(
                json!({ "path": path, "line": { "type": "integer", "minimum": 1 } }),
                &["path", "line"],
            ),
            permission: Scripts,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "debug_clear_breakpoint",
            description: "Retire le point d'arrêt `path`:`line`, tous ceux de `path` (sans `line`), ou tous (sans argument).",
            schema: object(
                json!({ "path": path, "line": { "type": "integer", "minimum": 1 } }),
                &[],
            ),
            permission: Scripts,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "debug_state",
            description: "État du débogueur : points d'arrêt, et si un script est arrêté : fichier, ligne, raison (breakpoint/step), entité, pile d'appels.",
            schema: object(json!({}), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "debug_continue",
            description: "Reprend le script arrêté au prochain tick, jusqu'au prochain point d'arrêt.",
            schema: object(json!({}), &[]),
            permission: Run,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "debug_step",
            description: "Pas à pas : exécute jusqu'à la prochaine ligne d'un script en mode débogage (entre dans les fonctions).",
            schema: object(json!({}), &[]),
            permission: Run,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "debug_eval",
            description: "Évalue une expression Luau dans l'environnement du script arrêté (ou de `path`) avec l'API du moteur ; `self` = entité arrêtée. Ex. : entity.get(self, \"Transform\"). Les variables `local` ne sont pas visibles (limite de Luau).",
            schema: object(
                json!({ "expression": { "type": "string" }, "path": path }),
                &["expression"],
            ),
            permission: Scripts,
            hints: ToolHints::DESTROY,
        },
    ]
}

fn opt_line(args: &Map<String, Value>) -> Result<Option<u32>, String> {
    match args.get("line") {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .and_then(|l| u32::try_from(l).ok())
            .filter(|l| *l >= 1)
            .map(Some)
            .ok_or_else(|| "argument « line » invalide (entier ≥ 1 attendu)".to_owned()),
    }
}

fn state_json(host: &ScriptHost) -> Value {
    let breakpoints: Vec<Value> = host
        .breakpoints()
        .into_iter()
        .map(|(path, line)| json!({ "path": path, "line": line }))
        .collect();
    json!({ "paused": host.paused(), "breakpoints": breakpoints })
}

impl ToolContext<'_> {
    fn debug_host<R>(
        &mut self,
        f: impl FnOnce(&mut ScriptHost) -> Result<R, String>,
    ) -> Result<R, String> {
        let mut host = self
            .engine
            .world
            .get_non_send_mut::<ScriptHost>()
            .ok_or("scripts désactivés : le moteur a été lancé sans dossier de scripts")?;
        f(&mut host)
    }

    fn debug_eval(&mut self, args: &Map<String, Value>) -> Out {
        let expression = arg_str(args, "expression")?.to_owned();
        let path = args.get("path").and_then(Value::as_str).map(str::to_owned);
        let world = &mut self.engine.world;
        let mut host = world
            .remove_non_send::<ScriptHost>()
            .ok_or("scripts désactivés : le moteur a été lancé sans dossier de scripts")?;
        let result = host.debug_eval(world, path.as_deref(), &expression);
        world.insert_non_send(host);
        let value = result.map_err(|e| e.to_string())?;
        let summary = format!("{expression} = {value}");
        Ok((vec![json_text(&json!({ "value": value }))], summary))
    }

    pub(crate) fn call_debugger(&mut self, tool: &str, args: &Map<String, Value>) -> Option<Out> {
        Some(match tool {
            "debug_lines" => (|| {
                let path = arg_str(args, "path")?.to_owned();
                let lines =
                    self.debug_host(|h| h.breakable_lines(&path).map_err(|e| e.to_string()))?;
                let summary = format!("« {path} » : {} lignes possibles", lines.len());
                Ok((
                    vec![json_text(&json!({ "path": path, "lines": lines }))],
                    summary,
                ))
            })(),
            "debug_set_breakpoint" => (|| {
                let path = arg_str(args, "path")?.to_owned();
                let line = opt_line(args)?.ok_or("argument « line » requis")?;
                self.debug_host(|h| {
                    let line = h.set_breakpoint(&path, line).map_err(|e| e.to_string())?;
                    Ok((
                        vec![json_text(&state_json(h))],
                        format!("point d'arrêt posé : {path}:{line}"),
                    ))
                })
            })(),
            "debug_clear_breakpoint" => (|| {
                let path = args.get("path").and_then(Value::as_str).map(str::to_owned);
                let line = opt_line(args)?;
                self.debug_host(|h| {
                    let removed = match (&path, line) {
                        (Some(p), Some(l)) => usize::from(h.clear_breakpoint(p, l)),
                        (Some(p), None) => h.clear_breakpoints(Some(p)),
                        (None, None) => h.clear_breakpoints(None),
                        (None, Some(_)) => return Err("« line » sans « path »".to_owned()),
                    };
                    Ok((
                        vec![json_text(&state_json(h))],
                        format!("{removed} point(s) d'arrêt retiré(s)"),
                    ))
                })
            })(),
            "debug_state" => self.debug_host(|h| {
                let summary = h.paused().map_or_else(
                    || {
                        format!(
                            "aucun script arrêté ; {} point(s) d'arrêt",
                            h.breakpoints().len()
                        )
                    },
                    |p| format!("arrêté à {}:{} ({})", p.file, p.line, p.reason),
                );
                Ok((vec![json_text(&state_json(h))], summary))
            }),
            "debug_continue" => self.debug_host(|h| {
                if h.debug_continue() {
                    Ok((
                        vec![json_text(&state_json(h))],
                        "reprise au prochain tick".to_owned(),
                    ))
                } else {
                    Err("aucun script arrêté (debug_state pour voir les points d'arrêt)".to_owned())
                }
            }),
            "debug_step" => self.debug_host(|h| {
                h.debug_step();
                Ok((
                    vec![json_text(&state_json(h))],
                    "pas à pas : arrêt à la prochaine ligne exécutée".to_owned(),
                ))
            }),
            "debug_eval" => self.debug_eval(args),
            _ => return None,
        })
    }
}
