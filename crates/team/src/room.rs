//! Connexion en direct d'un éditeur : ce qui arrive du serveur, et ce qui part.
//!
//! Deux fils : l'un lit la réponse, qui ne finit jamais, l'autre envoie les demandes dans
//! l'ordre. L'éditeur n'attend ni l'un ni l'autre.

use std::io::{BufRead, BufReader};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::TeamError;
use crate::client::TeamClient;

/// Le serveur parle toutes les dix secondes au plus tard.
const SILENCE: Duration = Duration::from_secs(25);
/// Commandes d'un même envoi.
const LOT: usize = 500;

/// Ce qui arrive du serveur.
#[derive(Debug)]
pub enum LiveEvent {
    /// Message, dans l'ordre.
    Message(Value),
    /// Demande refusée.
    Refused(String),
    /// Connexion perdue : en ouvrir une autre reprend où l'on en était.
    Lost(String),
}

enum Out {
    Edit { first: u64, items: Vec<Value> },
    Post { path: &'static str, body: Value },
    Leave,
}

#[derive(Default)]
struct Key {
    link: Mutex<Option<String>>,
    ready: Condvar,
}

/// Une connexion en direct.
pub struct LiveLink {
    receive: Receiver<LiveEvent>,
    send: Sender<Out>,
    stop: Arc<AtomicBool>,
    heard: Instant,
    lost: bool,
}

/// Ce que l'éditeur ouvre.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Place {
    /// Scène, ou vide pour suivre seulement « Qui fait quoi ».
    pub scene: String,
    /// Salon, numéro et dernier changement reçu, pour reprendre après une coupure.
    pub back: Option<(String, u32, u64)>,
}

fn percent(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'.' | b'-' | b'_' => {
                char::from(b).to_string()
            }
            b => format!("%{b:02X}"),
        })
        .collect()
}

impl LiveLink {
    /// Ouvre une connexion pour le projet `project`. Tout se passe sur d'autres fils ; `client`
    /// se connecte là-bas aussi.
    ///
    /// # Errors
    /// Fil impossible à lancer.
    pub fn open(
        client: impl FnOnce() -> Result<TeamClient, TeamError> + Send + 'static,
        project: &str,
        place: &Place,
    ) -> std::io::Result<Self> {
        let (send_event, receive) = channel();
        let (send, orders) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let mut path = format!("/projects/{project}/live?scene={}", percent(&place.scene));
        if let Some((room, peer, seq)) = &place.back {
            path += &format!("&room={}&peer={peer}&seq={seq}", percent(room));
        }
        let (stopped, base) = (Arc::clone(&stop), format!("/projects/{project}"));
        std::thread::Builder::new()
            .name("se_equipe_direct".into())
            .spawn(move || {
                let lost = |e: String| {
                    let _ = send_event.send(LiveEvent::Lost(e));
                };
                let opened = client().and_then(|c| {
                    let stream = c.open_stream(&path)?;
                    Ok((c, stream))
                });
                let (client, stream) = match opened {
                    Ok(o) => o,
                    Err(e) => return lost(e.to_string()),
                };
                let key = Arc::new(Key::default());
                let their_key = Arc::clone(&key);
                let events = send_event.clone();
                let started = std::thread::Builder::new()
                    .name("se_equipe_envoi".into())
                    .spawn(move || send_all(&client, &base, &orders, &their_key, &events));
                if let Err(e) = started {
                    return lost(e.to_string());
                }
                for line in BufReader::with_capacity(64 << 10, stream).lines() {
                    if stopped.load(Ordering::Relaxed) {
                        break;
                    }
                    let message = match line {
                        Ok(l) => serde_json::from_str::<Value>(&l),
                        Err(e) => return lost(format!("connexion en direct perdue : {e}")),
                    };
                    let Ok(message) = message else {
                        return lost("réponse du serveur illisible".to_owned());
                    };
                    if message["t"] == "hello" {
                        *key.link.lock().unwrap_or_else(PoisonError::into_inner) =
                            message["link"].as_str().map(str::to_owned);
                        key.ready.notify_all();
                    }
                    if send_event.send(LiveEvent::Message(message)).is_err() {
                        break;
                    }
                }
                lost("connexion en direct fermée par le serveur".to_owned());
            })?;
        Ok(Self {
            receive,
            send,
            stop,
            heard: Instant::now(),
            lost: false,
        })
    }

    /// Message suivant, s'il y en a un.
    pub fn poll(&mut self) -> Option<LiveEvent> {
        if self.lost {
            return None;
        }
        let event = match self.receive.try_recv() {
            Ok(e) => e,
            Err(TryRecvError::Empty) if self.heard.elapsed() < SILENCE => return None,
            Err(TryRecvError::Empty) => LiveEvent::Lost("le serveur ne répond plus".to_owned()),
            Err(TryRecvError::Disconnected) => LiveEvent::Lost("connexion perdue".to_owned()),
        };
        self.heard = Instant::now();
        self.lost = matches!(event, LiveEvent::Lost(_));
        Some(event)
    }

    /// Envoie des commandes ; `first` : place de la première dans tout ce qu'on a envoyé.
    /// Chaque élément : `{ "ai": bool, "command": … }`.
    pub fn edit(&self, first: u64, items: Vec<Value>) {
        let _ = self.send.send(Out::Edit { first, items });
    }

    /// Donne la scène, à la place `seq` de l'ordre. `file` : empreinte du fichier d'où elle
    /// vient.
    pub fn scene(&self, seq: u64, unsaved: bool, file: &str, entities: Value) {
        let body = json!({ "seq": seq, "unsaved": unsaved, "file": file, "entities": entities });
        self.post("live/scene", body);
    }

    /// Montre aux autres l'objet sélectionné.
    pub fn select(&self, selected: Option<u64>) {
        self.post("live/select", json!({ "selected": selected }));
    }

    /// Demande l'enregistrement de la scène.
    pub fn save(&self) {
        self.post("live/save", json!({}));
    }

    /// Autre demande sur ce projet, ex. `work/hold`.
    pub fn post(&self, path: &'static str, body: Value) {
        let _ = self.send.send(Out::Post { path, body });
    }
}

impl Drop for LiveLink {
    fn drop(&mut self) {
        // Ce qui attendait part d'abord, puis le serveur sait tout de suite qu'on est sorti.
        let _ = self.send.send(Out::Leave);
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn send_all(
    client: &TeamClient,
    base: &str,
    orders: &Receiver<Out>,
    key: &Key,
    events: &Sender<LiveEvent>,
) {
    let link = {
        let guard = key.link.lock().unwrap_or_else(PoisonError::into_inner);
        let (guard, _) = key
            .ready
            .wait_timeout_while(guard, SILENCE, |l| l.is_none())
            .unwrap_or_else(PoisonError::into_inner);
        guard.clone()
    };
    let Some(link) = link else { return };
    let leave = || {
        let path = format!("{base}/live/leave");
        let _ = client.call("POST", &path, Some(&json!({ "link": link })));
    };
    let mut next = None;
    loop {
        // Un envoi à la fois : ce qui se prépare pendant ce temps part ensemble ensuite.
        let Some(order) = next.take().or_else(|| orders.recv().ok()) else {
            return;
        };
        let (path, mut body) = match order {
            Out::Edit { first, mut items } => {
                while items.len() < LOT {
                    match orders.try_recv() {
                        Ok(Out::Edit {
                            first: f,
                            items: more,
                        }) if f == first + items.len() as u64 => {
                            items.extend(more);
                        }
                        Ok(other) => {
                            next = Some(other);
                            break;
                        }
                        Err(_) => break,
                    }
                }
                ("live/edit", json!({ "first": first, "items": items }))
            }
            Out::Post { path, body } => (path, body),
            Out::Leave => {
                leave();
                return;
            }
        };
        body["link"] = json!(link);
        let path = format!("{base}/{path}");
        let mut tries = 0;
        loop {
            // Renvoyer est sans risque : le serveur compte les commandes de chacun.
            match client.call("POST", &path, Some(&body)) {
                Ok(_) => break,
                Err(TeamError::Network(_)) if tries < 2 => {
                    tries += 1;
                    std::thread::sleep(Duration::from_millis(200 * tries));
                }
                Err(e @ (TeamError::Network(_) | TeamError::SignedOut(_))) => {
                    let _ = events.send(LiveEvent::Lost(e.to_string()));
                    return;
                }
                Err(e @ TeamError::Conflict(_)) if path.contains("/live/") => {
                    let _ = events.send(LiveEvent::Lost(e.to_string()));
                    leave();
                    return;
                }
                Err(e) => {
                    let _ = events.send(LiveEvent::Refused(e.to_string()));
                    break;
                }
            }
        }
    }
}
