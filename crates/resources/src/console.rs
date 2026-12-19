//! Commandes texte de la console (`restart inventaire`, `list`…).

use se_script::ScriptHost;

use crate::{ResourceManager, ResourceState};

/// Aide affichée par la commande `help`.
pub const CONSOLE_HELP: &str = "commandes : list | start <ressource> | stop <ressource> | \
restart <ressource> | ensure <ressource> | refresh | help";

/// Commande de console sur les ressources.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConsoleCommand {
    /// Liste les ressources et leur état.
    List,
    /// Démarre une ressource (et ses dépendances).
    Start(String),
    /// Arrête une ressource (et celles qui en dépendent).
    Stop(String),
    /// Recharge une ressource à chaud.
    Restart(String),
    /// Démarre si arrêtée, sinon redémarre.
    Ensure(String),
    /// Relit le dossier des ressources.
    Refresh,
    /// Aide.
    Help,
}

impl ConsoleCommand {
    /// Interprète une ligne. Les espaces en trop sont ignorés.
    ///
    /// # Errors
    /// Message lisible avec l'aide si la commande est inconnue ou incomplète.
    pub fn parse(line: &str) -> Result<Self, String> {
        let mut words = line.split_whitespace();
        let verb = words.next().unwrap_or_default();
        let arg = words.next().map(str::to_owned);
        if words.next().is_some() {
            return Err(format!("trop d'arguments dans « {line} » ; {CONSOLE_HELP}"));
        }
        let need = |arg: Option<String>| {
            arg.ok_or_else(|| format!("« {verb} » attend un nom de ressource ; {CONSOLE_HELP}"))
        };
        match verb {
            "list" => Ok(Self::List),
            "refresh" => Ok(Self::Refresh),
            "help" | "" => Ok(Self::Help),
            "start" => Ok(Self::Start(need(arg)?)),
            "stop" => Ok(Self::Stop(need(arg)?)),
            "restart" => Ok(Self::Restart(need(arg)?)),
            "ensure" => Ok(Self::Ensure(need(arg)?)),
            other => Err(format!("commande « {other} » inconnue ; {CONSOLE_HELP}")),
        }
    }

    /// Exécute la commande. Renvoie le texte à afficher.
    ///
    /// # Errors
    /// Message lisible (ressource inconnue, dépendance absente…).
    pub fn execute(
        &self,
        manager: &mut ResourceManager,
        host: &mut ScriptHost,
    ) -> Result<String, String> {
        let text = |e: crate::ResourceError| e.to_string();
        match self {
            Self::Help => Ok(CONSOLE_HELP.to_owned()),
            Self::Refresh => {
                manager.refresh().map_err(text)?;
                Ok(format!("{} ressource(s) connue(s)", manager.list().len()))
            }
            Self::List => {
                let list = manager.list();
                if list.is_empty() {
                    return Ok(format!(
                        "aucune ressource dans « {} »",
                        manager.root().display()
                    ));
                }
                Ok(list
                    .iter()
                    .map(|r| {
                        let state = match r.state {
                            ResourceState::Started => "démarrée",
                            ResourceState::Stopped => "arrêtée",
                            ResourceState::Broken => "invalide",
                        };
                        let mut line = format!("{} [{state}] v{}", r.name, r.resource_version);
                        if let Some(e) = &r.error {
                            line.push_str(&format!(" — {e}"));
                        }
                        line
                    })
                    .collect::<Vec<_>>()
                    .join("\n"))
            }
            Self::Start(name) => manager
                .start(name, host)
                .map(|r| r.summary("démarrée"))
                .map_err(text),
            Self::Restart(name) => manager
                .restart(name, host)
                .map(|r| r.summary("redémarrée"))
                .map_err(text),
            Self::Ensure(name) => {
                let started = manager.state(name) == Some(ResourceState::Started);
                if started {
                    manager.restart(name, host).map(|r| r.summary("redémarrée"))
                } else {
                    manager.start(name, host).map(|r| r.summary("démarrée"))
                }
                .map_err(text)
            }
            Self::Stop(name) => manager
                .stop(name, host)
                .map(|stopped| {
                    if stopped.is_empty() {
                        format!("ressource « {name} » déjà arrêtée")
                    } else {
                        format!("ressource(s) arrêtée(s) : {}", stopped.join(", "))
                    }
                })
                .map_err(text),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_commands() {
        assert_eq!(
            ConsoleCommand::parse("  restart   inventaire "),
            Ok(ConsoleCommand::Restart("inventaire".into()))
        );
        assert_eq!(ConsoleCommand::parse("list"), Ok(ConsoleCommand::List));
        assert!(
            ConsoleCommand::parse("restart")
                .unwrap_err()
                .contains("attend")
        );
        assert!(
            ConsoleCommand::parse("boom x")
                .unwrap_err()
                .contains("inconnue")
        );
        assert!(ConsoleCommand::parse("stop a b").is_err());
    }
}
