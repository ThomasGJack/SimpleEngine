//! Où un objet peut se prendre : on le pince par la pensée en beaucoup d'endroits, et on note à
//! chaque fois l'épaisseur, la forme de la section et la place libre derrière.

use glam::Vec3;

use crate::mesh::Mesh;

/// Points d'essai sur la surface.
const SAMPLES: usize = 260;
/// Plus grande largeur qu'une main entoure ou pince (m).
pub const MAX_WIDTH: f32 = 0.125;
/// Longueur utile au plus, de chaque côté d'un endroit (m).
const REACH: f32 = 0.16;

/// Un endroit où pincer ou entourer l'objet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Site {
    /// Milieu de la matière pincée.
    pub at: Vec3,
    /// Direction du pincement (unitaire).
    pub across: Vec3,
    /// Direction la plus longue de l'objet à cet endroit, à angle droit de `across`.
    pub along: Vec3,
    /// Épaisseur pincée (m).
    pub width: f32,
    /// Taille dans la troisième direction (m).
    pub depth: f32,
    /// Matière de la même section de chaque côté, le long de `along` puis à l'opposé (m).
    pub reach: [f32; 2],
    /// Place libre derrière la matière, à l'opposé du point touché : passage d'une anse (m).
    pub gap: f32,
    /// Bord le plus proche dans le plan de l'objet : direction, et distance (m).
    pub rim: (Vec3, f32),
}

impl Site {
    /// Longueur saisissable.
    #[must_use]
    pub fn length(&self) -> f32 {
        self.reach[0] + self.reach[1]
    }

    /// Taille moyenne de la section.
    #[must_use]
    pub fn girth(&self) -> f32 {
        (self.width + self.depth) * 0.5
    }

    /// Une barre : nettement plus longue que sa section.
    #[must_use]
    pub fn bar(&self) -> bool {
        self.length() > 1.7 * self.width.max(self.depth) && self.depth < 1.9 * self.width
    }
}

/// Mesures d'ensemble d'un objet.
#[derive(Debug, Clone)]
pub struct Survey {
    /// Centre de la matière de surface.
    pub center: Vec3,
    /// Tailles, de la plus grande à la plus petite, et leurs directions.
    pub sizes: [f32; 3],
    /// Directions de ces tailles.
    pub axes: [Vec3; 3],
    /// Endroits où le prendre.
    pub sites: Vec<Site>,
    /// Trous où passe un doigt : centre, axe, rayon.
    pub holes: Vec<(Vec3, Vec3, f32)>,
}

/// Directions régulières dans le plan à angle droit de `n`.
fn around(n: Vec3, count: usize) -> impl Iterator<Item = Vec3> {
    let (u, v) = frame_of(n);
    (0..count).map(move |i| {
        let a = std::f32::consts::PI * i as f32 / count as f32;
        u * a.cos() + v * a.sin()
    })
}

/// Deux directions à angle droit de `n`, alignées sur les axes de l'objet quand c'est possible.
fn frame_of(n: Vec3) -> (Vec3, Vec3) {
    let axis = [Vec3::Y, Vec3::X, Vec3::Z]
        .into_iter()
        .find(|a| a.dot(n).abs() < 0.7)
        .unwrap_or(Vec3::Y);
    let u = (axis - n * axis.dot(n)).normalize_or(Vec3::X);
    (u, n.cross(u))
}

/// Étudie un objet.
#[must_use]
pub fn survey(mesh: &Mesh) -> Survey {
    let (low, high) = mesh.bounds();
    let diagonal = (high - low).length();
    let points = scatter(mesh, SAMPLES);
    let count = points.len().max(1) as f32;
    let center = points.iter().map(|p| p.0).sum::<Vec3>() / count;
    let (axes, sizes) = principal(&points, center, high - low);

    let mut sites: Vec<Site> = Vec::new();
    let mut holes = Vec::new();
    for (p, triangle) in points {
        let normal = mesh.normal(triangle);
        let mut sheet = true;
        for n in [normal, -normal] {
            // De ce côté, dehors : le rayon qui s'éloigne ne retraverse pas tout de suite.
            let thin = mesh.ray(p, -n, 2e-4, MAX_WIDTH).filter(|h| {
                // La face d'en face regarde ailleurs, sinon c'est le vide d'un creux.
                mesh.normal(h.triangle).dot(n).abs() > 0.5 && mesh.inside(p.midpoint(h.at))
            });
            let whole = mesh
                .ray(p - n * (diagonal + 0.01), n, 0.0, diagonal + 0.0098)
                .map(|h| h.at)
                .filter(|q| q.distance(p) < MAX_WIDTH && q.distance(p) > 2e-4);
            sheet &= thin.is_none() && whole.is_none();
            if let Some(q) = thin.map(|h| h.at) {
                push(&mut sites, inner_site(mesh, p, q, n));
                hole(mesh, q, n, &mut holes);
            }
            if let Some(q) = whole
                && thin.is_none_or(|h| h.at.distance(q) > 3e-3)
            {
                push(&mut sites, outer_site(mesh, p, q, n, diagonal));
            }
        }
        if sheet {
            // Feuille sans épaisseur.
            push(&mut sites, outer_site(mesh, p, p, normal, diagonal));
        }
    }
    Survey {
        center,
        sizes,
        axes,
        sites,
        holes,
    }
}

/// Points répartis sur la surface selon l'aire, toujours les mêmes.
fn scatter(mesh: &Mesh, count: usize) -> Vec<(Vec3, usize)> {
    let area = |t: &[Vec3; 3]| (t[1] - t[0]).cross(t[2] - t[0]).length();
    let total: f32 = mesh.triangles().iter().map(area).sum();
    let mut out = Vec::with_capacity(count);
    let (mut sum, mut next) = (0.0, 0usize);
    let frac = |x: f32| x - x.floor();
    for (i, t) in mesh.triangles().iter().enumerate() {
        sum += area(t);
        while next < count && (next as f32 + 0.5) / count as f32 * total <= sum {
            // Suite de rapport d'or : aucun paquet ni trou.
            let (a, b) = (
                frac(next as f32 * 0.754_877_7),
                frac(next as f32 * 0.569_840_3),
            );
            let (a, b) = if a + b > 1.0 {
                (1.0 - a, 1.0 - b)
            } else {
                (a, b)
            };
            out.push((t[0] + (t[1] - t[0]) * a + (t[2] - t[0]) * b, i));
            next += 1;
        }
    }
    out
}

/// Axes principaux, par itérations sur la matrice d'inertie des points. Un objet presque droit
/// garde les axes de son modèle.
fn principal(points: &[(Vec3, usize)], center: Vec3, size: Vec3) -> ([Vec3; 3], [f32; 3]) {
    let spread = |axis: Vec3| {
        let (low, high) = points.iter().fold((f32::MAX, f32::MIN), |(l, h), p| {
            let d = (p.0 - center).dot(axis);
            (l.min(d), h.max(d))
        });
        (high - low).max(0.0)
    };
    let mut axes = [Vec3::X, Vec3::Y, Vec3::Z];
    let mut long = Vec3::new(0.61, 0.57, 0.55) * size;
    for _ in 0..24 {
        long = points
            .iter()
            .map(|p| (p.0 - center) * (p.0 - center).dot(long))
            .sum::<Vec3>()
            .normalize_or(Vec3::Y);
    }
    if spread(long) > 1.15 * axes.map(spread).into_iter().fold(0.0, f32::max) {
        let (u, v) = frame_of(long);
        axes = [long, u, v];
    }
    let mut order = axes.map(|a| (a, spread(a)));
    order.sort_by(|a, b| b.1.total_cmp(&a.1));
    (order.map(|o| o.0), order.map(|o| o.1))
}

/// Endroit plein : la section se mesure de l'intérieur, et l'on suit la barre.
fn inner_site(mesh: &Mesh, p: Vec3, q: Vec3, n: Vec3) -> Site {
    let at = p.midpoint(q);
    let width = p.distance(q);
    let across = (q - p).normalize_or(-n);
    let extent = |d: Vec3| {
        let out = |d: Vec3| mesh.ray(at, d, 0.0, REACH).map_or(REACH, |h| h.distance);
        (out(d), out(-d))
    };
    let mut best = (0.0, Vec3::ZERO, (0.0, 0.0));
    let mut rim = (Vec3::ZERO, f32::INFINITY);
    for d in around(across, 8) {
        let (a, b) = extent(d);
        for (d, r) in [(d, a), (-d, b)] {
            if r < rim.1 - 1e-4 {
                rim = (d, r);
            }
        }
        let long = a.min(REACH) + b.min(REACH);
        if long > best.0 + 1e-4 {
            best = (long, d, (a, b));
        }
    }
    let along = best.1;
    let side = across.cross(along);
    let (a, b) = extent(side);
    let depth = a + b;
    // Une anse courbe : on la suit pas à pas.
    let girth = width.max(depth);
    let reach = if girth < 0.05 && best.0 < 0.3 {
        [1.0, -1.0].map(|s| follow(mesh, at, along * s, across, girth))
    } else {
        [best.2.0, best.2.1]
    };
    let gap = mesh
        .ray(q, across, 5e-4, 0.12)
        .map_or(f32::INFINITY, |h| h.distance);
    Site {
        at,
        across,
        along,
        width,
        depth,
        reach: [reach[0].max(best.2.0), reach[1].max(best.2.1)],
        gap,
        rim,
    }
}

/// Longueur de matière de même section, en suivant ses courbes.
fn follow(mesh: &Mesh, from: Vec3, along: Vec3, across: Vec3, girth: f32) -> f32 {
    let step = (girth * 0.5).max(0.004);
    let (mut at, mut dir, mut across, mut done) = (from, along, across, 0.0);
    let width = |at: Vec3, d: Vec3| {
        let a = mesh.ray(at, d, 0.0, 0.06)?.distance;
        let b = mesh.ray(at, -d, 0.0, 0.06)?.distance;
        Some((a, b))
    };
    while done < REACH {
        let next = at + dir * step;
        if mesh.ray(at, dir, 0.0, step).is_some() {
            break;
        }
        let side = across.cross(dir);
        let (Some((a, b)), Some((c, d))) = (width(next, across), width(next, side)) else {
            break;
        };
        if (a + b).max(c + d) > 1.7 * girth {
            break;
        }
        let centered = next + across * ((a - b) * 0.5) + side * ((c - d) * 0.5);
        dir = (centered - at).normalize_or(dir);
        across = (across - dir * across.dot(dir)).normalize_or(across);
        done += centered.distance(at);
        at = centered;
    }
    done
}

/// Endroit creux ou entier : la section se mesure de l'extérieur, comme la voit la main.
fn outer_site(mesh: &Mesh, p: Vec3, q: Vec3, n: Vec3, far: f32) -> Site {
    let at = p.midpoint(q);
    let across = (q - p).try_normalize().unwrap_or(-n);
    let extent = |d: Vec3| {
        let from = |d: Vec3| {
            mesh.ray(at + d * far, -d, 0.0, far)
                .map_or(0.0, |h| far - h.distance)
        };
        (from(d), from(-d))
    };
    let mut best = (0.0, Vec3::ZERO, (0.0, 0.0));
    let mut rim = (Vec3::ZERO, f32::INFINITY);
    for d in around(across, 8) {
        let (a, b) = extent(d);
        for (d, r) in [(d, a), (-d, b)] {
            if r < rim.1 - 1e-4 {
                rim = (d, r);
            }
        }
        if a + b > best.0 + 1e-4 {
            best = (a + b, d, (a, b));
        }
    }
    let along = best.1;
    let (a, b) = extent(across.cross(along));
    // Une anse ne grossit pas la section : le plus petit côté compte deux fois.
    let depth = if a.max(b) > 1.4 * a.min(b) {
        2.0 * a.min(b)
    } else {
        a + b
    };
    Site {
        at,
        across,
        along,
        width: p.distance(q),
        depth,
        reach: [best.2.0.min(REACH), best.2.1.min(REACH)],
        gap: f32::INFINITY,
        rim,
    }
}

/// Garde un endroit s'il n'est pas presque le même qu'un autre.
fn push(sites: &mut Vec<Site>, site: Site) {
    let same = |s: &Site| {
        s.at.distance(site.at) < 0.009
            && s.across.dot(site.across).abs() > 0.92
            && s.along.dot(site.along).abs() > 0.8
            && (s.width - site.width).abs() < 0.15 * s.width + 5e-4
    };
    if !sites.iter().any(same) {
        sites.push(site);
    }
}

/// Trou derrière la matière touchée en `q` : un doigt y passe s'il fait 14 à 60 mm.
fn hole(mesh: &Mesh, q: Vec3, n: Vec3, holes: &mut Vec<(Vec3, Vec3, f32)>) {
    let dir = -n;
    let Some(across) = mesh.ray(q, dir, 5e-4, 0.07) else {
        return;
    };
    let middle = q + dir * (across.distance * 0.5);
    let mut open: Option<Vec3> = None;
    let mut radius = across.distance * 0.5;
    let mut closed = 0;
    for d in around(dir, 4) {
        let far = |d: Vec3| mesh.ray(middle, d, 0.0, 0.2).map_or(0.2, |h| h.distance);
        let (a, b) = (far(d), far(-d));
        if a >= 0.2 && b >= 0.2 {
            open = open.or(Some(d));
        } else if a < 0.07 && b < 0.07 {
            closed += 1;
            radius = radius.min(a.min(b));
        }
    }
    let Some(axis) = open.filter(|_| closed >= 1 && (0.007..0.03).contains(&radius)) else {
        return;
    };
    // Tout autour de l'axe, la matière referme l'anneau.
    let ring = around(axis, 6)
        .flat_map(|d| [d, -d])
        .all(|d| mesh.ray(middle, d, 0.0, 0.08).is_some());
    if ring && !holes.iter().any(|h| h.0.distance(middle) < 0.012) {
        holes.push((middle, axis, radius));
    }
}
