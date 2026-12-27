//! Forme d'une coque (phase 168) : un volume fermé tendu entre des sections, le même pour
//! l'image et pour la physique. La poussée d'Archimède est la somme des pressions de l'eau
//! sur ses faces mouillées, découpées à la surface : carène, stabilité et chavirement en
//! découlent, sans formule à part.

use glam::{Quat, Vec2, Vec3};
use serde::{Deserialize, Serialize};

/// Côtés d'une section.
const SIDES: usize = 20;
/// Compartiments d'un véhicule, toutes coques comprises.
pub const MAX_CELLS: usize = 6;

/// Une section de coque, en parts des demi-dimensions de la pièce.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(from = "[f32; 5]", into = "[f32; 5]")]
pub struct Section {
    /// Place dans la longueur : −1 à l'étrave, 1 à la poupe.
    pub along: f32,
    /// Demi-largeur.
    pub half: f32,
    /// Bas (−1 = bas de la pièce).
    pub low: f32,
    /// Haut (1 = haut de la pièce).
    pub high: f32,
    /// Rondeur : 1 = losange (fond en V), 2 = ellipse, 8 et plus = presque un rectangle.
    pub bulge: f32,
}

impl From<[f32; 5]> for Section {
    fn from([along, half, low, high, bulge]: [f32; 5]) -> Self {
        Self {
            along,
            half,
            low,
            high,
            bulge,
        }
    }
}

impl From<Section> for [f32; 5] {
    fn from(s: Section) -> Self {
        [s.along, s.half, s.low, s.high, s.bulge]
    }
}

impl Section {
    fn blend(self, to: Self, k: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * k;
        Self {
            along: mix(self.along, to.along),
            half: mix(self.half, to.half),
            low: mix(self.low, to.low),
            high: mix(self.high, to.high),
            bulge: mix(self.bulge, to.bulge),
        }
    }

    /// Contour, dans le plan de la section (m).
    fn ring(self, half: Vec3) -> impl Iterator<Item = Vec2> {
        let power = 2.0 / self.bulge.clamp(1.0, 60.0);
        let (middle, tall) = ((self.low + self.high) * 0.5, (self.high - self.low) * 0.5);
        (0..SIDES).map(move |i| {
            let a = (i as f32 + 0.5) / SIDES as f32 * std::f32::consts::TAU;
            let bend = |v: f32| v.abs().powf(power) * v.signum();
            Vec2::new(
                bend(a.cos()) * self.half * half.x,
                (middle + bend(a.sin()) * tall) * half.y,
            )
        })
    }
}

/// Coque d'un sous-marin : un cylindre au nez rond et à la queue effilée.
const TUBE: [Section; 8] = [
    tube(-1.0, 0.2),
    tube(-0.95, 0.52),
    tube(-0.8, 0.82),
    tube(-0.6, 0.98),
    tube(-0.4, 1.0),
    tube(0.4, 1.0),
    tube(0.7, 0.8),
    tube(1.0, 0.2),
];

/// Coque d'un bateau : étrave relevée, fond en V adouci, tableau arrière droit.
const BOAT: [Section; 6] = [
    section(-1.0, 0.06, 0.55, 1.15, 5.0),
    section(-0.8, 0.45, -0.1, 1.1, 5.0),
    section(-0.5, 0.82, -0.75, 1.04, 6.0),
    section(-0.1, 1.0, -1.0, 1.0, 7.5),
    section(0.5, 0.98, -1.0, 1.0, 7.5),
    section(1.0, 0.95, -1.0, 1.0, 7.5),
];

const fn section(along: f32, half: f32, low: f32, high: f32, bulge: f32) -> Section {
    Section {
        along,
        half,
        low,
        high,
        bulge,
    }
}

const fn tube(along: f32, r: f32) -> Section {
    section(along, r, -r, r, 2.0)
}

/// Un compartiment entre deux cloisons.
#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    /// Volume (m³).
    pub volume: f32,
    /// Milieu et longueur, le long de la coque (m).
    pub middle: f32,
    /// Longueur (m).
    pub length: f32,
    /// Contour au milieu (m).
    ring: Vec<Vec2>,
}

/// Eau dans un compartiment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bilge {
    /// Centre de l'eau (m, repère de la coque).
    pub centre: Vec3,
    /// Surface libre : cote le long de la verticale (m).
    pub level: f32,
}

impl Cell {
    /// Où se tient l'eau qui remplit la part `filled` du compartiment. `up` : verticale vue
    /// de la coque. L'eau court du côté bas : c'est l'effet de carène liquide.
    #[must_use]
    pub fn bilge(&self, filled: f32, up: Vec3) -> Bilge {
        let flat = Vec2::new(up.x, up.y);
        let tilt = flat.length();
        let (whole, middle) = surface(&self.ring);
        if tilt < 0.05 || filled >= 0.999 {
            return Bilge {
                centre: middle.extend(self.middle),
                level: up.dot(middle.extend(self.middle)),
            };
        }
        let up2 = flat / tilt;
        let heights = self.ring.iter().map(|p| p.dot(up2));
        let mut low = heights.clone().fold(f32::MAX, f32::min);
        let mut high = heights.fold(f32::MIN, f32::max);
        let mut centre = middle;
        for _ in 0..14 {
            let level = (low + high) * 0.5;
            let (area, c) = surface(&below(&self.ring, up2, level));
            if area > 0.0 {
                centre = c;
            }
            if area < whole * filled {
                low = level;
            } else {
                high = level;
            }
        }
        // En long, le compartiment vaut une boîte : L² tan θ / 12 h, jusqu'à la cloison.
        let depth = (whole * filled / width(&self.ring).max(1e-3)).max(1e-3);
        let run = self.length * self.length * up.z / tilt / (12.0 * depth);
        let most = 0.5 * self.length * (1.0 - filled);
        Bilge {
            centre: centre.extend(self.middle - run.clamp(-most, most)),
            level: low * tilt + up.z * self.middle,
        }
    }
}

/// Aire et centre d'un polygone convexe.
fn surface(ring: &[Vec2]) -> (f32, Vec2) {
    let Some(first) = ring.first() else {
        return (0.0, Vec2::ZERO);
    };
    let (mut area, mut centre) = (0.0, Vec2::ZERO);
    for pair in ring.windows(2).skip(1) {
        let a = 0.5 * (pair[0] - *first).perp_dot(pair[1] - *first);
        area += a;
        centre += (*first + pair[0] + pair[1]) * (a / 3.0);
    }
    if area > 1e-9 {
        (area, centre / area)
    } else {
        (0.0, *first)
    }
}

fn width(ring: &[Vec2]) -> f32 {
    let (low, high) = ring
        .iter()
        .fold((f32::MAX, f32::MIN), |(l, h), p| (l.min(p.x), h.max(p.x)));
    high - low
}

/// Partie d'un polygone convexe sous la droite `p · up = level`.
fn below(ring: &[Vec2], up: Vec2, level: f32) -> Vec<Vec2> {
    let mut out = Vec::with_capacity(ring.len() + 2);
    for (i, a) in ring.iter().enumerate() {
        let b = ring[(i + 1) % ring.len()];
        let (da, db) = (level - a.dot(up), level - b.dot(up));
        if da >= 0.0 {
            out.push(*a);
        }
        if (da > 0.0) != (db > 0.0) {
            out.push(*a + (b - *a) * (da / (da - db)));
        }
    }
    out
}

/// Partie mouillée d'une coque.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Wet {
    /// Volume immergé (m³).
    pub volume: f32,
    /// Centre de carène (m).
    pub centre: Vec3,
    /// Surface mouillée (m²).
    pub area: f32,
    /// Surface mouillée vue de côté, de dessous et de face (m²).
    pub shadow: Vec3,
    /// Aire de la flottaison (m²).
    pub plane: f32,
    /// Moment quadratique de la flottaison autour de l'axe long de la pièce (m⁴).
    pub inertia: f32,
}

/// Morceau de face sous l'eau.
pub(super) struct Patch {
    /// Coins (m).
    pub corners: [Vec3; 3],
    /// Profondeur de chaque coin (m).
    pub depths: [f32; 3],
    /// Normale sortante × aire (m²).
    pub normal: Vec3,
}

/// Moyenne de `a²` sur un triangle, `a` variant linéairement entre ses coins.
fn square(a: [f32; 3]) -> f32 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2] + a[0] * a[1] + a[1] * a[2] + a[0] * a[2]) / 6.0
}

impl Patch {
    /// Centre de la face.
    pub fn centre(&self) -> Vec3 {
        (self.corners[0] + self.corners[1] + self.corners[2]) / 3.0
    }

    /// Profondeur moyenne (m).
    pub fn depth(&self) -> f32 {
        (self.depths[0] + self.depths[1] + self.depths[2]) / 3.0
    }

    /// Centre de poussée : la pression croît avec la profondeur.
    pub fn press(&self) -> Vec3 {
        let (p, d) = (&self.corners, &self.depths);
        let sum = d[0] + d[1] + d[2];
        (p[0] * (d[0] + sum) + p[1] * (d[1] + sum) + p[2] * (d[2] + sum)) / (4.0 * sum)
    }
}

/// Forme fermée d'une coque, autour du centre de la pièce.
#[derive(Debug, Clone, PartialEq)]
pub struct HullForm {
    /// Sommets (m).
    pub points: Vec<Vec3>,
    /// Faces, vues de dehors.
    pub faces: Vec<[u16; 3]>,
    /// Volume (m³).
    pub volume: f32,
    /// Centre du volume (m).
    pub centre: Vec3,
    /// Surface extérieure (m²).
    pub area: f32,
    /// Compartiments, de l'avant vers l'arrière.
    pub cells: Vec<Cell>,
    /// Orientation de la pièce : les compartiments sont dans son repère.
    pub turn: Quat,
    /// Coins bas et haut (m).
    pub low: Vec3,
    /// Coin haut (m).
    pub high: Vec3,
    /// Faces par paquets, pour le calcul des forces.
    pub(super) panels: Vec<Panels>,
    /// Sommets par paquets, par axe.
    columns: Vec<[Lane; 3]>,
}

/// Vagues vues d'une coque : la case de leur grille est une fonction linéaire du point.
pub(super) struct Swell {
    /// Case du centre de la pièce.
    pub start: Vec2,
    /// Cases par mètre, en travers et vers l'avant.
    pub across: Vec3,
    pub ahead: Vec3,
    pub heights: [[f32; 5]; 3],
}

impl Swell {
    /// Hauteur au-dessus de l'eau calme, entre quatre cases.
    pub fn height(&self, across: f32, ahead: f32) -> f32 {
        let (g, h) = (across.clamp(0.0, 2.0), ahead.clamp(0.0, 4.0));
        let (i, j) = ((g as usize).min(1), (h as usize).min(3));
        let (u, v) = (g - i as f32, h - j as f32);
        let mix = |a: f32, b: f32, k: f32| a + (b - a) * k;
        let (near, far) = (&self.heights[i], &self.heights[i + 1]);
        mix(mix(near[j], near[j + 1], v), mix(far[j], far[j + 1], v), u)
    }
}

/// Faces traitées ensemble : le compilateur en tire des instructions vectorielles.
pub(super) const LANES: usize = 8;

/// Une valeur par face d'un paquet.
pub(super) type Lane = [f32; LANES];

/// Paquet de faces. Les places vides ont une aire nulle.
#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct Panels {
    /// Numéro des sommets.
    pub ids: [[u16; LANES]; 3],
    /// Coins (m), par coin puis par axe.
    pub corners: [[Lane; 3]; 3],
    /// Centre (m), par axe.
    pub centre: [Lane; 3],
    /// Normale sortante × aire (m²), par axe.
    pub normal: [Lane; 3],
    /// Aire (m²).
    pub area: Lane,
}

impl Panels {
    fn pack(points: &[Vec3], faces: &[[u16; 3]]) -> Vec<Self> {
        faces
            .chunks(LANES)
            .map(|chunk| {
                let mut out = Self::default();
                for (k, face) in chunk.iter().enumerate() {
                    let n = normal(points, *face);
                    let p = face.map(|i| points[usize::from(i)]);
                    let middle = (p[0] + p[1] + p[2]) / 3.0;
                    for axis in 0..3 {
                        out.normal[axis][k] = n[axis];
                        out.centre[axis][k] = middle[axis];
                        for (corner, p) in p.iter().enumerate() {
                            out.corners[corner][axis][k] = p[axis];
                        }
                    }
                    for (ids, i) in out.ids.iter_mut().zip(face) {
                        ids[k] = *i;
                    }
                    out.area[k] = n.length();
                }
                out
            })
            .collect()
    }
}

/// Partie sous l'eau d'une face coupée par la surface ; `d` : profondeur de chaque coin (m).
pub(super) fn cut(p: [Vec3; 3], d: [f32; 3], mut each: impl FnMut(Patch)) {
    let whole = 0.5 * (p[1] - p[0]).cross(p[2] - p[0]);
    let mut patch = |corners: [Vec3; 3], depths: [f32; 3], share: f32| {
        if share > 0.0 {
            each(Patch {
                corners,
                depths,
                normal: whole * share,
            });
        }
    };
    match d.iter().filter(|d| **d > 0.0).count() {
        0 => {}
        3 => patch(p, d, 1.0),
        1 => {
            let a = d.iter().position(|d| *d > 0.0).unwrap_or(0);
            let (b, c) = ((a + 1) % 3, (a + 2) % 3);
            let (s, t) = (d[a] / (d[a] - d[b]), d[a] / (d[a] - d[c]));
            let cut = [p[a], p[a].lerp(p[b], s), p[a].lerp(p[c], t)];
            patch(cut, [d[a], 0.0, 0.0], s * t);
        }
        _ => {
            let c = d.iter().position(|d| *d <= 0.0).unwrap_or(0);
            let (a, b) = ((c + 1) % 3, (c + 2) % 3);
            let (s, t) = (d[b] / (d[b] - d[c]), d[a] / (d[a] - d[c]));
            let (pb, pa) = (p[b].lerp(p[c], s), p[a].lerp(p[c], t));
            patch([p[a], p[b], pb], [d[a], d[b], 0.0], s);
            patch([p[a], pb, pa], [d[a], 0.0, 0.0], t * (1.0 - s));
        }
    }
}

impl HullForm {
    /// Surface vue de côté (x) et de face (z), à peu près : une carène remplit 70 % de sa boîte.
    #[must_use]
    pub fn side(&self) -> Vec3 {
        let size = self.high - self.low;
        Vec3::new(size.y * size.z, 0.0, size.x * size.y) * 0.7
    }

    /// Coque de dimensions `size` qui remplit la part `fullness` de sa boîte : fuselée d'un
    /// sous-marin (`tube`) ou carène de bateau. Au-delà de ce que la forme permet, elle
    /// s'arrête au plus proche.
    #[must_use]
    pub fn fitted(size: Vec3, fullness: f32, tube: bool, cells: usize, turn: Quat) -> Self {
        let base: &[Section] = if tube { &TUBE } else { &BOAT };
        let bent = |u: f32| -> Vec<Section> {
            base.iter()
                .map(|s| {
                    if u >= 0.0 {
                        s.blend(section(s.along, 1.0, -1.0, 1.0, 40.0), u)
                    } else {
                        // Plus fine : bouts effilés, et fond en V pour un bateau.
                        let end = s.along * s.along;
                        let slim = 1.0 + 0.75 * u * end;
                        let round = if tube { s.bulge } else { 1.0 };
                        let mut thin = s.blend(Section { bulge: round, ..*s }, -u);
                        thin.half *= slim;
                        if tube {
                            thin.low *= slim;
                            thin.high *= slim;
                        }
                        thin
                    }
                })
                .collect()
        };
        let boxed = size.x * size.y * size.z;
        let (mut low, mut high) = (-1.0f32, 1.0f32);
        for _ in 0..24 {
            let u = (low + high) * 0.5;
            if solid(&mesh(size, &bent(u))).0 < fullness * boxed {
                low = u;
            } else {
                high = u;
            }
        }
        Self::new(size, &bent((low + high) * 0.5), cells, turn)
    }

    /// Coque tendue entre `sections`, de l'avant vers l'arrière.
    #[must_use]
    pub fn new(size: Vec3, sections: &[Section], cells: usize, turn: Quat) -> Self {
        let (points, faces) = mesh(size, sections);
        let (volume, centre) = solid(&(points.clone(), faces.clone()));
        let cells = split(size, sections, volume, cells.clamp(1, MAX_CELLS));
        let points: Vec<Vec3> = points.into_iter().map(|p| turn * p).collect();
        let area = faces.iter().map(|f| normal(&points, *f).length()).sum();
        let low = points.iter().copied().fold(Vec3::MAX, Vec3::min);
        let high = points.iter().copied().fold(Vec3::MIN, Vec3::max);
        let panels = Panels::pack(&points, &faces);
        let columns = points
            .chunks(LANES)
            .map(|chunk| {
                let mut out = [[0.0; LANES]; 3];
                for (k, p) in chunk.iter().enumerate() {
                    for axis in 0..3 {
                        out[axis][k] = p[axis];
                    }
                }
                out
            })
            .collect();
        Self {
            columns,
            panels,
            points,
            faces,
            volume,
            centre: turn * centre,
            area,
            cells,
            turn,
            low,
            high,
        }
    }

    /// Profondeur de chaque sommet sous une eau plate à `level` m au-dessus du centre de la
    /// pièce, plus la hauteur des vagues.
    pub(super) fn depths(&self, up: Vec3, level: f32, swell: Option<&Swell>) -> Vec<f32> {
        let mut out = Vec::with_capacity(self.columns.len() * LANES);
        for [x, y, z] in &self.columns {
            let along = |v: Vec3, start: f32| -> Lane {
                let mut lane = [0.0; LANES];
                for k in 0..LANES {
                    lane[k] = start + v.x * x[k] + v.y * y[k] + v.z * z[k];
                }
                lane
            };
            let mut depth = along(-up, level);
            if let Some(s) = swell {
                let (i, j) = (along(s.across, s.start.x), along(s.ahead, s.start.y));
                for k in 0..LANES {
                    depth[k] += s.height(i[k], j[k]);
                }
            }
            out.extend(depth);
        }
        out.truncate(self.points.len());
        out
    }

    /// Faces sous l'eau, `depth` donnant la profondeur de chaque sommet (positive dessous).
    pub(super) fn wetted(&self, depth: &[f32], mut each: impl FnMut(Patch)) {
        for face in &self.faces {
            let p = face.map(|i| self.points[usize::from(i)]);
            cut(p, face.map(|i| depth[usize::from(i)]), &mut each);
        }
    }

    /// Carène sous le plan `p · up = level` (repère de la pièce, tournée comme le véhicule).
    #[must_use]
    pub fn wet(&self, up: Vec3, level: f32) -> Wet {
        let depth: Vec<f32> = self.points.iter().map(|p| level - up.dot(*p)).collect();
        let mut out = Wet::default();
        let (mut force, mut moment, mut deep) = (Vec3::ZERO, Vec3::ZERO, 0.0);
        self.wetted(&depth, |f| {
            let push = -f.normal * f.depth();
            force += push;
            moment += f.press().cross(push);
            let rise = f.normal.dot(up);
            // Divergence : ∫ profondeur dV = −½ ∮ profondeur² n·up, et la surface libre
            // manquante a pour inertie −∮ x² n·up.
            deep -= 0.5 * square(f.depths) * rise;
            out.inertia -= square(f.corners.map(|p| p.x)) * rise;
            out.plane -= rise;
            out.area += f.normal.length();
            out.shadow += f.normal.abs() * 0.5;
        });
        out.volume = force.dot(up);
        if out.volume > 1e-9 {
            // Poussée portée par `up` : son moment donne le centre, à la verticale près.
            out.centre = (up.cross(moment) + up * (level * out.volume - deep)) / out.volume;
        }
        out
    }
}

type Shell = (Vec<Vec3>, Vec<[u16; 3]>);

fn normal(points: &[Vec3], f: [u16; 3]) -> Vec3 {
    let p = f.map(|i| points[usize::from(i)]);
    0.5 * (p[1] - p[0]).cross(p[2] - p[0])
}

/// Peau tendue entre les sections, fermée aux deux bouts.
fn mesh(size: Vec3, sections: &[Section]) -> Shell {
    let half = size * 0.5;
    let mut points = Vec::with_capacity(sections.len() * SIDES + 2);
    let mut faces = Vec::with_capacity(sections.len() * SIDES * 2);
    for s in sections {
        points.extend(s.ring(half).map(|p| p.extend(s.along * half.z)));
    }
    let id = |ring: usize, side: usize| (ring * SIDES + side % SIDES) as u16;
    for ring in 1..sections.len() {
        for i in 0..SIDES {
            let quad = [
                id(ring, i),
                id(ring - 1, i),
                id(ring - 1, i + 1),
                id(ring, i + 1),
            ];
            // Diagonales en miroir : gauche et droite portent exactement autant.
            let left = (SIDES / 4..3 * SIDES / 4).contains(&i);
            if left {
                faces.push([quad[0], quad[1], quad[2]]);
                faces.push([quad[0], quad[2], quad[3]]);
            } else {
                faces.push([quad[0], quad[1], quad[3]]);
                faces.push([quad[1], quad[2], quad[3]]);
            }
        }
    }
    let last = sections.len().saturating_sub(1);
    for (ring, front) in [(0, true), (last, false)] {
        let middle = points.len() as u16;
        let rim = &points[ring * SIDES..(ring + 1) * SIDES];
        points.push(rim.iter().sum::<Vec3>() / SIDES as f32);
        for i in 0..SIDES {
            let (a, b) = (id(ring, i), id(ring, i + 1));
            faces.push(if front {
                [middle, b, a]
            } else {
                [middle, a, b]
            });
        }
    }
    (points, faces)
}

/// Volume et centre d'une peau fermée.
fn solid((points, faces): &Shell) -> (f32, Vec3) {
    let (mut volume, mut centre) = (0.0, Vec3::ZERO);
    for f in faces {
        let p = f.map(|i| points[usize::from(i)]);
        let v = p[0].dot(p[1].cross(p[2])) / 6.0;
        volume += v;
        centre += (p[0] + p[1] + p[2]) * (v / 4.0);
    }
    (volume.max(1e-9), centre / volume.max(1e-9))
}

/// Coupe la coque en `count` compartiments de même longueur.
fn split(size: Vec3, sections: &[Section], volume: f32, count: usize) -> Vec<Cell> {
    const SLICES: usize = 16;
    let half = size * 0.5;
    let at = |along: f32| -> Vec<Vec2> {
        let i = sections
            .iter()
            .position(|s| s.along >= along)
            .unwrap_or(sections.len() - 1)
            .max(1);
        let (a, b) = (sections[i - 1], sections[i]);
        let k = ((along - a.along) / (b.along - a.along).max(1e-6)).clamp(0.0, 1.0);
        a.ring(half)
            .zip(b.ring(half))
            .map(|(a, b)| a.lerp(b, k))
            .collect()
    };
    let (first, last) = (sections[0].along, sections[sections.len() - 1].along);
    let step = (last - first) / count as f32;
    let mut cells: Vec<Cell> = (0..count)
        .map(|i| {
            let start = first + step * i as f32;
            let area = (0..SLICES)
                .map(|j| surface(&at(start + step * (j as f32 + 0.5) / SLICES as f32)).0)
                .sum::<f32>()
                / SLICES as f32;
            Cell {
                volume: area * step * half.z,
                middle: (start + 0.5 * step) * half.z,
                length: step * half.z,
                ring: at(start + 0.5 * step),
            }
        })
        .collect();
    // La somme des compartiments est la coque, exactement.
    let ratio = volume / cells.iter().map(|c| c.volume).sum::<f32>().max(1e-9);
    for c in &mut cells {
        c.volume *= ratio;
    }
    cells
}

impl Cell {
    /// Bords du pont, à gauche et à droite au milieu du compartiment (repère de la pièce).
    #[must_use]
    pub fn rail(&self) -> [Vec3; 2] {
        let top = self.ring.iter().map(|p| p.y).fold(f32::MIN, f32::max);
        let (low, high) = self
            .ring
            .iter()
            .fold((f32::MAX, f32::MIN), |(l, h), p| (l.min(p.x), h.max(p.x)));
        [
            Vec3::new(low, top, self.middle),
            Vec3::new(high, top, self.middle),
        ]
    }

    /// Endroit d'une voie d'eau : près du fond.
    #[must_use]
    pub fn hole(&self) -> Vec3 {
        let (low, high) = self
            .ring
            .iter()
            .fold((f32::MAX, f32::MIN), |(l, h), p| (l.min(p.y), h.max(p.y)));
        Vec3::new(0.0, low + (high - low) * 0.08, self.middle)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BARGE: [Section; 2] = [
        section(-1.0, 1.0, -1.0, 1.0, 60.0),
        section(1.0, 1.0, -1.0, 1.0, 60.0),
    ];

    fn near(a: f32, b: f32, share: f32) {
        assert!((a - b).abs() <= share * b.abs().max(1e-3), "{a} pour {b}");
    }

    #[test]
    fn a_closed_shape_has_its_exact_volume() {
        // Fuseau à section elliptique : 20 côtés, 1,6 % de moins que l'ellipse.
        let tube = HullForm::new(
            Vec3::new(2.0, 1.0, 5.0),
            &[tube(-1.0, 1.0), tube(1.0, 1.0)],
            1,
            Quat::IDENTITY,
        );
        near(tube.volume, std::f32::consts::PI * 0.5 * 5.0, 0.02);
        // Prisme en losange (fond en V) : moitié de sa boîte.
        let wedge = [
            section(-1.0, 1.0, -1.0, 1.0, 1.0),
            section(1.0, 1.0, -1.0, 1.0, 1.0),
        ];
        let wedge = HullForm::new(Vec3::new(2.0, 2.0, 4.0), &wedge, 1, Quat::IDENTITY);
        near(wedge.volume, 8.0, 0.03);
    }

    #[test]
    fn fullness_is_the_share_of_the_box_for_every_family() {
        let size = Vec3::new(2.2, 1.1, 6.0);
        for (tube, share) in [
            (false, 0.4),
            (false, 0.5),
            (false, 0.7),
            (false, 0.9),
            (true, 0.5),
            (true, 0.72),
            (true, 0.9),
        ] {
            let form = HullForm::fitted(size, share, tube, 3, Quat::IDENTITY);
            near(form.volume, share * 14.52, 0.01);
            assert!(form.centre.x.abs() < 1e-4, "{}", form.centre);
            let cells: f32 = form.cells.iter().map(|c| c.volume).sum();
            near(cells, form.volume, 1e-3);
        }
    }

    #[test]
    fn pressure_on_the_skin_is_archimedes() {
        let form = HullForm::new(Vec3::new(2.0, 1.0, 5.0), &BARGE, 1, Quat::IDENTITY);
        // À plat, à la gîte et sur le nez : le volume et le centre d'une boîte coupée.
        let wet = form.wet(Vec3::Y, -0.2);
        near(wet.volume, form.volume * 0.3, 0.005);
        near(wet.centre.y, -0.35, 0.01);
        near(wet.plane, 10.0, 0.01);
        near(wet.inertia, 5.0 * 8.0 / 12.0, 0.02);
        assert!(wet.centre.x.abs() < 1e-3 && wet.centre.z.abs() < 1e-3);
        for up in [
            Vec3::new(0.3, 0.9, 0.1).normalize(),
            Vec3::new(-0.9, -0.2, 0.4).normalize(),
        ] {
            // Coupée par son centre, la moitié est sous l'eau ; toute immergée, tout.
            near(form.wet(up, 0.0).volume, form.volume * 0.5, 0.005);
            let all = form.wet(up, 50.0);
            near(all.volume, form.volume, 0.005);
            assert!(all.centre.length() < 0.01, "{}", all.centre);
        }
    }

    #[test]
    fn water_inside_runs_to_the_low_side() {
        let form = HullForm::new(Vec3::new(2.0, 1.0, 6.0), &BARGE, 3, Quat::IDENTITY);
        assert_eq!(form.cells.len(), 3);
        let cell = &form.cells[0];
        near(cell.volume, form.volume / 3.0, 0.01);
        let flat = cell.bilge(0.5, Vec3::Y);
        near(flat.centre.y, -0.25, 0.02);
        assert!(flat.level.abs() < 0.01, "{}", flat.level);
        // Gîte de 5° : le centre glisse de l³ tan θ / 12 divisé par l'aire mouillée.
        let up = Vec3::new(5f32.to_radians().sin(), 5f32.to_radians().cos(), 0.0);
        let shift = -8.0 * 5f32.to_radians().tan() / 12.0;
        near(cell.bilge(0.5, up).centre.x, shift, 0.03);
    }
}
