//! Contact entre les corps d'une foule serrée (phase 203).
//!
//! Vu de dessus, une personne debout est un rectangle arrondi large comme ses épaules
//! (46 × 28 cm). Deux corps qui se touchent se repoussent comme deux ressorts amortis, avec la
//! raideur de Helbing, Farkas et Vicsek (« Simulating dynamical features of escape panic »,
//! Nature, 2000 : 1,2 × 10⁵ N/m), et frottent l'un contre l'autre. La force passe donc d'un rang
//! à l'autre sans règle à part : la pression devant une porte, l'arche et la vague de foule en
//! sortent toutes seules.
//!
//! Chaque tick est découpé en [`SUBSTEPS`] pas ; pendant un pas, chacun ne lit que l'état du
//! pas précédent et n'écrit que le sien : même résultat quel que soit le nombre de fils.

use glam::Vec2;

use super::walls::Walls;

/// Pas de calcul du contact par tick.
pub(crate) const SUBSTEPS: usize = 10;
/// Raideur d'un corps comprimé (N/m ; Helbing et al., 2000).
pub(crate) const STIFFNESS: f32 = 1.2e5;
/// Part de l'amortissement critique d'un choc entre deux corps (estimée).
const DAMPING: f32 = 0.7;
/// Frottement de vêtement contre vêtement ou contre un mur (coefficient de Coulomb, estimé).
const FRICTION: f32 = 0.4;
/// Glissement (m/s) à partir duquel le frottement est complet.
const SLIP: f32 = 0.1;
/// Demi-largeur du segment d'un corps debout : avec [`RADIUS`], 46 cm d'épaules.
pub(crate) const HALF: f32 = 0.09;
/// Rayon de l'arrondi d'un corps debout : 28 cm d'avant en arrière.
pub(crate) const RADIUS: f32 = 0.14;
/// Rayon d'un corps ramassé ou allongé.
pub(crate) const LYING_RADIUS: f32 = 0.2;
/// Demi-longueur du segment d'un corps allongé : 1,7 m de la tête aux pieds.
pub(crate) const LYING_HALF: f32 = 0.65;
/// Masse d'une personne (kg).
pub(crate) const MASS: f32 = 75.0;
/// Temps mis à prendre la vitesse voulue (s).
const REACTION: f32 = 0.3;
/// Temps mis à orienter ses épaules (s).
const TURN: f32 = 0.25;
/// Écart (m) auquel on se rattrape à son voisin au lieu de tomber.
const HOLD_M: f32 = 0.12;
/// Marge de recherche des contacts d'un tick (m) : ce que deux corps peuvent parcourir l'un
/// vers l'autre entre deux relevés des voisins.
const MARGIN: f32 = 0.25;

/// Une personne pendant le calcul du contact.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Body {
    pub pos: Vec2,
    pub y: f32,
    pub velocity: Vec2,
    /// Lacet (rad), convention du moteur : 0 regarde vers −Z.
    pub yaw: f32,
    pub spin: f32,
    /// Demi-longueur du segment, en travers des épaules, ou le long du corps allongé.
    pub half: f32,
    pub radius: f32,
    /// Allongé ou en train de tomber : le segment suit l'axe tête-pieds.
    pub lying: bool,
    /// Vitesse voulue (m/s) et lacet voulu.
    pub want: Vec2,
    pub want_yaw: f32,
    /// Force que ses jambes peuvent donner (N).
    pub grip: f32,
    /// Force de contact reçue, moyennée sur le tick (N, somme des appuis).
    pub force: f32,
    /// Vitesse donnée par les autres pendant le tick (m/s).
    pub shoved: Vec2,
    /// La part donnée par des corps au sol : elle retient les pieds.
    pub tripped: Vec2,
    /// Ce que ses voisins retiennent s'il tombe : somme des normales d'appui.
    pub held_up: Vec2,
    /// Pas calculé ici (joueur, autre PNJ) : il pousse sans être poussé.
    pub guest: bool,
}

impl Body {
    pub(crate) fn standing(pos: Vec2, y: f32) -> Self {
        Self {
            pos,
            y,
            velocity: Vec2::ZERO,
            yaw: 0.0,
            spin: 0.0,
            half: HALF,
            radius: RADIUS,
            lying: false,
            want: Vec2::ZERO,
            want_yaw: 0.0,
            grip: 300.0,
            force: 0.0,
            shoved: Vec2::ZERO,
            tripped: Vec2::ZERO,
            held_up: Vec2::ZERO,
            guest: false,
        }
    }

    pub(crate) fn shape(&self) -> Shape {
        let front = front(self.yaw);
        let axis = if self.lying { front } else { front.perp() };
        Shape {
            pos: self.pos,
            arm: axis * self.half,
            radius: self.radius,
            y: self.y,
            velocity: self.velocity,
            spin: self.spin,
            low: self.lying,
        }
    }

    /// Tour du corps, vu de dessus (m).
    pub(crate) fn outline(&self) -> f32 {
        std::f32::consts::TAU * self.radius + 4.0 * self.half
    }

    /// Inertie autour de la verticale (kg m²), celle d'un rectangle plein.
    fn inertia(&self) -> f32 {
        let (long, wide) = (2.0 * (self.half + self.radius), 2.0 * self.radius);
        MASS * (long * long + wide * wide) / 12.0
    }
}

/// Direction du regard pour un lacet.
pub(crate) fn front(yaw: f32) -> Vec2 {
    let (s, c) = yaw.sin_cos();
    Vec2::new(-s, -c)
}

/// Lacet qui regarde vers `dir`.
pub(crate) fn yaw_of(dir: Vec2) -> f32 {
    (-dir.x).atan2(-dir.y)
}

/// Écart entre deux angles, de −π à π.
pub(crate) fn turn(from: f32, to: f32) -> f32 {
    let d = (to - from).rem_euclid(std::f32::consts::TAU);
    if d > std::f32::consts::PI {
        d - std::f32::consts::TAU
    } else {
        d
    }
}

/// Contour d'un corps : segment `pos ± arm`, épaissi de `radius`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Shape {
    pub pos: Vec2,
    pub arm: Vec2,
    pub radius: f32,
    pub y: f32,
    pub velocity: Vec2,
    pub spin: f32,
    /// Au sol, ou en train d'y aller.
    pub low: bool,
}

/// Un appui : normale qui repousse le premier corps, enfoncement (m) et bras de levier depuis
/// son centre.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Touch {
    pub normal: Vec2,
    pub depth: f32,
    pub lever: Vec2,
}

/// Point du segment `pos ± arm` le plus proche de `p`.
fn on_segment(pos: Vec2, arm: Vec2, p: Vec2) -> Vec2 {
    let len2 = arm.length_squared();
    if len2 < 1e-10 {
        return pos;
    }
    pos + arm * ((p - pos).dot(arm) / len2).clamp(-1.0, 1.0)
}

/// Écart (m) entre deux corps ; négatif : ils s'enfoncent l'un dans l'autre.
pub(crate) fn gap(a: &Shape, b: &Shape) -> f32 {
    touch(a, b, f32::INFINITY).map_or(f32::INFINITY, |t| -t.depth)
}

/// Appui de `b` sur `a` s'ils sont à moins de `reach` l'un de l'autre.
pub(crate) fn touch(a: &Shape, b: &Shape, reach: f32) -> Option<Touch> {
    let between = a.pos - b.pos;
    let size = a.radius + b.radius;
    let far = size + reach + a.arm.length() + b.arm.length();
    if between.length_squared() > far * far {
        return None;
    }
    // Deux segments qui ne se croisent pas : le plus court passe par l'un des quatre bouts.
    let mut pairs = [(Vec2::ZERO, Vec2::ZERO, f32::MAX); 4];
    for (k, side) in [1.0, -1.0].into_iter().enumerate() {
        let p = a.pos + a.arm * side;
        let q = on_segment(b.pos, b.arm, p);
        pairs[k] = (p, q, p.distance(q));
        let q = b.pos + b.arm * side;
        let p = on_segment(a.pos, a.arm, q);
        pairs[k + 2] = (p, q, p.distance(q));
    }
    let nearest = pairs.iter().map(|p| p.2).fold(f32::MAX, f32::min);
    if nearest - size > reach {
        return None;
    }
    // Côte à côte, plusieurs bouts se valent : l'appui est au milieu, sans sauter de l'un à
    // l'autre d'un pas au suivant.
    let (mut normal, mut lever, mut sum) = (Vec2::ZERO, Vec2::ZERO, 0.0);
    for (p, q, d) in pairs {
        let w = nearest + 0.02 - d;
        if w > 0.0 {
            let n = (p - q).try_normalize().unwrap_or_default();
            normal += n * w;
            lever += (p - n * a.radius - a.pos) * w;
            sum += w;
        }
    }
    let normal = normal
        .try_normalize()
        .or_else(|| between.try_normalize())
        .unwrap_or(Vec2::X);
    Some(Touch {
        normal,
        depth: size - nearest,
        lever: lever / sum.max(1e-6),
    })
}

/// Force d'un appui (N) sur un corps, normale et frottement, d'après la vitesse de glissement.
fn push(t: &Touch, slide: Vec2, damping: f32) -> (Vec2, f32) {
    let toward = -slide.dot(t.normal);
    let normal = (STIFFNESS * t.depth + damping * toward).max(0.0);
    let along = slide + t.normal * toward;
    let speed = along.length();
    let rub = if speed > 1e-5 {
        -along / speed * FRICTION * normal * (speed / SLIP).min(1.0)
    } else {
        Vec2::ZERO
    };
    (t.normal * normal + rub, normal)
}

fn cross(spin: f32, lever: Vec2) -> Vec2 {
    // Lacet positif : de X vers −Z (repère du moteur, `Vec2::y` = Z).
    Vec2::new(lever.y, -lever.x) * spin
}

/// Voisins de chacun, à la suite : `list[start[i]..start[i + 1]]`.
#[derive(Debug, Default)]
pub(crate) struct Contacts {
    pub start: Vec<u32>,
    pub list: Vec<u32>,
}

impl Contacts {
    pub(crate) fn of(&self, i: usize) -> &[u32] {
        &self.list[self.start[i] as usize..self.start[i + 1] as usize]
    }

    /// Relève ceux qui pourraient se toucher pendant le tick. `near` donne les voisins d'une
    /// case ; chaque liste est triée.
    pub(crate) fn rebuild(&mut self, shapes: &[Shape], still: &[Body], grid: &super::grid::Grid) {
        let found = se_core::par_map(shapes, 64, |i, a| {
            let mut near: Vec<u32> = Vec::new();
            if still[i].guest {
                return near;
            }
            let reach = a.radius + a.arm.length() + LYING_HALF + LYING_RADIUS + MARGIN;
            grid.for_each(a.pos, reach.min(1.4), |j| {
                let b = &shapes[j as usize];
                if j as usize != i && (a.y - b.y).abs() < 1.5 && touch(a, b, MARGIN).is_some() {
                    near.push(j);
                }
            });
            near.sort_unstable();
            near
        });
        self.start.clear();
        self.list.clear();
        self.start.push(0);
        for near in &found {
            self.list.extend_from_slice(near);
            self.start.push(self.list.len() as u32);
        }
    }
}

/// Tampons du calcul, gardés d'un tick à l'autre.
#[derive(Debug, Default)]
pub(crate) struct Solver {
    pub contacts: Contacts,
    shapes: Vec<Shape>,
    /// Ceux qui touchent ou frôlent quelque chose : eux seuls passent par les petits pas.
    busy: Vec<u32>,
    busy_bodies: Vec<Body>,
    busy_shapes: Vec<Shape>,
    /// Rang de chacun parmi les occupés.
    rank: Vec<u32>,
    near: Contacts,
}

impl Solver {
    /// Avance tout le monde d'un tick : jambes, contacts, murs.
    pub(crate) fn step(
        &mut self,
        bodies: &mut [Body],
        grid: &super::grid::Grid,
        walls: &Walls,
        dt: f32,
    ) {
        self.shapes.clear();
        self.shapes.extend(bodies.iter().map(Body::shape));
        self.contacts.rebuild(&self.shapes, bodies, grid);
        let contacts = &self.contacts;
        let mut free: Vec<bool> = se_core::par_map(bodies, 128, |i, b| {
            b.guest
                || contacts.of(i).is_empty()
                    && walls
                        .nearest(b.pos, b.y, b.half + b.radius + MARGIN)
                        .is_none()
        });
        for &i in &contacts.list {
            free[i as usize] = false;
        }
        self.busy.clear();
        self.rank.clear();
        for (i, free) in free.iter().enumerate() {
            self.rank.push(self.busy.len() as u32);
            if !free {
                self.busy.push(i as u32);
            }
        }
        se_core::par_for_each_mut(bodies, 256, |i, b| {
            b.force = 0.0;
            b.shoved = Vec2::ZERO;
            b.tripped = Vec2::ZERO;
            b.held_up = Vec2::ZERO;
            if free[i] {
                let me = b.shape();
                advance(b, &me, &[], &[], None, dt, false);
            }
        });
        // Tableaux serrés des occupés : un voisin d'un occupé l'est aussi.
        self.busy_bodies.clear();
        self.busy_bodies
            .extend(self.busy.iter().map(|i| bodies[*i as usize]));
        self.near.start.clear();
        self.near.list.clear();
        self.near.start.push(0);
        for &i in &self.busy {
            let near = self.contacts.of(i as usize).iter();
            self.near.list.extend(near.map(|j| self.rank[*j as usize]));
            self.near.start.push(self.near.list.len() as u32);
        }
        self.busy_shapes.clear();
        self.busy_shapes
            .extend(self.busy_bodies.iter().map(Body::shape));
        let h = dt / SUBSTEPS as f32;
        let near = &self.near;
        for step in 0..SUBSTEPS {
            if step > 0 {
                se_core::par_fill(&self.busy_bodies, &mut self.busy_shapes, 512, |_, b| {
                    b.shape()
                });
            }
            let shapes = &self.busy_shapes;
            se_core::par_for_each_mut(&mut self.busy_bodies, 64, |i, b| {
                advance(b, &shapes[i], near.of(i), shapes, Some(walls), h, step == 0);
            });
        }
        for (b, i) in self.busy_bodies.iter().zip(&self.busy) {
            bodies[*i as usize] = *b;
        }
    }
}

/// Un pas d'une personne. `reach_out` : relève aussi ceux à qui elle peut se rattraper.
fn advance(
    b: &mut Body,
    me: &Shape,
    near: &[u32],
    shapes: &[Shape],
    walls: Option<&Walls>,
    h: f32,
    reach_out: bool,
) {
    if b.guest {
        b.pos += b.velocity * h;
        return;
    }
    let damping = 2.0 * DAMPING * (STIFFNESS * MASS * 0.5).sqrt();
    let (mut force, mut torque, mut load) = (Vec2::ZERO, 0.0, 0.0);
    let (mut trip, mut hold, mut hold_near) = (Vec2::ZERO, Vec2::ZERO, Vec2::ZERO);
    let mut feel = |t: &Touch, slide: Vec2, low: bool| {
        let (f, n) = push(t, slide, damping);
        force += f;
        if low {
            trip += f;
        } else {
            hold += t.normal;
        }
        torque += t.lever.y * f.x - t.lever.x * f.y;
        load += n;
    };
    let reach = if reach_out { HOLD_M } else { 0.0 };
    for &j in near {
        let other = &shapes[j as usize];
        if let Some(t) = touch(me, other, reach) {
            if t.depth <= 0.0 {
                // Assez près pour se rattraper à lui.
                if !other.low {
                    hold_near += t.normal;
                }
                continue;
            }
            let at = me.pos + t.lever - other.pos;
            let slide =
                me.velocity + cross(me.spin, t.lever) - other.velocity - cross(other.spin, at);
            feel(&t, slide, other.low);
        }
    }
    if let Some(walls) = walls {
        walls.touch(me, |t| {
            feel(&t, me.velocity + cross(me.spin, t.lever), false);
        });
    }
    let share = 1.0 / SUBSTEPS as f32;
    b.force += load * share;
    b.shoved += force / MASS * h;
    b.tripped += trip / MASS * h;
    b.held_up += hold * share + hold_near;
    // Les jambes : vers la vitesse voulue, sans dépasser leur force.
    let legs = ((b.want - b.velocity) * (MASS / REACTION)).clamp_length_max(b.grip);
    b.velocity += (force + legs) * (h / MASS);
    let inertia = b.inertia();
    let twist = if b.lying {
        -b.spin * inertia / 0.1
    } else {
        // Ressort amorti critique vers l'orientation voulue.
        let k = 1.0 / (TURN * TURN);
        inertia * (k * turn(b.yaw, b.want_yaw) - 2.0 / TURN * b.spin)
    };
    b.spin = (b.spin + (torque + twist) * h / inertia).clamp(-12.0, 12.0);
    b.pos += b.velocity * h;
    b.yaw += b.spin * h;
}

#[cfg(test)]
mod tests {
    use super::super::grid::Grid;
    use super::*;

    fn run(bodies: &mut Vec<Body>, walls: &Walls, ticks: usize) {
        let mut solver = Solver::default();
        let mut grid = Grid::default();
        for _ in 0..ticks {
            grid.rebuild(1.0, bodies.iter().map(|b| b.pos));
            solver.step(bodies, &grid, walls, 0.05);
        }
    }

    fn deepest(bodies: &[Body]) -> f32 {
        let mut worst = 0.0_f32;
        for (i, a) in bodies.iter().enumerate() {
            for b in &bodies[i + 1..] {
                worst = worst.max(-gap(&a.shape(), &b.shape()));
            }
        }
        worst
    }

    #[test]
    fn yaw_and_front_agree() {
        for a in [0.0, 1.0, -2.5, 3.0] {
            assert!(turn(yaw_of(front(a)), a).abs() < 1e-5);
        }
        // Un appui sur l'épaule droite, vers l'arrière, fait tourner vers la droite.
        let b = Body::standing(Vec2::ZERO, 0.0);
        let right = front(b.yaw).perp();
        let v = cross(1.0, right);
        let e = 1e-3;
        let moved = (front(b.yaw + e).perp() - right) / e;
        assert!((v - moved).length() < 1e-2, "{v} {moved}");
    }

    /// Une file de dix personnes contre un mur ; celle du fond pousse de 300 N : le mur reçoit
    /// ces 300 N, plus ce que poussent les autres (rien ici).
    #[test]
    fn a_push_goes_through_the_ranks() {
        let walls = Walls::boxes(&[(Vec2::new(0.0, -0.5), Vec2::new(3.0, 0.5))]);
        let mut bodies: Vec<Body> = (0..10)
            .map(|i| Body::standing(Vec2::new(0.0, 0.14 + i as f32 * 0.28), 0.0))
            .collect();
        for b in &mut bodies {
            b.grip = 0.0;
        }
        bodies[9].grip = 300.0;
        bodies[9].want = Vec2::new(0.0, -20.0);
        // La file est élastique : l'onde fait des allers-retours avant de se calmer.
        run(&mut bodies, &walls, 600);
        // Appui devant et derrière : deux fois la force qui passe.
        for b in &bodies[..9] {
            assert!((b.force - 600.0).abs() < 60.0, "{} N", b.force);
        }
        assert!(deepest(&bodies) < 0.005);
    }

    #[test]
    fn a_running_shoulder_never_goes_through() {
        let mut bodies = vec![
            Body::standing(Vec2::ZERO, 0.0),
            Body::standing(Vec2::new(0.05, 1.0), 0.0),
        ];
        bodies[1].velocity = Vec2::new(0.0, -2.5);
        bodies[1].want = Vec2::new(0.0, -2.5);
        let (mut solver, mut grid) = (Solver::default(), Grid::default());
        let mut worst = 0.0_f32;
        for _ in 0..40 {
            grid.rebuild(1.0, bodies.iter().map(|b| b.pos));
            solver.step(&mut bodies, &grid, &Walls::default(), 0.05);
            worst = worst.max(deepest(&bodies));
        }
        assert!(worst < 0.03, "{worst} m");
        assert!(bodies[0].pos.length() > 0.2, "il a été bousculé");
    }
}
