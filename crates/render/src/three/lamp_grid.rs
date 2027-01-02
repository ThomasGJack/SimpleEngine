//! Lampes utiles aux rayons : une grille du monde donne, à chaque endroit, les lampes qui peuvent
//! l'éclairer.
//!
//! Un rayon de rebond ou de reflet touche la scène n'importe où. Il y tirait huit lampes au hasard
//! parmi toutes celles de la ville : neuf points éclairés sur dix n'en trouvaient aucune, et le
//! dixième comptait pour tous les autres. Chaque case garde maintenant la liste des lampes dont la
//! portée et le faisceau l'atteignent, sans jamais en perdre une : l'image moyenne est la même, le
//! grain baisse, et le rayon ne lit que des lampes qui comptent.
//!
//! La grille couvre la portée de toutes les lampes : dehors, aucune n'éclaire.

use glam::{UVec3, Vec3};

use super::myriade::Beam;

/// Cases au plus.
const MAX_CELLS: f32 = 8192.0;
/// Cases visitées au plus pour ranger toutes les lampes ; au-delà, les cases grandissent.
const MAX_VISITS: u32 = 50_000;
/// Une liste compte au plus ce nombre de lampes ; une case plus chargée renvoie à toutes.
const MAX_LISTED: u32 = 126;
/// Nombre qui marque une telle case.
const EVERY_LAMP: u32 = 127;
/// Une case s'écrit `début × 128 + nombre` dans un flottant, exact sous 2^24.
const PACK: u32 = 128;
/// Longueur des listes mises bout à bout.
const MAX_ENTRIES: u32 = (1 << 24) / PACK - 1;
/// Lignes d'en-tête : (coin, taille d'une case), (cases par axe, 0).
const HEAD_ROWS: usize = 2;

/// Une lampe à ranger.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Lamp {
    pub position: Vec3,
    pub range: f32,
    pub beam: Option<Beam>,
}

/// Coin et taille des cases, nombre de cases par axe.
#[derive(Debug, Clone, Copy)]
struct Shape {
    low: Vec3,
    cell: f32,
    dims: UVec3,
}

impl Shape {
    fn of(lamps: &[Lamp]) -> Option<Self> {
        let (mut low, mut high) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        for l in lamps {
            low = low.min(l.position - l.range);
            high = high.max(l.position + l.range);
        }
        let size = high - low;
        if !(size.is_finite() && size.min_element() > 0.0) {
            return None;
        }
        let mut cell = (size.x * size.y * size.z / MAX_CELLS).cbrt();
        loop {
            // Arrondi au-dessus : le bord opposé reste dans la dernière case.
            let dims = (size / cell).floor().as_uvec3() + 1;
            let shape = Self { low, cell, dims };
            let visits: u32 = lamps
                .iter()
                .map(|l| {
                    let (a, b) = shape.touched(l);
                    (b - a + 1).element_product()
                })
                .fold(0, u32::saturating_add);
            if (visits <= MAX_VISITS && dims.as_vec3().element_product() <= MAX_CELLS)
                || dims == UVec3::ONE
            {
                return Some(shape);
            }
            cell *= 1.25;
        }
    }

    /// Cases extrêmes que la portée de la lampe recouvre.
    fn touched(&self, l: &Lamp) -> (UVec3, UVec3) {
        // Marge : un arrondi du shader ne range jamais un point dans la case d'à côté.
        let reach = Vec3::splat(l.range + self.cell * 1e-3);
        let at = |p: Vec3| {
            ((p - self.low) / self.cell)
                .max(Vec3::ZERO)
                .as_uvec3()
                .min(self.dims - 1)
        };
        (at(l.position - reach), at(l.position + reach))
    }

    fn reaches(&self, l: &Lamp, cell: UVec3) -> bool {
        let half = self.cell * 0.5;
        let to = self.low + (cell.as_vec3() + 0.5) * self.cell - l.position;
        let gap = (to.abs() - half).max(Vec3::ZERO);
        let range = l.range + self.cell * 1e-3;
        // Boule qui entoure la case.
        gap.length_squared() <= range * range
            && l.beam
                .is_none_or(|b| b.reaches(to, half * 3f32.sqrt() * 1.01 + 1e-3))
    }

    fn index(&self, cell: UVec3) -> usize {
        ((cell.z * self.dims.y + cell.y) * self.dims.x + cell.x) as usize
    }
}

/// Grille de l'image précédente : refaite seulement quand une lampe change.
#[derive(Debug, Default)]
pub(crate) struct LampGrid {
    lamps: Vec<Lamp>,
    rows: Vec<[f32; 4]>,
}

impl LampGrid {
    pub(crate) fn rows(&mut self, lamps: Vec<Lamp>) -> &[[f32; 4]] {
        if self.lamps != lamps {
            self.rows = rows(&lamps);
            self.lamps = lamps;
        }
        &self.rows
    }
}

/// Lignes de la grille pour le tampon des lampes (`lamp_grid.wgsl`) : en-tête, cases, puis listes.
/// Vide si aucune lampe n'est rangeable : les rayons les lisent alors toutes.
fn rows(lamps: &[Lamp]) -> Vec<[f32; 4]> {
    let Some(shape) = Shape::of(lamps) else {
        return Vec::new();
    };
    let cells = shape.dims.element_product() as usize;
    let mut counts = vec![0u32; cells];
    let mut hits: Vec<(u32, u32)> = Vec::new();
    for (i, l) in lamps.iter().enumerate() {
        let (a, b) = shape.touched(l);
        for z in a.z..=b.z {
            for y in a.y..=b.y {
                for x in a.x..=b.x {
                    let cell = UVec3::new(x, y, z);
                    if shape.reaches(l, cell) {
                        let at = shape.index(cell);
                        counts[at] += 1;
                        hits.push((at as u32, i as u32));
                    }
                }
            }
        }
    }
    let mut total = 0;
    // Début de chaque liste ; `None` : case renvoyée à toutes les lampes.
    let mut starts: Vec<Option<u32>> = Vec::with_capacity(cells);
    let first = (HEAD_ROWS * 4) as u32;
    let mut words = vec![0.0; HEAD_ROWS * 4 + cells];
    for (word, count) in words[first as usize..].iter_mut().zip(&counts) {
        if *count > MAX_LISTED || total + count > MAX_ENTRIES {
            *word = EVERY_LAMP as f32;
            starts.push(None);
        } else {
            *word = (total * PACK + count) as f32;
            starts.push(Some(total));
            total += count;
        }
    }
    let lists = words.len();
    words.resize((lists + total as usize).next_multiple_of(4), 0.0);
    for (cell, lamp) in hits {
        if let Some(next) = &mut starts[cell as usize] {
            words[lists + *next as usize] = lamp as f32;
            *next += 1;
        }
    }
    words[..4].copy_from_slice(&shape.low.extend(shape.cell).to_array());
    words[4..8].copy_from_slice(&shape.dims.as_vec3().extend(0.0).to_array());
    words.as_chunks::<4>().0.to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::three::lamp::LampShape;

    /// Ce que lit `lamps_near` : les lampes de la case du point, ou `None` pour toutes.
    fn near(rows: &[[f32; 4]], p: Vec3) -> Option<Vec<usize>> {
        let word = |i: usize| rows[i / 4][i % 4];
        let low = Vec3::new(word(0), word(1), word(2));
        let dims = Vec3::new(word(4), word(5), word(6));
        let at = ((p - low) / word(3)).floor();
        if at.min_element() < 0.0 || (dims - at).min_element() <= 0.0 {
            return Some(Vec::new());
        }
        let cells = dims.element_product() as usize;
        let packed = word(8 + ((at.z * dims.y + at.y) * dims.x + at.x) as usize) as u32;
        let (start, count) = ((packed / PACK) as usize, packed % PACK);
        (count != EVERY_LAMP).then(|| {
            (0..count as usize)
                .map(|k| word(8 + cells + start + k) as usize)
                .collect()
        })
    }

    fn random(seed: &mut u32, lo: f32, hi: f32) -> f32 {
        *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        lo + (hi - lo) * (*seed >> 8) as f32 / (1u32 << 24) as f32
    }

    fn city(count: usize, range: (f32, f32), seed: &mut u32) -> Vec<Lamp> {
        (0..count)
            .map(|i| {
                let axis = Vec3::new(
                    random(seed, -1.0, 1.0),
                    random(seed, -1.0, 0.2),
                    random(seed, -1.0, 1.0),
                );
                Lamp {
                    position: Vec3::new(
                        random(seed, -80.0, 80.0),
                        random(seed, 1.0, 10.0),
                        random(seed, -80.0, 80.0),
                    ),
                    range: random(seed, range.0, range.1),
                    beam: (i % 2 == 0)
                        .then(|| {
                            Beam::of(&LampShape {
                                axis,
                                ..LampShape::spot(20.0, 70.0)
                            })
                        })
                        .flatten(),
                }
            })
            .collect()
    }

    #[test]
    fn no_lamp_that_lights_a_point_is_missing() {
        let mut seed = 3;
        for (count, range) in [(1, (5.0, 6.0)), (40, (3.0, 60.0)), (1000, (4.0, 12.0))] {
            let lamps = city(count, range, &mut seed);
            let rows = rows(&lamps);
            let (mut lit, mut listed) = (0, 0);
            for _ in 0..3000 {
                let p = Vec3::new(
                    random(&mut seed, -90.0, 90.0),
                    random(&mut seed, -2.0, 15.0),
                    random(&mut seed, -90.0, 90.0),
                );
                let list = near(&rows, p);
                listed += list.as_ref().map_or(count, Vec::len);
                for (i, l) in lamps.iter().enumerate() {
                    let to = p - l.position;
                    let inside = to.length() < l.range
                        && l.beam
                            .is_none_or(|b| to.normalize().dot(b.axis) > b.half_angle.1);
                    if inside {
                        lit += 1;
                        assert!(list.as_ref().is_none_or(|n| n.contains(&i)), "{i} {p}");
                    }
                }
            }
            // Les listes restent proches de ce qui éclaire vraiment.
            assert!(listed < lit * 4 + 3000, "{count} : {listed} pour {lit}");
        }
    }

    #[test]
    fn a_crowded_cell_points_to_every_lamp() {
        let lamp = Lamp {
            position: Vec3::ZERO,
            range: 5.0,
            beam: None,
        };
        assert_eq!(near(&rows(&[lamp; 200]), Vec3::ONE), None);
        assert_eq!(
            near(&rows(&[lamp; 20]), Vec3::ONE).map(|l| l.len()),
            Some(20)
        );
        assert!(rows(&[]).is_empty());
    }

    #[test]
    fn huge_ranges_stay_cheap() {
        let lamps = city(1000, (200.0, 5000.0), &mut 9);
        let shape = Shape::of(&lamps).unwrap();
        let visits: u32 = lamps
            .iter()
            .map(|l| {
                let (a, b) = shape.touched(l);
                (b - a + 1).element_product()
            })
            .sum();
        assert!(visits <= MAX_VISITS, "{visits}");
    }
}
