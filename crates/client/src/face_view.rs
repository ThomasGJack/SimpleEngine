//! Phase 200 : le visage affiché. Chaque personnage proche reçoit un [`Face`] : ce qu'il ressent, dit et
//! regarde, d'où se calcule la forme de son visage à l'instant exact de l'image.
//!
//! Tout se passe sur la machine qui affiche : rien de ce qui est lu sur le visage d'un joueur
//! (Miroir) n'est envoyé ni gardé.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glam::{EulerRot, Mat4, Quat, Vec3};
use se_character::face::{
    FACE_MORPHS, FAR_FACE, FaceAsk, FacePose, GazeKeeper, MUSCLES, Muscle, NEAR_FACE,
};
use se_character::{Character, Expression, FaceCapture, LipSync};
use se_ecs::LookAt;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_render::{Folds, LivingLook};

use crate::character_view::CharacterSlot;

/// Yeux d'un personnage debout (repère du personnage, m).
pub const EYES: Vec3 = Vec3::new(0.0, 1.667, 0.095);
/// Au-delà, on ne se regarde plus (m).
const TALKING_DISTANCE: f32 = 4.0;
/// Ce qui bouge attire l'œil jusqu'à cette distance (m).
const NOTICED: f32 = 12.0;
/// Un même choix de cible dure au moins ce temps (s).
const ATTENTION: f64 = 1.4;

/// Noms des formes d'un modèle, reconnus une fois pour tous ses porteurs : rang du muscle.
type Known = Arc<[Option<u8>]>;

/// Poids d'une pièce dans `Frame3d::morph_weights`.
#[derive(Debug, Clone)]
pub(crate) struct Row {
    start: usize,
    muscles: Known,
    /// Traits et réglages du personnage, auxquels le visage s'ajoute.
    base: Vec<f32>,
}

/// Visage d'un personnage affiché.
#[derive(Debug, Clone, Default)]
pub struct Face {
    lip: Option<LipSync>,
    /// Où en est la phrase à l'instant [`Self::at`] (s).
    lip_time: f32,
    /// Instant de l'image pour lequel le reste vaut (s).
    at: f64,
    expression: Option<Expression>,
    capture: Vec<(Muscle, f32)>,
    mood: [f32; 8],
    seed: u32,
    someone: bool,
    still: bool,
    /// Distance à l'œil qui regarde (m).
    distance: f32,
    /// Rotation de la tête vers la cible (degrés : gauche, haut).
    head: [f32; 2],
    /// Rotation des yeux dans la tête (degrés : gauche, haut).
    eyes: [f32; 2],
    /// Distance de la cible (m) : les yeux convergent.
    focus: f32,
    /// Centres des yeux, gauche puis droit.
    centers: [Vec3; 2],
    pub(crate) rows: Vec<Row>,
}

impl Face {
    /// Visage arrêté d'un aperçu : ce qui se dit et se ressent, sans clignement.
    #[must_use]
    pub fn still(lip: Option<&LipSync>, expression: Option<&Expression>, now: f64) -> Self {
        Self {
            lip: lip.cloned(),
            lip_time: lip.map_or(0.0, |l| l.time),
            at: now,
            expression: expression.cloned(),
            still: true,
            focus: 2.0,
            ..Self::default()
        }
    }

    /// Le même, dans une tête dont les yeux sont en `centers`.
    pub(crate) fn placed(mut self, centers: [Vec3; 2]) -> Self {
        self.centers = centers;
        self
    }

    /// Le même, tête et yeux tournés vers la gauche et le haut (degrés).
    #[must_use]
    pub fn turned(mut self, head: [f32; 2], eyes: [f32; 2]) -> Self {
        (self.head, self.eyes) = (head, eyes);
        self
    }

    /// Visage qui vit : il cligne et son regard bouge, `seed` propre au personnage.
    #[must_use]
    pub fn alive(mut self, seed: u32) -> Self {
        self.still = false;
        self.seed = seed;
        self
    }

    /// Forme du visage à l'instant `now` (s).
    #[must_use]
    pub fn pose(&self, now: f64) -> FacePose {
        let t = self.lip_time + (now - self.at) as f32;
        let speech = self.lip.as_ref().and_then(LipSync::speech).map(|s| (s, t));
        let mouth = match (&self.lip, speech) {
            (Some(lip), None) if t < lip.duration() + 0.3 => Some(lip.weights_at(t)),
            _ => None,
        };
        let mut pose = FacePose::at(&FaceAsk {
            now,
            seed: self.seed,
            expression: self.expression.as_ref(),
            speech,
            asks: self.lip.as_ref().is_some_and(LipSync::asks),
            mood: self.mood,
            someone: self.someone,
            mouth,
            capture: &self.capture,
            still: self.still,
        });
        pose.follow_lids(self.eyes[1] + pose.gaze[1]);
        pose.simplify(self.distance);
        pose
    }

    /// Écrit dans `weights` la forme du visage à l'instant `now`.
    pub(crate) fn write(&self, now: f64, weights: &mut [f32]) {
        if self.rows.is_empty() {
            return;
        }
        let pose = self.pose(now);
        for row in &self.rows {
            let out = weights.iter_mut().skip(row.start);
            for ((w, base), muscle) in out.zip(&row.base).zip(row.muscles.iter()) {
                *w = match muscle.and_then(|m| pose.weights.get(usize::from(m))) {
                    Some(v) => (base + v).min(1.0),
                    None => *base,
                };
            }
        }
    }

    /// Rotation de l'os de la tête, autour de sa base.
    pub(crate) fn head_turn(&self, pose: &FacePose) -> Quat {
        // Le corps regarde vers +Z, sa gauche est +X : tourner à gauche est une rotation positive
        // autour de Y, baisser la tête une rotation positive autour de X.
        Quat::from_euler(
            EulerRot::YXZ,
            (self.head[0] + pose.head[1]).to_radians(),
            (pose.head[0] - self.head[1]).to_radians(),
            pose.head[2].to_radians(),
        )
    }

    /// Matrices des deux globes (gauche, droit) dans la tête posée `head`.
    pub(crate) fn eye_bones(&self, pose: &FacePose, head: &Mat4) -> [Mat4; 2] {
        let converge = |x: f32| (x / self.focus.max(0.25)).atan().to_degrees();
        self.centers.map(|c| {
            let yaw = (self.eyes[0] + pose.gaze[0]).clamp(-38.0, 38.0) - converge(c.x);
            let pitch = (self.eyes[1] + pose.gaze[1]).clamp(-30.0, 26.0);
            let turn = Quat::from_euler(EulerRot::YXZ, yaw.to_radians(), -pitch.to_radians(), 0.0);
            *head * Mat4::from_translation(c) * Mat4::from_quat(turn) * Mat4::from_translation(-c)
        })
    }
}

/// Rang du muscle de chaque forme de `names`.
fn known(names: &[String]) -> Known {
    let of = |n: &String| {
        FACE_MORPHS
            .iter()
            .position(|m| m == n)
            .and_then(|i| u8::try_from(i).ok())
    };
    names.iter().map(of).collect()
}

/// Formes déjà reconnues, par modèle, le temps d'une image.
#[derive(Default)]
pub(crate) struct KnownShapes(HashMap<u32, Known>);

impl KnownShapes {
    pub(crate) fn row(
        &mut self,
        model: u32,
        names: &[String],
        start: usize,
        base: &[f32],
    ) -> Option<Row> {
        let muscles = self.0.entry(model).or_insert_with(|| known(names));
        muscles.iter().any(Option::is_some).then(|| Row {
            start,
            muscles: muscles.clone(),
            base: base.to_vec(),
        })
    }
}

/// Plis et sang d'un visage, pour le dessin de sa peau.
pub(crate) fn paint(pose: &FacePose, look: &mut LivingLook) {
    use Muscle as M;
    let both = |a: M, b: M| (pose.get(a) + pose.get(b)) * 0.5;
    let smile = both(M::SmileL, M::SmileR);
    let nose = both(M::NoseL, M::NoseR);
    look.mouth = (pose.get(M::Jaw) * 2.2)
        .max(0.6 * pose.get(M::Part))
        .max(0.5 * pose.get(M::Stretch))
        .max(0.3 * pose.get(M::Round))
        .max(0.9 * (pose.get(M::UpperLip) + pose.get(M::LowerLip)))
        .min(1.0)
        * (1.0 - pose.get(M::Press));
    look.folds = Folds {
        forehead: both(M::InnerBrowL, M::InnerBrowR).max(both(M::OuterBrowL, M::OuterBrowR)),
        frown: both(M::LowBrowL, M::LowBrowR),
        eyes: (both(M::CheekL, M::CheekR) * 0.9 + both(M::SquintL, M::SquintR) * 0.4).min(1.0),
        cheeks: smile.max(nose * 0.8).max(pose.get(M::UpperLip) * 0.7),
        nose,
        chin: pose.get(M::Chin),
    };
    look.blood = pose.blood;
}

/// Ce qu'un visage retient d'une image à l'autre : où il regarde, et depuis quand il parle.
#[derive(Default)]
struct Memory {
    gaze: GazeKeeper,
    target: Option<Entity>,
    until: f64,
    place: Vec3,
    seen: f64,
    /// Début de la phrase en cours, et retard de l'affichage quand elle est arrivée (s).
    lip: (f64, f64),
}

/// Mémoire des visages d'une fenêtre.
#[derive(Default)]
pub struct Faces(HashMap<Entity, Memory>);

/// Quelqu'un ou quelque chose qu'on peut regarder.
struct Sight {
    entity: Entity,
    eyes: Vec3,
    speed: f32,
    speaking: bool,
}

/// Instant et œil d'une image.
#[derive(Debug, Clone, Copy)]
pub struct Moment {
    /// Instant affiché (s).
    pub now: f64,
    /// Temps écoulé depuis le dernier pas de jeu (s).
    pub ahead: f32,
    /// Œil qui regarde ; `None` : tous les visages sont proches.
    pub eye: Option<Vec3>,
    /// L'heure vient du serveur (client en ligne).
    pub online: bool,
}

/// Angles (degrés, gauche et haut) vers `target` depuis des yeux posés en `from` sur un corps tourné
/// comme `body`.
fn angles(body: Quat, from: Vec3, target: Vec3) -> [f32; 2] {
    let d = body.inverse() * (target - from);
    [
        d.x.atan2(d.z).to_degrees(),
        d.y.atan2(d.x.hypot(d.z)).to_degrees(),
    ]
}

impl Faces {
    /// Donne leur visage aux personnages proches de `slots` ; `bodies` : place de chacun, dans le même
    /// ordre.
    pub fn animate(
        &mut self,
        world: &World,
        (slots, bodies): (&mut [CharacterSlot], &[Mat4]),
        targets: &HashMap<Entity, Vec3>,
        moment: Moment,
    ) {
        let now = moment.now;
        let mut sights = Vec::new();
        for (slot, body) in slots.iter().zip(bodies) {
            let Some(entity) = slot.entity else { continue };
            let eyes = body.transform_point3(EYES);
            let memory = self.0.entry(entity).or_insert_with(|| Memory {
                place: eyes,
                seen: now,
                ..Memory::default()
            });
            let dt = (now - memory.seen) as f32;
            let speed = if (1e-3..0.5).contains(&dt) {
                eyes.distance(memory.place) / dt
            } else {
                0.0
            };
            if dt.abs() > 1e-3 {
                (memory.place, memory.seen) = (eyes, now);
            }
            let speaking = world.get::<LipSync>(entity).is_some_and(|l| !l.finished());
            sights.push(Sight {
                entity,
                eyes,
                speed,
                speaking,
            });
        }
        // Sans autre personnage près de la caméra, c'est elle qu'on regarde : le joueur est derrière.
        let watcher = moment.eye.filter(|eye| {
            sights
                .iter()
                .all(|s| s.eyes.distance(*eye) > 3.0 || s.eyes.distance(*eye) < 0.4)
        });
        let mut shown = HashSet::new();
        for (slot, body) in slots.iter_mut().zip(bodies) {
            let Some(entity) = slot.entity else { continue };
            shown.insert(entity);
            let eyes = body.transform_point3(EYES);
            let distance = moment.eye.map_or(0.0, |e| e.distance(eyes));
            if distance > FAR_FACE {
                slot.face = None;
                continue;
            }
            let Some(memory) = self.0.get_mut(&entity) else {
                continue;
            };
            let lip = world.get::<LipSync>(entity);
            let mut face = Face {
                lip: lip.cloned(),
                lip_time: lip.map_or(0.0, |l| lip_time(l, memory, moment)),
                at: now,
                expression: world.get::<Expression>(entity).cloned(),
                capture: world
                    .get::<FaceCapture>(entity)
                    .map(captured)
                    .unwrap_or_default(),
                mood: mood(world, entity),
                seed: (entity.to_bits() as u32).wrapping_mul(0x9e37_79b9),
                distance,
                focus: 6.0,
                centers: slot.eye_centers,
                ..Face::default()
            };
            let (_, turn, _) = body.to_scale_rotation_translation();
            let mut aim = [0.0f32; 2];
            // Au loin, le regard ne se voit plus : la tête reste celle de l'animation.
            if distance < NEAR_FACE * 2.5 {
                let chosen = targets.get(&entity).copied();
                let place = chosen
                    .or_else(|| self::choose(memory, entity, (turn, eyes), &sights, watcher, now));
                if let Some(place) = place {
                    aim = angles(turn, eyes, place);
                    face.focus = eyes.distance(place);
                    face.someone = chosen.is_none() || face.focus < TALKING_DISTANCE;
                }
                // Plus loin que l'épaule, on renonce.
                if aim[0].abs() > 95.0 {
                    aim = [0.0; 2];
                    face.focus = 6.0;
                    face.someone = false;
                }
            }
            (face.head, face.eyes) = memory.gaze.step(aim, now);
            slot.face = Some(face);
        }
        self.0.retain(|e, _| shown.contains(e));
    }
}

/// Où en est la phrase. En ligne, l'image a un léger retard sur le serveur mais le son part dès qu'il
/// arrive : les lèvres partent avec lui.
fn lip_time(lip: &LipSync, memory: &mut Memory, moment: Moment) -> f32 {
    if !moment.online || lip.start <= 0.0 {
        return lip.time + moment.ahead;
    }
    if memory.lip.0 != lip.start {
        let late = moment.now - lip.start;
        // Une phrase commencée depuis longtemps (on vient d'arriver) se prend en route.
        memory.lip = (lip.start, if late.abs() < 0.6 { late } else { 0.0 });
    }
    (moment.now - lip.start - memory.lip.1) as f32
}

fn captured(capture: &FaceCapture) -> Vec<(Muscle, f32)> {
    let values = capture.current();
    (se_character::FACE_CHANNELS.iter().zip(values))
        .flat_map(|(name, v)| {
            Muscle::named(name)
                .into_iter()
                .map(move |m| (m, v.clamp(0.0, 1.0)))
        })
        .collect()
}

/// Humeur de fond d'un PNJ qui a une vie : un visage content, abattu ou fatigué, sans excès.
fn mood(world: &World, entity: Entity) -> [f32; 8] {
    use se_character::Emotion as E;
    let mut out = [0.0f32; 8];
    if let Some(m) = world.get::<se_gameplay::Mood>(entity) {
        out[E::Joy as usize] = ((m.value - 25.0) / 75.0).clamp(0.0, 1.0) * 0.30;
        let low = ((-m.value - 20.0) / 80.0).clamp(0.0, 1.0);
        let cross = m.label == "furieux";
        out[if cross { E::Anger } else { E::Sadness } as usize] = low * 0.45;
    }
    if let Some(energy) = world
        .get::<se_gameplay::Needs>(entity)
        .and_then(|n| n.values.get("energy"))
    {
        out[E::Tired as usize] = ((35.0 - energy) / 35.0).clamp(0.0, 1.0) * 0.7;
    }
    out
}

/// Ce que `entity` regarde de lui-même : qui lui parle, ce qui passe vite, ou qui est tout près.
fn choose(
    memory: &mut Memory,
    entity: Entity,
    (body, eyes): (Quat, Vec3),
    sights: &[Sight],
    watcher: Option<Vec3>,
    now: f64,
) -> Option<Vec3> {
    let ahead = |p: Vec3| angles(body, eyes, p)[0].abs() < 75.0;
    let place = |e: Entity| sights.iter().find(|s| s.entity == e).map(|s| s.eyes);
    if now < memory.until && now >= memory.until - ATTENTION * 1.5 {
        match memory.target {
            // La caméra se note par le personnage lui-même.
            Some(e) if e == entity => return watcher.filter(|w| ahead(*w)),
            Some(e) => {
                if let Some(p) = place(e).filter(|p| ahead(*p)) {
                    return Some(p);
                }
            }
            None => return None,
        }
    }
    let score = |s: &Sight| {
        let d = s.eyes.distance(eyes);
        if s.entity == entity || d > NOTICED || !ahead(s.eyes) {
            return 0.0;
        }
        let near = (1.0 - d / TALKING_DISTANCE).max(0.0);
        let voice = if s.speaking && d < TALKING_DISTANCE * 1.5 {
            1.5
        } else {
            0.0
        };
        near + voice + (s.speed - 0.6).clamp(0.0, 3.0) * 0.4 * (1.0 - d / NOTICED)
    };
    let best = sights
        .iter()
        .map(|s| (score(s), s))
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .filter(|b| b.0 > 0.15);
    memory.until = now + ATTENTION;
    let (target, at) = match best {
        Some((_, s)) => (Some(s.entity), Some(s.eyes)),
        None => match watcher.filter(|w| w.distance(eyes) < TALKING_DISTANCE && ahead(*w)) {
            Some(w) => (Some(entity), Some(w)),
            None => (None, None),
        },
    };
    memory.target = target;
    at
}

/// Points regardés par les personnages qui ont un « `LookAt` », depuis l'origine de l'image.
pub(crate) fn looked_at(
    world: &mut World,
    slots: &[CharacterSlot],
    origin: glam::DVec3,
    online: bool,
) -> HashMap<Entity, Vec3> {
    let asked: Vec<(Entity, LookAt)> = (slots.iter().filter_map(|s| s.entity))
        .filter_map(|e| Some((e, *world.get::<LookAt>(e)?)))
        .filter(|(_, l)| l.weight > 0.0)
        .collect();
    let mut out = HashMap::new();
    for (entity, look) in asked {
        let target = look
            .target
            .and_then(|id| se_anim::cited_entity(world, id, !online));
        let place = match (target, look.point) {
            (None, Some(p)) if look.target.is_none() => Some((p.as_dvec3() - origin).as_vec3()),
            (Some(t), point) => world.get::<se_ecs::Transform3d>(t).map(|place| {
                let person = world.get::<Character>(t).is_some();
                let offset = point.unwrap_or(if person { EYES } else { Vec3::ZERO });
                place.seen_from(origin).matrix().transform_point3(offset)
            }),
            _ => None,
        };
        if let Some(place) = place {
            out.insert(entity, place);
        }
    }
    out
}

const _: () = assert!(MUSCLES < 256);
