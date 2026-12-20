//! Commandes texte du panneau d'admin en jeu (et de la console du serveur) :
//!
//! ```text
//! /kick NOM [raison]
//! /ban NOM [durée] [raison]      durée : 30s, 10m, 2h, 7j (absente = définitif)
//! /unban NOM
//! /mute NOM [durée] [raison]
//! /unmute NOM
//! /rollback NOM DURÉE            remet l'état du joueur d'il y a DURÉE (ex. 5m)
//! /announce MESSAGE
//! ```
//!
//! Chaque commande devient l'appel d'un outil `admin_*` : mêmes règles et même journal que
//! l'IA (MCP) et la console web.

use serde_json::{Map, Value, json};

/// Commande analysée : outil `admin_*` + arguments JSON.
#[derive(Debug, Clone, PartialEq)]
pub struct AdminCommand {
    /// Outil (`admin_kick`…).
    pub tool: &'static str,
    /// Arguments.
    pub args: Map<String, Value>,
}

/// Aide affichée pour une commande inconnue.
pub const COMMAND_HELP: &str = "/kick NOM [raison], /ban NOM [durée] [raison], /unban NOM, \
    /mute NOM [durée] [raison], /unmute NOM, /rollback NOM DURÉE, /announce MESSAGE \
    (durées : 30s, 10m, 2h, 7j)";

/// Lit une durée `30s`, `10m`, `2h`, `7j` / `7d` (secondes). `None` si ce n'en est pas une.
#[must_use]
pub fn parse_duration(text: &str) -> Option<i64> {
    let text = text.trim();
    let split = text.find(|c: char| !c.is_ascii_digit())?;
    let (num, unit) = text.split_at(split);
    let n: i64 = num.parse().ok()?;
    let factor = match unit {
        "s" => 1,
        "m" | "min" => 60,
        "h" => 3600,
        "j" | "d" => 86_400,
        _ => return None,
    };
    n.checked_mul(factor).filter(|s| *s > 0)
}

impl AdminCommand {
    /// Analyse une ligne. Erreur lisible sinon.
    ///
    /// # Errors
    /// Commande inconnue ou argument manquant (message qui liste les commandes).
    pub fn parse(line: &str) -> Result<Self, String> {
        let line = line.trim();
        let line = line.strip_prefix('/').unwrap_or(line);
        let mut words = line.split_whitespace();
        let verb = words.next().unwrap_or_default().to_lowercase();
        let rest: Vec<&str> = words.collect();
        let need_player = || {
            rest.first()
                .map(|s| (*s).to_owned())
                .ok_or_else(|| format!("/{verb} : nom du joueur manquant ; {COMMAND_HELP}"))
        };
        let mut args = Map::new();
        let tool = match verb.as_str() {
            "kick" => {
                args.insert("player".into(), json!(need_player()?));
                args.insert("reason".into(), json!(rest[1..].join(" ")));
                "admin_kick"
            }
            "ban" | "mute" => {
                args.insert("player".into(), json!(need_player()?));
                let mut reason_from = 1;
                if let Some(seconds) = rest.get(1).and_then(|d| parse_duration(d)) {
                    args.insert("seconds".into(), json!(seconds));
                    reason_from = 2;
                }
                args.insert(
                    "reason".into(),
                    json!(rest.get(reason_from..).unwrap_or_default().join(" ")),
                );
                if verb == "ban" {
                    "admin_ban"
                } else {
                    "admin_mute"
                }
            }
            "unban" | "unmute" => {
                args.insert("player".into(), json!(need_player()?));
                if verb == "unban" {
                    "admin_unban"
                } else {
                    "admin_unmute"
                }
            }
            "rollback" => {
                args.insert("player".into(), json!(need_player()?));
                let seconds = rest.get(1).and_then(|d| parse_duration(d)).ok_or_else(|| {
                    format!(
                        "/rollback : durée manquante ou invalide (ex. /rollback {} 5m)",
                        rest[0]
                    )
                })?;
                args.insert("seconds_ago".into(), json!(seconds));
                "admin_rollback"
            }
            "announce" | "annonce" => {
                if rest.is_empty() {
                    return Err("/announce : message manquant".into());
                }
                args.insert("message".into(), json!(rest.join(" ")));
                "admin_announce"
            }
            other => {
                return Err(format!(
                    "commande « /{other} » inconnue ; commandes : {COMMAND_HELP}"
                ));
            }
        };
        Ok(Self { tool, args })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_commands() {
        let c = AdminCommand::parse("/ban bot_0003 2h vitesse anormale").unwrap();
        assert_eq!(c.tool, "admin_ban");
        assert_eq!(c.args["seconds"], 7200);
        assert_eq!(c.args["reason"], "vitesse anormale");
        let c = AdminCommand::parse("/ban bot_0003 triche").unwrap();
        assert!(!c.args.contains_key("seconds"));
        assert_eq!(c.args["reason"], "triche");
        let c = AdminCommand::parse("/rollback Bob 5m").unwrap();
        assert_eq!(c.args["seconds_ago"], 300);
        assert!(AdminCommand::parse("/rollback Bob").is_err());
        assert!(AdminCommand::parse("/fly").unwrap_err().contains("/kick"));
        assert_eq!(parse_duration("7j"), Some(604_800));
        assert_eq!(parse_duration("abc"), None);
    }
}
