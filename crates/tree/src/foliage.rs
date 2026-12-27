//! Feuillage : l'image d'un rameau, posée au bout des branches ; les palmes, feuille à feuille.

use glam::{Vec2, Vec3};

use crate::bark::srgb;
use crate::grow::Growth;
use crate::math::{Dice, PI, TAU, across, cos, exp, mix, pow, scramble, sin, smooth, turn, unit};
use crate::mesh::{Detail, Part, Picture, Vertex};
use crate::recipe::Season;
use crate::species::{Habit, Leaf, TreeKind};

/// Côté d'un rameau dans l'image (pixels) ; l'image en contient quatre.
const CELL: usize = 512;
/// Rameaux au plus dans la version légère.
const CLUMPS: usize = 900;
/// Touffes au plus des arbres les plus proches d'une forêt : plus petites, elles ne ressemblent
/// plus à du papier découpé.
const STAND_CLUMPS: usize = 8_000;

/// Un rameau à poser.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Card {
    /// Attache.
    pub base: Vec3,
    /// Vers le bout.
    pub along: Vec3,
    /// Dessus.
    pub up: Vec3,
    /// Longueur (m) ; aussi large que long.
    pub length: f32,
    /// Case de l'image, 0 à 3.
    pub cell: usize,
    /// Teinte.
    pub tint: [f32; 3],
    /// Articulation.
    pub joint: u32,
}

/// Part des feuilles encore là, et part de celles qui ont tourné.
fn calendar(growth: &Growth) -> (f32, f32) {
    let ill = 1.0 - growth.recipe.health;
    if growth.kind.evergreen {
        return (1.0, 0.45 * ill * ill);
    }
    match growth.recipe.season {
        Season::Spring => (0.92, 0.0),
        Season::Summer => (1.0, 0.35 * ill),
        Season::Autumn => (0.72, 0.85),
        Season::Winter => (0.0, 1.0),
    }
}

/// Rameaux de l'arbre.
fn cards(growth: &Growth, joints: &[u32]) -> Vec<Card> {
    let kind = growth.kind;
    let (kept, _) = calendar(growth);
    let mut dice = Dice::new(growth.recipe.seed, 20);
    let mut out = Vec::new();
    let [base, radius] = growth.crown;
    let axis = |y: f32| Vec3::new(0.0, y, 0.0);
    let young = if growth.recipe.season == Season::Spring {
        0.8
    } else {
        1.0
    };
    // Un tout petit arbre a de petits rameaux.
    let size = kind.sprig * smooth(-1.5, 7.0, growth.height) * young;
    for (n, node) in growth.nodes.iter().enumerate().skip(1) {
        for k in 0..node.sprigs {
            let roll = dice.next();
            let noise = dice.direction();
            let (spin, tone, warm) = (dice.around(), dice.around(), dice.around());
            let long = size * dice.range(0.82, 1.18);
            let cell = (dice.next() * 4.0) as usize % 4;
            if roll >= kept || !growth.cut.shows(n as u32) {
                continue;
            }
            let from = growth.nodes[node.parent as usize].at;
            let way = unit(node.at - from, Vec3::Y);
            let outward = unit(node.at - axis(node.at.y), way);
            let (along, up) = match kind.leaf {
                Leaf::Comb | Leaf::Brush => {
                    let along = unit(way + noise * 0.16, way);
                    (
                        along,
                        unit(Vec3::Y + noise * 0.22 + outward * 0.15, Vec3::Y),
                    )
                }
                Leaf::Tuft => {
                    let along = unit(way * 0.7 + Vec3::Y * 0.45 + noise * 0.55, way);
                    (along, unit(outward + noise * 0.8 + Vec3::Y * 0.4, Vec3::Y))
                }
                _ => {
                    let spread = if k == 0 { 0.45 } else { 1.0 };
                    let hang = if kind.tip < -0.3 { -0.55 } else { 0.05 };
                    let along = unit(way + outward * 0.35 + noise * spread + Vec3::Y * hang, way);
                    (
                        along,
                        unit(Vec3::Y * 0.8 + outward * 0.55 + noise * 0.6, Vec3::Y),
                    )
                }
            };
            let up = unit(up - along * up.dot(along), across(along));
            let up = turn(up, along, spin * 0.5);
            // Le cœur de la couronne reçoit moins de lumière du ciel.
            let far = Vec3::new(node.at.x, 0.0, node.at.z).length() / radius.max(0.1);
            let high = ((node.at.y - base) / (growth.height - base).max(0.1)).clamp(0.0, 1.0);
            let open = smooth(-0.1, 0.85, far.max(high * high));
            let light = mix(0.55, 1.0, open) * (1.0 + 0.16 * tone);
            let tint = [
                light * (1.0 + 0.13 * warm),
                light,
                light * (1.0 - 0.14 * warm),
            ];
            let mut card = Card {
                base: from.lerp(node.at, 0.4),
                along,
                up,
                length: long,
                cell,
                tint,
                joint: joints[n],
            };
            out.push(card);
            // Les aiguilles tout autour du rameau : deux images croisées.
            if matches!(kind.leaf, Leaf::Brush | Leaf::Tuft) {
                card.up = along.cross(up);
                card.cell = (cell + 1) % 4;
                card.length *= 0.92;
                out.push(card);
            }
        }
    }
    out
}

/// Feuilles, fleurs et fruits, avec les rameaux qui les portent.
pub(crate) fn parts(growth: &Growth, detail: Detail, joints: &[u32]) -> (Vec<Part>, Vec<Card>) {
    if growth.kind.habit == Habit::Palm {
        return (palm(growth, detail, joints), Vec::new());
    }
    let cards = cards(growth, joints);
    if cards.is_empty() {
        return (Vec::new(), cards);
    }
    let cards = thinned(cards, detail.share(growth.height / growth.kind.sprig));
    let mut leaves = match detail {
        Detail::Near | Detail::Step(_) => near(growth, &cards, detail),
        Detail::Stand => sprays(growth, &cards, STAND_CLUMPS),
        Detail::StandFar => sprays(growth, &cards, STAND_CLUMPS / 5),
        Detail::Mass => clumps(growth, &cards, CLUMPS),
        Detail::MassFar | Detail::Distant(_) => clumps(growth, &cards, CLUMPS / 3),
    };
    leaves.thin = 1.0;
    let mut parts = vec![leaves];
    if growth.kind.name == "apple" {
        match detail {
            Detail::Near | Detail::Step(1) => parts.extend(apples(growth, joints)),
            Detail::Step(_) => {}
            _ => parts.extend(orchard(growth, &cards, detail)),
        }
    }
    (parts, cards)
}

/// Garde un rameau sur `share`, agrandi pour couvrir la même surface (Cook et al., « Stochastic
/// Simplification of Aggregate Detail », 2007).
fn thinned(cards: Vec<Card>, share: u64) -> Vec<Card> {
    if share <= 1 {
        return cards;
    }
    let grown = (share as f32).sqrt() * 0.92;
    let mut kept: Vec<Card> = (cards.iter().enumerate())
        .filter(|(i, _)| scramble(*i as u64).is_multiple_of(share))
        .map(|(_, card)| *card)
        .collect();
    for card in &mut kept {
        // Le rameau reste centré là où il était.
        card.base -= card.along * (card.length * (grown - 1.0) * 0.5);
        card.length *= grown;
    }
    kept
}

fn near(growth: &Growth, cards: &[Card], detail: Detail) -> Part {
    let mut part = Part::new("feuillage", [1.0; 3], 0.62);
    if detail == Detail::Near {
        let [color, normal] = atlas(growth);
        part.pictures = [Some(color), Some(normal), None];
    }
    part.cut = true;
    let middle = Vec3::Y * mix(growth.crown[0], growth.height, 0.4);
    let droop = match growth.kind.leaf {
        Leaf::Comb => 0.10,
        Leaf::Brush => 0.16,
        Leaf::Tuft => -0.10,
        _ => 0.22,
    };
    for card in cards {
        let side = card.along.cross(card.up);
        let corner = Vec2::new((card.cell % 2) as f32, (card.cell / 2) as f32) * 0.5;
        let start = part.vertices.len() as u32;
        for row in 0..3 {
            let t = row as f32 / 2.0;
            let at = card.base + card.along * (card.length * t)
                - card.up * (card.length * droop * t * t);
            for hand in 0..2 {
                let s = hand as f32 - 0.5;
                let p = at + side * (card.length * s);
                // Éclairé comme une masse ronde plutôt que comme un panneau.
                let round = unit(p - middle, Vec3::Y);
                let face = if card.up.dot(round) < 0.0 {
                    -card.up
                } else {
                    card.up
                };
                part.vertices.push(Vertex {
                    at: p,
                    normal: unit(face * 0.55 + round * 0.65, Vec3::Y),
                    tangent: side,
                    uv: corner + Vec2::new(s + 0.5, 1.0 - t) * 0.5,
                    tint: card.tint,
                    joint: card.joint,
                });
            }
        }
        part.band(start, start + 2, 2);
        part.band(start + 2, start + 4, 2);
    }
    part
}

/// Version légère vue de loin : chaque touffe est une petite étoile pleine.
fn clumps(growth: &Growth, cards: &[Card], most: usize) -> Part {
    tufts(growth, cards, most, false)
}

/// Version légère d'une forêt où l'on marche : chaque touffe est une gerbe de feuilles pointues,
/// séparées, qui laissent voir le ciel entre elles.
fn sprays(growth: &Growth, cards: &[Card], most: usize) -> Part {
    // En forêt, les branches basses manquent de lumière et meurent : la couronne finit en rond
    // au-dessus du pied au lieu de traîner par terre.
    let lit = |c: &&Card| {
        let out = Vec3::new(c.base.x, 0.0, c.base.z).length() / growth.crown[1].max(0.1);
        c.base.y > growth.height * (0.12 + 0.1 * out.min(1.0))
    };
    let cards: Vec<Card> = cards.iter().filter(lit).copied().collect();
    tufts(growth, &cards, most, true)
}

fn tufts(growth: &Growth, cards: &[Card], most: usize, split: bool) -> Part {
    let kind = growth.kind;
    let mut part = Part::new("feuillage", [1.0; 3], 0.8);
    let (_, turned) = calendar(growth);
    // Mêmes teintes que l'image des rameaux vus de près : aucun changement de couleur au loin.
    let spring = growth.recipe.season == Season::Spring && !kind.evergreen;
    let white = 0.72 * smooth(0.0, 18.0, growth.recipe.snow);
    let petals = if spring && kind.name == "apple" {
        0.25
    } else {
        0.0
    };
    let step = cards.len().div_ceil(most).max(1);
    let kept = cards.len().div_ceil(step);
    let needles = matches!(kind.leaf, Leaf::Comb | Leaf::Brush | Leaf::Tuft);
    let fill = if needles { 0.30 } else { 0.42 };
    let area: f32 = cards.iter().map(|c| c.length * c.length * fill).sum();
    let size = (area / kept as f32 * 1.15).sqrt().min(growth.height * 0.17);
    let middle = Vec3::Y * mix(growth.crown[0], growth.height, 0.4);
    let mut dice = Dice::new(growth.recipe.seed, 21);
    for card in cards.iter().step_by(step) {
        let side = card.along.cross(card.up);
        let round = unit(card.base - middle, Vec3::Y);
        let start = part.vertices.len() as u32;
        let mixed = dice.next();
        let covered = white * (0.8 + 0.2 * round.y) + petals;
        let tint = std::array::from_fn(|i| {
            let green = kind.green[i] * if spring { [1.5, 1.35, 0.9][i] } else { 1.0 };
            let old = mix(kind.autumn[0][i], kind.autumn[1][i], mixed);
            mix(
                card.tint[i] * mix(green, old, turned),
                [0.8, 0.84, 0.9][i],
                covered,
            )
        });
        let mut push = |at: Vec3| {
            part.vertices.push(Vertex {
                at,
                normal: unit(card.up * 0.4 + round * 0.8, Vec3::Y),
                tangent: side,
                uv: Vec2::ZERO,
                tint,
                joint: card.joint,
            });
        };
        let (long, wide) = if needles { (1.9, 0.62) } else { (1.25, 1.0) };
        let tilt = card.up * (size * 0.22);
        if split {
            for k in 0..4 {
                // En éventail vers l'avant, chacune penchée à sa façon.
                let a = (k as f32 - 1.5) * 0.8 + 0.35 * dice.around();
                let way = card.along * (cos(a) * if needles { 1.5 } else { 1.25 })
                    + side * (sin(a) * 1.15);
                let r = size * dice.range(0.8, 1.35);
                let across = unit(way.cross(card.up + side * (0.7 * dice.around())), side);
                let half = across * (r * if needles { 0.26 } else { 0.36 });
                let heart = card.base + way * (r * 0.28);
                let lift = tilt * (dice.around() * 1.6);
                let start = part.vertices.len() as u32;
                for at in [
                    heart - half + lift * 0.4,
                    heart + half + lift * 0.4,
                    card.base + way * r + lift,
                ] {
                    part.vertices.push(Vertex {
                        at,
                        normal: unit(card.up * 0.4 + round * 0.8, Vec3::Y),
                        tangent: side,
                        uv: Vec2::ZERO,
                        tint,
                        joint: card.joint,
                    });
                }
                part.indices.extend([start, start + 1, start + 2]);
            }
            continue;
        }
        push(card.base);
        for k in 0..5 {
            let a = (k as f32 / 5.0 + 0.1 * dice.around()) * TAU;
            let r = size * dice.range(0.62, 1.05);
            let lift = if k % 2 == 0 { tilt } else { -tilt };
            push(card.base + card.along * (cos(a) * r * long) + side * (sin(a) * r * wide) + lift);
        }
        // Trois pointes séparées par des vides laissent voir le ciel.
        for (a, b) in [(1, 2), (2, 3), (3, 4), (5, 1)] {
            part.indices.extend([start, start + a, start + b]);
        }
    }
    part
}

/// Fleurs et pommes d'un arbre semé : le champ montre les unes ou les autres selon la saison.
fn orchard(growth: &Growth, cards: &[Card], detail: Detail) -> [Part; 2] {
    let mut flowers = Part::new("fleurs", [0.72, 0.60, 0.60], 0.7);
    let mut fruits = Part::new("fruits", [0.42, 0.06, 0.02], 0.4);
    let (count, wide) = if detail.sparse() {
        (45, 0.19)
    } else {
        (170, 0.10)
    };
    let mut dice = Dice::new(growth.recipe.seed, 24);
    for card in cards.iter().step_by(cards.len().div_ceil(count).max(1)) {
        for (part, size, reach) in [(&mut flowers, wide, 0.7), (&mut fruits, wide * 0.55, 0.5)] {
            let center = card.base + card.along * (card.length * reach * dice.range(0.6, 1.2));
            let round = unit(center - Vec3::Y * growth.height * 0.55, Vec3::Y);
            // Deux triangles croisés : une tache de couleur vue de tous les côtés.
            for side in [card.along, card.along.cross(card.up)] {
                let start = part.vertices.len() as u32;
                for (a, b) in [(-1.0, -0.7), (1.0, -0.7), (0.0, 1.0)] {
                    part.vertices.push(Vertex {
                        at: center + side * (a * size) + card.up * (b * size),
                        normal: round,
                        tangent: side,
                        uv: Vec2::ZERO,
                        tint: [1.0; 3],
                        joint: card.joint,
                    });
                }
                part.indices.extend([start, start + 1, start + 2]);
            }
        }
    }
    [flowers, fruits]
}

fn apples(growth: &Growth, joints: &[u32]) -> Option<Part> {
    let ripe = growth.recipe.season == Season::Autumn || growth.recipe.season == Season::Summer;
    if !ripe || growth.recipe.age < 6.0 {
        return None;
    }
    let mut part = Part::new("fruits", [1.0; 3], 0.35);
    let mut dice = Dice::new(growth.recipe.seed, 22);
    for (n, node) in growth.nodes.iter().enumerate() {
        if node.sprigs == 0 || dice.next() > 0.10 || !growth.cut.shows(n as u32) {
            continue;
        }
        let red = dice.next();
        let tint = [mix(0.35, 0.46, red), mix(0.26, 0.025, red), 0.02];
        ball(&mut part, node.at - Vec3::Y * 0.09, 0.037, tint, joints[n]);
    }
    Some(part)
}

/// Petite boule de 32 triangles.
fn ball(part: &mut Part, center: Vec3, radius: f32, tint: [f32; 3], joint: u32) {
    let start = part.vertices.len() as u32;
    for row in 0..5u32 {
        let v = row as f32 / 4.0 * PI;
        for k in 0..=6u32 {
            let a = k as f32 / 6.0 * TAU;
            let normal = Vec3::new(sin(v) * cos(a), cos(v), sin(v) * sin(a));
            part.vertices.push(Vertex {
                at: center + normal * radius,
                normal,
                tangent: Vec3::new(-sin(a), 0.0, cos(a)),
                uv: Vec2::ZERO,
                tint,
                joint,
            });
        }
    }
    for row in 0..4 {
        part.band(start + row * 7 + 7, start + row * 7, 7);
    }
}

/// Couronne d'un palmier : palmes courbées, folioles une à une, et noix.
fn palm(growth: &Growth, detail: Detail, joints: &[u32]) -> Vec<Part> {
    let kind = growth.kind;
    let near = !detail.seeded();
    let coarse = usize::from(detail.step());
    let mut leaves = Part::new("feuillage", [1.0; 3], 0.5);
    leaves.thin = 0.8;
    let mut stems = Part::new("nervures", [1.0; 3], 0.7);
    let Some((n, top)) = growth
        .nodes
        .iter()
        .enumerate()
        .rfind(|(n, node)| node.trunk && node.sprigs > 0 && growth.cut.shows(*n as u32))
    else {
        return Vec::new();
    };
    let joint = joints[n];
    let mut dice = Dice::new(growth.recipe.seed, 23);
    let size = smooth(-2.0, 7.0, growth.height);
    let count = if near { 27 } else { 18 };
    let snow = growth.recipe.snow / 100.0;
    for i in 0..count {
        // Les jeunes palmes sont dressées, les plus vieilles pendent.
        let age = i as f32 / (count - 1) as f32;
        let angle = i as f32 * 2.399_963 + 0.2 * dice.around();
        let out = Vec3::new(cos(angle), 0.0, sin(angle));
        let length =
            kind.sprig * size * dice.range(0.85, 1.1) * mix(0.8, 1.0, smooth(0.0, 0.3, age));
        let rise = mix(1.35, -0.35, age) - snow;
        let dry = age > 0.93 || dice.next() < (1.0 - growth.recipe.health) * age;
        let tone = 1.0 + 0.18 * dice.around();
        let base = if dry { kind.autumn[1] } else { kind.green };
        let tint = base.map(|c| c * tone * mix(1.15, 0.85, age));
        let mut at = top.at + out * (top.radius * 0.6) + Vec3::Y * (0.25 * (1.0 - age));
        let pieces = match detail {
            Detail::Stand | Detail::Mass => 9,
            Detail::StandFar | Detail::MassFar | Detail::Distant(_) => 4,
            _ => [46, 23, 14, 9][coarse],
        };
        // Les folioles ont leur propre hasard : la palme garde sa forme à tous les niveaux.
        let mut leaflets = Dice::new(growth.recipe.seed, 60 + i as u64);
        let step = length / pieces as f32;
        for k in 0..pieces {
            let t = k as f32 / (pieces - 1) as f32;
            let pitch = rise - (1.55 + 0.4 * age) * pow(t, 1.5);
            let way = out * cos(pitch) + Vec3::Y * sin(pitch);
            let side = unit(way.cross(Vec3::Y), across(out));
            let up = side.cross(way);
            let next = at + way * step;
            // Nervure.
            let half = 0.022 * (1.0 - 0.85 * t) * size;
            let start = stems.vertices.len() as u32;
            for p in [
                at - side * half,
                at + side * half,
                next + side * half,
                next - side * half,
            ] {
                stems.vertices.push(Vertex {
                    at: p,
                    normal: up,
                    tangent: side,
                    uv: Vec2::ZERO,
                    tint: tint.map(|c| c * 1.5),
                    joint,
                });
            }
            let quad = [0, 1, 2, 0, 2, 3].map(|v| start + v);
            stems.indices.extend(quad);
            if t > 0.13 {
                let floor = detail.thinnest(growth.height);
                let reach = (kind.leaf_length * size * pow(sin(PI * (0.12 + 0.83 * t)), 0.6))
                    .max(floor * 0.8);
                let wide = if near {
                    0.028 * 46.0 / pieces as f32
                } else if floor > 0.0 {
                    // Une palme pleine : des folioles séparées se perdraient.
                    step * 0.7
                } else {
                    step * 0.42
                };
                for hand in [-1.0, 1.0] {
                    let fold = 0.35 + 0.1 * leaflets.around();
                    let leaf = unit(side * hand + way * mix(0.35, 1.1, t) + up * fold, side);
                    let end = at + leaf * reach - Vec3::Y * (reach * 0.42);
                    let elbow = at + leaf * (reach * 0.5) - Vec3::Y * (reach * 0.05);
                    let start = leaves.vertices.len() as u32;
                    let normal = unit(up - leaf * up.dot(leaf), Vec3::Y);
                    for p in [
                        at - way * (wide * 0.5),
                        at + way * (wide * 0.5),
                        elbow - way * wide,
                        elbow + way * wide,
                        end,
                    ] {
                        leaves.vertices.push(Vertex {
                            at: p,
                            normal,
                            tangent: leaf,
                            uv: Vec2::ZERO,
                            tint,
                            joint,
                        });
                    }
                    leaves
                        .indices
                        .extend([0, 1, 2, 1, 3, 2, 2, 3, 4].map(|v| start + v));
                }
            }
            at = next;
        }
    }
    if near && coarse < 2 && growth.recipe.age > 7.0 {
        for i in 0..11 {
            let a = i as f32 * 2.4;
            let r = top.radius + 0.12;
            let at = top.at + Vec3::new(cos(a) * r, -0.12 - 0.09 * (i % 3) as f32, sin(a) * r);
            ball(&mut stems, at, 0.125, [0.16, 0.19, 0.05], joint);
        }
    }
    vec![leaves, stems]
}

/// Une feuille ou une aiguille dans l'image d'un rameau. Longueurs en part du côté.
struct Blade {
    at: Vec2,
    way: Vec2,
    length: f32,
    color: [f32; 3],
    /// Penchée d'un côté : éclaire une moitié plus que l'autre.
    tilt: Vec2,
    shape: Leaf,
}

/// Couleur et relief d'une case de l'image des rameaux.
type Tile = (Vec<[u8; 4]>, Vec<[u8; 4]>);

/// Demi-largeur d'une feuille à la distance `u` de sa queue, en part de sa longueur.
fn half_width(shape: Leaf, u: f32) -> f32 {
    match shape {
        Leaf::Lobed => {
            let body = pow(sin(PI * pow(u, 0.72)), 0.75) * mix(0.5, 1.0, smooth(0.1, 0.65, u));
            0.31 * body * (0.76 + 0.24 * cos(u * TAU * 4.0 + 0.6))
        }
        Leaf::Triangle => {
            let body = if u < 0.26 {
                pow(u / 0.26, 0.5)
            } else {
                pow((1.0 - u) / 0.74, 0.85)
            };
            let teeth = (u * 13.0).rem_euclid(1.0);
            0.38 * body * (0.90 + 0.10 * teeth)
        }
        Leaf::Brush | Leaf::Comb | Leaf::Tuft => 0.05 * pow(1.0 - u, 0.3),
        _ => 0.30 * pow(sin(PI * pow(u, 0.85)), 0.8),
    }
}

/// Le point (le long, en travers) est-il dans la feuille ?
fn inside(shape: Leaf, u: f32, v: f32) -> bool {
    if shape == Leaf::Palmate {
        // Cinq pointes autour du bout de la queue.
        let (x, y) = (u - 0.22, v);
        let r = (x * x + y * y).sqrt();
        let a = libm::atan2f(y, x).abs();
        let mut reach = 0.0f32;
        for (angle, long) in [(0.0, 0.78), (0.82, 0.66), (1.75, 0.42)] {
            let off = (a - angle).abs();
            let teeth = 1.0 + 0.10 * cos(off * 26.0);
            reach = reach.max(long * exp(-off * off * 9.0) * teeth);
        }
        return r < reach.max(0.20);
    }
    (0.0..=1.0).contains(&u) && v.abs() < half_width(shape, u)
}

/// Feuilles d'un rameau.
fn sprig(kind: &TreeKind, dice: &mut Dice, colors: &dyn Fn(&mut Dice) -> [f32; 3]) -> Vec<Blade> {
    let mut out = Vec::new();
    // Tige : du milieu du bas vers le haut (l'image a son origine en haut).
    let stem = [0.12, 0.085, 0.055];
    let twig = |out: &mut Vec<Blade>, a: Vec2, b: Vec2| {
        let long = a.distance(b);
        out.push(Blade {
            at: a,
            way: (b - a) / long.max(1e-4),
            length: long,
            color: stem,
            tilt: Vec2::ZERO,
            shape: Leaf::Brush,
        });
    };
    let leaf = kind.leaf_length / kind.sprig;
    match kind.leaf {
        Leaf::Brush | Leaf::Comb => {
            // Une pousse et ses côtés, couverts d'aiguilles.
            let mut shoots = vec![(
                Vec2::new(0.5, 1.0),
                Vec2::new(0.5 + 0.03 * dice.around(), 0.05),
            )];
            for i in 0..11 {
                let t = 0.06 + 0.075 * i as f32;
                let hand = if i % 2 == 0 { 1.0 } else { -1.0 };
                let from = Vec2::new(0.5, 1.0 - t);
                let long = (0.47 * (1.0 - t * 0.85)) * dice.range(0.8, 1.05);
                let angle = 0.95 + 0.15 * dice.around();
                let to = from + Vec2::new(hand * sin(angle), -cos(angle)) * long;
                shoots.push((from, to));
                if long > 0.24 {
                    let mid = from.lerp(to, 0.45);
                    let way = (to - from).perp() * (hand * 0.35) + (to - from) * 0.42;
                    shoots.push((mid, mid + way));
                    shoots.push((
                        mid,
                        mid - (to - from).perp() * (hand * 0.35) + (to - from) * 0.42,
                    ));
                }
            }
            for (a, b) in shoots {
                twig(&mut out, a, b);
                let way = (b - a).normalize_or(Vec2::NEG_Y);
                let count = (a.distance(b) / (leaf * 0.13)) as usize;
                let flat = kind.leaf == Leaf::Comb;
                for i in 0..count {
                    let hand = if i % 2 == 0 { 1.0 } else { -1.0 };
                    let at = a.lerp(b, i as f32 / count as f32);
                    let open = if flat {
                        1.15 + 0.12 * dice.around()
                    } else {
                        0.75 + 0.55 * dice.around()
                    };
                    let dir = way * cos(open) + way.perp() * (hand * sin(open));
                    out.push(Blade {
                        at,
                        way: dir,
                        length: leaf * 1.25 * dice.range(0.8, 1.1),
                        color: colors(dice),
                        tilt: way.perp() * (hand * 0.6),
                        shape: kind.leaf,
                    });
                }
            }
        }
        Leaf::Tuft => {
            for i in 0..8 {
                let t = 0.12 + 0.10 * i as f32;
                let hand = if i % 2 == 0 { 1.0 } else { -1.0 };
                let from = Vec2::new(0.5, 1.0 - t * 0.7);
                let long = if i == 7 { 0.22 } else { dice.range(0.24, 0.36) };
                let angle = if i == 7 {
                    0.05
                } else {
                    0.75 + 0.3 * dice.around()
                };
                let to = from + Vec2::new(hand * sin(angle), -cos(angle)) * long;
                twig(&mut out, from, to);
                let way = (to - from).normalize_or(Vec2::NEG_Y);
                for _ in 0..125 {
                    let at = from.lerp(to, pow(dice.next(), 0.6));
                    let a = dice.around() * 1.25;
                    out.push(Blade {
                        at,
                        way: way * cos(a) + way.perp() * sin(a),
                        length: leaf * dice.range(0.8, 1.15),
                        color: colors(dice),
                        tilt: way.perp() * sin(a),
                        shape: Leaf::Tuft,
                    });
                }
            }
            twig(&mut out, Vec2::new(0.5, 1.0), Vec2::new(0.5, 0.3));
        }
        _ => {
            let count = match kind.leaf {
                Leaf::Triangle => 44,
                Leaf::Palmate => 15,
                Leaf::Lobed => 22,
                _ => 30,
            };
            twig(&mut out, Vec2::new(0.5, 1.0), Vec2::new(0.5, 0.18));
            let mut leaves = Vec::new();
            for i in 0..count {
                let t = (i as f32 + dice.next()) / count as f32;
                let hand = if i % 2 == 0 { 1.0 } else { -1.0 };
                let from = Vec2::new(0.5, 1.0 - 0.80 * t);
                let long = 0.31 * (1.0 - 0.55 * t) * dice.next();
                let angle = mix(1.25, 0.25, t) + 0.35 * dice.around();
                let way = Vec2::new(hand * sin(angle), -cos(angle));
                let at = from + way * long;
                if long > 0.06 {
                    twig(&mut out, from, at);
                }
                let spin = angle + 0.7 * dice.around();
                let length = leaf * dice.range(0.8, 1.15) * 1.12;
                leaves.push(Blade {
                    at,
                    way: Vec2::new(hand * sin(spin), -cos(spin)),
                    length,
                    color: colors(dice),
                    tilt: Vec2::new(dice.around(), dice.around()) * 0.8,
                    shape: kind.leaf,
                });
            }
            out.append(&mut leaves);
        }
    }
    out
}

/// Image de quatre rameaux : couleur et relief.
fn atlas(growth: &Growth) -> [Picture; 2] {
    // Dessiné deux fois plus grand, puis réduit : les bords des feuilles sont lisses.
    const FINE: usize = CELL * 2;
    let kind = growth.kind;
    let (_, turned) = calendar(growth);
    let spring = growth.recipe.season == Season::Spring && !kind.evergreen;
    let colors = move |dice: &mut Dice| -> [f32; 3] {
        let late = dice.next() < turned;
        let tone = 1.0 + 0.28 * dice.around();
        let mixed = dice.next();
        std::array::from_fn(|i| {
            let green = kind.green[i] * if spring { [1.5, 1.35, 0.9][i] } else { 1.0 };
            let old = mix(kind.autumn[0][i], kind.autumn[1][i], mixed);
            tone * if late { old } else { green }
        })
    };
    let blossom = kind.name == "apple" && spring;
    let side = CELL * 2;
    let mut color = vec![0u8; side * side * 4];
    let mut normal = vec![0u8; side * side * 4];
    let tiles: Vec<Tile> = std::thread::scope(|scope| {
        let draw = |cell: usize| {
            let mut dice = Dice::new(growth.recipe.seed, 30 + cell as u64);
            let mut blades = sprig(kind, &mut dice, &colors);
            if blossom {
                for _ in 0..26 {
                    let at = Vec2::new(0.5 + 0.28 * dice.around(), 0.55 + 0.38 * dice.around());
                    let pink = dice.next() * 0.25;
                    for k in 0..5 {
                        let a = k as f32 / 5.0 * TAU;
                        blades.push(Blade {
                            at,
                            way: Vec2::new(cos(a), sin(a)),
                            length: 0.042,
                            color: [0.80, 0.78 - pink, 0.76 - pink * 0.7],
                            tilt: Vec2::ZERO,
                            shape: Leaf::Oval,
                        });
                    }
                }
            }
            draw_cell::<FINE>(&blades)
        };
        if cfg!(target_arch = "wasm32") {
            return (0..4).map(draw).collect();
        }
        let threads: Vec<_> = (0..4).map(|cell| scope.spawn(move || draw(cell))).collect();
        threads
            .into_iter()
            .map(|t| t.join().unwrap_or_default())
            .collect()
    });
    for (cell, (c, n)) in tiles.iter().enumerate() {
        let (ox, oy) = (cell % 2 * CELL, cell / 2 * CELL);
        for y in 0..CELL {
            for x in 0..CELL {
                let to = ((oy + y) * side + ox + x) * 4;
                if let (Some(c), Some(n)) = (c.get(y * CELL + x), n.get(y * CELL + x)) {
                    color[to..to + 4].copy_from_slice(c);
                    normal[to..to + 4].copy_from_slice(n);
                }
            }
        }
    }
    let picture = |rgba| Picture {
        width: side as u32,
        height: side as u32,
        rgba,
    };
    [picture(color), picture(normal)]
}

/// Dessine un rameau à la taille `FINE` et le réduit de moitié.
fn draw_cell<const FINE: usize>(blades: &[Blade]) -> Tile {
    let mut fine: Vec<([f32; 3], Vec2, bool)> = vec![([0.0; 3], Vec2::ZERO, false); FINE * FINE];
    let full = FINE as f32;
    // Un liseré vide : les rameaux voisins de l'image ne débordent pas.
    let (low, high) = (4.0, full - 5.0);
    for blade in blades {
        let stem = blade.shape == Leaf::Brush && blade.tilt == Vec2::ZERO;
        let long = blade.length * full;
        let across = blade.way.perp();
        let wide = if stem {
            3.2
        } else if matches!(blade.shape, Leaf::Brush | Leaf::Comb | Leaf::Tuft) {
            2.4
        } else {
            long * 0.7
        };
        let a = blade.at * full;
        let b = a + blade.way * long;
        let min = a.min(b) - Vec2::splat(wide + 1.0);
        let max = a.max(b) + Vec2::splat(wide + 1.0);
        let (x0, x1) = (
            min.x.clamp(low, high) as usize,
            max.x.clamp(low, high) as usize,
        );
        let (y0, y1) = (
            min.y.clamp(low, high) as usize,
            max.y.clamp(low, high) as usize,
        );
        for y in y0..=y1 {
            for x in x0..=x1 {
                let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) - a;
                let u = p.dot(blade.way) / long;
                let v = p.dot(across);
                let thin = stem || matches!(blade.shape, Leaf::Brush | Leaf::Comb | Leaf::Tuft);
                let hit = if thin {
                    (0.0..=1.0).contains(&u) && v.abs() < wide * (1.0 - 0.6 * u)
                } else {
                    inside(blade.shape, u, v / long)
                };
                if !hit {
                    continue;
                }
                let v = v / if thin { wide } else { long };
                let (light, slope) = if thin {
                    (1.0 - 0.25 * v.abs(), v * 0.6)
                } else {
                    // Nervure centrale claire, nervures de côté, bords un peu plus sombres.
                    let rib = 1.0 - smooth(0.0, 0.022, v.abs());
                    let vein = ((u - v.abs() * 0.8) * 8.0).rem_euclid(1.0);
                    let vein = 1.0 - smooth(0.0, 0.16, vein.min(1.0 - vein));
                    (1.0 + 0.45 * rib + 0.16 * vein - 0.5 * v.abs(), v * 1.6)
                };
                let shade = light * (1.0 + 0.22 * blade.tilt.dot(across) * v.signum());
                fine[y * FINE + x] = (
                    blade.color.map(|c| c * shade),
                    blade.tilt * 0.55 + across * slope,
                    true,
                );
            }
        }
    }
    let size = FINE / 2;
    let mut mean = [0.0f32; 3];
    let mut seen = 0.0f32;
    for (c, _, there) in &fine {
        if *there {
            seen += 1.0;
            for i in 0..3 {
                mean[i] += c[i];
            }
        }
    }
    let mean = mean.map(|c| c / seen.max(1.0));
    let mut color = Vec::with_capacity(size * size);
    let mut normal = Vec::with_capacity(size * size);
    for y in 0..size {
        for x in 0..size {
            let (mut c, mut n, mut k) = ([0.0f32; 3], Vec2::ZERO, 0.0f32);
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (own, slope, there) = fine[(y * 2 + dy) * FINE + x * 2 + dx];
                if there {
                    for i in 0..3 {
                        c[i] += own[i];
                    }
                    n += slope;
                    k += 1.0;
                }
            }
            // Le vide garde la couleur moyenne : pas de liseré sombre au loin.
            let c = if k > 0.0 { c.map(|c| c / k) } else { mean };
            let n = if k > 0.0 { n / k } else { n };
            let n = unit(Vec3::new(n.x, -n.y, 1.0), Vec3::Z);
            color.push([srgb(c[0]), srgb(c[1]), srgb(c[2]), (k * 63.75 + 0.5) as u8]);
            normal.push([n.x, n.y, n.z, 1.0].map(|v| ((v * 0.5 + 0.5) * 255.0 + 0.5) as u8));
        }
    }
    (color, normal)
}
