//! Phase 136 : messages `net.*` entre les scripts du serveur et ceux des joueurs.

use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

use bevy_ecs::world::World;
use se_command::{EntityId, entity_by_id};
use se_net::{NetServer, Player, clean_line};
use se_script::{LogLevel, ScriptHost};
use se_script_api::NetOutbox;
use se_script_api::net::{MAX_MESSAGES_PER_TICK, SCRIPT_ERROR_KIND, SCRIPT_MESSAGE_KIND};
use serde::Deserialize;

/// Remet aux scripts (`net.on`) les messages des joueurs. L'expéditeur est celui de la
/// connexion ; au-delà de [`MAX_MESSAGES_PER_TICK`] par joueur, les messages sont ignorés.
pub fn receive(net: &mut NetServer, world: &mut World) {
    let mut counts: BTreeMap<u64, usize> = BTreeMap::new();
    for message in net.drain_extensions_of(SCRIPT_MESSAGE_KIND) {
        let count = counts.entry(message.client_id).or_default();
        *count += 1;
        if *count > MAX_MESSAGES_PER_TICK {
            if *count == MAX_MESSAGES_PER_TICK + 1 {
                eprintln!(
                    "joueur {} : plus de {MAX_MESSAGES_PER_TICK} messages de script en un \
                     tick, la suite est ignorée",
                    message.net_id
                );
            }
            continue;
        }
        let from = net
            .entity_of(message.net_id)
            .and_then(|e| world.get::<EntityId>(e).copied());
        // Joueur déjà parti : personne à qui attribuer la demande.
        if from.is_none() {
            continue;
        }
        if let Err(e) = se_script_api::receive(world, &message.payload, from) {
            eprintln!("joueur {} : {e}", message.net_id);
        }
    }
}

/// La même erreur, chez un ou plusieurs joueurs, n'est redite qu'après ce délai.
const SAME_ERROR_EVERY: Duration = Duration::from_secs(60);
/// Erreurs différentes montrées pendant ce délai : un joueur ne noie pas le journal.
const MAX_ERRORS: usize = 50;
/// Longueur gardée d'un message et d'un nom de fichier (caractères).
const MAX_ERROR_TEXT: usize = 400;
const MAX_ERROR_FILE: usize = 120;

#[derive(Deserialize)]
struct ClientError {
    file: String,
    #[serde(default)]
    line: Option<u32>,
    message: String,
}

/// Erreurs des scripts `client/`, dites par les joueurs : elles rejoignent le journal du serveur
/// (console, `get_logs`), sinon le créateur ne sait pas pourquoi son script ne fait rien.
#[derive(Default)]
pub struct ClientErrors {
    shown: VecDeque<(Instant, String)>,
}

impl ClientErrors {
    /// Relève les erreurs reçues.
    pub fn receive(&mut self, net: &mut NetServer, world: &mut World) {
        let messages = net.drain_extensions_of(SCRIPT_ERROR_KIND);
        if messages.is_empty() {
            return;
        }
        let now = Instant::now();
        while self
            .shown
            .front()
            .is_some_and(|(at, _)| now.duration_since(*at) > SAME_ERROR_EVERY)
        {
            self.shown.pop_front();
        }
        for message in messages {
            let Ok(error) = serde_json::from_value::<ClientError>(message.payload) else {
                continue;
            };
            let file = clean_line(&error.file, MAX_ERROR_FILE);
            let text = clean_line(&error.message, MAX_ERROR_TEXT);
            let key = format!("{file}:{:?}:{text}", error.line);
            if self.shown.len() >= MAX_ERRORS || self.shown.iter().any(|(_, k)| *k == key) {
                continue;
            }
            self.shown.push_back((now, key));
            let who = net
                .entity_of(message.net_id)
                .and_then(|e| world.get::<Player>(e))
                .map_or_else(|| "un joueur".to_owned(), |p| p.name.clone());
            let text = format!("chez {who} : {text}");
            match world.get_non_send_mut::<ScriptHost>() {
                // Écrite avec le reste du journal des scripts ([`ScriptConsole`]).
                Some(mut host) => host.logs.push(LogLevel::Error, &file, error.line, text),
                None => eprintln!("[erreur] {file} : {text}"),
            }
        }
    }
}

/// Lignes de scripts écrites par seconde dans la console du serveur.
const LINES_PER_SECOND: usize = 20;

/// Journal des scripts du serveur (`log.*`, `print`, erreurs Luau) écrit dans la console, comme
/// chez le joueur : un script en erreur ne reste pas muet. Une ligne répétée à chaque tick n'est
/// écrite qu'une fois par minute, et le reste de `get_logs` n'est pas concerné.
#[derive(Default)]
pub struct ScriptConsole {
    /// Dernier message déjà vu.
    shown: u64,
    /// Lignes écrites récemment, pour ne pas les redire.
    recent: VecDeque<(Instant, String)>,
    /// Seconde en cours : son début, les lignes écrites et celles laissées de côté.
    second: Option<Instant>,
    written: usize,
    skipped: usize,
}

impl ScriptConsole {
    /// Nouvelles lignes à écrire à l'instant `now`, avec leur niveau.
    pub fn take(&mut self, world: &World, now: Instant) -> Vec<(LogLevel, String)> {
        let mut out = Vec::new();
        if self
            .second
            .is_none_or(|start| now.duration_since(start) >= Duration::from_secs(1))
        {
            self.second = Some(now);
            self.written = 0;
            let skipped = std::mem::take(&mut self.skipped);
            if skipped > 0 {
                let text = format!(
                    "[scripts] {skipped} ligne(s) de plus, à lire dans get_logs (MCP) : la \
                     console en montre {LINES_PER_SECOND} par seconde"
                );
                out.push((LogLevel::Warn, text));
            }
        }
        while self
            .recent
            .front()
            .is_some_and(|(at, _)| now.duration_since(*at) > SAME_ERROR_EVERY)
        {
            self.recent.pop_front();
        }
        let Some(host) = world.get_non_send::<ScriptHost>() else {
            return out;
        };
        for log in host.logs.since(self.shown) {
            self.shown = log.seq;
            let line = log.to_string();
            // `log.info` est voulu : seules les erreurs et les avertissements se répètent seuls.
            let repeats = log.level != LogLevel::Info;
            if repeats && self.recent.iter().any(|(_, l)| *l == line) {
                continue;
            }
            if self.written >= LINES_PER_SECOND {
                self.skipped += 1;
                continue;
            }
            self.written += 1;
            if repeats {
                self.recent.push_back((now, line.clone()));
            }
            out.push((log.level, line));
        }
        out
    }

    /// Écrit les nouvelles lignes : erreurs et avertissements sur la sortie d'erreur.
    pub fn print(&mut self, world: &World) {
        use std::io::Write as _;
        for (level, line) in self.take(world, Instant::now()) {
            if level == LogLevel::Info {
                // Sortie fermée (éditeur quitté) : le serveur continue sans console.
                let _ = writeln!(std::io::stdout(), "{line}");
            } else {
                eprintln!("{line}");
            }
        }
    }
}

/// Envoie les messages déposés par les scripts pendant le tick.
pub fn send(net: &mut NetServer, world: &mut World) {
    let messages = match world.get_resource_mut::<NetOutbox>() {
        Some(mut outbox) if !outbox.0.is_empty() => std::mem::take(&mut outbox.0),
        _ => return,
    };
    let mut query = world.query::<&Player>();
    let everyone: Vec<u64> = query.iter(world).map(|p| p.client_id).collect();
    for message in messages {
        match message.to {
            Some(id) => {
                let client = entity_by_id(world, id)
                    .ok()
                    .and_then(|e| world.get::<Player>(e))
                    .map(|p| p.client_id);
                if let Some(client) = client {
                    net.send_extension(client, SCRIPT_MESSAGE_KIND, message.payload);
                }
            }
            None => {
                for client in &everyone {
                    net.send_extension(*client, SCRIPT_MESSAGE_KIND, message.payload.clone());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn world() -> World {
        let mut world = World::new();
        let registry = se_ecs::ComponentRegistry::with_base_components();
        world.insert_non_send(ScriptHost::new("absent", registry).unwrap());
        world
    }

    fn push(world: &mut World, level: LogLevel, text: &str) {
        let mut host = world.get_non_send_mut::<ScriptHost>().unwrap();
        host.logs.push(level, "main.luau", Some(3), text.to_owned());
    }

    #[test]
    fn an_error_at_each_tick_is_written_once() {
        let (mut world, mut console, now) = (world(), ScriptConsole::default(), Instant::now());
        push(&mut world, LogLevel::Info, "partie prête");
        push(&mut world, LogLevel::Error, "composant absent");
        let lines = console.take(&world, now);
        assert_eq!(
            lines,
            [
                (LogLevel::Info, "[info] main.luau:3 : partie prête".into()),
                (
                    LogLevel::Error,
                    "[erreur] main.luau:3 : composant absent".into()
                ),
            ]
        );
        push(&mut world, LogLevel::Error, "composant absent");
        assert!(console.take(&world, now).is_empty());
        push(&mut world, LogLevel::Error, "composant absent");
        let later = now + SAME_ERROR_EVERY + Duration::from_secs(1);
        assert_eq!(console.take(&world, later).len(), 1);
    }

    #[test]
    fn a_talkative_script_does_not_flood_the_console() {
        let (mut world, mut console, now) = (world(), ScriptConsole::default(), Instant::now());
        for i in 0..100 {
            push(&mut world, LogLevel::Info, &format!("ligne {i}"));
        }
        assert_eq!(console.take(&world, now).len(), LINES_PER_SECOND);
        let next = console.take(&world, now + Duration::from_secs(1));
        assert_eq!(next.len(), 1);
        assert!(next[0].1.contains("80 ligne(s) de plus"), "{next:?}");
    }
}
