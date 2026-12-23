//! Outils MCP de compatibilité (phase 157) : `project_compat`, `upgrade_project`,
//! `rollback_project`.

use std::path::{Path, PathBuf};

use se_build::upgrade::{self, WriteOp};
use se_command::Command;
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, confirmed, json_text};
use crate::tools::{ToolDef, object};
use crate::{Permission, ToolContext, ToolHints};

/// Définitions des outils de ce module.
#[must_use]
pub(crate) fn upgrade_tool_defs() -> Vec<ToolDef> {
    use Permission::{Read, Scenes};
    let project = json!({ "type": "string", "description": "Fichier .seproj (facultatif s'il n'y en a qu'un)" });
    vec![
        ToolDef {
            name: "project_compat",
            description: "Compatibilité du projet avec ce moteur : version du moteur inscrite dans le .seproj, fichiers d'un ancien format, fonctions Luau dépassées avec leur nouvelle écriture, corrections à faire à la main, sauvegardes disponibles, et liste des écritures remplacées. Lecture seule.",
            schema: object(json!({ "project": project }), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "upgrade_project",
            description: "Met le projet à jour vers cette version du moteur : scènes et prefabs convertis, scripts réécrits avec les nouvelles fonctions, version inscrite dans le .seproj. `dry_run: true` montre l'aperçu ligne par ligne sans rien écrire. Les originaux sont copiés dans .simpleengine/backups/ ; annulable par `undo` ou, plus tard, par `rollback_project`.",
            schema: object(
                json!({ "project": project, "dry_run": { "type": "boolean" } }),
                &[],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "rollback_project",
            description: "Rend le projet tel qu'il était avant sa dernière mise à jour. Refusé si des fichiers ont été retouchés depuis, sauf avec `confirm: true` (ces retouches sont alors perdues). Annulable.",
            schema: object(
                json!({ "project": project, "confirm": { "type": "boolean" } }),
                &[],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
    ]
}

/// Écritures d'un plan en un seul lot annulable.
#[must_use]
pub fn upgrade_command(label: &str, ops: Vec<WriteOp>) -> Command {
    Command::Batch {
        label: label.to_owned(),
        commands: ops
            .into_iter()
            .map(|(path, bytes)| Command::WriteFile {
                path: path.display().to_string(),
                contents: Some(bytes),
            })
            .collect(),
    }
}

impl ToolContext<'_> {
    pub(crate) fn call_upgrade(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "project_compat" => self.project_compat(args),
            "upgrade_project" => self.upgrade_project(client, args),
            "rollback_project" => self.rollback_project(client, args),
            _ => return None,
        })
    }

    fn project_file(&self, args: &Map<String, Value>) -> Result<PathBuf, String> {
        let dir = self
            .assets_root
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        upgrade::find_project(dir, args.get("project").and_then(Value::as_str))
            .map_err(|e| e.to_string())
    }

    fn project_compat(&self, args: &Map<String, Value>) -> Out {
        let file = self.project_file(args)?;
        let plan = upgrade::plan(&file).map_err(|e| e.to_string())?;
        let summary = plan.summary();
        let value = json!({
            "summary": summary,
            "engine": se_compat::ENGINE_VERSION,
            "upgrade": plan,
            "backups": upgrade::backups(&file),
            "replaced": se_compat::Replacements::shipped().entries,
        });
        Ok((vec![json_text(&value)], summary))
    }

    fn upgrade_project(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let file = self.project_file(args)?;
        let plan = upgrade::plan(&file).map_err(|e| e.to_string())?;
        let summary = plan.summary();
        if plan.newer {
            return Err(summary);
        }
        let dry = args.get("dry_run").and_then(Value::as_bool) == Some(true);
        let mut value = json!({ "summary": summary, "dry_run": dry, "upgrade": plan });
        if !dry && !plan.is_empty() {
            let (backup, ops) = plan.ops().map_err(|e| e.to_string())?;
            value["backup"] = json!(backup.name);
            self.execute(
                client,
                "upgrade_project",
                upgrade_command("mise à jour du projet", ops),
            )?;
        }
        Ok((vec![json_text(&value)], summary))
    }

    fn rollback_project(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let file = self.project_file(args)?;
        let (backup, ops) = upgrade::rollback(&file, confirmed(args))
            .map_err(|e| format!("{e} (confirm: true pour confirmer)"))?;
        let summary = format!(
            "{} fichier(s) rendus tels qu'avant la mise à jour vers {}",
            backup.files.len(),
            backup.to
        );
        self.execute(
            client,
            "rollback_project",
            upgrade_command("retour avant la mise à jour", ops),
        )?;
        let value = json!({ "summary": summary, "backup": backup });
        Ok((vec![json_text(&value)], summary))
    }
}
