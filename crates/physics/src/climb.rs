//! Grimper (phase 202) : rebords, échelles, murs à prises, troncs et poteaux, trouvés dans le
//! décor par des rayons, sans point posé à la main.
//!
//! Le corps tient à la paroi tant que ses mains y trouvent de quoi se tenir. Une prise est une
//! arête d'au moins [`LIP`] : la paroi rentre, ou s'arrête, juste au-dessus d'elle. Un barreau
//! d'échelle, une pierre qui dépasse et le haut d'un mur en sont. Le relevé ne se refait que
//! lorsque le corps a dépassé ce qu'il connaît : un grimpeur coûte quelques rayons par pas.
//!
//! Tout se calcule à partir de la position et de l'état : le serveur et la prédiction du client
//! trouvent les mêmes prises.

use glam::Vec3;
use se_ecs::component::Component;
use serde::{Deserialize, Serialize};

use crate::character::{CharacterConfig, CharacterInput, CharacterState, Space};
use crate::momentum::CharacterMotion;

/// Plus petite arête où des doigts tiennent (m).
pub const LIP: f32 = 0.015;
/// Pas du relevé (m), en hauteur puis en largeur.
const SCAN: (f32, f32) = (0.025, 0.1);
/// Demi-largeur du relevé, en pas : les bras s'écartent.
const SIDE: i32 = 3;
/// Au-delà (m), le trou derrière un barreau est un vide.
const OPEN: f32 = 0.05;
/// Hauteur des mains au-dessus des pieds, pour un corps de 1,8 m : à l'épaule, bras tendus,
/// bras tendus sur la pointe des pieds.
pub const HANDS: (f32, f32, f32) = (1.2, 2.1, 2.25);
/// Place qu'il faut derrière une corde ou un tronc pour le serrer (m).
const BEHIND: f32 = 0.04;
/// Demi-largeur au-delà de laquelle on ne serre plus un tronc dans ses bras.
const TRUNK: f32 = 0.3;
/// Vitesses de montée (m/s). Échelle : 14 à 16 m/min chez des grimpeurs d'éoliennes (Barron et
/// coll., 2017) ; paroi : 10,2 m/min à l'allure choisie (Rosponi et coll., 2012) ; un tronc se
/// monte plus lentement encore.
pub const LADDER_SPEED: f32 = 0.26;
/// Voir [`LADDER_SPEED`].
pub const WALL_SPEED: f32 = 0.17;
/// Voir [`LADDER_SPEED`].
pub const POLE_SPEED: f32 = 0.13;
/// Un personnage nerveux grimpe plus vite que nature, comme il court.
const NERVOUS: f32 = 2.5;
/// Se hisser sur un rebord : vers le haut, puis vers l'avant (m/s).
const HOIST: (f32, f32) = (0.8, 1.0);
/// Écart gardé entre la capsule et la paroi (m).
const GAP: f32 = 0.03;

/// Dit si l'on grimpe sur cet objet, quand sa forme ne le montre pas : un grillage est une boîte
/// lisse pour la physique (`true`), une vitrine à moulures ne se grimpe pas (`false`).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Climbable {
    /// On y grimpe partout, ou nulle part.
    pub everywhere: bool,
}

impl Default for Climbable {
    fn default() -> Self {
        Self { everywhere: true }
    }
}

/// Ce que le corps tient.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClimbKind {
    /// Paroi à prises, falaise, grillage.
    #[default]
    Wall,
    /// Barreaux.
    Ladder,
    /// Tronc, poteau, corde : serré entre les bras et les jambes.
    Pole,
    /// Rebord : on s'y suspend, puis on s'y hisse.
    Ledge,
}

/// Un corps accroché. Hauteurs en mètres, dans le monde.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Climb {
    /// Ce qu'il tient.
    pub kind: ClimbKind,
    /// Direction horizontale qui sort de la paroi.
    pub normal: Vec3,
    /// Hauteur des pieds jusqu'où les prises connues permettent de monter.
    pub top: f32,
    /// Et jusqu'où elles permettent de descendre.
    pub low: f32,
    /// Chemin de côté depuis le dernier relevé (m).
    pub drift: f32,
    /// Rebord : ce qui reste à faire vers le haut, puis vers l'avant (m).
    pub left: [f32; 2],
}

/// Point touché par un rayon.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Seen {
    pub distance: f32,
    pub normal: Vec3,
    pub velocity: Vec3,
    /// Consigne de l'objet ([`Climbable`]).
    pub climbable: Option<bool>,
    /// Terrain naturel : une roche a toujours des prises.
    pub rock: bool,
}

/// Paroi devant un corps.
#[derive(Debug, Clone, Copy)]
struct Face {
    distance: f32,
    normal: Vec3,
    velocity: Vec3,
    /// Prises partout (roche, grillage, paroi penchée où les pieds tiennent).
    rough: bool,
    refused: bool,
}

fn flat(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0.0, v.z)
}

fn size(config: &CharacterConfig) -> f32 {
    config.height / 1.8
}

/// Paroi la plus proche entre les genoux et les épaules, dans la direction `ahead`.
fn face<S: Space>(space: &S, config: &CharacterConfig, p: Vec3, ahead: Vec3) -> Option<Face> {
    let s = size(config);
    let far = config.radius + 0.4;
    let mut best: Option<Seen> = None;
    for h in [0.5, 0.6, 0.8, 1.0, 1.1, 1.25] {
        if let Some(seen) = space.ray(p + Vec3::Y * (h * s), ahead, far)
            && best.is_none_or(|b| seen.distance < b.distance)
        {
            best = Some(seen);
        }
    }
    let seen = best?;
    let normal = flat(seen.normal).try_normalize().unwrap_or(-ahead);
    let steep = seen.normal.y < config.walkable_y();
    Some(Face {
        distance: seen.distance,
        normal: if normal.dot(ahead) < -0.2 {
            normal
        } else {
            -ahead
        },
        velocity: seen.velocity,
        rough: seen.climbable.unwrap_or(seen.rock) || (steep && seen.normal.y > 0.35),
        refused: seen.climbable == Some(false) || !steep,
    })
}

/// Arêtes où des doigts tiennent, entre les hauteurs `low` et `high` : la plus basse, la plus
/// haute, et si le vide s'ouvre derrière elles (barreaux).
fn lips<S: Space>(
    space: &S,
    config: &CharacterConfig,
    p: Vec3,
    ahead: Vec3,
    (low, high): (f32, f32),
) -> Option<(f32, f32, bool)> {
    let far = config.radius + 0.5;
    let side = ahead.cross(Vec3::Y);
    let count = ((high - low) / SCAN.0).ceil() as i32;
    let mut found: Option<(f32, f32, bool)> = None;
    for column in -SIDE..=SIDE {
        let base = p + side * (column as f32 * SCAN.1);
        let mut above: Option<f32> = None;
        for row in 0..=count + 1 {
            let y = high + SCAN.0 - row as f32 * SCAN.0;
            let here = space
                .ray(base.with_y(y), ahead, far)
                .map_or(f32::INFINITY, |seen| seen.distance);
            if let Some(over) = above
                && here.is_finite()
                && over - here >= LIP
            {
                let open = over - here >= OPEN;
                found =
                    Some(found.map_or((y, y, open), |(a, b, o)| (a.min(y), b.max(y), o || open)));
            }
            above = Some(here);
        }
    }
    found
}

/// Prise la plus proche de `near`, pour une main ou un pied : un barreau, une arête, ou la paroi
/// elle-même quand elle est rugueuse (`rough`) ou serrée entre les bras. Rend le point et sa
/// normale.
pub(crate) fn hold_near<S: Space>(
    space: &S,
    near: Vec3,
    ahead: Vec3,
    rough: bool,
) -> Option<(Vec3, Vec3)> {
    let (back, far) = (0.45, 0.95);
    let side = ahead.cross(Vec3::Y);
    let cast = |p: Vec3| space.ray(p - ahead * back, ahead, far);
    if rough {
        return cast(near).map(|seen| (near + ahead * (seen.distance - back), seen.normal));
    }
    let mut best: Option<(f32, Vec3, Vec3)> = None;
    for column in -2..=2 {
        let base = near + side * (column as f32 * 0.08);
        let mut above: Option<f32> = None;
        for row in (-10..=11).rev() {
            let p = base + Vec3::Y * (row as f32 * SCAN.0);
            let seen = cast(p);
            let here = seen.map_or(f32::INFINITY, |s| s.distance);
            if let (Some(over), Some(seen)) = (above, seen)
                && over - here >= LIP
            {
                let at = p + ahead * (here - back);
                let off = (p - near).length();
                if best.is_none_or(|(d, ..)| off < d) {
                    best = Some((off, at, seen.normal));
                }
            }
            above = Some(here);
        }
    }
    best.map(|(_, at, normal)| (at, normal))
}

/// Le décor est-il un poteau ? Rien à droite ni à gauche, et assez haut pour s'y serrer.
fn is_pole<S: Space>(space: &S, config: &CharacterConfig, p: Vec3, ahead: Vec3, near: f32) -> bool {
    let s = size(config);
    let side = ahead.cross(Vec3::Y);
    // Une corde pend parfois à quelques centimètres d'un mur : les doigts passent derrière.
    // Longeant ce mur, il le touche de l'épaule : un côté suffit alors.
    let clear = |sign: f32, h: f32| {
        let from = p + side * (sign * TRUNK) + Vec3::Y * (h * s);
        space
            .ray(from, ahead, near + BEHIND)
            .map(|seen| seen.distance)
    };
    let open = |h: f32| match (clear(1.0, h), clear(-1.0, h)) {
        (None, None) => true,
        (Some(d), None) | (None, Some(d)) => d < near - 0.1,
        _ => false,
    };
    let there = |h: f32| {
        space
            .ray(p + Vec3::Y * (h * s), ahead, near + LIP)
            .is_some()
    };
    [0.8, 1.2].iter().all(|h| open(*h)) && [0.5, 0.65, 0.8, 1.0, 1.3].iter().all(|h| there(*h))
}

/// Jusqu'où un tronc serré permet de monter et de descendre.
fn pole_goes_on<S: Space>(
    space: &S,
    config: &CharacterConfig,
    p: Vec3,
    ahead: Vec3,
    near: f32,
) -> Option<(ClimbKind, f32, f32)> {
    let s = size(config);
    let up = [1.7, 1.5, 1.35]
        .into_iter()
        .find(|h| {
            let from = p + Vec3::Y * (h * s);
            space.ray(from, ahead, near + 0.1).is_some()
        })
        .map_or(0.0, |h| (h - 1.3) * s);
    Some((ClimbKind::Pole, p.y + up, p.y - 0.5))
}

/// Ce que la paroi offre à un corps dont les pieds sont en `p`.
fn survey<S: Space>(
    space: &S,
    config: &CharacterConfig,
    p: Vec3,
    face: &Face,
) -> Option<(ClimbKind, f32, f32)> {
    if face.refused {
        return None;
    }
    let s = size(config);
    let ahead = -face.normal;
    if is_pole(space, config, p, ahead, face.distance) {
        return pole_goes_on(space, config, p, ahead, face.distance);
    }
    if face.rough {
        let up = space
            .ray(p + Vec3::Y * (1.7 * s), ahead, face.distance + 0.45)
            .map_or(0.1, |_| 0.4 * s);
        return Some((ClimbKind::Wall, p.y + up, p.y - 0.5));
    }
    let (low, high, open) = lips(space, config, p, ahead, (p.y + 0.9 * s, p.y + HANDS.1 * s))?;
    let kind = if open {
        ClimbKind::Ladder
    } else {
        ClimbKind::Wall
    };
    Some((kind, high - HANDS.0 * s, low - HANDS.1 * s))
}

/// Rebord à portée des mains : ce qu'il faut monter, puis avancer, pour s'y tenir debout. Le
/// chemin est vérifié : ni mur, ni plafond.
///
/// `held` : il tient une échelle ou une corde, qui dépasse souvent du toit ; il la contourne, et
/// seul ce qu'il y a au-delà peut l'arrêter.
fn ledge<S: Space>(
    space: &S,
    config: &CharacterConfig,
    p: Vec3,
    ahead: Vec3,
    near: f32,
    least: f32,
    held: bool,
) -> Option<[f32; 2]> {
    let beyond: &[f32] = if held {
        &[0.12, 0.3, 0.45]
    } else {
        &[0.12, 0.015]
    };
    beyond
        .iter()
        .find_map(|b| ledge_at(space, config, p, ahead, (near, near + b), least, held))
}

fn ledge_at<S: Space>(
    space: &S,
    config: &CharacterConfig,
    p: Vec3,
    ahead: Vec3,
    (near, edge): (f32, f32),
    least: f32,
    held: bool,
) -> Option<[f32; 2]> {
    let reach = HANDS.2 * size(config);
    let over = p + ahead * edge;
    let from = over + Vec3::Y * (reach + 0.05);
    let (ground, normal) = space.ray_down(from, reach + 0.05 - least)?;
    if normal.y < config.walkable_y() || ground > from.y - 0.02 {
        return None;
    }
    // Le bout d'un poteau n'est pas un sol.
    if held
        && space
            .ray_down(from + ahead * 0.25, reach + 0.05 - least)
            .is_none_or(|(y, _)| (y - ground).abs() > config.step_height)
    {
        return None;
    }
    let skin = 0.01;
    let capsule = config.capsule(false);
    let rise = ground - p.y + 2.0 * skin;
    let forward = if held {
        edge + config.radius
    } else {
        near + 0.5 * config.radius
    };
    let room = |from: Vec3, delta: Vec3| {
        space
            .sweep(capsule, from, delta, skin)
            .is_none_or(|t| t.fraction >= 0.999)
    };
    // Contre la paroi, le balayage vers le haut frotte : un rien de recul suffit.
    let back = p - ahead * (2.0 * skin);
    let above = back + Vec3::Y * rise;
    let through = if held {
        let there = above + ahead * (forward + 2.0 * skin);
        space.penetration(capsule, there).is_none()
    } else {
        room(above, ahead * (forward + 2.0 * skin))
    };
    (rise >= least && room(back, Vec3::Y * rise) && through).then_some([rise, forward])
}

/// Prise trouvée par un corps au sol, en l'air ou dans l'eau, qui veut aller vers `wish`.
pub(crate) fn grab<S: Space>(
    space: &S,
    config: &CharacterConfig,
    p: Vec3,
    state: &CharacterState,
    wish: Vec3,
) -> Option<Climb> {
    let ahead = flat(wish).try_normalize()?;
    // Ce que le corps touche en avançant, et non ce qui est droit devant : une corde est fine.
    let touched = space
        .sweep(config.capsule(false), p, ahead * 0.25, 0.01)
        .and_then(|t| flat(t.point - p).try_normalize())
        .filter(|aim| aim.dot(ahead) > 0.5);
    let face = touched
        .and_then(|aim| face(space, config, p, aim))
        .or_else(|| face(space, config, p, ahead))?;
    if face.distance > config.radius + 0.25 {
        return None;
    }
    let inward = -face.normal;
    if inward.dot(ahead) < 0.5 {
        return None;
    }
    // Un muret se saute ; au-dessus, on s'y agrippe.
    let least = if state.grounded {
        (config.jump_height - 0.05).max(config.step_height)
    } else {
        config.step_height * 0.5
    };
    if let Some(left) = ledge(space, config, p, inward, face.distance, least, false) {
        return Some(Climb {
            kind: ClimbKind::Ledge,
            normal: face.normal,
            top: p.y,
            low: p.y,
            left,
            ..Climb::default()
        });
    }
    let (kind, top, low) = survey(space, config, p, &face)?;
    // Une seule arête à hauteur d'épaule ne fait pas un mur à prises.
    (top > p.y + 0.02).then_some(Climb {
        kind,
        normal: face.normal,
        top,
        low,
        ..Climb::default()
    })
}

/// Ce qu'un corps accroché fait pendant un pas.
pub(crate) enum Held {
    /// Il bouge de ce déplacement (m) et reste accroché ; vitesse de montée (m/s).
    Moves(Climb, Vec3, f32),
    /// Il se tient debout en haut.
    Stands(Vec3),
    /// Il lâche.
    Falls,
}

/// Un pas de `dt` secondes d'un corps accroché en `p`.
pub(crate) fn step<S: Space>(
    space: &S,
    config: &CharacterConfig,
    p: Vec3,
    climb: Climb,
    state: &CharacterState,
    input: &CharacterInput,
    dt: f32,
) -> Held {
    let inward = -climb.normal;
    let wish = flat(input.wish);
    let will = wish.length().min(1.0);
    let way = wish.normalize_or_zero();
    let (ahead, side) = (way.dot(inward) * will, inward.cross(Vec3::Y));
    let aside = way.dot(side) * will;
    let mass = config.mass.max(1.0);
    let quick = if config.motion == CharacterMotion::Nervous {
        NERVOUS
    } else {
        1.0
    } * config.climb_speed
        * if input.sprint && config.sprint_speed > 1.0 {
            1.4
        } else {
            1.0
        }
        * mass
        / (mass + state.load);
    if input.crouch || (state.winded && config.stamina > 0.0) || quick <= 0.0 {
        return Held::Falls;
    }
    if climb.kind == ClimbKind::Ledge {
        let mut next = climb;
        let mut time = dt * ahead.clamp(0.0, 1.0);
        let mut delta = Vec3::ZERO;
        let speed = HOIST.0 * quick;
        let up = next.left[0].min(speed * time);
        next.left[0] -= up;
        time -= up / speed;
        delta.y = up;
        if next.left[0] <= 1e-5 {
            let on = next.left[1].min(HOIST.1 * quick * time);
            next.left[1] -= on;
            delta += inward * on;
        }
        return if next.left[1] <= 1e-5 {
            Held::Stands(delta)
        } else {
            Held::Moves(next, delta, up / dt)
        };
    }
    let Some(near) = face(space, config, p, inward) else {
        // Plus rien devant le buste : le haut est là, ou le mur a disparu.
        return Held::Falls;
    };
    let mut next = climb;
    // Une corde se tient par son axe ; une paroi peut tourner.
    if climb.kind != ClimbKind::Pole {
        next.normal = near.normal;
    }
    let s = size(config);
    let speed = quick
        * match climb.kind {
            ClimbKind::Ladder => LADDER_SPEED,
            ClimbKind::Pole => POLE_SPEED,
            _ => WALL_SPEED,
        };
    let mut rise = ahead * speed * dt;
    let across = if climb.kind == ClimbKind::Pole {
        0.0
    } else {
        aside * speed * dt
    };
    next.drift += across.abs();
    // Le haut d'un mur : dès que les mains le dépassent, on se hisse. Une échelle ou une corde
    // le dépassent souvent : on regarde alors derrière elles, une fois les pieds assez hauts.
    let line = matches!(climb.kind, ClimbKind::Ladder | ClimbKind::Pole);
    if rise > 0.0
        && (line
            || space
                .ray(p + Vec3::Y * (1.75 * s), inward, near.distance + 0.12)
                .is_none())
        && let Some(left) = ledge(space, config, p, inward, near.distance, 0.1, line)
        && (!line || left[0] < 0.75 * s || p.y + rise > next.top)
    {
        next.kind = ClimbKind::Ledge;
        next.left = left;
        return Held::Moves(next, near.velocity * dt, 0.0);
    }
    if next.drift > SCAN.1 || p.y + rise > next.top || p.y + rise < next.low {
        // Un tronc déjà serré se suit tant qu'il continue au-dessus de la tête.
        let known = if climb.kind == ClimbKind::Pole {
            pole_goes_on(space, config, p, inward, near.distance)
        } else {
            survey(space, config, p, &near)
        };
        match known {
            Some((_, top, low)) => (next.top, next.low, next.drift) = (top, low, 0.0),
            // Plus de prise de ce côté : il reste où il est.
            None if next.drift > SCAN.1 => return Held::Moves(climb, near.velocity * dt, 0.0),
            None => {}
        }
        rise = rise
            .min((next.top - p.y).max(0.0))
            .max((next.low - p.y).min(0.0));
    }
    let closer = (near.distance - config.radius - GAP).clamp(-dt, dt);
    let delta = Vec3::Y * rise + side * across + inward * closer + near.velocity * dt;
    Held::Moves(next, delta, rise / dt)
}
