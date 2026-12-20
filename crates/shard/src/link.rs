//! Lien entre shards : chaque shard a un nom et envoie des [`ShardMessage`] aux autres.
//!
//! - [`MemoryHub`] / [`MemoryLink`] : shards du même processus (un fil par serveur). Les
//!   messages sont sérialisés en JSON comme sur le réseau : l'état transféré est bien
//!   complet et lisible.
//! - Les messages d'un shard vers un autre arrivent **dans l'ordre d'envoi** (un transfert
//!   arrive toujours avant la liste de fantômes qui ne contient plus l'entité).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use crate::{ShardError, ShardMessage};

/// Lien d'un shard vers les autres.
pub trait ShardLink: Send {
    /// Nom de ce shard.
    fn name(&self) -> &str;
    /// Envoie `message` au shard `to`.
    ///
    /// # Errors
    /// [`ShardError::UnknownShard`] si `to` n'est pas joignable (avec les shards joignables).
    fn send(&mut self, to: &str, message: &ShardMessage) -> Result<(), ShardError>;
    /// Messages reçus depuis le dernier appel, avec leur expéditeur.
    fn receive(&mut self) -> Vec<(String, ShardMessage)>;
    /// Shards joignables (soi exclu), triés.
    fn peers(&self) -> Vec<String>;
    /// Octets envoyés depuis le début.
    fn bytes_sent(&self) -> u64;
    /// Numéro unique pour une nouvelle instance (plage de `NetId`).
    fn next_instance_number(&self) -> u32;
}

type Packet = (String, Vec<u8>);

#[derive(Default)]
struct HubInner {
    senders: Mutex<BTreeMap<String, Sender<Packet>>>,
    next_instance: AtomicU32,
    bytes: AtomicU64,
}

/// Point de rencontre des shards d'un même processus.
#[derive(Clone, Default)]
pub struct MemoryHub {
    inner: Arc<HubInner>,
}

impl MemoryHub {
    /// Hub vide.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Branche un shard nommé `name`.
    ///
    /// # Errors
    /// [`ShardError::NameTaken`] si un shard de ce nom est déjà branché.
    pub fn join(&self, name: &str) -> Result<MemoryLink, ShardError> {
        let (tx, rx) = channel();
        let mut senders = self
            .inner
            .senders
            .lock()
            .map_err(|_| ShardError::Link("hub empoisonné".to_owned()))?;
        if senders.contains_key(name) {
            return Err(ShardError::NameTaken(name.to_owned()));
        }
        senders.insert(name.to_owned(), tx);
        Ok(MemoryLink {
            name: name.to_owned(),
            hub: self.clone(),
            rx,
            bytes_sent: 0,
        })
    }

    /// Shards branchés.
    #[must_use]
    pub fn members(&self) -> Vec<String> {
        self.inner
            .senders
            .lock()
            .map(|s| s.keys().cloned().collect())
            .unwrap_or_default()
    }

    /// Octets passés par le hub depuis le début.
    #[must_use]
    pub fn bytes(&self) -> u64 {
        self.inner.bytes.load(Ordering::Relaxed)
    }

    fn leave(&self, name: &str) {
        if let Ok(mut senders) = self.inner.senders.lock() {
            senders.remove(name);
        }
    }
}

/// Lien d'un shard branché sur un [`MemoryHub`] (débranché quand il est détruit).
pub struct MemoryLink {
    name: String,
    hub: MemoryHub,
    rx: Receiver<Packet>,
    bytes_sent: u64,
}

impl ShardLink for MemoryLink {
    fn name(&self) -> &str {
        &self.name
    }

    fn send(&mut self, to: &str, message: &ShardMessage) -> Result<(), ShardError> {
        let bytes = serde_json::to_vec(message).map_err(|e| ShardError::Link(e.to_string()))?;
        let senders = self
            .hub
            .inner
            .senders
            .lock()
            .map_err(|_| ShardError::Link("hub empoisonné".to_owned()))?;
        let Some(tx) = senders.get(to) else {
            return Err(ShardError::UnknownShard {
                name: to.to_owned(),
                known: senders.keys().cloned().collect::<Vec<_>>().join(", "),
            });
        };
        self.bytes_sent += bytes.len() as u64;
        self.hub
            .inner
            .bytes
            .fetch_add(bytes.len() as u64, Ordering::Relaxed);
        tx.send((self.name.clone(), bytes))
            .map_err(|_| ShardError::Link(format!("le shard « {to} » ne lit plus ses messages")))
    }

    fn receive(&mut self) -> Vec<(String, ShardMessage)> {
        let mut out = Vec::new();
        while let Ok((from, bytes)) = self.rx.try_recv() {
            match serde_json::from_slice(&bytes) {
                Ok(message) => out.push((from, message)),
                Err(e) => eprintln!("lien entre shards : message de « {from} » illisible : {e}"),
            }
        }
        out
    }

    fn peers(&self) -> Vec<String> {
        self.hub
            .members()
            .into_iter()
            .filter(|n| *n != self.name)
            .collect()
    }

    fn bytes_sent(&self) -> u64 {
        self.bytes_sent
    }

    fn next_instance_number(&self) -> u32 {
        self.hub.inner.next_instance.fetch_add(1, Ordering::Relaxed)
    }
}

impl Drop for MemoryLink {
    fn drop(&mut self) {
        self.hub.leave(&self.name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordered_delivery_and_errors() {
        let hub = MemoryHub::new();
        let mut a = hub.join("a").unwrap();
        let mut b = hub.join("b").unwrap();
        assert!(matches!(hub.join("a"), Err(ShardError::NameTaken(_))));
        for i in 0..3 {
            a.send(
                "b",
                &ShardMessage::Ghosts {
                    tick: i,
                    ghosts: Vec::new(),
                },
            )
            .unwrap();
        }
        let got = b.receive();
        let ticks: Vec<u64> = got
            .iter()
            .map(|(_, m)| match m {
                ShardMessage::Ghosts { tick, .. } => *tick,
                _ => 99,
            })
            .collect();
        assert_eq!(ticks, vec![0, 1, 2]);
        assert_eq!(got[0].0, "a");
        let err = a
            .send("c", &ShardMessage::Close { return_to: None })
            .unwrap_err()
            .to_string();
        assert!(err.contains("« c »") && err.contains("a, b"), "{err}");
        drop(b);
        assert_eq!(a.peers(), Vec::<String>::new());
        assert!(a.bytes_sent() > 0);
    }
}
