//! Peau du liquide : une surface lisse tirée de la grille, et les gouttes qui s'en sont séparées.

use glam::{IVec3, Vec3};

use super::grid::{AXES, BLOCK, CELLS, Grid};
use super::{Bulk, Parcel};
use crate::Droplet;

/// Sommet de la peau.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkinPoint {
    pub at: Vec3,
    /// Vers l'air.
    pub normal: Vec3,
    pub velocity: Vec3,
    /// Liquide à traverser derrière ce point (m).
    pub thick: f32,
    /// Temps passé à l'air (s).
    pub age: f32,
    /// `true` sur un filet en l'air : on voit au travers des deux côtés.
    pub thread: bool,
}

/// Surface fermée : trois sommets par triangle.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Skin {
    pub points: Vec<SkinPoint>,
    pub triangles: Vec<u32>,
    /// Gouttes trop petites pour la grille.
    pub loose: Vec<Droplet>,
}

/// Cellules traversées au plus pour mesurer l'épaisseur.
const DEEP: usize = 48;
/// Pas de cette mesure, en cellules.
const STRIDE: f32 = 0.8;
/// Épaisseur de la peau la plus mince, en cellules.
const THIN: f32 = 0.3;
/// Épaisseur d'un filet, en cellules, au plus.
const THREAD: f32 = 9.0;
const NONE: u32 = u32::MAX;

impl Bulk {
    /// Peau du liquide au dernier calcul.
    #[must_use]
    pub fn skin(&self) -> Skin {
        let grid = &self.grid;
        let cell = self.cell;
        if grid.depth.len() <= BLOCK || self.parcels.is_empty() {
            return Skin {
                loose: self.parcels.iter().map(|p| self.droplet(p)).collect(),
                ..Skin::default()
            };
        }
        // Le vide d'une paroi n'est pas de l'air : il rongerait un film posé dessus.
        let solid = grid.solid();
        let (mut soft, mut spare) = (wrap(self), Vec::new());
        // Une lame qui tombe s'amincit jusqu'à passer entre les centres des cellules.
        let falls = self.nozzles.iter().any(|n| n.half != Vec3::ZERO);
        // Un film posé aussi : sa surface passerait sous la paroi qui le porte.
        let sharp = soft.clone();
        grid.blur(&mut soft, &mut spare, Some(&solid));
        mend(grid, &sharp, &mut soft, if falls { f32::MAX } else { cell });
        // Les reflets et les images vues au travers grossissent le moindre grain : la pente se lit
        // sur un champ plus lisse que la place.
        let mut even = soft.clone();
        for _ in 0..3 {
            grid.blur(&mut even, &mut spare, Some(&solid));
        }
        let slope =
            |c: usize| Vec3::from_array(AXES.map(|a| even[grid.up(a, c)] - even[grid.down(a, c)]));
        let ages = if self.liquid.cooling.is_some() {
            self.ages()
        } else {
            Vec::new()
        };
        // Cases traversées : chacune entre huit centres de cellules, rangée sous son premier.
        let corners = |i: usize| -> [usize; 8] {
            let x = grid.up(0, i);
            let (y, xy) = (grid.up(1, i), grid.up(1, x));
            [
                i,
                x,
                y,
                xy,
                grid.up(2, i),
                grid.up(2, x),
                grid.up(2, y),
                grid.up(2, xy),
            ]
        };
        // Distance à la sortie du liquide, air ou paroi, entre les centres de cellules.
        let outside = |at: Vec3| -> f32 {
            let low = (at - 0.5).floor();
            let part = at - 0.5 - low;
            let mut sum = 0.0;
            for k in 0..8 {
                let bit = IVec3::new(k & 1, k >> 1 & 1, k >> 2);
                let near = Vec3::select(bit.cmpeq(IVec3::ONE), part, 1.0 - part);
                let c = grid.index_of(low.as_ivec3() + bit);
                let value = if c < BLOCK {
                    cell
                } else {
                    soft[c].max(-grid.wall_at_center(c))
                };
                sum += value * near.element_product();
            }
            sum
        };
        let point = |i: usize| -> Option<SkinPoint> {
            let around = corners(i);
            let values = around.map(|c| soft[c]);
            let wet = values.iter().filter(|v| **v < 0.0).count();
            if wet == 0 || wet == 8 {
                return None;
            }
            let bit = |k: usize| Vec3::new((k & 1) as f32, (k >> 1 & 1) as f32, (k >> 2) as f32);
            let (mut sum, mut count) = (Vec3::ZERO, 0.0);
            for (k, value) in values.iter().enumerate() {
                for axis in [1, 2, 4] {
                    let j = k | axis;
                    if j != k && (*value < 0.0) != (values[j] < 0.0) {
                        sum += bit(k).lerp(bit(j), value / (value - values[j]));
                        count += 1.0;
                    }
                }
            }
            let local = sum / count;
            let place = grid.place(i) + 0.5 + local;
            let mut normal = Vec3::ZERO;
            for (k, c) in around.iter().enumerate() {
                let near = bit(k) * local + (1.0 - bit(k)) * (1.0 - local);
                normal += slope(*c) * near.element_product();
            }
            let normal = normal.normalize_or(Vec3::Y);
            let mut velocity = Vec3::ZERO;
            for a in AXES {
                let (mut total, mut weight) = (0.0, 0.0);
                for c in around {
                    for f in [c, grid.up(a, c)] {
                        if grid.weight[a][f] > 0.0 {
                            total += grid.velocity[a][f];
                            weight += 1.0;
                        }
                    }
                }
                if weight > 0.0 {
                    velocity[a] = total / weight;
                }
            }
            // Un film plus mince qu'une cellule garde sur la grille la vitesse de sa chute, que ses
            // particules perdent contre la paroi : suivie telle quelle, sa surface passerait dessous.
            let (mut wall, mut away) = (0.0, Vec3::ZERO);
            for (k, c) in around.iter().enumerate() {
                let far = grid.wall_at_center(*c);
                let near = bit(k) * local + (1.0 - bit(k)) * (1.0 - local);
                wall += far * near.element_product();
                away += far * (2.0 * bit(k) - 1.0);
            }
            let away = away.normalize_or_zero();
            let into = velocity.dot(away).min(0.0);
            velocity -= away * into * (2.0 - wall / cell).clamp(0.0, 1.0);
            // En ligne droite dans le liquide, jusqu'à ressortir ou toucher le fond.
            let (mut thick, mut through) = (DEEP as f32 * STRIDE, false);
            for n in 1..DEEP {
                let far = n as f32 * STRIDE;
                let c = grid.index_of((place - normal * far).floor().as_ivec3());
                if c < BLOCK || soft[c] >= 0.0 {
                    // Contre une paroi, ce n'est pas un filet : elle est mouillée juste derrière.
                    through = c < BLOCK || grid.wall_at_center(c) > cell;
                    // Sortie entre deux relevés : arrêtée à une cellule entière, l'épaisseur
                    // sauterait d'un point à l'autre et rayerait une lame mince.
                    thick = (far - 2.0 * STRIDE).max(THIN);
                    let mut depth = outside(place - normal * thick);
                    for _ in 0..6 {
                        if depth >= 0.0 {
                            break;
                        }
                        let next = outside(place - normal * (thick + 0.5 * STRIDE));
                        let share = if next > 0.0 {
                            depth / (depth - next)
                        } else {
                            1.0
                        };
                        thick += 0.5 * STRIDE * share;
                        depth = next;
                    }
                    break;
                }
            }
            let free = grid.wall_at_center(i) > 1.5 * cell;
            let (mut old, mut count) = (0.0, 0.0);
            for c in around {
                if let Some((age, n)) = ages.get(c) {
                    old += age;
                    count += n;
                }
            }
            Some(SkinPoint {
                // La grille a été relevée avant que les particules n'avancent.
                at: place * cell + velocity * self.last,
                normal,
                velocity,
                thick: thick * cell,
                age: if count > 0.0 { old / count } else { 0.0 },
                thread: free && through && thick < THREAD,
            })
        };
        // La surface ne passe que dans les blocs où elle change de côté, voisins compris.
        let sides: Vec<(bool, bool)> = (soft.as_chunks::<BLOCK>().0.iter())
            .map(|b| (b.iter().any(|v| *v < 0.0), b.iter().any(|v| *v >= 0.0)))
            .collect();
        let crossed: Vec<u32> = (1..sides.len() as u32)
            .filter(|n| {
                let near = grid.around(*n as usize).iter().map(|k| sides[*k as usize]);
                let (wet, dry) = near.fold((false, false), |a, b| (a.0 | b.0, a.1 | b.1));
                wet && dry
            })
            .collect();
        let cells_of = |n: u32| n as usize * BLOCK..(n as usize + 1) * BLOCK;
        let found: Vec<Vec<(u32, SkinPoint)>> = se_core::par_map(&crossed, 32, |_, n| {
            (cells_of(*n))
                .filter_map(|i| Some((i as u32, point(i)?)))
                .collect()
        });
        let mut names = vec![NONE; soft.len()];
        let mut points = Vec::with_capacity(found.iter().map(Vec::len).sum());
        for (i, point) in found.into_iter().flatten() {
            names[i as usize] = points.len() as u32;
            points.push(point);
        }
        let faces = |i: usize, triangles: &mut Vec<u32>| {
            let here = soft[i] < 0.0;
            for a in AXES {
                let next = grid.up(a, i);
                if here == (soft[next] < 0.0) {
                    continue;
                }
                // Les quatre cases autour de cette arête forment un carré.
                let (u, v) = ((a + 1) % 3, (a + 2) % 3);
                let quad = [
                    grid.down(v, grid.down(u, i)),
                    grid.down(v, i),
                    i,
                    grid.down(u, i),
                ]
                .map(|c| names[c]);
                if quad.contains(&NONE) {
                    continue;
                }
                let [a, b, c, d] = quad;
                triangles.extend(if here {
                    [a, b, c, a, c, d]
                } else {
                    [a, c, b, a, d, c]
                });
            }
        };
        let triangles = se_core::par_map(&crossed, 32, |_, n| {
            let mut out = Vec::new();
            for i in cells_of(*n) {
                faces(i, &mut out);
            }
            out
        })
        .concat();
        // Une goutte seule ne remplit aucune cellule.
        let bunches: Vec<&[Parcel]> = self.parcels.chunks(1024).collect();
        let loose = se_core::par_map(&bunches, 4, |_, bunch| {
            (bunch.iter())
                .filter(|p| {
                    let c = grid.index_of((self.gathered(p) / cell).floor().as_ivec3());
                    c < BLOCK || soft[c] > 0.35 * cell
                })
                .map(|p| self.droplet(p))
                .collect::<Vec<_>>()
        })
        .concat();
        Skin {
            points,
            triangles,
            loose,
        }
    }

    /// Où était la particule quand la grille a été relevée, avant son dernier trajet : c'est là que
    /// la grille connaît ses voisines.
    fn gathered(&self, p: &Parcel) -> Vec3 {
        p.at - p.velocity * self.last
    }

    fn droplet(&self, p: &Parcel) -> Droplet {
        Droplet {
            at: p.at,
            velocity: p.velocity,
            volume: self.parcel_volume() * p.weight,
            age: p.bared,
            rests: self.grid.rests(p.at),
            ..Droplet::default()
        }
    }

    /// Temps passé à l'air dans chaque cellule : somme, et nombre de particules.
    fn ages(&self) -> Vec<(f32, f32)> {
        let mut out = vec![(0.0, 0.0); self.grid.depth.len()];
        for p in &self.parcels {
            let c = (self.grid).index_of((self.gathered(p) / self.cell).floor().as_ivec3());
            if c >= BLOCK {
                out[c].0 += p.bared;
                out[c].1 += 1.0;
            }
        }
        out
    }
}

/// Portée d'une particule autour d'elle, en cellules.
const REACH: f32 = 1.5;
/// Distance de la surface aux particules qui la bordent, en cellules.
const COVER: f32 = 0.62;
/// Côté de ce qu'un bloc touche : lui, et deux cellules de chaque côté.
const WIDE: usize = 8;

/// Lisser troue une lame mince quand elle passe entre deux centres de cellules : là où le liquide
/// n'a pas deux cellules d'épaisseur, `soft` retrouve la valeur d'avant. Seulement à moins de `near`
/// d'une paroi (m).
fn mend(grid: &Grid, sharp: &[f32], soft: &mut [f32], near: f32) {
    // De l'air à moins de deux cellules, de ce côté ?
    let ends = |i: usize, next: &dyn Fn(usize) -> usize| {
        let beside = next(i);
        beside < BLOCK || sharp[beside] >= 0.0 || sharp[next(beside)] >= 0.0
    };
    se_core::par_for_each_mut(soft, CELLS, |i, soft| {
        if i < BLOCK || sharp[i] >= 0.0 || *soft <= sharp[i] || grid.wall_at_center(i) > near {
            return;
        }
        let thin = |a| ends(i, &|c| grid.up(a, c)) && ends(i, &|c| grid.down(a, c));
        if AXES.into_iter().any(thin) {
            *soft = sharp[i];
        }
    });
}

/// Distance à la surface qui enveloppe les particules (Zhu et Bridson, 2005) : un filet ou un film
/// plus mince qu'une cellule y reste d'un seul tenant.
fn wrap(bulk: &Bulk) -> Vec<f32> {
    let (grid, cell) = (&bulk.grid, bulk.cell);
    let blocks: Vec<usize> = (0..grid.depth.len() / BLOCK).collect();
    // Ce que chaque bloc dépose autour de lui : poids, puis positions pesées depuis son coin.
    let given: Vec<Option<Box<[[f32; 4]; WIDE * WIDE * WIDE]>>> =
        se_core::par_map(&blocks, 16, |_, n| {
            let (from, to) = grid.parcels_of(*n);
            if *n == 0 || from == to {
                return None;
            }
            let mut out = Box::new([[0.0; 4]; WIDE * WIDE * WIDE]);
            let start = (grid.corner(*n) - 2).as_vec3();
            for p in &bulk.parcels[from..to] {
                let q = bulk.gathered(p) / cell - start - 0.5;
                let low = (q - REACH).ceil().max(Vec3::ZERO).as_uvec3();
                let high = (q + REACH)
                    .floor()
                    .min(Vec3::splat(WIDE as f32 - 1.0))
                    .as_uvec3();
                for z in low.z..=high.z {
                    for y in low.y..=high.y {
                        for x in low.x..=high.x {
                            let away = q - Vec3::new(x as f32, y as f32, z as f32);
                            let w = 1.0 - away.length_squared() / (REACH * REACH);
                            if w > 0.0 {
                                let w = w * w * w;
                                let sum =
                                    &mut out[x as usize + WIDE * (y as usize + WIDE * z as usize)];
                                sum[0] += w;
                                sum[1] += w * away.x;
                                sum[2] += w * away.y;
                                sum[3] += w * away.z;
                            }
                        }
                    }
                }
            }
            Some(out)
        });
    let mut sums = vec![[[0.0_f32; 4]; BLOCK]; blocks.len()];
    se_core::par_for_each_mut(&mut sums, 64, |n, out| {
        if n == 0 {
            return;
        }
        for (k, other) in grid.around(n).iter().enumerate() {
            let Some(given) = &given[*other as usize] else {
                continue;
            };
            let d = [k % 3, k / 3 % 3, k / 9];
            // Cellules communes au bloc et à ce que son voisin touche.
            let span = |d: usize| match d {
                0 => (0, 2),
                1 => (0, 4),
                _ => (2, 4),
            };
            let shift = |x: usize, d: usize| x + 6 - 4 * d;
            for z in span(d[2]).0..span(d[2]).1 {
                for y in span(d[1]).0..span(d[1]).1 {
                    for x in span(d[0]).0..span(d[0]).1 {
                        let from = shift(x, d[0]) + WIDE * (shift(y, d[1]) + WIDE * shift(z, d[2]));
                        for (o, g) in out[x + 4 * (y + 4 * z)].iter_mut().zip(given[from]) {
                            *o += g;
                        }
                    }
                }
            }
        }
    });
    let sums = sums.as_flattened();
    se_core::par_map(sums, CELLS, |_, [w, x, y, z]| {
        if *w < 1e-4 {
            return cell;
        }
        let away = Vec3::new(*x, *y, *z).length() / w;
        (away - COVER) * cell
    })
}

impl Grid {
    /// Premier coin de la cellule `i`, en cellules du monde.
    fn place(&self, i: usize) -> Vec3 {
        let l = (i % BLOCK) as i32;
        (self.corner(i / BLOCK) + IVec3::new(l % 4, l / 4 % 4, l / 16)).as_vec3()
    }
}
