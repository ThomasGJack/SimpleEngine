//! Un pas des équations de Saint-Venant (eau peu profonde) sur la grille.
//!
//! Vitesses sur les arêtes, hauteurs au centre (Stelling et Duinmeijer, 2003) : la quantité de
//! mouvement est conservée dans les ressauts, les ondes ne s'amortissent que par le frottement,
//! et une eau plane reste exactement plane. Seules des opérations arrondies pareil partout
//! (`+ − × ÷ √`) sont employées : deux machines obtiennent le même résultat au bit près.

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

/// Copie un carreau et deux rangées de ses voisins.
pub(super) fn gather<T: Copy, S>(
    out: &mut Block<T>,
    outside: T,
    tiles: [usize; 2],
    tile: usize,
    from: &[S],
    field: impl Fn(&S) -> &[T; CELLS],
) {
    let (tx, tz) = (tile % tiles[0], tile / tiles[0]);
    for (row, out) in out.as_chunks_mut::<SPAN>().0.iter_mut().enumerate() {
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
    let mut root = f32::from_bits(h.to_bits() / 3 + 0x2a51_37a0);
    for _ in 0..2 {
        root = (2.0 * root + h / (root * root)) / 3.0;
    }
    h * root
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
    gather(&mut a.depth, 0, grid.tiles, tile, &grid.depth, |d| d);
    // Un carreau sec entouré de cases sèches n'a rien à calculer.
    if a.depth.iter().all(|d| *d == 0) {
        *out = Faces::still();
        return;
    }
    gather(&mut a.bed, WALL, grid.tiles, tile, &grid.bed, |b| b);
    gather(&mut a.speed[0], 0.0, grid.tiles, tile, &grid.faces, |f| {
        &f.u
    });
    gather(&mut a.speed[1], 0.0, grid.tiles, tile, &grid.faces, |f| {
        &f.v
    });
    gather(&mut a.moved[0], 0, grid.tiles, tile, &grid.faces, |f| &f.fx);
    gather(&mut a.moved[1], 0, grid.tiles, tile, &grid.faces, |f| &f.fz);
    out.speed = 0.0;
    let walls = grid.walls[tile].as_deref();
    let limits = |axis: usize, cell: usize| {
        walls.map_or((-WALL, WALL), |w| (w.sill[axis][cell], w.lid[axis][cell]))
    };
    for z in 0..TILE {
        for x in 0..TILE {
            let cell = z * TILE + x;
            let i = (z + HALO) * SPAN + x + HALO;
            let (u, fx) = face(&a, i, 0, limits(0, cell), pace);
            let (v, fz) = face(&a, i, 1, limits(1, cell), pace);
            out.u[cell] = u;
            out.v[cell] = v;
            out.fx[cell] = fx;
            out.fz[cell] = fz;
            out.speed = out.speed.max(u.abs()).max(v.abs());
        }
    }
    out.calm = if out.speed > STILL {
        0.0
    } else {
        grid.faces[tile].calm + pace.dt
    };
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
    gather(&mut depth, 0, grid.tiles, tile, &grid.depth, |d| d);
    gather(&mut fx, 0, grid.tiles, tile, faces, |f| &f.fx);
    gather(&mut fz, 0, grid.tiles, tile, faces, |f| &f.fz);
    // Total que chaque case veut donner.
    let mut wanted: Block<i64> = [0; AREA];
    for i in SPAN..AREA {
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
    for z in 0..TILE {
        for x in 0..TILE {
            let i = (z + HALO) * SPAN + x + HALO;
            out[z * TILE + x] = depth[i] - real(fx[i], i, i + 1) - real(fz[i], i, i + SPAN)
                + real(fx[i - 1], i - 1, i)
                + real(fz[i - SPAN], i - SPAN, i);
        }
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

    fn advance(&mut self, pace: Pace) {
        let mut faces = std::mem::take(&mut self.next_faces);
        se_core::par_for_each_mut(&mut faces, 1, |tile, out| {
            if self.awake[tile] {
                momentum(self, tile, pace, out);
            } else {
                out.stop();
            }
        });
        let mut depth = std::mem::take(&mut self.next_depth);
        se_core::par_for_each_mut(&mut depth, 1, |tile, out| {
            if self.awake[tile] {
                exchange(self, &faces, tile, out);
            } else {
                out.copy_from_slice(&self.depth[tile]);
            }
        });
        self.next_faces = std::mem::replace(&mut self.faces, faces);
        self.next_depth = std::mem::replace(&mut self.depth, depth);
        self.last_dt = pace.dt;
        self.gravity = pace.flowing.gravity;
        for (hot, faces) in self.hot.iter_mut().zip(&self.faces) {
            *hot = faces.calm < REST;
        }
        self.settle_edges();
        self.roll(pace.dt);
    }
}
