//! Un pas des équations de Saint-Venant (eau peu profonde) sur la grille.
//!
//! Vitesses sur les arêtes, hauteurs au centre (Stelling et Duinmeijer, 2003) : la quantité de
//! mouvement est conservée dans les ressauts, les ondes ne s'amortissent que par le frottement,
//! et une eau plane reste exactement plane. Seules des opérations arrondies pareil partout
//! (`+ − × ÷ √`) sont employées : deux machines obtiennent le même résultat au bit près.

use std::ops::Range;

use super::grid::{CELLS, Faces, FlowGrid, Flowing, Ints, TILE, UNITS, WALL};

/// Cases voisines copiées autour d'un carreau.
pub(super) const HALO: usize = 2;
pub(super) const SPAN: usize = TILE + 2 * HALO;
pub(super) const AREA: usize = SPAN * SPAN;
/// Part de case qu'une onde peut traverser en un pas (limite de stabilité : 0,707).
const COURANT: f32 = 0.6;
/// Pas de calcul au plus par tick.
const MAX_SUBSTEPS: u32 = 32;
/// Sous cette épaisseur (m), le film reste collé au sol.
const FILM: f32 = 2e-4;
/// Sous cette vitesse (m/s) pendant [`REST`] secondes, l'eau s'arrête.
const STILL: f32 = 5e-4;
const REST: f32 = 4.0;
/// Pente maximale prise en compte entre deux cases : au-delà, c'est une chute.
const STEEP: f32 = 1.0;

/// Carreau et ses voisins.
pub(super) type Block<T> = [T; AREA];

/// Cases d'un bloc, une par bit : une ligne par nombre, la première case au bit 0.
pub(super) type Marks = [u64; SPAN];
/// Colonnes du carreau dans une ligne de [`Marks`].
pub(super) const INSIDE: u64 = ((1 << TILE) - 1) << HALO;

/// Marque les cases où `is` est vrai.
pub(super) fn marks<T: Copy>(of: &Block<T>, is: impl Fn(T) -> bool) -> Marks {
    let mut out = [0; SPAN];
    for (out, row) in out.iter_mut().zip(of.as_chunks::<SPAN>().0) {
        *out = (row.iter().enumerate()).fold(0, |m, (x, v)| m | u64::from(is(*v)) << x);
    }
    out
}

/// Places dans le bloc des cases marquées par `of(ligne)`, dans l'ordre.
pub(super) fn spots(lines: Range<usize>, of: impl Fn(usize) -> u64) -> impl Iterator<Item = usize> {
    lines.flat_map(move |row| {
        let mut left = of(row);
        std::iter::from_fn(move || {
            let x = (left != 0).then(|| left.trailing_zeros() as usize)?;
            left &= left - 1;
            Some(row * SPAN + x)
        })
    })
}

/// Cases du carreau marquées par `of(ligne du bloc)` : place dans le carreau, place dans le bloc.
pub(super) fn marked(of: impl Fn(usize) -> u64) -> impl Iterator<Item = (usize, usize)> {
    spots(HALO..HALO + TILE, move |row| of(row) & INSIDE)
        .map(|i| ((i / SPAN - HALO) * TILE + i % SPAN - HALO, i))
}

/// Lignes du bloc dont a besoin un calcul fait pour les cases `of`, à deux lignes près.
pub(super) fn rows(of: impl Fn(usize) -> u64) -> Range<usize> {
    let mut used = (HALO..HALO + TILE).filter(|row| of(*row) & INSIDE != 0);
    let Some(first) = used.next() else {
        return 0..0;
    };
    let last = used.next_back().unwrap_or(first);
    first - HALO..last + HALO + 1
}

/// Copie un carreau et deux rangées de ses voisins, dans les seules lignes `rows`.
pub(super) fn gather<T: Copy, S>(
    out: &mut Block<T>,
    rows: Range<usize>,
    outside: T,
    tiles: [usize; 2],
    tile: usize,
    from: &[S],
    field: impl Fn(&S) -> &[T; CELLS],
) {
    let (tx, tz) = (tile % tiles[0], tile / tiles[0]);
    let lines = out.as_chunks_mut::<SPAN>().0.iter_mut().enumerate();
    for (row, out) in lines.take(rows.end).skip(rows.start) {
        // Coordonnée décalée d'un carreau pour rester positive.
        let z = tz * TILE + row + TILE - HALO;
        let (bz, cz) = (z / TILE, z % TILE);
        if bz == 0 || bz > tiles[1] {
            out.fill(outside);
            continue;
        }
        let base = (bz - 1) * tiles[0];
        let line = |t: usize| &field(&from[base + t])[cz * TILE..(cz + 1) * TILE];
        out[HALO..HALO + TILE].copy_from_slice(line(tx));
        if tx > 0 {
            out[..HALO].copy_from_slice(&line(tx - 1)[TILE - HALO..]);
        } else {
            out[..HALO].fill(outside);
        }
        if tx + 1 < tiles[0] {
            out[HALO + TILE..].copy_from_slice(&line(tx + 1)[..HALO]);
        } else {
            out[HALO + TILE..].fill(outside);
        }
    }
}

/// `h^(4/3)`, identique sur toutes les machines (la bibliothèque du système ne l'est pas).
fn power_four_thirds(h: f32) -> f32 {
    h * cube_root(h)
}

/// `h^(1/3)`, identique sur toutes les machines.
pub(super) fn cube_root(h: f32) -> f32 {
    let mut root = f32::from_bits(h.to_bits() / 3 + 0x2a51_37a0);
    for _ in 0..2 {
        root = (2.0 * root + h / (root * root)) / 3.0;
    }
    root
}

/// Constantes d'un pas.
#[derive(Clone, Copy)]
struct Pace {
    /// Durée du pas rapportée à celle du précédent.
    ratio: f32,
    /// Durée (s).
    dt: f32,
    /// Côté d'une case (m).
    cell: f32,
    flowing: Flowing,
}

struct Around {
    bed: Block<i32>,
    depth: Block<i32>,
    /// Vitesses vers +X et +Z.
    speed: [Block<f32>; 2],
    /// Hauteurs passées aux arêtes pendant le pas précédent, en unités.
    moved: [Block<i32>; 2],
}

/// Épaisseur qui passe une arête (m), l'eau venant du côté indiqué par `speed`.
fn passing(bed: [i32; 2], depth: [i32; 2], (sill, lid): (i32, i32), speed: f32) -> f32 {
    let foot = bed[0].max(bed[1]).max(sill);
    let top = [bed[0] + depth[0], bed[1] + depth[1]];
    let up = if speed > 0.0 {
        top[0]
    } else if speed < 0.0 {
        top[1]
    } else {
        top[0].max(top[1])
    };
    (up.min(lid) - foot).max(0) as f32 / UNITS
}

/// Vitesse maximale au passage d'un muret (déversoir, réduit quand l'aval le noie : Villemonte)
/// ou sous une vanne (Torricelli, la veine se contracte à 61 %). Hauteurs au-dessus du seuil.
fn narrow(from: f32, to: f32, lid: f32, gravity: f32) -> f32 {
    if lid < from {
        return 0.61 * (2.0 * gravity * (from - to.max(0.61 * lid)).max(0.0)).sqrt();
    }
    let drowned = (to / from.max(1e-6)).min(1.0);
    let free = (1.0 - drowned * drowned.sqrt()).max(0.0);
    // Puissance 3/8, proche des 0,385 mesurés par Villemonte.
    let quarter = free.sqrt().sqrt();
    0.594 * (gravity * from).sqrt() * quarter * quarter.sqrt()
}

/// Nouvelles vitesses et quantités qui veulent passer, pour un carreau.
fn momentum(grid: &FlowGrid, tile: usize, pace: Pace, out: &mut Faces) {
    let mut a = Around {
        bed: [WALL; AREA],
        depth: [0; AREA],
        speed: [[0.0; AREA]; 2],
        moved: [[0; AREA]; 2],
    };
    gather(
        &mut a.depth,
        0..SPAN,
        0,
        grid.tiles,
        tile,
        &grid.depth,
        |d| d,
    );
    // Un carreau sec entouré de cases sèches n'a rien à calculer.
    let wet = marks(&a.depth, |d| d != 0);
    if wet.iter().all(|row| *row == 0) {
        out.stop();
        return;
    }
    // L'eau ne passe que par les arêtes d'une case mouillée.
    let edges = |row: usize| wet[row] | wet[row] >> 1 | wet[row + 1];
    let near = rows(edges);
    gather(
        &mut a.bed,
        near.clone(),
        WALL,
        grid.tiles,
        tile,
        &grid.bed,
        |b| b,
    );
    gather(
        &mut a.speed[0],
        near.clone(),
        0.0,
        grid.tiles,
        tile,
        &grid.faces,
        |f| &f.u,
    );
    gather(
        &mut a.speed[1],
        near.clone(),
        0.0,
        grid.tiles,
        tile,
        &grid.faces,
        |f| &f.v,
    );
    gather(
        &mut a.moved[0],
        near.clone(),
        0,
        grid.tiles,
        tile,
        &grid.faces,
        |f| &f.fx,
    );
    gather(
        &mut a.moved[1],
        near,
        0,
        grid.tiles,
        tile,
        &grid.faces,
        |f| &f.fz,
    );
    out.clear();
    let plain = grid.walls[tile].is_none() && pace.flowing.yield_stress <= 0.0;
    if plain {
        for row in HALO..HALO + TILE {
            let line = edges(row) >> HALO;
            for x in (0..TILE).step_by(LANES) {
                if line >> x & ((1 << LANES) - 1) == 0 {
                    continue;
                }
                let (i, cell) = (row * SPAN + HALO + x, (row - HALO) * TILE + x);
                let (u, fx) = faces(&a, i, 0, pace);
                let (v, fz) = faces(&a, i, 1, pace);
                put(&mut out.u, cell, &u);
                put(&mut out.v, cell, &v);
                put(&mut out.fx, cell, &fx);
                put(&mut out.fz, cell, &fz);
                for l in 0..LANES {
                    out.speed = out.speed.max(u[l].abs()).max(v[l].abs());
                }
            }
        }
    }
    let walls = grid.walls[tile].as_deref();
    let limits = |axis: usize, cell: usize| {
        walls.map_or((-WALL, WALL), |w| (w.sill[axis][cell], w.lid[axis][cell]))
    };
    for (cell, i) in marked(|row| if plain { 0 } else { edges(row) }) {
        let (u, fx) = face(&a, i, 0, limits(0, cell), pace);
        let (v, fz) = face(&a, i, 1, limits(1, cell), pace);
        out.u[cell] = u;
        out.v[cell] = v;
        out.fx[cell] = fx;
        out.fz[cell] = fz;
        out.speed = out.speed.max(u.abs()).max(v.abs());
    }
    out.calm = if out.speed > STILL {
        0.0
    } else {
        grid.faces[tile].calm + pace.dt
    };
}

/// Arêtes calculées d'un coup.
const LANES: usize = 8;

fn put<T: Copy>(to: &mut [T; CELLS], at: usize, from: &[T; LANES]) {
    to[at..at + LANES].copy_from_slice(from);
}

/// Comme [`face`], pour [`LANES`] arêtes qui se suivent, sans muret ni contrainte d'écoulement.
/// Mêmes opérations dans le même ordre, donc mêmes résultats au bit près ; écrites sans
/// branchement, le compilateur les fait par quatre ou par huit.
fn faces(a: &Around, i: usize, axis: usize, pace: Pace) -> ([f32; LANES], [i32; LANES]) {
    #[inline(always)]
    fn at<T: Copy>(of: &Block<T>, i: usize) -> [T; LANES] {
        let mut out = [of[i]; LANES];
        out.copy_from_slice(&of[i..i + LANES]);
        out
    }
    let (step, side) = if axis == 0 { (1, SPAN) } else { (SPAN, 1) };
    let j = i + step;
    let Flowing {
        density,
        viscosity,
        roughness,
        gravity,
        ..
    } = pace.flowing;
    let film = (FILM * UNITS) as i32;
    let steep = (STEEP * pace.cell * UNITS) as i32;
    let rub = gravity * roughness * roughness;
    let limit = pace.cell / pace.dt;
    let (bed_i, bed_j) = (at(&a.bed, i), at(&a.bed, j));
    let (depth_i, depth_j) = (at(&a.depth, i), at(&a.depth, j));
    let (along, across) = (&a.moved[axis], &a.moved[1 - axis]);
    let (speed, other) = (&a.speed[axis], &a.speed[1 - axis]);
    // Écrit en clair : avec `map`, chaque lecture devient un appel et coûte plus que le calcul.
    let along = [at(along, i - step), at(along, i), at(along, j)];
    let across = [
        at(across, i - side),
        at(across, j - side),
        at(across, i),
        at(across, j),
    ];
    let speed = [
        at(speed, i),
        at(speed, i - step),
        at(speed, j),
        at(speed, i - side),
        at(speed, i + side),
    ];
    let other = [
        at(other, i),
        at(other, j),
        at(other, i - side),
        at(other, j - side),
    ];
    let mut out = ([0.0; LANES], [0; LANES]);
    for l in 0..LANES {
        let foot = bed_i[l].max(bed_j[l]);
        let top = [bed_i[l] + depth_i[l], bed_j[l] + depth_j[l]];
        let floor = foot - steep;
        let drop = (top[0].max(floor) - top[1].max(floor)) as f32 / UNITS;
        let old = speed[0][l];

        let mean = (depth_i[l] + depth_j[l]) as f32 * 0.5;
        let per = 0.5 * pace.ratio / mean.max(FILM * UNITS);
        // Un passage ne dépasse pas le contenu d'une case : deux tiennent dans un entier.
        let sum = |a: i32, b: i32| a.wrapping_add(b) as f32;
        let behind = sum(along[0][l], along[1][l]).max(0.0) * per;
        let ahead = (-sum(along[1][l], along[2][l])).max(0.0) * per;
        let before = sum(across[0][l], across[1][l]).max(0.0) * per;
        let after = (-sum(across[2][l], across[3][l])).max(0.0) * per;
        let fresh = behind + ahead + before + after;
        let whole = fresh.max(1.0);
        let carried = (old * (whole - fresh)
            + behind * speed[1][l]
            + ahead * speed[2][l]
            + before * speed[3][l]
            + after * speed[4][l])
            / whole;
        let pushed = carried + pace.dt * gravity * drop / pace.cell;

        // L'eau vient du côté indiqué par la vitesse, ou du plus haut.
        let passing = |speed: f32| {
            let up = if speed > 0.0 { top[0] } else { top[1] };
            let up = if speed == 0.0 { top[0].max(top[1]) } else { up };
            (up - foot).max(0) as f32 / UNITS
        };
        let through = passing(if pushed == 0.0 { drop } else { pushed }).max(FILM);
        let cross = 0.25 * (other[0][l] + other[1][l] + other[2][l] + other[3][l]);
        let total = (old * old + cross * cross).sqrt();
        let drag = rub * total / power_four_thirds(through)
            + 3.0 * viscosity / (density * through * through);
        let new = (pushed / (1.0 + pace.dt * drag)).max(-limit).min(limit);
        let through = passing(new);
        let moved = (new * through * (pace.dt / pace.cell) * UNITS) as i32;
        let runs =
            (top[0].max(top[1]) - foot > film) & (new != 0.0) & ((moved != 0) | (through > FILM));
        out.0[l] = if runs { new } else { 0.0 };
        out.1[l] = if runs { moved } else { 0 };
    }
    out
}

/// Vitesse et passage à l'arête entre la case `i` et la suivante sur `axis`.
fn face(a: &Around, i: usize, axis: usize, limits: (i32, i32), pace: Pace) -> (f32, i32) {
    let (step, side) = if axis == 0 { (1, SPAN) } else { (SPAN, 1) };
    let j = i + step;
    let foot = a.bed[i].max(a.bed[j]);
    let (sill, lid) = limits;
    let high = foot.max(sill);
    let top = [a.bed[i] + a.depth[i], a.bed[j] + a.depth[j]];
    let film = (FILM * UNITS) as i32;
    if top[0].max(top[1]) - high <= film || lid <= high {
        return (0.0, 0);
    }
    // Pente de la surface. Derrière un muret, l'eau tombe : elle ne tire pas celle d'avant.
    let floor = if sill > foot {
        sill
    } else {
        foot - (STEEP * pace.cell * UNITS) as i32
    };
    let drop = (top[0].max(floor) - top[1].max(floor)) as f32 / UNITS;
    let Flowing {
        density,
        viscosity,
        roughness,
        yield_stress,
        gravity,
    } = pace.flowing;
    let old = a.speed[axis][i];

    // Élan apporté par l'eau qui vient d'arriver : la part de chaque voisine est ce qu'elle a
    // versé, rapporté à ce qui se trouve autour de l'arête. Rien n'est créé ni perdu.
    let mean = (a.depth[i] + a.depth[j]) as f32 * 0.5;
    let per = 0.5 * pace.ratio / mean.max(FILM * UNITS);
    let along = &a.moved[axis];
    let across = &a.moved[1 - axis];
    let speed = &a.speed[axis];
    let sum = |a: i32, b: i32| (i64::from(a) + i64::from(b)) as f32;
    let behind = sum(along[i - step], along[i]).max(0.0) * per;
    let ahead = (-sum(along[i], along[j])).max(0.0) * per;
    let before = sum(across[i - side], across[j - side]).max(0.0) * per;
    let after = (-sum(across[i], across[j])).max(0.0) * per;
    let fresh = behind + ahead + before + after;
    let whole = fresh.max(1.0);
    let carried = (old * (whole - fresh)
        + behind * speed[i - step]
        + ahead * speed[j]
        + before * speed[i - side]
        + after * speed[i + side])
        / whole;
    let pushed = carried + pace.dt * gravity * drop / pace.cell;

    let through = passing(
        [a.bed[i], a.bed[j]],
        [a.depth[i], a.depth[j]],
        limits,
        if pushed == 0.0 { drop } else { pushed },
    )
    .max(FILM);
    // Vitesse totale à l'arête, pour le frottement du fond.
    let other = &a.speed[1 - axis];
    let cross = 0.25 * (other[i] + other[j] + other[i - side] + other[j - side]);
    let total = (old * old + cross * cross).sqrt();
    let drag = gravity * roughness * roughness * total / power_four_thirds(through)
        + 3.0 * viscosity / (density * through * through);
    let mut new = pushed / (1.0 + pace.dt * drag);
    if yield_stress > 0.0 {
        let hold = pace.dt * yield_stress / (density * through);
        new = new.signum() * (new.abs() - hold).max(0.0);
    }
    // Une case ne se vide pas en moins d'un pas.
    let mut limit = pace.cell / pace.dt;
    if sill > foot || lid < WALL {
        let above = |t: i32| (t - high).max(0) as f32 / UNITS;
        let (from, to) = if new > 0.0 {
            (top[0], top[1])
        } else {
            (top[1], top[0])
        };
        limit = limit.min(narrow(above(from), above(to), above(lid), gravity));
    }
    new = new.clamp(-limit, limit);
    if new == 0.0 {
        return (0.0, 0);
    }
    let through = passing([a.bed[i], a.bed[j]], [a.depth[i], a.depth[j]], limits, new);
    let moved = new * through * (pace.dt / pace.cell) * UNITS;
    if moved as i32 == 0 && through <= FILM {
        return (0.0, 0);
    }
    (new, moved as i32)
}

/// Nouvelle épaisseur d'un carreau : ce qui entre moins ce qui sort.
fn exchange(grid: &FlowGrid, faces: &[Faces], tile: usize, out: &mut Ints) {
    let mut depth: Block<i32> = [0; AREA];
    let mut fx: Block<i32> = [0; AREA];
    let mut fz: Block<i32> = [0; AREA];
    out.fill(0);
    gather(&mut depth, 0..SPAN, 0, grid.tiles, tile, &grid.depth, |d| d);
    let wet = marks(&depth, |d| d != 0);
    // Seules une case mouillée et ses quatre voisines peuvent avoir de l'eau après le pas.
    let cells = |row: usize| wet[row] | wet[row] << 1 | wet[row] >> 1 | wet[row - 1] | wet[row + 1];
    let near = rows(cells);
    if near.is_empty() {
        return;
    }
    gather(&mut fx, near.clone(), 0, grid.tiles, tile, faces, |f| &f.fx);
    gather(&mut fz, near.clone(), 0, grid.tiles, tile, faces, |f| &f.fz);
    // Total que chaque case veut donner.
    let mut wanted: Block<i64> = [0; AREA];
    for i in (near.start + 1) * SPAN..near.end * SPAN {
        wanted[i] = i64::from(fx[i].max(0))
            + i64::from(fz[i].max(0))
            + i64::from((-fx[i - 1]).max(0))
            + i64::from((-fz[i - SPAN]).max(0));
    }
    // Une case qui veut donner plus que son contenu le partage : même compte des deux côtés.
    let real = |flow: i32, from: usize, to: usize| -> i32 {
        let giver = if flow > 0 { from } else { to };
        let (has, asked) = (i64::from(depth[giver]), wanted[giver]);
        if asked <= has {
            flow
        } else {
            (i64::from(flow) * has / asked) as i32
        }
    };
    for (cell, i) in marked(cells) {
        out[cell] = depth[i] - real(fx[i], i, i + 1) - real(fz[i], i, i + SPAN)
            + real(fx[i - 1], i - 1, i)
            + real(fz[i - SPAN], i - SPAN, i);
    }
}

impl FlowGrid {
    /// Carreaux à calculer : ceux qui bougent et leurs huit voisins. `false` : tout est immobile.
    fn wake_neighbours(&mut self) -> bool {
        self.awake.fill(false);
        let [w, h] = self.tiles;
        let mut any = false;
        for tile in 0..self.hot.len() {
            if !self.hot[tile] {
                continue;
            }
            any = true;
            let (x, z) = (tile % w, tile / w);
            for nz in z.saturating_sub(1)..=(z + 1).min(h - 1) {
                for nx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    self.awake[nz * w + nx] = true;
                }
            }
        }
        any
    }

    /// Vitesse maximale d'une onde (m/s), pour choisir la durée des pas.
    fn fastest(&self, gravity: f32) -> f32 {
        let mut fastest = 0.0f32;
        for (tile, depth) in self.depth.iter().enumerate() {
            if self.awake[tile] {
                let deepest = depth.iter().copied().max().unwrap_or(0) as f32 / UNITS;
                fastest = fastest.max((gravity * deepest).sqrt() + self.faces[tile].speed);
            }
        }
        fastest
    }

    /// Avance le liquide de `dt` secondes, en autant de pas que ses ondes le demandent.
    pub fn step(&mut self, flowing: Flowing, dt: f32) {
        self.substeps = 0;
        let mut left = dt;
        while left > 0.0 && self.substeps < MAX_SUBSTEPS {
            if !self.wake_neighbours() {
                return;
            }
            let longest = COURANT * self.cell() / self.fastest(flowing.gravity).max(1e-6);
            let budget = (MAX_SUBSTEPS - self.substeps) as f32;
            let count = (left / longest).ceil().clamp(1.0, budget);
            let pace = Pace {
                ratio: left / count / self.last_dt,
                dt: left / count,
                cell: self.cell(),
                flowing,
            };
            self.advance(pace);
            self.substeps += 1;
            if count <= 1.0 {
                return;
            }
            left -= pace.dt;
        }
    }

    /// Calcule les carreaux réveillés, partagés à parts égales entre les fils ; `idle` règle les
    /// autres.
    fn each_awake<T: Send>(
        &self,
        of: &mut [T],
        idle: impl Fn(&mut T, usize),
        work: impl Fn(usize, &mut T) + Sync,
    ) {
        let mut busy = Vec::new();
        for (tile, out) in of.iter_mut().enumerate() {
            if self.awake[tile] {
                busy.push((tile, out));
            } else {
                idle(out, tile);
            }
        }
        // Les carreaux du lit, les plus longs, sont voisins : les répandre entre les morceaux.
        busy.sort_by_key(|(tile, _)| tile % 8);
        se_core::par_for_each_mut(&mut busy, 1, |_, (tile, out)| work(*tile, out));
    }

    fn advance(&mut self, pace: Pace) {
        let mut faces = std::mem::take(&mut self.next_faces);
        self.each_awake(
            &mut faces,
            |out, _| out.stop(),
            |tile, out| {
                momentum(self, tile, pace, out);
            },
        );
        let mut depth = std::mem::take(&mut self.next_depth);
        let same = |out: &mut Ints, tile: usize| out.copy_from_slice(&self.depth[tile]);
        self.each_awake(&mut depth, same, |tile, out| {
            exchange(self, &faces, tile, out);
        });
        self.next_faces = std::mem::replace(&mut self.faces, faces);
        self.next_depth = std::mem::replace(&mut self.depth, depth);
        self.last_dt = pace.dt;
        self.gravity = pace.flowing.gravity;
        for (hot, faces) in self.hot.iter_mut().zip(&self.faces) {
            // Sans vitesse ni attente, le carreau est sec ou dormait déjà.
            *hot = faces.speed > 0.0 || (faces.calm > 0.0 && faces.calm < REST);
        }
        self.settle_edges();
        self.roll(pace.dt);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// Huit arêtes d'un coup ou une par une : les mêmes nombres, au bit près.
    #[test]
    fn eight_edges_at_once_match_one_by_one() {
        let mut seed = 7u32;
        let mut draw = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / 16_777_216.0
        };
        let mut a = Around {
            bed: [0; AREA],
            depth: [0; AREA],
            speed: [[0.0; AREA]; 2],
            moved: [[0; AREA]; 2],
        };
        for i in 0..AREA {
            // Des murs, des cases sèches, des films et de l'eau profonde ; du repos aussi.
            a.bed[i] = if draw() < 0.05 {
                WALL
            } else {
                (draw() * 3.0 * UNITS) as i32
            };
            let thick = [0.0, 1e-4, 0.05, 4.0][(draw() * 4.0) as usize];
            a.depth[i] = if a.bed[i] == WALL {
                0
            } else {
                (draw() * thick * UNITS) as i32
            };
            for axis in 0..2 {
                let moving = if draw() < 0.3 { 0.0 } else { 1.0 };
                a.speed[axis][i] = (draw() - 0.5) * 8.0 * moving;
                a.moved[axis][i] = ((draw() - 0.5) * 0.3 * UNITS * moving) as i32;
            }
        }
        let pace = Pace {
            ratio: 1.3,
            dt: 0.05,
            cell: 2.0,
            flowing: Flowing::WATER,
        };
        let mut moving = 0;
        for row in HALO..HALO + TILE {
            for x in (0..TILE).step_by(LANES) {
                let i = row * SPAN + HALO + x;
                for axis in 0..2 {
                    let (speed, moved) = faces(&a, i, axis, pace);
                    for l in 0..LANES {
                        let one = face(&a, i + l, axis, (-WALL, WALL), pace);
                        assert_eq!((speed[l].to_bits(), moved[l]), (one.0.to_bits(), one.1));
                        moving += usize::from(moved[l] != 0);
                    }
                }
            }
        }
        assert!(moving > 500, "{moving}");
    }
}
