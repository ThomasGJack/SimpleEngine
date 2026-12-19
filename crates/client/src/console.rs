//! Console texte du moteur (entrée standard) : `restart <ressource>`, `list`, `stop`…

use std::sync::mpsc::{Receiver, channel};

use se_core::Engine;
use se_resources::{ConsoleCommand, ResourceManager};
use se_script::ScriptHost;

/// Lit l'entrée standard sur un fil et exécute les commandes sur le fil du moteur.
pub struct Console {
    lines: Receiver<String>,
}

impl Console {
    /// Démarre la lecture de l'entrée standard.
    #[must_use]
    pub fn spawn() -> Self {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let stdin = std::io::stdin();
            let mut line = String::new();
            while stdin.read_line(&mut line).is_ok_and(|n| n > 0) {
                if tx.send(std::mem::take(&mut line)).is_err() {
                    break;
                }
            }
        });
        Self { lines: rx }
    }

    /// Exécute les commandes en attente. Renvoie les textes à afficher.
    pub fn pump(&self, engine: &mut Engine) -> Vec<String> {
        let mut out = Vec::new();
        while let Ok(line) = self.lines.try_recv() {
            if line.trim().is_empty() {
                continue;
            }
            out.push(execute_line(engine, &line));
        }
        out
    }
}

/// Exécute une ligne de console sur le moteur (ressources et scripts empruntés le temps de
/// l'appel). Renvoie le texte à afficher, erreurs comprises.
pub fn execute_line(engine: &mut Engine, line: &str) -> String {
    let command = match ConsoleCommand::parse(line) {
        Ok(c) => c,
        Err(e) => return e,
    };
    let world = &mut engine.world;
    let Some(mut manager) = world.remove_non_send::<ResourceManager>() else {
        return "ressources désactivées : lancez le moteur avec --resources DOSSIER".to_owned();
    };
    let Some(mut host) = world.remove_non_send::<ScriptHost>() else {
        world.insert_non_send(manager);
        return "scripts désactivés".to_owned();
    };
    let text = match command.execute(&mut manager, &mut host) {
        Ok(t) => t,
        Err(e) => format!("erreur : {e}"),
    };
    world.insert_non_send(host);
    world.insert_non_send(manager);
    text
}
