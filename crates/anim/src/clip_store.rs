//! Courbes des clips en mémoire (phase 126) : compressées, lues au premier usage, rendues
//! quand la mémoire manque.
//!
//! Un clip d'un fichier `.glb` n'est qu'une fiche (nom, durée, place dans le fichier) tant que
//! personne ne le joue. Au premier usage, seules ses courbes sont relues du disque puis
//! compressées ([`crate::compress`]). Quand le total dépasse le budget
//! ([`set_clip_budget`]), les clips joués il y a le plus longtemps rendent leur mémoire ; ils
//! sont relus si on les rejoue.
//!
//! Le même clip lu par le jeu et par le rendu n'est gardé qu'une fois.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock, Weak};
use std::time::SystemTime;

use glam::Vec4;
use gltf::accessor::{DataType, Dimensions};
use serde::Serialize;

use crate::compress::{PackedKeys, Rig, apply_raw, compress, raw_size};
use crate::pose::Trs;
use crate::skeleton::{AnimChannel, AnimProperty, Interpolation};

/// Budget de départ des clips en mémoire : 64 Mo, 24 sur un téléphone.
pub const DEFAULT_CLIP_BUDGET: u64 = if cfg!(any(target_os = "android", target_os = "ios")) {
    24 * 1024 * 1024
} else {
    64 * 1024 * 1024
};
/// Un clip joué il y a moins de tant d'images ou de ticks n'est jamais rendu.
const RECENT: u64 = 120;

static BUDGET: AtomicU64 = AtomicU64::new(DEFAULT_CLIP_BUDGET);
static AGE: AtomicU64 = AtomicU64::new(RECENT);
static LOADS: AtomicU64 = AtomicU64::new(0);
static UNLOADS: AtomicU64 = AtomicU64::new(0);

/// Identité d'un clip : fichier, version du fichier, numéro de l'animation.
type Key = (PathBuf, Option<SystemTime>, u64);

fn registry() -> &'static Mutex<HashMap<Key, Weak<Stored>>> {
    static REGISTRY: OnceLock<Mutex<HashMap<Key, Weak<Stored>>>> = OnceLock::new();
    REGISTRY.get_or_init(Mutex::default)
}

/// Mémoire prise par les clips d'animation de tout le programme.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct ClipMemory {
    /// Clips connus.
    pub clips: usize,
    /// Clips dont les courbes sont en mémoire.
    pub loaded: usize,
    /// Mémoire de ces courbes (octets).
    pub bytes: u64,
    /// La même chose sans compression (octets).
    pub raw_bytes: u64,
    /// Budget (octets).
    pub budget: u64,
    /// Lectures depuis le démarrage.
    pub loads: u64,
    /// Clips rendus depuis le démarrage.
    pub unloads: u64,
    /// Plus grand écart de pose mesuré à la compression (m).
    pub worst_error: f32,
}

/// Mémoire d'un clip.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct ClipUsage {
    /// Courbes en mémoire en ce moment.
    pub loaded: bool,
    /// Taille compressée (octets, 0 si jamais lu).
    pub bytes: usize,
    /// Taille sans compression (octets, 0 si jamais lu).
    pub raw_bytes: usize,
    /// Écart de pose mesuré à la compression (m).
    pub error: f32,
}

/// Budget de mémoire des clips, en octets.
#[must_use]
pub fn clip_budget() -> u64 {
    BUDGET.load(Ordering::Relaxed)
}

/// Change le budget et rend tout de suite les clips en trop. Les clips joués en ce moment
/// restent en mémoire, même au-delà du budget.
pub fn set_clip_budget(bytes: u64) {
    BUDGET.store(bytes, Ordering::Relaxed);
    trim();
}

/// Une image ou un tick de plus : fait vieillir les clips qui ne servent plus.
pub fn next_clip_frame() {
    AGE.fetch_add(1, Ordering::Relaxed);
}

/// Mémoire des clips.
#[must_use]
pub fn clip_memory() -> ClipMemory {
    let mut out = ClipMemory {
        budget: clip_budget(),
        loads: LOADS.load(Ordering::Relaxed),
        unloads: UNLOADS.load(Ordering::Relaxed),
        ..ClipMemory::default()
    };
    for clip in alive() {
        out.clips += 1;
        if let Some(keys) = clip.loaded() {
            out.loaded += 1;
            out.bytes += keys.bytes() as u64;
            out.raw_bytes += keys.raw_bytes as u64;
            out.worst_error = out.worst_error.max(keys.error);
        }
    }
    out
}

/// `true` si les clips en mémoire dépassent le budget.
pub(crate) fn over_budget() -> bool {
    clip_memory().bytes > clip_budget()
}

fn alive() -> Vec<Arc<Stored>> {
    registry()
        .lock()
        .map(|r| r.values().filter_map(Weak::upgrade).collect())
        .unwrap_or_default()
}

/// Rend les clips les plus anciens jusqu'à revenir sous le budget.
fn trim() {
    let budget = clip_budget();
    let now = AGE.load(Ordering::Relaxed);
    let mut loaded: Vec<(u64, u64, Arc<Stored>)> = alive()
        .into_iter()
        .filter_map(|c| {
            let bytes = c.loaded()?.bytes() as u64;
            Some((c.used.load(Ordering::Relaxed), bytes, c))
        })
        .collect();
    let mut total: u64 = loaded.iter().map(|c| c.1).sum();
    if total <= budget {
        return;
    }
    loaded.sort_by_key(|c| c.0);
    for (used, bytes, clip) in loaded {
        if total <= budget || now.saturating_sub(used) < RECENT {
            return;
        }
        if clip.source.is_some()
            && let Ok(mut slot) = clip.keys.write()
            && slot.take().is_some()
        {
            total -= bytes;
            UNLOADS.fetch_add(1, Ordering::Relaxed);
        }
    }
}

// ---------------------------------------------------------------------------------------
// Fichier
// ---------------------------------------------------------------------------------------

/// Fichier `.glb` d'où viennent des clips.
#[derive(Debug)]
pub struct GlbFile {
    path: PathBuf,
    modified: Option<SystemTime>,
    /// Début du bloc binaire dans le fichier.
    binary: u64,
}

impl GlbFile {
    /// Décrit `path`, dont le contenu est `bytes`. `None` : pas de bloc binaire.
    #[must_use]
    pub fn new(path: &Path, bytes: &[u8]) -> Option<Self> {
        let json = u32::from_le_bytes(bytes.get(12..16)?.try_into().ok()?) as usize;
        let binary = json.checked_add(28)?;
        (bytes.get(binary - 4..binary)? == b"BIN\0").then(|| Self {
            path: path.to_owned(),
            modified: std::fs::metadata(path).and_then(|m| m.modified()).ok(),
            binary: binary as u64,
        })
    }
}

/// Suite de valeurs dans le bloc binaire.
#[derive(Debug, Clone, Copy)]
struct View {
    offset: u64,
    stride: usize,
    count: usize,
    width: usize,
    kind: DataType,
}

impl View {
    /// `None` : données creuses ou hors du bloc binaire (lues d'un coup, par `gltf`).
    fn of(accessor: &gltf::Accessor<'_>) -> Option<Self> {
        let view = accessor.view()?;
        if accessor.sparse().is_some()
            || !matches!(view.buffer().source(), gltf::buffer::Source::Bin)
        {
            return None;
        }
        Some(Self {
            offset: (view.offset() + accessor.offset()) as u64,
            stride: view.stride().unwrap_or(accessor.size()),
            count: accessor.count(),
            width: match accessor.dimensions() {
                Dimensions::Scalar => 1,
                Dimensions::Vec3 => 3,
                Dimensions::Vec4 => 4,
                _ => return None,
            },
            kind: accessor.data_type(),
        })
    }

    fn item(&self) -> usize {
        self.width * self.kind.size()
    }

    /// Valeurs lues de `read(position, longueur)`.
    fn read(&self, read: &mut ReadAt<'_>) -> std::io::Result<Vec<[f32; 4]>> {
        if self.count == 0 {
            return Ok(Vec::new());
        }
        let bytes = read(self.offset, self.stride * (self.count - 1) + self.item())?;
        let size = self.kind.size();
        Ok((0..self.count)
            .map(|i| {
                let mut out = [0.0; 4];
                for (k, slot) in out.iter_mut().enumerate().take(self.width) {
                    let at = i * self.stride + k * size;
                    if let Some(b) = bytes.get(at..at + size) {
                        *slot = number(self.kind, b);
                    }
                }
                out
            })
            .collect())
    }
}

type ReadAt<'a> = dyn FnMut(u64, usize) -> std::io::Result<Vec<u8>> + 'a;

/// Nombre glTF ; les entiers sont des fractions (glTF 2.0, § 3.11).
fn number(kind: DataType, b: &[u8]) -> f32 {
    match (kind, b) {
        (DataType::F32, &[a, b, c, d]) => f32::from_le_bytes([a, b, c, d]),
        (DataType::I8, &[a]) => (f32::from(a.cast_signed()) / 127.0).max(-1.0),
        (DataType::U8, &[a]) => f32::from(a) / 255.0,
        (DataType::I16, &[a, b]) => (f32::from(i16::from_le_bytes([a, b])) / 32_767.0).max(-1.0),
        (DataType::U16, &[a, b]) => f32::from(u16::from_le_bytes([a, b])) / 65_535.0,
        _ => 0.0,
    }
}

/// Place d'une courbe dans le fichier.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ChannelView {
    node: usize,
    property: AnimProperty,
    interpolation: Interpolation,
    cubic: bool,
    times: View,
    values: View,
}

impl ChannelView {
    pub(crate) fn of(channel: &gltf::animation::Channel<'_>, node: usize) -> Option<Self> {
        use gltf::animation::{Interpolation as I, Property};
        let sampler = channel.sampler();
        Some(Self {
            node,
            property: match channel.target().property() {
                Property::Translation => AnimProperty::Translation,
                Property::Rotation => AnimProperty::Rotation,
                Property::Scale => AnimProperty::Scale,
                Property::MorphTargetWeights => return None,
            },
            interpolation: match sampler.interpolation() {
                I::Step => Interpolation::Step,
                I::Linear | I::CubicSpline => Interpolation::Linear,
            },
            cubic: sampler.interpolation() == I::CubicSpline,
            times: View::of(&sampler.input())?,
            values: View::of(&sampler.output())?,
        })
    }

    /// Courbe lue ; `None` si elle est vide ou incomplète.
    fn read(&self, read: &mut ReadAt<'_>) -> std::io::Result<Option<AnimChannel>> {
        let times: Vec<f32> = self.times.read(read)?.iter().map(|v| v[0]).collect();
        let mut values: Vec<Vec4> = self
            .values
            .read(read)?
            .into_iter()
            .map(Vec4::from_array)
            .collect();
        if self.cubic {
            // Triplets (tangente entrante, valeur, tangente sortante) : on garde la valeur.
            values = values.as_chunks::<3>().0.iter().map(|c| c[1]).collect();
        }
        Ok(
            (!times.is_empty() && values.len() >= times.len()).then_some(AnimChannel {
                node: self.node,
                property: self.property,
                interpolation: self.interpolation,
                times,
                values,
            }),
        )
    }

    /// Instant de la dernière clé, lu dans `blob`.
    pub(crate) fn end(&self, blob: &[u8]) -> Option<f32> {
        let count = self.values.count / if self.cubic { 3 } else { 1 };
        if self.times.count == 0 || count < self.times.count {
            return None;
        }
        let at =
            usize::try_from(self.times.offset).ok()? + self.times.stride * (self.times.count - 1);
        Some(number(DataType::F32, blob.get(at..at + 4)?))
    }
}

// ---------------------------------------------------------------------------------------
// Clips
// ---------------------------------------------------------------------------------------

#[derive(Debug)]
struct Source {
    file: Arc<GlbFile>,
    clip: String,
    channels: Vec<ChannelView>,
}

/// Courbes d'un clip, partagées par tous ses lecteurs.
#[derive(Debug)]
struct Stored {
    rig: Arc<Rig>,
    /// D'où les relire ; `None` : fabriquées en mémoire, jamais rendues.
    source: Option<Source>,
    keys: RwLock<Option<Arc<PackedKeys>>>,
    /// Âge ([`AGE`]) de la dernière lecture.
    used: AtomicU64,
}

impl Stored {
    fn loaded(&self) -> Option<Arc<PackedKeys>> {
        self.keys.read().ok()?.clone()
    }

    fn get(&self) -> Arc<PackedKeys> {
        let now = AGE.load(Ordering::Relaxed);
        // Écrit seulement s'il change : tous les cœurs lisent cette valeur.
        if self.used.load(Ordering::Relaxed) != now {
            self.used.store(now, Ordering::Relaxed);
        }
        if let Some(keys) = self.loaded() {
            return keys;
        }
        // Lu sans verrou : la compression partage son travail entre les cœurs, et l'un d'eux
        // peut avoir besoin du même clip. Deux lectures simultanées donnent le même résultat.
        let keys = Arc::new(self.load());
        let Ok(mut slot) = self.keys.write() else {
            return keys;
        };
        if let Some(first) = &*slot {
            return Arc::clone(first);
        }
        *slot = Some(Arc::clone(&keys));
        drop(slot);
        LOADS.fetch_add(1, Ordering::Relaxed);
        trim();
        keys
    }

    fn load(&self) -> PackedKeys {
        let Some(source) = &self.source else {
            return PackedKeys::default();
        };
        let channels = source.read(&self.rig).unwrap_or_else(|e| {
            eprintln!(
                "Animation « {} » : {} illisible ({e}) ; le personnage reste au repos",
                source.clip,
                source.file.path.display()
            );
            Vec::new()
        });
        compress(&channels, &self.rig)
    }
}

impl Source {
    fn read(&self, rig: &Rig) -> Result<Vec<AnimChannel>, String> {
        let path = &self.file.path;
        let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
        let modified = file.metadata().and_then(|m| m.modified()).ok();
        if modified != self.file.modified {
            return self.read_changed(rig);
        }
        let mut read = |at: u64, len: usize| {
            let mut bytes = vec![0; len];
            file.seek(SeekFrom::Start(self.file.binary + at))?;
            file.read_exact(&mut bytes)?;
            Ok(bytes)
        };
        self.channels
            .iter()
            .filter_map(|c| c.read(&mut read).map_err(|e| e.to_string()).transpose())
            .collect()
    }

    /// Le modèle a été réexporté depuis : le clip et les os sont retrouvés par leur nom.
    fn read_changed(&self, rig: &Rig) -> Result<Vec<AnimChannel>, String> {
        let skeleton =
            crate::skeleton::load_skeleton_glb(&self.file.path).map_err(|e| e.to_string())?;
        let clip = skeleton
            .clip_index(&self.clip)
            .and_then(|i| skeleton.clips.get(i))
            .ok_or_else(|| {
                format!(
                    "clip absent du fichier modifié ; clips : {}",
                    skeleton.clip_names().join(", ")
                )
            })?;
        Ok(clip
            .channels()
            .into_iter()
            .filter_map(|mut c| {
                let name = &skeleton.nodes.get(c.node)?.name;
                c.node = rig.names.iter().position(|n| n == name)?;
                Some(c)
            })
            .collect())
    }
}

#[derive(Debug, Clone)]
enum Repr {
    /// Courbes modifiables : clip en construction, outils.
    Raw(Vec<AnimChannel>),
    Stored(Arc<Stored>),
}

/// Courbes d'un clip : modifiables, ou compressées et partagées.
#[derive(Debug, Clone)]
pub struct ClipKeys(Repr);

impl Default for ClipKeys {
    fn default() -> Self {
        Self(Repr::Raw(Vec::new()))
    }
}

impl From<Vec<AnimChannel>> for ClipKeys {
    fn from(channels: Vec<AnimChannel>) -> Self {
        Self(Repr::Raw(channels))
    }
}

impl PartialEq for ClipKeys {
    fn eq(&self, other: &Self) -> bool {
        if let (Repr::Stored(a), Repr::Stored(b)) = (&self.0, &other.0)
            && Arc::ptr_eq(a, b)
        {
            return true;
        }
        self.channels() == other.channels()
    }
}

impl ClipKeys {
    /// Courbes à relire dans `file` au premier usage.
    pub(crate) fn on_demand(
        file: &Arc<GlbFile>,
        rig: &Arc<Rig>,
        index: usize,
        clip: &str,
        channels: Vec<ChannelView>,
    ) -> Self {
        let key = (file.path.clone(), file.modified, index as u64);
        let make = || {
            Arc::new(Stored {
                rig: Arc::clone(rig),
                source: Some(Source {
                    file: Arc::clone(file),
                    clip: clip.to_owned(),
                    channels,
                }),
                keys: RwLock::default(),
                used: AtomicU64::new(0),
            })
        };
        let Ok(mut known) = registry().lock() else {
            return Self(Repr::Stored(make()));
        };
        if let Some(same) = known.get(&key).and_then(Weak::upgrade)
            && same.rig == *rig
        {
            return Self(Repr::Stored(same));
        }
        let stored = make();
        known.retain(|_, clip| clip.strong_count() > 0);
        known.insert(key, Arc::downgrade(&stored));
        Self(Repr::Stored(stored))
    }

    /// Compresse des courbes fabriquées en mémoire. Sans effet si elles le sont déjà.
    pub(crate) fn compress(&mut self, rig: &Arc<Rig>) {
        static MADE: AtomicU64 = AtomicU64::new(0);
        let Repr::Raw(channels) = &self.0 else {
            return;
        };
        let keys = compress(channels, rig);
        let stored = Arc::new(Stored {
            rig: Arc::clone(rig),
            source: None,
            keys: RwLock::new(Some(Arc::new(keys))),
            used: AtomicU64::new(AGE.load(Ordering::Relaxed)),
        });
        if let Ok(mut known) = registry().lock() {
            known.retain(|_, clip| clip.strong_count() > 0);
            let key = (PathBuf::new(), None, MADE.fetch_add(1, Ordering::Relaxed));
            known.insert(key, Arc::downgrade(&stored));
        }
        self.0 = Repr::Stored(stored);
    }

    /// Écrit dans `nodes` la valeur des courbes à `t` secondes.
    pub(crate) fn apply(&self, t: f32, nodes: &mut [Trs]) {
        match &self.0 {
            Repr::Raw(channels) => apply_raw(channels, t, nodes),
            Repr::Stored(stored) => stored.get().apply(&stored.rig, t, nodes),
        }
    }

    /// Courbes, relues si elles sont compressées.
    #[must_use]
    pub fn channels(&self) -> Vec<AnimChannel> {
        match &self.0 {
            Repr::Raw(channels) => channels.clone(),
            Repr::Stored(stored) => stored.get().channels(&stored.rig),
        }
    }

    /// `true` pour un clip fabriqué en mémoire que personne n'a joué depuis un moment.
    pub(crate) fn is_idle(&self) -> bool {
        match &self.0 {
            Repr::Raw(_) => false,
            Repr::Stored(s) => {
                s.source.is_none()
                    && AGE
                        .load(Ordering::Relaxed)
                        .saturating_sub(s.used.load(Ordering::Relaxed))
                        >= RECENT
            }
        }
    }

    /// Mémoire prise en ce moment (ne lit pas le clip).
    #[must_use]
    pub fn usage(&self) -> ClipUsage {
        match &self.0 {
            Repr::Raw(channels) => {
                let bytes = raw_size(channels);
                ClipUsage {
                    loaded: true,
                    bytes,
                    raw_bytes: bytes,
                    error: 0.0,
                }
            }
            Repr::Stored(stored) => {
                stored
                    .loaded()
                    .map_or_else(ClipUsage::default, |k| ClipUsage {
                        loaded: true,
                        bytes: k.bytes(),
                        raw_bytes: k.raw_bytes,
                        error: k.error,
                    })
            }
        }
    }
}
