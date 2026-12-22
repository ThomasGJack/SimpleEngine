//! Phase 91 — Tamis : seuls les objets utiles à une vue sont dessinés.
//!
//! Chaque image, les instances de [`super::Frame3d`] sont rangées dans une grille au sol
//! (cases de 8 m ou plus) ; chaque vue (caméra, cascade d'ombre, face de lumière ou de
//! sonde) teste d'abord les cases contre sa pyramide de vue, puis les objets des cases
//! coupées par un bord. Les objets trop petits pour couvrir un pixel (ou un texel
//! d'ombre) sont aussi écartés.

use glam::{Mat4, Vec3, Vec4, Vec4Swizzles};

/// Position d'un volume par rapport à une pyramide de vue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// Entièrement dehors.
    Outside,
    /// Entièrement dedans.
    Inside,
    /// À cheval sur un bord.
    Partial,
}

/// Pyramide de vue : plans tournés vers l'intérieur, extraits d'une matrice vue-projection
/// (profondeur 0..1, convention wgpu).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frustum {
    planes: [Vec4; 6],
    count: usize,
}

impl Frustum {
    /// Plans de `view_proj` (méthode de Gribb et Hartmann). Un plan dégénéré (plan
    /// lointain d'une projection infinie) est ignoré.
    #[must_use]
    pub fn from_view_proj(view_proj: Mat4) -> Self {
        let (r0, r1, r2, r3) = (
            view_proj.row(0),
            view_proj.row(1),
            view_proj.row(2),
            view_proj.row(3),
        );
        let mut planes = [Vec4::ZERO; 6];
        let mut count = 0;
        for p in [r3 + r0, r3 - r0, r3 + r1, r3 - r1, r2, r3 - r2] {
            let len = p.xyz().length();
            if len > 1e-6 && p.is_finite() {
                planes[count] = p / len;
                count += 1;
            }
        }
        Self { planes, count }
    }

    /// Sphère (centre, rayon) contre la pyramide.
    #[must_use]
    pub fn sphere(&self, center: Vec3, radius: f32) -> Side {
        let mut side = Side::Inside;
        for p in &self.planes[..self.count] {
            let d = p.xyz().dot(center) + p.w;
            if d < -radius {
                return Side::Outside;
            }
            if d < radius {
                side = Side::Partial;
            }
        }
        side
    }

    /// Boîte alignée (centre, demi-taille) contre la pyramide.
    #[must_use]
    pub fn aabb(&self, center: Vec3, half: Vec3) -> Side {
        let mut side = Side::Inside;
        for p in &self.planes[..self.count] {
            let n = p.xyz();
            let d = n.dot(center) + p.w;
            let r = n.abs().dot(half);
            if d < -r {
                return Side::Outside;
            }
            if d < r {
                side = Side::Partial;
            }
        }
        side
    }
}

/// Sphère englobante d'une instance, dans le monde.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sphere {
    /// Centre.
    pub center: Vec3,
    /// Rayon ; négatif = bornes inconnues (jamais écarté).
    pub radius: f32,
}

impl Default for Sphere {
    fn default() -> Self {
        Self::unknown()
    }
}

impl Sphere {
    /// Sphère de la boîte locale `(lo, hi)` placée par `transform`, agrandie de `inflate`
    /// (os et blend shapes qui sortent de la boîte de repos).
    #[must_use]
    pub fn of_box(transform: &Mat4, (lo, hi): (Vec3, Vec3), inflate: f32) -> Self {
        let center = transform.transform_point3((lo + hi) * 0.5);
        let scale = transform
            .x_axis
            .xyz()
            .length()
            .max(transform.y_axis.xyz().length())
            .max(transform.z_axis.xyz().length());
        let radius = ((hi - lo) * 0.5).length() * scale * inflate;
        if center.is_finite() && radius.is_finite() {
            Self { center, radius }
        } else {
            Self {
                center: Vec3::ZERO,
                radius: -1.0,
            }
        }
    }

    /// Bornes inconnues : toujours dessinée.
    #[must_use]
    pub fn unknown() -> Self {
        Self {
            center: Vec3::ZERO,
            radius: -1.0,
        }
    }

    fn known(&self) -> bool {
        self.radius >= 0.0
    }
}

/// Seuil de taille d'une vue : un objet dont le diamètre projeté fait moins de
/// `min_pixels` pixels est écarté.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SizeTest {
    /// Aucun seuil.
    None,
    /// Projection perspective : `focal` = demi-hauteur en pixels / tan(demi-angle).
    Perspective {
        /// Œil de la vue.
        eye: Vec3,
        /// Pixels par unité à 1 m de distance.
        focal: f32,
        /// Diamètre minimal en pixels.
        min_pixels: f32,
    },
    /// Projection orthographique (cascade d'ombre) : diamètre minimal en mètres.
    Ortho {
        /// Diamètre minimal, en mètres.
        min_size: f32,
    },
}

impl SizeTest {
    /// `true` si la sphère est assez grande pour être dessinée.
    #[must_use]
    pub fn keeps(&self, s: &Sphere) -> bool {
        match *self {
            Self::None => true,
            Self::Perspective {
                eye,
                focal,
                min_pixels,
            } => {
                let d = s.center.distance(eye);
                d <= s.radius || 2.0 * s.radius * focal >= min_pixels * d
            }
            Self::Ortho { min_size } => 2.0 * s.radius >= min_size,
        }
    }
}

/// Compteurs d'une vue.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ViewCounts {
    /// Objets gardés.
    pub kept: u32,
    /// Écartés hors de la pyramide.
    pub outside: u32,
    /// Écartés car trop petits.
    pub small: u32,
}

/// Grille au sol des instances d'une image.
#[derive(Debug, Default)]
pub struct CullGrid {
    origin: [f32; 2],
    cell: f32,
    dims: [usize; 2],
    /// Début de chaque case dans `items` (+ une entrée finale).
    starts: Vec<u32>,
    items: Vec<u32>,
    /// Boîte de chaque case (centre, demi-taille) ; demi-taille négative = case vide.
    boxes: Vec<(Vec3, Vec3)>,
    /// Objets trop grands pour une case, ou sans bornes : testés un par un.
    loose: Vec<u32>,
    total: usize,
}

/// Côté maximal de la grille, en cases.
const MAX_DIM: usize = 64;
/// Travail (instances × vues) au-delà duquel les vues se répartissent sur plusieurs fils.
const PARALLEL_MIN: usize = 16_384;
/// Résultat d'une vue avec son indice.
type Indexed = (usize, (Vec<u32>, ViewCounts));
/// Côté minimal d'une case, en mètres.
const MIN_CELL: f32 = 8.0;

/// Trie des indices tous différents, inférieurs à `total`. Quand ils sont nombreux, un bit par
/// objet puis un parcours : bien plus rapide qu'un tri par comparaisons, même résultat.
fn sort_indices(list: &mut Vec<u32>, total: usize) {
    if list.len() < 1024 || list.len() < total / 32 {
        list.sort_unstable();
        return;
    }
    let mut bits = vec![0u64; total.div_ceil(64)];
    for &i in list.iter() {
        bits[i as usize / 64] |= 1 << (i % 64);
    }
    list.clear();
    for (word, &b) in bits.iter().enumerate() {
        let mut rest = b;
        while rest != 0 {
            list.push(word as u32 * 64 + rest.trailing_zeros());
            rest &= rest - 1;
        }
    }
}

impl CullGrid {
    /// Range `spheres` (indices = positions dans la liste d'instances).
    pub fn build(&mut self, spheres: &[Sphere]) {
        self.total = spheres.len();
        self.loose.clear();
        self.items.clear();
        let mut lo = Vec3::splat(f32::MAX);
        let mut hi = Vec3::splat(f32::MIN);
        for s in spheres.iter().filter(|s| s.known()) {
            lo = lo.min(s.center);
            hi = hi.max(s.center);
        }
        if lo.x > hi.x {
            self.dims = [0, 0];
            self.starts.clear();
            self.boxes.clear();
            self.loose.extend(0..spheres.len() as u32);
            return;
        }
        let extent = (hi.x - lo.x).max(hi.z - lo.z);
        self.cell = (extent / MAX_DIM as f32).max(MIN_CELL);
        self.origin = [lo.x, lo.z];
        let dim = |a: f32| (((a / self.cell).floor() as usize) + 1).min(MAX_DIM);
        self.dims = [dim(hi.x - lo.x), dim(hi.z - lo.z)];
        let cells = self.dims[0] * self.dims[1];
        let cell_of = |s: &Sphere| -> Option<usize> {
            if !s.known() || s.radius > self.cell {
                return None;
            }
            let x = (((s.center.x - self.origin[0]) / self.cell) as usize).min(self.dims[0] - 1);
            let z = (((s.center.z - self.origin[1]) / self.cell) as usize).min(self.dims[1] - 1);
            Some(z * self.dims[0] + x)
        };
        // Tri par comptage : nombre par case, débuts, puis remplissage.
        self.starts.clear();
        self.starts.resize(cells + 1, 0);
        for s in spheres {
            if let Some(c) = cell_of(s) {
                self.starts[c + 1] += 1;
            }
        }
        for c in 0..cells {
            self.starts[c + 1] += self.starts[c];
        }
        self.items.resize(self.starts[cells] as usize, 0);
        let mut fill: Vec<u32> = self.starts[..cells].to_vec();
        self.boxes.clear();
        self.boxes
            .resize(cells, (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)));
        for (i, s) in spheres.iter().enumerate() {
            match cell_of(s) {
                Some(c) => {
                    self.items[fill[c] as usize] = i as u32;
                    fill[c] += 1;
                    let (a, b) = &mut self.boxes[c];
                    *a = a.min(s.center - Vec3::splat(s.radius));
                    *b = b.max(s.center + Vec3::splat(s.radius));
                }
                None => self.loose.push(i as u32),
            }
        }
        for b in &mut self.boxes {
            *b = if b.0.x > b.1.x {
                (Vec3::ZERO, Vec3::splat(-1.0))
            } else {
                ((b.0 + b.1) * 0.5, (b.1 - b.0) * 0.5)
            };
        }
    }

    /// Instances visibles depuis `frustum` (avec le seuil `size`), triées, dans `out`.
    /// `cull` à `false` : tout est gardé (comparaison, réglage désactivé).
    pub fn query(
        &self,
        spheres: &[Sphere],
        frustum: &Frustum,
        size: SizeTest,
        cull: bool,
        out: &mut Vec<u32>,
    ) -> ViewCounts {
        out.clear();
        if !cull {
            out.extend(0..self.total as u32);
            return ViewCounts {
                kept: self.total as u32,
                ..ViewCounts::default()
            };
        }
        let mut counts = self.query_cells(spheres, frustum, size, 0..self.boxes.len(), true, out);
        sort_indices(out, self.total);
        counts.kept = out.len() as u32;
        counts
    }

    /// Plusieurs vues d'un coup : réparties entre les fils du système (une vue entière par
    /// fil, prise à tour de rôle) quand la scène est grosse. Même résultat qu'en séquentiel.
    pub fn query_many(
        &self,
        spheres: &[Sphere],
        views: &[(Frustum, SizeTest)],
        cull: bool,
    ) -> Vec<(Vec<u32>, ViewCounts)> {
        let threads = std::thread::available_parallelism()
            .map_or(1, std::num::NonZeroUsize::get)
            .min(8)
            .min(views.len());
        let one = |&(frustum, size): &(Frustum, SizeTest)| {
            let mut list = Vec::new();
            let counts = self.query(spheres, &frustum, size, cull, &mut list);
            (list, counts)
        };
        if threads <= 1 || self.total * views.len() < PARALLEL_MIN {
            return views.iter().map(one).collect();
        }
        let next = std::sync::atomic::AtomicUsize::new(0);
        let mut results: Vec<Option<(Vec<u32>, ViewCounts)>> = vec![None; views.len()];
        let parts: Vec<Vec<Indexed>> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..threads)
                .map(|_| {
                    scope.spawn(|| {
                        let mut done = Vec::new();
                        loop {
                            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            let Some(view) = views.get(i) else {
                                break;
                            };
                            done.push((i, one(view)));
                        }
                        done
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().unwrap_or_default())
                .collect()
        });
        for (i, r) in parts.into_iter().flatten() {
            results[i] = Some(r);
        }
        results
            .into_iter()
            .zip(views)
            .map(|(r, v)| r.unwrap_or_else(|| one(v)))
            .collect()
    }

    /// Cases `cells` (et objets libres si `loose`) contre la pyramide, ajoutés à `out`.
    fn query_cells(
        &self,
        spheres: &[Sphere],
        frustum: &Frustum,
        size: SizeTest,
        cells: std::ops::Range<usize>,
        loose: bool,
        out: &mut Vec<u32>,
    ) -> ViewCounts {
        let mut counts = ViewCounts::default();
        let mut skipped = 0u32;
        let mut test = |i: u32, check_frustum: bool, out: &mut Vec<u32>| {
            let s = &spheres[i as usize];
            if !s.known() {
                out.push(i);
                return;
            }
            if check_frustum && frustum.sphere(s.center, s.radius) == Side::Outside {
                counts.outside += 1;
                return;
            }
            if size.keeps(s) {
                out.push(i);
            } else {
                counts.small += 1;
            }
        };
        for c in cells {
            let (center, half) = self.boxes[c];
            if half.x < 0.0 {
                continue;
            }
            let range = self.starts[c] as usize..self.starts[c + 1] as usize;
            match frustum.aabb(center, half) {
                Side::Outside => skipped += range.len() as u32,
                Side::Inside => {
                    for &i in &self.items[range] {
                        test(i, false, out);
                    }
                }
                Side::Partial => {
                    for &i in &self.items[range] {
                        test(i, true, out);
                    }
                }
            }
        }
        if loose {
            for &i in &self.loose {
                test(i, true, out);
            }
        }
        counts.outside += skipped;
        counts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn camera() -> Mat4 {
        let view =
            glam::camera::rh::view::look_at_mat4(Vec3::new(0.0, 0.0, 10.0), Vec3::ZERO, Vec3::Y);
        let proj =
            glam::camera::rh::proj::directx::perspective(60f32.to_radians(), 1.0, 0.1, 100.0);
        proj * view
    }

    fn sphere(x: f32, y: f32, z: f32, r: f32) -> Sphere {
        Sphere {
            center: Vec3::new(x, y, z),
            radius: r,
        }
    }

    #[test]
    fn frustum_classifies_spheres_and_boxes() {
        let f = Frustum::from_view_proj(camera());
        assert_eq!(f.sphere(Vec3::ZERO, 1.0), Side::Inside);
        assert_eq!(f.sphere(Vec3::new(0.0, 0.0, 20.0), 1.0), Side::Outside);
        assert_eq!(f.sphere(Vec3::new(100.0, 0.0, 0.0), 1.0), Side::Outside);
        assert_eq!(f.sphere(Vec3::new(0.0, 0.0, -95.0), 10.0), Side::Partial);
        assert_eq!(f.aabb(Vec3::ZERO, Vec3::splat(1.0)), Side::Inside);
        assert_eq!(
            f.aabb(Vec3::new(0.0, 50.0, 0.0), Vec3::splat(1.0)),
            Side::Outside
        );
    }

    #[test]
    fn infinite_projection_keeps_far_objects() {
        let view =
            glam::camera::rh::view::look_at_mat4(Vec3::new(0.0, 0.0, 10.0), Vec3::ZERO, Vec3::Y);
        let proj = glam::camera::rh::proj::directx::perspective_infinite(1.0, 1.0, 0.1);
        let f = Frustum::from_view_proj(proj * view);
        assert_ne!(f.sphere(Vec3::new(0.0, 0.0, -10_000.0), 1.0), Side::Outside);
    }

    #[test]
    fn many_indices_are_sorted_like_the_standard_sort() {
        for (total, step) in [(5_000usize, 1usize), (5_000, 3), (130_001, 2), (64, 1)] {
            let mut list: Vec<u32> = (0..total)
                .step_by(step)
                .map(|i| (i * 7 % total) as u32)
                .collect();
            list.sort_unstable();
            list.dedup();
            let expected = list.clone();
            list.reverse();
            sort_indices(&mut list, total);
            assert_eq!(list, expected);
        }
    }

    #[test]
    fn grid_query_matches_brute_force() {
        let mut spheres = Vec::new();
        let mut seed = 7u32;
        let mut rnd = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1u32 << 24) as f32
        };
        for _ in 0..5000 {
            spheres.push(sphere(
                (rnd() - 0.5) * 600.0,
                rnd() * 20.0,
                (rnd() - 0.5) * 600.0,
                0.2 + rnd() * 3.0,
            ));
        }
        spheres.push(sphere(0.0, 0.0, 0.0, 500.0));
        spheres.push(Sphere::unknown());
        let mut grid = CullGrid::default();
        grid.build(&spheres);
        let f = Frustum::from_view_proj(camera());
        let mut out = Vec::new();
        let counts = grid.query(&spheres, &f, SizeTest::None, true, &mut out);
        let brute: Vec<u32> = spheres
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.known() || f.sphere(s.center, s.radius) != Side::Outside)
            .map(|(i, _)| i as u32)
            .collect();
        assert_eq!(out, brute);
        assert_eq!(counts.kept + counts.outside, spheres.len() as u32);
        assert!(counts.outside > 4000, "{counts:?}");
        let all = grid.query(&spheres, &f, SizeTest::None, false, &mut out);
        assert_eq!(all.kept as usize, spheres.len());
    }

    #[test]
    fn parallel_query_matches_brute_force() {
        let mut spheres = Vec::new();
        let mut seed = 11u32;
        let mut rnd = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1u32 << 24) as f32
        };
        for _ in 0..60_000 {
            spheres.push(sphere(
                (rnd() - 0.5) * 800.0,
                rnd() * 20.0,
                (rnd() - 0.5) * 800.0,
                0.1 + rnd() * 2.0,
            ));
        }
        let mut grid = CullGrid::default();
        grid.build(&spheres);
        let f = Frustum::from_view_proj(camera());
        let views = vec![(f, SizeTest::None); 5];
        let many = grid.query_many(&spheres, &views, true);
        let brute: Vec<u32> = spheres
            .iter()
            .enumerate()
            .filter(|(_, s)| f.sphere(s.center, s.radius) != Side::Outside)
            .map(|(i, _)| i as u32)
            .collect();
        assert_eq!(many.len(), 5);
        for (out, counts) in &many {
            assert_eq!(out, &brute);
            assert_eq!(counts.kept + counts.outside, spheres.len() as u32);
        }
    }

    #[test]
    fn small_objects_are_dropped() {
        let spheres = vec![sphere(0.0, 0.0, -50.0, 0.01), sphere(0.0, 0.0, -50.0, 2.0)];
        let mut grid = CullGrid::default();
        grid.build(&spheres);
        let f = Frustum::from_view_proj(camera());
        let size = SizeTest::Perspective {
            eye: Vec3::new(0.0, 0.0, 10.0),
            focal: 540.0 / (30f32.to_radians()).tan(),
            min_pixels: 2.0,
        };
        let mut out = Vec::new();
        let counts = grid.query(&spheres, &f, size, true, &mut out);
        assert_eq!(out, vec![1]);
        assert_eq!(counts.small, 1);
        assert!(SizeTest::Ortho { min_size: 0.5 }.keeps(&spheres[1]));
        assert!(!SizeTest::Ortho { min_size: 0.5 }.keeps(&spheres[0]));
    }

    #[test]
    fn sphere_of_scaled_box() {
        let t = Mat4::from_scale_rotation_translation(
            Vec3::new(2.0, 1.0, 1.0),
            glam::Quat::IDENTITY,
            Vec3::new(5.0, 0.0, 0.0),
        );
        let s = Sphere::of_box(&t, (Vec3::splat(-1.0), Vec3::splat(1.0)), 1.0);
        assert!((s.center - Vec3::new(5.0, 0.0, 0.0)).length() < 1e-5);
        assert!((s.radius - 3f32.sqrt() * 2.0).abs() < 1e-4);
    }
}
