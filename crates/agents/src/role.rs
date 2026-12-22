//! Rôles des agents spécialisés : consignes et outils MCP autorisés.

use serde::{Deserialize, Serialize};

use crate::ToolSpec;

/// Spécialité d'un agent. Chaque rôle ne voit que les outils de son métier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentRole {
    /// Construit et arrange les niveaux (entités, scènes).
    LevelDesign,
    /// Écrit et recharge les scripts Luau.
    Script,
    /// Dessine sprites et animations.
    Art,
    /// Teste : lance, observe, capture, lit les logs ; ne modifie rien.
    Qa,
    /// Équilibre prix, gains, statistiques (composants de données).
    Economy,
    /// Traduit les textes du jeu.
    Translation,
}

impl AgentRole {
    /// Tous les rôles.
    pub const ALL: [Self; 6] = [
        Self::LevelDesign,
        Self::Script,
        Self::Art,
        Self::Qa,
        Self::Economy,
        Self::Translation,
    ];

    /// Nom dans les fichiers (`level_design`, `script`…).
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::LevelDesign => "level_design",
            Self::Script => "script",
            Self::Art => "art",
            Self::Qa => "qa",
            Self::Economy => "economy",
            Self::Translation => "translation",
        }
    }

    /// Rôle depuis son nom.
    ///
    /// # Errors
    /// Message listant les rôles existants.
    pub fn parse(name: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|r| r.as_str() == name)
            .ok_or_else(|| {
                format!(
                    "rôle « {name} » inconnu ; rôles : {}",
                    Self::ALL.map(Self::as_str).join(", ")
                )
            })
    }

    /// Consignes système de l'agent (en français).
    #[must_use]
    pub fn instructions(self) -> &'static str {
        match self {
            Self::LevelDesign => {
                "Tu es l'agent level design de SimpleEngine. Tu construis des niveaux lisibles et jouables avec les outils de scène. Y vers le haut, 1 unité = 1 mètre. Donne un nom (Name) unique à chaque entité. Vérifie ton travail avec screenshot."
            }
            Self::Script => {
                "Tu es l'agent script de SimpleEngine. Tu écris des scripts Luau typés ; l'état vit dans l'ECS (entity.get / entity.set), jamais dans des variables globales. Après chaque écriture, recharge et lis get_logs."
            }
            Self::Art => {
                "Tu es l'agent art de SimpleEngine. Tu dessines sprites et animations en respectant la palette et le guide de style du projet. Vérifie chaque dessin avec sprite_preview."
            }
            Self::Qa => {
                "Tu es l'agent QA de SimpleEngine. Tu lances le jeu, avances la simulation, captures l'écran et lis les logs. Tu ne modifies rien : tu rapportes chaque problème avec les étapes pour le reproduire."
            }
            Self::Economy => {
                "Tu es l'agent économie de SimpleEngine. Tu ajustes prix, gains et statistiques pour une progression lente et juste, sans inflation. Explique chaque changement de valeur."
            }
            Self::Translation => {
                "Tu es l'agent traduction de SimpleEngine. Tu traduis les clés manquantes en gardant le ton du jeu et les {arguments} intacts."
            }
        }
    }

    /// Outils MCP autorisés (ceux absents du serveur sont ignorés).
    #[must_use]
    pub fn allowed_tools(self) -> &'static [&'static str] {
        match self {
            Self::LevelDesign => &[
                "query_entities",
                "get_component",
                "get_logs",
                "screenshot",
                "create_entity",
                "delete_entity",
                "attach_entity",
                "detach_entity",
                "get_hierarchy",
                "set_component",
                "load_scene",
                "save_scene",
                "undo",
                "redo",
                "generate_level",
            ],
            Self::Script => &[
                "query_entities",
                "get_component",
                "get_logs",
                "screenshot",
                "write_script",
                "reload_script",
                "list_resources",
                "create_resource",
                "restart_resource",
                "step",
            ],
            Self::Art => &[
                "query_entities",
                "get_component",
                "get_logs",
                "screenshot",
                "set_component",
                "sprite_create",
                "sprite_draw",
                "sprite_recolor",
                "sprite_preview",
                "anim_add_frame",
                "anim_set_timing",
                "anim_generate",
            ],
            Self::Qa => &[
                "system_list",
                "tick_threads",
                "session_record",
                "session_stop",
                "session_replay",
                "query_entities",
                "get_component",
                "get_logs",
                "screenshot",
                "run",
                "pause",
                "step",
            ],
            Self::Economy => &[
                "query_entities",
                "get_component",
                "get_logs",
                "screenshot",
                "set_component",
                "balance_game",
            ],
            Self::Translation => &["list_translations", "set_translation", "get_logs"],
        }
    }

    /// `true` si l'outil `tool` est permis à ce rôle.
    #[must_use]
    pub fn allows(self, tool: &str) -> bool {
        self.allowed_tools().contains(&tool)
    }

    /// Garde parmi `available` les outils de ce rôle.
    #[must_use]
    pub fn filter_tools(self, available: &[ToolSpec]) -> Vec<ToolSpec> {
        available
            .iter()
            .filter(|t| self.allows(&t.name))
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles_round_trip_and_qa_is_read_only() {
        for role in AgentRole::ALL {
            assert_eq!(AgentRole::parse(role.as_str()).unwrap(), role);
            assert!(!role.instructions().is_empty());
        }
        assert!(!AgentRole::Qa.allows("create_entity"));
        assert!(AgentRole::Qa.allows("step"));
        assert!(
            AgentRole::parse("chef")
                .unwrap_err()
                .contains("level_design")
        );
    }
}
