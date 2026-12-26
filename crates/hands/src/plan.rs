//! Choix d'une prise et fermeture des doigts sur l'objet.
//!
//! 1. [`crate::sites`] relève les endroits où l'objet se pince ou s'entoure ;
//! 2. [`crate::choice`] dit quelles familles de prise conviennent à chacun ;
//! 3. la main s'y présente ouverte, avance jusqu'au contact, puis chaque doigt se ferme
//!    articulation par articulation et s'arrête là où sa pulpe touche : chaque pas est plus
//!    petit que la distance libre, un doigt ne peut donc pas traverser ;
//! 4. les prises obtenues sont notées sur ce qu'elles tiennent vraiment.

use glam::{Affine3A, Mat3, Quat, Vec3};
use se_anim::fingers::{Bead, HandShape, Posture};
use se_ecs::Grip;
use serde::{Deserialize, Serialize};

use crate::choice::{Need, wishes};
use crate::mesh::Mesh;
use crate::poles::{Poles, needed, opposing, palmar, poles};
use crate::sites::{Site, Survey, survey};

/// Écrasement d'une pulpe qui tient l'objet (m) : la peau épouse ce qu'elle touche.
pub const SQUASH: f32 = 0.0012;
/// Une phalange touche en dessous de cet écart (m).
const TOUCH: f32 = 0.0004;
/// Écart visible au-delà duquel un doigt ne tient pas (m).
pub const VISIBLE_GAP: f32 = 0.003;
/// Écartement en plus quand la main s'ouvre pour prendre (m).
const OPENING: f32 = 0.022;
/// Prises gardées par objet et par main, dont la moitié au plus d'une même famille.
const KEPT: usize = 24;
/// Prises d'une famille à partir desquelles les moins bonnes ne sont plus essayées.
const ENOUGH: usize = 6;
/// Prises essayées au plus par objet et par main.
const TRIED: usize = 72;

/// Contact d'une main sur l'objet, dans le repère de la main.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Touch {
    /// Doigt, du pouce (0) à l'auriculaire (4) ; 5 : la paume.
    pub digit: usize,
    /// Point de la surface.
    pub at: Vec3,
    /// Direction sortante de l'objet.
    pub normal: Vec3,
}

/// Une façon de tenir un objet.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// Famille.
    pub grip: Grip,
    /// Place de la main dans le repère de l'objet (à l'échelle).
    pub at: Vec3,
    /// Orientation de la main dans ce repère.
    pub turn: Quat,
    /// Main ouverte, avant de prendre.
    pub open: Posture,
    /// Main fermée sur l'objet.
    pub closed: Posture,
    /// Contacts.
    pub touches: Vec<Touch>,
    /// Plus grand écart d'un doigt qui devrait toucher (m).
    pub gap: f32,
    /// Plus grande pénétration d'une pulpe ou de la paume (m).
    pub depth: f32,
    /// Largeur tenue (m).
    pub width: f32,
    /// Note, 0 pour une prise parfaite.
    pub cost: f32,
}

/// Objet étudié, prêt à être pris.
#[derive(Debug, Clone)]
pub struct Item {
    /// Surface, à l'échelle.
    pub mesh: Mesh,
    /// Endroits où le prendre.
    pub survey: Survey,
    /// Ce que l'on sait de lui.
    pub need: Need,
    /// Axes autour desquels l'objet est rond (centre et direction) : une prise y vaut sous tous
    /// les angles.
    pub axes: Vec<(Vec3, Vec3)>,
    /// Récipient ouvert vers le haut (tasse, bol, verre) : il se porte droit.
    pub hollow: bool,
}

/// L'objet a un creux ouvert vers le haut, fermé tout autour.
fn hollow(mesh: &Mesh) -> bool {
    let (low, high) = mesh.bounds();
    let size = high - low;
    let far = 2.0 * size.max_element();
    // Une anse décentre la boîte : quelques départs autour du milieu.
    let starts = (0..9).map(|i| Vec3::new((i % 3 - 1) as f32, 0.0, (i / 3 - 1) as f32) * 0.18);
    starts.into_iter().any(|shift| {
        let top = (low.midpoint(high) + shift * size).with_y(high.y + 0.01);
        let Some(floor) = mesh.ray(top, Vec3::NEG_Y, 0.0, far) else {
            return false;
        };
        let depth = high.y - floor.at.y;
        depth > 0.35 * size.y
            && depth > 0.01
            && (0..12).all(|i| {
                let side = Quat::from_rotation_y(i as f32 * std::f32::consts::TAU / 12.0);
                let middle = floor.at.with_y(high.y - 0.4 * depth);
                mesh.ray(middle, side * Vec3::X, 0.0, far).is_some()
            })
    })
}

/// Axes autour desquels l'objet se ressemble, à un millimètre près.
fn round_axes(mesh: &Mesh, survey: &Survey) -> Vec<(Vec3, Vec3)> {
    let (low, high) = mesh.bounds();
    let points: Vec<Vec3> = {
        let all = mesh.triangles();
        let step = (all.len() / 60).max(1);
        all.iter().step_by(step).flatten().copied().collect()
    };
    let within = (0.012 * (high - low).max_element()).clamp(0.0005, 0.003);
    let mut found: Vec<(Vec3, Vec3)> = Vec::new();
    let boxed = low.midpoint(high);
    let own = [Vec3::Y, Vec3::X, Vec3::Z].map(|a| (boxed, a));
    let measured = survey.axes.map(|a| (survey.center, a));
    for (center, axis) in own.into_iter().chain(measured) {
        if found.iter().any(|f| f.1.dot(axis).abs() > 0.99) {
            continue;
        }
        let same = [0.61f32, 1.57, 2.9].into_iter().all(|angle| {
            let turn = Quat::from_axis_angle(axis, angle);
            points.iter().all(|p| {
                let at = center + turn * (*p - center);
                mesh.distance(at, 2.0 * within) < within
            })
        });
        if same {
            found.push((center, axis));
        }
    }
    found
}

impl Item {
    /// Étudie un objet.
    #[must_use]
    pub fn new(mesh: Mesh, need: Need) -> Self {
        let survey = survey(&mesh);
        let axes = round_axes(&mesh, &survey);
        let hollow = hollow(&mesh);
        Self {
            mesh,
            survey,
            need,
            axes,
            hollow,
        }
    }
}

/// Une présentation de la main à essayer.
#[derive(Debug, Clone, Copy)]
struct Pose {
    grip: Grip,
    site: Site,
    /// Repère de la main dans celui de l'objet.
    place: Affine3A,
    prior: f32,
    index: usize,
}

/// Recherche en cours, avancée par petits morceaux.
#[derive(Debug, Clone)]
pub struct Search {
    poses: Vec<Pose>,
    next: usize,
    /// Postures ouvertes par prise et largeur (mm), calculées une fois.
    openings: Vec<(Grip, u16, Posture)>,
    found: Vec<Plan>,
}

impl Search {
    /// Prépare la recherche pour `shape`.
    #[must_use]
    pub fn new(item: &Item, shape: &HandShape) -> Self {
        let mut openings: Vec<(Grip, u16, Posture)> = Vec::new();
        let mut poses = Vec::new();
        for wish in wishes(&item.need, &item.survey) {
            let site = wish.site;
            let width = opening_width(wish.grip, site.width);
            let posture = opening(&mut openings, wish.grip, shape, width);
            let p = poles(wish.grip, shape, &posture, site.width);
            for (turn, extra) in orientations(&p, &site, wish.grip, shape.right) {
                // Contre le côté d'un doigt, l'objet s'appuie d'emblée ; ailleurs il est au milieu.
                let rests = matches!(wish.grip, Grip::Key | Grip::LateralTripod);
                let hold = if rests {
                    let x = (p.near.0 - p.far.0).normalize_or(p.near.1);
                    p.far.0 + x * (0.5 * site.width - 0.5 * SQUASH)
                } else {
                    p.near.0.midpoint(p.far.0)
                };
                let place = Affine3A::from_rotation_translation(turn, site.at - turn * hold);
                poses.push(Pose {
                    grip: wish.grip,
                    site,
                    place,
                    prior: wish.cost + extra,
                    index: poses.len(),
                });
            }
        }
        // Les plus prometteuses d'abord, sans qu'une seule famille prenne toute la place.
        poses.sort_by(|a, b| a.prior.total_cmp(&b.prior).then(a.index.cmp(&b.index)));
        // Autour d'un objet rond, deux présentations qui se déduisent l'une de l'autre n'en
        // font qu'une.
        for (center, axis) in &item.axes {
            let mut seen: Vec<(Grip, Vec3, Quat)> = Vec::new();
            let side = axis.any_orthonormal_vector();
            poses.retain(|p| {
                let from = Vec3::from(p.place.translation) - *center;
                let out = from.reject_from_normalized(*axis).normalize_or(side);
                let back =
                    Quat::from_mat3(&Mat3::from_cols(out, *axis, out.cross(*axis))).inverse();
                let own = (
                    p.grip,
                    back * from,
                    back * Quat::from_mat3a(&p.place.matrix3),
                );
                let same = seen.iter().any(|s| {
                    s.0 == own.0 && s.1.distance(own.1) < 0.006 && s.2.angle_between(own.2) < 0.14
                });
                if !same {
                    seen.push(own);
                }
                !same
            });
        }
        let mut used: Vec<(Grip, usize)> = Vec::new();
        poses.retain(|p| {
            let at = used.iter().position(|u| u.0 == p.grip).unwrap_or_else(|| {
                used.push((p.grip, 0));
                used.len() - 1
            });
            used[at].1 += 1;
            used[at].1 <= TRIED / 2
        });
        poses.truncate(TRIED);
        Self {
            poses,
            next: 0,
            openings,
            found: Vec::new(),
        }
    }

    /// Essaie `count` présentations ; `true` quand la recherche est finie.
    pub fn step(&mut self, item: &Item, shape: &HandShape, count: usize) -> bool {
        for _ in 0..count {
            let Some(pose) = self.poses.get(self.next).copied() else {
                return true;
            };
            self.next += 1;
            // Assez de prises de cette famille, et celle-ci ne peut pas les battre. Les autres
            // familles restent : contre une table ou dans une autre main, la meilleure change.
            let mut same = self.found.iter().filter(|p| p.grip == pose.grip);
            let best = same.clone().map(|p| p.cost).fold(f32::INFINITY, f32::min);
            if same.nth(ENOUGH - 1).is_some() && best + 0.3 < pose.prior {
                continue;
            }
            let width = opening_width(pose.grip, pose.site.width);
            let open = opening(&mut self.openings, pose.grip, shape, width);
            if let Some(plan) = grasp(item, shape, &pose, &open) {
                let at = self.found.partition_point(|p| p.cost <= plan.cost);
                self.found.insert(at, plan);
                let of = |p: &Plan| p.grip == pose.grip;
                if self.found.iter().filter(|p| of(p)).count() > KEPT / 2
                    && let Some(worst) = self.found.iter().rposition(of)
                {
                    self.found.remove(worst);
                }
            }
        }
        self.next >= self.poses.len()
    }

    /// Prises trouvées, la meilleure d'abord.
    #[must_use]
    pub fn plans(self) -> Vec<Plan> {
        let mut found = self.found;
        found.truncate(2 * KEPT);
        found
    }
}

/// Toutes les prises d'un objet par une main, la meilleure d'abord.
#[must_use]
pub fn plans(item: &Item, shape: &HandShape) -> Vec<Plan> {
    let mut search = Search::new(item, shape);
    while !search.step(item, shape, 64) {}
    search.plans()
}

fn opening_width(grip: Grip, width: f32) -> f32 {
    match grip {
        Grip::Scissors => width,
        Grip::BetweenFingers => width + 0.004,
        Grip::Key | Grip::LateralTripod | Grip::Pen | Grip::Chopsticks => width + 0.6 * OPENING,
        _ => width + OPENING,
    }
}

fn opening(
    known: &mut Vec<(Grip, u16, Posture)>,
    grip: Grip,
    shape: &HandShape,
    width: f32,
) -> Posture {
    let key = if palmar(grip) {
        0
    } else {
        (width * 250.0).ceil() as u16
    };
    if let Some(k) = known.iter().find(|k| k.0 == grip && k.1 == key) {
        return k.2;
    }
    let posture = opposing(grip, shape, f32::from(key) / 250.0);
    known.push((grip, key, posture));
    posture
}

/// Orientations de la main qui posent ses pôles de part et d'autre de l'endroit, avec leur coût.
fn orientations(poles: &Poles, site: &Site, grip: Grip, _right: bool) -> Vec<(Quat, f32)> {
    let axes = |x: Vec3, bar: Vec3| {
        let bar = (bar - x * bar.dot(x)).normalize_or(x.any_orthonormal_vector());
        Mat3::from_cols(x, bar, x.cross(bar))
    };
    let x = (poles.far.0 - poles.near.0).normalize_or(poles.near.1);
    let hand = axes(x, poles.bar).transpose();
    let slim = site.length() > 1.35 * site.depth;
    let turns: Vec<(Vec3, f32)> = if slim || grip == Grip::Scissors {
        // Un peu de biais est naturel.
        [0.0f32, 15.0, -15.0]
            .iter()
            .map(|a| {
                let q = Quat::from_axis_angle(site.across, a.to_radians());
                (q * site.along, a.abs() / 15.0 * 0.08)
            })
            .collect()
    } else {
        (0..6)
            .map(|i| {
                let a = std::f32::consts::PI * i as f32 / 6.0;
                (Quat::from_axis_angle(site.across, a) * site.along, 0.0)
            })
            .collect()
    };
    let mut out = Vec::with_capacity(turns.len() * 4);
    for (bar, cost) in turns {
        for (s, t) in [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)] {
            let object = axes(site.across * s, bar * t);
            out.push((Quat::from_mat3(&(object * hand)).normalize(), cost));
        }
    }
    out
}

/// Objet vu de la main.
struct View<'a> {
    mesh: &'a Mesh,
    place: Affine3A,
}

impl View<'_> {
    /// Place libre entre une bille et l'objet, négative si elle s'y enfonce.
    fn free(&self, b: &Bead, squash: f32) -> f32 {
        let at = self.place.transform_point3(b.at);
        // Loin de l'objet, la distance à sa boîte suffit : elle ne dépasse jamais la vraie.
        let around = self.mesh.around(at);
        let far = if around > b.radius + 0.006 {
            around
        } else {
            self.mesh.clearance(at, b.radius + 0.03)
        };
        far - (b.radius - squash)
    }
}

/// Présente la main, l'avance, ferme les doigts et note le résultat.
fn grasp(item: &Item, shape: &HandShape, pose: &Pose, open: &Posture) -> Option<Plan> {
    let grip = pose.grip;
    let used = needed(grip);
    let mut open = *open;
    let mut view = View {
        mesh: &item.mesh,
        place: pose.place,
    };
    if palmar(grip) {
        view.place = approach(&view, shape, &open, grip)?;
    }
    // La main ouverte ne touche rien : sinon elle ne peut pas venir là.
    let room = |view: &View<'_>, posture: &Posture, f: usize| {
        shape
            .beads(f, &posture[f])
            .map(|(_, b)| view.free(&b, SQUASH))
            .fold(f32::INFINITY, f32::min)
    };
    let palm = shape
        .palm
        .iter()
        .map(|b| view.free(b, 0.002))
        .fold(f32::INFINITY, f32::min);
    if palm < -0.0005 {
        return None;
    }
    let curled = [
        [0.0, 25.0, 30.0, 15.0],
        [0.0, 60.0, 75.0, 40.0],
        [0.0, -20.0, -5.0, -5.0],
        [0.0, 0.0, 95.0, 55.0],
    ]
    .map(|p: [f32; 4]| p.map(f32::to_radians));
    for f in 0..5 {
        if room(&view, &open, f) >= 0.0 {
            continue;
        }
        if f == 0 && grip != Grip::Scissors {
            // Le pouce cherche une place d'où il peut venir.
            let place = [0.8f32, 0.5, 0.2, -0.17, 1.2].into_iter().find_map(|s| {
                let mut tried = open;
                tried[0] = [s, -0.26, -0.2, -0.4];
                let tried = shape.clamp(&tried);
                (room(&view, &tried, 0) >= 0.0).then_some(tried)
            });
            let Some(place) = place else {
                return None;
            };
            open = place;
            continue;
        }
        // Un doigt gêné se replie, ou s'étend.
        let place = curled.iter().copied().find(|p| {
            let mut tried = open;
            tried[f] = *p;
            let tried = shape.clamp(&tried);
            room(&view, &tried, f) >= 0.0
        })?;
        open[f] = place;
        open = shape.clamp(&open);
    }
    let middle = |f: usize| {
        let place = shape.place(f, &open[f])[2];
        view.place
            .transform_point3(place.transform_point3(shape.digits[f].beads[2][2].at))
    };
    if item.mesh.inside(view.place.transform_point3(Vec3::ZERO))
        || (0..5).any(|f| item.mesh.inside(middle(f)))
    {
        return None;
    }

    let mut closed = open;
    if grip == Grip::BetweenFingers {
        squeeze(&view, shape, &mut closed);
        for f in [0, 3, 4] {
            closed[f] = relax(&view, shape, f, &open[f], grip);
        }
    } else if grip == Grip::Tray {
        for f in 1..5 {
            closed[f] = close(&view, shape, f, &open[f], &[1.0, 0.3, 0.2], [0.9; 3], &[]);
        }
    } else {
        for f in 1..5 {
            closed[f] = if used[f] {
                fist(&view, shape, f, &open[f], grip)
            } else {
                relax(&view, shape, f, &open[f], grip)
            };
        }
        // Le pouce ferme en dernier, sur l'objet ou sur les doigts.
        let fingers: Vec<Bead> = (1..5)
            .flat_map(|f| {
                shape
                    .beads(f, &closed[f])
                    .map(|(_, b)| b)
                    .collect::<Vec<_>>()
            })
            .collect();
        closed[0] = if used[0] {
            thumb(&view, shape, &open[0], &fingers, grip)
        } else {
            let limits = [0.35, 0.35, 0.35];
            close(
                &view,
                shape,
                0,
                &open[0],
                &[0.7, 1.0, 1.0],
                limits,
                &fingers,
            )
        };
    }
    Some(judge(item, shape, pose, &view, open, closed, &used))
}

/// Avance la main vers l'objet jusqu'au premier contact de la paume ou des doigts tendus.
fn approach(view: &View<'_>, shape: &HandShape, open: &Posture, grip: Grip) -> Option<Affine3A> {
    let back = shape.palm_normal * 0.06;
    let mut beads: Vec<Bead> = shape.palm.clone();
    for f in 1..5 {
        beads.extend(shape.beads(f, &open[f]).map(|(_, b)| b));
    }
    if matches!(grip, Grip::Tray) {
        beads.extend(shape.beads(0, &open[0]).map(|(_, b)| b));
    }
    // Reculée, puis ramenée.
    let toward = view.place.transform_vector3(shape.palm_normal);
    let mut place = view.place;
    place.translation -= glam::Vec3A::from(view.place.transform_vector3(back));
    let mut moved = 0.0;
    for _ in 0..60 {
        let now = View {
            mesh: view.mesh,
            place,
        };
        let free = beads
            .iter()
            .map(|b| now.free(b, 0.001))
            .fold(f32::INFINITY, f32::min);
        if free < TOUCH {
            return (moved > 0.0).then_some(place);
        }
        moved += free;
        if moved > 0.12 {
            return None;
        }
        place.translation += glam::Vec3A::from(toward * free);
    }
    Some(place)
}

/// Ferme un doigt articulation par articulation. `rates` : vitesses relatives des trois
/// flexions ; `limits` : flexion ajoutée au plus à chacune.
fn close(
    view: &View<'_>,
    shape: &HandShape,
    f: usize,
    from: &[f32; 4],
    rates: &[f32; 3],
    limits: [f32; 3],
    others: &[Bead],
) -> [f32; 4] {
    let digit = &shape.digits[f];
    let lengths = [0, 1, 2].map(|k| digit.joints[k].distance(digit.joints[k + 1]));
    let mut angles = *from;
    let end: [f32; 3] = [0, 1, 2].map(|k| (from[k + 1] + limits[k]).min(digit.range[k + 1][1]));
    let mut held = 0;
    for _ in 0..90 {
        let moving = [0, 1, 2].map(|k| {
            if k >= held && angles[k + 1] < end[k] - 1e-4 {
                rates[k]
            } else {
                0.0
            }
        });
        if moving == [0.0; 3] {
            break;
        }
        let mut step = f32::INFINITY;
        let mut touched = None;
        for (k, bead) in shape.beads(f, &angles) {
            // Bras de levier de chaque articulation qui entraîne cette phalange.
            let speed: f32 = (0..=k)
                .map(|j| moving[j] * (lengths[j..=k].iter().sum::<f32>() + bead.radius))
                .sum();
            if speed <= 0.0 {
                continue;
            }
            let mut free = view.free(&bead, SQUASH);
            for o in others {
                free = free.min(o.at.distance(bead.at) - o.radius - bead.radius + 0.002);
            }
            if free < TOUCH {
                touched = touched.max(Some(k));
            }
            step = step.min(free / speed);
        }
        if let Some(k) = touched {
            // Cette phalange touche : tout ce qui la porte s'arrête, le reste continue.
            held = k + 1;
            if held > 2 {
                break;
            }
            continue;
        }
        let step = step.clamp(0.0008, 0.35);
        for k in 0..3 {
            angles[k + 1] = (angles[k + 1] + moving[k] * step).min(end[k].max(angles[k + 1]));
        }
    }
    angles
}

/// Serre l'objet entre l'index et le majeur, qui se rapprochent l'un de l'autre.
fn squeeze(view: &View<'_>, shape: &HandShape, closed: &mut Posture) {
    for (f, toward) in [(1, Vec3::NEG_Y), (2, Vec3::Y)] {
        let digit = &shape.digits[f];
        let along = (digit.joints[3] - digit.joints[0]).normalize_or(Vec3::NEG_Z);
        let sign = digit.spread.cross(along).dot(toward).signum();
        for _ in 0..60 {
            let free = reach_gap(view, shape, f, &closed[f], false);
            let step = free / 0.11;
            let next = closed[f][0] + sign * step.max(0.001);
            if free < TOUCH || !(digit.range[0][0]..=digit.range[0][1]).contains(&next) {
                break;
            }
            closed[f][0] = next;
        }
    }
}

/// Doigt utile qui a manqué l'objet : il le cherche, en s'écartant ou en se pliant autrement.
fn seek(
    view: &View<'_>,
    shape: &HandShape,
    f: usize,
    from: &[f32; 4],
    others: &[Bead],
) -> [f32; 4] {
    let range = shape.digits[f].range;
    let cost = |angles: &[f32; 4]| {
        let (mut near, mut hit) = (f32::INFINITY, 0.0f32);
        for (k, b) in shape.beads(f, angles) {
            let free = view.free(&b, SQUASH);
            hit = hit.max(-free);
            for o in others {
                hit = hit.max(o.radius + b.radius - 0.003 - o.at.distance(b.at));
            }
            if k == 2 {
                near = near.min(free.max(0.0));
            }
        }
        // Une phalange du bout ne se plie presque pas seule.
        let odd = (angles[3] - 0.5 * angles[2]).abs();
        near + 12.0 * hit + 0.0006 * odd
    };
    let mut angles = *from;
    let mut best = cost(&angles);
    let mut step = 0.16f32;
    for _ in 0..24 {
        let mut better = false;
        for k in 0..4 {
            for sign in [1.0, -1.0] {
                let mut tried = angles;
                tried[k] = (tried[k] + sign * step).clamp(range[k][0], range[k][1]);
                let c = cost(&tried);
                if c < best - 1e-6 {
                    (angles, best, better) = (tried, c, true);
                }
            }
        }
        if !better {
            step *= 0.5;
            if step < 0.004 {
                break;
            }
        }
    }
    angles
}

/// Écart entre l'objet et la partie du doigt qui le touche de plus près.
fn reach_gap(view: &View<'_>, shape: &HandShape, f: usize, angles: &[f32; 4], last: bool) -> f32 {
    shape
        .beads(f, angles)
        .filter(|(k, _)| !last || *k == 2)
        .map(|(_, b)| view.free(&b, SQUASH))
        .fold(f32::INFINITY, f32::min)
}

/// Ferme un doigt utile : tout ensemble, ou le bout d'abord pour passer derrière une anse.
fn fist(view: &View<'_>, shape: &HandShape, f: usize, open: &[f32; 4], grip: Grip) -> [f32; 4] {
    let full = [2.0; 3];
    let rates: &[[f32; 3]] = match grip {
        Grip::PlateEdge | Grip::Flat | Grip::BetweenFingers => &[[1.0, 0.15, 0.1]],
        Grip::Pinch | Grip::Tripod | Grip::Quadpod | Grip::Fingertips | Grip::PrecisionDisk => {
            &[[1.0, 0.45, 0.2], [0.4, 1.0, 0.4]]
        }
        Grip::Hook => &[[0.25, 1.0, 0.7], [0.0, 1.0, 0.8]],
        _ => &[[1.0, 0.8, 0.45], [0.3, 1.0, 0.6]],
    };
    let mut starts = vec![*open];
    if palmar(grip) || matches!(grip, Grip::Key | Grip::LateralTripod) {
        // Doigt déjà en crochet.
        for (b, c) in [(55.0f32, 35.0f32), (90.0, 55.0)] {
            let mut hook = *open;
            hook[2] = b.to_radians();
            hook[3] = c.to_radians();
            for (k, angle) in hook.iter_mut().enumerate() {
                let [low, high] = shape.digits[f].range[k];
                *angle = angle.clamp(low, high);
            }
            starts.push(hook);
        }
    }
    if matches!(
        grip,
        Grip::PowerSphere
            | Grip::PowerDisk
            | Grip::ThreeFingerSphere
            | Grip::FourFingerSphere
            | Grip::PrecisionDisk
            | Grip::Tripod
            | Grip::Quadpod
    ) {
        // Autour d'un objet rond, les doigts s'écartent ou se serrent.
        for spread in [-0.15f32, 0.15, -0.3, 0.3] {
            let mut fan = *open;
            let [low, high] = shape.digits[f].range[0];
            fan[0] = (fan[0] + spread).clamp(low, high);
            starts.push(fan);
        }
    }
    let mut best: Option<(f32, [f32; 4])> = None;
    for (i, start) in starts.iter().enumerate() {
        if i > 0 && reach_gap(view, shape, f, start, false) < 0.0 {
            continue;
        }
        for r in rates {
            let end = close(view, shape, f, start, r, full, &[]);
            let gap = reach_gap(view, shape, f, &end, false).max(0.0);
            let tip = reach_gap(view, shape, f, &end, true).max(0.0);
            // La pulpe compte, sauf en crochet où le milieu du doigt porte.
            let cost = gap * 4.0 + tip.min(0.02) + i as f32 * 0.0005;
            if best.is_none_or(|b| cost < b.0) {
                best = Some((cost, end));
            }
        }
    }
    let end = best.map_or(*open, |b| b.1);
    let hook = grip == Grip::Hook;
    if (hook || !palmar(grip)) && reach_gap(view, shape, f, &end, !hook) > VISIBLE_GAP {
        for (spread, bend) in [(0.0, 0.0), (0.25, 0.3), (-0.25, 0.3), (0.0, 0.8)] {
            let from = [open[0] + spread, open[1] + bend, open[2], open[3]];
            let sought = seek(view, shape, f, &from, &[]);
            if reach_gap(view, shape, f, &sought, false) > -TOUCH
                && reach_gap(view, shape, f, &sought, true) < VISIBLE_GAP
            {
                return sought;
            }
        }
    }
    end
}

/// Doigt qui ne sert pas : il se détend sans rien traverser.
fn relax(view: &View<'_>, shape: &HandShape, f: usize, open: &[f32; 4], grip: Grip) -> [f32; 4] {
    let bent: [f32; 3] = match grip {
        Grip::Key | Grip::LateralTripod | Grip::Pen | Grip::Chopsticks => [0.75, 1.1, 0.45],
        Grip::Hook | Grip::Tray => [0.2, 0.2, 0.1],
        _ => [0.45, 0.55, 0.25],
    };
    let limits = [0, 1, 2].map(|k| (bent[k] - open[k + 1]).max(0.0));
    close(view, shape, f, open, &[1.0, 1.0, 0.5], limits, &[])
}

/// Ferme le pouce : la meilleure de quelques oppositions.
fn thumb(
    view: &View<'_>,
    shape: &HandShape,
    open: &[f32; 4],
    fingers: &[Bead],
    grip: Grip,
) -> [f32; 4] {
    let range = shape.digits[0].range[0];
    let sweep: &[f32] = match grip {
        _ if !palmar(grip) => &[0.0, 0.12, -0.12, 0.25, -0.25],
        Grip::Hammer | Grip::IndexAlong => &[0.0, 0.25, -0.25, 0.5],
        _ => &[0.0, 0.3, -0.3, 0.5, -0.6, -0.9],
    };
    let mut best: Option<(f32, [f32; 4])> = None;
    for turn in sweep {
        let mut start = *open;
        start[0] = (start[0] + turn).clamp(range[0], range[1]);
        let blocked = shape.beads(0, &start).any(|(_, b)| {
            view.free(&b, SQUASH) < 0.0
                || fingers
                    .iter()
                    .any(|o| o.at.distance(b.at) < o.radius + b.radius - 0.003)
        });
        if blocked {
            continue;
        }
        for rates in [[0.5, 1.0, 1.0], [1.0, 0.7, 0.4]] {
            let end = close(view, shape, 0, &start, &rates, [2.0; 3], fingers);
            let gap = reach_gap(view, shape, 0, &end, true).max(0.0);
            // Le pouce appuie par sa pulpe, pas par son ongle.
            let (pad, facing) = shape.pad(0, &end);
            let face = view.mesh.closest(view.place.transform_point3(pad), 0.05);
            let square = face.map_or(0.0, |h| {
                let to = view.place.inverse().transform_point3(h.at) - (pad - facing * 0.008);
                to.normalize_or_zero().dot(facing)
            });
            let cost = gap + 0.004 * (1.0 - square) + 0.002 * turn.abs();
            if best.is_none_or(|b| cost < b.0) {
                best = Some((cost, end));
            }
        }
    }
    let end = best.map_or(*open, |b| b.1);
    if !palmar(grip) && reach_gap(view, shape, 0, &end, true) > VISIBLE_GAP {
        let sought = seek(view, shape, 0, open, fingers);
        if reach_gap(view, shape, 0, &sought, false) > -TOUCH
            && reach_gap(view, shape, 0, &sought, true) < VISIBLE_GAP
        {
            return sought;
        }
    }
    end
}

/// Contacts, écarts et note d'une main fermée.
fn judge(
    item: &Item,
    shape: &HandShape,
    pose: &Pose,
    view: &View<'_>,
    open: Posture,
    closed: Posture,
    used: &[bool; 5],
) -> Plan {
    let back = view.place.inverse();
    let mut touches: Vec<Touch> = Vec::new();
    let mut touch = |digit: usize, b: &Bead, limit: f32| -> f32 {
        let at = view.place.transform_point3(b.at);
        let Some(hit) = view.mesh.closest(at, b.radius + 0.05) else {
            return 0.05;
        };
        let free = hit.distance - b.radius;
        if free < limit {
            let normal = back
                .transform_vector3(at - hit.at)
                .normalize_or(shape.palm_normal);
            touches.push(Touch {
                digit,
                at: back.transform_point3(hit.at),
                normal,
            });
        }
        free
    };
    let mut gap = 0.0f32;
    let mut depth = 0.0f32;
    let mut missing = 0.0;
    for f in 0..5 {
        let mut nearest = f32::INFINITY;
        for (_, b) in shape.beads(f, &closed[f]) {
            nearest = nearest.min(touch(f, &b, 0.0008));
        }
        depth = depth.max(-nearest);
        if used[f] {
            gap = gap.max(nearest);
            if nearest > VISIBLE_GAP {
                missing += if f <= 2 { 1.0 } else { 0.5 };
            }
        }
    }
    let mut palm = f32::INFINITY;
    for b in &shape.palm {
        palm = palm.min(touch(5, b, 0.0015));
    }
    depth = depth.max(-palm);
    // Le pouce repose sur les doigts autour d'un manche fin : il ne manque pas.
    let folded = matches!(pose.grip, Grip::SmallWrap | Grip::MediumWrap | Grip::Hammer);
    if folded && missing >= 1.0 {
        let near = shape
            .beads(0, &closed[0])
            .map(|(_, b)| view.free(&b, SQUASH))
            .fold(f32::INFINITY, f32::min);
        if near > VISIBLE_GAP && near < 0.03 {
            missing -= 1.0;
            let others = (1..5).map(|f| reach_gap(view, shape, f, &closed[f], false));
            gap = others.fold(0.0, f32::max);
        }
    }
    let grab = touches.iter().map(|t| t.at).sum::<Vec3>() / touches.len().max(1) as f32;
    // Ce qui serre doit serrer des deux côtés (ou porter par-dessous).
    let mut opposed = 1.0f32;
    for (i, a) in touches.iter().enumerate() {
        for b in &touches[i + 1..] {
            opposed = opposed.min(a.normal.dot(b.normal));
        }
    }
    let carrying = matches!(pose.grip, Grip::Tray | Grip::Hook);
    let loose = if carrying {
        0.0
    } else {
        (opposed + 0.75).clamp(0.0, 1.5)
    };
    let lever = item
        .survey
        .center
        .distance(view.place.transform_point3(grab));
    let lever = crate::choice::lever_cost(pose.grip, &item.need, &item.survey, lever);
    // Un doigt inutile trop tordu se voit.
    let strain: f32 = (1..5)
        .map(|f| {
            let [_, a, b, _] = closed[f];
            (a - b - 0.9).max(0.0) + (b - a - 1.3).max(0.0)
        })
        .sum::<f32>()
        * 0.1;
    let cost = pose.prior
        + 1.2 * missing
        + 0.3 * (gap / VISIBLE_GAP).clamp(0.0, 2.0)
        + 1.5 * loose
        + lever
        + strain
        + 200.0 * (depth - 0.0016).max(0.0);
    let (_, turn, at) = view.place.to_scale_rotation_translation();
    Plan {
        grip: pose.grip,
        at,
        turn,
        open,
        closed,
        touches,
        gap: gap.max(0.0),
        depth: depth.max(0.0),
        width: pose.site.width,
        cost,
    }
}
