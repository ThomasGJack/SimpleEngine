//! Modèles 3D lus et préparés à côté du jeu.
//!
//! Lire un `.glb`, calculer ses niveaux de détail et son champ de distance prend de quelques
//! millisecondes à une seconde. Fait sur le fil de la fenêtre, l'arrivée d'un décor de plusieurs
//! centaines de modèles la figeait ; un jeu en réseau perdait même sa connexion, puis rechargeait
//! tout. Ici, des fils préparent les modèles, et chaque image n'envoie au GPU que ce qui tient
//! dans son temps. L'objet apparaît quand son modèle est prêt.

use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};

use se_render::{ModelData, ModelPrep};

use se_core::beside;

/// Modèles prêts gardés en attente d'envoi : au-delà, les fils patientent (mémoire). Une page lit
/// d'avance presque toute la scène pendant que le navigateur prépare ses programmes de dessin.
const READY: usize = if cfg!(target_arch = "wasm32") { 64 } else { 8 };

/// Modèle demandé : son nom dans la scène et son fichier.
type Wanted = (String, PathBuf);

/// Modèle préparé ; `None` si la lecture a échoué.
pub(crate) struct Arrival {
    pub(crate) name: String,
    pub(crate) file: PathBuf,
    pub(crate) model: Option<(ModelData, ModelPrep)>,
}

#[derive(Default)]
struct Queue {
    wanted: Mutex<VecDeque<Wanted>>,
    stop: AtomicBool,
}

impl Queue {
    fn next(&self) -> Option<Wanted> {
        let mut wanted = self.wanted.lock().unwrap_or_else(PoisonError::into_inner);
        wanted.pop_front()
    }
}

/// Les modèles prêts, à prendre d'un fil ou d'un autre.
#[derive(Clone)]
pub(crate) struct Ready(Arc<Mutex<Option<Receiver<Arrival>>>>);

impl Ready {
    /// Un modèle prêt, s'il y en a un. À déclarer ensuite par [`Arrivals::received`].
    pub(crate) fn next(&self) -> Option<Arrival> {
        self.lock().as_ref()?.try_recv().ok()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Receiver<Arrival>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Lecture des modèles sur d'autres fils.
pub(crate) struct Arrivals {
    queue: Arc<Queue>,
    sender: SyncSender<Arrival>,
    ready: Ready,
    threads: Vec<beside::Job<()>>,
    pending: HashSet<String>,
    /// Lecture échouée : le chargement ordinaire dira pourquoi.
    failed: HashSet<String>,
    /// Modèles demandés depuis [`Self::recount`].
    asked: usize,
}

impl Default for Arrivals {
    fn default() -> Self {
        let (sender, ready) = sync_channel(READY);
        Self {
            queue: Arc::default(),
            sender,
            ready: Ready(Arc::new(Mutex::new(Some(ready)))),
            threads: Vec::new(),
            pending: HashSet::new(),
            failed: HashSet::new(),
            asked: 0,
        }
    }
}

impl Arrivals {
    /// Demande `name` ; `true` s'il faut l'attendre, `false` si sa lecture a échoué.
    pub(crate) fn expect(&mut self, name: &str, file: impl FnOnce() -> PathBuf) -> bool {
        if self.pending.contains(name) {
            return true;
        }
        if self.failed.contains(name) {
            return false;
        }
        self.pending.insert(name.to_owned());
        self.asked += 1;
        self.lock().push_back((name.to_owned(), file()));
        true
    }

    /// Modèles demandés et pas encore reçus.
    pub(crate) fn waiting(&self) -> usize {
        self.pending.len()
    }

    /// (lus, demandés) depuis [`Self::recount`].
    pub(crate) fn count(&self) -> (usize, usize) {
        (self.asked.saturating_sub(self.pending.len()), self.asked)
    }

    /// Nouveau chargement : le compte repart de ce qui est encore en route.
    pub(crate) fn recount(&mut self) {
        self.asked = self.pending.len();
    }

    /// Modèles dont la lecture a échoué.
    pub(crate) fn failed(&self) -> impl Iterator<Item = &str> {
        self.failed.iter().map(String::as_str)
    }

    /// Les redemande à la prochaine occasion.
    pub(crate) fn forget_failed(&mut self) {
        self.failed.clear();
    }

    /// Lance les fils qui manquent : presque tous les cœurs derrière l'écran d'attente
    /// (`hurry`), un quart pendant le jeu.
    pub(crate) fn work(&mut self, hurry: bool) {
        // Une page n'a qu'un fil : un modèle par image, pour qu'elle reste vivante.
        if cfg!(target_arch = "wasm32") {
            if self.can_read()
                && let Some(wanted) = self.queue.next()
            {
                let _ = self.sender.try_send(read(wanted));
            }
            return;
        }
        self.threads.retain(|t| !t.is_finished());
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        let most = if hurry { cores - 1 } else { (cores / 4).min(4) };
        let count = self.lock().len().min(most.max(1));
        for _ in self.threads.len()..count {
            let (queue, sender) = (Arc::clone(&self.queue), self.sender.clone());
            // Sans fil disponible, un nouvel essai a lieu à l'image suivante.
            if let Ok(thread) = beside::spawn("modèles", move || prepare(&queue, &sender)) {
                self.threads.push(thread);
            }
        }
    }

    /// Il reste un modèle à lire, et de la place pour le garder en attendant son envoi.
    pub(crate) fn can_read(&self) -> bool {
        let queued = self.lock().len();
        queued > 0 && self.pending.len().saturating_sub(queued) < READY
    }

    /// Un modèle prêt, s'il y en a un.
    pub(crate) fn next(&mut self) -> Option<Arrival> {
        let arrival = self.ready.next()?;
        self.received(&arrival.name, arrival.model.is_some());
        Some(arrival)
    }

    /// Pour prendre les modèles prêts sur un autre fil.
    pub(crate) fn ready(&self) -> Ready {
        self.ready.clone()
    }

    /// `name` n'est plus attendu ; `read` : sa lecture a réussi.
    pub(crate) fn received(&mut self, name: &str, read: bool) {
        self.pending.remove(name);
        if !read {
            self.failed.insert(name.to_owned());
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, VecDeque<Wanted>> {
        self.queue
            .wanted
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Arrivals {
    fn drop(&mut self) {
        self.queue.stop.store(true, Ordering::Relaxed);
        // Sans destinataire, un fil bloqué sur un envoi repart et s'arrête.
        *self.ready.lock() = None;
        // Les fils ne sont pas attendus : un gros modèle en cours de lecture retiendrait la fenêtre
        // plusieurs secondes. Ils ne touchent pas à la carte graphique et s'arrêtent après lui.
    }
}

fn prepare(queue: &Queue, sender: &SyncSender<Arrival>) {
    while !queue.stop.load(Ordering::Relaxed) {
        let Some(wanted) = queue.next() else { break };
        if sender.send(read(wanted)).is_err() {
            break;
        }
    }
}

fn read((name, file): Wanted) -> Arrival {
    // Un fichier abîmé ne doit pas laisser son objet attendu pour toujours.
    let model = std::panic::catch_unwind(|| {
        let mut model = crate::view3d::load_scene_model(&file).ok()?;
        let mut prep = ModelPrep::new(&model);
        se_render::order_triangles(&mut model, &mut prep);
        Some((model, prep))
    })
    .ok()
    .flatten();
    Arrival { name, file, model }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    fn receive(arrivals: &mut Arrivals, count: usize) -> Vec<Arrival> {
        let start = Instant::now();
        let mut found = Vec::new();
        while found.len() < count && start.elapsed() < Duration::from_secs(60) {
            arrivals.work(false);
            found.extend(arrivals.next());
            std::thread::sleep(Duration::from_millis(1));
        }
        found
    }

    #[test]
    fn every_model_arrives_once_and_a_broken_one_is_left_to_the_usual_path() {
        let mut arrivals = Arrivals::default();
        for name in ["@cube", "@sphere", "@cube", "@inconnu"] {
            assert!(arrivals.expect(name, || PathBuf::from(name)));
        }
        assert_eq!(arrivals.waiting(), 3);
        let mut found = receive(&mut arrivals, 3);
        found.sort_by(|a, b| a.name.cmp(&b.name));
        let names: Vec<_> = found
            .iter()
            .map(|a| (a.name.as_str(), a.model.is_some()))
            .collect();
        assert_eq!(
            names,
            [("@cube", true), ("@inconnu", false), ("@sphere", true)]
        );
        assert_eq!(arrivals.waiting(), 0);
        assert!(!arrivals.expect("@inconnu", || PathBuf::from("@inconnu")));
    }

    #[test]
    fn closing_the_game_does_not_wait_for_the_rest() {
        let mut arrivals = Arrivals::default();
        for i in 0..200 {
            arrivals.expect(&format!("cube {i}"), || PathBuf::from("@cube"));
        }
        arrivals.work(true);
        // Un autre fil peut encore tenir de quoi prendre les modèles prêts.
        let _ready = arrivals.ready();
        // Le canal est plein, les fils attendent : la fermeture les libère.
        std::thread::sleep(Duration::from_millis(100));
        let start = Instant::now();
        drop(arrivals);
        assert!(start.elapsed() < Duration::from_secs(5));
    }
}
