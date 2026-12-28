//! Outils MCP d'administration (phase 39). Ils sont exécutés par le serveur de jeu
//! (`crates/server/src/admin.rs`) ; la console web et le panneau en jeu appellent les mêmes
//! outils, avec les mêmes messages d'erreur et le même journal.

use se_mcp::{Permission, ToolDef, ToolHints};
use serde_json::{Value, json};

use crate::roles::AdminPermission;

fn object(properties: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": properties, "required": required })
}

fn player() -> Value {
    json!({ "type": "string", "description": "nom du joueur ou du bot (insensible à la casse), ou son ID d'entité" })
}

/// Outils d'administration.
#[must_use]
pub fn admin_tool_defs() -> Vec<ToolDef> {
    vec![
        ToolDef {
            name: "admin_find_player",
            description: "Trouve des joueurs (bots compris) : par morceau de nom (`query`), ou près d'une position (`near` [x, y], `radius` m, défaut 20). Renvoie nom, ID, bot, position, inventaire (composant Data), sanctions actives. Sert à identifier « le joueur qui… » avant d'agir.",
            schema: object(
                json!({
                    "query": { "type": "string" },
                    "near": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 },
                    "radius": { "type": "number", "minimum": 0 }
                }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "admin_kick",
            description: "Expulse un joueur (il peut revenir). Un bot est retiré. `reason` est montrée au joueur et gardée au journal.",
            schema: object(
                json!({ "player": player(), "reason": { "type": "string" } }),
                &["player"],
            ),
            permission: Permission::Run,
            hints: ToolHints::DESTROY.online(),
        },
        ToolDef {
            name: "admin_ban",
            description: "Bannit un joueur : expulsé tout de suite, connexion refusée ensuite (par nom ET par jeton de session). `seconds` absent = définitif. Écrit dans sanctions.json, alerte Discord. Annulable par admin_unban.",
            schema: object(
                json!({
                    "player": player(),
                    "reason": { "type": "string" },
                    "seconds": { "type": "integer", "minimum": 1 }
                }),
                &["player"],
            ),
            permission: Permission::Run,
            hints: ToolHints::OVERWRITE.online(),
        },
        ToolDef {
            name: "admin_unban",
            description: "Lève le ban d'un joueur (nom exact tel que listé par admin_sanctions).",
            schema: object(json!({ "player": { "type": "string" } }), &["player"]),
            permission: Permission::Run,
            hints: ToolHints::SET.online(),
        },
        ToolDef {
            name: "admin_mute",
            description: "Rend un joueur muet dans le chat (`seconds` absent = définitif). Le joueur est prévenu.",
            schema: object(
                json!({
                    "player": player(),
                    "reason": { "type": "string" },
                    "seconds": { "type": "integer", "minimum": 1 }
                }),
                &["player"],
            ),
            permission: Permission::Run,
            hints: ToolHints::SET.online(),
        },
        ToolDef {
            name: "admin_unmute",
            description: "Rend la parole à un joueur.",
            schema: object(json!({ "player": { "type": "string" } }), &["player"]),
            permission: Permission::Run,
            hints: ToolHints::SET.online(),
        },
        ToolDef {
            name: "admin_rollback",
            description: "Remet un joueur en ligne dans l'état enregistré il y a `seconds_ago` secondes (ou à l'heure Unix `at`) : position, inventaire (Data), stats — tous ses composants enregistrés. Passe par des commandes SetComponent (journal, annulable). Voir admin_player_history pour les points disponibles.",
            schema: object(
                json!({
                    "player": player(),
                    "seconds_ago": { "type": "integer", "minimum": 0 },
                    "at": { "type": "integer" }
                }),
                &["player"],
            ),
            permission: Permission::Run,
            hints: ToolHints::DESTROY.online(),
        },
        ToolDef {
            name: "admin_player_history",
            description: "États enregistrés d'un joueur (pour choisir un rollback) : heure, il y a combien de secondes, tick, et ce qui a changé par rapport à l'état précédent. `full: true` donne tous les composants.",
            schema: object(
                json!({ "player": player(), "full": { "type": "boolean" } }),
                &["player"],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "admin_connect_token",
            description: "Mode sécurisé (`secure = true`) : émet un jeton de connexion signé par la clé du serveur, valable 5 min, pour UN joueur. `transport` : `webtransport` (défaut) ou `websocket` pour un joueur navigateur (Toile), `udp` pour un client PC. `address` (« ip:port ») : l'adresse que joindra le joueur, si le serveur en a plusieurs. Renvoie `token` (hexadécimal) et, pour le navigateur, `page_query` (`wt_token=…&cert=…` ou `ws_token=…`) à ajouter à l'adresse de la page. Appelé par le service de connexion du jeu (rôle `login`) après avoir identifié le joueur.",
            schema: object(
                json!({
                    "transport": { "type": "string", "enum": ["webtransport", "websocket", "udp"] },
                    "address": { "type": "string" },
                    "client_id": { "type": "integer", "description": "Identifiant du joueur (défaut : tiré au hasard)", "minimum": 1 }
                }),
                &[],
            ),
            permission: Permission::Run,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "admin_announce",
            description: "Annonce à tous les joueurs connectés (bandeau à l'écran).",
            schema: object(
                json!({ "message": { "type": "string", "minLength": 1 } }),
                &["message"],
            ),
            permission: Permission::Run,
            hints: ToolHints::CHANGE.online(),
        },
        ToolDef {
            name: "admin_sanctions",
            description: "Bans et mutes en cours : joueur, raison, auteur, début, fin (ou définitif), temps restant.",
            schema: object(json!({}), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "admin_alerts",
            description: "Alertes récentes (bans, serveur lent, triche détectée…) et si elles sont parties vers Discord.",
            schema: object(json!({ "limit": { "type": "integer", "minimum": 1 } }), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        // Phase 41 : anti-triche, modération, RGPD.
        ToolDef {
            name: "anticheat_reports",
            description: "Détections de l'anti-triche (vitesse, téléportation, hors du monde, or ou objets gagnés trop vite, stats impossibles, actions trop rapides, rafales d'entrées, paquets falsifiés, spam, chat toxique, jetons d'admin faux) : joueur, type, explication, valeur, seuil. `player` filtre ; `kind` filtre par type. Les bans automatiques (après 3 avertissements par défaut) y sont signalés.",
            schema: object(
                json!({
                    "player": { "type": "string" },
                    "kind": { "type": "string" },
                    "limit": { "type": "integer", "minimum": 1 }
                }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "moderation_queue",
            description: "Messages du chat à examiner : refusés par le filtre (insultes, liens) ou douteux (moqueries, cris, arnaques possibles). Pour chacun : id, joueur, texte, raison. À trancher avec moderation_decide.",
            schema: object(json!({ "limit": { "type": "integer", "minimum": 1 } }), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ.online(),
        },
        ToolDef {
            name: "moderation_decide",
            description: "Tranche un message de moderation_queue : `action` = ignore (rien), warn (le joueur est averti), mute (muet `seconds`, défaut 600), ban (banni `seconds`, absent = définitif). `reason` est montrée au joueur.",
            schema: object(
                json!({
                    "id": { "type": "integer" },
                    "action": { "type": "string", "enum": ["ignore", "warn", "mute", "ban"] },
                    "reason": { "type": "string" },
                    "seconds": { "type": "integer", "minimum": 1 }
                }),
                &["id", "action"],
            ),
            permission: Permission::Run,
            hints: ToolHints::DESTROY.online(),
        },
        ToolDef {
            name: "list_reports",
            description: "Signalements envoyés par les joueurs (auteur, joueur signalé, raison, ses derniers messages pour le contexte). `pending: false` inclut ceux déjà traités.",
            schema: object(json!({ "pending": { "type": "boolean" } }), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ.online(),
        },
        ToolDef {
            name: "resolve_report",
            description: "Clôt un signalement avec une décision écrite (ex. « mute 10 min », « rien à reprocher »). Appliquer la sanction elle-même avec admin_mute / admin_ban.",
            schema: object(
                json!({ "id": { "type": "integer" }, "decision": { "type": "string" } }),
                &["id", "decision"],
            ),
            permission: Permission::Run,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "gdpr_export_player",
            description: "RGPD, droit d'accès : toutes les données gardées sur un joueur (compte en base, position, sanctions, historique d'états, messages du chat, signalements faits et reçus, détections de l'anti-triche) en un JSON, aussi écrit dans <save-dir>/admin/exports/.",
            schema: object(json!({ "player": { "type": "string" } }), &["player"]),
            permission: Permission::Read,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "gdpr_delete_player",
            description: "RGPD, droit à l'effacement : supprime le compte d'un joueur (base de données, historique, messages, détections) et le déconnecte. Les bans en cours sont gardés sous un pseudonyme (intérêt légitime : empêcher le retour d'un tricheur). Irréversible : `confirm: true` obligatoire.",
            schema: object(
                json!({ "player": { "type": "string" }, "confirm": { "type": "boolean" } }),
                &["player", "confirm"],
            ),
            permission: Permission::Run,
            hints: ToolHints::OVERWRITE.online(),
        },
    ]
}

/// `true` si `tool` est un outil d'administration.
#[must_use]
pub fn is_admin_tool(tool: &str) -> bool {
    admin_tool_defs().iter().any(|d| d.name == tool)
}

/// Permission d'administration nécessaire pour un outil (console web, panneau en jeu).
#[must_use]
pub fn permission_of(tool: &str) -> Option<AdminPermission> {
    Some(match tool {
        "admin_find_player" | "admin_player_history" | "admin_sanctions" | "admin_alerts" => {
            AdminPermission::View
        }
        "admin_kick" => AdminPermission::Kick,
        "admin_ban" | "admin_unban" => AdminPermission::Ban,
        "admin_mute" | "admin_unmute" => AdminPermission::Mute,
        "admin_rollback" => AdminPermission::Rollback,
        "admin_announce" => AdminPermission::Announce,
        "anticheat_reports" | "moderation_queue" | "list_reports" => AdminPermission::View,
        "moderation_decide" | "resolve_report" => AdminPermission::Mute,
        "gdpr_export_player" | "gdpr_delete_player" => AdminPermission::Privacy,
        "admin_connect_token" => AdminPermission::Connect,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_has_a_permission() {
        for def in admin_tool_defs() {
            assert!(permission_of(def.name).is_some(), "{}", def.name);
        }
    }
}
