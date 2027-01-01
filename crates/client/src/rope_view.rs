//! Cordes, câbles, chaînes et ponts suspendus à l'écran (phase 205).
//!
//! Le serveur envoie la forme de chaque corde quand elle a bougé ([`RopeLine`]). Ici, elle est
//! lissée entre deux envois, arrondie, puis couverte de morceaux toronnés ou de maillons quand on la
//! voit de près. Une corde immobile garde ses morceaux d'une image à l'autre.

use std::collections::HashMap;

use glam::{DVec3, Mat3, Mat4, Vec3};
use se_ecs::change_detection::{DetectChanges, Ref, Tick};
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{RopeKind, RopeLine, Transform3d};
use se_render::{
    CABLE_LAY, InstanceList, LINK_PITCH, MaterialOverride, ModelId, ModelInstance, ROPE_LAY,
};

/// Une corde est toronnée tant qu'on la voit de moins loin que cela, en diamètres.
const CLOSE: f32 = 260.0;
/// Morceaux d'une même corde au plus.
const MOST: usize = 3000;
/// Durée (s) la plus longue d'un passage d'une forme à la suivante.
const GLIDE: f64 = 0.2;

/// Modèles des morceaux.
#[derive(Clone, Copy)]
pub(crate) struct Pieces {
    pub rope: ModelId,
    pub cable: ModelId,
    pub cord: ModelId,
    pub link: ModelId,
}

struct Kept {
    seen: Tick,
    /// Morceaux de la forme d'avant et de la dernière reçue, depuis la place de l'entité.
    from: Vec<Vec<Vec3>>,
    to: Vec<Vec<Vec3>>,
    since: f64,
    lasts: f64,
    /// Ce qui a servi à dessiner : place, finesse et avancement.
    key: Option<(Vec3, Vec<bool>, f32)>,
    drawn: Vec<ModelInstance>,
}

/// Cordes de l'image précédente.
#[derive(Default)]
pub(crate) struct RopeViews {
    kept: HashMap<Entity, Kept>,
    round: u64,
}

pub(crate) fn any(world: &mut World) -> bool {
    let mut query = world.query::<&RopeLine>();
    query.iter(world).next().is_some()
}

fn look(kind: RopeKind) -> MaterialOverride {
    let (color, metallic, roughness) = match kind {
        RopeKind::Twine => ([0.62, 0.55, 0.4], 0.0, 0.85),
        RopeKind::Rope => ([0.4, 0.28, 0.15], 0.0, 0.95),
        RopeKind::Polyester => ([0.7, 0.7, 0.66], 0.0, 0.7),
        RopeKind::SteelCable => ([0.5, 0.5, 0.51], 1.0, 0.42),
        RopeKind::Chain => ([0.46, 0.46, 0.47], 1.0, 0.38),
        RopeKind::Bungee => ([0.02, 0.025, 0.07], 0.0, 0.8),
        RopeKind::Hose => ([0.03, 0.11, 0.04], 0.0, 0.45),
    };
    let [r, g, b] = color;
    MaterialOverride {
        base_color: [r, g, b, 1.0],
        metallic,
        roughness,
        ..MaterialOverride::default()
    }
}

fn length(points: &[Vec3]) -> f32 {
    points.windows(2).map(|p| p[0].distance(p[1])).sum()
}

/// `points` tels qu'ils étaient sur `before`, à la même part de la longueur.
fn blend(before: &[Vec3], points: &[Vec3], share: f32) -> Vec<Vec3> {
    let ratio = length(before) / length(points).max(1e-6);
    let (mut arc, mut i, mut start) = (0.0, 0, 0.0);
    points
        .iter()
        .enumerate()
        .map(|(k, p)| {
            if k > 0 {
                arc += points[k - 1].distance(*p) * ratio;
            }
            while i + 2 < before.len() && start + before[i].distance(before[i + 1]) < arc {
                start += before[i].distance(before[i + 1]);
                i += 1;
            }
            let step = before[i].distance(before[i + 1]).max(1e-6);
            let old = before[i].lerp(before[i + 1], ((arc - start) / step).clamp(0.0, 1.0));
            old.lerp(*p, share)
        })
        .collect()
}

/// Arrondit une ligne brisée : elle passe par ses points, et se subdivise là où elle tourne.
fn round(points: &[Vec3]) -> Vec<Vec3> {
    let last = points.len() - 1;
    let way = |i: usize| (points[i + 1] - points[i]).normalize_or_zero();
    let tangent = |i: usize| {
        if i == 0 || i == last {
            return way(i.min(last - 1));
        }
        // Pondérée par la longueur du brin d'en face : un petit brin sait mieux où va la courbe.
        let (a, b) = (
            points[i - 1].distance(points[i]),
            points[i].distance(points[i + 1]),
        );
        (way(i - 1) * b + way(i) * a).normalize_or(way(i))
    };
    let mut out = vec![points[0]];
    for i in 0..last {
        let (p, q) = (points[i], points[i + 1]);
        let (u, v) = (tangent(i), tangent(i + 1));
        let turn = u.angle_between(v).max(2.0 * u.angle_between(way(i)));
        // Un angle vif est un vrai coin (nœud, crochet, arête) : pas de courbe au-delà.
        if turn.is_finite() && turn < 2.2 {
            let n = (turn / 0.09).ceil().clamp(1.0, 12.0) as usize;
            let h = p.distance(q);
            for k in 1..n {
                let t = k as f32 / n as f32;
                let (t2, t3) = (t * t, t * t * t);
                out.push(
                    p * (2.0 * t3 - 3.0 * t2 + 1.0)
                        + u * (h * (t3 - 2.0 * t2 + t))
                        + q * (3.0 * t2 - 2.0 * t3)
                        + v * (h * (t3 - t2)),
                );
            }
        }
        out.push(q);
    }
    out
}

/// Repère d'un morceau : X le long de la corde, tourné le moins possible depuis `side`.
fn frame(along: Vec3, side: Vec3) -> (Mat3, Vec3) {
    let flat = side - along * side.dot(along);
    // Presque parallèle à la corde, `side` n'en garde que des arrondis : tout autre axe fera mieux.
    let y = if flat.length_squared() > 1e-4 {
        flat.normalize()
    } else {
        along.any_orthonormal_vector()
    };
    (Mat3::from_cols(along, y, along.cross(y)), y)
}

/// Un morceau tous les `step` mètres de `line`, chacun étiré entre ses deux bouts.
fn cover(line: &[Vec3], step: f32, mut place: impl FnMut(usize, Vec3, Vec3, Vec3) -> bool) -> bool {
    let total = length(line);
    let count = (total / step).round().max(1.0);
    let step = total / count;
    let mut side = Vec3::Y;
    let (mut from, mut left, mut n) = (line[0], step, 0);
    for p in line.windows(2) {
        let (mut a, b) = (p[0], p[1]);
        loop {
            let gap = a.distance(b);
            if gap < left - 1e-5 {
                left -= gap;
                break;
            }
            let to = a.lerp(b, (left / gap.max(1e-9)).min(1.0));
            let along = (to - from).normalize_or(Vec3::X);
            side = frame(along, side).1;
            if !place(n, from, to, side) {
                return false;
            }
            (a, from, left) = (to, to, step);
            n += 1;
        }
    }
    true
}

struct Brush<'a> {
    models: &'a Pieces,
    look: MaterialOverride,
    kind: RopeKind,
    out: Vec<ModelInstance>,
}

impl Brush<'_> {
    fn put(&mut self, model: ModelId, turn: Mat3, scale: Vec3, middle: Vec3) {
        let turn = Mat3::from_cols(
            turn.x_axis * scale.x,
            turn.y_axis * scale.y,
            turn.z_axis * scale.z,
        );
        self.out.push(ModelInstance {
            material: Some(self.look),
            ..ModelInstance::new(
                model,
                Mat4::from_translation(middle) * Mat4::from_mat3(turn),
            )
        });
    }

    fn piece(&mut self, points: &[Vec3], width: f32, near: bool) {
        let line = round(points);
        let chain = self.kind == RopeKind::Chain;
        let (model, lay) = match self.kind {
            RopeKind::SteelCable => (self.models.cable, CABLE_LAY),
            RopeKind::Chain => (self.models.link, LINK_PITCH),
            RopeKind::Twine | RopeKind::Rope | RopeKind::Polyester => (self.models.rope, ROPE_LAY),
            RopeKind::Bungee | RopeKind::Hose => (self.models.cord, 0.0),
        };
        let step = lay * width;
        if near && lay > 0.0 && length(&line) / step < MOST as f32 {
            let done = self.out.len();
            let fits = cover(&line, step, |n, a, b, side| {
                let (turn, _) = frame((b - a).normalize_or(Vec3::X), side);
                if chain {
                    // Un maillon sur deux est tourné d'un quart de tour.
                    let turn = if n % 2 == 0 {
                        turn
                    } else {
                        Mat3::from_cols(turn.x_axis, turn.z_axis, -turn.y_axis)
                    };
                    self.put(model, turn, Vec3::splat(width), a.midpoint(b));
                } else {
                    // Un rien de recouvrement ferme les plis.
                    let along = a.distance(b) / lay * 1.01;
                    self.put(model, turn, Vec3::new(along, width, width), a.midpoint(b));
                }
                self.out.len() - done < MOST
            });
            if fits {
                return;
            }
            self.out.truncate(done);
        }
        // De loin : un cordon lisse, d'un bout à l'autre de chaque trait.
        let width = if chain { 2.2 * width } else { width };
        let mut side = Vec3::Y;
        for p in line.windows(2) {
            let along = p[1] - p[0];
            let (turn, next) = frame(along.normalize_or(Vec3::X), side);
            side = next;
            let size = Vec3::new(along.length() + 0.1 * width, width, width);
            self.put(self.models.cord, turn, size, p[0].midpoint(p[1]));
        }
    }
}

/// Distance de `eye` à une ligne brisée.
fn away(points: &[Vec3], eye: Vec3) -> f32 {
    points
        .windows(2)
        .map(|p| {
            let along = p[1] - p[0];
            let t = (eye - p[0]).dot(along) / along.length_squared().max(1e-9);
            eye.distance(p[0] + along * t.clamp(0.0, 1.0))
        })
        .fold(f32::MAX, f32::min)
}

impl RopeViews {
    /// Morceaux de toutes les cordes, mesurés depuis `origin` comme l'œil. `now` : instant montré.
    pub(crate) fn draw(
        &mut self,
        world: &mut World,
        (eye, origin): (Vec3, DVec3),
        now: f64,
        models: Pieces,
        out: &mut InstanceList,
    ) {
        self.round += 1;
        let mut query = world.query::<(Entity, Ref<RopeLine>, &Transform3d)>();
        let mut here = 0;
        for (entity, line, t) in query.iter(world) {
            here += 1;
            let place = t.seen_from(origin).translation;
            let seen = line.last_changed();
            let old = self.kept.get_mut(&entity).filter(|k| k.seen == seen);
            let kept = if let Some(kept) = old {
                kept
            } else {
                let to = line.points();
                let previous = self.kept.remove(&entity);
                let lasts = previous
                    .as_ref()
                    .map_or(0.0, |k| (now - k.since).clamp(0.0, GLIDE));
                let from = previous
                    .map(|k| k.shape(now))
                    .filter(|f| f.len() == to.len())
                    .unwrap_or_else(|| to.clone());
                let new = Kept {
                    seen,
                    from,
                    to,
                    since: now,
                    lasts,
                    key: None,
                    drawn: Vec::new(),
                };
                self.kept.entry(entity).insert_entry(new).into_mut()
            };
            let width = |i: usize| line.widths.get(i).copied().unwrap_or(line.diameter);
            let share = kept.share(now);
            let was = kept.key.as_ref();
            let near: Vec<bool> = (kept.to.iter().enumerate())
                .map(|(i, p)| {
                    // Un peu de jeu : à la limite, la corde ne change pas d'aspect sans cesse.
                    let before = was.and_then(|k| k.1.get(i)).copied().unwrap_or(false);
                    let reach = CLOSE * width(i) * if before { 1.1 } else { 1.0 };
                    away(p, eye - place) < reach
                })
                .collect();
            let key = (place, near, share);
            if kept.key.as_ref() != Some(&key) {
                let mut brush = Brush {
                    models: &models,
                    look: look(line.kind),
                    kind: line.kind,
                    out: std::mem::take(&mut kept.drawn),
                };
                brush.out.clear();
                for (i, points) in kept.shape(now).iter().enumerate() {
                    let points: Vec<Vec3> = points.iter().map(|p| *p + place).collect();
                    brush.piece(&points, width(i).max(1e-4), key.1[i]);
                }
                kept.drawn = brush.out;
                kept.key = Some(key);
            }
            out.extend(kept.drawn.iter().cloned());
        }
        if self.kept.len() > here {
            self.kept.retain(|e, _| world.get::<RopeLine>(*e).is_some());
        }
    }
}

impl Kept {
    fn share(&self, now: f64) -> f32 {
        if self.lasts <= 0.0 {
            1.0
        } else {
            ((now - self.since) / self.lasts).clamp(0.0, 1.0) as f32
        }
    }

    /// Forme montrée à l'instant `now`.
    fn shape(&self, now: f64) -> Vec<Vec<Vec3>> {
        let share = self.share(now);
        if share >= 1.0 {
            return self.to.clone();
        }
        self.from
            .iter()
            .zip(&self.to)
            .map(|(a, b)| blend(a, b, share))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rope_is_covered_from_end_to_end() {
        let bow: Vec<Vec3> = (0..=8)
            .map(|i| {
                let x = i as f32 - 4.0;
                Vec3::new(x, 0.1 * x * x, 0.0)
            })
            .collect();
        let line = round(&bow);
        assert!(line.len() > 12);
        let mut ends = Vec::new();
        assert!(cover(&line, 0.07, |_, a, b, side| {
            assert!(side.dot(b - a).abs() < 1e-3);
            ends.push((a, b));
            true
        }));
        assert!(ends[0].0.distance(bow[0]) < 1e-4);
        assert!(ends[ends.len() - 1].1.distance(bow[8]) < 0.01);
        assert!(ends.windows(2).all(|w| w[0].1 == w[1].0));
    }

    /// Une corde qui pend droit : ses morceaux gardent leur épaisseur.
    #[test]
    fn a_plumb_rope_keeps_its_thickness() {
        for along in [
            Vec3::NEG_Y,
            Vec3::new(1e-4, -1.0, 2e-4).normalize(),
            Vec3::X,
        ] {
            let (turn, _) = frame(along, Vec3::Y);
            assert!((turn.determinant() - 1.0).abs() < 1e-3, "{along}");
        }
    }

    #[test]
    fn a_shape_glides_to_the_next() {
        let a = [Vec3::ZERO, Vec3::X, Vec3::X * 2.0];
        let b = [Vec3::Y, Vec3::new(2.0, 1.0, 0.0)];
        let half = blend(&a, &b, 0.5);
        assert!(half[0].distance(Vec3::Y * 0.5) < 1e-5);
        assert!(half[1].distance(Vec3::new(2.0, 0.5, 0.0)) < 1e-5);
    }
}
