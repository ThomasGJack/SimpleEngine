//! Poser une pièce au bon endroit : contre une autre, ou à sa place quand elle change de taille.

use std::collections::{BTreeMap, VecDeque};

use glam::{DMat3, DQuat, DVec3};
use se_ecs::{EntityId, LinkKind, PartKind};

use crate::build::{Loose, Piece, Plant};
use crate::contact::{Place, is_toothed, touch};
use crate::machine::is_source;

/// Place d'une pièce posée contre une autre, et le lien à ajouter (aucun : ses dents suffisent).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Beside {
    /// Centre (monde, m).
    pub at: DVec3,
    /// Orientation.
    pub turn: DQuat,
    /// Lien vers l'autre pièce.
    pub by: Option<LinkKind>,
}

impl Beside {
    /// Repère de la pièce posée.
    #[must_use]
    pub fn place(&self) -> Place {
        Place {
            at: self.at,
            axis: self.turn * DVec3::Z,
            along: self.turn * DVec3::X,
        }
    }
}

fn turn_of(axis: DVec3, along: DVec3) -> DQuat {
    let z = axis.normalize_or(DVec3::Z);
    let x = (along - z * along.dot(z)).normalize_or(z.any_orthonormal_vector());
    DQuat::from_mat3(&DMat3::from_cols(x, z.cross(x), z))
}

/// Demi-longueur d'une pièce le long de son axe (m).
fn half_width(part: &PartKind) -> f64 {
    let r = f64::from(part.reach());
    0.5 * f64::from(match *part {
        PartKind::Gear { width, .. }
        | PartKind::Wheel { width, .. }
        | PartKind::WaterWheel { width, .. }
        | PartKind::Flywheel { width, .. }
        | PartKind::Drum { width, .. } => width,
        PartKind::Shaft { length, .. } => length,
        PartKind::Planetary { module, .. } => 6.0 * module,
        PartKind::Worm { module, radius, .. } => (12.0 * module).max(2.0 * radius),
        PartKind::Screw { pitch, .. } => 24.0 * pitch,
        PartKind::Sprocket { pitch, .. } => pitch,
        PartKind::Pump { .. } => 0.12,
        PartKind::Spring { .. } => 0.06,
        PartKind::Tool { .. } | PartKind::Ratchet { .. } | PartKind::Brake { .. } => {
            return 0.3 * r;
        }
        PartKind::Motor { .. } | PartKind::Engine { .. } => return 1.4 * r,
        _ => return (0.3 * r).min(0.1),
    })
}

/// Le lien le plus naturel entre deux pièces ; `None` : leurs dents se prennent d'elles-mêmes.
#[must_use]
pub fn usual_link(part: &PartKind, to: &PartKind) -> Option<LinkKind> {
    use PartKind as K;
    match (part, to) {
        (K::Worm { .. }, K::Gear { .. })
        | (K::Gear { .. }, K::Worm { .. } | K::Rack { .. } | K::Gear { .. })
        | (K::Rack { .. }, K::Gear { .. }) => None,
        (K::Wheel { .. }, K::Wheel { .. }) => Some(LinkKind::Belt),
        (K::Sprocket { .. }, K::Sprocket { .. }) => Some(LinkKind::Chain),
        (K::Slider { .. }, K::Crank { .. }) | (K::Crank { .. }, K::Slider { .. }) => {
            Some(LinkKind::Rod)
        }
        (K::Slider { .. }, K::Cam { .. }) | (K::Cam { .. }, K::Slider { .. }) => {
            Some(LinkKind::Cam)
        }
        (K::Slider { .. }, K::Screw { .. }) | (K::Screw { .. }, K::Slider { .. }) => {
            Some(LinkKind::Nut)
        }
        (K::Valve { .. }, K::Pump { .. } | K::Cylinder { .. })
        | (K::Pump { .. }, K::Valve { .. } | K::Cylinder { .. })
        | (K::Cylinder { .. }, K::Pump { .. } | K::Valve { .. }) => Some(LinkKind::Hose),
        _ => Some(LinkKind::Shaft),
    }
}

/// Pose `part` contre la pièce `to`, du côté `toward` (monde). `by` impose le lien.
///
/// # Errors
/// Ces deux pièces ne vont pas ensemble : le message dit pourquoi.
pub fn beside(
    part: &PartKind,
    (to, place): (&PartKind, &Place),
    by: Option<LinkKind>,
    toward: DVec3,
) -> Result<Beside, String> {
    let by = match by {
        Some(LinkKind::Mesh) => None,
        Some(by) => Some(by),
        None => usual_link(part, to),
    };
    let axis = place.axis;
    let flat = toward - axis * toward.dot(axis);
    let out = flat.normalize_or(place.along);
    let (own, other) = (f64::from(part.pitch_radius()), f64::from(to.pitch_radius()));
    let same = turn_of(axis, place.along);
    let at = |at: DVec3, turn: DQuat| Ok(Beside { at, turn, by });
    match by {
        None => {
            let teeth = |p: &PartKind| match p {
                PartKind::Gear { module, .. }
                | PartKind::Worm { module, .. }
                | PartKind::Rack { module, .. } => Some(*module),
                _ => None,
            };
            let (Some(a), Some(b)) = (teeth(part), teeth(to)) else {
                return Err(format!(
                    "{} et {} n'ont pas de dents qui se prennent",
                    part.label(),
                    to.label()
                ));
            };
            if (a - b).abs() > 0.01 * b {
                return Err(format!(
                    "leurs dents n'ont pas la même taille : module {a} m et {b} m ; donner le \
                     module {b} à la nouvelle pièce"
                ));
            }
            match (part, to) {
                (
                    PartKind::Gear { bevel, ring, .. },
                    PartKind::Gear {
                        bevel: cone,
                        ring: around,
                        ..
                    },
                ) if *bevel == 0.0 && *cone == 0.0 => {
                    if *ring && *around {
                        return Err("deux couronnes ne s'engrènent pas l'une dans l'autre".into());
                    }
                    let far = if *ring || *around {
                        (own - other).abs()
                    } else {
                        own + other
                    };
                    at(place.at + out * far, same)
                }
                (PartKind::Gear { bevel, .. }, PartKind::Gear { bevel: cone, .. }) => {
                    if *bevel == 0.0 || *cone == 0.0 {
                        return Err(
                            "un engrenage conique ne va qu'avec un autre engrenage conique (bevel)"
                                .into(),
                        );
                    }
                    let [a, b] = [*cone, *bevel].map(|x| f64::from(x).to_radians());
                    let apex = place.at + axis * (other / a.tan());
                    // Les deux roues se touchent du côté opposé à la direction de l'axe mené.
                    let (sin, cos) = (a + b).sin_cos();
                    let way = axis * cos - out * sin;
                    at(apex - way * (own / b.tan()), turn_of(way, axis))
                }
                (PartKind::Worm { .. }, PartKind::Gear { .. })
                | (PartKind::Gear { .. }, PartKind::Worm { .. }) => at(
                    place.at + out * (own + other),
                    turn_of(axis.cross(out), out),
                ),
                (PartKind::Rack { .. }, PartKind::Gear { .. }) => {
                    // Ses dents regardent la roue.
                    at(place.at + out * other, turn_of(axis, axis.cross(out)))
                }
                (PartKind::Gear { .. }, PartKind::Rack { .. }) => {
                    at(place.at + axis.cross(place.along) * own, same)
                }
                _ => Err(format!(
                    "{} et {} ne s'engrènent pas",
                    part.label(),
                    to.label()
                )),
            }
        }
        Some(LinkKind::Shaft) if to.slides() => at(place.at, same),
        Some(LinkKind::Shaft) => {
            let side = if toward.dot(axis) < 0.0 { -1.0 } else { 1.0 };
            let far = half_width(part) + half_width(to) + 0.03;
            at(place.at + axis * side * far, same)
        }
        Some(LinkKind::Belt | LinkKind::CrossedBelt | LinkKind::Chain) => {
            let (r, s) = (f64::from(part.reach()), f64::from(to.reach()));
            let far = flat.length().max(1.3 * (r + s) + 0.05);
            at(place.at + out * far, same)
        }
        Some(LinkKind::Rod) => match (part, to) {
            (PartKind::Slider { .. }, PartKind::Crank { rod, .. }) => {
                at(place.at + out * f64::from(*rod), turn_of(axis, out))
            }
            (PartKind::Crank { rod, .. }, _) => at(place.at - place.along * f64::from(*rod), same),
            _ => Err("une bielle va d'un vilebrequin (crank) à un coulisseau (slider)".into()),
        },
        Some(LinkKind::Cam) => match (part, to) {
            (PartKind::Slider { stroke, .. }, PartKind::Cam { radius, .. }) => {
                let far = f64::from(radius + 0.22 * stroke);
                at(place.at + out * far, turn_of(axis, out))
            }
            (PartKind::Cam { radius, .. }, PartKind::Slider { stroke, .. }) => at(
                place.at - place.along * f64::from(radius + 0.22 * stroke),
                same,
            ),
            _ => Err("une came (cam) pousse un coulisseau (slider)".into()),
        },
        Some(LinkKind::Nut) => at(place.at, turn_of(place.along, axis)),
        Some(LinkKind::Hose) => at(place.at + out * flat.length().max(0.6), same),
        Some(LinkKind::Mesh) => Err("denture sans dents".into()),
    }
}

/// Rangs des pièces reliées deux à deux ; `true` : par leurs dents.
fn ties(pieces: &[Piece]) -> Vec<(usize, usize, bool)> {
    let of: BTreeMap<EntityId, usize> = (pieces.iter().enumerate())
        .map(|(i, p)| (p.id, i))
        .collect();
    let mut out: Vec<(usize, usize, bool)> = (pieces.iter().enumerate())
        .flat_map(|(i, p)| {
            let of = &of;
            (p.spec.links.iter())
                .filter(|l| l.by != LinkKind::Mesh)
                .filter_map(move |l| Some((i, *of.get(&l.to)?, false)))
        })
        .collect();
    let toothed: Vec<usize> = (0..pieces.len())
        .filter(|i| is_toothed(&pieces[*i].spec.part))
        .collect();
    for (k, i) in toothed.iter().enumerate() {
        for j in &toothed[k + 1..] {
            if meets(&pieces[*i], &pieces[*j]) {
                out.push((*i, *j, true));
            }
        }
    }
    out
}

fn meets(a: &Piece, b: &Piece) -> bool {
    let (Some(x), Some(y)) = (a.place, b.place) else {
        return false;
    };
    [(a, x, b, y), (b, y, a, x)]
        .iter()
        .any(|(a, x, b, y)| touch((&a.spec.part, x), (&b.spec.part, y)).is_some())
}

/// Remplace la pièce `id` par `part` : ses voisines, et tout ce qu'elles portent, s'écartent ou se
/// rapprochent pour que les dents se prennent encore. La première source ne bouge pas. Rend les
/// déplacements (monde, m).
#[must_use]
pub fn resize(pieces: &[Piece], id: EntityId, part: &PartKind) -> Vec<(EntityId, DVec3)> {
    let Some(i) = pieces.iter().position(|p| p.id == id) else {
        return Vec::new();
    };
    let ties = ties(pieces);
    let mut shift: Vec<Option<DVec3>> = vec![None; pieces.len()];
    // Le côté de la source reste en place.
    let near = |from: usize| {
        let mut seen = vec![false; pieces.len()];
        let mut list = VecDeque::from([from]);
        seen[from] = true;
        while let Some(k) = list.pop_front() {
            for (a, b, _) in &ties {
                for (x, y) in [(*a, *b), (*b, *a)] {
                    if x == k && !seen[y] {
                        seen[y] = true;
                        list.push_back(y);
                    }
                }
            }
        }
        seen
    };
    let mine = near(i);
    let root = (0..pieces.len())
        .find(|k| mine[*k] && is_source(&pieces[*k].spec.part))
        .unwrap_or(i);
    shift[root] = Some(DVec3::ZERO);
    let mut list = VecDeque::from([root]);
    while let Some(k) = list.pop_front() {
        for (a, b, teeth) in &ties {
            for (x, y) in [(*a, *b), (*b, *a)] {
                if x != k || shift[y].is_some() {
                    continue;
                }
                let gap = if *teeth && (x == i || y == i) {
                    let other = if x == i { y } else { x };
                    let grown = growth(&pieces[i], part, &pieces[other]);
                    if x == i { grown } else { -grown }
                } else {
                    DVec3::ZERO
                };
                shift[y] = shift[k].map(|s| s + gap);
                list.push_back(y);
            }
        }
    }
    (pieces.iter().zip(shift))
        .filter_map(|(p, s)| Some((p.id, s?)))
        .filter(|(_, s)| s.length_squared() > 1e-14)
        .collect()
}

/// Écart de plus entre `piece`, devenue `part`, et sa voisine.
fn growth(piece: &Piece, part: &PartKind, other: &Piece) -> DVec3 {
    let (Some(x), Some(y)) = (piece.place, other.place) else {
        return DVec3::ZERO;
    };
    let between = y.at - x.at;
    let aside = x.axis * between.dot(x.axis);
    let want = beside(&other.spec.part, (part, &x), Some(LinkKind::Mesh), between);
    match want {
        // Une roue peut dépasser l'autre sur le côté : on garde ce décalage.
        Ok(want) => want.at + aside - y.at,
        Err(_) => DVec3::ZERO,
    }
}

/// Rapproche ou écarte les pièces mal posées, chacune avec ce qu'elle a sur son arbre. Rend les
/// déplacements (monde, m) ; vide si rien ne se corrige ainsi.
#[must_use]
pub fn settle(mut pieces: Vec<Piece>) -> Vec<(EntityId, DVec3)> {
    let old: BTreeMap<EntityId, Option<DVec3>> = (pieces.iter())
        .map(|p| (p.id, p.place.map(|p| p.at)))
        .collect();
    for _ in 0..2 * pieces.len() {
        let plant = Plant::build(pieces.clone(), &Loose::new());
        let Some((id, fix)) = plant
            .faults
            .iter()
            .find_map(|f| Some((*f.parts.last()?, f.fix?)))
        else {
            break;
        };
        // Les pièces du même arbre suivent.
        let mut group = vec![id];
        let mut k = 0;
        while k < group.len() {
            for p in &pieces {
                for l in p.spec.links.iter().filter(|l| l.by == LinkKind::Shaft) {
                    for (x, y) in [(p.id, l.to), (l.to, p.id)] {
                        if x == group[k] && !group.contains(&y) {
                            group.push(y);
                        }
                    }
                }
            }
            k += 1;
        }
        for p in &mut pieces {
            if group.contains(&p.id)
                && let Some(place) = &mut p.place
            {
                place.at += fix;
            }
        }
    }
    pieces
        .iter()
        .filter_map(|p| {
            let moved = p.place?.at - (*old.get(&p.id)?)?;
            (moved.length_squared() > 1e-14).then_some((p.id, moved))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use se_ecs::MachinePart;

    use super::*;

    fn part(json: &str) -> PartKind {
        serde_json::from_str(json).unwrap()
    }

    const HUB: Place = Place {
        at: DVec3::new(1.0, 2.0, 3.0),
        axis: DVec3::Z,
        along: DVec3::X,
    };

    #[test]
    fn a_part_lands_where_its_teeth_meet() {
        let pairs = [
            (
                r#"{"gear":{"teeth":12,"module":0.01,"width":0.05}}"#,
                r#"{"gear":{"teeth":36,"module":0.01,"width":0.05}}"#,
            ),
            (
                r#"{"gear":{"teeth":12,"module":0.01,"width":0.05}}"#,
                r#"{"gear":{"teeth":60,"module":0.01,"width":0.05,"ring":true}}"#,
            ),
            (
                r#"{"gear":{"teeth":20,"module":0.01,"width":0.03,"bevel":45}}"#,
                r#"{"gear":{"teeth":20,"module":0.01,"width":0.03,"bevel":45}}"#,
            ),
            (
                r#"{"gear":{"teeth":10,"module":0.01,"width":0.03,"bevel":26.565}}"#,
                r#"{"gear":{"teeth":20,"module":0.01,"width":0.03,"bevel":63.435}}"#,
            ),
            (
                r#"{"worm":{"starts":1,"module":0.01,"radius":0.05}}"#,
                r#"{"gear":{"teeth":40,"module":0.01,"width":0.05}}"#,
            ),
            (
                r#"{"rack":{"teeth":30,"module":0.01}}"#,
                r#"{"gear":{"teeth":20,"module":0.01,"width":0.05}}"#,
            ),
        ];
        for (a, b) in pairs {
            for (own, to) in [(part(a), part(b)), (part(b), part(a))] {
                for toward in [DVec3::X, DVec3::Y, DVec3::new(-1.0, 0.4, 0.0)] {
                    let put = beside(&own, (&to, &HUB), None, toward).unwrap();
                    let place = put.place();
                    let c = touch((&own, &place), (&to, &HUB))
                        .or_else(|| touch((&to, &HUB), (&own, &place)))
                        .unwrap_or_else(|| panic!("{a} {b} {toward}"));
                    assert!(c.gap.abs() < 1e-6 && put.by.is_none(), "{a} {b} {c:?}");
                }
            }
        }
        let big = part(r#"{"gear":{"teeth":12,"module":0.02,"width":0.05}}"#);
        let text = beside(&big, (&part(pairs[0].0), &HUB), None, DVec3::X).unwrap_err();
        assert!(text.contains("module"), "{text}");
    }

    fn piece(id: u64, json: &str, x: f64, links: &[(u64, LinkKind)]) -> Piece {
        let mut spec = MachinePart::new(part(json));
        for (to, by) in links {
            spec = spec.linked(EntityId(*to), *by);
        }
        let mut p = Piece::new(id, spec);
        p.place = Some(Place {
            at: DVec3::X * x,
            ..HUB
        });
        p
    }

    #[test]
    fn a_bigger_wheel_pushes_what_follows_it() {
        let wheel =
            |teeth: u32| format!(r#"{{"gear":{{"teeth":{teeth},"module":0.01,"width":0.05}}}}"#);
        let mut list = vec![
            piece(1, r#"{"motor":{"watts":100,"rpm":100}}"#, 0.0, &[]),
            piece(2, &wheel(12), 0.0, &[(1, LinkKind::Shaft)]),
            piece(3, &wheel(36), 0.24, &[]),
            piece(4, &wheel(60), 0.72, &[]),
            piece(
                5,
                r#"{"flywheel":{"radius":0.1,"width":0.1}}"#,
                0.72,
                &[(4, LinkKind::Shaft)],
            ),
        ];
        let new = part(&wheel(48));
        let moves = resize(&list, EntityId(3), &new);
        let of = |id: u64| (moves.iter().find(|(i, _)| i.0 == id)).map_or(0.0, |(_, d)| d.x);
        assert!(of(1) == 0.0 && of(2) == 0.0);
        assert!(
            (of(3) - 0.06).abs() < 1e-6 && (of(4) - 0.12).abs() < 1e-6,
            "{moves:?}"
        );
        assert!((of(5) - 0.12).abs() < 1e-6);
        // Tout se tient encore.
        for p in &mut list {
            let d = of(p.id.0);
            if let Some(place) = &mut p.place {
                place.at.x += d;
            }
        }
        list[2].spec.part = new;
        let plant = Plant::build(list.clone(), &Loose::new());
        assert!(plant.faults.is_empty() && plant.machines.len() == 1);
        // Une roue posée un peu à côté se cale, son volant avec elle.
        for k in [3, 4] {
            if let Some(place) = &mut list[k].place {
                place.at.x += 0.015;
            }
        }
        let moves = settle(list);
        assert_eq!(moves.len(), 2, "{moves:?}");
        assert!((moves[0].1.x + 0.015).abs() < 1e-6);
    }
}
