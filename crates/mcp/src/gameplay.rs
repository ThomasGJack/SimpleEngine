//! Outils MCP du gameplay (`se_gameplay`) : chaque service (inventaire, économie, quêtes…)
//! devient un outil, avec le même schéma qu'en Luau. Les actions qui modifient le monde
//! passent par `se_command` : annulables et notées dans le journal IA.

use std::sync::OnceLock;

use se_command::Command;
use se_gameplay::{ServiceKind, find_service, publish, run_for_command, services};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, json_text};
use crate::{Permission, ToolDef};

/// Définitions des outils de gameplay (calculées une fois).
pub fn defs() -> Vec<ToolDef> {
    static DEFS: OnceLock<Vec<ToolDef>> = OnceLock::new();
    DEFS.get_or_init(|| {
        services()
            .into_iter()
            .map(|s| ToolDef {
                name: s.tool,
                // Chaînes construites une seule fois pour toute la vie du programme.
                description: Box::leak(s.full_description().into_boxed_str()),
                schema: s.schema(),
                permission: match s.kind {
                    ServiceKind::Read => Permission::Read,
                    ServiceKind::Write => Permission::Scenes,
                    ServiceKind::Data => Permission::Scripts,
                },
            })
            .collect()
    })
    .clone()
}

impl ToolContext<'_> {
    /// Exécute un outil de gameplay ; `None` si `tool` n'en est pas un.
    pub(crate) fn call_gameplay(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        let def = find_service(tool).filter(|d| d.tool == tool)?;
        let args = Value::Object(args.clone());
        Some((|| {
            let (value, command, events) =
                run_for_command(&mut self.engine.world, &def, &args).map_err(|e| e.to_string())?;
            let summary = match command {
                Some(mut command) => {
                    if tool == "lives_town" {
                        self.add_town_models(&mut command);
                    }
                    let out = self.execute(client, tool, command)?;
                    out["summary"].as_str().unwrap_or_default().to_owned()
                }
                None => format!("{} : lecture", def.luau_name()),
            };
            publish(&mut self.engine.world, events);
            let shown = json!({ "result": value });
            Ok((vec![json_text(&shown)], summary))
        })())
    }

    /// Une ville demande un cube et une silhouette : écrits dans le projet s'ils manquent,
    /// dans la même commande (annulée avec elle).
    fn add_town_models(&self, command: &mut Command) {
        let Command::Batch { commands, .. } = command else {
            return;
        };
        let mut files = crate::populate::missing_default_models(self.assets_root);
        files.extend(crate::nav_levels::cube_if_missing(self.assets_root));
        commands.splice(0..0, files);
    }
}
