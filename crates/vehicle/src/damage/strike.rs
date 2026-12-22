//! Ce qu'un choc fait à une carrosserie : l'enfoncer, casser les vitres et les feux, tordre
//! puis arracher les pièces, abîmer le moteur. Fonctions pures, sans hasard.

use glam::Vec3;

use super::crush::Stiffness;
use super::parts::{Layout, Place, Role, usual_place};
use super::shape::{Dent, bent};
use super::{Crash, EngineTrouble, MAX_DENTS, VehicleDamage};

/// Enfoncement sous lequel la peinture marque à peine (m) : rien n'est noté.
const SCRATCH: f32 = 0.012;
/// Largeur des bandes où l'écrasement est calculé (m).
const STRIP: f32 = 0.1;
/// Largeur de carrosserie que même un obstacle étroit fait travailler (m).
const BEAM: f32 = 0.7;
/// Points du contour de la caisse vue de dessus.
const OUTLINE: usize = 64;

/// Un véhicule vu par la casse.
#[derive(Debug, Clone, Copy)]
pub struct Frame<'a> {
    /// Coins bas et haut de la caisse, dans son repère.
    pub low: Vec3,
    /// Voir [`Self::low`].
    pub high: Vec3,
    /// Pièces de son modèle.
    pub layout: &'a Layout,
    /// Raideur (1 : voiture de série en acier).
    pub stiffness: f32,
    /// Tenue des pièces (1 : série).
    pub hold: f32,
    /// Les vitres et les feux se cassent.
    pub glass: bool,
    /// Le moteur peut fumer et brûler.
    pub fire: bool,
}

impl Frame<'_> {
    /// Milieu de la caisse, d'où la tôle ressort en se pliant.
    #[must_use]
    pub fn center(&self) -> Vec3 {
        (self.low + self.high) * 0.5
    }

    /// Place d'une pièce que le modèle a ; le moteur est toujours là, même caché.
    #[must_use]
    pub fn place(&self, role: Role) -> Option<Place> {
        self.layout
            .places
            .get(&role)
            .copied()
            .or_else(|| (role == Role::Engine).then(|| usual_place(role, self.low, self.high)))
    }

    fn face(&self, push: Vec3) -> Stiffness {
        let a = push.abs();
        let face = if a.y > a.x.max(a.z) {
            Stiffness::ROOF
        } else if a.x > a.z {
            Stiffness::SIDE
        } else if push.z > 0.0 {
            Stiffness::FRONT
        } else {
            Stiffness::REAR
        };
        face.times(self.stiffness)
    }

    /// Contour de la caisse vue de dessus, coins arrondis, tôle déjà pliée.
    fn outline(&self, y: f32, dents: &[Dent]) -> Vec<Vec3> {
        let (c, half) = (self.center(), (self.high - self.low) * 0.5);
        let round = |v: f32| v.signum() * v.abs().powf(0.3);
        (0..OUTLINE)
            .map(|i| {
                let a = i as f32 / OUTLINE as f32 * std::f32::consts::TAU;
                let p = Vec3::new(
                    c.x + half.x * round(a.cos()),
                    y,
                    c.z + half.z * round(a.sin()),
                );
                bent(p, dents, c)
            })
            .collect()
    }
}

/// Ce qu'un choc vient de faire.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Outcome {
    /// Pièces tombées pendant ce choc.
    pub fallen: Vec<Role>,
    /// Vitres et feux cassés pendant ce choc.
    pub shattered: Vec<Role>,
    /// Quelque chose a changé.
    pub changed: bool,
}

/// Enfoncement laissé par un choc sur une caisse déjà pliée par `dents`.
#[must_use]
pub fn dent_of(frame: &Frame, dents: &[Dent], crash: &Crash) -> Option<Dent> {
    let push = crash.push.try_normalize()?;
    let size = frame.high - frame.low;
    let stiff = frame.face(push);
    let (at, depth, width, height);
    if push.y.abs() > 0.7 {
        // Sur le toit ou le ventre : la cellule résiste sur sa longueur.
        let roof = 0.45 * size.z;
        depth = stiff.depth(crash.energy, roof, &[0.0], 0.45 * size.y);
        let y = if push.y < 0.0 {
            frame.high.y
        } else {
            frame.low.y
        };
        at = Vec3::new(frame.center().x, y, frame.center().z + 0.05 * size.z);
        (width, height) = (0.4 * size.x, 0.5 * roof);
    } else {
        let flat = Vec3::new(push.x, 0.0, push.z).normalize();
        let side = flat.cross(Vec3::Y);
        let (low, high) = crash.band.unwrap_or((frame.low.y, frame.high.y));
        let (low, high) = (low.max(frame.low.y), high.min(frame.high.y));
        let middle = 0.5 * (low + high);
        let outline = frame.outline(middle, dents);
        let contact = crash.at.dot(side);
        // Bandes de l'obstacle, et la première tôle qu'elles rencontrent.
        let first = |s: f32| {
            let mut best: Option<f32> = None;
            for (i, a) in outline.iter().enumerate() {
                let b = outline[(i + 1) % outline.len()];
                let (u, v) = (a.dot(side), b.dot(side));
                if (u <= s) == (v <= s) {
                    continue;
                }
                let along = a.lerp(b, (s - u) / (v - u)).dot(flat);
                best = Some(best.map_or(along, |x| x.min(along)));
            }
            best
        };
        let (from, to) = (contact + crash.reach.0, contact + crash.reach.1);
        let count = (((to - from) / STRIP).ceil() as usize).clamp(1, 80);
        let each = ((to - from) / count as f32).max(0.02);
        let strips: Vec<(f32, f32)> = (0..count)
            .filter_map(|i| {
                let s = from + (i as f32 + 0.5) * each;
                first(s).map(|x| (s, x))
            })
            .collect();
        let start = strips.iter().map(|(_, x)| *x).reduce(f32::min)?;
        let gaps: Vec<f32> = strips.iter().map(|(_, x)| x - start).collect();
        let across = size.x * flat.x.abs() + size.z * flat.z.abs();
        // Un poteau plie la traverse du pare-chocs : la tôle travaille plus large que lui.
        let engaged = each * (BEAM / (to - from).max(0.02)).max(1.0);
        depth = stiff.depth(crash.energy, engaged, &gaps, 0.4 * across);
        let touched = || strips.iter().filter(|(_, x)| x - start < depth.max(0.005));
        let left = touched().map(|(s, _)| *s).reduce(f32::min)? - 0.5 * each;
        let right = touched().map(|(s, _)| *s).reduce(f32::max)? + 0.5 * each;
        at = flat * start + side * (0.5 * (left + right)) + Vec3::Y * middle;
        (width, height) = (0.5 * (right - left), 0.5 * (high - low).max(0.05));
    }
    (depth > SCRATCH).then(|| {
        Dent {
            at,
            push,
            depth,
            width,
            height,
        }
        .rounded()
    })
}

/// Ajoute un enfoncement, ou creuse celui qui est déjà là.
fn add_dent(dents: &mut Vec<Dent>, new: Dent) {
    let near = |d: &Dent| {
        let side = d.push.cross(Vec3::Y).normalize_or(Vec3::X);
        d.push.dot(new.push) > 0.94
            && (d.at - new.at).dot(side).abs() < 0.35 * (d.width + new.width)
            && (d.width / new.width.max(0.01))
                .clamp(0.01, 100.0)
                .ln()
                .abs()
                < 0.5
    };
    if let Some(old) = dents.iter_mut().find(|d| near(d)) {
        // La face avait reculé : le nouvel enfoncement s'ajoute à l'ancien.
        old.depth += new.depth;
        old.width = old.width.max(new.width);
        old.height = old.height.max(new.height);
        *old = old.rounded();
    } else if dents.len() < MAX_DENTS {
        dents.push(new);
    } else if let Some(old) = dents
        .iter_mut()
        .min_by(|a, b| a.at.distance(new.at).total_cmp(&b.at.distance(new.at)))
    {
        old.depth = old.depth.max(new.depth);
        *old = old.rounded();
    }
}

/// Déplacement (m) de la tôle à la place d'une pièce : le plus grand de son centre et de ses
/// faces.
fn strain(place: &Place, dents: &[Dent], center: Vec3) -> f32 {
    let (c, half) = (place.center(), (place.high - place.low) * 0.5);
    let pull = |p: Vec3| bent(p, dents, center).distance(p);
    let mut most = pull(c);
    for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
        for sign in [1.0, -1.0] {
            most = most.max(pull(c + axis * half * (sign * 0.8)));
        }
    }
    most
}

/// Déplacements (m) où une pièce se décroche, puis tombe.
fn limits(role: Role) -> Option<(f32, f32)> {
    use Role as R;
    Some(match role {
        R::Hood => (0.22, 0.85),
        R::Trunk => (0.2, 0.8),
        _ if role.is_door() => (0.18, 0.4),
        R::BumperFront | R::BumperRear => (0.12, 0.4),
        R::FenderFl | R::FenderFr | R::FenderRl | R::FenderRr => (0.25, 0.55),
        R::Spoiler => (0.1, 0.25),
        R::MirrorL | R::MirrorR => (0.05, 0.07),
        _ if role.wheel().is_some() => (0.36, 0.36),
        _ => return None,
    })
}

fn drop_part(damage: &mut VehicleDamage, role: Role, out: &mut Outcome) {
    if damage.is_gone(role) {
        return;
    }
    damage.loose.remove(role);
    damage.gone.add(role);
    out.fallen.push(role);
}

fn shatter(damage: &mut VehicleDamage, role: Role, out: &mut Outcome) {
    if !damage.is_gone(role) && damage.broken.add(role) {
        out.shattered.push(role);
    }
}

/// Fissures gardées sur un pare-brise.
const MAX_CRACKS: usize = 6;

fn crack(damage: &mut VehicleDamage, at: Vec3) {
    let at = (at * 1000.0).round() / 1000.0;
    if damage.cracks.len() < MAX_CRACKS && damage.cracks.iter().all(|c| c.distance(at) > 0.08) {
        damage.cracks.push(at);
    }
}

/// Applique un choc.
pub fn strike(frame: &Frame, damage: &mut VehicleDamage, crash: &Crash) -> Outcome {
    let before = damage.clone();
    let mut out = Outcome::default();
    let fresh = dent_of(frame, &damage.dents, crash);
    if let Some(dent) = fresh {
        add_dent(&mut damage.dents, dent);
        // Choc après choc, une voiture finit en crêpe, jamais retournée comme un gant.
        let size = frame.high - frame.low;
        for d in &mut damage.dents {
            d.depth = d.depth.min(0.42 * d.push.abs().dot(size));
        }
    }
    let center = frame.center();
    let dents = std::mem::take(&mut damage.dents);
    // Part de ce choc seul : une pièce déjà pliée ne tombe que si on la refrappe. La plupart
    // sont loin du choc : écartées d'un coup.
    let felt = |place: &Place| {
        fresh
            .filter(|d| d.reaches(place.center(), (place.high - place.low) * 0.5 + 0.01))
            .map_or(0.0, |d| strain(place, std::slice::from_ref(&d), center))
    };
    for (&role, place) in &frame.layout.places {
        if damage.is_gone(role) {
            continue;
        }
        let now = felt(place);
        if role.is_glass() || role.is_light() {
            if !frame.glass {
                continue;
            }
            // Le verre feuilleté du pare-brise se fend ; le verre trempé éclate.
            let (bend, jolt) = if role.is_light() {
                (0.05, 25.0)
            } else if role == Role::Windshield {
                (0.045, 11.0)
            } else {
                (0.045, 19.0)
            };
            if now > bend || crash.jolt > jolt {
                shatter(damage, role, &mut out);
                if role == Role::Windshield {
                    let p = crash.at.clamp(place.low, place.high);
                    crack(damage, p.lerp(place.center(), 0.4));
                }
            }
            continue;
        }
        let Some((loose, gone)) = limits(role) else {
            continue;
        };
        let (loose, gone) = (loose * frame.hold, gone * frame.hold);
        let hung = damage.loose.has(role);
        // Une pièce qui pend part au choc suivant, même léger.
        let shaken = hung && (now > 0.03 || crash.jolt > 5.0 * frame.hold);
        if shaken {
            drop_part(damage, role, &mut out);
            continue;
        }
        if now <= 0.01 {
            continue;
        }
        let moved = strain(place, &dents, center);
        if moved > gone {
            drop_part(damage, role, &mut out);
        } else if role.hangs() && moved > loose {
            damage.loose.add(role);
        }
    }
    if frame.fire
        && let Some(place) = frame.place(Role::Engine)
        && damage.engine != EngineTrouble::Burnt
        && felt(&place) > 0.01
    {
        let moved = strain(&place, &dents, center);
        if moved > 0.62 * frame.hold {
            damage.engine = EngineTrouble::Fire;
        } else if moved > 0.24 * frame.hold && damage.engine == EngineTrouble::None {
            damage.engine = EngineTrouble::Smoke;
        }
    }
    damage.dents = dents;
    out.changed = *damage != before;
    out
}

/// Balle ou petit projectile au point `at`, dans la direction `way` : vitre, feu, pneu ou
/// trou dans la tôle. Renvoie la roue touchée.
pub fn pierce(
    frame: &Frame,
    damage: &mut VehicleDamage,
    at: Vec3,
    way: Vec3,
    energy: f32,
) -> (Outcome, Option<usize>) {
    let before = damage.clone();
    let mut out = Outcome::default();
    // Première pièce de verre ou roue sur le trajet, à l'intérieur de la caisse.
    let mut best: Option<(f32, Role)> = None;
    for (&role, place) in &frame.layout.places {
        let fragile = frame.glass && (role.is_glass() || role.is_light());
        if damage.is_gone(role) || !(fragile || role.wheel().is_some()) {
            continue;
        }
        if damage.broken.has(role) && role != Role::Windshield {
            continue;
        }
        let half = ((place.high - place.low) * 0.5).max(Vec3::splat(0.03));
        if let Some(t) = through(at - way * 0.3, way, place.center(), half)
            && t < 1.2
            && best.is_none_or(|(b, _)| t < b)
        {
            best = Some((t, role));
        }
    }
    let mut wheel = None;
    match best {
        Some((_, role)) if role.wheel().is_some() => wheel = role.wheel(),
        Some((t, role)) => {
            shatter(damage, role, &mut out);
            if role == Role::Windshield {
                crack(damage, at + way * (t - 0.3));
            }
        }
        None => {
            // Une balle marque la tôle sur quelques centimètres.
            let depth = (energy / 60_000.0).clamp(0.0, 0.06);
            if depth > SCRATCH {
                add_dent(
                    &mut damage.dents,
                    Dent {
                        at,
                        push: way,
                        depth,
                        width: 0.01,
                        height: 0.01,
                    }
                    .rounded(),
                );
            }
            if frame.fire
                && damage.engine == EngineTrouble::None
                && let Some(place) = frame.place(Role::Engine)
                && through(at, way, place.center(), (place.high - place.low) * 0.5)
                    .is_some_and(|t| t < 1.0)
            {
                damage.engine = EngineTrouble::Smoke;
            }
        }
    }
    out.changed = *damage != before;
    (out, wheel)
}

/// Distance où une demi-droite entre dans une boîte.
fn through(from: Vec3, way: Vec3, center: Vec3, half: Vec3) -> Option<f32> {
    let inv = 1.0 / way;
    let (a, b) = ((center - half - from) * inv, (center + half - from) * inv);
    let (near, far) = (a.min(b).max_element(), a.max(b).min_element());
    (far >= near.max(0.0)).then_some(near.max(0.0))
}

/// Souffle de `pressure` pascals venu de `from` (repère du véhicule) : les vitres cèdent vers
/// 7 kPa, la tôle se creuse vers 35 kPa.
pub fn blast(frame: &Frame, damage: &mut VehicleDamage, from: Vec3, pressure: f32) -> Outcome {
    let before = damage.clone();
    let mut out = Outcome::default();
    if frame.glass && pressure > 7_000.0 {
        let glass: Vec<Role> = frame
            .layout
            .places
            .keys()
            .copied()
            .filter(|r| r.is_glass() || r.is_light() && pressure > 30_000.0)
            .collect();
        for role in glass {
            shatter(damage, role, &mut out);
        }
        if let Some(p) = frame.layout.places.get(&Role::Windshield) {
            crack(damage, p.center());
        }
    }
    if pressure > 35_000.0 {
        let half = (frame.high - frame.low) * 0.5;
        let push = (frame.center() - from).try_normalize().unwrap_or(Vec3::Y);
        let push = Vec3::new(push.x, 0.0, push.z).normalize_or(Vec3::Z);
        // Travail du souffle sur la face, comme un choc qui la pousse d'autant.
        let depth = ((pressure - 35_000.0) / 600_000.0).min(0.6) / frame.stiffness.max(0.05);
        let across = half.x * push.z.abs() + half.z * push.x.abs();
        let stiff = frame.face(push);
        let crash = Crash {
            at: frame.center() - push * (half.x * push.x.abs() + half.z * push.z.abs()),
            push,
            energy: stiff.energy(depth) * 2.0 * across,
            jolt: pressure / 20_000.0,
            reach: (-across, across),
            band: None,
        };
        let more = strike(frame, damage, &crash);
        out.fallen.extend(more.fallen);
        out.shattered.extend(more.shattered);
    }
    out.changed = *damage != before;
    out
}

/// Le vent de la route finit d'arracher ce qui pend : capot au-dessus de 100 km/h, le reste
/// plus tard.
pub fn torn_by_wind(damage: &mut VehicleDamage, speed: f32, hold: f32) -> Outcome {
    let mut out = Outcome::default();
    let loose = damage.loose;
    for role in loose.iter() {
        let limit = match role {
            Role::Hood => 28.0,
            Role::Trunk => 38.0,
            _ => 33.0,
        };
        if speed > limit * hold {
            drop_part(damage, role, &mut out);
            out.changed = true;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::damage::crush::absorbed;

    const LOW: Vec3 = Vec3::new(-0.9, -0.35, -2.2);
    const HIGH: Vec3 = Vec3::new(0.9, 0.95, 2.2);

    fn full_layout() -> Layout {
        let place = |r: &Role| (*r, usual_place(*r, LOW, HIGH));
        Layout {
            places: Role::ALL.iter().map(place).collect(),
            blades: Vec::new(),
        }
    }

    fn frame(layout: &Layout) -> Frame<'_> {
        Frame {
            low: LOW,
            high: HIGH,
            layout,
            stiffness: 1.0,
            hold: 1.0,
            glass: true,
            fire: true,
        }
    }

    fn wall(kmh: f32) -> Crash {
        let v = kmh / 3.6;
        Crash {
            at: Vec3::new(0.0, 0.3, -2.2),
            push: Vec3::Z,
            energy: absorbed(v, 1.0 / 1500.0),
            jolt: v,
            reach: (-1.5, 1.5),
            band: None,
        }
    }

    #[test]
    fn a_wall_at_city_speed_ruins_the_front_only() {
        let layout = full_layout();
        let mut d = VehicleDamage::default();
        let out = strike(&frame(&layout), &mut d, &wall(50.0));
        assert!(out.changed && d.dents.len() == 1, "{d:?}");
        let dent = d.dents[0];
        assert!((0.4..0.65).contains(&dent.depth), "{dent:?}");
        assert!(dent.width > 0.7 && dent.at.x.abs() < 0.05);
        assert!(d.broken.has(Role::HeadlightL) && d.broken.has(Role::HeadlightR));
        assert!(!d.broken.has(Role::TaillightL));
        assert!(d.is_gone(Role::BumperFront) && !d.is_gone(Role::BumperRear));
        assert!(d.loose.has(Role::Hood), "{d:?}");
        assert!(
            !d.is_gone(Role::DoorFl) && !d.is_gone(Role::WheelFl),
            "{d:?}"
        );
        assert_eq!(d.engine, EngineTrouble::Smoke);
    }

    #[test]
    fn a_parking_knock_leaves_the_parts_on() {
        let layout = full_layout();
        let mut d = VehicleDamage::default();
        strike(&frame(&layout), &mut d, &wall(9.0));
        assert!(d.gone.is_none() && d.loose.is_none(), "{d:?}");
        assert_eq!(d.engine, EngineTrouble::None);
    }

    #[test]
    fn a_pole_cuts_deeper_than_a_wall() {
        let layout = full_layout();
        let deep = |reach: f32| {
            let crash = Crash {
                reach: (-reach, reach),
                ..wall(50.0)
            };
            dent_of(&frame(&layout), &[], &crash).unwrap()
        };
        let (pole, wall) = (deep(0.15), deep(1.5));
        assert!(pole.depth > 1.4 * wall.depth, "{pole:?} {wall:?}");
        assert!(pole.width < 0.2);
    }

    #[test]
    fn a_side_hit_tears_the_door_and_its_window() {
        let layout = full_layout();
        let mut d = VehicleDamage::default();
        let crash = Crash {
            at: Vec3::new(-0.9, 0.0, -0.3),
            push: Vec3::X,
            energy: 90_000.0,
            jolt: 8.0,
            reach: (-0.8, 0.8),
            band: Some((-0.2, 0.4)),
        };
        let out = strike(&frame(&layout), &mut d, &crash);
        assert!(d.is_gone(Role::DoorFl), "{d:?}");
        assert!(d.is_gone(Role::WindowFl) && d.is_gone(Role::MirrorL));
        assert!(out.fallen.contains(&Role::DoorFl));
        assert!(!d.is_gone(Role::DoorFr) && !d.broken.has(Role::HeadlightR));
    }

    #[test]
    fn a_loose_part_falls_at_the_next_hit_or_in_the_wind() {
        let layout = full_layout();
        let mut d = VehicleDamage::default();
        d.loose.add(Role::Hood);
        assert!(torn_by_wind(&mut d.clone(), 20.0, 1.0).fallen.is_empty());
        assert_eq!(torn_by_wind(&mut d.clone(), 40.0, 1.0).fallen, [Role::Hood]);
        strike(&frame(&layout), &mut d, &wall(25.0));
        assert!(d.is_gone(Role::Hood));
    }

    #[test]
    fn bullets_break_glass_and_find_tyres() {
        let layout = full_layout();
        let f = frame(&layout);
        let mut d = VehicleDamage::default();
        let (_, wheel) = pierce(&f, &mut d, Vec3::new(0.0, 0.6, -2.2), Vec3::Z, 1800.0);
        assert_eq!(wheel, None);
        assert!(
            d.broken.has(Role::Windshield) || !d.dents.is_empty(),
            "{d:?}"
        );
        let glass = layout.places[&Role::WindowFl].center();
        pierce(
            &f,
            &mut d,
            Vec3::new(-0.9, glass.y, glass.z),
            Vec3::X,
            1800.0,
        );
        assert!(d.broken.has(Role::WindowFl), "{d:?}");
        let tyre = layout.places[&Role::WheelRr].center();
        let (_, wheel) = pierce(
            &f,
            &mut d,
            Vec3::new(0.9, tyre.y, tyre.z),
            Vec3::NEG_X,
            1800.0,
        );
        assert_eq!(wheel, Some(3));
    }

    #[test]
    fn many_hits_stay_bounded() {
        let layout = full_layout();
        let f = frame(&layout);
        let mut d = VehicleDamage::default();
        for i in 0..400 {
            let a = i as f32 * 0.7;
            let push = -Vec3::new(a.cos(), 0.0, a.sin());
            let crash = Crash {
                at: Vec3::new(a.cos() * 0.9, 0.2, a.sin() * 2.2),
                push,
                energy: 20_000.0,
                jolt: 5.0,
                reach: (-0.3, 0.3),
                band: None,
            };
            strike(&f, &mut d, &crash);
        }
        assert!(d.dents.len() <= MAX_DENTS);
        assert!(d.dents.iter().all(Dent::is_sound), "{:?}", d.dents);
        let p = bent(Vec3::new(0.9, 0.2, 0.0), &d.dents, f.center());
        assert!(p.is_finite());
    }

    #[test]
    fn a_blast_blows_the_windows() {
        let layout = full_layout();
        let f = frame(&layout);
        let mut d = VehicleDamage::default();
        assert!(!blast(&f, &mut d, Vec3::X * 20.0, 3_000.0).changed);
        blast(&f, &mut d, Vec3::X * 20.0, 12_000.0);
        assert!(d.broken.has(Role::RearWindow) && d.dents.is_empty());
        blast(&f, &mut d, Vec3::X * 4.0, 200_000.0);
        assert!(!d.dents.is_empty());
    }
}
