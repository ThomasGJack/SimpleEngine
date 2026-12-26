//! Coupe d'un tissu : maillage simulé à deux finesses, étirement et pliage au repos, triangles
//! rangés en lots sans sommet commun (résolus ensemble sans se gêner).

use std::collections::HashMap;

use glam::{DVec3, Vec2, Vec3};

use super::Fabric;
use crate::ClothError;

/// Sommets ou triangles traités par un groupe de calcul.
pub const BLOCK: usize = 64;
/// Part de la raideur qui reste en compression : un tissu comprimé flambe en plis plus petits
/// que les mailles.
pub const BUCKLED: f32 = 0.1;

/// Triangle au repos.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Panel {
    /// Sommets.
    pub corners: [u32; 3],
    /// Inverse de la matrice de repos dans le repère (chaîne, trame) : m00, m10, m01, m11.
    pub inverse: [f32; 4],
    /// Aire (m²), comptée autant de fois qu'il y a d'épaisseurs cousues ensemble.
    pub area: f32,
}

/// Pli possible entre deux triangles : flexion isométrique (Bergou et al., 2006), dont la force
/// est linéaire et la même dans toutes les poses.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fold {
    /// Arête commune, puis les deux sommets opposés.
    pub corners: [u32; 4],
    /// Poids de chaque sommet dans la courbure.
    pub weights: [f32; 4],
    /// 3 / (somme des deux aires) (1/m²), à multiplier par la raideur en flexion.
    pub scale: f32,
}

/// Éléments de chaque sommet, à la suite : ceux du sommet `i` vont de `start[i]` à `start[i + 1]`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Links {
    /// Débuts.
    pub start: Vec<u32>,
    /// Éléments.
    pub items: Vec<u32>,
}

impl Links {
    pub(crate) fn new(count: usize, pairs: &[(u32, u32)]) -> Self {
        let mut start = vec![0u32; count + 1];
        for (row, _) in pairs {
            start[*row as usize + 1] += 1;
        }
        for i in 0..count {
            start[i + 1] += start[i];
        }
        let mut next = start.clone();
        let mut items = vec![0; pairs.len()];
        for (row, item) in pairs {
            let at = &mut next[*row as usize];
            items[*at as usize] = *item;
            *at += 1;
        }
        Self { start, items }
    }

    /// Éléments du sommet `i`.
    #[must_use]
    pub fn of(&self, i: usize) -> &[u32] {
        &self.items[self.start[i] as usize..self.start[i + 1] as usize]
    }
}

/// Maillage simulé à une finesse.
#[derive(Debug, Clone, PartialEq)]
pub struct Mesh {
    /// Sommets simulés.
    pub count: usize,
    /// Triangles, lot après lot.
    pub panels: Vec<Panel>,
    /// Bornes des lots dans `panels`.
    pub batches: Vec<u32>,
    /// Plis.
    pub folds: Vec<Fold>,
    /// Aire de chaque sommet (m²), épaisseurs comprises.
    pub area: Vec<f32>,
    /// Sommet → triangles.
    pub around: Links,
    /// Sommet → sommets dont la place le plie.
    pub bends: Links,
    /// Raideur de chacun de ces liens, à multiplier par celle de l'étoffe.
    pub stiffness: Vec<f32>,
    /// Triangle → triangles qui le touchent, lui compris.
    pub rings: Links,
    /// Pour chaque triangle, celui d'en face de chaque coin, par-delà l'arête (lui-même au bord).
    pub across: Vec<[u32; 3]>,
    /// Triangle au bord du tissu.
    pub border: Vec<bool>,
    /// Longueur moyenne des arêtes (m).
    pub edge: f32,
}

/// Tissu prêt à être simulé, à toutes ses finesses.
#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    /// Nom (messages).
    pub name: String,
    /// Étoffe.
    pub fabric: Fabric,
    /// Position de repos de chaque sommet du maillage fin ; les premiers sont ceux du maillage
    /// grossier, sans changement de numéro.
    pub rest: Vec<Vec3>,
    /// Du plus grossier au plus fin.
    pub levels: Vec<Mesh>,
    /// Sommets fins ajoutés à chaque niveau : le milieu de deux sommets connus.
    pub middles: Vec<Vec<[u32; 2]>>,
    /// Part de chaque sommet qui suit le squelette ou l'attache (1 : cousu).
    pub held: Vec<f32>,
    /// Laisses de chaque sommet : un sommet cousu et la longueur de tissu qui les sépare. Le
    /// poids d'un grand tissu remonte ainsi jusqu'à ses attaches en un seul pas (Kim et al.,
    /// 2012) ; longueur 0 : aucune.
    pub leashes: Vec<[(u32, f32); LEASHES]>,
}

/// Laisses par sommet.
pub const LEASHES: usize = 3;

/// Direction de la chaîne et longueurs au repos d'un triangle.
#[derive(Debug, Clone, Copy)]
pub enum Cut {
    /// Tissu taillé dans sa forme de repos ; la chaîne suit cette direction du mieux possible.
    Along(Vec3),
    /// Patron à plat : coordonnées (chaîne, trame) des trois coins (m).
    Pattern([Vec2; 3]),
}

fn fail(name: &str, message: String) -> ClothError {
    ClothError::Mesh {
        garment: name.to_owned(),
        message,
    }
}

fn split(faces: &[[u32; 3]], count: usize) -> (Vec<[u32; 3]>, Vec<[u32; 2]>) {
    let mut middles = Vec::new();
    let mut known: HashMap<(u32, u32), u32> = HashMap::new();
    let mut out = Vec::with_capacity(faces.len() * 4);
    for &[a, b, c] in faces {
        let [ab, bc, ca] = [(a, b), (b, c), (c, a)].map(|(p, q)| {
            *known.entry((p.min(q), p.max(q))).or_insert_with(|| {
                middles.push([p.min(q), p.max(q)]);
                (count + middles.len() - 1) as u32
            })
        });
        out.extend([[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]);
    }
    (out, middles)
}

/// Coupe d'un sous-triangle du triangle `cut` : `at` = place de ses coins, en part des côtés.
fn split_cut(cut: Cut) -> [Cut; 4] {
    match cut {
        Cut::Along(_) => [cut; 4],
        Cut::Pattern([a, b, c]) => {
            let (ab, bc, ca) = ((a + b) * 0.5, (b + c) * 0.5, (c + a) * 0.5);
            [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]].map(Cut::Pattern)
        }
    }
}

impl Mesh {
    /// Maillage simulé des triangles `faces`, dont la coupe est donnée face par face.
    ///
    /// # Errors
    /// Triangle sans surface, arête partagée par plus de deux triangles.
    pub fn new(
        name: &str,
        rest: &[Vec3],
        faces: &[[u32; 3]],
        cuts: &[(Cut, f32)],
    ) -> Result<Self, ClothError> {
        let count = rest.len();
        let mut panels = Vec::with_capacity(faces.len());
        let mut area = vec![0.0f32; count];
        let mut flat = Vec::with_capacity(faces.len());
        for (k, (face, (cut, layers))) in faces.iter().zip(cuts).enumerate() {
            let [a, b, c] = face.map(|i| rest[i as usize].as_dvec3());
            let (first, second) = (b - a, c - a);
            let normal = first.cross(second);
            let (d1, d2) = match cut {
                Cut::Pattern([p, q, r]) => ((*q - *p).as_dvec2(), (*r - *p).as_dvec2()),
                Cut::Along(warp) => {
                    let n = normal.normalize_or(DVec3::Y);
                    let along = warp
                        .as_dvec3()
                        .reject_from_normalized(n)
                        .try_normalize()
                        .unwrap_or_else(|| n.any_orthonormal_vector());
                    let across = n.cross(along);
                    (
                        glam::DVec2::new(first.dot(along), first.dot(across)),
                        glam::DVec2::new(second.dot(along), second.dot(across)),
                    )
                }
            };
            let det = d1.x * d2.y - d2.x * d1.y;
            let size = 0.5 * det.abs();
            if size < 1e-10 {
                return Err(fail(name, format!("le triangle {k} n'a pas de surface")));
            }
            let bulk = size * f64::from(*layers);
            panels.push(Panel {
                corners: *face,
                inverse: [d2.y / det, -d1.y / det, -d2.x / det, d1.x / det].map(|x| x as f32),
                area: bulk as f32,
            });
            flat.push([glam::DVec2::ZERO, d1, d2]);
            for &i in face {
                area[i as usize] += (bulk / 3.0) as f32;
            }
        }
        // Arête → (triangle, sommet opposé).
        let mut sides: HashMap<(u32, u32), Vec<(usize, u32)>> = HashMap::new();
        for (f, face) in faces.iter().enumerate() {
            for k in 0..3 {
                let (u, v) = (face[k], face[(k + 1) % 3]);
                sides
                    .entry((u.min(v), u.max(v)))
                    .or_default()
                    .push((f, face[(k + 2) % 3]));
            }
        }
        let mut edges: Vec<_> = sides.into_iter().collect();
        edges.sort_unstable_by_key(|(e, _)| *e);
        let mut folds = Vec::new();
        let mut border = vec![false; faces.len()];
        let mut total = 0.0;
        for ((u, v), sides) in &edges {
            total += rest[*u as usize].distance(rest[*v as usize]);
            match sides[..] {
                [(f, _)] => border[f] = true,
                [(f, p), (g, q)] => {
                    // Deux épaisseurs cousues plient quatre fois plus mal, pour deux fois l'aire.
                    let layers = 0.5 * (cuts[f].1 + cuts[g].1);
                    let mut fold = fold(&panels, &flat, [*u, *v, p, q], [f, g]);
                    fold.scale *= layers.powi(3);
                    folds.push(fold);
                }
                _ => {
                    return Err(fail(
                        name,
                        format!(
                            "l'arête {u}–{v} appartient à {} triangles (2 au plus)",
                            sides.len()
                        ),
                    ));
                }
            }
        }
        let mut mesh = Self {
            count,
            panels: Vec::new(),
            batches: vec![0],
            folds,
            area,
            around: Links::default(),
            bends: Links::default(),
            stiffness: Vec::new(),
            rings: Links::default(),
            across: Vec::new(),
            border: Vec::new(),
            edge: total / edges.len().max(1) as f32,
        };
        mesh.sort_into_batches(&panels, &border);
        mesh.link();
        Ok(mesh)
    }

    /// Range les triangles en lots où deux triangles n'ont aucun sommet commun.
    fn sort_into_batches(&mut self, panels: &[Panel], border: &[bool]) {
        let mut used = vec![0u64; self.count];
        let mut batch_of = vec![0u32; panels.len()];
        let mut most = 0;
        for (k, panel) in panels.iter().enumerate() {
            let taken = panel.corners.iter().fold(0, |m, &i| m | used[i as usize]);
            let batch = (!taken).trailing_zeros().min(63);
            for &i in &panel.corners {
                used[i as usize] |= 1 << batch;
            }
            batch_of[k] = batch;
            most = most.max(batch + 1);
        }
        for batch in 0..most {
            for (k, panel) in panels.iter().enumerate() {
                if batch_of[k] == batch {
                    self.panels.push(*panel);
                    self.border.push(border[k]);
                }
            }
            self.batches.push(self.panels.len() as u32);
        }
    }

    fn link(&mut self) {
        let mut pairs = Vec::new();
        for (k, panel) in self.panels.iter().enumerate() {
            pairs.extend(panel.corners.map(|i| (i, k as u32)));
        }
        self.around = Links::new(self.count, &pairs);
        // La force de pliage est linéaire : les plis d'un sommet se résument à une ligne de
        // raideurs vers ses voisins.
        let mut rows = std::collections::BTreeMap::new();
        for fold in &self.folds {
            for (i, wi) in fold.corners.iter().zip(fold.weights) {
                for (j, wj) in fold.corners.iter().zip(fold.weights) {
                    if i != j {
                        *rows.entry((*i, *j)).or_insert(0.0) += wi * wj * fold.scale;
                    }
                }
            }
        }
        pairs.clear();
        pairs.extend(rows.keys());
        self.bends = Links::new(self.count, &pairs);
        self.stiffness = rows.into_values().collect();
        let corners: Vec<[u32; 3]> = self.panels.iter().map(|p| p.corners).collect();
        self.rings = rings(&corners, &self.around);
        self.across = across(&corners, &self.rings);
    }
}

/// Triangles qui touchent chaque triangle, lui compris.
pub(crate) fn rings(faces: &[[u32; 3]], around: &Links) -> Links {
    let mut start = vec![0u32];
    let mut items: Vec<u32> = Vec::new();
    for (k, face) in faces.iter().enumerate() {
        let from = items.len();
        items.push(k as u32);
        for &i in face {
            for &t in around.of(i as usize) {
                if !items[from..].contains(&t) {
                    items.push(t);
                }
            }
        }
        start.push(items.len() as u32);
    }
    Links { start, items }
}

/// Pour chaque triangle, son voisin par-delà l'arête en face de chaque coin, ou lui-même au bord.
pub(crate) fn across(faces: &[[u32; 3]], rings: &Links) -> Vec<[u32; 3]> {
    let beyond = |f: u32, k: usize| {
        let ids = faces[f as usize];
        let (a, b) = (ids[(k + 1) % 3], ids[(k + 2) % 3]);
        (rings.of(f as usize).iter().copied())
            .find(|g| *g != f && [a, b].iter().all(|i| faces[*g as usize].contains(i)))
            .unwrap_or(f)
    };
    (0..faces.len() as u32)
        .map(|f| [0, 1, 2].map(|k| beyond(f, k)))
        .collect()
}

fn fold(panels: &[Panel], flat: &[[glam::DVec2; 3]], corners: [u32; 4], sides: [usize; 2]) -> Fold {
    // Cotangentes des angles à la base de l'arête commune, dans les deux triangles à plat.
    let [u, v, ..] = corners;
    let at = |f: usize, i: u32| {
        let rank = panels[f].corners.iter().position(|c| *c == i).unwrap_or(0);
        flat[f][rank]
    };
    let cot = |f: usize, i: u32, j: u32, k: u32| {
        let (a, b) = (at(f, j) - at(f, i), at(f, k) - at(f, i));
        a.dot(b) / a.perp_dot(b).abs().max(1e-12)
    };
    let [f, g] = sides;
    let [_, _, p, q] = corners;
    let (c1, c3) = (cot(f, u, v, p), cot(f, v, u, p));
    let (c2, c4) = (cot(g, u, v, q), cot(g, v, u, q));
    Fold {
        corners,
        weights: [c3 + c4, c1 + c2, -c1 - c3, -c2 - c4].map(|x| x as f32),
        scale: 3.0 / (panels[f].area + panels[g].area),
    }
}

impl Shape {
    /// Tissu de triangles `faces`, partagés en quatre `splits` fois pour le maillage fin.
    /// `cut` : coupe de chaque triangle et nombre d'épaisseurs (2 pour un ourlet). `held` : part cousue de chaque sommet fin.
    ///
    /// # Errors
    /// Voir [`Mesh::new`].
    pub fn new(
        name: &str,
        fabric: Fabric,
        rest: &[Vec3],
        faces: &[[u32; 3]],
        cut: impl Fn(usize) -> (Cut, f32),
        splits: usize,
        held: impl Fn(Vec3) -> f32,
    ) -> Result<Self, ClothError> {
        let mut rest = rest.to_vec();
        let mut faces = faces.to_vec();
        let mut cuts: Vec<(Cut, f32)> = (0..faces.len()).map(cut).collect();
        if let Some(face) = faces
            .iter()
            .find(|f| f.iter().any(|i| *i as usize >= rest.len()))
        {
            return Err(fail(
                name,
                format!("le triangle {face:?} sort des {} sommets", rest.len()),
            ));
        }
        let mut levels = vec![Mesh::new(name, &rest, &faces, &cuts)?];
        let mut middles = Vec::new();
        for _ in 0..splits {
            let (finer, added) = split(&faces, rest.len());
            for [a, b] in &added {
                rest.push((rest[*a as usize] + rest[*b as usize]) * 0.5);
            }
            cuts = cuts
                .iter()
                .flat_map(|(c, layers)| split_cut(*c).map(|c| (c, *layers)))
                .collect();
            faces = finer;
            middles.push(added);
            levels.push(Mesh::new(name, &rest, &faces, &cuts)?);
        }
        let held: Vec<f32> = rest.iter().map(|p| held(*p).clamp(0.0, 1.0)).collect();
        let leashes = leashes(&rest, &faces, &held, levels[0].count);
        Ok(Self {
            leashes,
            name: name.to_owned(),
            fabric,
            rest,
            levels,
            middles,
            held,
        })
    }

    /// Maillage le plus fin.
    #[must_use]
    pub fn finest(&self) -> &Mesh {
        &self.levels[self.levels.len() - 1]
    }

    /// Masse totale (kg).
    #[must_use]
    pub fn mass(&self) -> f32 {
        self.finest().area.iter().sum::<f32>() * self.fabric.density
    }

    /// Place les sommets ajoutés au-dessus de `level` au milieu de leurs voisins.
    pub fn refine(&self, x: &mut Vec<Vec3>, level: usize) {
        x.truncate(self.levels[level].count);
        for added in &self.middles[level..] {
            for [a, b] in added {
                x.push((x[*a as usize] + x[*b as usize]) * 0.5);
            }
        }
    }
}

/// Attache la plus proche de chaque sommet, puis la plus haute et la plus basse du tissu.
fn leashes(
    rest: &[Vec3],
    faces: &[[u32; 3]],
    held: &[f32],
    coarse: usize,
) -> Vec<[(u32, f32); LEASHES]> {
    let mut out = vec![[(0, 0.0); LEASHES]; rest.len()];
    // Des attaches du maillage le plus grossier : elles existent à toutes les finesses.
    let sewn: Vec<u32> = (0..coarse as u32)
        .filter(|i| held[*i as usize] >= 1.0)
        .collect();
    if sewn.is_empty() {
        return out;
    }
    let mut pairs = Vec::with_capacity(faces.len() * 6);
    for f in faces {
        for k in 0..3 {
            pairs.extend([(f[k], f[(k + 1) % 3]), (f[(k + 1) % 3], f[k])]);
        }
    }
    let near = Links::new(rest.len(), &pairs);
    // Chemin le plus court le long des arêtes, depuis `from`.
    let paths = |from: &[u32]| {
        let mut best = vec![(f32::MAX, 0u32); rest.len()];
        let mut open = std::collections::BinaryHeap::new();
        for &i in from {
            best[i as usize] = (0.0, i);
            open.push((std::cmp::Reverse(0u32), i));
        }
        while let Some((std::cmp::Reverse(key), i)) = open.pop() {
            let (done, source) = best[i as usize];
            if key > (done * 1e5) as u32 {
                continue;
            }
            for &j in near.of(i as usize) {
                let away = done + rest[i as usize].distance(rest[j as usize]);
                if away + 1e-5 < best[j as usize].0 {
                    best[j as usize] = (away, source);
                    open.push((std::cmp::Reverse((away * 1e5) as u32), j));
                }
            }
        }
        best
    };
    let by_height = |a: &&u32, b: &&u32| {
        rest[**a as usize]
            .y
            .total_cmp(&rest[**b as usize].y)
            .then(a.cmp(b))
    };
    let top = sewn.iter().max_by(by_height).copied();
    let low = sewn.iter().min_by(by_height).copied();
    let nearest = paths(&sewn);
    let ends = [top, low].map(|end| end.map(|i| paths(&[i])));
    for (i, slot) in out.iter_mut().enumerate() {
        let found = [Some(&nearest), ends[0].as_ref(), ends[1].as_ref()];
        for (slot, best) in slot.iter_mut().zip(found) {
            if let Some((away, source)) = best.map(|b| b[i])
                && away < f32::MAX
                && away > 0.0
            {
                // Le long d'arêtes en damier, un chemin est au plus 8 % trop long.
                let straight = rest[i].distance(rest[source as usize]);
                *slot = (source, straight.max(away * 0.92));
            }
        }
    }
    out
}

/// Rectangle de `cells` mailles, coin haut gauche à l'origine, vers +X et −Y. La chaîne suit X.
#[must_use]
pub fn sheet(size: [f32; 2], cells: [u32; 2]) -> (Vec<Vec3>, Vec<[u32; 3]>) {
    let mut points = Vec::new();
    for j in 0..=cells[1] {
        for i in 0..=cells[0] {
            points.push(Vec3::new(
                size[0] * i as f32 / cells[0] as f32,
                -size[1] * j as f32 / cells[1] as f32,
                0.0,
            ));
        }
    }
    let row = cells[0] + 1;
    let mut faces = Vec::new();
    for j in 0..cells[1] {
        for i in 0..cells[0] {
            let a = j * row + i;
            // Diagonales alternées : le biais n'a pas de sens préféré.
            if (i + j) % 2 == 0 {
                faces.extend([[a, a + row, a + 1], [a + 1, a + row, a + row + 1]]);
            } else {
                faces.extend([[a, a + row, a + row + 1], [a, a + row + 1, a + 1]]);
            }
        }
    }
    (points, faces)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batches_share_no_vertex_and_the_finer_mesh_keeps_the_area() {
        let (points, faces) = sheet([1.5, 1.0], [12, 8]);
        let shape = Shape::new(
            "drap",
            Fabric::default(),
            &points,
            &faces,
            |_| (Cut::Along(Vec3::X), 1.0),
            1,
            |p| if p.x < 1e-4 { 1.0 } else { 0.0 },
        )
        .unwrap();
        assert_eq!(shape.levels[0].count, 13 * 9);
        assert_eq!(shape.levels[1].count, 25 * 17);
        for mesh in &shape.levels {
            assert!((mesh.area.iter().sum::<f32>() - 1.5).abs() < 1e-4);
            assert!(mesh.batches.len() < 16, "{} lots", mesh.batches.len());
            for pair in mesh.batches.windows(2) {
                let mut seen = std::collections::HashSet::new();
                for panel in &mesh.panels[pair[0] as usize..pair[1] as usize] {
                    assert!(panel.corners.iter().all(|c| seen.insert(*c)));
                }
            }
            // Un tissu plat ne plie pas.
            for f in &mesh.folds {
                let bend: Vec3 = (0..4)
                    .map(|k| shape.rest[f.corners[k] as usize] * f.weights[k])
                    .sum();
                assert!(bend.length() < 1e-4, "{bend}");
            }
        }
    }
}
