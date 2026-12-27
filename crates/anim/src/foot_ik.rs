//! IK des pieds : pieds posés sur le sol réel (escaliers, pentes), bassin abaissé pour que
//! les jambes atteignent, pieds plantés (verrouillés en monde pendant l'appui : ils ne
//! glissent pas).
//!
//! L'état (verrous, décalages) vit dans le composant [`FootIk`] et avance à pas fixe
//! ([`update`]) ; le rendu applique l'IK avec cet état ([`apply`]), à n'importe quel instant
//! entre deux ticks.

use glam::{DVec3, Mat4, Vec3};
use se_ecs::component::Component;
use se_ecs::resource::Resource;
use se_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::ik::two_bone_ik;
use crate::pose::LocalPose;
use crate::retarget::standard_name;
use crate::skeleton::Skeleton;

/// Hauteur du sol sous un point.
pub trait GroundQuery {
    /// Hauteur (Y) du premier sol sous `(x, from_y, z)`, en cherchant vers le bas.
    fn ground_height(&self, x: f32, z: f32, from_y: f32) -> Option<f32>;
}

/// Sol plat à hauteur fixe.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlatGround(pub f32);

impl GroundQuery for FlatGround {
    fn ground_height(&self, _x: f32, _z: f32, from_y: f32) -> Option<f32> {
        (from_y >= self.0).then_some(self.0)
    }
}

/// Fournisseur de sol branché par l'application (ressource ECS) : rayon vers le bas depuis
/// un point, ex. `se_physics::ground_height_3d` (rapier3d). Sans ressource : sol à la
/// hauteur de l'entité.
#[derive(Resource, Clone, Copy)]
pub struct GroundProvider(pub fn(&World, Vec3) -> Option<f32>);

/// Sol du monde ECS via le [`GroundProvider`].
pub struct WorldGround<'a> {
    /// Monde.
    pub world: &'a World,
    /// Fournisseur.
    pub provider: Option<GroundProvider>,
}

impl GroundQuery for WorldGround<'_> {
    fn ground_height(&self, x: f32, z: f32, from_y: f32) -> Option<f32> {
        self.provider
            .and_then(|p| (p.0)(self.world, Vec3::new(x, from_y, z)))
    }
}

/// Un sol interrogé en positions mesurées depuis `origin`.
pub struct GroundFrom<'a> {
    /// Sol du monde.
    pub ground: &'a dyn GroundQuery,
    /// Point du monde d'où mesurer.
    pub origin: DVec3,
}

impl GroundQuery for GroundFrom<'_> {
    fn ground_height(&self, x: f32, z: f32, from_y: f32) -> Option<f32> {
        let at = |a: f64, b: f32| (a + f64::from(b)) as f32;
        self.ground
            .ground_height(at(self.origin.x, x), at(self.origin.z, z), from_y)
    }
}

/// Chaîne d'une jambe (noms d'os).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LegChain {
    /// Hanche (cuisse).
    pub hip: String,
    /// Genou (tibia).
    pub knee: String,
    /// Cheville (pied).
    pub ankle: String,
}

/// État d'un pied (calculé, ne pas écrire à la main).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct FootState {
    /// Pied en appui.
    #[serde(default)]
    pub planted: bool,
    /// Position monde verrouillée de la cheville pendant l'appui.
    #[serde(default)]
    pub lock: Option<[f32; 3]>,
    /// Décalage vertical (m) appliqué au pied en l'air (suit le sol sous le pied).
    #[serde(default)]
    pub offset: f32,
    /// Cheville animée au tick précédent (repère du modèle), pour sa vitesse.
    #[serde(default)]
    pub previous: Option<[f32; 3]>,
    /// Numéro du verrou (change à chaque nouvel appui).
    #[serde(default)]
    pub step: u32,
}

fn yes() -> bool {
    true
}
fn default_contact() -> f32 {
    0.025
}
fn default_slide() -> f32 {
    0.5
}

/// Composant « FootIk » : pieds sur le sol, bassin abaissé, pieds plantés.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FootIk {
    /// Actif.
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Jambes ; vide = détection automatique (`cuisse/tibia/pied.G|D`, noms Mixamo).
    #[serde(default)]
    pub legs: Vec<LegChain>,
    /// Hauteur au-dessus de la pose de repos sous laquelle un pied animé est en appui (m).
    #[serde(default = "default_contact")]
    pub contact_height: f32,
    /// Distance au-delà de laquelle un pied planté est relâché et replanté (m).
    #[serde(default = "default_slide")]
    pub max_slide: f32,
    /// État des pieds (calculé).
    #[serde(default)]
    pub feet: Vec<FootState>,
    /// Abaissement actuel du bassin (m, ≤ 0, calculé).
    #[serde(default)]
    pub pelvis_offset: f32,
}

impl Default for FootIk {
    fn default() -> Self {
        Self {
            enabled: true,
            legs: Vec::new(),
            contact_height: default_contact(),
            max_slide: default_slide(),
            feet: Vec::new(),
            pelvis_offset: 0.0,
        }
    }
}

/// Avant des modèles (−Z, convention du moteur).
const MODEL_FORWARD: Vec3 = Vec3::NEG_Z;
/// Marge d'extension des jambes (une jambe tendue à 100 % fait trembler le genou).
const REACH: f32 = 0.995;

/// Jambe résolue.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Leg {
    pub chain: [usize; 3],
    pub ankle_height: f32,
    pub length: f32,
}

fn find(skeleton: &Skeleton, standard: &str) -> Option<usize> {
    skeleton.node_index(standard).or_else(|| {
        skeleton
            .nodes
            .iter()
            .position(|n| standard_name(&n.name) == Some(standard))
    })
}

/// Jambes du squelette (configurées ou détectées).
pub(crate) fn legs(skeleton: &Skeleton, config: &[LegChain]) -> Vec<Leg> {
    let chains: Vec<[Option<usize>; 3]> = if config.is_empty() {
        ["G", "D"]
            .iter()
            .map(|side| {
                [
                    find(skeleton, &format!("cuisse.{side}")),
                    find(skeleton, &format!("tibia.{side}")),
                    find(skeleton, &format!("pied.{side}")),
                ]
            })
            .collect()
    } else {
        config
            .iter()
            .map(|l| {
                [
                    skeleton.node_index(&l.hip),
                    skeleton.node_index(&l.knee),
                    skeleton.node_index(&l.ankle),
                ]
            })
            .collect()
    };
    let rest = LocalPose::rest(skeleton).globals(skeleton, Mat4::IDENTITY);
    chains
        .into_iter()
        .filter_map(|c| {
            let chain = [c[0]?, c[1]?, c[2]?];
            let p = |i: usize| rest.get(i).map(|m| m.w_axis.truncate());
            let (h, k, a) = (p(chain[0])?, p(chain[1])?, p(chain[2])?);
            Some(Leg {
                chain,
                ankle_height: a.y,
                length: (k - h).length() + (a - k).length(),
            })
        })
        .collect()
}

/// Met à jour verrous, décalages et bassin d'après la pose animée `base` (un tick). `root` et
/// `ground` sont mesurés depuis `origin`.
#[allow(clippy::too_many_arguments)]
pub fn update(
    fik: &mut FootIk,
    skeleton: &Skeleton,
    base: &LocalPose,
    root: Mat4,
    ground: &dyn GroundQuery,
    dt: f32,
    origin: DVec3,
) {
    let near = |l: [f32; 3]| (Vec3::from(l).as_dvec3() - origin).as_vec3();
    let far = |l: Vec3| (origin + l.as_dvec3()).as_vec3().to_array();
    let legs = legs(skeleton, &fik.legs);
    fik.feet.resize(legs.len(), FootState::default());
    if !fik.enabled || legs.is_empty() {
        fik.pelvis_offset = 0.0;
        return;
    }
    let model = base.globals(skeleton, Mat4::IDENTITY);
    let root_y = root.w_axis.y;
    let dt = dt.max(1e-4);
    let mut targets = Vec::with_capacity(legs.len());
    for (leg, foot) in legs.iter().zip(fik.feet.iter_mut()) {
        let am = model
            .get(leg.chain[2])
            .map_or(Vec3::ZERO, |m| m.w_axis.truncate());
        let aw = root.transform_point3(am);
        let forward_speed = foot
            .previous
            .map_or(0.0, |p| (am - Vec3::from(p)).dot(MODEL_FORWARD) / dt);
        foot.previous = Some(am.to_array());
        let contact = am.y < leg.ankle_height + fik.contact_height && forward_speed < 0.2;
        let from = aw.y.max(root_y) + 0.6;
        let g = ground.ground_height(aw.x, aw.z, from).unwrap_or(root_y);
        if contact {
            let relock = foot.lock.is_none_or(|l| {
                ((near(l) - aw) * Vec3::new(1.0, 0.0, 1.0)).length() > fik.max_slide
            });
            if relock {
                foot.lock = Some(far(Vec3::new(aw.x, g + leg.ankle_height, aw.z)));
                foot.step = foot.step.wrapping_add(1);
            }
            foot.planted = true;
            if let Some(l) = foot.lock {
                foot.offset = l[1] - leg.ankle_height - root_y;
            }
        } else {
            foot.lock = None;
            foot.planted = false;
            let wanted = g - root_y;
            foot.offset += (wanted - foot.offset) * (dt * 12.0).min(1.0);
            // Jamais sous le sol (marche montante) : correction minimale.
            let floor = g + leg.ankle_height - aw.y;
            foot.offset = foot.offset.max(floor);
        }
        targets.push(match foot.lock {
            Some(l) => near(l),
            None => aw + Vec3::Y * foot.offset,
        });
    }
    // Bassin : abaissé juste assez pour que chaque jambe atteigne sa cible.
    let mut h: f32 = 0.0;
    for ((leg, foot), target) in legs.iter().zip(fik.feet.iter_mut()).zip(targets.iter_mut()) {
        let hip = root.transform_point3(
            model
                .get(leg.chain[0])
                .map_or(Vec3::ZERO, |m| m.w_axis.truncate()),
        );
        let reach = REACH * leg.length;
        let mut dxz = ((*target - hip) * Vec3::new(1.0, 0.0, 1.0)).length();
        if dxz >= reach && foot.lock.is_some() {
            // Verrou hors de portée : le pied est replanté sous sa position animée.
            let am = model
                .get(leg.chain[2])
                .map_or(Vec3::ZERO, |m| m.w_axis.truncate());
            let aw = root.transform_point3(am);
            let g = ground
                .ground_height(aw.x, aw.z, aw.y.max(root_y) + 0.6)
                .unwrap_or(root_y);
            let l = Vec3::new(aw.x, g + leg.ankle_height, aw.z);
            foot.lock = Some(far(l));
            foot.step = foot.step.wrapping_add(1);
            *target = l;
            dxz = ((*target - hip) * Vec3::new(1.0, 0.0, 1.0)).length();
        }
        let vertical = (reach * reach - dxz * dxz).max(0.0).sqrt();
        h = h.min(target.y - hip.y + vertical);
    }
    h = h.max(-0.6);
    if h < fik.pelvis_offset {
        fik.pelvis_offset = h;
    } else {
        fik.pelvis_offset += (h - fik.pelvis_offset) * (dt * 6.0).min(1.0);
    }
}

/// Applique l'IK des pieds à `pose` (bassin abaissé, jambes vers les cibles de l'état). `root` est
/// mesurée depuis `origin`.
pub fn apply(fik: &FootIk, skeleton: &Skeleton, pose: &mut LocalPose, root: Mat4, origin: DVec3) {
    if !fik.enabled {
        return;
    }
    let legs = legs(skeleton, &fik.legs);
    if legs.is_empty() || fik.feet.len() != legs.len() {
        return;
    }
    let globals = pose.globals(skeleton, root);
    let targets: Vec<(Vec3, Vec3)> = legs
        .iter()
        .zip(&fik.feet)
        .map(|(leg, foot)| {
            let p = |i: usize| globals.get(i).map_or(Vec3::ZERO, |m| m.w_axis.truncate());
            let target = foot
                .lock
                .map_or(p(leg.chain[2]) + Vec3::Y * foot.offset, |l| {
                    (Vec3::from(l).as_dvec3() - origin).as_vec3()
                });
            let forward = root.transform_vector3(MODEL_FORWARD).normalize_or_zero();
            (target, p(leg.chain[1]) + forward * 0.5)
        })
        .collect();
    // Bassin : parent commun des hanches.
    if fik.pelvis_offset != 0.0
        && let Some(pelvis) = skeleton.nodes.get(legs[0].chain[0]).and_then(|n| n.parent)
    {
        let parent = skeleton
            .nodes
            .get(pelvis)
            .and_then(|n| n.parent)
            .and_then(|p| globals.get(p))
            .copied()
            .unwrap_or(root);
        let local = parent
            .inverse()
            .transform_vector3(Vec3::Y * fik.pelvis_offset);
        if let Some(n) = pose.nodes.get_mut(pelvis) {
            n.translation += local;
        }
    }
    for (leg, (target, pole)) in legs.iter().zip(targets) {
        two_bone_ik(
            skeleton,
            pose,
            root,
            leg.chain,
            target,
            pole + Vec3::Y * fik.pelvis_offset,
            1.0,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skeleton::NodeData;
    use glam::Quat;

    pub(crate) fn biped() -> Skeleton {
        let node = |name: &str, parent: Option<usize>, t: Vec3| NodeData {
            name: name.into(),
            parent,
            translation: t,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        };
        Skeleton {
            nodes: vec![
                node("personnage", None, Vec3::ZERO),
                node("bassin", Some(0), Vec3::new(0.0, 0.95, 0.0)),
                node("cuisse.G", Some(1), Vec3::new(0.1, 0.0, 0.0)),
                node("tibia.G", Some(2), Vec3::new(0.0, -0.45, 0.0)),
                node("pied.G", Some(3), Vec3::new(0.0, -0.42, 0.0)),
                node("cuisse.D", Some(1), Vec3::new(-0.1, 0.0, 0.0)),
                node("tibia.D", Some(5), Vec3::new(0.0, -0.45, 0.0)),
                node("pied.D", Some(6), Vec3::new(0.0, -0.42, 0.0)),
            ],
            skins: Vec::new(),
            clips: Vec::new(),
            body: None,
            hands: [None, None],
        }
    }

    #[test]
    fn legs_are_detected() {
        let s = biped();
        let l = legs(&s, &[]);
        assert_eq!(l.len(), 2);
        assert!((l[0].ankle_height - 0.08).abs() < 1e-5);
        assert!((l[0].length - 0.87).abs() < 1e-5);
    }

    #[test]
    fn feet_land_on_uneven_ground_and_pelvis_drops() {
        struct Step;
        impl GroundQuery for Step {
            fn ground_height(&self, x: f32, _z: f32, _from: f32) -> Option<f32> {
                Some(if x > 0.0 { 0.15 } else { -0.2 })
            }
        }
        let s = biped();
        let base = LocalPose::rest(&s);
        let root = Mat4::IDENTITY;
        let mut fik = FootIk::default();
        update(&mut fik, &s, &base, root, &Step, 0.05, DVec3::ZERO);
        assert!(fik.feet.iter().all(|f| f.planted));
        assert!(fik.pelvis_offset < -0.19, "{}", fik.pelvis_offset);
        let mut pose = base.clone();
        apply(&fik, &s, &mut pose, root, DVec3::ZERO);
        let g = pose.globals(&s, root);
        assert!((g[4].w_axis.y - 0.23).abs() < 1e-3, "{}", g[4].w_axis.y);
        assert!((g[7].w_axis.y - (-0.12)).abs() < 1e-3, "{}", g[7].w_axis.y);
    }

    #[test]
    fn planted_foot_stays_while_body_moves() {
        let s = biped();
        let base = LocalPose::rest(&s);
        let mut fik = FootIk::default();
        let ground = FlatGround(0.0);
        update(
            &mut fik,
            &s,
            &base,
            Mat4::IDENTITY,
            &ground,
            0.05,
            DVec3::ZERO,
        );
        let lock = fik.feet[0].lock.unwrap();
        // Le corps avance de 20 cm, l'animation ne bouge pas (pied « immobile » en repère
        // modèle) : le verrou reste, la cheville finale aussi.
        let root = Mat4::from_translation(Vec3::new(0.0, 0.0, -0.2));
        update(&mut fik, &s, &base, root, &ground, 0.05, DVec3::ZERO);
        assert_eq!(fik.feet[0].lock.unwrap(), lock);
        let mut pose = base.clone();
        apply(&fik, &s, &mut pose, root, DVec3::ZERO);
        let ankle = pose.globals(&s, root)[4].w_axis.truncate();
        assert!((ankle - Vec3::from(lock)).length() < 1e-3, "{ankle}");
    }
}
