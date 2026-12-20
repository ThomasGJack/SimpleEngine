//! Phase 42 : outils MCP propres à l'éditeur, pour que chaque action de l'éditeur ait son
//! outil (voir [`crate::actions`] et le test `tests/mcp_coverage.rs`).
//!
//! `stop` (restaure la scène d'avant Play), `select_entity`, `focus_view`, `clear_console`.
//! Ils sont traités par [`EditorState`] avant les outils génériques de `se_mcp`.

use se_command::{EntityId, entity_by_id};
use se_mcp::{McpRequest, Permission, ToolDef};
use serde_json::{Map, Value, json};

use crate::state::{EditorState, PlayMode};

fn object(properties: Value) -> Value {
    json!({ "type": "object", "properties": properties, "required": [] })
}

/// Outils ajoutés par l'éditeur aux outils de `se_mcp`.
#[must_use]
pub fn editor_tool_defs() -> Vec<ToolDef> {
    vec![
        ToolDef {
            name: "stop",
            description: "Arrête la simulation et restaure la scène d'avant Play/run (IDs compris), comme le bouton Stop de l'éditeur.",
            schema: object(json!({})),
            permission: Permission::Run,
        },
        ToolDef {
            name: "select_entity",
            description: "Sélectionne une entité dans l'éditeur (hiérarchie + inspecteur), pour montrer à l'utilisateur de quoi on parle. `id` absent ou null : désélectionne.",
            schema: object(json!({ "id": { "type": ["integer", "null"], "minimum": 1 } })),
            permission: Permission::Read,
        },
        ToolDef {
            name: "focus_view",
            description: "Cadre la vue de l'éditeur sur une entité (`id`, qui est aussi sélectionnée) ou sur toute la scène (sans `id`), comme Affichage > Cadrer la scène.",
            schema: object(json!({ "id": { "type": ["integer", "null"], "minimum": 1 } })),
            permission: Permission::Read,
        },
        ToolDef {
            name: "clear_console",
            description: "Vide la console de l'éditeur (les logs restent lisibles par get_logs).",
            schema: object(json!({})),
            permission: Permission::Read,
        },
    ]
}

fn opt_id(args: &Map<String, Value>) -> Result<Option<EntityId>, String> {
    match args.get("id") {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .filter(|id| *id >= 1)
            .map(|id| Some(EntityId(id)))
            .ok_or_else(|| "argument « id » invalide (entier ≥ 1 attendu)".to_owned()),
    }
}

impl EditorState {
    fn check_id(&mut self, id: EntityId) -> Result<(), String> {
        entity_by_id(&mut self.engine.world, id)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn editor_tool(&mut self, tool: &str, args: &Map<String, Value>) -> Result<String, String> {
        match tool {
            "stop" => {
                if self.mode() == PlayMode::Edit {
                    return Ok("déjà en mode édition : rien à restaurer".into());
                }
                self.stop();
                Ok("simulation arrêtée, scène restaurée".into())
            }
            "select_entity" => {
                let id = opt_id(args)?;
                if let Some(id) = id {
                    self.check_id(id)?;
                }
                self.selected = id;
                Ok(id.map_or("sélection vidée".into(), |id| {
                    format!("entité {id} sélectionnée")
                }))
            }
            "focus_view" => {
                let id = opt_id(args)?;
                if let Some(id) = id {
                    self.check_id(id)?;
                    self.selected = Some(id);
                }
                self.focus_request = Some(id);
                Ok(id.map_or("vue cadrée sur la scène".into(), |id| {
                    format!("vue cadrée sur l'entité {id}")
                }))
            }
            "clear_console" => {
                let n = self.console.len();
                self.console.clear();
                Ok(format!("console vidée ({n} lignes)"))
            }
            other => Err(format!("outil d'éditeur « {other} » inconnu")),
        }
    }

    /// Traite `request` si c'est un outil de l'éditeur ; sinon la rend.
    ///
    /// `run` et `step` mémorisent aussi la scène, comme Play, pour que `stop` la restaure.
    pub(crate) fn handle_editor_tool(&mut self, request: McpRequest) -> Option<McpRequest> {
        if matches!(request.tool.as_str(), "run" | "step") {
            self.remember_scene();
        }
        if !editor_tool_defs().iter().any(|d| d.name == request.tool) {
            return Some(request);
        }
        let McpRequest {
            client,
            tool,
            args,
            reply,
        } = request;
        let result = self.editor_tool(&tool, &args);
        self.mcp_log
            .push(&client, &tool, Value::Object(args), result.clone());
        let _ = reply.send(result.map(|s| vec![se_mcp::ToolContent::Text(s)]));
        None
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn call(state: &mut EditorState, tool: &str, args: Value) -> Option<se_mcp::ToolReply> {
        let (request, mut rx) = McpRequest::new("test", tool, args);
        match state.handle_editor_tool(request) {
            Some(_) => None,
            None => Some(rx.try_recv().unwrap()),
        }
    }

    #[test]
    fn editor_tools_select_focus_stop_clear() {
        let dir = std::env::temp_dir().join(format!("se_editor_tools_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = EditorState::new(dir.join("assets"), dir.join("mcp.toml")).unwrap();
        s.create_entity("caisse", [1.0, 2.0]);
        let id = s.selected.unwrap();
        s.selected = None;

        // Outil générique : rendu à se_mcp, mais `run` mémorise la scène.
        assert!(call(&mut s, "run", json!({})).is_none());
        assert_eq!(s.mode(), PlayMode::Paused);

        call(&mut s, "select_entity", json!({ "id": id.0 }))
            .unwrap()
            .unwrap();
        assert_eq!(s.selected, Some(id));
        let err = call(&mut s, "select_entity", json!({ "id": 999 }))
            .unwrap()
            .unwrap_err();
        assert!(err.contains("999"), "{err}");
        call(&mut s, "focus_view", json!({})).unwrap().unwrap();
        assert_eq!(s.focus_request, Some(None));

        s.execute(se_command::Command::DeleteEntity { id });
        call(&mut s, "stop", json!({})).unwrap().unwrap();
        assert!(s.entity(id).is_some(), "stop restaure la scène d'avant run");
        call(&mut s, "clear_console", json!({})).unwrap().unwrap();
        assert!(s.console.is_empty());
        assert!(s.mcp_log.entries().count() >= 4);
    }
}
