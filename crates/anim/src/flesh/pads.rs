//! La chair sous les chocs : elle s'écrase comme un ressort amorti qui durcit, puis l'os porte.
//!
//! Le monde physique cherche les contacts avec la forme de la peau, mais son solveur n'arrête un
//! membre qu'à la profondeur de l'os ([`se_physics::with_flesh`]). Entre les deux, chaque point
//! de contact repousse le membre de `k·x / (1 − x/e)` (`x` l'écrasement, `e` l'épaisseur de
//! chair), plus un amortissement : la chair rend peu d'énergie, un corps ne rebondit pas.
//!
//! La force est appliquée en impulsions implicites à chaque sous-pas : stable même pour une main
//! d'un demi-kilo sous une pression de corps entier.
//!
//! Ces impulsions et celles des os sont sommées : c'est la force au sol, celle qu'un plateau de
//! mesure afficherait.

use std::collections::VecDeque;

use glam::Vec3;
use rapier3d::prelude as rp;
use se_physics::flesh_depth;

use crate::anatomy::BodyPart;

/// Durée sur laquelle une force d'impact est moyennée (s) : la cadence des vidéos de référence.
/// Une force instantanée n'a pas de sens pour un choc, elle dépend de l'instrument.
pub const FORCE_WINDOW: f32 = 1.0 / 30.0;
/// Durée gardée par la mesure (s).
const KEPT: f32 = 12.0;
/// Temps de réponse de la chair (s) : rapport entre son amortissement et sa raideur.
const LAG: f32 = 0.02;
/// Frottement de la peau et des vêtements sur un sol dur.
const FRICTION: f32 = 0.8;
/// Écrasement au-delà duquel la chair ne durcit plus (part de l'épaisseur) : l'os porte déjà.
const FULL: f32 = 0.9;
/// Distance (m) à laquelle un point qui s'approche commence à porter sa part.
const NEARLY: f64 = 0.004;

/// Chair d'un membre sous un choc.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Softness {
    /// Épaisseur qui s'écrase avant l'os (m).
    pub depth: f32,
    /// Raideur au début de l'écrasement (N/m).
    pub stiffness: f32,
}

impl Softness {
    /// Chair d'un membre d'un corps de corpulence moyenne.
    ///
    /// Épaisseurs : ordres de grandeur anatomiques (fesses et cuisses épaisses, tibia, crâne et
    /// mains presque à nu). Raideurs : choisies pour qu'un corps couché s'enfonce de quelques
    /// millimètres sous son poids. Valeurs estimées, vérifiées par les sept chutes de référence.
    #[must_use]
    pub fn of(part: BodyPart) -> Self {
        let (depth, stiffness) = match part {
            BodyPart::Pelvis => (0.040, 45_000.0),
            BodyPart::Torso => (0.028, 60_000.0),
            BodyPart::Head => (0.008, 90_000.0),
            BodyPart::UpperArm => (0.018, 25_000.0),
            BodyPart::Forearm => (0.012, 25_000.0),
            BodyPart::Hand => (0.009, 20_000.0),
            BodyPart::Thigh => (0.035, 40_000.0),
            BodyPart::Shank => (0.014, 40_000.0),
            BodyPart::Foot => (0.010, 80_000.0),
        };
        Self { depth, stiffness }
    }

    /// Même chair, plus ou moins épaisse (`fat`) et plus ou moins ferme (`firm`), 1 = moyenne.
    #[must_use]
    pub fn scaled(self, fat: f32, firm: f32) -> Self {
        Self {
            depth: self.depth * fat.clamp(0.3, 2.5),
            stiffness: self.stiffness * firm.clamp(0.3, 4.0) / fat.clamp(0.3, 2.5),
        }
    }
}

/// Un sous-pas de la mesure.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ImpactSample {
    /// Durée du sous-pas (s).
    pub dt: f32,
    /// Impulsion reçue du décor et des objets pendant ce sous-pas (N·s).
    pub impulse: Vec3,
    /// Quantité de mouvement du corps à la fin du sous-pas (kg·m/s).
    pub momentum: Vec3,
    /// Vitesse du bassin (m/s).
    pub pelvis_speed: f32,
}

/// Mesure d'une chute, sous-pas par sous-pas, depuis que le corps est livré à la physique.
#[derive(Debug, Clone, Default)]
pub struct ImpactTrace {
    samples: VecDeque<ImpactSample>,
    /// Temps écoulé (s).
    time: f32,
    /// Corps posé : la force se lit sur une durée plus longue.
    pub(crate) resting: bool,
}

impl ImpactTrace {
    pub(crate) fn push(&mut self, sample: ImpactSample) {
        self.time += sample.dt;
        self.samples.push_back(sample);
        while self.samples.len() as f32 * sample.dt > KEPT {
            self.samples.pop_front();
        }
    }

    /// Le dernier sous-pas a donné au corps l'élan `momentum`, que sa mesure ignorait.
    pub(crate) fn correct(&mut self, momentum: Vec3) {
        if let Some(last) = self.samples.back_mut() {
            last.impulse += momentum;
            last.momentum = momentum;
        }
    }

    /// Le corps appuyait sur quelque chose au dernier sous-pas.
    #[must_use]
    pub fn touches(&self) -> bool {
        self.samples
            .back()
            .is_some_and(|s| s.impulse.length() > 50.0 * s.dt)
    }

    /// Sous-pas gardés, du plus ancien au plus récent.
    pub fn samples(&self) -> impl Iterator<Item = &ImpactSample> {
        self.samples.iter()
    }

    /// Secondes mesurées depuis le début de la chute.
    #[must_use]
    pub fn time(&self) -> f32 {
        self.time
    }

    /// Force reçue maintenant (N), moyennée sur [`FORCE_WINDOW`], ou sur une demi-seconde pour un
    /// corps posé.
    #[must_use]
    pub fn force(&self) -> f32 {
        let window = if self.resting { 0.5 } else { FORCE_WINDOW };
        let (mut sum, mut time) = (Vec3::ZERO, 0.0);
        for s in self.samples.iter().rev() {
            sum += s.impulse;
            time += s.dt;
            if time >= window * 0.99 {
                return sum.length() / time;
            }
        }
        0.0
    }

    /// Courbe de la chute : `(temps, vitesse du bassin en m/s, force en N)` à chaque sous-pas.
    #[must_use]
    pub fn curve(&self) -> Vec<[f32; 3]> {
        let mut out = Vec::with_capacity(self.samples.len());
        let kept: f32 = self.samples.iter().map(|s| s.dt).sum();
        let mut at = self.time - kept;
        let mut window: VecDeque<&ImpactSample> = VecDeque::new();
        let (mut sum, mut time) = (Vec3::ZERO, 0.0);
        for s in &self.samples {
            at += s.dt;
            window.push_back(s);
            sum += s.impulse;
            time += s.dt;
            while let Some(first) = window.front()
                && time - first.dt >= FORCE_WINDOW * 0.99
            {
                sum -= first.impulse;
                time -= first.dt;
                window.pop_front();
            }
            out.push([at, s.pelvis_speed, sum.length() / time.max(FORCE_WINDOW)]);
        }
        out
    }

    /// Plus grande vitesse du bassin (m/s) et plus grande force (N) de la chute.
    #[must_use]
    pub fn peaks(&self) -> [f32; 2] {
        self.curve()
            .iter()
            .fold([0.0, 0.0], |[v, f], c| [v.max(c[1]), f.max(c[2])])
    }
}

/// Un point de contact entre un membre et ce qu'il touche.
#[derive(Debug, Clone, Copy)]
struct Touch {
    part: usize,
    other: Option<rp::RigidBodyHandle>,
    /// Point de contact dans le monde.
    at: rp::Vector,
    /// Direction qui éloigne le membre de ce qu'il touche.
    out: rp::Vector,
    /// Écrasement (m) ; négatif tant qu'il reste un vide.
    depth: f64,
    /// Épaisseur de chair des deux côtés (m).
    flesh: f64,
    /// Raideur de ce point (N/m).
    stiffness: f64,
}

/// Membre vu par la chair : son corps, son collider et sa raideur.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Pad {
    pub body: rp::RigidBodyHandle,
    pub collider: rp::ColliderHandle,
    pub stiffness: f32,
}

/// Impulsions de la chair d'un corps, sous-pas après sous-pas.
#[derive(Debug, Clone, Default)]
pub struct Impulses {
    touches: Vec<Touch>,
    /// Impulsion donnée par la chair avant le sous-pas en cours.
    given: Vec3,
    /// Vitesse et quantité de mouvement, pour la mesure.
    started: bool,
    /// Lu d'avance pour le sous-pas en cours : impulsion reçue, et `touches` déjà à jour.
    seen: Option<Vec3>,
    collected: bool,
}

/// Masse vue par une impulsion en `at` dans la direction `dir` (inverse, 1/kg).
fn lightness(body: &rp::RigidBody, at: rp::Vector, dir: rp::Vector) -> f64 {
    if !body.is_dynamic() {
        return 0.0;
    }
    let props = body.mass_properties();
    let arm = (at - body.center_of_mass()).cross(dir);
    let turn = props.effective_world_inv_inertia * arm;
    (props.effective_inv_mass * dir).dot(dir) + arm.dot(turn)
}

/// Impulsion de frottement d'un appui pendant tout le sous-pas, sur le second corps.
///
/// Le solveur la rend dans son propre repère, qui ne dépend que de la normale (« Building an
/// Orthonormal Basis, Revisited », Duff et coll., JCGT 2017).
fn friction(data: &rp::ContactData, normal: rp::Vector) -> rp::Vector {
    let n = -normal;
    let sign = f64::copysign(1.0, n.z);
    let a = -1.0 / (sign + n.z);
    let first = rp::Vector::new(n.x * n.y * a, sign + n.y * n.y * a, -n.y);
    let total = data.tangent_impulse;
    -(first * total.x + n.cross(first) * total.y)
}

fn single(v: rp::Vector) -> Vec3 {
    Vec3::new(v.x as f32, v.y as f32, v.z as f32)
}

impl Impulses {
    /// Compte un appui donné autrement que par un contact du sous-pas (N·s).
    pub(crate) fn add(&mut self, impulse: Vec3) {
        self.given += impulse;
    }

    /// Relève ce que le corps a reçu pendant le sous-pas qui vient de finir.
    pub(crate) fn measure(
        &mut self,
        world: &rp::PhysicsWorld,
        pads: &[Pad],
        h: f32,
    ) -> Option<ImpactSample> {
        if !std::mem::replace(&mut self.started, true) {
            return None;
        }
        let given = std::mem::take(&mut self.given);
        let impulse = (self.seen.take()).unwrap_or_else(|| Self::received(given, world, pads));
        let mut momentum = Vec3::ZERO;
        for pad in pads {
            if let Some(b) = world.bodies.get(pad.body) {
                momentum += single(b.linvel() * b.mass());
            }
        }
        let pelvis = pads.first().and_then(|p| world.bodies.get(p.body));
        Some(ImpactSample {
            dt: h,
            impulse,
            momentum,
            pelvis_speed: pelvis.map_or(0.0, |b| b.linvel().length() as f32),
        })
    }

    /// Lit d'avance, sans rien changer au monde, ce que [`Self::measure`] et [`Self::press`]
    /// vont demander.
    pub(crate) fn look(&mut self, world: &rp::PhysicsWorld, pads: &[Pad], h: f32) {
        self.seen = (self.started).then(|| Self::received(self.given, world, pads));
        self.collect(world, pads, h);
        self.collected = true;
    }

    /// Le corps s'endort : le prochain sous-pas mesuré sera le premier.
    pub(crate) fn pause(&mut self) {
        *self = Self::default();
    }

    /// Oublie ce que [`Self::look`] a lu.
    pub(crate) fn forget_look(&mut self) {
        self.seen = None;
        self.collected = false;
    }

    /// `given`, plus ce que les contacts du dernier sous-pas ont donné au corps.
    fn received(given: Vec3, world: &rp::PhysicsWorld, pads: &[Pad]) -> Vec3 {
        let mut impulse = given;
        for pad in pads {
            for pair in world.contact_pairs_with(pad.collider) {
                // La normale va du premier vers le second : elle pousse le second.
                let sign = if pair.collider1 == pad.collider {
                    -1.0
                } else {
                    1.0
                };
                for manifold in pair.solver_manifolds() {
                    let normal = manifold.data.normal;
                    // Un point écarté du solveur garde sa dernière impulsion : il ne compte plus.
                    let solved = manifold.data.solver_contacts.iter().filter_map(|c| {
                        let id = (c.contact_id[0] & !rp::NEW_CONTACT_BIT) as usize;
                        manifold.points.get(id)
                    });
                    for (i, p) in solved.enumerate() {
                        impulse += single(normal * p.data.impulse) * sign;
                        // Le frottement est celui de tout l'appui, répété sur chaque point.
                        if i == 0 {
                            impulse += single(friction(&p.data, normal)) * sign;
                        }
                    }
                }
            }
        }
        impulse
    }

    /// Fait résister la chair pour le sous-pas de `h` secondes qui commence.
    pub(crate) fn press(&mut self, world: &mut rp::PhysicsWorld, pads: &[Pad], h: f32) {
        if !std::mem::take(&mut self.collected) {
            self.collect(world, pads, h);
        }
        let h = f64::from(h);
        let fall = world.gravity * h;
        for t in &self.touches {
            let Some(body) = world.bodies.get(pads[t.part].body) else {
                continue;
            };
            let other = t.other.and_then(|o| world.bodies.get(o));
            let free = |b: &rp::RigidBody| {
                if b.is_dynamic() {
                    fall
                } else {
                    rp::Vector::ZERO
                }
            };
            let mut slide = body.velocity_at_point(t.at) + free(body);
            if let Some(o) = other {
                slide -= o.velocity_at_point(t.at) + free(o);
            }
            // Vitesse d'enfoncement à la fin du sous-pas si rien ne résistait.
            let into = -slide.dot(t.out);
            if t.depth + into * h <= 0.0 {
                continue;
            }
            let light =
                |dir| lightness(body, t.at, dir) + other.map_or(0.0, |o| lightness(o, t.at, dir));
            let inverse = light(t.out);
            if inverse <= 0.0 {
                continue;
            }
            let used = (t.depth / t.flesh.max(1e-4)).clamp(0.0, f64::from(FULL));
            let k = t.stiffness / (1.0 - used);
            let c = k * f64::from(LAG);
            let push =
                h * (k * (t.depth + h * into) + c * into) / (1.0 + h * (c + h * k) * inverse);
            let push = push.max(0.0);
            let mut impulse = t.out * push;
            // Frottement : arrête le glissement, sans dépasser l'adhérence.
            let along = slide - t.out * slide.dot(t.out);
            let speed = along.length();
            if speed > 1e-6 {
                let dir = along / speed;
                let stop = speed / light(dir).max(1e-9);
                impulse -= dir * stop.min(push * f64::from(FRICTION));
            }
            self.given += single(impulse);
            let (at, handle, other) = (t.at, pads[t.part].body, t.other);
            if let Some(b) = world.bodies.get_mut(handle) {
                b.apply_impulse_at_point(impulse, at, true);
            }
            if let Some(o) = other.and_then(|o| world.bodies.get_mut(o))
                && o.is_dynamic()
            {
                o.apply_impulse_at_point(-impulse, at, true);
            }
        }
    }

    fn collect(&mut self, world: &rp::PhysicsWorld, pads: &[Pad], h: f32) {
        self.touches.clear();
        for (part, pad) in pads.iter().enumerate() {
            let Some(own) = world.colliders.get(pad.collider) else {
                continue;
            };
            let first = self.touches.len();
            for pair in world.contact_pairs_with(pad.collider) {
                let is_first = pair.collider1 == pad.collider;
                let other = if is_first {
                    pair.collider2
                } else {
                    pair.collider1
                };
                let Some(co) = world.colliders.get(other) else {
                    continue;
                };
                // Même corps, ou deux corps couverts de chair : l'un des deux s'en charge.
                let twin = flesh_depth(co) > 0.0;
                if co.user_data as u64 == own.user_data as u64
                    || (twin && (co.user_data as u64) < own.user_data as u64)
                {
                    continue;
                }
                let flesh = flesh_depth(own) + flesh_depth(co);
                let (one, two) = if is_first { (own, co) } else { (co, own) };
                for m in pair.solver_manifolds() {
                    let place = |c: &rp::Collider, sub: Option<&rp::Pose>| {
                        sub.map_or(*c.position(), |s| *c.position() * *s)
                    };
                    let (a, b) = (place(one, m.subshape_pos1()), place(two, m.subshape_pos2()));
                    let normal = m.data.normal;
                    for p in &m.points {
                        let (pa, pb) =
                            (a.transform_point(p.local_p1), b.transform_point(p.local_p2));
                        let depth = -(pb - pa).dot(normal);
                        // Plus loin que ce qu'un corps rapide parcourt en un sous-pas.
                        if depth < -f64::from(h) * 20.0 {
                            continue;
                        }
                        self.touches.push(Touch {
                            part,
                            other: co.parent(),
                            at: (pa + pb) * 0.5,
                            out: if is_first { -normal } else { normal },
                            depth,
                            flesh: f64::from(flesh),
                            stiffness: f64::from(pad.stiffness),
                        });
                    }
                }
            }
            // La raideur est celle du membre entier : elle se partage entre les points appuyés.
            let own = &mut self.touches[first..];
            // Un point entre dans le partage peu à peu, sans saut quand il se pose.
            let pressed: f64 = (own.iter())
                .map(|t| (1.0 + t.depth / NEARLY).clamp(0.0, 1.0))
                .sum();
            for t in own {
                t.stiffness /= pressed.max(1.0);
            }
        }
    }
}
