//! Clips compressés (phase 126) : moins de clés, valeurs réduites, écart mesuré.
//!
//! 1. **Clés utiles** : une clé que ses voisines redonnent par interpolation est retirée ; une
//!    courbe immobile devient une seule valeur, partagée entre les os qui ont la même.
//! 2. **Valeurs réduites** : rotation sur 6 octets (trois plus petites composantes du
//!    quaternion) ou 8 pour les os qui portent un long membre, position et échelle sur 6 ou
//!    8 octets dans les bornes de la courbe. Les instants sont communs à tout le clip.
//! 3. **Écart mesuré** : la pose compressée est comparée à l'originale à chaque instant, au
//!    point le plus éloigné que chaque os entraîne (peau comprise). Au-delà de
//!    [`TARGET_ERROR`], la compression recommence plus finement.
//!
//! Le résultat ne dépend que du clip et du squelette : serveur et clients qui lisent le même
//! fichier jouent les mêmes poses.

use std::collections::HashMap;

use glam::{Mat4, Quat, Vec3, Vec4};

use crate::pose::Trs;
use crate::skeleton::{AnimChannel, AnimProperty, Interpolation, Skeleton};

/// Écart de pose visé, en mètres (la moitié du millimètre annoncé).
pub const TARGET_ERROR: f32 = 0.0005;
/// Rayon minimal de la peau autour d'un os (m) : l'écart se mesure là, pas sur l'os.
const MIN_SHELL: f32 = 0.1;
/// Clés examinées au plus entre deux clés gardées.
const MAX_SPAN: usize = 64;
/// Essais de compression, de plus en plus fins.
const ROUNDS: u32 = 10;
/// Erreur d'angle d'une rotation sur 6 octets (rad).
const NARROW_ANGLE: f32 = 7.5e-5;
/// Demi-étendue des trois plus petites composantes d'un quaternion unité.
const HALF_RANGE: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// Ce que la compression doit savoir du squelette.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Rig {
    pub(crate) names: Vec<String>,
    parents: Vec<Option<usize>>,
    rest: Vec<Trs>,
    /// Distance du point le plus éloigné entraîné par l'os (m, repère du modèle au repos).
    reach: Vec<f32>,
    /// Rayon de la peau autour de l'os (m).
    shell: Vec<f32>,
    /// Échelle du parent dans le modèle (une position locale compte d'autant).
    parent_scale: Vec<f32>,
}

fn largest_scale(m: &Mat4) -> f32 {
    [m.x_axis, m.y_axis, m.z_axis]
        .iter()
        .map(|a| a.truncate().length())
        .fold(0.0, f32::max)
}

fn globals_into(parents: &[Option<usize>], local: &[Trs], out: &mut Vec<Mat4>) {
    out.clear();
    for (parent, trs) in parents.iter().zip(local) {
        let m = trs.matrix();
        let world = parent.and_then(|p| out.get(p)).map_or(m, |p| *p * m);
        out.push(world);
    }
}

impl Rig {
    pub(crate) fn of(skeleton: &Skeleton) -> Self {
        let parents: Vec<_> = skeleton.nodes.iter().map(|n| n.parent).collect();
        let rest: Vec<Trs> = skeleton
            .nodes
            .iter()
            .map(|n| Trs {
                translation: n.translation,
                rotation: n.rotation,
                scale: n.scale,
            })
            .collect();
        let mut globals = Vec::with_capacity(rest.len());
        globals_into(&parents, &rest, &mut globals);
        let at = |i: usize| globals.get(i).map_or(Vec3::ZERO, |m| m.w_axis.truncate());
        // Peau : jusqu'au plus lointain enfant ; un bout de membre prend celle de son parent.
        let mut to_child = vec![0.0f32; rest.len()];
        for (i, parent) in parents.iter().enumerate() {
            if let Some(slot) = parent.and_then(|p| to_child.get_mut(p)) {
                *slot = slot.max(at(i).distance(at(parent.unwrap_or(i))));
            }
        }
        let shell: Vec<f32> = (0..rest.len())
            .map(|i| {
                let own = to_child[i];
                let parent = parents[i].and_then(|p| to_child.get(p)).copied();
                let r = if own > 0.0 {
                    own
                } else {
                    parent.unwrap_or(0.0)
                };
                if r.is_finite() {
                    r.max(MIN_SHELL)
                } else {
                    MIN_SHELL
                }
            })
            .collect();
        // Portée : le plus lointain descendant et sa peau (parents rangés avant les enfants).
        let mut reach = shell.clone();
        for i in 0..rest.len() {
            let mut up = parents[i];
            while let Some(p) = up {
                let d = at(p).distance(at(i)) + shell[i];
                if d.is_finite() && d > reach[p] {
                    reach[p] = d;
                }
                up = parents.get(p).copied().flatten();
            }
        }
        let parent_scale = parents
            .iter()
            .map(|p| {
                p.and_then(|p| globals.get(p))
                    .map(largest_scale)
                    .filter(|s| s.is_finite() && *s > 0.0)
                    .unwrap_or(1.0)
            })
            .collect();
        Self {
            names: skeleton.nodes.iter().map(|n| n.name.clone()).collect(),
            parents,
            rest,
            reach,
            shell,
            parent_scale,
        }
    }
}

/// Courbe à une seule valeur : nœud, propriété, place dans le dictionnaire.
#[derive(Debug, Clone, Copy)]
struct Constant {
    node: u16,
    value: u16,
    property: AnimProperty,
}

/// Courbe compressée.
#[derive(Debug, Clone, Copy)]
struct Track {
    node: u16,
    count: u16,
    /// Première clé dans `frames`.
    first: u32,
    /// Première valeur dans `data`.
    data: u32,
    /// Bornes dans `ranges` (positions et échelles).
    range: u16,
    property: AnimProperty,
    interpolation: Interpolation,
    /// Valeurs sur 8 octets au lieu de 6.
    wide: bool,
}

/// Courbes compressées d'un clip.
#[derive(Debug, Clone, Default)]
pub(crate) struct PackedKeys {
    times: Box<[f32]>,
    /// Courbes qui gardent la valeur de repos du squelette.
    resting: Box<[(u16, AnimProperty)]>,
    constants: Box<[Constant]>,
    values: Box<[Vec4]>,
    tracks: Box<[Track]>,
    frames: Box<[u16]>,
    ranges: Box<[[Vec3; 2]]>,
    data: Box<[u16]>,
    /// Clip hors norme, gardé tel quel (plus de 65 535 instants différents) ; sinon vide.
    raw: Vec<AnimChannel>,
    /// Écart maximal mesuré (m).
    pub(crate) error: f32,
    /// Taille des mêmes courbes non compressées (octets).
    pub(crate) raw_bytes: usize,
}

/// Taille en mémoire de courbes non compressées.
pub(crate) fn raw_size(channels: &[AnimChannel]) -> usize {
    channels
        .iter()
        .map(|c| {
            size_of::<AnimChannel>()
                + c.times.len() * size_of::<f32>()
                + c.values.len() * size_of::<Vec4>()
        })
        .sum()
}

// ---------------------------------------------------------------------------------------
// Valeurs réduites
// ---------------------------------------------------------------------------------------

/// Bits par composante : 47 bits en tout sur 6 octets, 62 sur 8.
fn bits(wide: bool, rotation: bool) -> u32 {
    match (wide, rotation) {
        (true, true) => 20,
        (true, false) => 21,
        (false, true) => 15,
        (false, false) => 16,
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn to_unit(v: f32, bits: u32) -> u64 {
    let max = ((1u64 << bits) - 1) as f32;
    (v.clamp(0.0, 1.0) * max).round() as u64
}

fn from_unit(v: u64, bits: u32) -> f32 {
    let max = (1u64 << bits) - 1;
    (v & max) as f32 / max as f32
}

#[allow(clippy::cast_possible_truncation)]
fn push_word(word: u64, wide: bool, out: &mut Vec<u16>) {
    for k in 0..if wide { 4 } else { 3 } {
        out.push((word >> (16 * k)) as u16);
    }
}

fn read_word(data: &[u16], index: usize, wide: bool) -> u64 {
    let n = if wide { 4 } else { 3 };
    data.get(index * n..index * n + n)
        .unwrap_or(&[])
        .iter()
        .rev()
        .fold(0, |acc, v| (acc << 16) | u64::from(*v))
}

fn pack_rotation(q: Vec4, wide: bool) -> u64 {
    let v = q.to_array();
    let mut big = 0;
    for i in 1..4 {
        if v[i].abs() > v[big].abs() {
            big = i;
        }
    }
    let sign = if v[big] < 0.0 { -1.0 } else { 1.0 };
    let b = bits(wide, true);
    let mut word = big as u64;
    let mut shift = 2;
    for (i, c) in v.iter().enumerate() {
        if i != big {
            word |= to_unit((c * sign / HALF_RANGE + 1.0) * 0.5, b) << shift;
            shift += b;
        }
    }
    word
}

fn unpack_rotation(word: u64, wide: bool) -> Vec4 {
    let big = (word & 3) as usize;
    let b = bits(wide, true);
    let mut out = [0.0f32; 4];
    let mut shift = 2;
    let mut sum = 0.0;
    for (i, slot) in out.iter_mut().enumerate() {
        if i != big {
            *slot = (from_unit(word >> shift, b) * 2.0 - 1.0) * HALF_RANGE;
            sum += *slot * *slot;
            shift += b;
        }
    }
    out[big] = (1.0 - sum).max(0.0).sqrt();
    Vec4::from_array(out)
}

fn pack_vector(v: Vec3, [lo, extent]: [Vec3; 2], wide: bool) -> u64 {
    let b = bits(wide, false);
    let mut word = 0;
    for i in 0..3 {
        let unit = if extent[i] > 0.0 {
            (v[i] - lo[i]) / extent[i]
        } else {
            0.0
        };
        word |= to_unit(unit, b) << (b * i as u32);
    }
    word
}

fn unpack_vector(word: u64, [lo, extent]: [Vec3; 2], wide: bool) -> Vec4 {
    let b = bits(wide, false);
    let unit = Vec3::new(
        from_unit(word, b),
        from_unit(word >> b, b),
        from_unit(word >> (2 * b), b),
    );
    (lo + unit * extent).extend(0.0)
}

fn interpolate(property: AnimProperty, a: Vec4, b: Vec4, f: f32) -> Vec4 {
    match property {
        AnimProperty::Rotation => Vec4::from(Quat::from_vec4(a).slerp(Quat::from_vec4(b), f)),
        _ => a.lerp(b, f),
    }
}

/// Écart entre deux valeurs : angle (rad) pour une rotation, distance sinon. La corde évite
/// l'arc cosinus, imprécis pour les petits angles.
fn distance(property: AnimProperty, a: Vec4, b: Vec4) -> f32 {
    match property {
        AnimProperty::Rotation => 2.0 * (a - b).length().min((a + b).length()),
        _ => (a - b).length(),
    }
}

fn rest_value(rig: &Rig, node: usize, property: AnimProperty) -> Option<Vec4> {
    let rest = rig.rest.get(node)?;
    Some(match property {
        AnimProperty::Translation => rest.translation.extend(0.0),
        AnimProperty::Rotation => Vec4::from(rest.rotation),
        AnimProperty::Scale => rest.scale.extend(0.0),
    })
}

/// Écrit dans `nodes` la valeur de courbes non compressées à `t` secondes.
pub(crate) fn apply_raw(channels: &[AnimChannel], t: f32, nodes: &mut [Trs]) {
    for c in channels {
        if let Some(v) = c.sample(t) {
            write(nodes, c.node, c.property, v);
        }
    }
}

fn write(nodes: &mut [Trs], node: usize, property: AnimProperty, value: Vec4) {
    let Some(node) = nodes.get_mut(node) else {
        return;
    };
    match property {
        AnimProperty::Translation => node.translation = value.truncate(),
        AnimProperty::Rotation => node.rotation = Quat::from_vec4(value).normalize(),
        AnimProperty::Scale => node.scale = value.truncate(),
    }
}

// ---------------------------------------------------------------------------------------
// Lecture
// ---------------------------------------------------------------------------------------

impl PackedKeys {
    /// Taille en mémoire (octets).
    pub(crate) fn bytes(&self) -> usize {
        size_of::<Self>()
            + size_of_val(&*self.times)
            + size_of_val(&*self.resting)
            + size_of_val(&*self.constants)
            + size_of_val(&*self.values)
            + size_of_val(&*self.tracks)
            + size_of_val(&*self.frames)
            + size_of_val(&*self.ranges)
            + size_of_val(&*self.data)
            + raw_size(&self.raw)
    }

    fn value(&self, track: &Track, key: usize) -> Vec4 {
        let data = self.data.get(track.data as usize..).unwrap_or(&[]);
        let word = read_word(data, key, track.wide);
        if track.property == AnimProperty::Rotation {
            unpack_rotation(word, track.wide)
        } else {
            let range = self.ranges.get(usize::from(track.range)).copied();
            unpack_vector(word, range.unwrap_or_default(), track.wide)
        }
    }

    fn keys(&self, track: &Track) -> &[u16] {
        let first = track.first as usize;
        self.frames
            .get(first..first + usize::from(track.count))
            .unwrap_or(&[])
    }

    /// Écrit dans `nodes` la valeur des courbes à `t` secondes.
    pub(crate) fn apply(&self, rig: &Rig, t: f32, nodes: &mut [Trs]) {
        apply_raw(&self.raw, t, nodes);
        for &(node, property) in &self.resting {
            let node = usize::from(node);
            if let (Some(to), Some(rest)) = (nodes.get_mut(node), rig.rest.get(node)) {
                match property {
                    AnimProperty::Translation => to.translation = rest.translation,
                    AnimProperty::Rotation => to.rotation = rest.rotation,
                    AnimProperty::Scale => to.scale = rest.scale,
                }
            }
        }
        for c in &self.constants {
            if let Some(v) = self.values.get(usize::from(c.value)) {
                write(nodes, usize::from(c.node), c.property, *v);
            }
        }
        // Une seule recherche dans les instants, communs à toutes les courbes.
        let passed = self.times.partition_point(|k| *k <= t);
        let time = |frame: u16| self.times.get(usize::from(frame)).copied().unwrap_or(0.0);
        for track in &self.tracks {
            let keys = self.keys(track);
            let next = keys.partition_point(|f| usize::from(*f) < passed);
            let value = if next == 0 {
                self.value(track, 0)
            } else if next == keys.len() || track.interpolation == Interpolation::Step {
                self.value(track, next - 1)
            } else {
                let (from, to) = (time(keys[next - 1]), time(keys[next]));
                let f = if to > from {
                    (t - from) / (to - from)
                } else {
                    0.0
                };
                interpolate(
                    track.property,
                    self.value(track, next - 1),
                    self.value(track, next),
                    f,
                )
            };
            write(nodes, usize::from(track.node), track.property, value);
        }
    }

    /// Courbes relues, pour les outils (export, retarget, éditeur).
    pub(crate) fn channels(&self, rig: &Rig) -> Vec<AnimChannel> {
        let resting = self.resting.iter().filter_map(|&(node, property)| {
            let node = usize::from(node);
            Some(AnimChannel {
                node,
                property,
                interpolation: Interpolation::Linear,
                times: vec![0.0],
                values: vec![rest_value(rig, node, property)?],
            })
        });
        let constants = self.constants.iter().map(|c| AnimChannel {
            node: usize::from(c.node),
            property: c.property,
            interpolation: Interpolation::Linear,
            times: vec![0.0],
            values: self
                .values
                .get(usize::from(c.value))
                .copied()
                .into_iter()
                .collect(),
        });
        let tracks = self.tracks.iter().map(|t| {
            let keys = self.keys(t);
            AnimChannel {
                node: usize::from(t.node),
                property: t.property,
                interpolation: t.interpolation,
                times: keys
                    .iter()
                    .filter_map(|f| self.times.get(usize::from(*f)).copied())
                    .collect(),
                values: (0..keys.len()).map(|k| self.value(t, k)).collect(),
            }
        });
        resting
            .chain(constants)
            .chain(tracks)
            .chain(self.raw.iter().cloned())
            .collect()
    }
}

// ---------------------------------------------------------------------------------------
// Compression
// ---------------------------------------------------------------------------------------

/// Courbe prête à compresser : instants croissants, valeurs finies, quaternions unités.
fn clean(channel: &AnimChannel) -> Option<AnimChannel> {
    let mut out = AnimChannel {
        times: Vec::with_capacity(channel.times.len()),
        values: Vec::with_capacity(channel.values.len()),
        ..*channel
    };
    for (t, v) in channel.times.iter().zip(&channel.values) {
        if !t.is_finite() || !v.is_finite() || out.times.last().is_some_and(|last| last >= t) {
            continue;
        }
        let v = if channel.property == AnimProperty::Rotation {
            match v.try_normalize() {
                Some(v) => v,
                None => continue,
            }
        } else {
            *v
        };
        out.times.push(*t);
        out.values.push(v);
    }
    (!out.times.is_empty()).then_some(out)
}

/// Indices des clés à garder pour rester à `tolerance` de la courbe.
fn useful_keys(c: &AnimChannel, tolerance: f32) -> Vec<usize> {
    let near = |a: Vec4, b: Vec4| distance(c.property, a, b) <= tolerance;
    let first = c.values[0];
    if c.values.iter().all(|v| near(first, *v)) {
        return vec![0];
    }
    let mut kept = vec![0];
    let mut anchor = 0;
    if c.interpolation == Interpolation::Step {
        for (i, v) in c.values.iter().enumerate() {
            if !near(c.values[anchor], *v) {
                kept.push(i);
                anchor = i;
            }
        }
        return kept;
    }
    let last = c.values.len() - 1;
    let mut end = 1;
    while end < last {
        let to = end + 1;
        let span = c.times[to] - c.times[anchor];
        let fits = to - anchor <= MAX_SPAN
            && (anchor + 1..to).all(|k| {
                let f = (c.times[k] - c.times[anchor]) / span;
                near(
                    interpolate(c.property, c.values[anchor], c.values[to], f),
                    c.values[k],
                )
            });
        if !fits {
            kept.push(end);
            anchor = end;
        }
        end = to;
    }
    kept.push(last);
    kept
}

/// Un essai : écart visé `budget` par os (m), le plus fin possible si `finest`.
fn pack(channels: &[AnimChannel], rig: &Rig, budget: f32, finest: bool) -> Option<PackedKeys> {
    // 1. Clés gardées, puis instants encore utilisés.
    let tolerance = |c: &AnimChannel| {
        let reach = rig.reach.get(c.node).copied().unwrap_or(1.0);
        let parent = rig.parent_scale.get(c.node).copied().unwrap_or(1.0);
        match c.property {
            AnimProperty::Rotation => budget / reach,
            AnimProperty::Translation => budget / parent,
            // Une échelle déplace la peau en proportion de sa distance.
            AnimProperty::Scale => {
                let own = rig.rest.get(c.node).map_or(1.0, |r| r.scale.max_element());
                budget * own.abs().max(1e-6) / reach
            }
        }
    };
    let kept: Vec<Vec<usize>> = channels
        .iter()
        .map(|c| useful_keys(c, tolerance(c)))
        .collect();
    let mut times: Vec<f32> = channels
        .iter()
        .zip(&kept)
        .filter(|(_, k)| k.len() > 1)
        .flat_map(|(c, k)| k.iter().map(|&i| c.times[i]))
        .collect();
    times.sort_unstable_by(f32::total_cmp);
    times.dedup();
    if times.len() > usize::from(u16::MAX) {
        return None;
    }

    // 2. Valeurs.
    let mut out = PackedKeys::default();
    let mut resting = Vec::new();
    let (mut constants, mut values, mut known) = (Vec::new(), Vec::new(), HashMap::new());
    let (mut tracks, mut frames) = (Vec::new(), Vec::new());
    let (mut ranges, mut data) = (Vec::new(), Vec::new());
    for (c, kept) in channels.iter().zip(&kept) {
        let node = u16::try_from(c.node).ok()?;
        if kept.len() == 1 {
            let value = c.values[0];
            if rest_value(rig, c.node, c.property)
                .is_some_and(|rest| distance(c.property, rest, value) <= tolerance(c) * 0.1)
            {
                resting.push((node, c.property));
                continue;
            }
            let index = *known
                .entry(value.to_array().map(f32::to_bits))
                .or_insert_with(|| {
                    values.push(value);
                    values.len() - 1
                });
            constants.push(Constant {
                node,
                value: u16::try_from(index).ok()?,
                property: c.property,
            });
            continue;
        }
        let mut track = Track {
            node,
            first: u32::try_from(frames.len()).ok()?,
            count: u16::try_from(kept.len()).ok()?,
            data: u32::try_from(data.len()).ok()?,
            range: 0,
            property: c.property,
            interpolation: c.interpolation,
            wide: finest,
        };
        for &k in kept {
            let at = times.partition_point(|t| *t < c.times[k]);
            frames.push(u16::try_from(at).ok()?);
        }
        if c.property == AnimProperty::Rotation {
            track.wide |= NARROW_ANGLE > tolerance(c) * 0.25;
            for &k in kept {
                push_word(
                    pack_rotation(c.values[k], track.wide),
                    track.wide,
                    &mut data,
                );
            }
        } else {
            let of = |k: &usize| c.values[*k].truncate();
            let lo = kept.iter().map(of).fold(Vec3::INFINITY, Vec3::min);
            let hi = kept.iter().map(of).fold(Vec3::NEG_INFINITY, Vec3::max);
            let range = [lo, hi - lo];
            track.wide |= (hi - lo).length() / 65_535.0 > tolerance(c) * 0.25;
            track.range = u16::try_from(ranges.len()).ok()?;
            ranges.push(range);
            for &k in kept {
                push_word(
                    pack_vector(of(&k), range, track.wide),
                    track.wide,
                    &mut data,
                );
            }
        }
        tracks.push(track);
    }
    out.times = times.into();
    out.resting = resting.into();
    out.constants = constants.into();
    out.values = values.into();
    out.tracks = tracks.into();
    out.frames = frames.into();
    out.ranges = ranges.into();
    out.data = data.into();
    Some(out)
}

/// Écart maximal, en mètres, entre les courbes d'origine et `packed`.
fn measure(channels: &[AnimChannel], rig: &Rig, packed: &PackedKeys) -> f32 {
    let mut times: Vec<f32> = channels.iter().flat_map(|c| c.times.clone()).collect();
    times.sort_unstable_by(f32::total_cmp);
    times.dedup();
    let chunks: Vec<&[f32]> = times.chunks(64).collect();
    se_core::par_map(&chunks, 1, |_, chunk| {
        let (mut local, mut a, mut b) = (rig.rest.clone(), Vec::new(), Vec::new());
        let mut worst = 0.0f32;
        for &t in *chunk {
            local.clone_from(&rig.rest);
            apply_raw(channels, t, &mut local);
            globals_into(&rig.parents, &local, &mut a);
            local.clone_from(&rig.rest);
            packed.apply(rig, t, &mut local);
            globals_into(&rig.parents, &local, &mut b);
            for (i, (a, b)) in a.iter().zip(&b).enumerate() {
                worst = worst.max(gap(a, b, rig.shell[i]));
            }
        }
        worst
    })
    .into_iter()
    .fold(0.0, f32::max)
}

/// Écart de la peau (sphère de rayon `shell`) entraînée par un os dans deux poses.
fn gap(a: &Mat4, b: &Mat4, shell: f32) -> f32 {
    let bone = (a.w_axis - b.w_axis).truncate();
    let scale = largest_scale(a).max(1e-6);
    [
        a.x_axis - b.x_axis,
        a.y_axis - b.y_axis,
        a.z_axis - b.z_axis,
    ]
    .iter()
    .map(|d| {
        let turn = d.truncate() * (shell / scale);
        (bone + turn).length().max((bone - turn).length())
    })
    .fold(bone.length(), f32::max)
}

/// Compresse `channels`. Un clip hors norme (trop d'instants différents, ou écart impossible à
/// tenir) est gardé tel quel.
pub(crate) fn compress(channels: &[AnimChannel], rig: &Rig) -> PackedKeys {
    let raw_bytes = raw_size(channels);
    let channels: Vec<AnimChannel> = channels.iter().filter_map(clean).collect();
    let mut budget = TARGET_ERROR;
    for round in 1..=ROUNDS {
        let last = round == ROUNDS;
        let Some(mut packed) = pack(&channels, rig, if last { 0.0 } else { budget }, last) else {
            break;
        };
        packed.error = measure(&channels, rig, &packed);
        packed.raw_bytes = raw_bytes;
        if packed.error <= TARGET_ERROR || (last && packed.error < 2.0 * TARGET_ERROR) {
            return packed;
        }
        budget *= (TARGET_ERROR / packed.error).clamp(0.25, 0.8);
    }
    PackedKeys {
        raw: channels,
        raw_bytes,
        ..PackedKeys::default()
    }
}
