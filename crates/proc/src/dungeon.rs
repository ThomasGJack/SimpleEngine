//! Donjons : salles et couloirs (partition binaire de l'espace), plusieurs étages reliés par
//! des escaliers, portes, portes verrouillées et clés.
//!
//! Garanties vérifiées par les tests : chaque salle est accessible, chaque clé est
//! accessible avant sa porte, et une porte verrouillée est un vrai passage obligé (la salle
//! du boss est inaccessible tant qu'elle est fermée). La simulation [`Dungeon::solve`] joue
//! la partie : ramasser les clés accessibles, ouvrir les portes, atteindre le boss.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use crate::ProcError;
use crate::grid::{DIRS4, Grid};
use crate::rng::ProcRng;

/// Une tuile de donjon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tile {
    /// Roche pleine.
    Rock,
    /// Sol (salle ou couloir).
    Floor,
    /// Porte ouverte.
    Door,
    /// Porte verrouillée par la clé n.
    Locked(u8),
    /// Escalier vers l'étage du dessous.
    StairsDown,
    /// Arrivée de l'escalier depuis l'étage du dessus.
    StairsUp,
}

impl Tile {
    /// `true` si l'on peut marcher dessus (porte verrouillée exclue).
    #[must_use]
    pub fn walkable(self) -> bool {
        !matches!(self, Self::Rock | Self::Locked(_))
    }
}

/// Rôle d'une salle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoomKind {
    /// Salle ordinaire.
    Normal,
    /// Salle d'entrée (étage 0).
    Entrance,
    /// Palier d'arrivée d'un escalier.
    Landing,
    /// Salle du boss (dernier étage, la plus lointaine).
    Boss,
}

/// Une salle rectangulaire (en tuiles).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Room {
    /// Étage (0 = le plus haut).
    pub floor: usize,
    /// Coin ouest.
    pub x: usize,
    /// Coin nord.
    pub y: usize,
    /// Largeur.
    pub w: usize,
    /// Profondeur.
    pub h: usize,
    /// Rôle.
    pub kind: RoomKind,
}

impl Room {
    /// Tuile centrale.
    #[must_use]
    pub fn center(&self) -> (usize, usize) {
        (self.x + self.w / 2, self.y + self.h / 2)
    }

    fn contains(&self, x: usize, y: usize) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }

    fn overlaps(&self, o: &Room, margin: usize) -> bool {
        self.x < o.x + o.w + margin
            && o.x < self.x + self.w + margin
            && self.y < o.y + o.h + margin
            && o.y < self.y + self.h + margin
    }
}

/// Une clé posée au sol.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyItem {
    /// Numéro de la clé (ouvre `Tile::Locked(key)`).
    pub key: u8,
    /// Étage.
    pub floor: usize,
    /// Tuile x.
    pub x: usize,
    /// Tuile y.
    pub y: usize,
}

/// Une porte verrouillée.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockedDoor {
    /// Clé qui l'ouvre.
    pub key: u8,
    /// Étage.
    pub floor: usize,
    /// Tuile x.
    pub x: usize,
    /// Tuile y.
    pub y: usize,
}

fn d_width() -> usize {
    40
}
fn d_depth() -> usize {
    40
}
fn d_floors() -> usize {
    1
}
fn d_rooms() -> usize {
    9
}
fn d_room_min() -> usize {
    4
}
fn d_room_max() -> usize {
    9
}
fn d_keys() -> usize {
    1
}
fn d_loops() -> f32 {
    0.15
}

/// Réglages d'un donjon.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DungeonParams {
    /// Tuiles d'ouest en est par étage (16 à 160).
    #[serde(default = "d_width")]
    pub width: usize,
    /// Tuiles du nord au sud par étage (16 à 160).
    #[serde(default = "d_depth")]
    pub depth: usize,
    /// Étages (1 à 6), reliés par des escaliers ; l'étage 0 est le plus haut.
    #[serde(default = "d_floors")]
    pub floors: usize,
    /// Salles visées par étage (2 à 40).
    #[serde(default = "d_rooms")]
    pub rooms: usize,
    /// Côté minimal d'une salle (tuiles).
    #[serde(default = "d_room_min")]
    pub room_min: usize,
    /// Côté maximal d'une salle (tuiles).
    #[serde(default = "d_room_max")]
    pub room_max: usize,
    /// Portes verrouillées et clés (0 à 6), sur le chemin de l'entrée au boss.
    #[serde(default = "d_keys")]
    pub keys: usize,
    /// Part de couloirs en plus de l'arbre minimal (boucles, 0 à 1).
    #[serde(default = "d_loops")]
    pub loops: f32,
}

impl Default for DungeonParams {
    fn default() -> Self {
        Self {
            width: d_width(),
            depth: d_depth(),
            floors: d_floors(),
            rooms: d_rooms(),
            room_min: d_room_min(),
            room_max: d_room_max(),
            keys: d_keys(),
            loops: d_loops(),
        }
    }
}

impl DungeonParams {
    /// Vérifie les bornes.
    ///
    /// # Errors
    /// Champ hors limites, avec la plage permise.
    pub fn validate(&self) -> Result<(), ProcError> {
        let bad = |what: String| Err(ProcError::Invalid(format!("donjon : {what}")));
        if !(16..=160).contains(&self.width) || !(16..=160).contains(&self.depth) {
            return bad(format!(
                "width {} × depth {} hors limites (16 à 160 tuiles)",
                self.width, self.depth
            ));
        }
        if !(1..=6).contains(&self.floors) {
            return bad(format!("floors = {} hors limites (1 à 6)", self.floors));
        }
        if !(2..=40).contains(&self.rooms) {
            return bad(format!("rooms = {} hors limites (2 à 40)", self.rooms));
        }
        if self.room_min < 3 || self.room_max < self.room_min || self.room_max > 30 {
            return bad(format!(
                "room_min {} / room_max {} invalides (3 ≤ room_min ≤ room_max ≤ 30)",
                self.room_min, self.room_max
            ));
        }
        if self.keys > 6 {
            return bad(format!("keys = {} hors limites (0 à 6)", self.keys));
        }
        if !(0.0..=1.0).contains(&self.loops) {
            return bad(format!("loops = {} hors limites (0 à 1)", self.loops));
        }
        Ok(())
    }
}

/// Donjon généré.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Dungeon {
    /// Tuiles d'ouest en est.
    pub width: usize,
    /// Tuiles du nord au sud.
    pub depth: usize,
    /// Une grille par étage.
    pub floors: Vec<Grid<Tile>>,
    /// Salles de tous les étages.
    pub rooms: Vec<Room>,
    /// Escaliers `(étage du haut, x, y)` : `StairsDown` en haut, `StairsUp` en dessous.
    pub stairs: Vec<(usize, usize, usize)>,
    /// Clés.
    pub keys: Vec<KeyItem>,
    /// Portes verrouillées.
    pub locks: Vec<LockedDoor>,
    /// Tuile d'entrée `(étage, x, y)` (centre de la salle d'entrée).
    pub entrance: (usize, usize, usize),
    /// Indice de la salle du boss dans [`Dungeon::rooms`].
    pub boss_room: usize,
    /// Clés demandées mais impossibles à placer (aucun passage obligé disponible).
    pub keys_skipped: usize,
}

type Pos = (usize, usize, usize);

/// Partition binaire : feuilles (x, y, w, h).
fn bsp(
    rng: &mut ProcRng,
    rect: (usize, usize, usize, usize),
    min_leaf: usize,
    out: &mut Vec<(usize, usize, usize, usize)>,
) {
    let (x, y, w, h) = rect;
    let can_v = w >= 2 * min_leaf;
    let can_h = h >= 2 * min_leaf;
    if !can_v && !can_h {
        out.push(rect);
        return;
    }
    let vertical = if can_v && can_h { w >= h } else { can_v };
    if vertical {
        let cut = rng.range_usize(min_leaf, w - min_leaf);
        bsp(rng, (x, y, cut, h), min_leaf, out);
        bsp(rng, (x + cut, y, w - cut, h), min_leaf, out);
    } else {
        let cut = rng.range_usize(min_leaf, h - min_leaf);
        bsp(rng, (x, y, w, cut), min_leaf, out);
        bsp(rng, (x, y + cut, w, h - cut), min_leaf, out);
    }
}

fn carve_room(g: &mut Grid<Tile>, r: &Room) {
    for y in r.y..r.y + r.h {
        for x in r.x..r.x + r.w {
            g.set(x as i64, y as i64, Tile::Floor);
        }
    }
}

/// Couloir en L entre deux points ; les tuiles de seuil (sortie d'une salle) deviennent des
/// portes.
fn carve_corridor(
    g: &mut Grid<Tile>,
    rooms: &[&Room],
    a: (usize, usize),
    b: (usize, usize),
    horizontal_first: bool,
) {
    let mut path = Vec::new();
    let (mut x, mut y) = (a.0 as i64, a.1 as i64);
    path.push((x, y));
    let step = |from: i64, to: i64| (to - from).signum();
    let walk = |x: &mut i64, y: &mut i64, horiz: bool, path: &mut Vec<(i64, i64)>| {
        if horiz {
            while *x != b.0 as i64 {
                *x += step(*x, b.0 as i64);
                path.push((*x, *y));
            }
        } else {
            while *y != b.1 as i64 {
                *y += step(*y, b.1 as i64);
                path.push((*x, *y));
            }
        }
    };
    walk(&mut x, &mut y, horizontal_first, &mut path);
    walk(&mut x, &mut y, !horizontal_first, &mut path);
    let in_room = |p: (i64, i64)| rooms.iter().any(|r| r.contains(p.0 as usize, p.1 as usize));
    for (k, p) in path.iter().enumerate() {
        if in_room(*p) {
            continue;
        }
        let prev_room = k > 0 && in_room(path[k - 1]);
        let next_room = k + 1 < path.len() && in_room(path[k + 1]);
        let t = if prev_room || next_room {
            Tile::Door
        } else {
            Tile::Floor
        };
        if g.get(p.0, p.1) == Some(&Tile::Rock) || t == Tile::Door {
            g.set(p.0, p.1, t);
        }
    }
}

/// Un étage : salles (dont les salles imposées `fixed`) et couloirs.
fn build_floor(
    rng: &mut ProcRng,
    p: &DungeonParams,
    floor: usize,
    fixed: Vec<Room>,
) -> (Grid<Tile>, Vec<Room>) {
    let mut g = Grid::new(p.width, p.depth, Tile::Rock);
    let mut leaves = Vec::new();
    let min_leaf =
        (p.room_min + 2).max(((p.width * p.depth) as f32 / (p.rooms as f32 * 1.6)).sqrt() as usize);
    bsp(
        rng,
        (1, 1, p.width - 2, p.depth - 2),
        min_leaf.max(p.room_min + 2),
        &mut leaves,
    );
    rng.shuffle(&mut leaves);
    let mut rooms = fixed;
    for (lx, ly, lw, lh) in leaves {
        if rooms.len() >= p.rooms {
            break;
        }
        let max_w = p.room_max.min(lw.saturating_sub(2));
        let max_h = p.room_max.min(lh.saturating_sub(2));
        if max_w < p.room_min || max_h < p.room_min {
            continue;
        }
        let w = rng.range_usize(p.room_min, max_w);
        let h = rng.range_usize(p.room_min, max_h);
        let x = lx + 1 + rng.below(lw - 1 - w);
        let y = ly + 1 + rng.below(lh - 1 - h);
        let room = Room {
            floor,
            x,
            y,
            w,
            h,
            kind: RoomKind::Normal,
        };
        if rooms.iter().any(|r| r.overlaps(&room, 1)) {
            continue;
        }
        rooms.push(room);
    }
    for r in &rooms {
        carve_room(&mut g, r);
    }
    // Arbre couvrant minimal (Prim) sur les centres, puis boucles.
    let n = rooms.len();
    let dist = |a: usize, b: usize| {
        let (ca, cb) = (rooms[a].center(), rooms[b].center());
        ca.0.abs_diff(cb.0) + ca.1.abs_diff(cb.1)
    };
    let mut in_tree = vec![false; n];
    let mut edges = Vec::new();
    if n > 0 {
        in_tree[0] = true;
    }
    for _ in 1..n {
        let mut best: Option<(usize, usize, usize)> = None;
        for a in (0..n).filter(|a| in_tree[*a]) {
            for b in (0..n).filter(|b| !in_tree[*b]) {
                let d = dist(a, b);
                if best.is_none_or(|(bd, _, _)| d < bd) {
                    best = Some((d, a, b));
                }
            }
        }
        if let Some((_, a, b)) = best {
            in_tree[b] = true;
            edges.push((a, b));
        }
    }
    for a in 0..n {
        let mut near: Vec<usize> = (0..n).filter(|b| *b != a).collect();
        near.sort_by_key(|b| (dist(a, *b), *b));
        for &b in near.iter().take(2) {
            let known = edges
                .iter()
                .any(|&(x, y)| (x, y) == (a, b) || (x, y) == (b, a));
            if !known && rng.chance(p.loops) {
                edges.push((a, b));
            }
        }
    }
    let refs: Vec<&Room> = rooms.iter().collect();
    for (a, b) in edges {
        let horiz = rng.chance(0.5);
        carve_corridor(&mut g, &refs, rooms[a].center(), rooms[b].center(), horiz);
    }
    (g, rooms)
}

impl Dungeon {
    /// Tuile d'un étage.
    #[must_use]
    pub fn tile(&self, (f, x, y): Pos) -> Tile {
        self.floors[f]
            .get(x as i64, y as i64)
            .copied()
            .unwrap_or(Tile::Rock)
    }

    fn neighbors(&self, (f, x, y): Pos, open: &dyn Fn(Tile) -> bool) -> Vec<Pos> {
        let mut out = Vec::with_capacity(5);
        for (dx, dy) in DIRS4 {
            let (nx, ny) = (x as i64 + dx, y as i64 + dy);
            if let Some(t) = self.floors[f].get(nx, ny)
                && open(*t)
            {
                out.push((f, nx as usize, ny as usize));
            }
        }
        match self.tile((f, x, y)) {
            Tile::StairsDown if f + 1 < self.floors.len() => out.push((f + 1, x, y)),
            Tile::StairsUp if f > 0 => out.push((f - 1, x, y)),
            _ => {}
        }
        out
    }

    /// Distances depuis `from` (en tuiles) ; `open` dit quelles tuiles sont franchissables.
    #[must_use]
    pub fn distances(&self, from: Pos, open: &dyn Fn(Tile) -> bool) -> Vec<Grid<usize>> {
        let mut dist: Vec<Grid<usize>> = self
            .floors
            .iter()
            .map(|g| Grid::new(g.width, g.height, usize::MAX))
            .collect();
        let mut q = VecDeque::new();
        dist[from.0].set(from.1 as i64, from.2 as i64, 0);
        q.push_back(from);
        while let Some(c) = q.pop_front() {
            let d = dist[c.0].get(c.1 as i64, c.2 as i64).copied().unwrap_or(0);
            for n in self.neighbors(c, open) {
                if dist[n.0].get(n.1 as i64, n.2 as i64) == Some(&usize::MAX) {
                    dist[n.0].set(n.1 as i64, n.2 as i64, d + 1);
                    q.push_back(n);
                }
            }
        }
        dist
    }

    /// Joue le donjon : ramasse les clés accessibles et ouvre les portes jusqu'à atteindre
    /// le boss. Renvoie l'ordre des clés ramassées, ou `None` si le boss est inaccessible.
    #[must_use]
    pub fn solve(&self) -> Option<Vec<u8>> {
        let boss = self.rooms.get(self.boss_room)?;
        let goal = (boss.floor, boss.center().0, boss.center().1);
        let mut have: Vec<u8> = Vec::new();
        loop {
            let open = |t: Tile| match t {
                Tile::Locked(k) => have.contains(&k),
                t => t.walkable(),
            };
            let dist = self.distances(self.entrance, &open);
            let reach = |(f, x, y): Pos| dist[f].get(x as i64, y as i64) != Some(&usize::MAX);
            if reach(goal) {
                return Some(have);
            }
            let new: Vec<u8> = self
                .keys
                .iter()
                .filter(|k| !have.contains(&k.key) && reach((k.floor, k.x, k.y)))
                .map(|k| k.key)
                .collect();
            if new.is_empty() {
                return None;
            }
            have.extend(new);
        }
    }

    /// Salles inaccessibles depuis l'entrée quand toutes les portes sont ouvertes.
    #[must_use]
    pub fn unreachable_rooms(&self) -> Vec<usize> {
        let open = |t: Tile| t != Tile::Rock;
        let dist = self.distances(self.entrance, &open);
        self.rooms
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                let (x, y) = r.center();
                dist[r.floor].get(x as i64, y as i64) == Some(&usize::MAX)
            })
            .map(|(i, _)| i)
            .collect()
    }
}

/// Génère un donjon (déterministe pour une graine donnée).
///
/// # Errors
/// Réglages hors limites, ou étage trop petit pour ses salles.
#[allow(clippy::too_many_lines)]
pub fn generate_dungeon(params: &DungeonParams, seed: u64) -> Result<Dungeon, ProcError> {
    params.validate()?;
    let mut rng = ProcRng::new(seed);
    let mut floors = Vec::new();
    let mut rooms: Vec<Room> = Vec::new();
    let mut stairs = Vec::new();
    let mut entry: Option<(usize, usize)> = None; // palier imposé (centre)
    let mut entrance = (0, 0, 0);
    let mut boss_room = 0;
    for f in 0..params.floors {
        let fixed = match entry {
            Some((cx, cy)) => vec![Room {
                floor: f,
                x: cx.saturating_sub(1).max(1),
                y: cy.saturating_sub(1).max(1),
                w: 3,
                h: 3,
                kind: RoomKind::Landing,
            }],
            None => Vec::new(),
        };
        let mut frng = rng.fork(&format!("etage{f}"));
        let (mut g, mut frooms) = build_floor(&mut frng, params, f, fixed);
        if frooms.len() < 2 {
            return Err(ProcError::Invalid(format!(
                "donjon : l'étage {f} ne contient que {} salle(s) ; agrandissez width/depth ({} × {}) ou réduisez room_min ({})",
                frooms.len(),
                params.width,
                params.depth,
                params.room_min
            )));
        }
        // Départ de l'étage : palier imposé, sinon la salle la plus à l'ouest.
        let start_idx = if entry.is_some() {
            0
        } else {
            let i = (0..frooms.len())
                .min_by_key(|i| (frooms[*i].center().0, frooms[*i].center().1))
                .unwrap_or(0);
            frooms[i].kind = RoomKind::Entrance;
            let (x, y) = frooms[i].center();
            entrance = (f, x, y);
            i
        };
        let start = frooms[start_idx].center();
        if let Some((x, y)) = entry {
            g.set(x as i64, y as i64, Tile::StairsUp);
        }
        // Salle la plus lointaine (à pied) : escalier suivant ou boss.
        let tmp = Dungeon {
            width: params.width,
            depth: params.depth,
            floors: vec![g.clone()],
            rooms: Vec::new(),
            stairs: Vec::new(),
            keys: Vec::new(),
            locks: Vec::new(),
            entrance: (0, start.0, start.1),
            boss_room: 0,
            keys_skipped: 0,
        };
        let dist = tmp.distances((0, start.0, start.1), &|t: Tile| t != Tile::Rock);
        let far = (0..frooms.len())
            .filter(|i| *i != start_idx)
            .max_by_key(|i| {
                let (x, y) = frooms[*i].center();
                let d = dist[0].get(x as i64, y as i64).copied().unwrap_or(0);
                (if d == usize::MAX { 0 } else { d }, usize::MAX - *i)
            })
            .unwrap_or(0);
        let base = rooms.len();
        if f + 1 < params.floors {
            let (x, y) = frooms[far].center();
            g.set(x as i64, y as i64, Tile::StairsDown);
            stairs.push((f, x, y));
            entry = Some((x, y));
        } else {
            frooms[far].kind = RoomKind::Boss;
            boss_room = base + far;
        }
        rooms.extend(frooms);
        floors.push(g);
    }
    let mut d = Dungeon {
        width: params.width,
        depth: params.depth,
        floors,
        rooms,
        stairs,
        keys: Vec::new(),
        locks: Vec::new(),
        entrance,
        boss_room,
        keys_skipped: 0,
    };
    place_keys(&mut d, params.keys, &mut rng);
    Ok(d)
}

/// Portes verrouillées sur des passages obligés du chemin entrée → boss, clés en amont.
fn place_keys(d: &mut Dungeon, keys: usize, rng: &mut ProcRng) {
    if keys == 0 {
        return;
    }
    let boss = d.rooms[d.boss_room].clone();
    let goal = (boss.floor, boss.center().0, boss.center().1);
    let walk = |t: Tile| t.walkable();
    // Chemin le plus court entrée → boss.
    let dist = d.distances(goal, &walk);
    let at = |dist: &[Grid<usize>], (f, x, y): Pos| {
        dist[f]
            .get(x as i64, y as i64)
            .copied()
            .unwrap_or(usize::MAX)
    };
    let mut path = vec![d.entrance];
    let mut c = d.entrance;
    while c != goal {
        let dc = at(&dist, c);
        let Some(n) = d
            .neighbors(c, &walk)
            .into_iter()
            .find(|n| at(&dist, *n).wrapping_add(1) == dc)
        else {
            break;
        };
        path.push(n);
        c = n;
    }
    // Portes du chemin qui sont des passages obligés.
    let mut chokes: Vec<Pos> = Vec::new();
    for p in &path {
        if d.tile(*p) != Tile::Door {
            continue;
        }
        let blocked = *p;
        let open = |t: Tile| t.walkable();
        let dd = {
            let saved = d.tile(blocked);
            d.floors[blocked.0].set(blocked.1 as i64, blocked.2 as i64, Tile::Rock);
            let r = d.distances(d.entrance, &open);
            d.floors[blocked.0].set(blocked.1 as i64, blocked.2 as i64, saved);
            r
        };
        if at(&dd, goal) == usize::MAX {
            chokes.push(blocked);
        }
    }
    // Les plus proches du boss d'abord, puis réparties.
    let n = keys.min(chokes.len());
    d.keys_skipped = keys - n;
    if n == 0 {
        return;
    }
    let mut chosen: Vec<Pos> = (0..n)
        .map(|i| chokes[(chokes.len() - 1) * (i + 1) / n])
        .collect();
    chosen.dedup();
    d.keys_skipped = keys - chosen.len();
    for (k, p) in chosen.iter().enumerate() {
        d.floors[p.0].set(p.1 as i64, p.2 as i64, Tile::Locked(k as u8));
        d.locks.push(LockedDoor {
            key: k as u8,
            floor: p.0,
            x: p.1,
            y: p.2,
        });
    }
    // Clé k : accessible quand les portes k.. sont fermées (clés précédentes en main).
    let mut used: Vec<usize> = vec![d.boss_room];
    for k in 0..chosen.len() {
        let kk = k as u8;
        let open = move |t: Tile| match t {
            Tile::Locked(j) => j < kk,
            t => t.walkable(),
        };
        let dist = d.distances(d.entrance, &open);
        let mut best: Option<(usize, usize)> = None;
        for (i, r) in d.rooms.iter().enumerate() {
            if used.contains(&i) {
                continue;
            }
            let (x, y) = r.center();
            let dr = at(&dist, (r.floor, x, y));
            if dr == usize::MAX || d.tile((r.floor, x, y)) != Tile::Floor {
                continue;
            }
            // Un peu de hasard entre salles proches en distance.
            let score = dr * 4 + rng.below(4);
            if best.is_none_or(|(s, _)| score > s) {
                best = Some((score, i));
            }
        }
        let (room, pos) = match best {
            Some((_, i)) => (i, d.rooms[i].center()),
            None => {
                // Aucune salle libre : clé à l'entrée.
                (usize::MAX, (d.entrance.1, d.entrance.2))
            }
        };
        let floor = if room == usize::MAX {
            d.entrance.0
        } else {
            d.rooms[room].floor
        };
        used.push(room);
        d.keys.push(KeyItem {
            key: kk,
            floor,
            x: pos.0,
            y: pos.1,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dungeons_are_connected_and_solvable() {
        for seed in 0..20 {
            for floors in [1, 3] {
                let p = DungeonParams {
                    floors,
                    keys: 2,
                    ..DungeonParams::default()
                };
                let d = generate_dungeon(&p, seed).unwrap();
                assert!(d.unreachable_rooms().is_empty(), "graine {seed}");
                let order = d
                    .solve()
                    .unwrap_or_else(|| panic!("graine {seed} insoluble"));
                assert_eq!(order.len(), d.locks.len());
                assert_eq!(d.stairs.len(), floors - 1);
                assert_eq!(d.rooms[d.boss_room].kind, RoomKind::Boss);
                assert_eq!(d.rooms[d.boss_room].floor, floors - 1);
                assert_eq!(d, generate_dungeon(&p, seed).unwrap());
            }
        }
    }

    #[test]
    fn locked_doors_really_block_the_boss() {
        let mut checked = 0;
        for seed in 0..20 {
            let d = generate_dungeon(
                &DungeonParams {
                    keys: 1,
                    loops: 0.0,
                    ..DungeonParams::default()
                },
                seed,
            )
            .unwrap();
            if d.locks.is_empty() {
                continue;
            }
            checked += 1;
            let boss = &d.rooms[d.boss_room];
            let (x, y) = boss.center();
            let dist = d.distances(d.entrance, &|t: Tile| t.walkable());
            assert_eq!(dist[boss.floor].get(x as i64, y as i64), Some(&usize::MAX));
        }
        assert!(checked >= 15, "{checked} donjons avec porte verrouillée");
    }
}
