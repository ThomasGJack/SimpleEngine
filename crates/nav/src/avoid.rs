//! Évitement anticipé (phase 139).
//!
//! Chaque agent choisit la vitesse la plus proche de celle qu'il veut parmi celles qui ne
//! mènent à aucune collision avant `horizon` secondes, en supposant que l'autre fait la moitié
//! de l'effort (évitement réciproque ORCA, d'après van den Berg, Guy, Lin et Manocha,
//! « Reciprocal n-body collision avoidance », 2011 ; réécrit d'après l'article). Une passe
//! d'écartement ([`separate`]) garantit ensuite que deux corps ne se chevauchent pas, même
//! quand la foule est trop dense pour qu'une vitesse sûre existe.
//!
//! Fonctions pures : même entrée, même sortie, appelables depuis plusieurs fils.

use glam::Vec2;

/// Voisins pris en compte au plus : les plus proches suffisent, même dans une foule dense.
pub(crate) const MAX_NEIGHBORS: usize = 12;

/// Voisin vu par un agent.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Neighbor {
    /// De l'agent vers le voisin (m).
    pub offset: Vec2,
    /// Vitesse du voisin (m/s).
    pub velocity: Vec2,
    /// Somme des deux rayons (m).
    pub radius: f32,
    /// Part de l'effort faite par l'agent : 0,5 si l'autre évite aussi, 1 sinon.
    pub share: f32,
}

/// Les voisins les plus proches, sans allocation.
#[derive(Debug, Default)]
pub(crate) struct Nearest {
    items: [(f32, u64, Neighbor); MAX_NEIGHBORS],
    len: usize,
}

impl Nearest {
    /// Ajoute un voisin ; le plus lointain sort quand la liste est pleine. `id` départage deux
    /// voisins à la même distance.
    pub(crate) fn push(&mut self, id: u64, n: Neighbor) {
        let key = (n.offset.length() - n.radius, id);
        let before = |a: &(f32, u64, Neighbor)| a.0.total_cmp(&key.0).then(a.1.cmp(&key.1)).is_lt();
        let at = self.items[..self.len].partition_point(before);
        if at >= MAX_NEIGHBORS {
            return;
        }
        self.len = (self.len + 1).min(MAX_NEIGHBORS);
        self.items[at..self.len].rotate_right(1);
        self.items[at] = (key.0, id, n);
    }

    fn iter(&self) -> impl Iterator<Item = &Neighbor> {
        self.items[..self.len].iter().map(|(_, _, n)| n)
    }
}

/// Demi-plan des vitesses permises : à gauche de `dir`, qui passe par `point`.
#[derive(Debug, Clone, Copy, Default)]
struct HalfPlane {
    point: Vec2,
    dir: Vec2,
}

impl HalfPlane {
    /// Violation de `v` (m/s ; négatif ou nul : permise).
    fn excess(&self, v: Vec2) -> f32 {
        self.dir.perp_dot(self.point - v)
    }
}

/// Vitesses que `n` interdit à un agent qui va à `velocity`.
fn half_plane(velocity: Vec2, n: &Neighbor, horizon: f32, dt: f32) -> HalfPlane {
    let relative = velocity - n.velocity;
    let dist2 = n.offset.length_squared();
    let r2 = n.radius * n.radius;
    // Écarter la vitesse relative du disque de rayon `radius / t` centré sur `offset / t`.
    let from_disc = |t: f32| {
        let w = relative - n.offset / t;
        let len = w.length();
        let unit = if len > 1e-6 { w / len } else { Vec2::X };
        (Vec2::new(unit.y, -unit.x), unit * (n.radius / t - len))
    };
    let (dir, change) = if dist2 <= r2 {
        // Déjà en contact : se séparer en un tick.
        from_disc(dt)
    } else {
        let w = relative - n.offset / horizon;
        let along = w.dot(n.offset);
        if along < 0.0 && along * along > r2 * w.length_squared() {
            from_disc(horizon)
        } else {
            // Contourner par le côté le plus proche : tangente au disque.
            let leg = (dist2 - r2).sqrt();
            let (x, y) = (n.offset.x, n.offset.y);
            let dir = if n.offset.perp_dot(w) > 0.0 {
                Vec2::new(x * leg - y * n.radius, x * n.radius + y * leg) / dist2
            } else {
                -Vec2::new(x * leg + y * n.radius, y * leg - x * n.radius) / dist2
            };
            (dir, dir * relative.dot(dir) - relative)
        }
    };
    HalfPlane {
        point: velocity + change * n.share,
        dir,
    }
}

/// Meilleure vitesse sur la droite `planes[at]`, dans le disque `max` et les demi-plans d'avant.
fn on_line(
    planes: &[HalfPlane],
    at: usize,
    max: f32,
    wanted: Vec2,
    direction_only: bool,
) -> Option<Vec2> {
    let HalfPlane { point, dir } = planes[at];
    let along = point.dot(dir);
    let disc = along * along + max * max - point.length_squared();
    if disc < 0.0 {
        return None;
    }
    let (mut low, mut high) = (-along - disc.sqrt(), -along + disc.sqrt());
    for p in &planes[..at] {
        let den = dir.perp_dot(p.dir);
        let num = p.dir.perp_dot(point - p.point);
        if den.abs() <= 1e-6 {
            if num < 0.0 {
                return None;
            }
            continue;
        }
        let t = num / den;
        if den >= 0.0 {
            high = high.min(t);
        } else {
            low = low.max(t);
        }
        if low > high {
            return None;
        }
    }
    let t = if direction_only {
        if wanted.dot(dir) > 0.0 { high } else { low }
    } else {
        dir.dot(wanted - point).clamp(low, high)
    };
    Some(point + dir * t)
}

/// Vitesse permise la plus proche de `wanted` ; `Err` : premier demi-plan impossible à
/// respecter et meilleure vitesse d'avant.
fn best(
    planes: &[HalfPlane],
    max: f32,
    wanted: Vec2,
    direction_only: bool,
) -> Result<Vec2, (usize, Vec2)> {
    let mut v = if direction_only {
        wanted * max
    } else {
        wanted.clamp_length_max(max)
    };
    for (i, p) in planes.iter().enumerate() {
        if p.excess(v) > 0.0 {
            match on_line(planes, i, max, wanted, direction_only) {
                Some(new) => v = new,
                None => return Err((i, v)),
            }
        }
    }
    Ok(v)
}

/// Foule trop dense pour respecter tous les demi-plans : vitesse qui les viole le moins.
fn least_bad(planes: &[HalfPlane], from: usize, max: f32, start: Vec2) -> Vec2 {
    let mut v = start;
    let mut worst = 0.0;
    for (i, p) in planes.iter().enumerate().skip(from) {
        if p.excess(v) <= worst {
            continue;
        }
        let mut projected = [HalfPlane::default(); MAX_NEIGHBORS];
        let mut len = 0;
        for q in &planes[..i] {
            let det = p.dir.perp_dot(q.dir);
            let point = if det.abs() <= 1e-6 {
                if p.dir.dot(q.dir) > 0.0 {
                    continue;
                }
                (p.point + q.point) * 0.5
            } else {
                p.point + p.dir * (q.dir.perp_dot(p.point - q.point) / det)
            };
            projected[len] = HalfPlane {
                point,
                dir: (q.dir - p.dir).normalize_or_zero(),
            };
            len += 1;
        }
        if let Ok(new) = best(&projected[..len], max, Vec2::new(-p.dir.y, p.dir.x), true) {
            v = new;
        }
        worst = p.excess(v);
    }
    v
}

/// Vitesse à prendre : la plus proche de `wanted` (norme au plus `max`) sans collision avant
/// `horizon` secondes avec les voisins.
pub(crate) fn avoid(
    velocity: Vec2,
    wanted: Vec2,
    max: f32,
    neighbors: &Nearest,
    horizon: f32,
    dt: f32,
) -> Vec2 {
    let mut planes = [HalfPlane::default(); MAX_NEIGHBORS];
    for (plane, n) in planes.iter_mut().zip(neighbors.iter()) {
        *plane = half_plane(velocity, n, horizon, dt);
    }
    let planes = &planes[..neighbors.len];
    match best(planes, max, wanted, false) {
        Ok(v) => v,
        Err((at, v)) => least_bad(planes, at, max, v),
    }
}

/// Écart à ajouter à un corps en `p` qui touche un corps en `other` : `share` de ce qui manque.
pub(crate) fn separate(p: Vec2, other: Vec2, radius: f32, share: f32, first: bool) -> Vec2 {
    let d = p - other;
    let dist = d.length();
    if dist >= radius {
        return Vec2::ZERO;
    }
    let away = if dist > 1e-4 {
        d / dist
    } else if first {
        Vec2::X
    } else {
        Vec2::NEG_X
    };
    away * (radius - dist) * share
}

/// Carte grossière de la foule : combien de monde par mètre carré et dans quel sens. Sert à
/// choisir sa file de loin, comme un piéton qui se range derrière ceux qui vont dans son sens.
#[derive(Debug, Default)]
pub(crate) struct Currents {
    /// Cases occupées : clé, nombre de corps, somme des vitesses.
    cells: Vec<(u64, f32, Vec2)>,
    /// Table de hachage des cases : rang dans `cells` plus un, zéro si libre.
    slots: Vec<u32>,
    /// Case et vitesse de chacun, puis rang de sa case.
    bodies: Vec<(u64, Vec2)>,
    homes: Vec<u32>,
    /// Fin de chaque case dans `speeds`, où les vitesses se suivent case par case.
    ends: Vec<u32>,
    speeds: Vec<Vec2>,
}

/// Côté d'une case (m).
const CURRENT_CELL: f32 = 1.0;
/// Écarts latéraux essayés (m), du plus direct au plus large.
const LANES: [f32; 7] = [0.0, 0.8, -0.8, 1.6, -1.6, 2.6, -2.6];
/// Distances regardées devant soi (m).
const AHEAD: [f32; 7] = [1.0, 2.0, 3.0, 4.0, 5.5, 7.0, 9.0];

impl Currents {
    fn key(p: Vec2, y: f32) -> u64 {
        let part = |v: f32, size: f32| ((v / size).floor() as i32 as u32) & 0x3F_FFFF;
        (u64::from(part(y, 3.0) & 0xF_FFFF) << 44)
            | (u64::from(part(p.x, CURRENT_CELL)) << 22)
            | u64::from(part(p.y, CURRENT_CELL))
    }

    /// Relit la foule : position, hauteur et vitesse de chacun.
    pub(crate) fn rebuild(&mut self, bodies: impl Iterator<Item = (Vec2, f32, Vec2)>) {
        let Self {
            cells,
            slots,
            bodies: found,
            homes,
            ends,
            speeds,
        } = self;
        found.clear();
        found.extend(bodies.map(|(p, y, v)| (Self::key(p, y), v)));
        slots.clear();
        slots.resize((found.len() * 2).next_power_of_two(), 0);
        cells.clear();
        homes.clear();
        for &(key, _) in found.iter() {
            let mut slot = Self::slot(key, slots.len());
            let home = loop {
                match slots[slot] {
                    0 => {
                        cells.push((key, 0.0, Vec2::ZERO));
                        slots[slot] = cells.len() as u32;
                        break cells.len() - 1;
                    }
                    rank if cells[rank as usize - 1].0 == key => break rank as usize - 1,
                    _ => slot = (slot + 1) & (slots.len() - 1),
                }
            };
            cells[home].1 += 1.0;
            homes.push(home as u32);
        }
        // Vitesses rangées case par case, puis par valeur : la somme ne dépend pas de l'ordre
        // d'arrivée.
        ends.clear();
        let mut end = 0;
        for cell in cells.iter() {
            ends.push(end);
            end += cell.1 as u32;
        }
        speeds.clear();
        speeds.resize(found.len(), Vec2::ZERO);
        for (&home, &(_, v)) in homes.iter().zip(found.iter()) {
            let at = &mut ends[home as usize];
            speeds[*at as usize] = v;
            *at += 1;
        }
        let mut start = 0;
        for (cell, &end) in cells.iter_mut().zip(ends.iter()) {
            let group = &mut speeds[start..end as usize];
            group.sort_unstable_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
            let mut sum = group[0];
            for v in &group[1..] {
                sum += *v;
            }
            cell.2 = sum;
            start = end as usize;
        }
    }

    /// Première place à regarder pour une case, dans une table de `len` places (puissance de 2).
    fn slot(key: u64, len: usize) -> usize {
        let mixed = key.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        (mixed >> 32) as usize & (len - 1)
    }

    fn at(&self, p: Vec2, y: f32) -> Option<(f32, Vec2)> {
        if self.cells.is_empty() {
            return None;
        }
        let key = Self::key(p, y);
        let mut slot = Self::slot(key, self.slots.len());
        loop {
            let rank = self.slots[slot] as usize;
            let cell = self.cells.get(rank.checked_sub(1)?)?;
            if cell.0 == key {
                return Some((cell.1, cell.2 / cell.1));
            }
            slot = (slot + 1) & (self.slots.len() - 1);
        }
    }

    /// Décalage (m, positif à droite) de la file la moins gênée pour aller vers `dir`. `side` :
    /// côté préféré (1 à droite) ; `open` dit si l'on peut marcher en un point.
    pub(crate) fn lane(
        &self,
        pos: Vec2,
        y: f32,
        dir: Vec2,
        velocity: Vec2,
        side: f32,
        open: impl Fn(Vec2) -> bool,
    ) -> f32 {
        let right = dir.perp();
        // Gêne d'une file : ceux qu'on y croiserait, ou qu'on y dépasserait.
        let trouble = |offset: f32| {
            let mut cost = 0.0;
            for d in AHEAD {
                let p = pos + dir * d + right * offset * (d / 2.0).min(1.0);
                if let Some((count, v)) = self.at(p, y) {
                    let against = (1.0 - v.dot(dir) / 1.4).clamp(0.0, 2.0);
                    cost += count * against * against / (1.0 + d * 0.25);
                }
                if offset != 0.0 && d <= 3.0 && !open(p) {
                    cost += 4.0;
                }
            }
            cost
        };
        let straight = trouble(0.0);
        if straight < 0.3 {
            return 0.0;
        }
        // On garde son choix : la file vers laquelle on va déjà coûte un peu moins.
        let drift = velocity.dot(right);
        let mut found = (straight, 0.0);
        for offset in LANES.into_iter().skip(1) {
            let cost = trouble(offset) + offset.abs() * 0.25
                - offset.signum() * side * 0.3
                - (drift * offset.signum()).clamp(-0.4, 0.4);
            if cost < found.0 {
                found = (cost, offset);
            }
        }
        found.1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(offset: Vec2, velocity: Vec2, share: f32) -> Nearest {
        let mut n = Nearest::default();
        n.push(
            1,
            Neighbor {
                offset,
                velocity,
                radius: 0.5,
                share,
            },
        );
        n
    }

    #[test]
    fn nobody_ahead_keeps_the_wanted_speed() {
        let v = Vec2::new(1.4, 0.0);
        assert_eq!(avoid(v, v, 1.4, &Nearest::default(), 2.0, 0.05), v);
        // Quelqu'un derrière, qui s'éloigne : rien à faire.
        let behind = seen(Vec2::new(-2.0, 0.0), Vec2::new(-1.4, 0.0), 0.5);
        assert!((avoid(v, v, 1.4, &behind, 2.0, 0.05) - v).length() < 1e-4);
    }

    #[test]
    fn two_people_face_to_face_pass_without_touching() {
        let (mut a, mut b) = (Vec2::new(-5.0, 0.0), Vec2::new(5.0, 0.05));
        let (mut va, mut vb) = (Vec2::X * 1.4, Vec2::NEG_X * 1.4);
        let mut closest = f32::MAX;
        for _ in 0..200 {
            let na = avoid(va, Vec2::X * 1.4, 1.5, &seen(b - a, vb, 0.5), 2.0, 0.05);
            let nb = avoid(vb, Vec2::NEG_X * 1.4, 1.5, &seen(a - b, va, 0.5), 2.0, 0.05);
            (va, vb) = (na, nb);
            a += va * 0.05;
            b += vb * 0.05;
            closest = closest.min(a.distance(b));
        }
        assert!(closest > 0.48, "écart minimal {closest} m");
        assert!(a.x > 5.0 && b.x < -5.0, "ils sont passés : {a} {b}");
    }

    #[test]
    fn a_crowd_all_around_still_gives_a_finite_speed() {
        let mut n = Nearest::default();
        for i in 0..20 {
            let a = i as f32 * 0.7;
            n.push(
                i,
                Neighbor {
                    offset: Vec2::from_angle(a) * 0.45,
                    velocity: -Vec2::from_angle(a),
                    radius: 0.5,
                    share: 0.5,
                },
            );
        }
        let v = avoid(Vec2::X, Vec2::X * 1.4, 1.5, &n, 2.0, 0.05);
        assert!(v.is_finite() && v.length() <= 1.51, "{v}");
    }
}
