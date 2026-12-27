//! D'où chaque photo a été prise : les points communs entre les photos donnent la place des
//! appareils et un nuage de points, à une échelle près.

use std::collections::HashMap;

use glam::{DMat3, DVec2, DVec3};
use rayon::prelude::*;

use super::bundle::{Sight, adjust};
use super::features::Features;
use super::solve::{Dice, five_points, middle, sampson, split, three_points};
use crate::geom::Camera;
use crate::{PhotoError, Picture};

/// Écart toléré entre un point et sa projection, en pixels.
const NEAR: f64 = 3.0;

/// Paires de départ essayées au plus.
const STARTS: usize = 6;

/// Point commun à plusieurs photos.
#[derive(Debug, Clone)]
pub struct Landmark {
    /// Position.
    pub at: DVec3,
    /// Photos qui le voient, et où.
    pub seen: Vec<(u32, DVec2)>,
}

/// Séance reconstituée.
#[derive(Debug, Clone, Default)]
pub struct Layout {
    /// Un appareil par photo ; `None` pour celles qui n'ont pas pu être placées.
    pub cameras: Vec<Option<Camera>>,
    /// Nuage de points.
    pub points: Vec<Landmark>,
}

struct Pair {
    a: usize,
    b: usize,
    links: Vec<[u32; 2]>,
}

/// Matrice essentielle d'une paire par tirages ; rend aussi les liens gardés.
fn relate(
    a: &[DVec2],
    b: &[DVec2],
    limit: f64,
    tries: usize,
    seed: u64,
) -> Option<(DMat3, Vec<usize>)> {
    if a.len() < 12 {
        return None;
    }
    let l2 = limit * limit;
    let score = |e: &DMat3| {
        a.iter()
            .zip(b)
            .map(|(a, b)| sampson(e, *a, *b).min(l2))
            .sum::<f64>()
    };
    let mut dice = Dice::new(seed + 1);
    let mut best = (f64::MAX, DMat3::ZERO);
    let (mut i, mut stop) = (0, tries);
    while i < stop {
        i += 1;
        let s = dice.pick::<5>(a.len());
        for e in five_points(&s.map(|i| a[i]), &s.map(|i| b[i])) {
            let c = score(&e);
            if c < best.0 {
                best = (c, e);
                let good = a
                    .iter()
                    .zip(b)
                    .filter(|(a, b)| sampson(&e, **a, **b) < l2)
                    .count() as f64
                    / a.len() as f64;
                let need = (1e-3f64).ln() / (1.0 - good.powi(5)).max(1e-9).ln();
                stop = (need.ceil() as usize).clamp(20, tries);
            }
        }
    }
    let keep: Vec<usize> = (0..a.len())
        .filter(|&i| sampson(&best.1, a[i], b[i]) < l2)
        .collect();
    (keep.len() >= 12).then_some((best.1, keep))
}

/// Place un appareil devant des points connus.
fn place(world: &[DVec3], view: &[DVec2], limit: f64, seed: u64) -> Option<(DMat3, DVec3, usize)> {
    if world.len() < 8 {
        return None;
    }
    let l2 = limit * limit;
    let gap = |r: &DMat3, t: DVec3, i: usize| {
        let v = *r * world[i] + t;
        if v.z > 1e-9 {
            (v.truncate() / v.z).distance_squared(view[i])
        } else {
            f64::MAX
        }
    };
    let mut dice = Dice::new(seed + 77);
    let mut best: Option<(f64, DMat3, DVec3)> = None;
    let (mut i, mut stop) = (0, 3000);
    while i < stop {
        i += 1;
        let s = dice.pick::<3>(world.len());
        for (r, t) in three_points(&s.map(|i| world[i]), &s.map(|i| view[i])) {
            let c: f64 = (0..world.len()).map(|i| gap(&r, t, i).min(l2)).sum();
            if best.is_none_or(|b| c < b.0) {
                best = Some((c, r, t));
                let good = (0..world.len()).filter(|&i| gap(&r, t, i) < l2).count() as f64
                    / world.len() as f64;
                let need = (1e-4f64).ln() / (1.0 - good.powi(3)).max(1e-9).ln();
                stop = (need.ceil() as usize).clamp(30, 3000);
            }
        }
    }
    let (_, r, t) = best?;
    let n = (0..world.len()).filter(|&i| gap(&r, t, i) < l2).count();
    Some((r, t, n))
}

/// Point le plus proche de plusieurs rayons, s'il tombe devant et près de chaque pixel.
fn meet(cameras: &[Option<Camera>], seen: &[(u32, DVec2)], limit: f64) -> Option<DVec3> {
    let rays: Vec<(DVec3, DVec3)> = seen
        .iter()
        .filter_map(|(c, px)| cameras[*c as usize].map(|c| (c.center(), c.ray(*px))))
        .collect();
    let mut open = 1f64;
    for (i, a) in rays.iter().enumerate() {
        for b in &rays[..i] {
            open = open.min(a.1.dot(b.1));
        }
    }
    // Au moins 1,5° entre deux rayons.
    if rays.len() < 2 || open > 1.5f64.to_radians().cos() {
        return None;
    }
    let mut m = DMat3::ZERO;
    let mut v = DVec3::ZERO;
    for (o, d) in rays {
        let p = DMat3::IDENTITY - DMat3::from_cols(d * d.x, d * d.y, d * d.z);
        m += p;
        v += p * o;
    }
    let p = m.inverse() * v;
    seen.iter()
        .all(|(c, px)| {
            cameras[*c as usize]
                .is_none_or(|c| c.project(p).is_some_and(|q| q.distance(*px) < limit))
        })
        .then_some(p)
}

#[derive(Default)]
struct Work<'a> {
    features: &'a [Features],
    /// Un point commun : (photo, point remarquable).
    tracks: Vec<Vec<(u32, u32)>>,
    /// Pour chaque photo : (point commun, point remarquable).
    of: Vec<Vec<(u32, u32)>>,
    cameras: Vec<Option<Camera>>,
    /// Position d'un point commun et photos retenues.
    solid: Vec<Option<DVec3>>,
    /// Observations écartées.
    bad: std::collections::HashSet<(u32, u32)>,
}

impl Work<'_> {
    fn px(&self, photo: u32, spot: u32) -> DVec2 {
        let [x, y] = self.features[photo as usize].at[spot as usize];
        DVec2::new(f64::from(x), f64::from(y))
    }

    fn sights(&self, track: usize) -> Vec<(u32, DVec2)> {
        self.tracks[track]
            .iter()
            .filter(|(c, _)| {
                self.cameras[*c as usize].is_some() && !self.bad.contains(&(track as u32, *c))
            })
            .map(|(c, f)| (*c, self.px(*c, *f)))
            .collect()
    }

    fn triangulate(&mut self, limit: f64) {
        let new: Vec<Option<DVec3>> = (0..self.tracks.len())
            .into_par_iter()
            .map(|t| match self.solid[t] {
                Some(p) => Some(p),
                None => {
                    let mut seen = self.sights(t);
                    while seen.len() >= 2 {
                        if let Some(p) = meet(&self.cameras, &seen, limit) {
                            return Some(p);
                        }
                        // Une observation fausse suffit à tout gâcher : essayer sans chacune.
                        if seen.len() == 2 {
                            break;
                        }
                        for skip in 0..seen.len() {
                            let mut some = seen.clone();
                            some.remove(skip);
                            if let Some(p) = meet(&self.cameras, &some, limit) {
                                return Some(p);
                            }
                        }
                        seen.pop();
                    }
                    None
                }
            })
            .collect();
        self.solid = new;
    }

    /// Écarte les observations trop loin et les points mal vus.
    fn clean(&mut self, limit: f64) {
        for t in 0..self.tracks.len() {
            let Some(p) = self.solid[t] else { continue };
            for (c, px) in self.sights(t) {
                let far = self.cameras[c as usize]
                    .and_then(|c| c.project(p))
                    .is_none_or(|q| q.distance(px) > limit);
                if far {
                    self.bad.insert((t as u32, c));
                }
            }
            let seen = self.sights(t);
            let near = self.solid[t].is_some_and(|p| {
                let rays: Vec<DVec3> = seen
                    .iter()
                    .filter_map(|(c, _)| self.cameras[*c as usize])
                    .map(|c| (p - c.center()).normalize_or_zero())
                    .collect();
                rays.iter().enumerate().any(|(i, a)| {
                    rays[..i]
                        .iter()
                        .any(|b| a.dot(*b) < 1.5f64.to_radians().cos())
                })
            });
            if !near {
                self.solid[t] = None;
                self.bad.retain(|(k, _)| *k as usize != t);
            }
        }
    }

    fn bundle(&mut self, lens: bool, rounds: usize) {
        let index: Vec<usize> = (0..self.cameras.len())
            .filter(|&i| self.cameras[i].is_some())
            .collect();
        let slot: HashMap<u32, u32> = index
            .iter()
            .enumerate()
            .map(|(i, c)| (*c as u32, i as u32))
            .collect();
        let mut cams: Vec<Camera> = index.iter().filter_map(|&i| self.cameras[i]).collect();
        let ids: Vec<usize> = (0..self.tracks.len())
            .filter(|&t| self.solid[t].is_some())
            .collect();
        let mut points: Vec<DVec3> = ids.iter().filter_map(|&t| self.solid[t]).collect();
        let sights: Vec<Sight> = ids
            .iter()
            .enumerate()
            .flat_map(|(i, &t)| {
                self.sights(t)
                    .into_iter()
                    .map(move |(c, at)| (c, i as u32, at))
            })
            .map(|(c, point, at)| Sight {
                camera: slot[&c],
                point,
                at,
            })
            .collect();
        adjust(&mut cams, &mut points, &sights, lens, true, 1.0, rounds);
        for (i, c) in index.iter().zip(cams) {
            self.cameras[*i] = Some(c);
        }
        for (t, p) in ids.iter().zip(points) {
            self.solid[*t] = Some(p);
        }
    }

    /// Cherche un écart à combler : la photo n'a pas assez de liens sûrs avec une seule autre, mais
    /// un peu avec chacune. Ses points sont comparés à tous ceux déjà placés dans l'espace.
    fn rescue(&mut self, photo: usize, limit: f64) -> bool {
        let Some(lens) = self.cameras.iter().flatten().next().copied() else {
            return false;
        };
        let here = Camera {
            size: lens.size,
            ..lens
        };
        let mut votes: HashMap<(u32, u32), u32> = HashMap::new();
        let mut spots: Vec<HashMap<u32, u32>> = vec![HashMap::new(); self.cameras.len()];
        for (t, track) in self.tracks.iter().enumerate() {
            if self.solid[t].is_some() {
                for (c, f) in track {
                    if !self.bad.contains(&(t as u32, *c)) {
                        spots[*c as usize].insert(*f, t as u32);
                    }
                }
            }
        }
        let mine = &self.features[photo];
        let all: Vec<Vec<(u32, u32)>> = (0..self.cameras.len())
            .into_par_iter()
            .filter(|&j| j != photo && self.cameras[j].is_some() && !spots[j].is_empty())
            .map(|j| {
                mine.pair(&self.features[j], 0.92)
                    .iter()
                    .filter_map(|[a, b]| Some((*a, *spots[j].get(b)?)))
                    .collect()
            })
            .collect();
        for link in all.into_iter().flatten() {
            *votes.entry(link).or_default() += 1;
        }
        // Une seule place par point remarquable et par point commun : la plus souvent trouvée.
        let mut ranked: Vec<((u32, u32), u32)> = votes.into_iter().collect();
        ranked.sort_unstable_by_key(|(link, n)| (std::cmp::Reverse(*n), *link));
        let (mut used, mut taken) = (
            std::collections::HashSet::new(),
            std::collections::HashSet::new(),
        );
        ranked.retain(|((f, t), _)| {
            !used.contains(f) && !taken.contains(t) && used.insert(*f) && taken.insert(*t)
        });
        let world: Vec<DVec3> = ranked
            .iter()
            .filter_map(|((_, t), _)| self.solid[*t as usize])
            .collect();
        let view: Vec<DVec2> = ranked
            .iter()
            .map(|((f, _), _)| here.undistort(self.px(photo as u32, *f)))
            .collect();
        let Some((rot, t, good)) = place(&world, &view, limit / lens.focal, photo as u64 + 500)
        else {
            return false;
        };
        if good < 14 || good * 12 < world.len() {
            return false;
        }
        let mut camera = Camera { rot, t, ..here };
        // Place trouvée : chaque point connu est cherché là où il doit tomber.
        let words = |c: u32, f: u32| {
            let k = f as usize * super::features::WORDS;
            &self.features[c as usize].words[k..k + super::features::WORDS]
        };
        for reach in [4.0 * limit, 2.0 * limit] {
            let mut found: Vec<(u32, u32, f32)> = (0..self.tracks.len())
                .into_par_iter()
                .with_min_len(64)
                .filter_map(|t| {
                    let q = camera.project(self.solid[t]?)?;
                    let mut best: Option<(u32, f32)> = None;
                    for f in 0..mine.len() as u32 {
                        if self.px(photo as u32, f).distance_squared(q) > reach * reach {
                            continue;
                        }
                        let a = words(photo as u32, f);
                        for (c, g) in self.tracks[t].iter().filter(|(c, _)| *c != photo as u32) {
                            let same: f32 = a.iter().zip(words(*c, *g)).map(|(a, b)| a * b).sum();
                            if same > best.map_or(0.72, |b| b.1) {
                                best = Some((f, same));
                            }
                        }
                    }
                    best.map(|(f, same)| (t as u32, f, same))
                })
                .collect();
            found.sort_by(|a, b| b.2.total_cmp(&a.2).then(a.0.cmp(&b.0)));
            used.clear();
            found.retain(|(_, f, _)| used.insert(*f));
            let mut points = Vec::new();
            let mut sights = Vec::new();
            for (t, f, _) in &found {
                if let Some(p) = self.solid[*t as usize] {
                    let point = points.len() as u32;
                    sights.push(Sight {
                        camera: 0,
                        point,
                        at: self.px(photo as u32, *f),
                    });
                    points.push(p);
                }
            }
            if points.len() < 14 {
                return false;
            }
            let mut one = [camera];
            adjust(
                &mut one,
                &mut points.clone(),
                &sights,
                false,
                false,
                1.0,
                15,
            );
            camera = one[0];
            let near =
                |p: &DVec3, s: &Sight| camera.project(*p).is_some_and(|q| q.distance(s.at) < limit);
            let good: Vec<bool> = points
                .iter()
                .zip(&sights)
                .map(|(p, s)| near(p, s))
                .collect();
            let count = good.iter().filter(|g| **g).count();
            if count < 14 || count * 3 < points.len() {
                return false;
            }
            if reach < 3.0 * limit {
                for ((t, f, _), good) in found.iter().zip(good) {
                    let track = &mut self.tracks[*t as usize];
                    if good && track.iter().all(|(c, _)| *c != photo as u32) {
                        track.push((photo as u32, *f));
                        track.sort_unstable();
                        self.of[photo].push((*t, *f));
                    }
                }
            }
        }
        self.cameras[photo] = Some(camera);
        true
    }

    fn known(&self, photo: usize) -> Vec<(u32, u32)> {
        self.of[photo]
            .iter()
            .filter(|(t, _)| self.solid[*t as usize].is_some())
            .copied()
            .collect()
    }
}

/// Points communs : liens de proche en proche ; ceux qui passent deux fois par une photo sont
/// ambigus et partent.
fn tracks(features: &[Features], pairs: &[Pair]) -> Vec<Vec<(u32, u32)>> {
    let mut first = vec![0u32];
    for f in features {
        first.push(first[first.len() - 1] + f.len() as u32);
    }
    let total = first[features.len()] as usize;
    let mut parent: Vec<u32> = (0..total as u32).collect();
    fn root(parent: &mut [u32], mut i: u32) -> u32 {
        while parent[i as usize] != i {
            parent[i as usize] = parent[parent[i as usize] as usize];
            i = parent[i as usize];
        }
        i
    }
    for p in pairs {
        for [i, j] in &p.links {
            let (a, b) = (
                root(&mut parent, first[p.a] + i),
                root(&mut parent, first[p.b] + j),
            );
            parent[a.max(b) as usize] = a.min(b);
        }
    }
    let mut groups: HashMap<u32, Vec<(u32, u32)>> = HashMap::new();
    for (photo, f) in features.iter().enumerate() {
        for i in 0..f.len() as u32 {
            let r = root(&mut parent, first[photo] + i);
            groups.entry(r).or_default().push((photo as u32, i));
        }
    }
    let mut out: Vec<_> = groups
        .into_values()
        .filter(|g| g.len() >= 2 && g.windows(2).all(|w| w[0].0 != w[1].0))
        .collect();
    out.sort_unstable();
    out
}

impl Layout {
    /// Place les photos. `tick` reçoit l'avancement (0 à 1) et rend `false` pour arrêter.
    pub fn find(
        pictures: &[Picture],
        tick: &mut dyn FnMut(f32) -> bool,
    ) -> Result<Self, PhotoError> {
        let mut go = |v: f32| {
            if tick(v) {
                Ok(())
            } else {
                Err(PhotoError::Cancelled)
            }
        };
        if pictures.len() < 3 {
            return Err(PhotoError::Photo(format!(
                "il faut au moins trois photos pour mesurer une forme, il y en a {}",
                pictures.len()
            )));
        }
        go(0.0)?;
        let features: Vec<Features> = pictures
            .par_iter()
            .map(|p| Features::find(&p.gray(), p.size))
            .collect();
        go(0.2)?;
        let n = pictures.len();
        let couples: Vec<(usize, usize)> = (0..n)
            .flat_map(|a| (a + 1..n).map(move |b| (a, b)))
            .collect();
        let raw: Vec<Pair> = couples
            .par_iter()
            .map(|&(a, b)| Pair {
                a,
                b,
                links: features[a].pair(&features[b], 0.8),
            })
            .filter(|p| p.links.len() >= 20)
            .collect();
        go(0.55)?;
        let side = |p: &Picture| f64::from(p.size[0].max(p.size[1]));
        let flat = |i: usize, f: f64, spot: u32| {
            let [x, y] = features[i].at[spot as usize];
            let mid = DVec2::new(
                f64::from(pictures[i].size[0]),
                f64::from(pictures[i].size[1]),
            ) * 0.5;
            (DVec2::new(f64::from(x), f64::from(y)) - mid) / f
        };
        let directions = |p: &Pair, f: f64| -> (Vec<DVec2>, Vec<DVec2>) {
            p.links
                .iter()
                .map(|[i, j]| (flat(p.a, f, *i), flat(p.b, f, *j)))
                .unzip()
        };
        // Focale : celle de la photo, sinon celle qui explique le mieux les meilleures paires.
        let mut known: Vec<f64> = pictures.iter().filter_map(|p| p.focal).collect();
        known.sort_by(f64::total_cmp);
        let focal = if known.len() * 2 > n {
            known[known.len() / 2]
        } else {
            let mut some: Vec<&Pair> = raw.iter().collect();
            some.sort_by_key(|p| std::cmp::Reverse(p.links.len()));
            some.truncate(12);
            [0.62, 0.72, 0.84, 0.98, 1.15, 1.35, 1.6]
                .par_iter()
                .map(|k| {
                    let f = k * side(&pictures[0]);
                    let sum: f64 = some
                        .iter()
                        .map(|p| {
                            let (a, b) = directions(p, f);
                            relate(&a, &b, NEAR / f, 200, 3).map_or(0.0, |(e, _)| {
                                a.iter()
                                    .zip(&b)
                                    .map(|(a, b)| {
                                        1.0 - (sampson(&e, *a, *b) * f * f / (NEAR * NEAR)).min(1.0)
                                    })
                                    .sum()
                            })
                        })
                        .sum();
                    (sum, f)
                })
                .max_by(|a, b| a.0.total_cmp(&b.0))
                .map_or(side(&pictures[0]), |v| v.1)
        };
        let checked: Vec<(Pair, DMat3)> = raw
            .into_par_iter()
            .enumerate()
            .filter_map(|(i, p)| {
                let (a, b) = directions(&p, focal);
                let (e, keep) = relate(&a, &b, NEAR / focal, 1000, i as u64)?;
                let links = keep.iter().map(|&i| p.links[i]).collect();
                Some((Pair { links, ..p }, e))
            })
            .filter(|(p, _)| p.links.len() >= 16)
            .collect();
        go(0.7)?;
        // Paires de départ : beaucoup de liens, et des rayons bien ouverts d'abord.
        let mut starts: Vec<_> = checked
            .par_iter()
            .filter_map(|(p, e)| {
                let (a, b) = directions(p, focal);
                let both: Vec<_> = a.into_iter().zip(b).collect();
                let (r, t) = split(e, &both)?;
                let eye = -(r.transpose() * t);
                let mut open: Vec<f64> = both
                    .iter()
                    .filter_map(|(a, b)| middle(&r, t, *a, *b))
                    .filter(|p| p.z > 0.0)
                    .map(|p| p.angle_between(p - eye).to_degrees())
                    .collect();
                if open.len() < 16 {
                    return None;
                }
                let half = open.len() / 2;
                let mid = *open.select_nth_unstable_by(half, f64::total_cmp).1;
                Some(((both.len() as f64) * mid.min(12.0), p.a, p.b, r, t))
            })
            .collect();
        starts.sort_by(|a, b| b.0.total_cmp(&a.0));
        if starts.is_empty() {
            return Err(PhotoError::Photo(
                "les photos n'ont pas assez de points communs : tournez autour de l'objet par \
                 petits pas (15 à 20 degrés) et posez-le sur un support qui a du motif, comme un \
                 journal"
                    .into(),
            ));
        }
        let pairs: Vec<Pair> = checked.into_iter().map(|p| p.0).collect();
        let tracks = tracks(&features, &pairs);
        let mut of = vec![Vec::new(); n];
        for (t, track) in tracks.iter().enumerate() {
            for (photo, spot) in track {
                of[*photo as usize].push((t as u32, *spot));
            }
        }
        let blank = |i: usize, rot, t| Camera {
            rot,
            t,
            focal,
            k: [0.0; 2],
            size: pictures[i].size,
        };
        // Un mauvais départ peut laisser de côté la moitié des photos : on repart alors d'une paire
        // qu'aucun essai n'a su placer, et le meilleur ensemble est gardé.
        let mut best: Option<(usize, Work)> = None;
        let mut reached = vec![false; n];
        let mut top = 2;
        let mut left = STARTS;
        for (_, a, b, r, t) in starts {
            if best.as_ref().is_some_and(|b| b.0 * 5 >= n * 4) || left == 0 {
                break;
            }
            if reached[a] && reached[b] {
                continue;
            }
            left -= 1;
            let mut w = Work {
                features: &features,
                solid: vec![None; tracks.len()],
                tracks: tracks.clone(),
                of: of.clone(),
                cameras: vec![None; n],
                bad: std::collections::HashSet::new(),
            };
            w.cameras[a] = Some(blank(a, DMat3::IDENTITY, DVec3::ZERO));
            w.cameras[b] = Some(blank(b, r, t));
            w.triangulate(NEAR * 1.5);
            w.bundle(false, 20);
            w.clean(NEAR);
            let mut placed = 2;
            let mut failed = vec![0usize; n];
            // Taille de l'ensemble au dernier essai de repêchage de chaque photo.
            let mut tried = vec![0usize; n];
            loop {
                let next = (0..n)
                    .filter(|&i| w.cameras[i].is_none() && failed[i] < placed)
                    .map(|i| (w.known(i).len(), i))
                    .max()
                    .filter(|(many, _)| *many >= 12);
                let Some((many, i)) = next else {
                    let lost = (0..n)
                        .filter(|&i| w.cameras[i].is_none() && tried[i] < placed)
                        .max_by_key(|&i| (w.known(i).len(), std::cmp::Reverse(i)));
                    let Some(i) = lost else { break };
                    tried[i] = placed;
                    if w.rescue(i, 2.0 * NEAR) {
                        placed += 1;
                        w.triangulate(NEAR * 1.5);
                        w.bundle(placed >= 4, if placed < 8 { 12 } else { 5 });
                        w.clean(NEAR);
                        top = top.max(placed);
                        go(0.7 + 0.25 * top as f32 / n as f32)?;
                    }
                    continue;
                };
                let lens = w.cameras.iter().flatten().next().copied();
                let Some(lens) = lens else { break };
                let links = w.known(i);
                let world: Vec<DVec3> = links
                    .iter()
                    .filter_map(|(t, _)| w.solid[*t as usize])
                    .collect();
                let here = Camera {
                    size: pictures[i].size,
                    ..lens
                };
                let view: Vec<DVec2> = links
                    .iter()
                    .map(|(_, f)| here.undistort(w.px(i as u32, *f)))
                    .collect();
                match place(&world, &view, 2.0 * NEAR / lens.focal, i as u64) {
                    Some((rot, t, good)) if good >= 12 && good * 5 > many => {
                        w.cameras[i] = Some(Camera { rot, t, ..here });
                        placed += 1;
                        // La photo seule d'abord, puis tout l'ensemble.
                        let sights: Vec<Sight> = world
                            .iter()
                            .zip(&links)
                            .enumerate()
                            .map(|(k, (_, (_, f)))| Sight {
                                camera: 0,
                                point: k as u32,
                                at: w.px(i as u32, *f),
                            })
                            .collect();
                        if let Some(c) = w.cameras[i] {
                            let mut one = [c];
                            adjust(&mut one, &mut world.clone(), &sights, false, false, 1.0, 15);
                            w.cameras[i] = Some(one[0]);
                        }
                        w.triangulate(NEAR * 1.5);
                        w.bundle(placed >= 4, if placed < 8 { 12 } else { 5 });
                        w.clean(NEAR);
                        top = top.max(placed);
                        go(0.7 + 0.25 * top as f32 / n as f32)?;
                    }
                    _ => failed[i] = placed,
                }
            }
            for (r, c) in reached.iter_mut().zip(&w.cameras) {
                *r |= c.is_some();
            }
            if best.as_ref().is_none_or(|b| placed > b.0) {
                best = Some((placed, w));
            }
        }
        let (placed, mut w) = best.unwrap_or_else(|| (0, Work::default()));
        if placed < 3 {
            return Err(PhotoError::Photo(
                "seules deux photos ont pu être placées : prenez-en plus, plus proches les unes \
                 des autres, avec l'objet immobile"
                    .into(),
            ));
        }
        for limit in [NEAR, 2.0, 1.5] {
            w.triangulate(limit);
            w.bundle(true, 15);
            w.clean(limit);
        }
        // Une photo qui a perdu presque tous ses points est mal placée : on la remet, ou on s'en
        // passe.
        let mut seen = vec![0usize; n];
        for t in 0..w.tracks.len() {
            if w.solid[t].is_some() {
                for (c, _) in w.sights(t) {
                    seen[c as usize] += 1;
                }
            }
        }
        let lost: Vec<usize> = (0..n)
            .filter(|&i| w.cameras[i].is_some() && seen[i] < 20)
            .collect();
        if n - lost.len() >= 3 {
            for &i in &lost {
                w.cameras[i] = None;
            }
            for &i in &lost {
                w.rescue(i, NEAR);
            }
            if !lost.is_empty() {
                w.triangulate(1.5);
                w.bundle(true, 15);
                w.clean(1.5);
            }
        }
        w.bundle(true, 20);
        go(1.0)?;
        let points = (0..w.tracks.len())
            .filter_map(|t| {
                w.solid[t].map(|at| Landmark {
                    at,
                    seen: w.sights(t),
                })
            })
            .collect();
        Ok(Self {
            cameras: w.cameras,
            points,
        })
    }

    /// Écart moyen (en pixels, moyenne quadratique) entre les points et leurs images.
    #[must_use]
    pub fn gap(&self) -> f64 {
        let (mut sum, mut n) = (0.0, 0usize);
        for p in &self.points {
            for (c, px) in &p.seen {
                if let Some(q) = self.cameras[*c as usize].and_then(|c| c.project(p.at)) {
                    sum += q.distance_squared(*px);
                    n += 1;
                }
            }
        }
        (sum / n.max(1) as f64).sqrt()
    }

    /// Nombre de photos placées.
    #[must_use]
    pub fn placed(&self) -> usize {
        self.cameras.iter().flatten().count()
    }

    /// Déplace toute la séance : `p → scale·rot·p + shift`.
    pub fn transform(&mut self, rot: DMat3, shift: DVec3, scale: f64) {
        for c in self.cameras.iter_mut().flatten() {
            // x = R·p + t, p = Rᵀs(p' − d)/k
            let r = c.rot * rot.transpose();
            c.t = c.t * scale - r * shift;
            c.rot = r;
        }
        for p in &mut self.points {
            p.at = rot * p.at * scale + shift;
        }
    }
}
