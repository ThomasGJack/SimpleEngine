//! File d'attente d'entrée : premier arrivé, premier entré ; les prioritaires (admins…)
//! passent devant les autres, entre eux dans l'ordre d'arrivée. Déterministe.

use std::collections::VecDeque;

/// Une place dans la file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueEntry<K> {
    /// Membre (connexion, bot…).
    pub key: K,
    /// Numéro d'arrivée (croissant, jamais réutilisé).
    pub ticket: u64,
    /// Prioritaire.
    pub priority: bool,
    /// Tick d'arrivée (pour mesurer l'attente).
    pub since_tick: u32,
}

/// File d'attente.
#[derive(Debug, Clone)]
pub struct JoinQueue<K> {
    entries: VecDeque<QueueEntry<K>>,
    next_ticket: u64,
    capacity: usize,
}

impl<K: PartialEq + Clone> JoinQueue<K> {
    /// File de `capacity` places au plus.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            next_ticket: 1,
            capacity,
        }
    }

    /// Places au plus.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Change la capacité (les membres déjà là restent).
    pub fn set_capacity(&mut self, capacity: usize) {
        self.capacity = capacity;
    }

    /// Membres en attente.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// File vide.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// File pleine.
    #[must_use]
    pub fn is_full(&self) -> bool {
        self.entries.len() >= self.capacity
    }

    /// Réserve un numéro d'arrivée sans entrer dans la file (entrée directe quand une
    /// place est libre) : l'ordre d'arrivée reste comparable avec les membres de la file.
    pub fn take_ticket(&mut self) -> u64 {
        let t = self.next_ticket;
        self.next_ticket += 1;
        t
    }

    /// Ajoute un membre ; renvoie sa position (1 = prochain à entrer), ou `None` si la
    /// file est pleine. Un membre déjà présent garde sa place.
    pub fn push(&mut self, key: K, priority: bool, tick: u32) -> Option<usize> {
        if let Some(p) = self.position(&key) {
            return Some(p);
        }
        if self.is_full() {
            return None;
        }
        let entry = QueueEntry {
            key,
            ticket: self.next_ticket,
            priority,
            since_tick: tick,
        };
        self.next_ticket += 1;
        let at = if priority {
            self.entries
                .iter()
                .position(|e| !e.priority)
                .unwrap_or(self.entries.len())
        } else {
            self.entries.len()
        };
        self.entries.insert(at, entry);
        Some(at + 1)
    }

    /// Retire un membre (départ pendant l'attente). Renvoie `true` s'il était là.
    pub fn remove(&mut self, key: &K) -> bool {
        match self.entries.iter().position(|e| &e.key == key) {
            Some(i) => {
                self.entries.remove(i);
                true
            }
            None => false,
        }
    }

    /// Sort le prochain membre à entrer.
    pub fn pop(&mut self) -> Option<QueueEntry<K>> {
        self.entries.pop_front()
    }

    /// Position (1 = prochain) d'un membre.
    #[must_use]
    pub fn position(&self, key: &K) -> Option<usize> {
        self.entries
            .iter()
            .position(|e| &e.key == key)
            .map(|i| i + 1)
    }

    /// Membres dans l'ordre d'entrée.
    pub fn iter(&self) -> impl Iterator<Item = &QueueEntry<K>> {
        self.entries.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fifo_priority_and_capacity() {
        let mut q = JoinQueue::new(4);
        assert_eq!(q.push("a", false, 0), Some(1));
        assert_eq!(q.push("b", false, 0), Some(2));
        assert_eq!(q.push("admin", true, 0), Some(1));
        assert_eq!(q.push("b", false, 0), Some(3));
        assert_eq!(q.push("c", false, 0), Some(4));
        assert_eq!(q.push("d", false, 0), None);
        assert!(q.remove(&"a"));
        assert_eq!(q.position(&"c"), Some(3));
        let order: Vec<_> = std::iter::from_fn(|| q.pop().map(|e| e.key)).collect();
        assert_eq!(order, ["admin", "b", "c"]);
    }
}
