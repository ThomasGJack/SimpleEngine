//! Rémanence : ce qui est calculé une fois pour un objet resservi tant qu'il ne change pas.
//!
//! Chaque image relisait tous les objets de la scène (clé de tri, bornes, empreinte du décor
//! lointain), les triait et les rangeait dans la grille de tri des vues. Avec 200 000 objets
//! immobiles, c'était l'essentiel du temps du processeur. La liste d'objets dit maintenant ce qui a
//! changé ([`InstanceList`](super::InstanceList)) : seul cela est relu. Le résultat est celui d'un
//! calcul complet, ce que les versions de débogage vérifient à chaque image.

use std::collections::{BTreeMap, BTreeSet};

use super::readiness::Shown;
use super::*;

/// Au-delà d'un objet changé sur ce nombre, tout relire coûte moins cher.
const MOST_CHANGED: usize = 3;
/// Au-delà d'un objet sur ce nombre, ce n'est plus du mouvement mais une autre liste.
const MOST_RESTLESS: usize = 8;
/// Images sans bouger avant qu'un objet rejoigne le décor fusionné.
const REST_IMAGES: u64 = 600;
/// Plus long trajet d'un objet entre deux images ; au-delà, c'est un autre objet.
const LONGEST_STEP: f32 = 10.0;
/// Objets par bloc dont la boîte commune est gardée.
const BLOCK: usize = 2048;

/// Ce qu'une image lit d'un objet pour le trier. Ne dépend que de lui et de son modèle.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Prepared {
    /// Clé de tri, avec le numéro du modèle à la place de son rang.
    key: u128,
    pub(super) sphere: Sphere,
    pub(super) aabb: Option<(Vec3, Vec3)>,
    morphs: bool,
}

impl Prepared {
    pub(super) fn new(i: &ModelInstance, model: Option<&GpuModel>) -> Self {
        let veil = i.material.as_ref().is_some_and(MaterialOverride::is_veil);
        // Les voiles à part : leur pipeline est bien plus léger.
        let key = pack_key(draw_key(i), i.model.0) | u128::from(veil) << 101;
        let (sphere, aabb) = model.map_or((Sphere::unknown(), None), |m| instance_bounds(i, m));
        Self {
            key,
            sphere,
            aabb,
            morphs: i.morph_weights.is_some(),
        }
    }

    /// Place vide de la liste.
    fn absent(&self) -> bool {
        (self.key >> 32) as u32 == ModelInstance::ABSENT.model.0
    }

    /// Clé définitive : le rang de dessin du modèle remplace son numéro.
    pub(super) fn ranked(&self, models: &[GpuModel]) -> u128 {
        let model = (self.key >> 32) as u32;
        let rank = models.get(model as usize).map_or(u32::MAX, |m| m.rank);
        self.key & !(u128::from(u32::MAX) << 32) | u128::from(rank) << 32
    }
}

/// Ce que le tri lit d'un modèle : s'il change, ses objets sont relus.
#[derive(Debug, Clone, Copy, PartialEq)]
struct ModelSeen {
    bounds: (Vec3, Vec3),
    radius: f32,
    slack: f32,
    mergeable: bool,
}

impl ModelSeen {
    fn of(model: &GpuModel) -> Self {
        Self {
            bounds: model.bounds,
            radius: model.radius,
            slack: model.slack(),
            mergeable: model.hlod_source.is_some(),
        }
    }

    /// Des bornes illisibles (NaN) sont égales à elles-mêmes.
    fn same(&self, other: &Self) -> bool {
        let bits = |s: &Self| {
            let (lo, hi) = s.bounds;
            [lo.x, lo.y, lo.z, hi.x, hi.y, hi.z, s.radius, s.slack].map(f32::to_bits)
        };
        bits(self) == bits(other) && self.mergeable == other.mergeable
    }
}

/// Objets à relire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Changed {
    All,
    /// Places triées, sans double.
    Some(Vec<u32>),
}

/// Contenu d'un carré du décor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct CellSum {
    pub(super) hash: u64,
    pub(super) lo: Vec3,
    pub(super) hi: Vec3,
    pub(super) count: u32,
    /// Un objet en est parti : la boîte peut être trop grande.
    pub(super) loose: bool,
}

impl CellSum {
    const EMPTY: Self = Self {
        hash: 0,
        lo: Vec3::MAX,
        hi: Vec3::MIN,
        count: 0,
        loose: false,
    };

    fn add(&mut self, (_, hash, center, radius): &HlodInfo) {
        self.hash = self.hash.wrapping_add(*hash);
        self.lo = self.lo.min(*center - Vec3::splat(*radius));
        self.hi = self.hi.max(*center + Vec3::splat(*radius));
        self.count += 1;
    }

    fn merge(&mut self, other: &Self) {
        self.hash = self.hash.wrapping_add(other.hash);
        self.lo = self.lo.min(other.lo);
        self.hi = self.hi.max(other.hi);
        self.count += other.count;
    }
}

/// Carrés qui contiennent des objets fusionnables.
#[derive(Debug, Default)]
pub(super) struct Cells {
    /// Carré d'indice 0 de la grille dense, et sa taille ; (0, 0) : aucun carré.
    pub(super) min: (i32, i32),
    pub(super) size: (usize, usize),
    pub(super) sums: BTreeMap<(i32, i32), CellSum>,
}

impl Cells {
    fn slot(&self, cell: (i32, i32)) -> usize {
        (cell.0 - self.min.0) as usize + (cell.1 - self.min.1) as usize * self.size.0
    }

    fn covers(&self, cell: (i32, i32)) -> bool {
        let x = i64::from(cell.0) - i64::from(self.min.0);
        let z = i64::from(cell.1) - i64::from(self.min.1);
        (0..self.size.0 as i64).contains(&x) && (0..self.size.1 as i64).contains(&z)
    }

    /// Cumul par carré dans une grille dense (bien plus rapide qu'une table de hachage sur des
    /// centaines de milliers d'objets) ; au-delà de 4 M de carrés, aucun.
    fn of(info: &[Option<HlodInfo>]) -> Self {
        let (mut min, mut max) = ((i32::MAX, i32::MAX), (i32::MIN, i32::MIN));
        for (lo, hi) in par_chunks(info, |part, _| {
            let (mut lo, mut hi) = ((i32::MAX, i32::MAX), (i32::MIN, i32::MIN));
            for (cell, ..) in part.iter().flatten() {
                lo = (lo.0.min(cell.0), lo.1.min(cell.1));
                hi = (hi.0.max(cell.0), hi.1.max(cell.1));
            }
            (lo, hi)
        }) {
            min = (min.0.min(lo.0), min.1.min(lo.1));
            max = (max.0.max(hi.0), max.1.max(hi.1));
        }
        let width = i64::from(max.0) - i64::from(min.0) + 1;
        let depth = i64::from(max.1) - i64::from(min.1) + 1;
        if min.0 > max.0 || width * depth > 1 << 22 {
            return Self::default();
        }
        let mut cells = Self {
            min,
            size: (width as usize, depth as usize),
            sums: BTreeMap::new(),
        };
        let count = cells.size.0 * cells.size.1;
        let mut grid = vec![CellSum::EMPTY; count];
        for (k, part) in par_chunks(info, |part, _| {
            let mut local = vec![CellSum::EMPTY; count];
            for i in part.iter().flatten() {
                local[cells.slot(i.0)].add(i);
            }
            local
        })
        .into_iter()
        .enumerate()
        {
            if k == 0 {
                grid = part;
                continue;
            }
            for (e, l) in grid.iter_mut().zip(part) {
                e.merge(&l);
            }
        }
        cells.sums = (grid.into_iter().enumerate())
            .filter(|(_, e)| e.count > 0)
            .map(|(k, e)| {
                let (x, z) = (k % cells.size.0, k / cells.size.0);
                ((min.0 + x as i32, min.1 + z as i32), e)
            })
            .collect();
        cells
    }

    /// Un objet passe de `old` à `new`. Faux si la grille ne le contient plus.
    fn replace(&mut self, old: Option<&HlodInfo>, new: Option<&HlodInfo>) -> bool {
        if let Some((cell, hash, ..)) = old
            && let Some(sum) = self.sums.get_mut(cell)
        {
            sum.hash = sum.hash.wrapping_sub(*hash);
            sum.count -= 1;
            sum.loose = true;
            if sum.count == 0 {
                self.sums.remove(cell);
            }
        }
        if let Some(new) = new {
            if !self.covers(new.0) {
                return false;
            }
            self.sums.entry(new.0).or_insert(CellSum::EMPTY).add(new);
        }
        true
    }

    /// Refait la boîte exacte des carrés de `wanted`.
    pub(super) fn tighten(&mut self, info: &[Option<HlodInfo>], wanted: &BTreeSet<(i32, i32)>) {
        if wanted.is_empty() {
            return;
        }
        let mut marked = vec![false; self.size.0 * self.size.1];
        for cell in wanted {
            marked[self.slot(*cell)] = true;
        }
        let parts = par_chunks(info, |part, _| {
            let mut sums: BTreeMap<(i32, i32), CellSum> = BTreeMap::new();
            for i in part.iter().flatten() {
                if marked[self.slot(i.0)] {
                    sums.entry(i.0).or_insert(CellSum::EMPTY).add(i);
                }
            }
            sums
        });
        for cell in wanted {
            let mut exact = CellSum::EMPTY;
            for sum in parts.iter().filter_map(|p| p.get(cell)) {
                exact.merge(sum);
            }
            self.sums.insert(*cell, exact);
        }
    }
}

/// Objets dessinés un par un, dans l'ordre de dessin.
#[derive(Debug, Default)]
pub(super) struct Sorted {
    /// Ce qui suit est à jour pour l'image d'avant.
    valid: bool,
    /// Objets laissés au décor fusionné exclus (`None` : aucun).
    pub(super) kept: Option<Vec<u32>>,
    /// Carrés fusionnés, après les objets.
    merged: Vec<Prepared>,
    /// Places dans la liste (objets gardés, puis carrés), dans l'ordre de dessin.
    pub(super) sorted: Vec<u32>,
    pub(super) keys: Vec<u128>,
    pub(super) spheres: Vec<Sphere>,
    /// Début de chaque suite de même clé.
    pub(super) heads: Vec<u32>,
    /// Place de chaque objet de la scène dans l'ordre de dessin ; `u32::MAX` : fusionné.
    place_of: Vec<u32>,
    /// Boîte des objets dessinés de chaque bloc.
    blocks: Vec<Option<(Vec3, Vec3)>>,
    /// Places de l'ordre de dessin dont la sphère vient de changer ; `None` : tout a changé.
    pub(super) moved: Option<Vec<u32>>,
}

impl Sorted {
    /// Un objet dessiné a une clé qui remplit `test`.
    pub(super) fn any_key(&self, test: impl Fn(u128) -> bool) -> bool {
        self.heads.iter().any(|&k| test(self.keys[k as usize]))
    }

    /// Suites d'objets de même clé, pour les clés qui remplissent `test`.
    pub(super) fn runs(
        &self,
        test: impl Fn(u128) -> bool,
    ) -> impl Iterator<Item = std::ops::Range<usize>> {
        let ends = self.heads.iter().skip(1).map(|&k| k as usize);
        (self.heads.iter().map(|&k| k as usize))
            .zip(ends.chain([self.keys.len()]))
            .filter(move |(start, _)| test(self.keys[*start]))
            .map(|(start, end)| start..end)
    }

    /// Ce qui est à l'écran pendant que des pipelines se préparent, rangé à part : rien n'en est
    /// gardé. `sorted` désigne alors les objets de `shown`. Renvoie leur boîte.
    pub(super) fn sort_shown(
        &mut self,
        shown: &Shown<'_>,
        models: &[GpuModel],
    ) -> Option<(Vec3, Vec3)> {
        *self = Self::default();
        let all: Vec<Prepared> = (shown.instances.iter())
            .map(|i| Prepared::new(i, models.get(i.model.0 as usize)))
            .collect();
        let key = |k: usize| {
            let layers = u128::from(shown.without_layers[k]) << 98;
            all[k].ranked(models) & !layers
        };
        group_by_key(all.len(), key, &mut self.sorted, &mut self.keys);
        self.spheres = (self.sorted.iter().map(|&k| all[k as usize].sphere)).collect();
        self.find_heads();
        all.iter().fold(None, |sum, p| join(sum, p.aabb))
    }

    fn find_heads(&mut self) {
        let keys = &self.keys;
        self.heads.clear();
        (self.heads).extend((0..keys.len() as u32).filter(|&k| {
            let k = k as usize;
            k == 0 || keys[k] != keys[k - 1]
        }));
    }
}

/// Objet passé d'une part de carré à une autre.
pub(super) type Move = (u32, Option<HlodInfo>, Option<HlodInfo>);

/// État gardé d'une image à l'autre.
#[derive(Debug, Default)]
pub(super) struct Steady {
    /// Référence de la dernière liste lue, et ce qui en différait ; 0 : rien de gardé.
    base: u64,
    touched: Vec<u32>,
    models: Vec<ModelSeen>,
    pub(super) prepared: Vec<Prepared>,
    /// Carré, empreinte, centre et rayon de chaque objet (`None` : jamais fusionné).
    pub(super) info: Vec<Option<HlodInfo>>,
    pub(super) cells: Cells,
    /// Mémoire de `info` à l'image d'avant.
    before: Vec<Option<HlodInfo>>,
    /// Objets qui ont bougé il y a peu, jamais fusionnés : image où ils rejoignent leur carré, et
    /// ce qui a été lu d'eux.
    restless: BTreeMap<u32, (u64, HlodInfo)>,
    /// Objets qui ont changé de couleur ou de matière sans bouger : image où c'est oublié. Une
    /// fois, ils restent dans leur carré ; une deuxième, ce sont des objets remuants.
    repainted: BTreeMap<u32, u64>,
    /// Images lues.
    image: u64,
    /// `info` et `cells` sont à jour.
    surveyed: bool,
    morphs: usize,
    /// Places vides de la liste.
    pub(super) absent: usize,
    pub(super) list: Sorted,
    /// Objets dont le carré a changé depuis le dernier choix des objets gardés.
    regrouped: Option<Vec<u32>>,
    /// Objets dont la part dans les carrés vient de changer : place, avant, après. `None` : on ne
    /// sait pas, ou trop.
    pub(super) moves: Option<Vec<Move>>,
    /// Objets d'un carré fusionné dessinés à part, triés.
    pub(super) extras: Vec<u32>,
    /// Carrés fusionnés dessinés à la dernière image.
    active: Vec<(i32, i32)>,
}

pub(super) fn join(a: Option<(Vec3, Vec3)>, b: Option<(Vec3, Vec3)>) -> Option<(Vec3, Vec3)> {
    match (a, b) {
        (Some((lo, hi)), Some((a, b))) => Some((lo.min(a), hi.max(b))),
        (a, b) => a.or(b),
    }
}

/// Égalité où une valeur illisible (NaN) est égale à elle-même.
#[cfg(debug_assertions)]
fn same<T: PartialEq + std::fmt::Debug>(a: &T, b: &T) -> bool {
    a == b || format!("{a:?}") == format!("{b:?}")
}

/// Carré, empreinte et taille d'un objet qui peut se fondre dans le décor lointain.
fn hlod_info(i: &ModelInstance, model: Option<&GpuModel>) -> Option<HlodInfo> {
    let model = model?;
    let (transparent, layers_and_style, shader, outline, _, lamp) = draw_key(i);
    if transparent
        || lamp
        || layers_and_style
        || shader.is_some()
        || outline
        || i.pose.is_some()
        || i.joints.is_some()
        || i.morph_weights.is_some()
        || model.hlod_source.is_none()
        || i.material.as_ref().is_some_and(|m| {
            m.shading != ShadingModel::Standard
                || m.pattern != SurfacePattern::None
                || m.toon
                || m.emissive != [0.0; 3]
        })
    {
        return None;
    }
    let center = i
        .transform
        .transform_point3((model.bounds.0 + model.bounds.1) * 0.5);
    let scale = i
        .transform
        .x_axis
        .truncate()
        .length()
        .max(i.transform.y_axis.truncate().length())
        .max(i.transform.z_axis.truncate().length());
    Some((
        hlod::hlod_cell(center),
        hlod::instance_hash(i),
        center,
        model.radius * scale,
    ))
}

impl Steady {
    /// Oublie tout : la prochaine image relit chaque objet.
    pub(super) fn forget(&mut self) {
        self.base = 0;
        self.list.valid = false;
    }

    /// Ce qui a changé dans `frame` depuis la dernière image lue. Rien n'est gardé tant que
    /// [`Self::survey`] n'a pas suivi.
    pub(super) fn changes(&mut self, frame: &Frame3d<'_>, models: &[GpuModel]) -> Changed {
        let known = std::mem::take(&mut self.base);
        let before = std::mem::take(&mut self.touched);
        let len = frame.instances.len();
        let Some(unchanged) = frame.unchanged.filter(|u| u.describes(frame.instances)) else {
            return Changed::All;
        };
        let (base, touched) = unchanged.state();
        let since = unchanged.since(known).filter(|places| {
            let count = before.len() + places.iter().map(|p| p.len()).sum::<usize>();
            count < len / MOST_CHANGED + 64
        });
        let was = self.prepared.len();
        let changed = if let Some(since) = since {
            let mut places: Vec<u32> = (before
                .into_iter()
                .chain(since.into_iter().flatten().copied()))
            .chain(was.min(len) as u32..len as u32)
            .filter(|i| (*i as usize) < len)
            .collect();
            let other: Vec<bool> = (self.models.iter().zip(models))
                .map(|(seen, m)| !m.merged && !seen.same(&ModelSeen::of(m)))
                .collect();
            if other.contains(&true) || models.len() < self.models.len() {
                let all = |p: &Prepared| other.get((p.key >> 32) as u32 as usize) != Some(&false);
                let again = par_chunks(&self.prepared, |part, start| {
                    let found = part.iter().enumerate().filter(|(_, p)| all(p));
                    found.map(|(k, _)| (start + k) as u32).collect::<Vec<_>>()
                });
                places.extend(again.into_iter().flatten().filter(|i| (*i as usize) < len));
            }
            places.sort_unstable();
            places.dedup();
            Changed::Some(places)
        } else {
            Changed::All
        };
        self.base = base;
        self.touched = touched.to_vec();
        changed
    }

    /// Relit les objets de `changed` : clés, bornes et, avec `hlod`, carrés du décor.
    pub(super) fn survey(
        &mut self,
        (frame, changed): (&Frame3d<'_>, &Changed),
        models: &[GpuModel],
        hlod: bool,
    ) {
        let all = frame.instances;
        let model = |i: &ModelInstance| models.get(i.model.0 as usize);
        self.models.clear();
        self.models.extend(models.iter().map(ModelSeen::of));
        let Changed::Some(places) = changed else {
            par_fill(&mut self.prepared, all.len(), |k| {
                Prepared::new(&all[k], model(&all[k]))
            });
            let count = |test: fn(&Prepared) -> bool| -> usize {
                par_chunks(&self.prepared, |part, _| {
                    part.iter().filter(|p| test(p)).count()
                })
                .into_iter()
                .sum()
            };
            (self.morphs, self.absent) = (count(|p| p.morphs), count(Prepared::absent));
            self.list.valid = false;
            self.survey_cells(frame, None, models, hlod);
            return;
        };
        let was = self.prepared.len();
        if was != all.len() {
            self.list.valid = false;
            for gone in self.prepared.get(all.len()..).unwrap_or_default() {
                self.morphs -= usize::from(gone.morphs);
                self.absent -= usize::from(gone.absent());
            }
            self.prepared.resize(all.len(), Prepared::default());
        }
        let mut moved = self.list.moved.take().unwrap_or_default();
        moved.clear();
        let mut blocks = Vec::new();
        for &k in places {
            let k = k as usize;
            let new = Prepared::new(&all[k], model(&all[k]));
            let old = std::mem::replace(&mut self.prepared[k], new);
            self.morphs = self.morphs + usize::from(new.morphs) - usize::from(old.morphs);
            self.absent = self.absent + usize::from(new.absent()) - usize::from(old.absent());
            if old.key != new.key {
                self.list.valid = false;
            }
            if self.list.valid && old != new {
                let place = self.list.place_of[k];
                if let Some(sphere) = self.list.spheres.get_mut(place as usize) {
                    *sphere = new.sphere;
                    moved.push(place);
                    blocks.push(k / BLOCK);
                }
            }
        }
        self.list.moved = Some(moved);
        if self.list.valid {
            blocks.dedup();
            for block in blocks {
                self.list.blocks[block] = self.block_bounds(block);
            }
        }
        self.survey_cells(frame, Some(places), models, hlod);
    }

    /// Boîte des objets dessinés d'un bloc.
    fn block_bounds(&self, block: usize) -> Option<(Vec3, Vec3)> {
        let start = block * BLOCK;
        let end = (start + BLOCK).min(self.prepared.len());
        (self.prepared[start..end].iter())
            .zip(&self.list.place_of[start..end])
            .filter(|(_, place)| **place != u32::MAX)
            .fold(None, |sum, (p, _)| join(sum, p.aabb))
    }

    fn survey_cells(
        &mut self,
        frame: &Frame3d<'_>,
        places: Option<&Vec<u32>>,
        models: &[GpuModel],
        hlod: bool,
    ) {
        let all = frame.instances;
        let read = |k: usize| hlod_info(&all[k], models.get(all[k].model.0 as usize));
        let known = std::mem::take(&mut self.surveyed);
        self.moves = None;
        if !hlod {
            return;
        }
        self.surveyed = true;
        self.image += 1;
        if let (true, Some(places)) = (known, places) {
            let mut regrouped = self.regrouped.take().unwrap_or_default();
            let mut fits = true;
            let mut moves: Vec<Move> = Vec::new();
            for (k, gone) in (0..).zip(&self.info).skip(all.len()) {
                fits &= self.cells.replace(gone.as_ref(), None);
                moves.push((k, *gone, None));
            }
            self.info.resize(all.len(), None);
            self.restless.retain(|k, _| (*k as usize) < all.len());
            let rested = self.rested();
            for &k in places.iter().chain(&rested) {
                let new = self.settle(k, read(k as usize));
                let old = std::mem::replace(&mut self.info[k as usize], new);
                if old != new {
                    fits &= self.cells.replace(old.as_ref(), new.as_ref());
                    regrouped.push(k);
                    moves.push((k, old, new));
                }
            }
            self.regrouped = Some(regrouped);
            self.note(moves);
            if fits {
                return;
            }
        } else {
            let mut before = std::mem::take(&mut self.before);
            std::mem::swap(&mut before, &mut self.info);
            par_fill(&mut self.info, all.len(), read);
            if !known {
                self.repainted.clear();
                self.restless.clear();
            }
            self.rested();
            self.restless.retain(|k, _| (*k as usize) < all.len());
            let info = &self.info;
            let changed = par_chunks(if known { &before } else { &[] }, |part, start| {
                let places = (start as u32..).zip(part);
                let moved = places.filter(|(k, old)| info.get(*k as usize) != Some(old));
                moved.map(|(k, _)| k).collect::<Vec<u32>>()
            })
            .concat();
            let changed: Vec<u32> = (changed.into_iter())
                .filter(|&k| (k as usize) < all.len())
                .collect();
            let mut moves = None;
            // Une liste remaniée n'est pas une foule qui bouge.
            if changed.len() > all.len() / MOST_RESTLESS + 64 {
                self.repainted.clear();
                self.restless.clear();
            } else {
                let gone = (0..).zip(&before).skip(all.len());
                let mut found: Vec<Move> = gone.map(|(k, old)| (k, *old, None)).collect();
                for k in changed {
                    let new = self.info[k as usize];
                    self.info[k as usize] = before[k as usize];
                    self.info[k as usize] = self.settle(k, new);
                    found.push((k, before[k as usize], self.info[k as usize]));
                }
                let born = (0..).zip(&self.info).skip(before.len());
                found.extend(born.map(|(k, new)| (k, None, *new)));
                moves = known.then_some(found);
            }
            self.before = before;
            if let Some(moves) = moves {
                self.note(moves);
            }
        }
        self.regrouped = None;
        self.cells = Cells::of(&self.info);
    }

    /// Retient ce qui a changé de part, tant que réparer les carrés coûte moins que les refaire.
    fn note(&mut self, mut moves: Vec<Move>) {
        moves.retain(|(_, old, new)| old != new);
        self.moves = (moves.len() <= self.info.len() / MOST_RESTLESS + 64).then_some(moves);
    }

    /// Les objets à part ne sont plus les mêmes : ceux à dessiner sont à choisir de nouveau.
    pub(super) fn choose_again(&mut self) {
        self.regrouped = None;
    }

    /// Ce que l'objet `k`, lu `new`, donne à son carré : rien tant qu'il bouge. Sinon, un seul
    /// objet en mouvement ferait redessiner un par un tous ceux de son carré.
    fn settle(&mut self, k: u32, new: Option<HlodInfo>) -> Option<HlodInfo> {
        let old = self.restless.get(&k).map(|(_, seen)| *seen);
        let old = old.or(self.info[k as usize]);
        let (Some(was), Some(now)) = (old, new) else {
            self.restless.remove(&k);
            return new;
        };
        let same_object = (was.3 - now.3).abs() <= now.3 * 1e-3
            && was.2.distance_squared(now.2) <= LONGEST_STEP * LONGEST_STEP;
        if !same_object {
            self.restless.remove(&k);
            return new;
        }
        if was.1 != now.1 {
            let until = self.image + REST_IMAGES;
            if was.2 == now.2
                && !self.restless.contains_key(&k)
                && self.repainted.insert(k, until).is_none()
            {
                return new;
            }
            self.restless.insert(k, (until, now));
        }
        (!self.restless.contains_key(&k)).then_some(now)
    }

    /// Objets qui n'ont plus bougé depuis assez longtemps : ils rejoignent leur carré.
    fn rested(&mut self) -> Vec<u32> {
        let image = self.image;
        if !image.is_multiple_of(16) {
            return Vec::new();
        }
        self.repainted.retain(|_, until| *until > image);
        let rested = self
            .restless
            .extract_if(.., |_, (until, _)| *until <= image);
        rested.map(|(k, _)| k).collect()
    }

    /// Objets qu'aucun carré de `active` ne remplace, dans l'ordre de la scène. Vrai si le choix
    /// est celui de l'image d'avant.
    pub(super) fn choose(&mut self, active: &[(i32, i32)]) -> bool {
        let regrouped = self.regrouped.replace(Vec::new());
        let before = std::mem::replace(&mut self.active, active.to_vec());
        if active.is_empty() && self.absent == 0 {
            return self.list.kept.take().is_none();
        }
        let mut hidden = vec![false; self.cells.size.0 * self.cells.size.1];
        for cell in active {
            hidden[self.cells.slot(*cell)] = true;
        }
        let keeps = |k: usize, i: &Option<HlodInfo>| {
            active.is_empty()
                || i.as_ref().is_none_or(|i| !hidden[self.cells.slot(i.0)])
                || self.extras.binary_search(&(k as u32)).is_ok()
        };
        if active == before
            && self.list.valid
            && self.list.kept.is_some()
            && regrouped.is_some_and(|r| {
                r.iter().all(|&k| {
                    let was = self
                        .list
                        .place_of
                        .get(k as usize)
                        .is_some_and(|p| *p != u32::MAX);
                    active.is_empty()
                        || (self.info.get(k as usize)).is_some_and(|i| keeps(k as usize, i) == was)
                })
            })
        {
            return true;
        }
        let kept = par_chunks(&self.prepared, |part, start| {
            let kept = (start..)
                .zip(part)
                .filter(|(k, p)| !p.absent() && (active.is_empty() || keeps(*k, &self.info[*k])));
            kept.map(|(k, _)| k as u32).collect::<Vec<u32>>()
        })
        .concat();
        self.list.kept = Some(kept);
        false
    }

    /// Range les objets gardés puis les carrés `merged` par clé, sauf si l'ordre d'avant est
    /// encore bon. `same` : mêmes objets gardés.
    pub(super) fn sort(&mut self, merged: &[ModelInstance], models: &[GpuModel], same: bool) {
        let list = &mut self.list;
        let extra: Vec<Prepared> = merged
            .iter()
            .map(|i| Prepared::new(i, models.get(i.model.0 as usize)))
            .collect();
        if list.valid && same && list.merged == extra {
            return;
        }
        list.valid = true;
        list.moved = None;
        let count = list.kept.as_ref().map_or(self.prepared.len(), Vec::len);
        let (kept, prepared) = (&list.kept, &self.prepared);
        let scene = |k: usize| kept.as_ref().map_or(k, |kept| kept[k] as usize);
        let read = |k: usize| match k.checked_sub(count) {
            Some(k) => &extra[k],
            None => &prepared[scene(k)],
        };
        group_by_key(
            count + extra.len(),
            |k| read(k).ranked(models),
            &mut list.sorted,
            &mut list.keys,
        );
        let sorted = &list.sorted;
        par_fill(&mut list.spheres, sorted.len(), |k| {
            read(sorted[k] as usize).sphere
        });
        list.place_of.clear();
        list.place_of.resize(self.prepared.len(), u32::MAX);
        for (place, &k) in sorted.iter().enumerate() {
            if (k as usize) < count {
                list.place_of[scene(k as usize)] = place as u32;
            }
        }
        list.find_heads();
        list.merged = extra;
        let blocks = self.prepared.len().div_ceil(BLOCK);
        let mut bounds = std::mem::take(&mut self.list.blocks);
        bounds.clear();
        bounds.extend((0..blocks).map(|b| self.block_bounds(b)));
        self.list.blocks = bounds;
    }

    /// Les rangs des modèles ont changé : l'ordre de dessin est à refaire.
    pub(super) fn ranks_changed(&mut self) {
        self.list.valid = false;
    }

    /// Boîte de tout ce qui est dessiné, carrés fusionnés compris.
    pub(super) fn bounds(&self) -> Option<(Vec3, Vec3)> {
        let merged = self.list.merged.iter().map(|p| p.aabb);
        (self.list.blocks.iter().copied().chain(merged)).fold(None, join)
    }

    /// Un objet a des blend shapes.
    pub(super) fn any_morphs(&self) -> bool {
        self.morphs > 0
    }

    /// Compare tout ce qui est gardé à un calcul complet.
    #[cfg(debug_assertions)]
    pub(super) fn verify(&self, frame: &Frame3d<'_>, models: &[GpuModel]) {
        for (k, i) in frame.instances.iter().enumerate() {
            let model = models.get(i.model.0 as usize);
            let fresh = Prepared::new(i, model);
            assert!(
                same(&fresh, &self.prepared[k]),
                "objet {k} changé sans être noté : {fresh:?} au lieu de {:?}",
                self.prepared[k]
            );
            if self.surveyed {
                let now = hlod_info(i, model);
                let resting = self
                    .restless
                    .get(&(k as u32))
                    .is_some_and(|r| now == Some(r.1));
                let expected = if resting { None } else { now };
                assert_eq!(expected, self.info[k], "objet {k}");
            }
        }
        if self.surveyed {
            let fresh = Cells::of(&self.info);
            assert_eq!(fresh.sums.len(), self.cells.sums.len(), "carrés");
            for ((a, x), (b, y)) in fresh.sums.iter().zip(&self.cells.sums) {
                assert_eq!((a, x.hash, x.count), (b, y.hash, y.count), "carré");
                let inside = y.lo.cmple(x.lo).all() && y.hi.cmpge(x.hi).all();
                assert!(
                    inside && (y.loose || (x.lo, x.hi) == (y.lo, y.hi)),
                    "{x:?} {y:?}"
                );
            }
        }
        let list = &self.list;
        let count = list.kept.as_ref().map_or(self.prepared.len(), Vec::len);
        for (place, &k) in list.sorted.iter().enumerate() {
            if (k as usize) < count {
                let k = list.kept.as_ref().map_or(k, |kept| kept[k as usize]) as usize;
                let p = &self.prepared[k];
                assert_eq!(
                    list.keys[place],
                    p.ranked(models) >> 32,
                    "ordre de l'objet {k}"
                );
                assert!(
                    same(&list.spheres[place], &p.sphere),
                    "sphère de l'objet {k}"
                );
                assert_eq!(list.place_of[k] as usize, place);
            }
        }
        for (b, known) in list.blocks.iter().enumerate() {
            assert!(same(&self.block_bounds(b), known), "boîte du bloc {b}");
        }
    }
}
