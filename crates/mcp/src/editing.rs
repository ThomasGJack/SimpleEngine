//! Phase 42 : outils d'édition qui manquaient pour couvrir les actions de l'éditeur
//! (`new_scene`, `remove_component`) et outils du catalogue (`find_tools`, `tech_guide`, `tool_coverage`).

use se_command::{Command, assign_ids, existing_ids};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, arg_str, confirmed, json_text};
use crate::tools::object;
use crate::{Permission, ToolDef, ToolHints};

pub(crate) fn defs() -> Vec<ToolDef> {
    let mut defs = vec![
        ToolDef {
            name: "new_scene",
            description: "Vide la scène (nouvelle scène vierge). Si des entités existent, demande `confirm: true`. Annulable d'un seul undo.",
            schema: object(json!({ "confirm": { "type": "boolean" } }), &[]),
            permission: Permission::Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "remove_component",
            description: "Retire un composant d'une entité (`id`, `name`). Annulable.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "name": { "type": "string" }
                }),
                &["id", "name"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::OVERWRITE,
        },
    ];
    defs.extend(crate::catalog::defs());
    defs.extend(crate::tech::defs());
    defs.extend(crate::components::defs());
    defs
}

impl ToolContext<'_> {
    fn new_scene(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        assign_ids(&mut self.engine.world, &self.engine.registry);
        let ids = existing_ids(&mut self.engine.world);
        if ids.is_empty() {
            let s = "la scène est déjà vide".to_owned();
            return Ok((vec![crate::ToolContent::Text(s.clone())], s));
        }
        if !confirmed(args) {
            return Err(format!(
                "confirmation requise : vider la scène supprime {} entité(s). Rappelez new_scene avec \"confirm\": true",
                ids.len()
            ));
        }
        let count = ids.len();
        self.execute(
            client,
            "new_scene",
            Command::Batch {
                label: "nouvelle scène".into(),
                commands: ids
                    .into_iter()
                    .map(|id| Command::DeleteEntity { id })
                    .collect(),
            },
        )?;
        let s = format!("nouvelle scène : {count} entité(s) retirée(s)");
        Ok((vec![crate::ToolContent::Text(s.clone())], s))
    }

    fn remove_component(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = args
            .get("id")
            .and_then(Value::as_u64)
            .filter(|id| *id >= 1)
            .map(se_command::EntityId)
            .ok_or("argument « id » manquant ou invalide (entier ≥ 1 attendu)")?;
        let name = arg_str(args, "name")?.to_owned();
        let out = self.execute(
            client,
            "remove_component",
            Command::RemoveComponent { id, name },
        )?;
        let s = out["summary"].as_str().unwrap_or_default().to_owned();
        Ok((vec![json_text(&out)], s))
    }

    /// Outils de ce module ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_editing(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "new_scene" => self.new_scene(client, args),
            "remove_component" => self.remove_component(client, args),
            "describe_component" => self.describe_component(args),
            "find_tools" => crate::catalog::find_tools(&self.engine.world, args),
            "tech_guide" => crate::tech::tech_guide(&self.engine.world, args),
            "tool_coverage" => crate::catalog::tool_coverage(&self.engine.world),
            _ => return None,
        })
    }
}
