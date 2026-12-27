//! Outils MCP du gameplay (`se_gameplay`) : chaque service (inventaire, économie, quêtes…)
//! devient un outil, avec le même schéma qu'en Luau. Les actions qui modifient le monde
//! passent par `se_command` : annulables et notées dans le journal IA.

use std::sync::OnceLock;

use se_command::Command;
use se_gameplay::{ServiceDef, ServiceKind, find_service, publish, run_for_command, services};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, json_text};
use crate::{Permission, ToolDef, ToolHints};

/// Annotations des services qui écrivent. Un service absent est annoncé comme le plus risqué :
/// le test `every_writing_service_is_annotated` demande de l'ajouter ici.
const WRITES: &[(ToolHints, &[&str])] = &[
    (
        ToolHints::SET,
        &[
            "crowd_alarm",
            "crowd_join",
            "crowd_leave",
            "crowd_style",
            "crowd_take_cover",
            "dialogue_end",
            "dialogue_start",
            "director_set",
            "dispatch_accept",
            "dispatch_close",
            "estate_create",
            "estate_enter",
            "estate_give_key",
            "estate_lock",
            "estate_sell",
            "inventory_open",
            "job_join",
            "job_leave",
            "life_make_object",
            "life_set_autonomy",
            "life_spawn",
            "life_stop",
            "lives_repair",
            "lives_settle",
            "lives_tie",
            "medic_revive",
            "mmo_set_class",
            "npc_observe",
            "npc_set_var",
            "npc_spawn",
            "party_join",
            "phone_give",
            "plants_extinguish",
            "plants_set",
            "police_arrest",
            "police_release",
            "quest_accept",
            "quest_set_flag",
            "season_set",
            "shop_open",
            "survival_revive",
            "survival_set_time",
            "survival_spawn_player",
            "trees_change",
        ],
    ),
    (
        ToolHints::CHANGE,
        &[
            "animals_add",
            "animals_scene",
            "auction_buy",
            "auction_list",
            "craft_start",
            "crowd_exit",
            "crowd_fill",
            "crowd_group",
            "crowd_queue",
            "crowd_serve",
            "crowd_venue",
            "dialogue_choose",
            "director_trigger",
            "dungeon_enter",
            "estate_buy",
            "events_emit",
            "inventory_give",
            "inventory_move",
            "inventory_transfer",
            "life_add_moodlet",
            "life_do",
            "life_interact",
            "lives_alert",
            "lives_place",
            "lives_report",
            "lives_tell",
            "lives_town",
            "medic_heal",
            "mmo_heal",
            "mmo_taunt",
            "npc_place",
            "npc_remember",
            "npc_say",
            "npc_spawn_many",
            "npc_talk",
            "party_create",
            "phone_emergency",
            "phone_sms",
            "plants_create",
            "plants_ignite",
            "plants_water",
            "quest_progress",
            "quest_turn_in",
            "shop_buy",
            "shop_sell",
            "skill_add_xp",
            "survival_eat",
            "survival_gather",
            "survival_place",
            "survival_plant",
            "survival_water",
            "trade_exchange",
            "trees_forest",
            "trees_grow",
            "wallet_grant",
            "wallet_pay",
        ],
    ),
    (
        ToolHints::OVERWRITE,
        &[
            "animals_hunt",
            "auction_cancel",
            "craft_cancel",
            "data_define_dialogue",
            "data_define_item",
            "data_define_job",
            "data_define_quest",
            "data_define_recipe",
            "data_define_skill",
            "data_load",
            "dungeon_leave",
            "lives_end_alert",
            "party_leave",
            "plants_burn",
            "plants_cut",
            "plants_harvest",
            "plants_sow",
            "quest_abandon",
            "season_stop",
            "survival_harvest",
            "trees_shake",
        ],
    ),
    (
        ToolHints::DESTROY,
        &[
            "inventory_take",
            "mmo_attack",
            "police_fine",
            "season_skip",
            "survival_attack",
            "trees_fell",
            "trees_saw",
            "trees_strike",
            "wallet_burn",
        ],
    ),
];

fn hints(service: &ServiceDef) -> ToolHints {
    if service.kind == ServiceKind::Read {
        return ToolHints::READ;
    }
    WRITES
        .iter()
        .find(|(_, tools)| tools.contains(&service.tool))
        .map_or(ToolHints::DESTROY, |(hints, _)| *hints)
}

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
                hints: hints(&s),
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
                    match tool {
                        "lives_town" => self.add_town_models(&mut command),
                        "crowd_venue" => self.add_cube(&mut command),
                        "crowd_fill" => {
                            crate::crowd::bring_model(self.assets_root, se_gameplay::CROWD_MODEL)?;
                        }
                        _ => {}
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

    /// Un lieu se construit avec un cube, écrit dans le projet s'il manque.
    fn add_cube(&self, command: &mut Command) {
        if let Command::Batch { commands, .. } = command {
            commands.splice(0..0, crate::nav_levels::cube_if_missing(self.assets_root));
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_writing_service_is_annotated() {
        let listed: Vec<&str> = WRITES.iter().flat_map(|(_, t)| t.iter().copied()).collect();
        let mut writing: Vec<&str> = services()
            .iter()
            .filter(|s| s.kind != ServiceKind::Read)
            .map(|s| s.tool)
            .collect();
        for tool in &writing {
            assert!(listed.contains(tool), "« {tool} » manque dans WRITES");
        }
        writing.sort_unstable();
        let mut listed = listed;
        listed.sort_unstable();
        assert_eq!(listed, writing, "service inconnu ou en double dans WRITES");
    }
}
