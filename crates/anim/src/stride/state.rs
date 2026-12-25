//! État d'une foulée : phase du cycle, place de chaque pied, équilibre du corps. Calcul pur :
//! le même mouvement redonne le même état.

use std::sync::Arc;

use glam::{DVec3, Quat, Vec3};
use se_ecs::component::Component;
use se_ecs::entity::Entity;

use super::cycle::{ModelGait, STRAIGHT, rolled, size_of};
use super::{CLIMB, Stride, cadence, duty, forefoot, running, smoothstep, wrap};
use crate::gait::GRAVITY;

/// Pas de calcul (s) : un tick en compte plusieurs.
const STEP: f32 = 1.0 / 120.0;
/// Au-delà de cette vitesse (m/s), un déplacement est un téléport.
const TELEPORT: f32 = 40.0;
/// Au-dessous de cette vitesse (m/s, taille de référence), on ne marche pas.
const STILL: f32 = 0.08;
/// Cadence la plus lente d'un pas commencé : le pied en l'air ne traîne pas.
const SLOWEST: f32 = 62.0;

/// Points regardés sur le trajet d'un pied en l'air.
const RELIEF: usize = 9;
/// Écart d'un appui vers le côté du corps qui presse le pas : début, puis reste jusqu'au plus
/// pressé (m, corps de référence). [`TWIST`] : de même pour son angle (rad).
const ASIDE: (f32, f32) = (0.1, 0.1);
const TWIST: (f32, f32) = (0.5, 0.4);
/// Cadence ajoutée quand le pas presse le plus.
const HURRY: f32 = 1.0;
/// Rotation (rad/s) au-delà de laquelle personne ne tourne sur ses appuis. L'entité d'un jeu
/// nerveux fait demi-tour d'un coup : elle emmène le corps entier, pieds compris, et la foulée
/// continue de l'autre côté sans croiser les jambes.
const WHIP: f32 = 8.0;
/// Durée (s) du petit saut d'un appui emmené par ce demi-tour, et sa hauteur (m), corps de
/// référence : il change de place en l'air au lieu de pivoter au ras du sol.
const HOP: (f32, f32) = (0.12, 0.035);
/// Saut de vitesse (m/s) qu'aucune jambe ne donne en un pas de temps : le contrôleur nerveux.
const JOLT: f32 = 1.2;
/// Un appui resté en arrière de sa place de plus que `.0` presse le pas, tout à fait `.1`
/// plus loin (m, corps de référence).
const LATE: (f32, f32) = (0.1, 0.1);

/// Places essayées pour poser un pied : tous les 2 cm, devant puis derrière, jusqu'à 36 cm.
const FOOTING: usize = 36;
/// Précision de la place d'un bord de marche entre deux de ces points : 2^5 fois plus fine.
const HALVINGS: usize = 5;

/// Hauteurs du sol le long d'un trajet, à intervalles égaux, avec la place exacte des bords.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Relief {
    /// Direction et longueur (m) du trajet.
    way: Vec3,
    long: f32,
    heights: [f32; RELIEF],
    /// Entre deux points, place du bord d'une marche (0 à 1) ; `None` si le sol est continu.
    edges: [Option<f32>; RELIEF - 1],
}

impl Relief {
    const FLAT: Self = Self {
        way: Vec3::ZERO,
        long: 1.0,
        heights: [0.0; RELIEF],
        edges: [None; RELIEF - 1],
    };

    /// `cliff` : écart de hauteur (m) qui fait une marche entre deux points.
    fn along(way: Vec3, long: f32, cliff: f32, ground: &dyn Fn(f32) -> f32) -> Self {
        let part = long / (RELIEF - 1) as f32;
        let heights: [f32; RELIEF] = std::array::from_fn(|i| ground(part * i as f32));
        let edges = std::array::from_fn(|i| {
            let (a, b) = (heights[i], heights[i + 1]);
            ((a - b).abs() > cliff).then(|| {
                let (mut low, mut high) = (0.0, 1.0);
                for _ in 0..HALVINGS {
                    let mid = (low + high) * 0.5;
                    let y = ground(part * (i as f32 + mid));
                    if (y - a).abs() < (y - b).abs() {
                        low = mid;
                    } else {
                        high = mid;
                    }
                }
                // Du côté bas : une semelle ne coupe pas le nez de la marche.
                if a > b { high } else { low }
            })
        });
        Self {
            way,
            long,
            heights,
            edges,
        }
    }

    fn is_flat(&self) -> bool {
        self.heights.iter().all(|y| y.abs() < 1e-3)
    }

    /// Hauteur à `far` mètres du départ.
    fn at(&self, far: f32) -> f32 {
        let last = (RELIEF - 1) as f32;
        let x = (far / self.long * last).clamp(0.0, last);
        let i = (x as usize).min(RELIEF - 2);
        let (a, b, t) = (self.heights[i], self.heights[i + 1], x - i as f32);
        match self.edges[i] {
            Some(edge) if t < edge => a,
            Some(_) => b,
            None => a + (b - a) * t,
        }
    }
}
/// À reculons, le pied se lève et roule moins.
const BACK: f32 = 0.6;

/// Place d'un pied.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FootPlace {
    /// Point du sol sous la cheville, pied à plat (monde).
    pub at: DVec3,
    /// Direction du pied (rad, autour de Y).
    pub yaw: f32,
    /// Pente du sol sous le pied, de l'arrière vers l'avant (rad).
    pub slope: f32,
}

/// Un pied.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Foot {
    pub planted: bool,
    /// Appui en cours, ou celui que le pied vient de quitter.
    pub from: FootPlace,
    /// Place où il va se poser.
    pub to: FootPlace,
    /// Sol trouvé là où il va se poser : hauteur, pente, et décalage pour poser le pied à plat
    /// sur une marche plutôt que sur son bord.
    ground: Option<(f64, f32, Vec3)>,
    /// Relief à franchir : hauteurs du sol au-dessus de l'appui quitté, de cet appui jusqu'au
    /// bout du pied une fois posé.
    relief: Relief,
    /// Place choisie pour de bon, dans la seconde moitié du vol.
    chosen: Option<FootPlace>,
    /// Marche montée (jusqu'à 1) ou descendue (jusqu'à −1) par ce pas ; 0 sur le plat.
    tread: f32,
    /// Départ en l'air (saut, chute) : écart à la position tenue en l'air.
    drift: Vec3,
    hop: Option<Hop>,
}

/// Petit saut d'un appui que le corps emmène en tournant d'un coup, voir [`WHIP`].
#[derive(Debug, Clone, Copy, PartialEq)]
struct Hop {
    /// Avancement, de 0 à 1.
    done: f32,
    /// Chemin (m) et angle (rad) de l'ancien appui au nouveau.
    way: Vec3,
    turn: f32,
}

impl Hop {
    const START: Self = Self {
        done: 0.0,
        way: Vec3::ZERO,
        turn: 0.0,
    };

    /// Ce qui reste à parcourir, de 1 à 0.
    fn left(&self) -> f32 {
        1.0 - smoothstep(self.done)
    }

    /// Hauteur, de 0 à 1.
    fn height(&self) -> f32 {
        (std::f32::consts::PI * self.done).sin().max(0.0)
    }

    /// L'appui bouge encore. Un saut qui redescendait remonte, sans changer de place ni de
    /// hauteur.
    fn further(&mut self, way: Vec3, turn: f32) {
        if self.done > 0.5 {
            let left = self.left();
            self.done = 1.0 - self.done;
            let part = left / self.left();
            self.way *= part;
            self.turn *= part;
        }
        self.way += way;
        self.turn += turn;
    }
}

/// État à un instant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Moment {
    pub place: DVec3,
    pub yaw: f32,
    pub velocity: Vec3,
    pub spin: f32,
    /// Phase du cycle : 0 à la pose du pied gauche, 0,5 à celle du droit.
    pub phase: f32,
    /// Le cycle avance (sinon les deux pieds sont posés).
    pub stepping: bool,
    /// Poids de la marche dans la pose, 0 debout.
    pub gait: f32,
    pub run: f32,
    /// Part de la vitesse vers l'avant : −1 à reculons.
    pub ahead: f32,
    pub cadence: f32,
    pub duty: f32,
    /// Pente suivie (montée positive), lissée.
    pub climb: f32,
    /// Hauteur du corps, celle du sol sous un corps debout.
    pub base: f64,
    base_speed: f32,
    /// Flexion d'une réception (m, négative) et sa vitesse.
    pub squash: f32,
    squash_speed: f32,
    /// Ce que le corps descend pour atteindre ses appuis (m), préparé avant la pose du pied.
    pub low: f32,
    low_speed: f32,
    /// Ce qu'il faudra descendre d'ici peu.
    pub need: f32,
    /// Inclinaison : accélération lissée (m/s²).
    pub effort: Vec3,
    /// Réglage de l'inclinaison : 1 = naturelle.
    lean: f32,
    /// Le corps vient de tourner d'un coup, voir [`WHIP`] : le pied en l'air change de place
    /// jusqu'au bout.
    whirled: bool,
    pub air: bool,
    pub feet: [Foot; 2],
}

/// État d'une foulée (jamais enregistré ni répliqué) : début et fin du pas de temps en cours.
#[derive(Component, Debug, Clone)]
pub struct StrideState {
    /// Cycles du modèle.
    pub(super) gait: Arc<ModelGait>,
    pub(super) before: Moment,
    pub(super) now: Moment,
    /// Durée du pas de temps entre les deux (s).
    pub(super) dt: f32,
    /// Ce qui porte le personnage, et sa place au dernier pas.
    pub(crate) floor: Option<(Entity, Placed)>,
    /// Déplacement du plancher pendant le pas de temps en cours.
    pub(super) carried: Option<(Placed, Placed)>,
    /// Corps porté (assis, attaché, en chute) : ses pieds suivent l'entité, pas le sol.
    pub(super) loose: bool,
}

/// Place et direction (rad) d'un objet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Placed {
    pub at: DVec3,
    pub yaw: f32,
}

impl Placed {
    /// `point`, solidaire de l'objet, quand l'objet passe d'ici à `to`.
    pub(super) fn bring(&self, to: &Self, point: DVec3) -> DVec3 {
        let turn = glam::DQuat::from_rotation_y(f64::from(to.yaw - self.yaw));
        to.at + turn * (point - self.at)
    }
}

fn toward(rate: f32, h: f32) -> f32 {
    1.0 - (-h * rate).exp()
}

fn turned(yaw: f32, v: Vec3) -> Vec3 {
    Quat::from_rotation_y(yaw) * v
}

/// Ce que [`Moment`] lit du modèle.
pub(super) struct Body<'a> {
    pub gait: &'a ModelGait,
    /// Échelle de l'entité.
    pub scale: f32,
}

impl Body<'_> {
    pub fn size(&self) -> f32 {
        size_of(self.gait.walker.leg) * self.scale
    }

    /// Place d'un pied au repos (repère du corps).
    fn stance(&self, side: usize) -> Vec3 {
        self.gait.walker.legs[side].ankle.with_y(0.0) * self.scale
    }

    fn outward(&self, side: usize) -> Vec3 {
        let right = self.gait.walker.forward.cross(Vec3::Y);
        if side == 0 { -right } else { right }
    }
}

impl StrideState {
    /// Personnage debout en `place`, pieds au sol.
    #[must_use]
    pub fn standing(gait: Arc<ModelGait>, place: DVec3, yaw: f32, scale: f32) -> Self {
        let body = Body { gait: &gait, scale };
        let feet = [0, 1].map(|side| {
            let at = FootPlace {
                at: place + turned(yaw, body.stance(side)).as_dvec3(),
                yaw,
                slope: 0.0,
            };
            Foot {
                planted: true,
                from: at,
                to: at,
                ground: None,
                relief: Relief::FLAT,
                tread: 0.0,
                chosen: None,
                drift: Vec3::ZERO,
                hop: None,
            }
        });
        let now = Moment {
            place,
            yaw,
            velocity: Vec3::ZERO,
            spin: 0.0,
            whirled: false,
            phase: 0.0,
            stepping: false,
            gait: 0.0,
            run: 0.0,
            ahead: 1.0,
            cadence: cadence(0.8, body.size()),
            duty: duty(0.8, body.size()),
            climb: 0.0,
            base: place.y,
            base_speed: 0.0,
            squash: 0.0,
            squash_speed: 0.0,
            low: 0.0,
            low_speed: 0.0,
            need: 0.0,
            effort: Vec3::ZERO,
            lean: 1.0,
            air: false,
            feet,
        };
        Self {
            gait,
            before: now,
            now,
            dt: 0.05,
            floor: None,
            carried: None,
            loose: false,
        }
    }

    /// Le personnage est porté par autre chose que ses jambes : debout en `place`, au repos.
    pub(crate) fn rest(&mut self, place: DVec3, yaw: f32, scale: f32) {
        *self = Self::standing(self.gait.clone(), place, yaw, scale);
        self.loose = true;
    }

    /// Le plancher est passé de `from` à `to` : les pieds posés dessus le suivent.
    pub(crate) fn carry(&mut self, from: Placed, to: Placed) {
        let m = &mut self.now;
        let turn = to.yaw - from.yaw;
        let height = m.place.y;
        m.place = from.bring(&to, m.place);
        m.base += m.place.y - height;
        m.yaw += turn;
        for foot in &mut m.feet {
            for at in [
                Some(&mut foot.from),
                Some(&mut foot.to),
                foot.chosen.as_mut(),
            ]
            .into_iter()
            .flatten()
            {
                at.at = from.bring(&to, at.at);
                at.yaw += turn;
            }
            if let Some(hop) = &mut foot.hop {
                hop.way = turned(turn, hop.way);
            }
        }
        m.velocity = turned(turn, m.velocity);
        self.carried = Some((from, to));
    }

    /// Point du monde affiché à la part `alpha` du pas de temps, plancher compris.
    pub(super) fn shown(&self, point: DVec3, alpha: f32) -> DVec3 {
        self.carried.map_or(point, |(from, to)| {
            point.lerp(
                to.bring(&from, point),
                f64::from(1.0 - alpha.clamp(0.0, 1.0)),
            )
        })
    }

    /// Avance d'un pas de temps `dt` jusqu'à `place` et `yaw` (rad). `ground` : hauteur du sol
    /// sous un point du monde, cherché vers le bas.
    pub fn step(
        &mut self,
        stride: &Stride,
        (place, yaw, scale): (DVec3, f32, f32),
        dt: f32,
        ground: &dyn Fn(DVec3) -> Option<f64>,
    ) {
        if dt <= 0.0 {
            return;
        }
        let gait = self.gait.clone();
        let body = Body { gait: &gait, scale };
        if (place - self.now.place).length() > f64::from(TELEPORT * dt).max(2.0) {
            *self = Self::standing(gait.clone(), place, yaw, scale);
            let stance = [0, 1].map(|s| self.now.feet[s].from.at);
            for (foot, at) in self.now.feet.iter_mut().zip(stance) {
                foot.from.at.y = ground(at).unwrap_or(at.y);
                foot.to = foot.from;
            }
            self.now.base = place.y;
        }
        if self.loose {
            *self = Self::standing(gait.clone(), place, yaw, scale);
        }
        self.now.lean = stride.lean;
        self.before = self.now;
        self.dt = dt;
        self.before.look(&body, place, yaw, dt, ground);
        self.now = self.before;
        self.now.advance(
            &body,
            (self.before.place, place),
            (self.before.yaw, yaw),
            dt,
            dt,
        );
    }

    /// État à la part `alpha` (0 à 1) du dernier pas de temps.
    pub(super) fn at(&self, body: &Body<'_>, alpha: f32) -> Moment {
        if alpha >= 1.0 {
            return self.now;
        }
        let mut m = self.before;
        m.advance(
            body,
            (self.before.place, self.now.place),
            (self.before.yaw, self.now.yaw),
            self.dt,
            self.dt * alpha.max(0.0),
        );
        m
    }

    /// Cycles du modèle.
    #[must_use]
    pub fn gait(&self) -> &Arc<ModelGait> {
        &self.gait
    }

    /// Le personnage est en l'air.
    #[must_use]
    pub fn airborne(&self) -> bool {
        self.now.air
    }

    /// Places tenues par les pieds gauche et droit, `None` en l'air.
    #[must_use]
    pub fn planted(&self) -> [Option<FootPlace>; 2] {
        self.now.feet.map(|f| f.planted.then_some(f.from))
    }

    /// Phase du cycle (0 à la pose du pied gauche, 0,5 à celle du droit) et avancement du cycle.
    #[must_use]
    pub fn phase(&self) -> (f32, bool) {
        (self.now.phase, self.now.stepping)
    }
}

impl Moment {
    /// Phase d'un pied : 0 à sa pose.
    pub fn foot_phase(&self, side: usize) -> f32 {
        (self.phase + 0.5 * side as f32).rem_euclid(1.0)
    }

    /// Avancement du vol d'un pied, de 0 au décollage à 1 à la pose.
    pub fn swing(&self, side: usize) -> f32 {
        ((self.foot_phase(side) - self.duty) / (1.0 - self.duty)).clamp(0.0, 1.0)
    }

    /// Part de la vitesse vers le côté.
    fn sideways(&self) -> f32 {
        (1.0 - self.ahead.abs()).clamp(0.0, 1.0)
    }

    /// Phase et poids de la capture dans la pose : lue à l'envers à reculons, effacée de côté.
    pub fn captured(&self) -> (f32, f32) {
        let phase = if self.ahead < 0.0 {
            self.duty - self.phase
        } else {
            self.phase
        };
        (phase, self.gait * self.ahead.abs())
    }

    fn period(&self) -> f32 {
        120.0 / self.cadence.max(1.0)
    }

    /// Regarde le sol, une fois par pas de temps : sous le corps (saut, chute) et là où les pieds
    /// en l'air vont se poser.
    fn look(
        &mut self,
        body: &Body<'_>,
        place: DVec3,
        yaw: f32,
        dt: f32,
        ground: &dyn Fn(DVec3) -> Option<f64>,
    ) {
        let size = f64::from(body.size());
        let floor = ground(place + DVec3::Y * (0.4 * size));
        let height = floor.map_or(f64::INFINITY, |y| place.y - y);
        let climbs = (place.y - self.place.y) / f64::from(dt);
        // Une marche, un bord de trottoir ou une bosse ne sont pas un saut.
        let air = if self.air {
            height > 0.06 * size && !(climbs.abs() < 0.05 && height < 0.4 * size)
        } else {
            height > 0.45 * size || (height > 0.12 * size && climbs > 1.6 * size.sqrt())
        };
        if air && !self.air {
            for side in 0..2 {
                let now = self.sole(body, side).0;
                let hang = self.hanging(body, side);
                self.feet[side].drift = (now - hang).as_vec3();
                self.feet[side].planted = false;
            }
            self.stepping = false;
        } else if !air && self.air {
            self.land(body, place, yaw, (climbs as f32).min(0.0), ground);
        }
        self.air = air;
        if air {
            self.need = 0.0;
            return;
        }
        for side in 0..2 {
            // Un pied qui va décoller pendant ce pas de temps a déjà besoin de sa place.
            let soon = self.foot_phase(side) + dt / self.period() * 1.5;
            if self.feet[side].planted && !(self.stepping && soon >= self.duty) {
                continue;
            }
            let mut goal = self.goal(body, side);
            if let Some(chosen) = self.feet[side].chosen {
                // Il tourne au dernier moment : sur le plat, le pied a encore le temps de suivre.
                let off = (goal.at - chosen.at).with_y(0.0).length() as f32;
                let still =
                    self.feet[side].relief.is_flat() && (self.swing(side) < 0.7 || self.whirled);
                if !still || off < 0.08 * body.size() {
                    continue;
                }
            }
            self.feet[side].ground = self.footing(body, side, goal, ground);
            self.settle(side, &mut goal);
            if !self.feet[side].planted && self.swing(side) > 0.55 {
                self.feet[side].chosen = Some(goal);
            }
            self.feet[side].relief = self.relief(body, side, goal, ground);
        }
        // Il se relève moins vite qu'il ne descend : pas d'aller-retour à chaque pas.
        // Dans un escalier, il garde les genoux souples.
        let lasting = 0.45 + 3.0 * smoothstep((self.climb.abs() - 0.2) / 0.3);
        let kept = self.need * (-dt / (lasting * body.size().sqrt())).exp();
        self.need = self.foresee(body).max(kept);
    }

    /// Réception : les deux pieds se posent sous le corps, les jambes plient.
    fn land(
        &mut self,
        body: &Body<'_>,
        place: DVec3,
        yaw: f32,
        fall: f32,
        ground: &dyn Fn(DVec3) -> Option<f64>,
    ) {
        for side in 0..2 {
            let mut at = self.sole(body, side).0;
            at.y = ground(at.with_y(place.y + 0.4 * f64::from(body.size()))).unwrap_or(place.y);
            let foot = &mut self.feet[side];
            foot.from = FootPlace {
                at,
                yaw,
                slope: 0.0,
            };
            foot.to = foot.from;
            foot.chosen = None;
            foot.planted = true;
        }
        self.base = place.y;
        self.base_speed = 0.0;
        self.squash_speed = fall.max(-7.0 * body.size().sqrt());
        self.stepping = false;
    }

    /// Longueur du trajet d'un pied, bout de la semelle compris (m), et sa direction.
    fn path(&self, body: &Body<'_>, side: usize, to: FootPlace) -> (Vec3, f32) {
        let w = &body.gait.walker;
        let gap = (to.at - self.feet[side].from.at).as_vec3().with_y(0.0);
        let tip = w.legs[side].tip.dot(w.forward) * body.scale;
        let way = gap.try_normalize().unwrap_or(turned(self.yaw, w.forward));
        (way, gap.length() + tip)
    }

    /// Relief entre l'appui quitté et le prochain : rien à franchir sur un sol plat ou en pente.
    fn relief(
        &self,
        body: &Body<'_>,
        side: usize,
        to: FootPlace,
        ground: &dyn Fn(DVec3) -> Option<f64>,
    ) -> Relief {
        let from = self.feet[side].from;
        let gap = (to.at.y - from.at.y).abs() as f32;
        let sloping = from.slope.abs().max(to.slope.abs()) > 0.03;
        if gap < 0.03 * body.size() || sloping {
            return Relief::FLAT;
        }
        let top = from.at.y.max(to.at.y) + f64::from(0.3 * body.size());
        let (way, long) = self.path(body, side, to);
        Relief::along(way, long, 0.03 * body.size(), &|far| {
            let at = from.at + (way * far).as_dvec3();
            ground(at.with_y(top)).map_or(0.0, |y| (y - from.at.y) as f32)
        })
    }

    /// Ce qu'un pied en l'air doit s'élever pour que sa semelle passe au-dessus du relief, avec
    /// une marge entière (`room` = 1) ou de plus en plus fine à l'approche du sol (0).
    fn over(&self, body: &Body<'_>, side: usize, place: DVec3, pitch: f32, room: f32) -> f32 {
        let foot = &self.feet[side];
        if foot.relief.is_flat() {
            return 0.0;
        }
        let w = &body.gait.walker;
        let leg = &w.legs[side];
        let ankle = rolled(leg, w.forward, pitch);
        let turn = Quat::from_axis_angle(w.forward.cross(Vec3::Y), pitch);
        let here = (place - foot.from.at).as_vec3();
        let after = 0.15 * body.size() * room;
        let around = (0.008 + 0.012 * room) * body.size();
        [leg.heel, leg.ball, leg.tip]
            .into_iter()
            .map(|p| {
                let p = (ankle + turn * p) * body.scale;
                let along = here.dot(foot.relief.way) + p.dot(w.forward);
                // Le nez d'une marche s'évite un peu avant et un peu après.
                let relief = &foot.relief;
                let under = relief.at(along - around).max(relief.at(along + around));
                // Passé le nez, le pied redescend sur une longueur, sans tomber d'un coup.
                let floor = (1..=4)
                    .map(|i| i as f32 / 5.0)
                    .map(|part| {
                        let behind = relief.at(along - around - part * after);
                        under + (behind - under) * (1.0 - part).powi(2)
                    })
                    .fold(under, f32::max);
                floor + 0.015 * body.size() * room - here.y - p.y
            })
            .fold(0.0, f32::max)
    }

    /// Point du sol sous un pied qui va en `goal`, posé à plat : au bord d'une marche, la place
    /// la plus proche où l'avant du pied porte sans que la semelle entre dans la marche suivante.
    fn footing(
        &self,
        body: &Body<'_>,
        side: usize,
        goal: FootPlace,
        ground: &dyn Fn(DVec3) -> Option<f64>,
    ) -> Option<(f64, f32, Vec3)> {
        let size = body.size();
        let forward = body.gait.walker.forward;
        let leg = &body.gait.walker.legs[side];
        let ahead = turned(goal.yaw, forward);
        let along = |p: Vec3| p.dot(forward) * body.scale;
        let (heel, tip) = (along(leg.heel), along(leg.tip));
        // Un pied sans orteils a son avant au bout : l'appui est aux trois quarts de la semelle.
        let ball = along(leg.ball).min(heel + 0.75 * (tip - heel));
        let points = [
            heel - 0.015 * size,
            (heel + ball) * 0.5,
            ball,
            tip + 0.01 * size,
        ];
        let top = self.place.y.max(self.base) + f64::from(0.55 * size);
        let way = self.velocity.with_y(0.0).try_normalize().unwrap_or(ahead);
        let step = 0.02 * size;
        let level = 0.012 * size;
        // Une marche à la fois : plus haut ou plus bas, il pose plutôt le pied plus près.
        let other = &self.feet[1 - side];
        let stands = if other.planted { other.from } else { other.to };
        let steep = |y: f64| {
            let gap = (y - stands.at.y).abs() as f32 / size;
            200.0 * (gap - 0.3).max(0.0)
        };
        let mut best: Option<(f32, (f64, f32, Vec3))> = None;
        for i in 0..=FOOTING {
            let far = i.div_ceil(2);
            let shift = way * (step * far as f32 * if i % 2 == 1 { 1.0 } else { -1.0 });
            let near = 0.4 * far as f32;
            if best.as_ref().is_some_and(|(score, _)| *score <= near) {
                break;
            }
            let probe = |x: f32| {
                let p = goal.at + (shift + ahead * x).as_dvec3();
                ground(p.with_y(top))
            };
            let [Some(a), Some(b), Some(c), Some(d)] = points.map(probe) else {
                continue;
            };
            // Une pente porte tout le pied.
            let long = points[3] - points[0];
            let rise = (d - a) as f32;
            let line = |x: f32| a + f64::from(rise * (x - points[0]) / long);
            let off = |y: f64, x: f32| (y - line(x)).abs() as f32;
            if off(b, points[1]) < level && off(c, points[2]) < level && rise.abs() < 0.7 * long {
                let found = (line(0.0), rise.atan2(long), shift);
                let score = near + steep(found.0);
                if best.as_ref().is_none_or(|(s, _)| score < *s) {
                    best = Some((score, found));
                }
                continue;
            }
            // Une marche porte au moins l'avant du pied ; rien n'entre dans la suivante.
            let over = [a, b, d].into_iter().any(|y| (y - c) as f32 > level);
            if over {
                continue;
            }
            let empty = [a, b, d]
                .into_iter()
                .filter(|y| (c - y) as f32 > level)
                .count();
            let score = near + 1.5 * empty as f32 + steep(c);
            if empty < 3 && best.as_ref().is_none_or(|(s, _)| score < *s) {
                best = Some((score, (c, 0.0, shift)));
            }
        }
        if let Some((_, found)) = best {
            return Some(found);
        }
        // Sinon le point le plus haut sous le pied.
        points
            .into_iter()
            .filter_map(|x| ground((goal.at + (ahead * x).as_dvec3()).with_y(top)))
            .reduce(f64::max)
            .map(|y| (y, 0.0, Vec3::ZERO))
    }

    /// Place idéale du prochain appui d'un pied : sous le corps tel qu'il sera au milieu de cet
    /// appui.
    fn goal(&self, body: &Body<'_>, side: usize) -> FootPlace {
        let size = body.size();
        let period = self.period();
        let part = if self.feet[side].planted {
            1.0
        } else {
            1.0 - self.swing(side)
        };
        let left = part * (1.0 - self.duty) * period;
        let half = self.duty * period * 0.5;
        let g = body.gait;
        let mix = |walk: f32, run: f32| walk + (run - walk) * self.run;
        let pace = self.velocity.with_y(0.0).length() / size.sqrt();
        let forward = g.walker.forward;
        let stance = body.stance(side);
        // Pas chassés : les pieds s'écartent au lieu de se croiser.
        let wide = pace * period / size.sqrt() * self.duty * 0.42 * self.sideways();
        let moving = forward * (mix(g.walk.mid, g.run.mid + forefoot(pace)) * size * self.ahead)
            + body.outward(side) * ((mix(g.walk.side, g.run.side) + wide) * size);
        let offset = stance.lerp(moving, self.gait);
        let turn = |t: f32| (self.spin * t).clamp(-1.2, 1.2);
        let flat = self.velocity.with_y(0.0);
        let travel =
            turned(turn(left) * 0.5, flat) * left + turned(turn(left + half * 0.5), flat) * half;
        let yaw = self.yaw + turn(left + half * 0.5);
        FootPlace {
            at: self.place + (travel + turned(yaw, offset)).as_dvec3(),
            yaw,
            slope: 0.0,
        }
    }

    /// Écart d'un pied posé à sa place de repos (m, rad).
    fn misplaced(&self, body: &Body<'_>, side: usize) -> (f32, f32) {
        let rest = self.place + turned(self.yaw, body.stance(side)).as_dvec3();
        let foot = self.feet[side].from;
        (
            (foot.at - rest).as_vec3().with_y(0.0).length(),
            wrap(foot.yaw - self.yaw).abs(),
        )
    }

    /// Avance de `until` secondes dans un pas de temps de `dt`, pendant lequel le corps va de
    /// `places.0` à `places.1`.
    fn advance(
        &mut self,
        body: &Body<'_>,
        places: (DVec3, DVec3),
        yaws: (f32, f32),
        dt: f32,
        until: f32,
    ) {
        let velocity = (places.1 - places.0).as_vec3() / dt;
        let spin = wrap(yaws.1 - yaws.0) / dt;
        let count = (dt / STEP).ceil().max(1.0);
        let h = dt / count;
        let mut done = 0.0;
        while done < until - 1e-6 {
            let h = h.min(until - done);
            done += h;
            let part = done / dt;
            self.place = places.0.lerp(places.1, f64::from(part));
            self.yaw = yaws.0 + wrap(yaws.1 - yaws.0) * part;
            self.tick(body, velocity, spin, h);
        }
    }

    /// Fait tourner le corps entier autour de sa place, appuis compris.
    fn whirl(&mut self, angle: f32) {
        let around = |yaw: f32| Placed {
            at: self.place,
            yaw,
        };
        let (from, to) = (around(0.0), around(angle));
        for foot in &mut self.feet {
            let left = foot.from.at;
            let places = [
                Some(&mut foot.from),
                Some(&mut foot.to),
                foot.chosen.as_mut(),
            ];
            for place in places.into_iter().flatten() {
                place.at = from.bring(&to, place.at);
                place.yaw += angle;
            }
            foot.ground = foot
                .ground
                .map(|(y, slope, by)| (y, slope, turned(angle, by)));
            foot.drift = turned(angle, foot.drift);
            if foot.planted || foot.hop.is_some() {
                let way = (foot.from.at - left).as_vec3();
                foot.hop.get_or_insert(Hop::START).further(way, angle);
            }
        }
        self.effort = turned(angle, self.effort);
    }

    /// Change la part d'appui du cycle. En ralentissant, elle grandit et rattraperait un pied qui
    /// vient de décoller : le cycle avance avec elle, et ce pied garde l'avancement de son vol.
    fn linger(&mut self, more: f32) {
        let first = (0..2)
            .filter(|&side| self.stepping && !self.feet[side].planted)
            .min_by(|&a, &b| self.swing(a).total_cmp(&self.swing(b)));
        let flown = first.map(|side| (side, self.swing(side)));
        self.duty += more;
        if let Some((side, swing)) = flown.filter(|_| more > 0.0) {
            let phase = self.duty + swing * (1.0 - self.duty);
            self.phase = (phase - 0.5 * side as f32).rem_euclid(1.0);
        }
    }

    fn tick(&mut self, body: &Body<'_>, velocity: Vec3, spin: f32, h: f32) {
        let size = body.size();
        let time = size.sqrt();
        let spin = if spin.abs() > WHIP {
            self.whirl(spin * h);
            self.velocity = velocity;
            self.whirled = true;
            0.0
        } else {
            spin
        };
        for foot in &mut self.feet {
            foot.hop = foot.hop.and_then(|mut hop| {
                hop.done += h / (HOP.0 * time);
                (hop.done < 1.0).then_some(hop)
            });
        }
        // Lancé puis arrêté net : les pieds en l'air visaient bien plus loin que lui.
        let lost = self.velocity.with_y(0.0).length() - velocity.with_y(0.0).length();
        self.whirled |= lost > JOLT * time;
        let change = (velocity - self.velocity).with_y(0.0) * 18.0;
        self.velocity += (velocity - self.velocity) * toward(18.0, h);
        self.spin += (spin - self.spin) * toward(16.0, h);
        // Tourner en avançant demande aussi une accélération, vers l'intérieur.
        let pull = change.clamp_length_max(0.45 * GRAVITY);
        // En vol, rien ne redresse ni ne penche le corps.
        let grip = if self.feet.iter().any(|f| f.planted) {
            7.0
        } else {
            1.0
        };
        self.effort += (pull - self.effort) * toward(grip / time, h);
        self.squash_speed += (-180.0 / size * self.squash - 24.0 / time * self.squash_speed) * h;
        self.squash += self.squash_speed * h;
        let flat = self.velocity.with_y(0.0);
        let speed = flat.length();
        let forward = turned(self.yaw, body.gait.walker.forward);
        let walking = speed > STILL * time * if self.stepping { 1.0 } else { 1.8 };
        let ahead = if walking {
            flat.dot(forward) / speed
        } else {
            1.0
        };
        self.ahead += (ahead - self.ahead) * toward(9.0 / time, h);
        self.run += (running(speed, size) - self.run) * toward(9.0 / time, h);
        let gait = if self.stepping {
            smoothstep(speed / (0.55 * time)).max(0.25)
        } else {
            0.0
        };
        self.gait += (gait - self.gait) * toward(8.0 / time, h);
        if self.air {
            for foot in &mut self.feet {
                foot.drift *= (-h * 12.0).exp();
            }
            self.base = self.place.y;
            self.base_speed = velocity.y;
            return;
        }
        // Dans un escalier, un pas par marche.
        let steep = self.climb.abs();
        let mut pace = cadence(speed, size).max(SLOWEST / time);
        if steep > 0.3 {
            pace = pace.max(60.0 * speed * steep / (CLIMB * size));
        }
        // De côté et à reculons, des pas plus courts.
        pace *= 1.0 + 0.5 * self.sideways() + 0.15 * (-self.ahead).max(0.0);
        // Pivoter : un pas par radian environ.
        pace = pace.max(60.0 * self.spin.abs().min(3.0));
        self.cadence += (pace - self.cadence) * toward(9.0 / time, h);
        self.linger((duty(speed, size) - self.duty) * toward(9.0 / time, h));
        if !self.stepping {
            self.start(body, walking);
        }
        if self.stepping {
            self.turn_over(body, walking, h);
        }
        for side in 0..2 {
            if !self.feet[side].planted {
                self.aim(body, side, h);
            }
        }
        self.balance(body, h);
        self.reach(body, h);
    }

    /// Inclinaison du corps autour du sol sous lui, puis du bassin seul (repère du modèle).
    pub fn posture(&self, body: &Body<'_>) -> (Quat, Quat) {
        // Équilibre : la force du sol passe par le centre de masse.
        let turn = Quat::from_rotation_y(-self.yaw);
        let flat = self.velocity.with_y(0.0);
        let inward = Vec3::Y.cross(flat) * self.spin;
        let pull = turn * (self.effort * 0.55 + inward * 0.35).with_y(0.0) * self.lean;
        let angle = (pull.length() / GRAVITY).atan().min(0.32);
        let lean = match pull.try_normalize() {
            Some(way) if !self.air => Quat::from_axis_angle(Vec3::Y.cross(way), angle),
            _ => Quat::IDENTITY,
        };
        // En montant, le buste avance : environ 15° dans un escalier.
        let forward = body.gait.walker.forward;
        let facing = (turn * flat).dot(forward).signum();
        let uphill = (self.climb * facing).clamp(-0.2, 0.8) * 0.24 * self.lean * self.gait;
        let tilt = Quat::from_axis_angle(forward.cross(Vec3::Y), -uphill);
        (lean, tilt)
    }

    /// Ce que le corps doit descendre pour que chaque jambe atteigne ses appuis d'ici un tiers de
    /// seconde.
    fn foresee(&self, body: &Body<'_>) -> f32 {
        let size = body.size();
        let time = size.sqrt();
        let flat = self.velocity.with_y(0.0);
        let period = self.period();
        let step = period * 0.5 / body.scale.max(1e-3).sqrt();
        let pace = flat.length() / time;
        let way = flat.normalize_or_zero();
        let mut need = 0.0f32;
        let (lean, tilt) = self.posture(body);
        let late = self.base - self.level();
        // Une jambe est la plus tendue quand son pied se pose et quand il se lève.
        let mut times = [0.0; 3];
        if self.stepping {
            for side in 0..2 {
                let left = if self.feet[side].planted {
                    self.duty - self.foot_phase(side) - 0.004
                } else {
                    (1.0 - self.swing(side)) * (1.0 - self.duty) + 0.004
                };
                times[side + 1] = (left * period).max(0.0);
            }
        }
        for t in times.into_iter().filter(|t| *t <= 0.5 * time) {
            let mut then = *self;
            // Il freine peut-être : le corps ira moins loin que son allure ne le dit.
            let slower = (self.effort.dot(way) * t * 0.5).clamp(-0.7 * flat.length(), 0.0);
            then.place += ((flat + way * slower) * t).as_dvec3();
            then.yaw += self.spin * t;
            let turned_over = if self.stepping { t / period } else { 0.0 };
            then.phase = (self.phase + turned_over).rem_euclid(1.0);
            if self.stepping {
                for side in 0..2 {
                    let foot = &mut then.feet[side];
                    if !foot.planted {
                        foot.from = foot.to;
                    }
                    let phase = (then.phase + 0.5 * side as f32).rem_euclid(1.0);
                    // Un pied qui repart, puis se repose, n'a pas encore de place.
                    let again = foot.planted && turned_over > 1.0 - self.duty;
                    foot.planted = phase < self.duty && !again;
                }
            }
            // Le corps suit ses appuis avec un peu de retard.
            let base = then.level() + late;
            let (phase, strength) = then.captured();
            let hips = body.gait.hips(
                phase,
                (strength, self.run),
                pace,
                (step, self.duty),
                (lean, tilt),
            );
            for side in 0..2 {
                if !then.feet[side].planted {
                    continue;
                }
                let leg = &body.gait.walker.legs[side];
                let (ankle, _, _) = then.ankle(body, side, then.heel_room(body, side));
                let tall_hip = hips[side].y * body.scale;
                let hip =
                    then.place + turned(then.yaw, hips[side].with_y(0.0) * body.scale).as_dvec3();
                let wide = (ankle - hip).as_vec3().with_y(0.0).length();
                let long = leg.bones.iter().sum::<f32>() * STRAIGHT * body.scale;
                let tall = (long * long - wide * wide).max(0.0).sqrt();
                need = need.max((base - ankle.y) as f32 + tall_hip - tall);
            }
        }
        (need - 0.004 * size).clamp(0.0, 0.3 * size)
    }

    /// Descend le corps à l'avance, assez pour que chaque jambe atteigne son appui.
    fn reach(&mut self, body: &Body<'_>, h: f32) {
        let w = 11.0 / body.size().sqrt();
        self.low_speed += (w * w * (self.need - self.low) - 2.0 * w * self.low_speed) * h;
        self.low += self.low_speed * h;
    }

    /// Debout : commence un pas si le corps part, ou si un pied n'est plus à sa place.
    fn start(&mut self, body: &Body<'_>, walking: bool) {
        let size = body.size();
        let off = [0, 1].map(|side| {
            let (far, turned) = self.misplaced(body, side);
            far / (0.13 * size) + turned / 0.45
        });
        let worst = if off[0] >= off[1] { 0 } else { 1 };
        let side = if walking {
            // Le pied le plus en arrière part le premier.
            let behind = |s: usize| {
                (self.feet[s].from.at - self.place)
                    .as_vec3()
                    .dot(self.velocity)
            };
            if (behind(0) - behind(1)).abs() < 1e-3 {
                worst
            } else {
                usize::from(behind(1) < behind(0))
            }
        } else if off[worst] > 1.0 {
            worst
        } else {
            return;
        };
        self.phase = (self.duty - 0.5 * side as f32).rem_euclid(1.0);
        self.stepping = true;
        self.lift(body, side);
    }

    fn lift(&mut self, body: &Body<'_>, side: usize) {
        self.feet[side].planted = false;
        self.feet[side].chosen = None;
        let mut goal = self.goal(body, side);
        self.settle(side, &mut goal);
        self.feet[side].to = goal;
    }

    /// Hauteur et décalage trouvés par [`Self::footing`].
    fn settle(&self, side: usize, goal: &mut FootPlace) {
        let foot = &self.feet[side];
        match foot.ground {
            Some((y, slope, shift)) => {
                goal.at += shift.as_dvec3();
                goal.at.y = y;
                goal.slope = slope;
            }
            None => goal.at.y = foot.from.at.y,
        }
    }

    /// Fait tourner le cycle et change les appuis.
    fn turn_over(&mut self, body: &Body<'_>, walking: bool, h: f32) {
        let speed = self.velocity.with_y(0.0).length();
        // Une place décalée vers l'avant s'atteint un peu plus tard, vers l'arrière plus tôt.
        let mut rate = 1.0;
        for side in 0..2 {
            let foot = &self.feet[side];
            if let (false, Some((_, _, shift))) = (foot.planted, foot.ground)
                && speed > 0.05
            {
                let left = (1.0 - self.swing(side)).max(0.15) * (1.0 - self.duty) * self.period();
                let late = shift.dot(self.velocity) / (speed * speed);
                rate = (left / (left + late).max(0.05)).clamp(0.6, 1.6);
            }
        }
        // Le corps tourne plus vite que ses appuis : il les reprend plus tôt.
        let across = turned(self.yaw, body.outward(0));
        let mut strain = 0.0f32;
        for foot in self.feet.iter().enumerate().filter(|(_, f)| f.planted) {
            let (side, from) = (foot.0, foot.1.from);
            let rest = self.place + turned(self.yaw, body.stance(side)).as_dvec3();
            let off = (from.at - rest).as_vec3().with_y(0.0) / body.size();
            let aside = off.dot(across).abs();
            let turned = wrap(from.yaw - self.yaw).abs();
            // Départ brusque : cet appui est resté derrière sa place dans la foulée.
            let due = (self.foot_phase(side) - 0.5 * self.duty) * self.period() * speed;
            let late = -off.dot(self.velocity.normalize_or_zero()) - due / body.size();
            let late = if walking {
                (late - LATE.0) / LATE.1
            } else {
                0.0
            };
            strain = strain
                .max((aside - ASIDE.0) / ASIDE.1)
                .max((turned - TWIST.0) / TWIST.1)
                .max(late);
        }
        rate *= 1.0 + HURRY * strain.min(1.0) * (1.0 - self.run);
        self.phase = (self.phase + h * rate / self.period()).rem_euclid(1.0);
        for side in 0..2 {
            let phase = self.foot_phase(side);
            if self.feet[side].planted {
                // Au-delà de la moitié du vol, ce serait une pose manquée, pas un décollage.
                if phase < self.duty || phase > (self.duty + 1.0) * 0.5 {
                    continue;
                }
                let other = 1 - side;
                if walking {
                    self.lift(body, side);
                    continue;
                }
                let (far, turned) = self.misplaced(body, side);
                if far > 0.05 * body.size() || turned > 0.2 {
                    self.lift(body, side);
                } else if self.feet[other].planted {
                    self.stepping = false;
                }
            } else if phase < self.duty {
                let foot = &mut self.feet[side];
                foot.from = foot.to;
                foot.planted = true;
                self.whirled = false;
                foot.ground = None;
                foot.chosen = None;
            }
        }
    }

    /// Un pied en l'air suit sa place d'arrivée, et l'atteint exactement.
    fn aim(&mut self, body: &Body<'_>, side: usize, h: f32) {
        let (goal, k) = if let Some(place) = self.feet[side].chosen {
            let left = (1.0 - self.swing(side)) * (1.0 - self.duty) * self.period();
            (place, (h * 2.5 / (left - 0.02).max(h * 2.5)).min(1.0))
        } else {
            let mut goal = self.goal(body, side);
            self.settle(side, &mut goal);
            (goal, toward(16.0, h))
        };
        let to = &mut self.feet[side].to;
        to.at += (goal.at - to.at) * f64::from(k);
        to.yaw += wrap(goal.yaw - to.yaw) * k;
        to.slope += (goal.slope - to.slope) * k;
        let foot = &mut self.feet[side];
        let gap = (foot.to.at.y - foot.from.at.y) as f32;
        let flat = 1.0 - smoothstep((foot.from.slope.abs() + foot.to.slope.abs()) / 0.1);
        let tread = smoothstep((gap.abs() / body.size() - 0.05) / 0.08) * flat;
        foot.tread += (tread.copysign(gap) - foot.tread) * toward(16.0, h);
    }

    /// Appui d'où l'on vient, appui où l'on va, et part du poids déjà passée sur le second.
    fn support(&self) -> (FootPlace, FootPlace, f32) {
        // En descente, il tient sur la jambe d'appui, puis se laisse descendre sur l'autre.
        let bend = 2.0 + 2.0 * smoothstep((-self.climb - 0.2) / 0.3);
        let [a, b] = &self.feet;
        match (a.planted, b.planted) {
            (false, true) => (b.from, a.to, 0.5 * self.swing(0).powf(bend)),
            (true, false) => (a.from, b.to, 0.5 * self.swing(1).powf(bend)),
            _ => {
                let first = usize::from(self.foot_phase(1) < self.foot_phase(0));
                let held = |f: &Foot| if f.planted { f.from } else { f.to };
                let (front, rear) = (&self.feet[first], &self.feet[1 - first]);
                let double = (self.duty - 0.5).max(0.02);
                let part = if self.stepping {
                    0.5 + 0.5 * (self.foot_phase(first) / double).min(1.0)
                } else {
                    0.5
                };
                (held(rear), held(front), part)
            }
        }
    }

    /// Hauteur des appuis, là où se trouve le poids.
    fn level(&self) -> f64 {
        let (rear, front, part) = self.support();
        rear.at.y + (front.at.y - rear.at.y) * f64::from(part)
    }

    /// Hauteur du corps au-dessus de ses appuis, et pente suivie.
    fn balance(&mut self, body: &Body<'_>, h: f32) {
        let time = body.size().sqrt();
        let (rear, front, part) = self.support();
        let gap = front.at - rear.at;
        let far = gap.as_vec3().with_y(0.0).length();
        let target = rear.at.y + gap.y * f64::from(part);
        let slope = if self.stepping && far > 0.12 * body.size() {
            let way = gap.as_vec3().with_y(0.0).dot(self.velocity).signum();
            (gap.y as f32 / far).clamp(-1.0, 1.0) * way
        } else if self.stepping {
            self.climb
        } else {
            0.0
        };
        self.climb += (slope - self.climb) * toward(5.0 / time, h);
        // Ressort critique qui suit la montée du corps : pas de retard sur une rampe.
        let w = 11.0 / time;
        let error = (target - self.base) as f32;
        let rise = self.climb * self.velocity.with_y(0.0).length();
        let pull = w * w * error + 2.0 * w * (rise - self.base_speed);
        self.base_speed += pull * h;
        self.base += f64::from(self.base_speed * h);
    }

    /// Position tenue par un pied en l'air pendant un saut : sous le corps, jambes souples.
    fn hanging(&self, body: &Body<'_>, side: usize) -> DVec3 {
        let size = body.size();
        let split = if side == 0 { 0.10 } else { -0.12 };
        let ahead = split * smoothstep(self.gait);
        let up = if side == 0 { 0.10 } else { 0.05 };
        let offset =
            body.stance(side) + body.gait.walker.forward * (ahead * size) + Vec3::Y * (up * size);
        self.place + turned(self.yaw, offset).as_dvec3()
    }

    /// Point de la semelle sous la cheville d'un pied (monde), relevé de la pointe (rad),
    /// direction (rad) et pente.
    pub fn sole(&self, body: &Body<'_>, side: usize) -> (DVec3, f32, f32, f32) {
        let foot = &self.feet[side];
        if self.air {
            let at = self.hanging(body, side) + foot.drift.as_dvec3();
            return (at, -0.35, self.yaw, 0.0);
        }
        let (mut at, pitch, mut yaw, slope) = self.tread(body, side);
        if let Some(hop) = foot.hop {
            at -= (hop.way * hop.left()).as_dvec3();
            at.y += f64::from(HOP.1 * body.size() * hop.height());
            yaw -= hop.turn * hop.left();
        }
        (at, pitch, yaw, slope)
    }

    /// Même chose pour un corps au sol, sans le petit saut d'un demi-tour ([`Hop`]).
    fn tread(&self, body: &Body<'_>, side: usize) -> (DVec3, f32, f32, f32) {
        let foot = &self.feet[side];
        let g = body.gait;
        let size = body.size();
        let back = (-self.ahead).clamp(0.0, 1.0);
        let front = self.ahead.clamp(0.0, 1.0);
        let live = self.gait;
        // Une montée se pose à plat, une descente par l'avant du pied.
        // Sur une marche, le pied s'incline autrement que sur le plat.
        let stairs = foot.tread.abs();
        let up = foot.tread > 0.0;
        let tread = if up { 0.0 } else { -0.5 };
        if foot.planted {
            let phase = self.foot_phase(side);
            let x = if self.stepping {
                (phase / self.duty).min(1.0)
            } else {
                0.5
            };
            let pitch = |x: f32| {
                let walk = g.walk.curve.stance(x);
                walk + (g.run.curve.stance(x) - walk) * self.run
            };
            let human = pitch(x) * front + pitch(1.0 - x) * back * BACK;
            let climbing = tread * (1.0 - smoothstep(x / 0.3))
                - 0.45 * smoothstep((x - 0.6) / 0.4) * f32::from(u8::from(up))
                - 0.6 * smoothstep((x - 0.5) / 0.5) * f32::from(u8::from(!up));
            let pitch = (human + (climbing - human) * stairs) * live;
            return (foot.from.at, pitch, foot.from.yaw, foot.from.slope);
        }
        let s = self.swing(side);
        // Un petit pas de calage, corps presque arrêté, se lève franchement au lieu de raser.
        let (front, back) = (front * live, back * live);
        let at = |x: f32| {
            let (w, r) = (g.walk.curve.swing(x), g.run.curve.swing(x));
            let m = |a: f32, b: f32| a + (b - a) * self.run;
            (
                m(w.pitch, r.pitch),
                (1.0 - self.duty) * x + self.duty * m(w.ahead, r.ahead),
                m(w.lift, r.lift),
                m(w.out, r.out),
            )
        };
        let (f, b) = (at(s), at(1.0 - s));
        // De côté ou sur place, un simple arc.
        let arc = (1.0 - front - back).max(0.0);
        // Course : le pied est au-dessus de sa place un peu avant de toucher le sol.
        let early = at((s / (1.0 - 0.04 * self.run)).min(1.0));
        let ahead = early.1 * front + (1.0 - b.1) * back + smoothstep(s) * arc;
        let lift = f.2 * front + b.2 * back + 0.05 * (std::f32::consts::PI * s).sin() * arc;
        let out = f.3 * front + b.3 * back;
        let human = f.0 * front + b.0 * back * BACK;
        let leave = if up { -0.45 } else { -0.6 };
        let climbing = leave * (1.0 - smoothstep(s / 0.5)) + tread * smoothstep((s - 0.4) / 0.6);
        let climbing = climbing * live;
        let pitch = human + (climbing - human) * stairs;
        // Montée : le pied s'élève d'abord ; descente : il avance d'abord. Sur une marche, il
        // contourne le nez.
        let gap = foot.to.at - foot.from.at;
        let tread = smoothstep((gap.y.abs() as f32 / size - 0.05) / 0.08)
            * (1.0 - smoothstep((foot.from.slope.abs() + foot.to.slope.abs()) / 0.1));
        let around = if gap.y > 0.0 {
            smoothstep(s.powf(1.5))
        } else {
            1.0 - smoothstep((1.0 - s).powf(1.5))
        };
        let ahead = ahead + (around - ahead) * tread;
        let high = if gap.y > 0.0 {
            1.0 - (1.0 - s).powi(3)
        } else {
            smoothstep((s - 0.15) / 0.85)
        };
        let clear = (gap.y.abs() as f32 * 0.3).min(0.07 * size) * (std::f32::consts::PI * s).sin();
        let stride = gap.as_vec3().with_y(0.0).length() / size;
        let reach = self.run + (1.0 - self.run) * (0.55 + 0.45 * (stride / 1.2).min(1.0));
        let across = turned(self.yaw, body.outward(side));
        let mut place = foot.from.at + gap.with_y(0.0) * f64::from(ahead);
        place += (across * (out * size)).as_dvec3();
        place.y += gap.y * f64::from(high) + f64::from(lift * size * reach + clear);
        let settle = if gap.y < 0.0 { 0.55 } else { 0.85 };
        let room = 1.0 - smoothstep((s - settle) / (1.0 - settle));
        place.y += f64::from(self.over(body, side, place, pitch, room) * smoothstep(s / 0.15));
        let yaw = foot.from.yaw + wrap(foot.to.yaw - foot.from.yaw) * smoothstep(s);
        let slope = foot.from.slope + (foot.to.slope - foot.from.slope) * s;
        (place, pitch, yaw, slope)
    }

    /// Cheville d'un pied (monde), rotation du pied depuis le repos et relevé de la pointe. Le
    /// talon se lève de `more` radians en plus, autour de l'avant du pied.
    pub fn ankle(&self, body: &Body<'_>, side: usize, more: f32) -> (DVec3, Quat, f32) {
        let (at, pitch, yaw, slope) = self.sole(body, side);
        let pitch = pitch - more;
        let w = &body.gait.walker;
        let across = w.forward.cross(Vec3::Y);
        let base = Quat::from_rotation_y(yaw) * Quat::from_axis_angle(across, slope);
        let ankle = base * (rolled(&w.legs[side], w.forward, pitch) * body.scale);
        (
            at + ankle.as_dvec3(),
            base * Quat::from_axis_angle(across, pitch),
            pitch,
        )
    }

    /// Ce que le talon d'un pied peut encore se lever (rad) pour que la jambe l'atteigne : en
    /// fin d'appui, puis de moins en moins en l'air.
    pub fn heel_room(&self, body: &Body<'_>, side: usize) -> f32 {
        if self.air || !self.stepping {
            return 0.0;
        }
        let part = if self.feet[side].planted {
            smoothstep((self.foot_phase(side) / self.duty - 0.35) / 0.3)
        } else {
            1.0 - smoothstep(self.swing(side) / 0.5)
        };
        // Pied vertical, se lever encore ne rapproche plus la cheville.
        (part * 0.9 * (1.0 - (-self.ahead).clamp(0.0, 1.0)))
            .min(1.35 + self.sole(body, side).1)
            .max(0.0)
    }

    /// Part d'un pied que le bassin doit atteindre : 1 en appui, 0 en plein vol, sans saut entre les deux.
    pub fn holds(&self, side: usize) -> f32 {
        if self.air {
            0.0
        } else if self.feet[side].planted {
            1.0 - self.feet[side].hop.map_or(0.0, |hop| hop.height())
        } else {
            let s = self.swing(side);
            smoothstep((s - 0.5) / 0.5).max(1.0 - smoothstep(s / 0.2))
        }
    }
}
