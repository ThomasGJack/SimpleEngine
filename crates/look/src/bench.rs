//! Machine d'essai à l'écran (phase 204) : le bâti, l'éprouvette qui se déforme et le tableau où
//! la courbe se trace à côté de la valeur mesurée.
//!
//! Le bâti et les axes ne sont construits qu'une fois ; seuls l'éprouvette et le bout de courbe
//! changent pendant un essai. Une machine à l'arrêt ne coûte que ses instances.

use std::sync::Arc;

use glam::{Vec2, Vec3};
use se_destruction::lab::{Layout, Report, TestBench, TestRequest, Trial, moment, point_at, run};
use se_destruction::{CrackKind, CrackLook, Fissure, strokes};
use se_ecs::Material3d;
use se_ecs::world::World;
use se_render::{ModelId, Vertex3d};

use crate::cracks::push_stroke;

/// Demi-tailles du tableau (m).
const BOARD: Vec2 = Vec2::new(0.62, 0.42);
/// Cadre de la courbe dans le tableau : gauche, bas, droite, haut (m, depuis son milieu).
const PLOT: [f32; 4] = [-0.46, -0.26, 0.56, 0.22];
/// Tronçons d'une éprouvette dessinée.
const SLICES: usize = 48;

type Geometry = (Vec<Vertex3d>, Vec<u32>);

/// Une machine et ses modèles.
pub(crate) struct BenchView {
    test: TestRequest,
    report: Arc<Report>,
    name: String,
    layout: Layout,
    /// Avancement affiché, qui rejoint celui du serveur en douceur.
    shown: f32,
    drawn: Option<(f32, bool)>,
    /// Pièces fixes : bâti, mors et tableau, écriture, trait de la valeur mesurée.
    pub(crate) fixed: Vec<ModelId>,
    /// Pièces qui changent : éprouvette, fissures, courbe.
    pub(crate) moving: [Option<ModelId>; 3],
}

/// Ce que l'avancement d'un essai demande de redessiner.
pub(crate) enum Wanted {
    /// Tout est à jour.
    Nothing,
    /// Modèles à refaire : éprouvette, fissures, courbe.
    Moving([Geometry; 3]),
}

impl BenchView {
    /// `None` si l'essai est impossible (matière inconnue).
    pub(crate) fn new(world: &World, bench: &TestBench) -> Option<Self> {
        let library = se_destruction::library(world).ok()?;
        let report = run(&library, &bench.test).ok()?;
        let name = library
            .material(&report.material)
            .map_or_else(|_| report.material.clone(), |m| m.name_fr.clone());
        Some(Self {
            test: bench.test.clone(),
            layout: Layout::new(report.trial, report.size),
            report: Arc::new(report),
            name,
            shown: bench.progress,
            drawn: None,
            fixed: Vec::new(),
            moving: [None; 3],
        })
    }

    pub(crate) fn fits(&self, bench: &TestBench) -> bool {
        self.test == bench.test
    }

    /// Aspect des fissures de cette matière.
    pub(crate) fn crack_look(&self) -> CrackLook {
        CrackLook::of_family(&self.report.family)
    }

    /// Géométrie des pièces fixes.
    pub(crate) fn still(&self) -> [Geometry; 4] {
        let (mut frame, mut steel) = (Geometry::default(), Geometry::default());
        let (mut ink, mut known) = (Geometry::default(), Geometry::default());
        let l = &self.layout;
        for (at, half) in l.boxes() {
            push_box(&mut frame, at, half);
        }
        let board = self.board();
        let slab = Vec3::new(BOARD.x, BOARD.y, 0.012);
        push_box(&mut frame, board - Vec3::Z * 0.014, slab);
        let foot = 0.5 * (board.y - BOARD.y);
        push_box(
            &mut frame,
            Vec3::new(board.x, foot, -0.02),
            Vec3::new(0.025, foot, 0.012),
        );
        let depth = l.half.z + 0.015;
        if l.upright {
            // Mors ou plateau du bas.
            let seat = 0.5 * (l.center.y - l.half.y - l.bed);
            let grip = if self.report.trial == Trial::Tension {
                Vec3::new(l.half.x + 0.025, seat, depth + 0.01)
            } else {
                Vec3::new(l.half.x + 0.05, seat, l.half.z + 0.05)
            };
            push_box(&mut steel, Vec3::new(0.0, l.bed + grip.y, 0.0), grip);
        } else {
            let height = l.center.y - l.half.y - l.bed;
            let reach = 0.5 * self.report.size[0] as f32;
            for side in [-1.0, 1.0] {
                let at = Vec3::new(side * reach, l.bed, 0.0);
                push_box(
                    &mut steel,
                    at + Vec3::Y * 0.5 * (height - 0.016),
                    Vec3::new(0.022, 0.5 * (height - 0.016), depth),
                );
                push_roller(&mut steel, at + Vec3::Y * (height - 0.016), 0.016, depth);
            }
        }
        self.write_board(&mut ink, &mut known);
        for part in [&mut ink, &mut known] {
            for v in &mut part.0 {
                v.position = (Vec3::from(v.position) + board).to_array();
            }
        }
        [frame, steel, ink, known]
    }

    /// Pièce mobile (traverse et poinçon), son point de contact en `y = 0`.
    pub(crate) fn head(&self) -> Geometry {
        let mut out = Geometry::default();
        let l = &self.layout;
        let depth = l.half.z + 0.015;
        let beam = Vec3::new(l.half_width + 0.01, 0.035, 0.05);
        match self.report.trial {
            Trial::Tension => {
                let grip = Vec3::new(l.half.x + 0.025, 0.06, depth + 0.01);
                push_box(&mut out, Vec3::Y * 0.06, grip);
                push_box(&mut out, Vec3::Y * 0.15, beam);
            }
            Trial::Compression => {
                let plate = Vec3::new(l.half.x + 0.05, 0.025, l.half.z + 0.05);
                push_box(&mut out, Vec3::Y * 0.025, plate);
                push_box(&mut out, Vec3::Y * 0.085, beam);
            }
            Trial::Bending => {
                push_roller(&mut out, Vec3::Y * 0.016, 0.016, depth);
                push_box(&mut out, Vec3::Y * 0.066, Vec3::new(0.022, 0.05, depth));
                push_box(&mut out, Vec3::Y * 0.15, beam);
            }
            Trial::Impact => {
                push_roller(&mut out, Vec3::Y * 0.02, 0.02, depth.min(0.06));
                push_box(&mut out, Vec3::Y * 0.09, Vec3::new(0.05, 0.07, 0.05));
            }
        }
        out
    }

    /// Hauteur du point de contact de la pièce mobile.
    pub(crate) fn contact(&self) -> f32 {
        let l = &self.layout;
        let top = l.center.y + l.half.y;
        let travel = point_at(&self.report, self.shown)[0] as f32 * 1e-3;
        match self.report.trial {
            Trial::Tension => top + travel,
            Trial::Compression | Trial::Bending => top - travel,
            Trial::Impact => {
                // Elle tombe, puis reste sur l'éprouvette ou la traverse.
                let fall = (self.shown / 0.5).min(1.0);
                let broken = self.report.broken && self.shown > 0.5;
                let through = if broken { 2.0 * l.half.y } else { 0.0 };
                top + 0.3 * (1.0 - fall * fall) - through
            }
        }
    }

    /// Suit l'avancement `progress` et dit ce qui est à redessiner. `smooth` : monde miroir, où
    /// l'avancement n'arrive que quelques fois par seconde.
    pub(crate) fn follow(&mut self, progress: f32, smooth: bool, whole: bool) -> Wanted {
        self.shown = if smooth && progress > self.shown {
            {
                let left = progress - self.shown;
                self.shown + (0.12 * left).max(0.002).min(left)
            }
        } else {
            progress
        };
        if self.drawn == Some((self.shown, whole)) {
            return Wanted::Nothing;
        }
        self.drawn = Some((self.shown, whole));
        let (specimen, cracks) = if whole {
            self.specimen()
        } else {
            Default::default()
        };
        let mut line = self.trace();
        let board = self.board();
        for v in &mut line.0 {
            v.position = (Vec3::from(v.position) + board).to_array();
        }
        Wanted::Moving([specimen, cracks, line])
    }

    /// Milieu du tableau.
    fn board(&self) -> Vec3 {
        let l = &self.layout;
        Vec3::new(l.half_width + 0.28 + BOARD.x, l.bed + 0.62, 0.0)
    }

    /// Course (mm) et force (N) au bout des axes.
    fn axes(&self) -> Vec2 {
        let curve = &self.report.curve;
        let top = curve.iter().position(|p| p[1] >= self.report.force);
        let top = top.unwrap_or(0);
        let gone = curve[top..]
            .iter()
            .position(|p| p[1] < 0.02 * self.report.force);
        let end = gone.map_or(curve.len() - 1, |i| top + i);
        let known = self.known().unwrap_or(0.0);
        Vec2::new(
            (curve[end.min(curve.len() - 1)][0] as f32).max(1e-6),
            1.12 * known.max(self.report.force as f32).max(1e-6),
        )
    }

    /// Force (N) attendue d'après la mesure.
    fn known(&self) -> Option<f32> {
        let e = self.report.expected.as_ref()?;
        Some((self.report.force * e.stress / self.report.stress.max(1e-12)) as f32)
    }

    fn write_board(&self, ink: &mut Geometry, known: &mut Geometry) {
        let [left, low, right, high] = PLOT;
        push_ribbon(
            ink,
            &[
                Vec2::new(left, high),
                Vec2::new(left, low),
                Vec2::new(right, low),
            ],
            0.005,
        );
        let ends = self.axes();
        let title = format!("Essai de {} : {}", self.report.trial.label(), self.name);
        write(ink, &title, Vec2::new(-0.58, 0.335), 0.042);
        let (force, unit) = if ends.y >= 2000.0 {
            (ends.y / 1e3, "kN")
        } else {
            (ends.y, "N")
        };
        for k in 1..=4 {
            let t = k as f32 / 4.0;
            let y = low + (high - low) * t;
            push_ribbon(ink, &[Vec2::new(left - 0.01, y), Vec2::new(left, y)], 0.003);
            let label = number(force * t);
            write(
                ink,
                &label,
                Vec2::new(left - 0.022 - width(&label, 0.02), y - 0.01),
                0.02,
            );
            let x = left + (right - left) * t;
            push_ribbon(ink, &[Vec2::new(x, low - 0.01), Vec2::new(x, low)], 0.003);
            let label = number(ends.x * t);
            write(
                ink,
                &label,
                Vec2::new(x - 0.5 * width(&label, 0.02), low - 0.042),
                0.02,
            );
        }
        write(ink, unit, Vec2::new(left - 0.012, high + 0.018), 0.022);
        write(ink, "mm", Vec2::new(right - 0.02, low - 0.075), 0.022);
        if let Some(f) = self.known() {
            // Trait interrompu à la hauteur de la valeur mesurée.
            let y = low + (high - low) * f / ends.y;
            for i in 0..17 {
                let x = left + (right - left) * i as f32 / 17.0;
                let end = x + 0.6 * (right - left) / 17.0;
                push_ribbon(known, &[Vec2::new(x, y), Vec2::new(end, y)], 0.004);
            }
            write(known, "publié", Vec2::new(right - 0.14, y + 0.012), 0.022);
        }
    }

    /// Courbe déjà tracée, et le résultat à la fin.
    fn trace(&self) -> Geometry {
        let mut out = Geometry::default();
        let [left, low, right, high] = PLOT;
        let ends = self.axes();
        let place = |p: [f64; 3]| {
            Vec2::new(
                left + (right - left) * (p[0] as f32 / ends.x).min(1.0),
                low + (high - low) * (p[1] as f32 / ends.y).min(1.0),
            )
        };
        let curve = &self.report.curve;
        // Un choc est joué deux fois plus tard : la courbe ne part qu'au contact.
        let along = if self.report.trial == Trial::Impact {
            ((self.shown - 0.5) * 2.0).max(0.0)
        } else {
            self.shown
        };
        let [far, ..] = point_at(&self.report, along);
        let seen = if along >= 1.0 {
            curve.len()
        } else {
            curve.partition_point(|p| p[0] < far)
        };
        let mut points: Vec<Vec2> = curve[..seen].iter().map(|p| place(*p)).collect();
        points.push(place(point_at(&self.report, along)));
        points.dedup_by(|a, b| a.distance(*b) < 1.5e-3);
        push_ribbon(&mut out, &points, 0.008);
        let line = if self.shown >= 1.0 {
            match &self.report.expected {
                Some(e) => format!(
                    "calcul {} MPa   publié {} MPa   écart {:+.1} %",
                    number(self.report.stress as f32),
                    number(e.stress as f32),
                    e.gap
                ),
                None => format!("calcul {} MPa", number(self.report.stress as f32)),
            }
        } else {
            let force = point_at(&self.report, along)[1] as f32;
            if force >= 2000.0 {
                format!("{} kN", number(force / 1e3))
            } else {
                format!("{} N", number(force))
            }
        };
        write(&mut out, &line, Vec2::new(-0.58, -0.39), 0.034);
        out
    }

    /// Éprouvette déformée, et ses fissures.
    fn specimen(&self) -> (Geometry, Geometry) {
        let l = &self.layout;
        let [travel, force, crack] = if self.report.trial == Trial::Impact {
            [0.0; 3]
        } else {
            point_at(&self.report, self.shown)
        };
        let (travel, crack) = (travel as f32 * 1e-3, crack as f32);
        let after = {
            let peak = self
                .report
                .curve
                .iter()
                .position(|p| p[1] >= self.report.force);
            peak.is_some_and(|i| self.shown > moment(&self.report, i))
        };
        let held = (force / self.report.force.max(1e-9)) as f32;
        let ductile = self.report.family == "metal";
        let mut out = Geometry::default();
        let length = 2.0 * if l.upright { l.half.y } else { l.half.x };
        let pulled = self.report.trial == Trial::Tension;
        // Ligne moyenne et part de la section à la place `t` (−1 à 1).
        let slice = |t: f32| -> (Vec3, f32) {
            if l.upright {
                let change = if pulled { travel } else { -travel };
                let y = -0.5 * length + (t + 1.0) * 0.5 * (length + change);
                let even = 1.0 / (1.0 + change / length).max(0.2).sqrt();
                let near = (-(t * length / (1.6 * l.half.x.max(l.half.z))).powi(2)).exp();
                let neck = if ductile && pulled && after {
                    // Striction : la section suit la force qui reste.
                    1.0 - (1.0 - held.clamp(0.15, 1.0).sqrt()) * near
                } else if !pulled && ductile {
                    // Les plateaux retiennent les bouts : le milieu gonfle.
                    1.0 + 0.25 * (travel / length) * (1.0 - t * t)
                } else {
                    1.0
                };
                return (Vec3::Y * y, even * neck);
            }
            let reach = 0.5 * self.report.size[0] as f32;
            let s = t.abs() * 0.5 * length / reach;
            let smooth = if s < 1.0 {
                1.0 - 1.5 * s * s + 0.5 * s.powi(3)
            } else {
                -1.5 * (s - 1.0)
            };
            let hinge = 1.0 - s;
            let share = if ductile { 0.0 } else { crack.min(1.0) };
            let sag = travel * (smooth + (hinge - smooth) * share);
            (Vec3::new(t * 0.5 * length, -sag, 0.0), 1.0)
        };
        let torn = ductile && self.report.broken && self.shown >= 1.0;
        push_bar(&mut out, l, &slice, torn);
        let mut cracks = Geometry::default();
        if crack > 0.0 && !ductile {
            let fissure = Fissure {
                at: Vec3::new(0.013, 0.02, 0.004) * l.half,
                push: Vec3::NEG_Y,
                reach: 4.0 * l.half.z.max(l.half.x),
                depth: crack,
                kind: CrackKind::Line,
            };
            let clean = self.crack_look() == CrackLook::Clean;
            for mut stroke in strokes(&fissure, l.half, self.crack_look()) {
                for p in &mut stroke.points {
                    let t = if l.upright {
                        p.y / l.half.y
                    } else {
                        p.x / l.half.x
                    };
                    let axis = if l.upright { Vec3::Y } else { Vec3::X };
                    *p += slice(t).0 - axis * p.dot(axis);
                }
                push_stroke((&mut cracks.0, &mut cracks.1), &stroke, l.center, clean);
            }
        }
        (out, cracks)
    }
}

/// Barre suivant sa ligne moyenne. `torn` : coupée au milieu.
fn push_bar(out: &mut Geometry, l: &Layout, slice: &impl Fn(f32) -> (Vec3, f32), torn: bool) {
    let (u, v, hu, hv, way) = if l.upright {
        (Vec3::Z, Vec3::X, l.half.z, l.half.x, Vec3::Y)
    } else {
        (Vec3::Y, Vec3::Z, l.half.y, l.half.z, Vec3::X)
    };
    let corner = |t: f32, a: f32, b: f32| {
        let (at, size) = slice(t);
        l.center + at + (u * (a * hu) + v * (b * hv)) * size
    };
    let mut quad = |p: [Vec3; 4]| {
        let normal = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or(Vec3::Y);
        let first = out.0.len() as u32;
        let side = normal.any_orthonormal_vector();
        let side = if normal.dot(way).abs() < 0.5 {
            way
        } else {
            side
        };
        let up = normal.cross(side);
        for q in p {
            out.0.push(Vertex3d {
                position: q.to_array(),
                normal: normal.to_array(),
                uv: [q.dot(side), q.dot(up)],
            });
        }
        out.1
            .extend([first, first + 1, first + 2, first, first + 2, first + 3]);
    };
    let ring = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
    let cap = |t: f32, front: bool| {
        let mut p = ring.map(|(a, b)| corner(t, a, b));
        // `u × v` suit la longueur de la barre.
        if !front {
            p.reverse();
        }
        p
    };
    quad(cap(-1.0, false));
    quad(cap(1.0, true));
    for i in 0..SLICES {
        let at = |i: usize| i as f32 / SLICES as f32 * 2.0 - 1.0;
        let (a, b) = (at(i), at(i + 1));
        if torn && i == SLICES / 2 {
            quad(cap(a, true));
            quad(cap(b, false));
            continue;
        }
        for k in 0..4 {
            let (p, q) = (ring[k], ring[(k + 1) % 4]);
            quad([
                corner(a, p.0, p.1),
                corner(a, q.0, q.1),
                corner(b, q.0, q.1),
                corner(b, p.0, p.1),
            ]);
        }
    }
}

fn push_box(out: &mut Geometry, center: Vec3, half: Vec3) {
    for axis in 0..3 {
        for sign in [-1.0, 1.0] {
            let mut n = Vec3::ZERO;
            n[axis] = sign;
            let mut u = Vec3::ZERO;
            u[(axis + 1) % 3] = 1.0;
            let v = n.cross(u);
            let first = out.0.len() as u32;
            for (a, b) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                let p = center + (n + u * a + v * b) * half;
                out.0.push(Vertex3d {
                    position: p.to_array(),
                    normal: n.to_array(),
                    uv: [p.dot(u), p.dot(v)],
                });
            }
            out.1
                .extend([first, first + 1, first + 2, first, first + 2, first + 3]);
        }
    }
}

/// Rouleau couché le long de Z.
fn push_roller(out: &mut Geometry, center: Vec3, radius: f32, half: f32) {
    const SIDES: u32 = 20;
    let first = out.0.len() as u32;
    for i in 0..=SIDES {
        let (s, c) = (i as f32 / SIDES as f32 * std::f32::consts::TAU).sin_cos();
        let n = Vec3::new(c, s, 0.0);
        for z in [-half, half] {
            out.0.push(Vertex3d {
                position: (center + n * radius + Vec3::Z * z).to_array(),
                normal: n.to_array(),
                uv: [i as f32 * 0.01, z],
            });
        }
    }
    for i in 0..SIDES {
        let a = first + 2 * i;
        out.1.extend([a, a + 2, a + 1, a + 1, a + 2, a + 3]);
    }
}

/// Trait plat sur le tableau, face vers +Z.
fn push_ribbon(out: &mut Geometry, points: &[Vec2], width: f32) {
    let n = points.len();
    if n < 2 {
        return;
    }
    let first = out.0.len() as u32;
    for (i, p) in points.iter().enumerate() {
        let (a, b) = (points[i.saturating_sub(1)], points[(i + 1).min(n - 1)]);
        let way = (b - a).normalize_or(Vec2::X);
        // Au coude, le trait garde sa largeur.
        let turn = (*p - a).normalize_or(way).dot(way).clamp(0.5, 1.0);
        let side = way.perp() * (0.5 * width / turn);
        for q in [*p - side, *p + side] {
            out.0.push(Vertex3d {
                position: [q.x, q.y, 1e-3],
                normal: [0.0, 0.0, 1.0],
                uv: [q.x, q.y],
            });
        }
    }
    for i in 0..n as u32 - 1 {
        let a = first + 2 * i;
        out.1.extend([a, a + 2, a + 1, a + 1, a + 2, a + 3]);
    }
}

/// Nombre court : trois chiffres utiles.
fn number(v: f32) -> String {
    match v.abs() {
        a if a >= 100.0 => format!("{v:.0}"),
        a if a >= 10.0 => format!("{v:.1}"),
        a if a >= 0.1 || a == 0.0 => format!("{v:.2}"),
        _ => format!("{v:.4}"),
    }
}

/// Traits d'une lettre sur une grille de 4 sur 6 : `xy` de point en point, un espace lève le
/// stylo.
fn glyph(c: char) -> &'static str {
    match c {
        '0' | 'O' => "103041453616050110",
        '1' => "152620 1030",
        '2' => "05163645440040",
        '3' => "051636454433 133342413010 1001",
        '4' => "30360242",
        '5' => "4606033342413010 1001",
        '6' => "361605011030414233 3303",
        '7' => "064610",
        '8' => "1304051636454433 130201103041423313 1333",
        '9' => "433314051636454130 3010",
        'A' => "0004264440 0343",
        'B' => "0006364544330333 3342413000",
        'C' => "4536160501103041",
        'D' => "00063645413000",
        'E' => "46060040 0333",
        'F' => "460600 0333",
        'G' => "45361605011030414323",
        'H' => "0006 4046 0343",
        'I' => "2026",
        'J' => "4641301001",
        'K' => "0006 460240",
        'L' => "060040",
        'M' => "0006234640",
        'N' => "00064046",
        'P' => "00063645443303",
        'Q' => "103041453616050110 2240",
        'R' => "00063645443303 2340",
        'S' => "453616050413334241301001",
        'T' => "0646 2620",
        'U' => "060110304146",
        'V' => "062046",
        'W' => "0610233046",
        'X' => "0046 0640",
        'Y' => "0623 462320",
        'Z' => "06460040",
        ':' => "2122 2425",
        '.' => "2021",
        '%' => "0046 0506 4041",
        '+' => "0343 2125",
        '-' => "0343",
        '/' => "0046",
        '\'' => "2526",
        '(' => "36252130",
        ')' => "16252110",
        ',' => "1021",
        _ => "",
    }
}

/// Lettre sans accent, en capitale.
fn plain(c: char) -> char {
    match c {
        'à' | 'â' | 'ä' | 'À' | 'Â' => 'A',
        'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' => 'E',
        'î' | 'ï' | 'Î' => 'I',
        'ô' | 'ö' | 'Ô' => 'O',
        'ù' | 'û' | 'ü' | 'Ù' | 'Û' => 'U',
        'ç' | 'Ç' => 'C',
        '’' => '\'',
        '−' => '-',
        c => c.to_ascii_uppercase(),
    }
}

/// Chasse d'une lettre, en hauteurs.
const ADVANCE: f32 = 5.6 / 6.0;

fn width(text: &str, height: f32) -> f32 {
    text.chars().count() as f32 * ADVANCE * height
}

fn write(out: &mut Geometry, text: &str, at: Vec2, height: f32) {
    // Une phrase trop longue rapetisse au lieu de sortir du tableau.
    let height = height.min(1.9 * BOARD.x / (ADVANCE * text.chars().count().max(1) as f32));
    for (i, c) in text.chars().enumerate() {
        let start = at + Vec2::X * (i as f32 * ADVANCE * height);
        for stroke in glyph(plain(c)).split(' ') {
            let digits: Vec<f32> = stroke
                .chars()
                .filter_map(|d| d.to_digit(10))
                .map(|d| d as f32)
                .collect();
            let points: Vec<Vec2> = digits
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| start + Vec2::new(p[0], p[1]) * (height / 6.0))
                .collect();
            push_ribbon(out, &points, 0.13 * height);
        }
    }
}

/// Peintures : bâti, acier, écriture, valeur mesurée, courbe.
pub(crate) fn paints() -> [Material3d; 5] {
    let paint = |base_color: [f32; 4], metallic: f32, roughness: f32, glow: f32| Material3d {
        base_color,
        metallic,
        roughness,
        emissive: [
            base_color[0] * glow,
            base_color[1] * glow,
            base_color[2] * glow,
        ],
        ..Material3d::default()
    };
    [
        paint([0.045, 0.06, 0.075, 1.0], 0.0, 0.5, 0.0),
        paint([0.56, 0.57, 0.58, 1.0], 1.0, 0.28, 0.0),
        paint([0.9, 0.92, 0.94, 1.0], 0.0, 0.9, 0.35),
        paint([0.2, 0.75, 0.95, 1.0], 0.0, 0.9, 0.5),
        paint([1.0, 0.36, 0.06, 1.0], 0.0, 0.9, 0.7),
    ]
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn letters_stay_in_their_box() {
        for c in ('A'..='Z').chain('0'..='9').chain(":.%+-/'(),".chars()) {
            let digits = glyph(c).chars().filter_map(|d| d.to_digit(10));
            let all: Vec<u32> = digits.collect();
            assert!(!all.is_empty(), "{c}");
            for stroke in glyph(c).split(' ') {
                assert!(stroke.len().is_multiple_of(2), "{c} : {stroke}");
                for (i, d) in stroke.chars().enumerate() {
                    let d = d.to_digit(10).unwrap();
                    assert!(d <= if i % 2 == 0 { 4 } else { 6 }, "{c} : {stroke}");
                }
            }
        }
    }

    #[test]
    fn every_trial_is_drawn_without_a_bad_number() {
        let world = World::new();
        for trial in [
            Trial::Tension,
            Trial::Compression,
            Trial::Bending,
            Trial::Impact,
        ] {
            for material in ["pine", "steel", "concrete", "glass"] {
                let test = TestRequest {
                    material: material.into(),
                    trial,
                    ..TestRequest::default()
                };
                let mut view = BenchView::new(
                    &world,
                    &TestBench {
                        test,
                        ..TestBench::default()
                    },
                )
                .unwrap();
                let mut all: Vec<Geometry> = view.still().into();
                all.push(view.head());
                for progress in [0.0, 0.4, 0.8, 1.0] {
                    let Wanted::Moving(parts) = view.follow(progress, false, true) else {
                        panic!("rien à dessiner à {progress}");
                    };
                    all.extend(parts);
                    assert!(view.contact().is_finite());
                }
                assert!(matches!(view.follow(1.0, false, true), Wanted::Nothing));
                for (v, i) in &all {
                    assert!(i.iter().all(|i| (*i as usize) < v.len()));
                    assert!(v.iter().all(|v| v.position.iter().all(|c| c.is_finite())));
                }
            }
        }
    }
}
