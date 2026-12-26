//! Chair qui s'écrase, ballotte et reprend sa forme (image seulement : rien n'en dépend).
//!
//! Chaque membre porte une nappe de cellules posée sur sa peau. Une cellule a une inertie : elle
//! traîne quand l'os accélère, un ressort amorti la ramène. Ce qu'un appui enfonce ressort autour,
//! pour que le volume reste le même. Une nappe ne se calcule que si quelque chose la touche ou la
//! secoue ; au repos elle garde sa forme sans rien coûter.
//!
//! L'image lit la nappe par une surface lisse (B-spline quadratique) : [`FleshBody::displace`] est
//! la copie sur le processeur de ce que fait `flesh.wgsl`.

mod learned;

pub use learned::{
    Compared, FINE_CELLS, INPUTS, LEARNED_FROM, OUTPUTS, SkinPoint, WATCHED, compare, network,
    refined, shader_constants, teach, watched,
};

use std::f32::consts::TAU;
use std::sync::Arc;

use glam::{Affine3A, Mat3A, Mat4, Quat, Vec3, Vec3A, Vec4};

use super::muscles::{self, JointTorque, Limb, MUSCLES};
use super::pads::Softness;
use super::skin::{BodySkin, BoneSkin};
use crate::anatomy::BodyPart;
use crate::skeleton::Skeleton;
use se_neural::Learned;
use se_physics::{QueryFilter3d, RayQuery3d, ray_in, surface_in};

/// Cellules autour et le long d'un membre, du plus grossier au plus fin.
pub const LEVELS: [[usize; 2]; 4] = [[8, 6], [12, 9], [16, 12], [24, 16]];
/// Plus grand sous-pas (s).
const MAX_STEP: f32 = 1.0 / 60.0;
/// Passes d'appui et de volume par sous-pas.
const PASSES: usize = 3;
/// Part de l'amortissement critique : la chair fait deux ou trois oscillations.
const DAMPING: f32 = 0.22;
/// Amortissement ajouté à une nappe appuyée.
const PRESSED: f32 = 0.6;
/// Étalement d'un creux vers les cellules voisines (m²/s).
const SPREAD: f32 = 0.012;
/// Une nappe qui bouge de moins que cela (m) pendant ce temps (s) s'endort.
const STILL: [f32; 2] = [5e-4, 0.25];
/// Quand ni l'os ni l'appui ne bougent plus, la nappe se fige peu à peu entre ces deux temps (s).
const FREEZE: [f32; 2] = [0.6, 1.0];
/// Secousse (m/s en un pas) qui réveille une nappe endormie.
const WAKE: f32 = 0.02;
/// Déplacement d'un appui (m) qui réveille une nappe endormie.
const MOVED: f32 = 4e-4;
/// Au-delà, le personnage a été déplacé d'un coup : rien ne ballotte (m/s).
const JUMP: f32 = 60.0;
/// Enfoncement (m) au-delà duquel la peau n'est plus ramenée en surface : c'est le geste qui
/// traverse le décor, pas la chair.
const RESCUE: f32 = 0.06;
/// Marge (m) cherchée autour d'un membre, qui évite de chercher à l'image suivante.
const SEARCH: f32 = 0.4;
/// Images pendant lesquelles un membre loin de tout est cru sur parole.
const TRUST: u8 = 16;
/// Déplacement (m) sous lequel un membre endormi ne regarde pas de nouveau autour de lui.
const UNMOVED: f32 = 2e-4;
/// Où chercher le décor, en part de la longueur d'un membre.
const PROBES: [f32; 3] = [0.15, 0.5, 0.85];
/// Demi-largeur (part de la longueur) où compte une surface trouvée, et où elle s'efface.
const REACH: [f32; 2] = [0.40, 0.10];
const GRAVITY: Vec3A = Vec3A::new(0.0, -9.81, 0.0);

/// Corpulence et fermeté d'un corps, 1 = moyennes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Build {
    /// Épaisseur de chair.
    pub fat: f32,
    /// Fermeté.
    pub firm: f32,
}

impl Default for Build {
    fn default() -> Self {
        Self {
            fat: 1.0,
            firm: 1.0,
        }
    }
}

/// Fréquence propre de la chair d'un membre (Hz). Ordres de grandeur : tissus mous de la cuisse
/// et des fesses 4 à 6 Hz, mollet 8 Hz et plus. Valeurs estimées, réglables par la fermeté.
fn frequency(part: BodyPart) -> f32 {
    match part {
        BodyPart::Pelvis => 5.0,
        BodyPart::Torso => 6.0,
        BodyPart::Thigh => 6.0,
        BodyPart::UpperArm => 7.5,
        BodyPart::Shank => 8.5,
        BodyPart::Forearm => 10.0,
        BodyPart::Head | BodyPart::Hand | BodyPart::Foot => 14.0,
    }
}

/// Peau au repos d'une nappe à un niveau.
#[derive(Debug, Clone, Default)]
struct Sheet {
    at: Vec<Vec3A>,
    normal: Vec<Vec3A>,
    radius: Vec<f32>,
    area: Vec<f32>,
}

#[derive(Debug, Clone)]
struct Patch {
    skin: usize,
    joint: usize,
    part: BodyPart,
    /// 1 du côté +X du corps, −1 de l'autre, 0 au milieu.
    side: f32,
    /// Nappe du membre porteur.
    parent: Option<usize>,
    /// Repère du relevé → personnage, au repos.
    rest: Affine3A,
    level: usize,
    sheet: Sheet,
    /// Ce que les muscles tendus ajoutent à la peau, cellule par cellule (m).
    swell: Vec<Vec3A>,
    /// Plus grand gonflement (m).
    swollen: f32,
    /// Écart à la peau au repos, dans le repère du relevé (m).
    shift: Vec<Vec3A>,
    speed: Vec<Vec3A>,
    /// Surfaces du décor (normale vers le corps, distance), une par point de [`PROBES`], dans le
    /// repère fixe. Normale nulle : rien.
    planes: [Vec4; 3],
    /// Les mêmes, dans le repère du personnage.
    walls: [Vec4; 3],
    /// 1 pour une surface qui compte tout le long du membre (creux d'un angle), 0 sinon.
    wide: [f32; 3],
    /// Appuis à la dernière image calculée, dans le repère du relevé.
    pressed: [(Vec3A, f32); 3],
    /// Pour chaque point de [`PROBES`] sans rien autour : où il était, et le rayon libre. Tant
    /// qu'il y reste, inutile de chercher.
    clear: [(Vec3, f32); 3],
    /// Appels de [`FleshBody::look_around`] avant de ne plus croire `clear`.
    trust: u8,
    place: Option<Affine3A>,
    drift: Option<Affine3A>,
    awake: bool,
    /// Trop petite à l'écran : peau au repos, rien n'est cherché ni calculé.
    off: bool,
    calm: f32,
    /// Temps depuis lequel ni l'os ni l'appui ne bougent (s).
    quiet: f32,
    /// Forme au début du temps calme.
    mark: Vec<Vec3A>,
    /// Part d'appui de chaque cellule, lissée dans le temps.
    touch: Vec<f32>,
    /// Plus grand écart (m).
    reach: f32,
    /// Chair au dernier calcul.
    feel: Feel,
    /// Secondes pendant lesquelles le calcul exact garde la main : la situation est étrangère au
    /// réseau.
    foreign: f32,
}

/// Ce qui règle la chair d'un membre, à la dernière image calculée.
#[derive(Debug, Clone, Copy, Default)]
struct Feel {
    /// Épaisseur qui s'écrase (m).
    depth: f32,
}

/// Chair d'un personnage affiché.
#[derive(Debug, Clone)]
pub struct FleshBody {
    build: Build,
    patches: Vec<Patch>,
    /// Pour chaque os de la palette : nappe, et repère de liaison → relevé.
    joints: Vec<Option<(usize, Affine3A)>>,
    /// Tension des muscles (0 à 1), côté +X puis côté −X ([`MUSCLES`]).
    tension: [[f32; MUSCLES.len()]; 2],
    /// Tension dont le gonflement est dessiné.
    drawn: [[f32; MUSCLES.len()]; 2],
    /// Centre de gravité et sa vitesse à l'image d'avant (m, m/s) ; accélération lissée.
    balance: Option<[Vec3; 3]>,
    /// Temps depuis lequel les muscles ont la tension demandée (s).
    held: f32,
    /// Réseau qui complète les nappes légères (phase 213) ; `None` : calcul exact.
    learned: Option<Arc<Learned>>,
}

impl FleshBody {
    /// Chair du modèle, ou `None` s'il n'a pas de corps humain reconnu.
    #[must_use]
    pub fn new(skeleton: &Skeleton, build: Build) -> Option<Self> {
        let body = skeleton.body.as_deref()?;
        let skin = skeleton.skins.first()?;
        let mut patches = Vec::new();
        for (k, bone) in body.bones.iter().enumerate() {
            let Some(joint) = skin.joints.iter().position(|j| *j == bone.node) else {
                continue;
            };
            let mut patch = Patch {
                skin: k,
                joint,
                part: bone.part,
                side: 0.0,
                parent: None,
                rest: Affine3A::IDENTITY,
                level: 0,
                sheet: Sheet::default(),
                swell: Vec::new(),
                swollen: 0.0,
                shift: Vec::new(),
                speed: Vec::new(),
                planes: [Vec4::ZERO; 3],
                walls: [Vec4::ZERO; 3],
                wide: [0.0; 3],
                pressed: [(Vec3A::ZERO, 0.0); 3],
                clear: [(Vec3::ZERO, 0.0); 3],
                trust: (k % usize::from(TRUST)) as u8,
                place: None,
                drift: None,
                awake: false,
                off: false,
                calm: 0.0,
                quiet: 0.0,
                mark: Vec::new(),
                touch: Vec::new(),
                reach: 0.0,
                feel: Feel::default(),
                foreign: 0.0,
            };
            if let Some(bind) = skin.inverse_bind.get(joint) {
                let rest = (bone.to_chart * Affine3A::from_mat4(*bind)).inverse();
                let at = rest.transform_point3(Vec3::Z * (bone.length * 0.5));
                if bone.part.is_paired() {
                    patch.side = at.x.signum();
                }
                patch.rest = rest;
            }
            patch.refine(bone, 0);
            patches.push(patch);
        }
        for i in 0..patches.len() {
            let mut at = skeleton.nodes[body.bones[patches[i].skin].node].parent;
            while let Some(node) = at {
                patches[i].parent = (patches.iter()).position(|p| body.bones[p.skin].node == node);
                if patches[i].parent.is_some() {
                    break;
                }
                at = skeleton.nodes[node].parent;
            }
        }
        // Un os sans relevé (vertèbre, doigt) suit la nappe du membre qui le porte.
        let joints = (skeleton.skins.iter())
            .flat_map(|s| s.joints.iter())
            .map(|&node| {
                let mut at = Some(node);
                while let Some(n) = at {
                    if let Some(i) = patches.iter().position(|p| body.bones[p.skin].node == n) {
                        let bind = skin.inverse_bind.get(patches[i].joint)?;
                        let chart =
                            body.bones[patches[i].skin].to_chart * Affine3A::from_mat4(*bind);
                        return Some((i, chart));
                    }
                    at = skeleton.nodes[n].parent;
                }
                None
            })
            .collect();
        (!patches.is_empty()).then_some(Self {
            build,
            patches,
            joints,
            tension: [[0.0; MUSCLES.len()]; 2],
            drawn: [[0.0; MUSCLES.len()]; 2],
            balance: None,
            held: 0.0,
            learned: None,
        })
    }

    /// Tension des muscles (0 à 1), côté +X du corps puis côté −X, dans l'ordre de [`MUSCLES`].
    #[must_use]
    pub fn tension(&self) -> &[[f32; MUSCLES.len()]; 2] {
        &self.tension
    }

    /// Nappe du membre `part`. `side` : 1 du côté +X, −1 de l'autre, sans effet au milieu.
    #[must_use]
    pub fn find(&self, part: BodyPart, side: f32) -> Option<usize> {
        (self.patches.iter()).position(|p| p.part == part && p.side * side >= 0.0)
    }

    /// Relevé de la nappe `i`.
    pub(crate) fn bone<'a>(&self, body: &'a BodySkin, i: usize) -> &'a BoneSkin {
        &body.bones[self.patches[i].skin]
    }

    /// Direction, dans le plan du relevé de la nappe `i`, de l'angle `turn` (degrés : 0 devant,
    /// 90 du côté extérieur).
    pub(crate) fn aim(&self, i: usize, side: f32, turn: f32) -> Vec3A {
        self.patches[i].aim(side, turn)
    }

    /// Angles (degrés) du membre `i` par rapport à son porteur, voir [`crate::joints`].
    #[must_use]
    pub fn joint_angles(&self, i: usize, pose: &[Mat4]) -> Vec3 {
        let turned = |i: usize| {
            let now = self.place(i, pose)?;
            let turn = unit(&now.matrix3) * unit(&self.patches[i].rest.matrix3).transpose();
            Some(Quat::from_mat3a(&turn))
        };
        let parent = self.patches[i].parent.and_then(turned);
        match (parent, turned(i)) {
            (Some(parent), Some(child)) => crate::joints::joint_angles(parent, child),
            _ => Vec3::ZERO,
        }
    }

    /// Tend les muscles. `torques` : couples donnés par le ragdoll ; `Err(raidissement)` : ceux
    /// qu'il faut pour tenir la pose et suivre son mouvement, tous les muscles raidis d'autant. `mass` :
    /// masse du corps (kg).
    pub fn pull(
        &mut self,
        torques: Result<&[JointTorque], f32>,
        body: &BodySkin,
        root: &Mat4,
        pose: &[Mat4],
        mass: f32,
        dt: f32,
    ) {
        if dt <= 0.0 || !dt.is_finite() {
            return;
        }
        let scale = mass / crate::anatomy::BODY_MASS;
        let wanted = match torques {
            Ok(torques) => muscles::tensions(torques, scale),
            Err(brace) => {
                let limbs = self.limbs(body, root, pose);
                let push = self.reaction(&limbs, mass, dt);
                let mut joints = muscles::holding(&limbs, mass, push);
                joints.iter_mut().for_each(|j| j.brace = brace);
                muscles::tensions(&joints, scale)
            }
        };
        let mut moved = 0.0f32;
        let mut left = 0.0f32;
        let now = self.tension.iter_mut().flatten();
        for ((now, wanted), drawn) in now
            .zip(wanted.iter().flatten())
            .zip(self.drawn.iter().flatten())
        {
            muscles::follow(now, *wanted, dt);
            moved = moved.max((*now - drawn).abs());
            left = left.max((*now - wanted).abs());
        }
        self.held = if left < 0.005 { self.held + dt } else { 0.0 };
        // Un écart de tension plus petit déplacerait la peau de moins d'un dixième de millimètre.
        if moved > 0.01 {
            self.drawn = self.tension;
            for patch in &mut self.patches {
                patch.swell(&self.drawn);
            }
        }
    }

    /// Membres dans un repère fixe.
    fn limbs(&self, body: &BodySkin, root: &Mat4, pose: &[Mat4]) -> Vec<Limb> {
        let root = Affine3A::from_mat4(*root);
        let places: Vec<Affine3A> = (0..self.patches.len())
            .map(|i| root * self.place(i, pose).unwrap_or(self.patches[i].rest))
            .collect();
        let limb = |(i, p): (usize, &Patch)| {
            let length = body.bones[p.skin].length;
            let ends = [0.0, length].map(|z| places[i].transform_point3(Vec3::Z * z));
            // Tronc et tête sont portés par le bas.
            let joint = match p.part {
                BodyPart::Torso | BodyPart::Head => ends[1],
                BodyPart::Foot => ends[0].lerp(ends[1], 0.25),
                _ => ends[0],
            };
            let turned = p.parent.map_or(Mat3A::IDENTITY, |k| {
                unit(&places[k].matrix3) * unit(&self.patches[k].rest.matrix3).transpose()
            });
            Limb {
                part: p.part,
                side: p.side,
                parent: p.parent,
                joint,
                ends,
                frame: turned,
            }
        };
        self.patches.iter().enumerate().map(limb).collect()
    }

    /// Force que le sol doit donner au corps (N) : son poids, plus ce qui accélère son centre de
    /// gravité.
    fn reaction(&mut self, limbs: &[Limb], mass: f32, dt: f32) -> Vec3 {
        let center = |l: &Limb| l.ends[0].lerp(l.ends[1], l.part.segment().center);
        let whole: f32 = limbs.iter().map(|l| l.part.segment().mass).sum();
        let sum: Vec3 = (limbs.iter())
            .map(|l| center(l) * l.part.segment().mass)
            .sum();
        let now = sum / whole.max(1e-6);
        let [at, speed, gained] = self.balance.unwrap_or([now, Vec3::ZERO, Vec3::ZERO]);
        let moving = (now - at) / dt;
        if moving.length() > JUMP {
            self.balance = None;
            return Vec3::Y * (9.81 * mass);
        }
        let k = 1.0 - (-dt / 0.06).exp();
        let smooth = speed + (moving - speed) * k;
        let gain = gained + ((smooth - speed) / dt - gained) * k;
        self.balance = Some([now, smooth, gain]);
        let push = Vec3::from(-GRAVITY) + gain.clamp_length_max(20.0);
        push * mass
    }

    /// Change la corpulence ou la fermeté.
    pub fn set_build(&mut self, build: Build) {
        if self.build != build {
            self.build = build;
            for p in &mut self.patches {
                p.awake = true;
                p.calm = 0.0;
                p.quiet = 0.0;
            }
        }
    }

    /// Nombre de nappes (une par membre).
    #[must_use]
    pub fn len(&self) -> usize {
        self.patches.len()
    }

    /// `true` sans aucune nappe.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.patches.is_empty()
    }

    /// Membre de la nappe `i`.
    #[must_use]
    pub fn part(&self, i: usize) -> BodyPart {
        self.patches[i].part
    }

    /// Côté du membre de la nappe `i` : 1 vers +X, −1 vers −X, 0 au milieu.
    #[must_use]
    pub fn side(&self, i: usize) -> f32 {
        self.patches[i].side
    }

    /// `true` si la nappe `i` se calcule.
    #[must_use]
    pub fn awake(&self, i: usize) -> bool {
        self.patches[i].awake
    }

    /// Plus grand écart de la nappe `i` à la peau au repos (m).
    #[must_use]
    pub fn reach(&self, i: usize) -> f32 {
        self.patches[i].reach
    }

    /// `true` quand plus rien ne bouge : nappes endormies, muscles à la tension demandée. Tant que
    /// ni les os ni le décor ne changent, avancer cette chair ne changerait rien.
    #[must_use]
    pub fn settled(&self) -> bool {
        self.held > 0.5 && self.patches.iter().all(|p| !p.awake)
    }

    /// Fait revérifier tout le décor au prochain [`Self::look_around`], même aux membres endormis.
    pub fn doubt(&mut self) {
        self.patches.iter_mut().for_each(|p| p.trust = 0);
    }

    /// Finesse de la nappe `i`, comme [`Self::set_detail`] la reçoit.
    #[must_use]
    pub fn detail(&self, i: usize) -> usize {
        let patch = &self.patches[i];
        if patch.off { 0 } else { patch.level + 1 }
    }

    /// Cellules calculées à la prochaine image.
    #[must_use]
    pub fn cells(&self) -> usize {
        let awake = self.patches.iter().filter(|p| p.awake);
        awake.map(|p| p.shift.len()).sum()
    }

    /// Finesse de la nappe `i`, indice dans [`LEVELS`].
    pub fn set_level(&mut self, body: &BodySkin, i: usize, level: usize) {
        let patch = &mut self.patches[i];
        let level = level.min(LEVELS.len() - 1);
        if patch.level != level {
            patch.refine(&body.bones[patch.skin], level);
            patch.swell(&self.drawn);
        }
    }

    /// Finesse de la nappe `i` choisie par le détail variable : 0 = peau au repos, sans calcul,
    /// `n` = [`LEVELS`]`[n - 1]`. Avec un réseau, passer d'abord par [`Self::wanted`].
    pub fn set_detail(&mut self, body: &BodySkin, i: usize, detail: usize) {
        let patch = &mut self.patches[i];
        if detail == 0 {
            patch.off = true;
            patch.awake = false;
            patch.reach = 0.0;
            patch.shift.fill(Vec3A::ZERO);
            patch.speed.fill(Vec3A::ZERO);
            patch.drift = None;
            patch.swollen = 0.0;
        } else {
            if std::mem::take(&mut patch.off) {
                patch.swell(&self.drawn);
            }
            self.set_level(body, i, detail - 1);
        }
    }

    /// Centre de la nappe `i` dans le repère du personnage, et rayon de la boule qui la contient.
    #[must_use]
    pub fn ball(&self, body: &BodySkin, i: usize, pose: &[Mat4]) -> Option<(Vec3, f32)> {
        let place = self.place(i, pose)?;
        let bone = &body.bones[self.patches[i].skin];
        let center = place.transform_point3(Vec3::Z * (bone.length * 0.5));
        let scale = place.matrix3.x_axis.length();
        Some((
            center,
            (bone.length * 0.5 + self.patches[i].mean_radius()) * scale,
        ))
    }

    /// Cherche le décor autour de chaque membre. `root` et `pose` : comme [`Self::step`], mesurés
    /// depuis l'origine de `filter`.
    pub fn look_around(
        &mut self,
        body: &BodySkin,
        world: &rapier3d::prelude::PhysicsWorld,
        filter: &QueryFilter3d,
        root: &Mat4,
        pose: &[Mat4],
    ) {
        let root = Affine3A::from_mat4(*root);
        let scale = root.matrix3.x_axis.length();
        for i in 0..self.patches.len() {
            let Some(place) = self.place(i, pose).filter(|_| !self.patches[i].off) else {
                continue;
            };
            let place = root * place;
            let patch = &mut self.patches[i];
            let length = body.bones[patch.skin].length;
            let widest = patch.sheet.radius.iter().copied().fold(0.0, f32::max);
            // Ce que le membre peut parcourir d'ici le prochain appel, en plus.
            let speed = patch.drift.map_or(0.0, |d| d.translation.length());
            let close = (widest + 0.05) * scale;
            let far = close + (speed * 0.05).min(0.4);
            let axis = PROBES.map(|along| place.transform_point3(Vec3::Z * (along * length)));
            // Un objet peut s'être approché : tout est revérifié de temps en temps, chaque membre à
            // son tour.
            if patch.trust == 0 {
                patch.trust = TRUST;
                patch.clear = [(Vec3::ZERO, 0.0); 3];
            }
            patch.trust -= 1;
            // Un membre endormi qui n'a pas bougé garde ce qu'il a vu.
            let unmoved = |((at, _), now): (&(Vec3, f32), &Vec3)| at.distance(*now) < UNMOVED;
            if !patch.awake && patch.clear.iter().zip(&axis).all(unmoved) {
                continue;
            }
            let clear = &mut patch.clear;
            let mut found = [0, 1, 2].map(|k| {
                let at = axis[k];
                if at.distance(clear[k].0) + far < clear[k].1 {
                    return None;
                }
                let hit = surface_in(world, at, far + SEARCH, filter);
                let gap = hit.map_or(
                    far + SEARCH,
                    |(near, inside)| {
                        if inside { 0.0 } else { at.distance(near) }
                    },
                );
                clear[k] = (at, gap);
                hit.filter(|_| gap <= far).and_then(|(near, inside)| {
                    let away = if inside { near - at } else { at - near };
                    let normal = away.try_normalize()?;
                    Some((normal.extend(normal.dot(near)), near))
                })
            });
            patch.planes = found.map(|f| f.map_or(Vec4::ZERO, |(plane, _)| plane));
            // Au creux d'un angle (pied d'une pente, d'un mur), deux points voisins voient souvent la
            // même surface : le plus bas des deux regarde alors le sol.
            let [first, middle, last] = patch.planes;
            let same = |a: Vec4| (a - middle).truncate().length() < 0.05;
            let twin = [(first, 0), (last, 2)]
                .into_iter()
                .filter(|(p, _)| same(*p));
            let low = twin
                .map(|(_, k)| if axis[k].y < axis[1].y { k } else { 1 })
                .min_by(|a, b| axis[*a].y.total_cmp(&axis[*b].y));
            if let Some(low) = low.filter(|_| middle != Vec4::ZERO && middle.y < 0.98) {
                let down = RayQuery3d {
                    origin: axis[low],
                    dir: Vec3::NEG_Y,
                    max_distance: far,
                };
                if let Some(hit) = ray_in(world, &down, filter)
                    && !same(hit.normal.extend(0.0))
                {
                    let at = axis[low] + Vec3::NEG_Y * hit.distance;
                    patch.planes[1] = hit.normal.extend(hit.normal.dot(at));
                    found[1] = Some((patch.planes[1], at));
                }
            }
            // Couché au pied d'un mur ou d'une marche : partout le sol est le plus près, et le membre
            // regarde aussi de chaque côté de lui.
            if patch.planes.iter().all(|p| *p != Vec4::ZERO && same(*p)) {
                let across = (axis[2] - axis[0]).cross(middle.truncate());
                let side = [across, -across]
                    .into_iter()
                    .filter_map(|dir| {
                        let sight = RayQuery3d {
                            origin: axis[1],
                            dir: dir.try_normalize()?,
                            max_distance: far,
                        };
                        ray_in(world, &sight, filter).map(|hit| (hit, sight))
                    })
                    .filter(|(hit, _)| !same(hit.normal.extend(0.0)))
                    .min_by(|a, b| a.0.distance.total_cmp(&b.0.distance));
                if let Some((hit, sight)) = side {
                    let at = sight.origin + sight.dir * hit.distance;
                    patch.planes[1] = hit.normal.extend(hit.normal.dot(at));
                    found[1] = Some((patch.planes[1], at));
                }
            }
            // Dans un creux, chaque surface passe devant les autres : elle arrête la chair tout
            // le long du membre. Sur une arête (nez de marche), elle ne compte que près d'elle.
            patch.wide = found.map(|f| {
                let hollow = f.is_some_and(|(plane, _)| {
                    let above = |p: Vec3| plane.truncate().dot(p) - plane.w;
                    (found.iter().zip(&axis)).all(|(o, at)| match o {
                        Some((_, q)) => above(*q) > -0.002,
                        // Rien près de ce bout du membre : la surface ne doit pas le toucher.
                        None => above(*at) > widest * scale,
                    })
                });
                f32::from(u8::from(hollow))
            });
        }
    }

    /// Repère du relevé de la nappe `i` → personnage.
    pub(crate) fn place(&self, i: usize, pose: &[Mat4]) -> Option<Affine3A> {
        let joint = self.patches[i].joint;
        let (_, chart) = self.joints.get(joint).copied().flatten()?;
        Some(Affine3A::from_mat4(*pose.get(joint)?) * chart.inverse())
    }

    /// Avance de `dt` secondes. `root` : place du personnage dans un repère qui ne bouge pas ;
    /// `pose` : palette d'os.
    pub fn step(&mut self, body: &BodySkin, root: &Mat4, pose: &[Mat4], dt: f32) {
        if dt <= 0.0 || !dt.is_finite() {
            return;
        }
        let root = Affine3A::from_mat4(*root);
        for i in 0..self.patches.len() {
            let Some(place) = self.place(i, pose).filter(|_| !self.patches[i].off) else {
                continue;
            };
            let build = self.build;
            let patch = &mut self.patches[i];
            patch.step(&body.bones[patch.skin], build, &root, &place, dt);
            self.watch_out(body, i, dt);
        }
    }

    /// Secoue la nappe `i` (coup reçu, `kick` en m/s dans le repère du personnage).
    pub fn kick(&mut self, i: usize, pose: &[Mat4], kick: Vec3) {
        if let Some(place) = self.place(i, pose) {
            let kick = place.matrix3.inverse() * Vec3A::from(kick);
            let patch = &mut self.patches[i];
            patch.awake = true;
            patch.calm = 0.0;
            patch.quiet = 0.0;
            for v in &mut patch.speed {
                *v += kick;
            }
        }
    }

    /// Volume de la nappe `i`, en part de son volume au repos.
    #[must_use]
    pub fn volume(&self, i: usize) -> f32 {
        let p = &self.patches[i];
        let rest: f32 = (p.sheet.area.iter().zip(&p.sheet.radius))
            .map(|(a, r)| a * r * 0.5)
            .sum();
        1.0 + p.swollen() / rest.max(1e-9)
    }

    /// Déplacement d'un sommet de la peau, dans le repère du personnage. `position` : place dans
    /// le maillage au repos. Même calcul que `flesh_shift` de `flesh.wgsl`.
    #[must_use]
    pub fn displace(
        &self,
        position: Vec3,
        ids: [u32; 4],
        weights: [f32; 4],
        pose: &[Mat4],
    ) -> Vec3 {
        let mut at = Vec3A::ZERO;
        let mut out = Vec3A::ZERO;
        let mut along = [(0, 0.0, 0.0); 4];
        for (slot, (id, w)) in along.iter_mut().zip(ids.into_iter().zip(weights)) {
            let id = id as usize;
            let Some(m) = pose.get(id).filter(|_| w > 0.0) else {
                continue;
            };
            at += Vec3A::from(m.transform_point3(position)) * w;
            if let Some(Some((k, chart))) = self.joints.get(id) {
                let patch = &self.patches[*k];
                let p = chart.transform_point3a(position.into());
                let shift = patch.sample(p);
                out += Mat3A::from_mat4(*m) * (chart.matrix3.inverse() * shift) * w;
                *slot = (*k, p.z / patch.length(), w);
            }
        }
        // Le décor arrête la peau, même là où une cellule est trop large pour le suivre.
        // Un os qui porte la moitié d'un sommet suffit à le sortir : son voisin ne voit pas
        // toujours la même surface.
        for (patch, z, w) in along {
            let skin = at + out;
            let mut most = Vec3A::ZERO;
            if !self.patches[patch].shows() {
                continue;
            }
            // Au creux d'un angle, sortir d'une surface ne doit pas laisser dans l'autre.
            for (k, wall) in self.patches[patch].walls.iter().enumerate() {
                let n = Vec3A::from(wall.truncate());
                let into = ((wall.w - n.dot(skin + most))
                    * fade(k, z.clamp(0.0, 1.0)).max(self.patches[patch].wide[k]))
                .clamp(0.0, RESCUE);
                most += n * into;
            }
            out += most * (w * 2.0).min(1.0);
        }
        out.into()
    }

    /// `true` si une nappe s'écarte de la peau au repos : il y a quelque chose à dessiner.
    #[must_use]
    pub fn shows(&self) -> bool {
        self.patches.iter().any(Patch::shows)
    }

    /// Ajoute à `out` la chair au format du shader (`flesh.wgsl`) : deux matrices par os de la
    /// palette (relevé, puis surfaces du décor), et les cellules, quatre par matrice.
    /// Suivent, pour chaque nappe que le réseau complète, deux matrices lues par
    /// `flesh_learned.wgsl`. Renvoie leur nombre de nappes.
    pub fn pack(&self, out: &mut Vec<Mat4>) -> usize {
        let base = out.len();
        let aided = self.aided();
        let mut end = 2 * self.joints.len();
        let starts: Vec<usize> = (self.patches.iter())
            .map(|p| {
                let at = end;
                if p.shows() {
                    end += p.shift.len().div_ceil(4);
                }
                at
            })
            .collect();
        out.resize(base + end, Mat4::ZERO);
        let (heads, cells) = out[base..].split_at_mut(2 * self.joints.len());
        for (head, joint) in heads.as_chunks_mut::<2>().0.iter_mut().zip(&self.joints) {
            let Some((k, chart)) = joint else { continue };
            let p = &self.patches[*k];
            if !p.shows() {
                continue;
            }
            let [columns, lines] = LEVELS[p.level];
            head[0] = Mat4::from(*chart).transpose();
            head[0].w_axis = Vec4::new(
                starts[*k] as f32,
                columns as f32,
                lines as f32,
                1.0 / p.length().max(1e-4),
            );
            head[1] = Mat4::from_cols(
                p.walls[0],
                p.walls[1],
                p.walls[2],
                Vec3::from(p.wide).extend(aided[*k]),
            );
        }
        let mut free = cells.iter_mut();
        for p in self.patches.iter().filter(|p| p.shows()) {
            // `zip` prendrait une matrice de trop à la fin de chaque nappe.
            let sets = p.shift.chunks(4).zip(p.swell.chunks(4));
            for ((four, swell), normal) in sets.zip(p.sheet.normal.chunks(4)) {
                let Some(slot) = free.next() else { break };
                for (k, ((d, s), n)) in four.iter().zip(swell).zip(normal).enumerate() {
                    *slot.col_mut(k) = Vec3::from(*d + *s).extend(s.dot(*n));
                }
            }
        }
        for (i, p) in self.patches.iter().enumerate() {
            if aided[i] > 0.0 {
                out.extend(p.help(starts[i], i));
            }
        }
        aided.iter().filter(|a| **a > 0.0).count()
    }
}

impl Sheet {
    /// Peau de `bone` au repos, à la finesse `level`.
    fn of(bone: &BoneSkin, level: usize) -> Self {
        let [columns, lines] = LEVELS[level];
        let count = columns * lines;
        let mut sheet = Self {
            at: Vec::with_capacity(count),
            ..Self::default()
        };
        for line in 0..lines {
            let along = (line as f32 + 0.5) / lines as f32;
            for column in 0..columns {
                let turn = column as f32 / columns as f32;
                let (s, c) = (turn * TAU).sin_cos();
                let r = bone.radius_at(turn, along);
                sheet.radius.push(r);
                sheet.at.push(Vec3A::new(c * r, s * r, along * bone.length));
            }
        }
        for line in 0..lines {
            for column in 0..columns {
                let p = |l: usize, c: usize| sheet.at[l * columns + c % columns];
                let (up, down) = (line.saturating_sub(1), (line + 1).min(lines - 1));
                let around = p(line, column + 1) - p(line, column + columns - 1);
                let along = p(down, column) - p(up, column);
                let n = around.cross(along);
                let spans = 0.5 * if down - up == 2 { 0.5 } else { 1.0 };
                sheet.area.push(n.length() * spans);
                sheet.normal.push(n.normalize_or(Vec3A::X));
            }
        }
        sheet
    }
}

impl Patch {
    fn length(&self) -> f32 {
        // La dernière rangée est à une demi-cellule du bout.
        let [_, lines] = LEVELS[self.level];
        let last = self.sheet.at.last().map_or(0.0, |p| p.z);
        last * lines as f32 / (lines as f32 - 0.5)
    }

    fn refine(&mut self, bone: &BoneSkin, level: usize) {
        let count = LEVELS[level].iter().product();
        let old = std::mem::take(&mut self.sheet);
        let sheet = Sheet::of(bone, level);
        if old.at.is_empty() {
            self.shift = vec![Vec3A::ZERO; count];
            self.speed = vec![Vec3A::ZERO; count];
        } else {
            let grid = LEVELS[self.level];
            let length = bone.length;
            let shift = sheet
                .at
                .iter()
                .map(|p| sample(&self.shift, grid, length, *p));
            let shift: Vec<Vec3A> = shift.collect();
            let speed = sheet
                .at
                .iter()
                .map(|p| sample(&self.speed, grid, length, *p));
            self.speed = speed.collect();
            self.shift = shift;
        }
        self.sheet = sheet;
        self.level = level;
        self.swell.clear();
        self.swell.resize(count, Vec3A::ZERO);
        self.swollen = 0.0;
    }

    fn sample(&self, p: Vec3A) -> Vec3A {
        let (grid, length) = (LEVELS[self.level], self.length());
        sample(&self.shift, grid, length, p) + sample(&self.swell, grid, length, p)
    }

    /// `true` si la peau s'écarte de celle que donnent les os.
    fn shows(&self) -> bool {
        self.reach > 0.0 || self.swollen > 1e-4
    }

    /// Voir [`FleshBody::aim`].
    fn aim(&self, side: f32, turn: f32) -> Vec3A {
        let to_chart = self.rest.matrix3.inverse();
        // Le pied et la main sont couchés : leur dessus tient lieu de devant.
        let ahead = to_chart * Vec3A::NEG_Z;
        let front = if ahead.with_z(0.0).length() > 0.5 * ahead.length() {
            ahead
        } else {
            to_chart * Vec3A::Y
        };
        let out = to_chart * Vec3A::new(side, 0.0, 0.0);
        let (sin, cos) = turn.to_radians().sin_cos();
        (front * cos + out * sin).with_z(0.0).normalize_or_zero()
    }

    /// Gonfle la peau au-dessus des muscles tendus : le milieu monte, les bouts s'affinent.
    fn swell(&mut self, tension: &[[f32; MUSCLES.len()]; 2]) {
        self.swollen = 0.0;
        self.swell.clear();
        self.swell.resize(self.shift.len(), Vec3A::ZERO);
        if self.off {
            return;
        }
        let length = self.length();
        for (side, tension) in [1.0, -1.0].into_iter().zip(tension) {
            if self.side * side < 0.0 {
                continue;
            }
            for (muscle, t) in MUSCLES.iter().zip(tension) {
                let Some((part, middle, half, turn, wide, height)) = muscle.bulge else {
                    continue;
                };
                if part != self.part || *t < 0.005 {
                    continue;
                }
                let height = height * 1e-3 * muscles::swelling(*t);
                let aim = self.aim(side, turn);
                for (k, p) in self.sheet.at.iter().enumerate() {
                    let along = (p.z / length - middle) / half;
                    let toward = p.with_z(0.0).normalize_or_zero().dot(aim);
                    let around = toward.clamp(-1.0, 1.0).acos().to_degrees() / wide;
                    if along.abs() >= 1.3 || around >= 1.3 {
                        continue;
                    }
                    let window = |x: f32| (1.0 - (x / 1.3).powi(2)).powi(2);
                    // Le volume reste celui du muscle : ce qui monte au milieu manque au bout.
                    let shape = window(along) * (1.0 - 2.2 * along * along);
                    let rise = height * window(around) * shape;
                    self.swell[k] += self.sheet.normal[k] * rise;
                    self.swollen = self.swollen.max(rise.abs());
                }
            }
        }
    }

    /// Volume gagné par rapport au repos (m³).
    fn swollen(&self) -> f32 {
        let s = &self.sheet;
        (0..self.shift.len())
            .map(|i| {
                let h = self.shift[i].dot(s.normal[i]);
                s.area[i] * h * (1.0 + 0.5 * curl(h, s.radius[i]))
            })
            .sum()
    }

    fn step(&mut self, bone: &BoneSkin, build: Build, root: &Affine3A, place: &Affine3A, dt: f32) {
        let world = *root * *place;
        let Some(before) = self.place.replace(world) else {
            return;
        };
        // Vitesse de l'os, et ce qu'elle a changé depuis l'image d'avant.
        let mut drift = world;
        drift.matrix3 = sub(&world.matrix3, &before.matrix3, 1.0 / dt);
        drift.translation = (world.translation - before.translation) / dt;
        if drift.translation.length() > JUMP {
            self.drift = None;
            return;
        }
        let last = self.drift.replace(drift).unwrap_or(drift);
        let back = world.matrix3.inverse();
        let turn = back * sub(&drift.matrix3, &last.matrix3, 1.0);
        let push = back * (drift.translation - last.translation);
        let ends = [Vec3A::ZERO, Vec3A::new(0.0, 0.0, bone.length)];
        let shaken = ends.map(|p| (push + turn * p).length()).into_iter();
        let shaken = shaken.fold(0.0, f32::max);

        // Appuis dans le repère du relevé.
        let into = place.inverse();
        let scale = place.matrix3.x_axis.length().max(1e-6);
        let grid = LEVELS[self.level];
        let mut moved = false;
        let mut planes = [(Vec3A::ZERO, 0.0); 3];
        let home = root.inverse();
        for k in 0..3 {
            self.walls[k] = seen_by(&home, self.planes[k]);
            let wall = seen_by(&into, self.walls[k]);
            planes[k] = (wall.truncate().into(), wall.w);
            let (old, at) = self.pressed[k];
            let turned = (planes[k].0 - old).length() * bone.length;
            moved |= (wall.w - at).abs() + turned > MOVED;
        }
        let touching = |s: &Self| {
            (s.sheet.at.iter()).any(|p| {
                let near = |(k, (n, o)): (usize, &(Vec3A, f32))| {
                    fade(k, p.z / bone.length).max(s.wide[k]) > 0.0 && n.dot(*p) < *o
                };
                planes.iter().enumerate().any(near)
            })
        };
        if !self.awake {
            if shaken < WAKE && !(moved && (self.reach > 0.0 || touching(self))) {
                return;
            }
            self.awake = true;
            self.calm = 0.0;
            self.quiet = 0.0;
        }
        self.pressed = planes;
        let resting = shaken < WAKE && !moved;
        self.quiet = if resting { self.quiet + dt } else { 0.0 };
        let pace = ((FREEZE[1] - self.quiet) / (FREEZE[1] - FREEZE[0])).clamp(0.0, 1.0);

        let flesh = Softness::of(self.part).scaled(build.fat, build.firm);
        let depth = flesh.depth / scale;
        let tone = (build.firm.clamp(0.3, 4.0) / build.fat.clamp(0.3, 2.5)).sqrt();
        let w = TAU * frequency(self.part) * tone;
        // Le poids de la chair, par rapport au corps debout où la peau a été relevée.
        let steps = (dt / MAX_STEP - 0.01).ceil().max(1.0);
        let h = dt / steps;
        // Une chair appuyée frotte et se calme bien plus vite qu'une chair libre.
        let rubbing = self.touch.iter().sum::<f32>() / self.touch.len().max(1) as f32;
        let damping = DAMPING + (rubbing * 4.0).min(1.0) * PRESSED;
        let still = 1.0 / (1.0 + 2.0 * damping * w * h + w * w * h * h);
        let cell = (bone.length / grid[1] as f32).min(TAU * self.mean_radius() / grid[0] as f32);
        // Au-delà d'un huitième, une cellule dépasserait la moyenne de ses voisines et vibrerait.
        let spread = (SPREAD * h / (cell * cell)).min(0.12);
        for (v, p) in self.speed.iter_mut().zip(&self.sheet.at) {
            *v -= push + turn * *p;
        }
        self.feel = Feel { depth };
        let sag = (back * GRAVITY - bone.down * (GRAVITY.length() / scale)) * h;
        let mut start = Vec::with_capacity(self.shift.len());
        let mut held = Vec::with_capacity(self.shift.len());
        self.touch.resize(self.shift.len(), 0.0);
        for _ in 0..steps as usize {
            start.clone_from(&self.shift);
            for (d, v) in self.shift.iter_mut().zip(&self.speed) {
                *d += (*v + sag - *d * (w * w * h)) * (still * h);
            }
            blur(&mut self.shift, grid, spread);
            self.press(&planes, bone.length, depth, &mut start, &mut held);
            if pace < 1.0 {
                for (d, from) in self.shift.iter_mut().zip(&start) {
                    *d = from.lerp(*d, pace);
                }
            }
            // La vitesse est celle du chemin vraiment fait ; un appui ou l'os l'arrêtent.
            for i in 0..self.shift.len() {
                let free = if held[i] > 0.0 { 0.0 } else { 1.0 / h };
                self.speed[i] = (self.shift[i] - start[i]) * free;
            }
        }
        self.reach = 0.0;
        let mut strayed = 0.0f32;
        if self.mark.len() != self.shift.len() {
            self.mark.clone_from(&self.shift);
            self.calm = 0.0;
        }
        for (d, m) in self.shift.iter().zip(&self.mark) {
            self.reach = self.reach.max(d.length_squared());
            strayed = strayed.max(d.distance_squared(*m));
        }
        self.reach = self.reach.sqrt();
        if strayed.sqrt() < STILL[0] && resting {
            self.calm += dt;
            if self.calm > STILL[1] || pace == 0.0 {
                self.awake = false;
                self.speed.fill(Vec3A::ZERO);
                if self.reach < 2e-4 {
                    self.reach = 0.0;
                    self.shift.fill(Vec3A::ZERO);
                }
            }
        } else {
            self.calm = 0.0;
            self.mark.clone_from(&self.shift);
        }
    }

    fn mean_radius(&self) -> f32 {
        self.sheet.radius.iter().sum::<f32>() / self.sheet.radius.len().max(1) as f32
    }

    /// Pousse la chair hors du décor, puis rend autour le volume enfoncé.
    fn press(
        &mut self,
        planes: &[(Vec3A, f32); 3],
        length: f32,
        depth: f32,
        start: &mut [Vec3A],
        held: &mut Vec<f32>,
    ) {
        let grid = LEVELS[self.level];
        let count = self.shift.len();
        held.clear();
        held.resize(count, 0.0);
        // Une cellule au bord de l'appui le touche et le quitte sans cesse : sans ce lissage, le
        // volume rendu autour sauterait à chaque pas.
        let mut touch = std::mem::take(&mut self.touch);
        for _ in 0..PASSES {
            let seen = smooth(&self.shift, grid);
            for (k, (n, o)) in planes.iter().enumerate() {
                if *n == Vec3A::ZERO {
                    continue;
                }
                for i in 0..count {
                    let p = self.sheet.at[i];
                    // Un os entré dans le décor n'écrase que la moitié qui lui fait face : poussée
                    // de partout, la chair n'aurait plus où rendre son volume.
                    let o = o.min(n.z * p.z);
                    let into = (o - n.dot(p + seen[i])) * fade(k, p.z / length).max(self.wide[k]);
                    if into > 0.0 {
                        self.shift[i] += *n * into;
                        held[i] = 1.0;
                    }
                }
            }
            // L'os arrête la chair.
            for i in 0..count {
                let n = self.sheet.normal[i];
                let h = self.shift[i].dot(n);
                let deep = depth.min(self.sheet.radius[i] * 0.6);
                if h < -deep {
                    self.shift[i] -= n * (h + deep);
                    start[i] = self.shift[i];
                }
                let far = self.shift[i].length();
                if far > depth * 1.5 {
                    self.shift[i] *= depth * 1.5 / far;
                    start[i] = self.shift[i];
                }
            }
            self.refill(held, &touch, grid);
        }
        for (t, h) in touch.iter_mut().zip(held.iter()) {
            *t += (h - *t) * 0.25;
        }
        self.touch = touch;
    }

    /// Répartit sur la chair libre, surtout au bord des appuis, le volume perdu.
    fn refill(&mut self, held: &[f32], touch: &[f32], grid: [usize; 2]) {
        let mut missing = -self.swollen();
        if missing.abs() < 1e-9 {
            return;
        }
        let mut share: Vec<Vec3A> = touch.iter().map(|h| Vec3A::splat(*h)).collect();
        for _ in 0..grid[0] / 3 {
            blur(&mut share, grid, 0.24);
        }
        // Membre pris de tous côtés : la peau s'arrête au décor à l'affichage, le volume compte ici.
        let stuck = held.iter().all(|h| *h > 0.0);
        for i in 0..share.len() {
            let free = (1.0 - held[i]) * (1.0 - touch[i]);
            share[i].x = if stuck {
                1.0
            } else {
                free * (share[i].x + 0.05)
            };
        }
        // Un membre mince gagne plus de volume que prévu en s'épaississant : on corrige.
        for _ in 0..4 {
            let mut width = 0.0;
            for i in 0..share.len() {
                let h = self.shift[i].dot(self.sheet.normal[i]);
                width += share[i].x * self.sheet.area[i] * (1.0 + curl(h, self.sheet.radius[i]));
            }
            if width < 1e-9 {
                return;
            }
            let rise = missing / width;
            for i in 0..share.len() {
                self.shift[i] += self.sheet.normal[i] * (rise * share[i].x);
            }
            missing = -self.swollen();
            let whole: f32 = (self.sheet.area.iter().zip(&self.sheet.radius))
                .map(|(a, r)| a * r * 0.5)
                .sum();
            if missing.abs() < whole * 0.002 {
                return;
            }
        }
    }
}

/// Rotation seule, sans l'échelle.
fn unit(m: &Mat3A) -> Mat3A {
    Mat3A::from_cols(
        m.x_axis.normalize_or_zero(),
        m.y_axis.normalize_or_zero(),
        m.z_axis.normalize_or_zero(),
    )
}

fn sub(a: &Mat3A, b: &Mat3A, k: f32) -> Mat3A {
    Mat3A::from_cols(
        (a.x_axis - b.x_axis) * k,
        (a.y_axis - b.y_axis) * k,
        (a.z_axis - b.z_axis) * k,
    )
}

/// Ce que la rondeur du membre ajoute au volume d'un écart `h` ; bornée près de l'axe.
fn curl(h: f32, radius: f32) -> f32 {
    (h / radius.max(0.01)).clamp(-0.6, 0.6)
}

/// Part gardée par la surface trouvée au point `k` de [`PROBES`], à la part `along` du membre.
fn fade(k: usize, along: f32) -> f32 {
    ((REACH[0] - (along - PROBES[k]).abs()) / REACH[1]).clamp(0.0, 1.0)
}

/// Plan (normale, distance) vu d'un autre repère.
fn seen_by(to: &Affine3A, plane: Vec4) -> Vec4 {
    let n = plane.truncate();
    if n == Vec3::ZERO {
        return Vec4::ZERO;
    }
    let normal = (to.matrix3 * Vec3A::from(n)).normalize_or_zero();
    let point = to.transform_point3a(Vec3A::from(n) * plane.w);
    Vec3::from(normal).extend(normal.dot(point))
}

/// Rapproche chaque cellule de ses quatre voisines.
fn blur(field: &mut [Vec3A], [columns, lines]: [usize; 2], k: f32) {
    if k <= 0.0 {
        return;
    }
    let before = field.to_vec();
    for line in 0..lines {
        let (up, down) = (line.saturating_sub(1), (line + 1).min(lines - 1));
        for c in 0..columns {
            let i = line * columns + c;
            let left = line * columns + (c + columns - 1) % columns;
            let right = line * columns + (c + 1) % columns;
            let sum = before[left]
                + before[right]
                + before[up * columns + c]
                + before[down * columns + c];
            field[i] += (sum - before[i] * 4.0) * k;
        }
    }
}

/// Valeur de la surface lisse au centre de chaque cellule.
fn smooth(field: &[Vec3A], grid: [usize; 2]) -> Vec<Vec3A> {
    let [columns, lines] = grid;
    let mut across = Vec::with_capacity(field.len());
    for line in field.chunks(columns) {
        for c in 0..columns {
            across.push(
                line[c] * 0.75
                    + (line[(c + columns - 1) % columns] + line[(c + 1) % columns]) * 0.125,
            );
        }
    }
    let mut out = Vec::with_capacity(field.len());
    for line in 0..lines {
        let (up, down) = (line.saturating_sub(1), (line + 1).min(lines - 1));
        for c in 0..columns {
            out.push(
                across[line * columns + c] * 0.75
                    + (across[up * columns + c] + across[down * columns + c]) * 0.125,
            );
        }
    }
    out
}

/// Surface lisse au point `p` du relevé.
fn sample(field: &[Vec3A], [columns, lines]: [usize; 2], length: f32, p: Vec3A) -> Vec3A {
    let turn = p.y.atan2(p.x) / TAU;
    let u = turn.rem_euclid(1.0) * columns as f32;
    let v = (p.z / length * lines as f32 - 0.5).clamp(0.0, lines as f32 - 1.0);
    let (cu, wu) = spline(u);
    let (cv, wv) = spline(v);
    let mut out = Vec3A::ZERO;
    for (j, b) in wv.into_iter().enumerate() {
        let line = (cv + j as i32 - 1).clamp(0, lines as i32 - 1) as usize;
        for (i, a) in wu.into_iter().enumerate() {
            let column = (cu + i as i32 - 1).rem_euclid(columns as i32) as usize;
            out += field[line * columns + column] * (a * b);
        }
    }
    out
}

/// Cellule la plus proche et poids des trois cellules autour (B-spline quadratique).
fn spline(at: f32) -> (i32, [f32; 3]) {
    let near = at.round();
    let f = at - near;
    let (a, b) = (0.5 - f, 0.5 + f);
    (near as i32, [0.5 * a * a, 0.75 - f * f, 0.5 * b * b])
}
