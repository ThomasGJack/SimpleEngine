//! Images et sons d'une scène, décodés sur d'autres fils derrière l'écran de chargement
//! (phase 180). Sans cela, la première image d'un jeu 2D décodait tout sur le fil de la fenêtre,
//! et le premier coup de feu attendait le disque.

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use se_audio::DecodedSound;
use se_ecs::world::World;
use se_ecs::{Sprite, SpriteNormal, Tilemap};
use se_render::{ImageData, RenderError};

/// Résultats gardés en attente d'envoi au GPU : au-delà, les fils patientent (mémoire).
const READY: usize = 8;

/// Genre d'un fichier, et de l'étape qui le compte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Kind {
    Image,
    /// Normal map d'un sprite éclairé.
    Normal,
    Sound,
}

impl Kind {
    /// Étape de l'écran où il est compté.
    pub(crate) fn step(self) -> &'static str {
        match self {
            Self::Image | Self::Normal => se_loading::steps::TEXTURES,
            Self::Sound => se_loading::steps::SOUNDS,
        }
    }
}

/// Fichier demandé : genre, nom dans la scène, chemin.
type Wanted = (Kind, String, PathBuf);

/// Fichier décodé.
pub(crate) enum Decoded {
    Image(Result<ImageData, RenderError>),
    Sound(Option<Box<DecodedSound>>),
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

/// Décodage des fichiers d'un chargement.
pub(crate) struct Preload {
    queue: Arc<Queue>,
    ready: Receiver<(Kind, String, Decoded)>,
    /// (faits, demandés) : images, sons.
    images: (u32, u32),
    sounds: (u32, u32),
    /// Fichiers absents ou abîmés.
    pub(crate) failed: Vec<(Kind, String)>,
}

impl Preload {
    /// Commence à décoder ce que montre et joue la scène de `world`. `images` : chemin d'une
    /// image (le cache des fichiers téléchargés peut la contenir).
    pub(crate) fn begin(
        world: &mut World,
        assets: &Path,
        images: impl Fn(&str) -> PathBuf,
        with_images: bool,
    ) -> Self {
        let mut wanted: Vec<Wanted> = Vec::new();
        if with_images {
            for (kind, name) in scene_images(world) {
                let path = images(&name);
                wanted.push((kind, name, path));
            }
        }
        for name in scene_sounds(world) {
            let path = se_core::asset_path(assets, &name);
            wanted.push((Kind::Sound, name, path));
        }
        Self::decode(wanted)
    }

    /// Relit ce qui manquait à `old`.
    pub(crate) fn again(old: &Self, assets: &Path, images: impl Fn(&str) -> PathBuf) -> Self {
        let wanted = old
            .failed
            .iter()
            .map(|(kind, name)| {
                let path = match kind {
                    Kind::Image | Kind::Normal => images(name),
                    Kind::Sound => se_core::asset_path(assets, name),
                };
                (*kind, name.clone(), path)
            })
            .collect();
        Self::decode(wanted)
    }

    fn decode(wanted: Vec<Wanted>) -> Self {
        let (sender, ready) = sync_channel(READY);
        let count = |sound: bool| {
            let kinds = wanted.iter().filter(|(k, ..)| (*k == Kind::Sound) == sound);
            (0, kinds.count() as u32)
        };
        let asked = wanted.len();
        let out = Self {
            ready,
            images: count(false),
            sounds: count(true),
            failed: Vec::new(),
            queue: Arc::new(Queue {
                wanted: Mutex::new(wanted.into()),
                stop: AtomicBool::new(false),
            }),
        };
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        for _ in 0..asked.min((cores - 1).max(1)) {
            let (queue, sender) = (Arc::clone(&out.queue), sender.clone());
            // Une page n'a qu'un fil : [`Self::receive`] décode elle-même.
            if cfg!(target_arch = "wasm32") {
                continue;
            }
            // Sans fil disponible, l'image et le son se liront à leur première utilisation.
            let _ = std::thread::Builder::new()
                .name("images et sons".to_owned())
                .spawn(move || {
                    se_threads::background();
                    work(&queue, &sender);
                });
        }
        out
    }

    /// (faits, demandés) pour une étape.
    pub(crate) fn count(&self, step: &str) -> (u32, u32) {
        if step == Kind::Sound.step() {
            self.sounds
        } else {
            self.images
        }
    }

    /// Tout est arrivé.
    pub(crate) fn is_done(&self) -> bool {
        self.images.0 >= self.images.1 && self.sounds.0 >= self.sounds.1
    }

    /// Confie à `take` ce qui est décodé, pendant `time` environ.
    pub(crate) fn receive(
        &mut self,
        time: Duration,
        mut take: impl FnMut(Kind, &str, Decoded) -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        let start = Instant::now();
        while !self.is_done() && start.elapsed() < time {
            let found = if cfg!(target_arch = "wasm32") {
                (self.queue.next().map(read)).ok_or(TryRecvError::Disconnected)
            } else {
                self.ready.try_recv()
            };
            let (kind, name, decoded) = match found {
                Ok(found) => found,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    // Aucun fil n'a pu s'en charger : la première image lira elle-même.
                    self.images.0 = self.images.1;
                    self.sounds.0 = self.sounds.1;
                    break;
                }
            };
            let count = match kind {
                Kind::Sound => &mut self.sounds,
                Kind::Image | Kind::Normal => &mut self.images,
            };
            count.0 += 1;
            if matches!(decoded, Decoded::Image(Err(_)) | Decoded::Sound(None)) {
                self.failed.push((kind, name.clone()));
            }
            take(kind, &name, decoded)?;
        }
        Ok(())
    }
}

impl Drop for Preload {
    fn drop(&mut self) {
        // Les fils ne sont pas attendus : ils finissent leur fichier et s'arrêtent, faute de
        // destinataire.
        self.queue.stop.store(true, Ordering::Relaxed);
    }
}

fn work(queue: &Queue, sender: &SyncSender<(Kind, String, Decoded)>) {
    while !queue.stop.load(Ordering::Relaxed) {
        let Some(wanted) = queue.next() else { break };
        if sender.send(read(wanted)).is_err() {
            break;
        }
    }
}

fn read((kind, name, path): Wanted) -> (Kind, String, Decoded) {
    let decoded = match kind {
        Kind::Image | Kind::Normal => Decoded::Image(crate::view::load_image(&path)),
        // Un fichier abîmé ne doit pas arrêter le fil : les suivants resteraient attendus.
        Kind::Sound => Decoded::Sound(
            std::panic::catch_unwind(|| se_audio::decode_sound(path).ok())
                .ok()
                .flatten()
                .map(Box::new),
        ),
    };
    (kind, name, decoded)
}

/// Images que montre une scène 2D, chacune une fois.
fn scene_images(world: &mut World) -> Vec<(Kind, String)> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut add = |kind, name: &str| {
        if !name.is_empty() && seen.insert((kind, name.to_owned())) {
            out.push((kind, name.to_owned()));
        }
    };
    for sprite in world.query::<&Sprite>().iter(world) {
        add(Kind::Image, &sprite.image);
    }
    for map in world.query::<&Tilemap>().iter(world) {
        add(Kind::Image, &map.tileset);
    }
    for normal in world.query::<&SpriteNormal>().iter(world) {
        add(Kind::Normal, &normal.image);
    }
    out
}

/// Sons que joue une scène.
fn scene_sounds(world: &mut World) -> Vec<String> {
    let mut out: Vec<String> = world
        .query::<&se_audio::AudioEmitter>()
        .iter(world)
        .map(|e| e.sound.clone())
        .filter(|s| !s.is_empty())
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_file_is_named_and_the_others_arrive() {
        let dir = std::env::temp_dir().join(format!("se_preload_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let good = dir.join("ok.png");
        image::RgbaImage::new(4, 2).save(&good).unwrap();
        let mut wanted: Vec<Wanted> = (0..30)
            .map(|i| (Kind::Image, format!("{i}.png"), good.clone()))
            .collect();
        wanted.push((
            Kind::Image,
            "absente.png".to_owned(),
            dir.join("absente.png"),
        ));
        wanted.push((Kind::Sound, "absent.ogg".to_owned(), dir.join("absent.ogg")));
        let mut preload = Preload::decode(wanted);
        let start = Instant::now();
        let mut images = 0;
        while !preload.is_done() && start.elapsed() < Duration::from_secs(30) {
            preload
                .receive(Duration::from_millis(5), |_, _, decoded| {
                    images += u32::from(matches!(decoded, Decoded::Image(Ok(_))));
                    Ok(())
                })
                .unwrap();
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(images, 30);
        assert_eq!(preload.count(se_loading::steps::TEXTURES), (31, 31));
        let mut names: Vec<_> = preload.failed.iter().map(|(_, n)| n.as_str()).collect();
        names.sort_unstable();
        assert_eq!(names, ["absent.ogg", "absente.png"]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
