//! Fissures visibles avant la rupture : où elles naissent, jusqu'où une charge les pousse, et
//! les traits à dessiner.
//!
//! La courbe d'essai de la matière ([`crate::lab`]) dit quelle part de l'épaisseur est fissurée
//! sous chaque part de la charge de rupture. Une fissure ne revient jamais en arrière et
//! n'avance plus quand la charge baisse. Rien n'est calculé loin d'elle : l'objet reste un seul
//! solide.

use std::f32::consts::TAU;

use glam::Vec3;
use se_matter::Library;

use crate::components::{CrackKind, Fissure, Fissures};
use crate::lab::Matter;

/// Fissures gardées par objet.
pub const MAX_CRACKS: usize = 8;
/// Points plus proches que cela (part de la longueur de l'objet) : la même fissure.
const SAME: f32 = 0.2;

/// Part de l'épaisseur fissurée selon la part de la charge de rupture.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Growth(Vec<(f32, f32)>);

impl Growth {
    /// Pour une pièce de `thick` mètres d'épaisseur. Vide si la matière ne se fissure pas.
    #[must_use]
    pub fn of(library: &Library, material: &str, thick: f64) -> Self {
        let Ok(matter) = Matter::of(library, material, 0.0) else {
            return Self::default();
        };
        let thick = thick.clamp(1e-3, 3.0);
        let bar = matter.specimen([8.0 * thick, thick, thick], 0.0, 0.0);
        let rise = bar.rise();
        let peak = rise.last().map_or(0.0, |p| p.force);
        if peak <= 0.0 {
            return Self::default();
        }
        let points = rise
            .iter()
            .map(|p| ((p.force / peak) as f32, p.crack as f32));
        Self(points.collect())
    }

    /// Part de l'épaisseur coupée sous `ratio` fois la charge de rupture ; 1 au-delà.
    #[must_use]
    pub fn at(&self, ratio: f32) -> f32 {
        if ratio >= 1.0 {
            return 1.0;
        }
        let i = self.0.partition_point(|(r, _)| *r < ratio);
        self.0.get(i).map_or(0.0, |(_, c)| *c)
    }
}

impl Fissures {
    /// Pousse la fissure née près de `new.at`, ou en ouvre une. Renvoie `true` si quelque chose
    /// a changé à l'écran.
    pub fn grow(&mut self, new: Fissure, size: f32) -> bool {
        let near = |c: &&mut Fissure| c.kind == new.kind && c.at.distance(new.at) < SAME * size;
        if let Some(old) = self.cracks.iter_mut().find(near) {
            // Sous 2 % de plus, rien ne se voit.
            let more = new.reach > 1.02 * old.reach || new.depth > old.depth + 0.02;
            if more {
                old.reach = old.reach.max(new.reach);
                old.depth = old.depth.max(new.depth);
            }
            return more;
        }
        if self.cracks.len() >= MAX_CRACKS || new.reach <= 0.0 {
            return false;
        }
        self.cracks.push(new);
        true
    }
}

/// Trait de fissure, posé sur la surface de l'objet.
#[derive(Debug, Clone, PartialEq)]
pub struct Stroke {
    /// Points, depuis le centre de la forme.
    pub points: Vec<Vec3>,
    /// Normale de la face.
    pub normal: Vec3,
    /// Largeur (m) au départ ; elle finit en pointe.
    pub width: f32,
}

/// Aspect d'une fissure selon la matière.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Texture {
    /// Béton, pierre, brique : trait qui zigzague entre les grains.
    #[default]
    Rough,
    /// Verre : rayons presque droits, reliés par des cercles.
    Clean,
    /// Bois : la fissure saute d'une fibre à l'autre et file le long du fil.
    Fibrous,
}

impl Texture {
    /// Aspect d'une famille de matériaux.
    #[must_use]
    pub fn of_family(family: &str) -> Self {
        match family {
            "glass" | "ice" | "polymer" => Self::Clean,
            "wood" => Self::Fibrous,
            _ => Self::Rough,
        }
    }
}

struct Dice(u32);

impl Dice {
    /// Entre 0 et 1 (xorshift).
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / 16_777_216.0
    }
    fn around(&mut self) -> f32 {
        2.0 * self.next() - 1.0
    }
}

/// Traits d'une fissure sur une boîte de demi-tailles `half`.
#[must_use]
pub fn strokes(crack: &Fissure, half: Vec3, texture: Texture) -> Vec<Stroke> {
    let bits = crack.at.to_array().map(f32::to_bits);
    let seed = bits[0] ^ bits[1].rotate_left(11) ^ bits[2].rotate_left(22);
    let mut dice = Dice(seed.wrapping_mul(0x9e37_79b9) | 1);
    match crack.kind {
        CrackKind::Line => line(crack, half, texture, &mut dice),
        CrackKind::Star => star(crack, half, texture, &mut dice),
    }
}

/// Axe le plus long, puis celui des deux autres où pousse la charge, puis le dernier.
fn axes(half: Vec3, push: Vec3) -> (usize, usize, usize) {
    let long = half.max_position();
    let (a, b) = ((long + 1) % 3, (long + 2) % 3);
    if push[a].abs() >= push[b].abs() {
        (long, a, b)
    } else {
        (long, b, a)
    }
}

/// Largeur visible (m) d'une fissure qui coupe `depth` d'une épaisseur `thick`.
fn width(thick: f32, depth: f32) -> f32 {
    (0.008 * thick * depth).clamp(6e-4, 5e-3)
}

fn line(crack: &Fissure, half: Vec3, texture: Texture, dice: &mut Dice) -> Vec<Stroke> {
    let (long, tense, wide) = axes(half, crack.push);
    let side = if crack.push[tense] < 0.0 { -1.0 } else { 1.0 };
    let thick = 2.0 * half[tense];
    let grain = match texture {
        Texture::Rough => 0.05,
        Texture::Clean => 0.01,
        Texture::Fibrous => 0.35,
    } * thick.min(0.3);
    let place = |l: f32, t: f32, w: f32| {
        let mut p = Vec3::ZERO;
        p[long] = l.clamp(-half[long], half[long]);
        p[tense] = t;
        p[wide] = w;
        p
    };
    let normal = |axis: usize, sign: f32| {
        let mut n = Vec3::ZERO;
        n[axis] = sign;
        n
    };
    let broad = width(thick, crack.depth);
    let mut out = Vec::new();
    // En travers de la face tendue.
    let from = (crack.at[wide] - crack.reach).max(-half[wide]);
    let to = (crack.at[wide] + crack.reach).min(half[wide]);
    let steps = ((to - from) / (0.35 * thick).max(0.01))
        .ceil()
        .clamp(3.0, 40.0) as usize;
    let mut across = Vec::with_capacity(2 * steps + 1);
    let mut l = crack.at[long];
    for i in 0..=steps {
        let w = from + (to - from) * i as f32 / steps as f32;
        across.push(place(l, side * half[tense], w));
        l = crack.at[long] + grain * dice.around();
        if texture == Texture::Fibrous && i < steps {
            // Le long d'une fibre, puis à la suivante.
            across.push(place(l, side * half[tense], w));
        }
    }
    let ends = [across[0], across[across.len() - 1]];
    out.push(Stroke {
        points: across,
        normal: normal(tense, side),
        width: broad,
    });
    // Puis vers le haut, sur les deux côtés.
    for (end, w) in ends.into_iter().zip([-half[wide], half[wide]]) {
        if (end[wide] - w).abs() > 1e-3 * half[wide] {
            continue;
        }
        let height = thick * crack.depth.min(1.0);
        let steps = (height / (0.12 * thick)).ceil().clamp(1.0, 12.0) as usize;
        let mut l = end[long];
        let mut up = vec![place(l, side * half[tense], w)];
        for i in 1..=steps {
            let t = side * (half[tense] - height * i as f32 / steps as f32);
            let next = crack.at[long] + grain * dice.around();
            if texture == Texture::Fibrous {
                up.push(place(next, up[up.len() - 1][tense], w));
            }
            l = if texture == Texture::Fibrous {
                next
            } else {
                0.4 * l + 0.6 * next
            };
            up.push(place(l, t, w));
        }
        out.push(Stroke {
            points: up,
            normal: normal(wide, w.signum()),
            width: broad,
        });
    }
    out
}

/// Coupe le segment `a` → `b` au bord du rectangle ; `None` si `a` est dehors.
fn clip(a: (f32, f32), b: (f32, f32), (hu, hv): (f32, f32)) -> Option<((f32, f32), bool)> {
    if a.0.abs() > hu || a.1.abs() > hv {
        return None;
    }
    let mut t = 1.0_f32;
    for (p, q, h) in [(a.0, b.0, hu), (a.1, b.1, hv)] {
        if q.abs() > h {
            t = t.min((h * q.signum() - p) / (q - p));
        }
    }
    let end = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
    Some((end, t < 1.0))
}

fn star(crack: &Fissure, half: Vec3, texture: Texture, dice: &mut Dice) -> Vec<Stroke> {
    let axis = crate::pattern::thinnest(half);
    let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
    let side = if crack.push[axis] < 0.0 { -1.0 } else { 1.0 };
    let edge = (half[u], half[v]);
    let heart = (
        crack.at[u].clamp(-half[u], half[u]),
        crack.at[v].clamp(-half[v], half[v]),
    );
    let mut normal = Vec3::ZERO;
    normal[axis] = side;
    let place = |(a, b): (f32, f32)| {
        let mut p = Vec3::ZERO;
        p[axis] = side * half[axis];
        p[u] = a;
        p[v] = b;
        p
    };
    let clean = texture == Texture::Clean;
    let (rays, jagged) = if clean { (18, 0.05) } else { (7, 0.25) };
    let rings = if clean { 5 } else { 0 };
    let broad = width(2.0 * half[axis], crack.depth);
    let first = dice.next();
    let mut out = Vec::new();
    // Croisement de chaque rayon et de chaque cercle.
    let mut knots: Vec<Vec<Option<(f32, f32)>>> = Vec::new();
    for i in 0..rays {
        let angle = (first + (i as f32 + 0.35 * dice.around()) / rays as f32) * TAU;
        let far = crack.reach * (0.7 + 0.3 * dice.next());
        const STEPS: usize = 6;
        let mut at = heart;
        let mut points = vec![place(at)];
        let mut crossing = vec![None; rings];
        for k in 1..=STEPS {
            let r = far * k as f32 / STEPS as f32;
            let turn = angle + jagged * dice.around();
            let to = (heart.0 + r * turn.cos(), heart.1 + r * turn.sin());
            let Some((end, cut)) = clip(at, to, edge) else {
                break;
            };
            for (ring, seat) in crossing.iter_mut().enumerate() {
                let t = (ring as f32 + 1.0) / (rings as f32 + 1.0);
                let radius = crack.reach * t * t;
                let (near, r) = (far * (k - 1) as f32 / STEPS as f32, r.max(1e-6));
                if (near..r).contains(&radius) {
                    let s = (radius - near) / (r - near);
                    let p = (at.0 + (to.0 - at.0) * s, at.1 + (to.1 - at.1) * s);
                    if p.0.abs() <= edge.0 && p.1.abs() <= edge.1 {
                        *seat = Some(p);
                    }
                }
            }
            at = end;
            points.push(place(at));
            if cut {
                break;
            }
        }
        out.push(Stroke {
            points,
            normal,
            width: broad,
        });
        knots.push(crossing);
    }
    for i in 0..knots.len() {
        let next = (i + 1) % knots.len();
        for (a, b) in knots[i].iter().zip(&knots[next]) {
            // Un cercle ne fait pas toujours tout le tour.
            if let (Some(a), Some(b), true) = (a, b, dice.next() < 0.8) {
                out.push(Stroke {
                    points: vec![place(*a), place(*b)],
                    normal,
                    width: 0.7 * broad,
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn crack(kind: CrackKind) -> Fissure {
        Fissure {
            at: Vec3::new(0.2, 0.0, 0.0),
            push: Vec3::NEG_Y,
            reach: 0.5,
            depth: 0.4,
            kind,
        }
    }

    #[test]
    fn concrete_cracks_before_it_breaks_and_glass_does_not() {
        let library = Library::builtin().unwrap();
        let concrete = Growth::of(library, "concrete", 0.1);
        assert_eq!(concrete.at(0.3), 0.0);
        assert!(concrete.at(0.98) > 0.1, "{concrete:?}");
        assert_eq!(concrete.at(1.0), 1.0);
        let glass = Growth::of(library, "glass", 0.006);
        assert!(glass.at(0.9) < 0.05, "{glass:?}");
    }

    #[test]
    fn a_crack_only_goes_forward() {
        let mut all = Fissures::default();
        let mut c = crack(CrackKind::Line);
        assert!(all.grow(c, 2.0));
        assert!(!all.grow(c, 2.0));
        c.depth = 0.6;
        assert!(all.grow(c, 2.0));
        c.depth = 0.1;
        assert!(!all.grow(c, 2.0));
        assert_eq!(all.cracks.len(), 1);
        assert_eq!(all.cracks[0].depth, 0.6);
    }

    #[test]
    fn strokes_stay_on_the_object() {
        let beam = Vec3::new(1.0, 0.1, 0.05);
        for texture in [Texture::Rough, Texture::Clean, Texture::Fibrous] {
            for (kind, half) in [
                (CrackKind::Line, beam),
                (CrackKind::Star, Vec3::new(0.6, 0.003, 0.4)),
            ] {
                let all = strokes(&crack(kind), half, texture);
                assert!(all.len() >= 3);
                for p in all.iter().flat_map(|s| &s.points) {
                    assert!((p.abs() - half).max_element() < 1e-4, "{p} {half}");
                }
            }
        }
        // La poutre se fissure par le bas, à quarante pour cent de sa hauteur.
        let all = strokes(&crack(CrackKind::Line), beam, Texture::Rough);
        let top = all
            .iter()
            .flat_map(|s| &s.points)
            .map(|p| p.y)
            .fold(f32::MIN, f32::max);
        assert!((top - (-0.1 + 0.08)).abs() < 1e-4, "{top}");
    }
}
