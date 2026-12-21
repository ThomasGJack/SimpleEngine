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
            name: "collab_host",
            description: "Héberge une session d'édition à plusieurs : d'autres éditeurs (humains ou IA) rejoignent cette scène et toutes les modifications sont partagées en direct. `port` (défaut 7979, 0 = libre), `lan` (true = réseau local, sinon 127.0.0.1), `name`. Renvoie l'adresse et le jeton à donner aux invités.",
            schema: object(json!({
                "port": { "type": "integer", "minimum": 0, "maximum": 65535 },
                "lan": { "type": "boolean" },
                "name": { "type": "string" }
            })),
            permission: Permission::Scenes,
        },
        ToolDef {
            name: "collab_join",
            description: "Rejoint la session d'édition à plusieurs de `address` (ex. 192.168.1.20:7979) avec son `token`. La scène de l'hôte remplace la scène ouverte. `kind` : \"human\" ou \"ai\" (affiché aux autres), `name`.",
            schema: json!({ "type": "object", "properties": {
                "address": { "type": "string" },
                "token": { "type": "string" },
                "name": { "type": "string" },
                "kind": { "type": "string", "enum": ["human", "ai"] }
            }, "required": ["address", "token"] }),
            permission: Permission::Scenes,
        },
        ToolDef {
            name: "collab_status",
            description: "État de la session d'édition à plusieurs : hôte ou invité, adresse, jeton (hôte), éditeurs présents (nom, humain/IA, entité sélectionnée, nombre de modifications).",
            schema: object(json!({})),
            permission: Permission::Read,
        },
        ToolDef {
            name: "collab_leave",
            description: "Quitte la session d'édition à plusieurs (l'hôte la ferme pour tous). La scène reste telle quelle.",
            schema: object(json!({})),
            permission: Permission::Scenes,
        },
        ToolDef {
            name: "restore_autosave",
            description: "Recharge la sauvegarde automatique de la scène ouverte (`<scène>.autosave`, écrite toutes les 2 min ou laissée par un plantage) à la place de la scène. La scène reste « non enregistrée » jusqu'à save_scene. Erreur si aucune sauvegarde automatique n'existe.",
            schema: object(json!({})),
            permission: Permission::Scenes,
        },
        ToolDef {
            name: "discard_autosave",
            description: "Supprime la sauvegarde automatique de la scène ouverte (`<scène>.autosave`). Ne touche pas à la scène elle-même.",
            schema: object(json!({})),
            permission: Permission::Scenes,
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
            "collab_host" => {
                let port = args
                    .get("port")
                    .and_then(Value::as_u64)
                    .and_then(|p| u16::try_from(p).ok())
                    .unwrap_or(crate::collab::DEFAULT_PORT);
                let lan = args.get("lan").and_then(Value::as_bool).unwrap_or(false);
                let name = args.get("name").and_then(Value::as_str).unwrap_or("hôte");
                self.collab_host(port, lan, name)?;
                Ok(self.collab_status().to_string())
            }
            "collab_join" => {
                let field = |k: &str| {
                    args.get(k)
                        .and_then(Value::as_str)
                        .ok_or_else(|| format!("argument « {k} » requis"))
                };
                let address = field("address")?.to_owned();
                let token = field("token")?.to_owned();
                let name = args
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("invité")
                    .to_owned();
                let kind = match args.get("kind").and_then(Value::as_str) {
                    Some("ai") => se_collab::PeerKind::Ai,
                    None | Some("human") => se_collab::PeerKind::Human,
                    Some(other) => {
                        return Err(format!("« kind » invalide : {other} (human ou ai)"));
                    }
                };
                self.collab_join(&address, &token, &name, kind)?;
                Ok(self.collab_status().to_string())
            }
            "collab_status" => Ok(self.collab_status().to_string()),
            "collab_leave" => {
                if self.collab_leave() {
                    Ok("session de collaboration quittée".into())
                } else {
                    Err("aucune session de collaboration ouverte".into())
                }
            }
            "restore_autosave" => {
                let path = self.autosave_path();
                if !path.exists() {
                    return Err(format!(
                        "aucune sauvegarde automatique pour cette scène (« {} » absent)",
                        path.display()
                    ));
                }
                self.autosave_offer = Some(path.clone());
                self.restore_autosave();
                Ok(format!(
                    "sauvegarde automatique « {} » restaurée : save_scene pour la garder",
                    path.display()
                ))
            }
            "discard_autosave" => {
                let path = self.autosave_path();
                let existed = path.exists();
                self.discard_autosave();
                Ok(if existed {
                    format!("sauvegarde automatique « {} » supprimée", path.display())
                } else {
                    "aucune sauvegarde automatique à supprimer".to_owned()
                })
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
        if self.mode() != PlayMode::Edit {
            match request.tool.as_str() {
                // Comme dans l'interface : changer de scène arrête d'abord la partie, sinon
                // Stop remettrait l'ancienne scène à la place de la nouvelle.
                "load_scene" | "new_scene" => self.stop(),
                "save_scene" => {
                    let message = "simulation en cours : la scène serait enregistrée en pleine partie. Appelez stop, puis save_scene".to_owned();
                    self.mcp_log.push(
                        &request.client,
                        &request.tool,
                        Value::Object(request.args),
                        Err(message.clone()),
                    );
                    let _ = request.reply.send(Err(message));
                    return None;
                }
                _ => {}
            }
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
