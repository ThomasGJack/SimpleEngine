//! Phase 44 : voir la réflexion de l'IA.
//!
//! - `explain_script` : l'IA décrit le déroulé d'un script qu'elle a écrit (étapes, en
//!   français, avec les lignes concernées). Écrit `<script>.seflow` à côté du script, lié à
//!   l'appel `write_script` du journal IA. Annulable.
//! - `get_script_flow` : relit ce déroulé (ou le devine s'il n'existe pas), avec les étapes
//!   en cours d'exécution (trace des lignes) et les appels du journal IA sur ce script.

use se_command::Command;
use se_script::{
    FLOW_VERSION, FlowAuthor, FlowStep, ScriptFlow, ScriptHost, auto_flow, flow_path_for,
};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, arg_str, json_text, safe_path};
use crate::tools::object;
use crate::{Permission, ToolContent, ToolDef, ToolHints};

pub(crate) fn defs() -> Vec<ToolDef> {
    vec![
        ToolDef {
            name: "explain_script",
            description: "À appeler juste après write_script : explique en français, pour un humain qui ne lit pas le code, le déroulé du script `path` en étapes. `summary` : ce que fait le script en une ou deux phrases. `steps` : [{\"id\": \"lire\", \"title\": \"Lire la position\", \"detail\": \"explication simple\", \"kind\": \"start|action|decision|end\", \"lines\": [début, fin], \"next\": [\"id suivant\", …], \"labels\": [\"oui\", \"non\"]}] — `lines` (numéros de lignes du script) permet d'allumer l'étape en cours pendant le jeu ; `next` vide = étape suivante de la liste ; une décision a deux `next` avec leurs `labels`. L'éditeur affiche le schéma dans le panneau « Réflexion IA ». Écrit `<path>.seflow`. Annulable.",
            schema: object(
                json!({
                    "path": { "type": "string" },
                    "summary": { "type": "string" },
                    "steps": { "type": "array", "items": { "type": "object" } }
                }),
                &["path", "summary", "steps"],
            ),
            permission: Permission::Scripts,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "get_script_flow",
            description: "Déroulé d'un script `path` : résumé et étapes expliquées en français (fichier .seflow écrit par explain_script, ou deviné depuis les fonctions et commentaires si absent : `auto: true`), étapes en cours d'exécution au dernier tick (`active`, la trace des lignes est activée au premier appel) et appels du journal IA sur ce script.",
            schema: object(json!({ "path": { "type": "string" } }), &["path"]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
    ]
}

impl ToolContext<'_> {
    fn script_source(&mut self, rel: &str) -> Result<(String, std::path::PathBuf), String> {
        let root = self
            .engine
            .world
            .get_non_send::<ScriptHost>()
            .map(|h| h.folder_of(rel).to_path_buf())
            .ok_or("scripts désactivés : le moteur a été lancé sans dossier de scripts")?;
        let path = safe_path(&root, rel, "luau")?;
        let source = std::fs::read_to_string(&path).map_err(|e| {
            format!("script « {rel} » illisible ({e}) : l'écrire d'abord avec write_script")
        })?;
        Ok((source, root))
    }

    /// Dernière entrée du journal IA qui a écrit `rel` avec `write_script`.
    fn script_entry(&self, rel: &str) -> Option<(u64, String)> {
        self.log
            .entries()
            .rev()
            .find(|e| {
                e.tool == "write_script"
                    && e.result.is_ok()
                    && e.params.get("path").and_then(Value::as_str) == Some(rel)
            })
            .map(|e| (e.seq, e.client.clone()))
    }

    fn explain_script(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?.replace('\\', "/");
        let (source, root) = self.script_source(&rel)?;
        let steps: Vec<FlowStep> = match args.get("steps") {
            Some(v) => serde_json::from_value(v.clone()).map_err(|e| {
                format!(
                    "« steps » invalide ({e}) ; attendu : [{{\"id\", \"title\", \"detail\", \"kind\", \"lines\": [a, b], \"next\": [ids]}}]"
                )
            })?,
            None => return Err("argument « steps » manquant".into()),
        };
        let script_entry = self.script_entry(&rel);
        let flow = ScriptFlow {
            version: FLOW_VERSION,
            script: rel.clone(),
            summary: arg_str(args, "summary")?.to_owned(),
            steps,
            author: FlowAuthor {
                client: client.to_owned(),
                script_entry: script_entry.as_ref().map(|(seq, _)| *seq),
                flow_entry: Some(self.log.entries().last().map_or(1, |e| e.seq + 1)),
            },
            auto: false,
        };
        flow.validate(source.lines().count())?;
        let file = root.join(flow_path_for(&rel));
        self.execute(
            client,
            "explain_script",
            Command::WriteFile {
                path: file.to_string_lossy().into_owned(),
                contents: Some(flow.to_json().into_bytes()),
            },
        )?;
        let s = format!(
            "déroulé de « {rel} » écrit : {} étape(s){}",
            flow.steps.len(),
            match script_entry {
                Some((seq, _)) => format!(", lié à l'appel n° {seq} du journal IA (write_script)"),
                None => String::new(),
            }
        );
        Ok((vec![ToolContent::Text(s.clone())], s))
    }

    fn get_script_flow(&mut self, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?.replace('\\', "/");
        let (source, root) = self.script_source(&rel)?;
        let file = root.join(flow_path_for(&rel));
        let flow = match std::fs::read_to_string(&file) {
            Ok(text) => ScriptFlow::from_json(&text, &flow_path_for(&rel))?,
            Err(_) => auto_flow(&rel, &source),
        };
        let lines: Vec<u32> = {
            let mut host = self
                .engine
                .world
                .get_non_send_mut::<ScriptHost>()
                .ok_or("scripts désactivés")?;
            if !host.tracing() {
                host.set_tracing(true);
            }
            host.traced_lines(&rel).to_vec()
        };
        let active: Vec<&str> = flow.active_steps(&lines);
        let journal: Vec<Value> = self
            .log
            .entries()
            .filter(|e| e.params.get("path").and_then(Value::as_str) == Some(rel.as_str()))
            .map(|e| {
                json!({
                    "seq": e.seq,
                    "client": e.client,
                    "tool": e.tool,
                    "result": match &e.result { Ok(s) => json!({ "ok": s }), Err(s) => json!({ "error": s }) },
                })
            })
            .collect();
        let text = {
            let mut t = format!("{}\n", flow.summary);
            for (i, step) in flow.steps.iter().enumerate() {
                let mark = if active.contains(&step.id.as_str()) {
                    "▶ "
                } else {
                    ""
                };
                t.push_str(&format!(
                    "{mark}{}. {} — {}\n",
                    i + 1,
                    step.title,
                    step.detail
                ));
            }
            t
        };
        let s = format!(
            "déroulé de « {rel} » : {} étape(s){}",
            flow.steps.len(),
            if flow.auto { " (deviné)" } else { "" }
        );
        Ok((
            vec![
                ToolContent::Text(text),
                json_text(
                    &json!({ "flow": flow, "active": active, "traced_lines": lines, "journal": journal }),
                ),
            ],
            s,
        ))
    }

    /// Outils de ce module ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_flow(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "explain_script" => self.explain_script(client, args),
            "get_script_flow" => self.get_script_flow(args),
            _ => return None,
        })
    }
}
