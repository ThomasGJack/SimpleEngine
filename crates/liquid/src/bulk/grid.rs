//! Grille décalée : la vitesse est sur les faces, la pression au centre des cellules.

use glam::{IVec3, Vec3};

use super::{CHUNK, Liquid, Nozzle, PER_CELL, Parcel, ROOM, Walls};

/// Cellules vides gardées autour du liquide.
const MARGIN: i32 = 3;
/// Cellules d'une grille, au plus.
const MOST: usize = 24_000_000;
/// Couches de cellules par tranche de travail.
const SLAB: usize = 2;
/// Lignes de grille par lot.
const ROWS: usize = 4096;
/// Une particule reste à cette distance d'une paroi, en cellules.
const SKIN: f32 = 0.1;

pub(super) const AXES: [usize; 3] = [0, 1, 2];

/// Surface du liquide, pour l'image.
#[derive(Debug, Clone, Copy)]
pub struct Region<'a> {
    /// Coin de la grille (m).
    pub origin: Vec3,
    pub cell: f32,
    /// Points de la grille selon x, y et z ; x varie le plus vite.
    pub size: [usize; 3],
    /// Distance signée à la surface (m), négative dans le liquide, au centre de chaque cellule.
    pub depth: &'a [f32],
    /// Température (K).
    pub kelvin: &'a [f32],
}

/// Part d'une tranche : ce que ses particules déposent autour d'elles.
#[derive(Debug, Clone, Default)]
struct Slab {
    /// Particules de la tranche.
    range: std::ops::Range<usize>,
    low: IVec3,
    size: IVec3,
    /// Vitesse pondérée et poids sur chaque axe, part de liquide et chaleur.
    sums: Vec<[f32; 8]>,
}

#[derive(Debug, Clone)]
pub(super) struct Grid {
    pub cell: f32,
    /// Premier coin, en cellules du monde.
    low: IVec3,
    /// Points par axe : une cellule de plus que nécessaire.
    pub size: IVec3,
    /// Distance aux parois en chaque coin (m), et vitesse de la paroi à chaque face.
    pub wall: Vec<f32>,
    pub wall_velocity: Vec<Vec3>,
    /// Becs ouverts quand les parois ont été relevées.
    nozzles: Vec<Nozzle>,
    pub velocity: [Vec<f32>; 3],
    pub weight: [Vec<f32>; 3],
    /// Part de liquide au centre de chaque cellule.
    pub full: Vec<f32>,
    pub kelvin: Vec<f32>,
    /// Distance signée à la surface.
    pub depth: Vec<f32>,
    pub pressure: Vec<f32>,
    /// Saut de pression à la surface (Pa).
    pub jump: Vec<f32>,
    pub liquid: Vec<u32>,
    slabs: Vec<Slab>,
    sorted: Vec<Parcel>,
}

impl Grid {
    pub fn new(cell: f32) -> Self {
        Self {
            cell,
            low: IVec3::ZERO,
            size: IVec3::ZERO,
            wall: Vec::new(),
            wall_velocity: Vec::new(),
            nozzles: Vec::new(),
            velocity: Default::default(),
            weight: Default::default(),
            full: Vec::new(),
            kelvin: Vec::new(),
            depth: Vec::new(),
            pressure: Vec::new(),
            jump: Vec::new(),
            liquid: Vec::new(),
            slabs: Vec::new(),
            sorted: Vec::new(),
        }
    }

    pub fn liquid_cells(&self) -> usize {
        self.liquid.len()
    }

    pub fn region(&self) -> Region<'_> {
        Region {
            origin: self.low.as_vec3() * self.cell,
            cell: self.cell,
            size: self.size.to_array().map(|n| n as usize),
            depth: &self.depth,
            kelvin: &self.kelvin,
        }
    }

    /// Pas d'une cellule à la suivante sur chaque axe.
    pub fn strides(&self) -> [usize; 3] {
        let [x, y, _] = self.size.to_array().map(|n| n as usize);
        [1, x, x * y]
    }

    fn index(&self, c: IVec3) -> usize {
        let [_, y, z] = self.strides();
        c.x as usize + c.y as usize * y + c.z as usize * z
    }

    pub fn coords(&self, i: usize) -> IVec3 {
        let [_, y, z] = self.strides();
        IVec3::new((i % y) as i32, (i % z / y) as i32, (i / z) as i32)
    }

    /// `true` si la cellule a ses voisines dans la grille.
    pub fn is_inner(&self, c: IVec3) -> bool {
        c.cmpge(IVec3::ONE).all() && c.cmplt(self.size - 2).all()
    }

    /// Distance à la paroi au centre de la cellule `i`.
    pub fn wall_at_center(&self, i: usize) -> f32 {
        let [x, y, z] = self.strides();
        let mut sum = 0.0;
        for corner in [0, x, y, x + y, z, x + z, y + z, x + y + z] {
            sum += self.wall[i + corner];
        }
        sum / 8.0
    }

    /// Distance à la paroi au centre de la face `i` de l'axe `axis`.
    pub fn wall_at_face(&self, axis: usize, i: usize) -> f32 {
        let s = self.strides();
        let (a, b) = (s[(axis + 1) % 3], s[(axis + 2) % 3]);
        (self.wall[i] + self.wall[i + a] + self.wall[i + b] + self.wall[i + a + b]) / 4.0
    }

    /// Place la grille autour du liquide et relève les parois.
    pub fn fit(&mut self, parcels: &mut Vec<Parcel>, nozzles: &[Nozzle], walls: &Walls) {
        parcels.retain(|p| p.at.is_finite() && p.velocity.is_finite());
        let (mut low, mut high) = (IVec3::MAX, IVec3::MIN);
        for p in parcels.iter() {
            let c = (p.at / self.cell).floor().as_ivec3();
            low = low.min(c);
            high = high.max(c);
        }
        if parcels.is_empty() {
            return;
        }
        low -= MARGIN;
        high += MARGIN + 2;
        let end = self.low + self.size;
        let fits = self.size.x > 0 && low.cmpge(self.low).all() && high.cmple(end).all();
        if !fits {
            // Un peu de place d'avance : relever les parois coûte cher.
            let (mut low, mut high) = (low - 6, high + 6);
            if self.size.x > 0 {
                low = low.min(self.low);
                high = high.max(end);
            }
            let wide =
                |low: IVec3, high: IVec3| (high - low).as_i64vec3().element_product() as usize;
            if wide(low, high) > MOST && self.size.x > 0 {
                // Des éclaboussures parties trop loin ne comptent plus.
                (low, high) = (self.low, end);
                let (from, to) = (low + MARGIN, high - MARGIN - 2);
                let cell = self.cell;
                parcels.retain(|p| {
                    let c = (p.at / cell).floor().as_ivec3();
                    c.cmpge(from).all() && c.cmplt(to).all()
                });
            }
            self.resize(low, high);
            self.look(walls);
        } else if self.nozzles != nozzles {
            self.look(walls);
        }
        self.nozzles = nozzles.to_vec();
    }

    fn resize(&mut self, low: IVec3, high: IVec3) {
        let (old_low, old_size) = (self.low, self.size);
        let old = std::mem::take(&mut self.pressure);
        self.low = low;
        self.size = high - low;
        let count = self.size.element_product() as usize;
        self.pressure = vec![0.0; count];
        // La dernière pression sert de départ à la suivante.
        for z in 0..old_size.z {
            for y in 0..old_size.y {
                let from = (old_size.x * (y + old_size.y * z)) as usize;
                let to = IVec3::new(0, y, z) + old_low - low;
                if to.cmplt(IVec3::ZERO).any() || to.cmpge(self.size).any() {
                    continue;
                }
                let width = old_size.x.min(self.size.x - to.x) as usize;
                let to = self.index(to);
                self.pressure[to..to + width].copy_from_slice(&old[from..from + width]);
            }
        }
        for a in AXES {
            self.velocity[a] = vec![0.0; count];
            self.weight[a] = vec![0.0; count];
        }
        self.full = vec![0.0; count];
        self.kelvin = vec![0.0; count];
        self.depth = vec![0.0; count];
        self.jump = vec![0.0; count];
        self.wall = vec![0.0; count];
        self.wall_velocity = vec![Vec3::ZERO; count];
    }

    /// Relève les parois en chaque coin.
    fn look(&mut self, walls: &Walls) {
        let [_, y, z] = self.strides();
        let (low, cell) = (self.low, self.cell);
        let place = |i: usize| IVec3::new((i % y) as i32, (i % z / y) as i32, (i / z) as i32);
        let mut found: Vec<(f32, Vec3)> = vec![(0.0, Vec3::ZERO); self.wall.len()];
        se_core::par_for_each_mut(&mut found, ROWS, |i, out| {
            *out = walls((low + place(i)).as_vec3() * cell);
        });
        for (i, (far, velocity)) in found.into_iter().enumerate() {
            self.wall[i] = far;
            self.wall_velocity[i] = velocity;
        }
    }

    /// Range les particules par cellule, puis dépose leur mouvement sur les faces.
    pub fn gather(&mut self, parcels: &[Parcel], liquid: &Liquid) {
        let cell = self.cell;
        let low = self.low;
        let layers = self.size.z as usize;
        let layer = |p: &Parcel| ((p.at.z / cell).floor() as i32 - low.z).max(0) as usize / SLAB;
        let mut starts = vec![0_usize; layers / SLAB + 2];
        for p in parcels {
            starts[layer(p) + 1] += 1;
        }
        for i in 1..starts.len() {
            starts[i] += starts[i - 1];
        }
        let mut next = starts.clone();
        self.sorted.resize(parcels.len(), Parcel::default());
        for p in parcels {
            let slot = &mut next[layer(p)];
            self.sorted[*slot] = *p;
            *slot += 1;
        }
        self.slabs.resize_with(starts.len() - 1, Slab::default);
        for (slab, ends) in self.slabs.iter_mut().zip(starts.windows(2)) {
            slab.range = ends[0]..ends[1];
        }
        let sorted = &self.sorted;
        se_core::par_for_each_mut(&mut self.slabs, 1, |_, slab| {
            slab.deposit(&sorted[slab.range.clone()], low, cell);
        });
        // Chaque couche de la grille additionne les tranches qui la touchent.
        let [_, stride, wide] = self.strides();
        let count = self.full.len();
        let mut sums = vec![[0.0_f32; 8]; count];
        let slabs = &self.slabs;
        let mut sheets: Vec<&mut [[f32; 8]]> = sums.chunks_mut(wide).collect();
        se_core::par_for_each_mut(&mut sheets, 1, |z, sheet| {
            for slab in slabs.iter().filter(|s| !s.range.is_empty()) {
                let k = z as i32 - slab.low.z;
                if k < 0 || k >= slab.size.z {
                    continue;
                }
                for j in 0..slab.size.y {
                    let from = (slab.size.x * (j + slab.size.y * k)) as usize;
                    let to = (slab.low.y + j) as usize * stride + slab.low.x as usize;
                    let row = &slab.sums[from..from + slab.size.x as usize];
                    for (out, add) in sheet[to..].iter_mut().zip(row) {
                        for (o, a) in out.iter_mut().zip(add) {
                            *o += a;
                        }
                    }
                }
            }
        });
        for a in AXES {
            se_core::par_fill(&sums, &mut self.weight[a], ROWS, |_, s| s[3 + a]);
            se_core::par_fill(&sums, &mut self.velocity[a], ROWS, |_, s| {
                if s[3 + a] > 1e-6 {
                    s[a] / s[3 + a]
                } else {
                    0.0
                }
            });
        }
        let kelvin = liquid.kelvin;
        se_core::par_fill(&sums, &mut self.kelvin, ROWS, |_, s| {
            if s[6] > 1e-6 { s[7] / s[6] } else { kelvin }
        });
        self.measure(&sums);
        self.hold_walls();
    }

    /// Part de liquide et distance à la surface, paroi comprise.
    fn measure(&mut self, sums: &[[f32; 8]]) {
        let mut full = std::mem::take(&mut self.full);
        let grid = &*self;
        se_core::par_fill(sums, &mut full, ROWS, |i, s| {
            if s[6] <= 0.0 || !inner_of(grid, i) {
                return 0.0;
            }
            // Contre une paroi, une partie du noyau n'a pas de place pour des particules.
            let room = share(grid.wall_at_center(i) / grid.cell);
            if room < 0.12 {
                return 0.0;
            }
            s[6] / PER_CELL / room
        });
        self.full = full;
        let mut depth = std::mem::take(&mut self.depth);
        let grid = &*self;
        se_core::par_fill(&grid.full, &mut depth, ROWS, |_, c| {
            far_from_share(*c) * grid.cell
        });
        self.depth = depth;
        // Dans la paroi, la surface continue tout droit.
        let grid = &*self;
        let strides = grid.strides();
        let mut behind: Vec<Option<(f32, f32)>> = vec![None; grid.depth.len()];
        se_core::par_for_each_mut(&mut behind, ROWS, |i, out| {
            if !inner_of(grid, i) || share(grid.wall_at_center(i) / grid.cell) >= 0.12 {
                return;
            }
            let (mut sum, mut count, mut heat) = (0.0, 0.0, 0.0);
            for s in strides {
                for j in [i - s, i + s] {
                    if grid.full[j] > 0.0 {
                        sum += grid.depth[j];
                        heat += grid.kelvin[j];
                        count += 1.0;
                    }
                }
            }
            if count > 0.0 {
                *out = Some((sum / count, heat / count));
            }
        });
        for (i, found) in behind.into_iter().enumerate() {
            if let Some((depth, kelvin)) = found {
                self.depth[i] = depth;
                self.kelvin[i] = kelvin;
            }
        }
        let grid = &*self;
        let mut wet: Vec<bool> = vec![false; grid.depth.len()];
        se_core::par_fill(&grid.full, &mut wet, ROWS, |i, c| {
            *c > 0.0 && grid.depth[i] < 0.0
        });
        self.liquid.clear();
        self.liquid.extend(
            (0..)
                .zip(&wet)
                .filter(|(_, w)| **w)
                .map(|(i, _): (u32, _)| i),
        );
    }

    /// Les faces prises dans une paroi ont sa vitesse.
    fn hold_walls(&mut self) {
        for a in AXES {
            let mut weight = std::mem::take(&mut self.weight[a]);
            let mut velocity = std::mem::take(&mut self.velocity[a]);
            let grid = &*self;
            let last = grid.full.len() - grid.strides()[1] - grid.strides()[2] - 1;
            se_core::par_for_each_mut(&mut weight, ROWS, |i, w| {
                if i < last && grid.wall_at_face(a, i) < 0.0 {
                    *w = -1.0;
                }
            });
            let known = &weight;
            se_core::par_for_each_mut(&mut velocity, ROWS, |i, v| {
                if known[i] < 0.0 {
                    *v = grid.wall_velocity[i][a];
                }
            });
            self.weight[a] = weight;
            self.velocity[a] = velocity;
        }
    }

    /// Ajoute `change` à la vitesse de toutes les faces libres.
    pub fn push(&mut self, change: Vec3) {
        for a in AXES {
            if change[a] != 0.0 {
                let weight = &self.weight[a];
                se_core::par_for_each_mut(&mut self.velocity[a], ROWS, |i, v| {
                    if weight[i] > 0.0 {
                        *v += change[a];
                    }
                });
            }
        }
    }

    /// Tension de surface : la courbure donne le saut de pression à la surface.
    pub fn pull_surface(&mut self, liquid: &Liquid, _dt: f32) {
        if liquid.tension <= 0.0 {
            return;
        }
        let grid = &*self;
        let [x, y, z] = grid.strides();
        let count = grid.depth.len();
        // Trois passages de lissage : le bruit des particules ne compte pas comme une ride.
        let mut soft: Vec<f32> = grid.full.iter().map(|c| c.min(1.0)).collect();
        let contact = liquid.contact.cos();
        for (i, s) in soft.iter_mut().enumerate() {
            // Une paroi mouillée attire le liquide, une autre le repousse.
            if inner_of(grid, i) && grid.wall_at_center(i) <= 0.0 {
                *s = 0.5 + 0.5 * contact;
            }
        }
        let mut next = vec![0.0; count];
        for _ in 0..2 {
            for s in [x, y, z] {
                let from = &soft;
                se_core::par_for_each_mut(&mut next, ROWS, |i, out| {
                    *out = if i >= s && i + s < count {
                        0.25 * from[i - s] + 0.5 * from[i] + 0.25 * from[i + s]
                    } else {
                        from[i]
                    };
                });
                std::mem::swap(&mut soft, &mut next);
            }
        }
        let mut jump = std::mem::take(&mut self.jump);
        let grid = &*self;
        let reach = 2.0 * grid.cell;
        se_core::par_for_each_mut(&mut jump, ROWS, |i, out| {
            *out = 0.0;
            if !inner_of(grid, i) || grid.depth[i].abs() > reach || soft[i] < 1e-4 {
                return;
            }
            let c = soft[i];
            let (px, mx) = (soft[i + x], soft[i - x]);
            let (py, my) = (soft[i + y], soft[i - y]);
            let (pz, mz) = (soft[i + z], soft[i - z]);
            let g = Vec3::new(px - mx, py - my, pz - mz) / 2.0;
            let size = g.length();
            if size < 0.02 {
                return;
            }
            let second = Vec3::new(px - 2.0 * c + mx, py - 2.0 * c + my, pz - 2.0 * c + mz);
            let cross = |a: usize, b: usize| {
                (soft[i + a + b] - soft[i + a - b] - soft[i + b - a] + soft[i - a - b]) / 4.0
            };
            let mixed =
                2.0 * (g.x * g.y * cross(x, y) + g.y * g.z * cross(y, z) + g.x * g.z * cross(z, x));
            let along = g.x * g.x * second.x + g.y * g.y * second.y + g.z * g.z * second.z + mixed;
            let bend = -(second.element_sum() * size * size - along) / size.powi(3) / grid.cell;
            // La grille ne voit pas de courbure plus serrée qu'elle.
            *out = liquid.tension * bend.clamp(-1.0 / grid.cell, 1.0 / grid.cell);
        });
        self.jump = jump;
    }

    /// Rend leur mouvement aux particules et les fait avancer.
    pub fn carry(
        &mut self,
        parcels: &mut Vec<Parcel>,
        liquid: &Liquid,
        (gravity, dt): (Vec3, f32),
    ) {
        std::mem::swap(parcels, &mut self.sorted);
        let grid = &*self;
        let cell = grid.cell;
        let cooling = liquid.cooling;
        se_core::par_for_each_mut(parcels, CHUNK, |_, p| {
            let here = grid.sample(p.at);
            let mut spin = [Vec3::ZERO; 3];
            let mut velocity = p.velocity + gravity * dt;
            for a in AXES {
                if let Some((v, s)) = here[a] {
                    velocity[a] = v;
                    spin[a] = s;
                }
            }
            // Point milieu.
            let half = p.at + velocity * dt * 0.5;
            let there = grid.sample(half);
            let mut pace = velocity;
            for a in AXES {
                if let Some((v, _)) = there[a] {
                    pace[a] = v;
                }
            }
            p.velocity = velocity;
            p.spin = spin;
            p.at += pace * dt;
            let (far, normal) = grid.wall_near(p.at);
            if far < SKIN * cell {
                p.at += normal * (SKIN * cell - far);
                let into = p.velocity.dot(normal);
                if into < 0.0 {
                    p.velocity -= normal * into;
                }
            }
            if let Some(cooling) = cooling {
                let i = grid.index_of(p.at);
                let bare = grid.depth[i] > -0.75 * cell;
                if bare {
                    p.bared += dt;
                    let loss =
                        cooling.flux(p.kelvin, ROOM) / (liquid.density * cooling.heat * cell);
                    p.kelvin = (p.kelvin - loss * dt).max(ROOM);
                }
            }
        });
    }

    fn index_of(&self, at: Vec3) -> usize {
        let c = (at / self.cell).floor().as_ivec3() - self.low;
        self.index(c.clamp(IVec3::ONE, self.size - 3))
    }

    /// Vitesse et sa variation, sur chaque axe, au point `at`.
    fn sample(&self, at: Vec3) -> [Option<(f32, Vec3)>; 3] {
        let strides = self.strides();
        let p = at / self.cell - self.low.as_vec3();
        AXES.map(|a| {
            let mut q = p - 0.5;
            q[a] += 0.5;
            let base = q.floor();
            let c = base.as_ivec3();
            if c.cmplt(IVec3::ZERO).any() || c.cmpge(self.size - 1).any() {
                return None;
            }
            let t = q - base;
            let start = self.index(c);
            let (mut sum, mut total) = (0.0, 0.0);
            let mut slope = Vec3::ZERO;
            let mut bias = Vec3::ZERO;
            for corner in 0..8_usize {
                let bits = [corner & 1, corner >> 1 & 1, corner >> 2];
                let i = start + bits[0] + bits[1] * strides[1] + bits[2] * strides[2];
                if self.weight[a][i] == 0.0 {
                    continue;
                }
                let part = AXES.map(|b| if bits[b] == 1 { t[b] } else { 1.0 - t[b] });
                let sign = AXES.map(|b| if bits[b] == 1 { 1.0 } else { -1.0 });
                let w = part[0] * part[1] * part[2];
                let v = self.velocity[a][i];
                let d = Vec3::new(
                    sign[0] * part[1] * part[2],
                    part[0] * sign[1] * part[2],
                    part[0] * part[1] * sign[2],
                );
                sum += w * v;
                total += w;
                slope += d * v;
                bias += d;
            }
            if total < 0.05 {
                return None;
            }
            let v = sum / total;
            Some((v, (slope - bias * v) / total / self.cell))
        })
    }

    /// Distance à la paroi en `at`, et direction pour s'en éloigner.
    fn wall_near(&self, at: Vec3) -> (f32, Vec3) {
        let q = at / self.cell - self.low.as_vec3();
        let base = q.floor();
        let c = base.as_ivec3();
        if c.cmplt(IVec3::ZERO).any() || c.cmpge(self.size - 1).any() {
            return (f32::MAX, Vec3::Y);
        }
        let t = q - base;
        let start = self.index(c);
        let strides = self.strides();
        let (mut far, mut slope) = (0.0, Vec3::ZERO);
        for corner in 0..8_usize {
            let bits = [corner & 1, corner >> 1 & 1, corner >> 2];
            let v = self.wall[start + bits[0] + bits[1] * strides[1] + bits[2] * strides[2]];
            let part = AXES.map(|b| if bits[b] == 1 { t[b] } else { 1.0 - t[b] });
            let sign = AXES.map(|b| if bits[b] == 1 { 1.0 } else { -1.0 });
            far += part[0] * part[1] * part[2] * v;
            slope += v * Vec3::new(
                sign[0] * part[1] * part[2],
                part[0] * sign[1] * part[2],
                part[0] * part[1] * sign[2],
            );
        }
        (far, slope.normalize_or(Vec3::Y))
    }
}

impl Slab {
    fn deposit(&mut self, parcels: &[Parcel], corner: IVec3, cell: f32) {
        if parcels.is_empty() {
            return;
        }
        let (mut low, mut high) = (IVec3::MAX, IVec3::MIN);
        for p in parcels {
            let c = (p.at / cell).floor().as_ivec3() - corner;
            low = low.min(c);
            high = high.max(c);
        }
        self.low = low - 1;
        // Une de plus : un arrondi peut faire passer une particule à la cellule suivante.
        self.size = high - low + 4;
        self.sums.clear();
        self.sums
            .resize(self.size.element_product() as usize, [0.0; 8]);
        let strides = [
            1,
            self.size.x as usize,
            (self.size.x * self.size.y) as usize,
        ];
        let start = (corner + self.low).as_vec3();
        for p in parcels {
            let q = p.at / cell - start;
            // Trois grilles de faces, puis celle des centres.
            for a in 0..4 {
                let mut r = q - 0.5;
                if a < 3 {
                    r[a] += 0.5;
                }
                let base = r.floor();
                let t = r - base;
                let c = base.as_ivec3();
                let first = c.x as usize + c.y as usize * strides[1] + c.z as usize * strides[2];
                for corner in 0..8_usize {
                    let bits = [corner & 1, corner >> 1 & 1, corner >> 2];
                    let part = AXES.map(|b| if bits[b] == 1 { t[b] } else { 1.0 - t[b] });
                    let w = part[0] * part[1] * part[2];
                    let out = &mut self.sums
                        [first + bits[0] + bits[1] * strides[1] + bits[2] * strides[2]];
                    if a < 3 {
                        let away = Vec3::new(
                            bits[0] as f32 - t.x,
                            bits[1] as f32 - t.y,
                            bits[2] as f32 - t.z,
                        ) * cell;
                        out[a] += w * (p.velocity[a] + p.spin[a].dot(away));
                        out[3 + a] += w;
                    } else {
                        out[6] += w;
                        out[7] += w * p.kelvin;
                    }
                }
            }
        }
    }
}

fn inner_of(grid: &Grid, i: usize) -> bool {
    grid.is_inner(grid.coords(i))
}

/// Part d'un noyau linéaire du bon côté d'un plan situé à `d` cellules.
fn share(d: f32) -> f32 {
    let d = d.clamp(-1.0, 1.0);
    if d < 0.0 {
        (1.0 + d) * (1.0 + d) / 2.0
    } else {
        1.0 - (1.0 - d) * (1.0 - d) / 2.0
    }
}

/// Distance à la surface, en cellules, qui donne cette part de liquide.
fn far_from_share(c: f32) -> f32 {
    if c < 0.5 {
        1.0 - (2.0 * c.max(0.0)).sqrt()
    } else {
        (2.0 * (1.0 - c).max(0.0)).sqrt() - 1.0
    }
}
