//! Pièces mécaniques d'un modèle : leur place, leur axe et leur taille, lus dans l'en-tête du `.glb`.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use glam::{BVec3, Mat4, Vec3};
use se_core::glb_objects::{glb_header, matrix, vec3};
use serde_json::Value;

use super::names::{Link, Part, part};
use super::works::{Chain, EnginePlan, GearPlan};
use crate::damage::Role;
use crate::damage::parts::{Named, named};

/// Plus grande distance (m) d'un bouton qu'on touche du regard.
pub const REACH: f32 = 1.6;

/// Pièce d'un modèle, dans le repère du modèle.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    /// Nom de l'objet.
    pub name: String,
    /// Son rôle.
    pub part: Part,
    /// Pièce de carrosserie qui la porte.
    pub holder: Role,
    /// Son origine, sur son axe.
    pub pivot: Vec3,
    /// Son axe.
    pub axis: Vec3,
    /// Étendue le long de l'axe, depuis l'origine (m).
    pub reach: (f32, f32),
    /// Rayon autour de l'axe (m).
    pub radius: f32,
    /// Milieu de sa boîte.
    pub center: Vec3,
    /// Elle bascule avec le groupe moteur.
    pub rocks: bool,
    /// Du pivot au coin de sa boîte le plus loin de l'axe (m).
    pub span: f32,
}

impl Item {
    /// Bout de la pièce, au plus loin sur l'axe.
    #[must_use]
    pub fn far(&self) -> Vec3 {
        self.pivot + self.axis * self.reach.1
    }

    /// Nom court d'une commande : `interior.button_sport` → `sport`, `door_fl.handle` →
    /// `door_fl`.
    #[must_use]
    pub fn control(&self) -> Option<&str> {
        let (owner, text) = self.name.split_once('.')?;
        if matches!(self.part, Part::Handle(_)) {
            return (!owner.is_empty()).then(|| self.holder.name());
        }
        let text = text.split('.').next().unwrap_or(text);
        text.strip_prefix("button_")
            .or_else(|| text.strip_prefix("knob_"))
    }
}

/// Pièces mécaniques d'un modèle.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Rig {
    /// Pièces, dans l'ordre de leurs noms.
    pub items: Vec<Item>,
    /// Moteur calculé ([`super::works`]) ; `None` : celui d'un modèle.
    pub engine: Option<Arc<EnginePlan>>,
    /// Dents de la boîte et du pont calculés.
    pub gears: Option<Arc<GearPlan>>,
    /// Première roue de l'essieu dont on voit le pont : 0 à l'avant, 2 à l'arrière.
    pub axle: usize,
    /// Chaînes de distribution.
    pub chains: Vec<Chain>,
}

impl Rig {
    /// Pièces d'un `.glb` ; vide s'il est illisible ou n'en nomme aucune.
    #[must_use]
    pub fn of_glb(bytes: &[u8]) -> Self {
        glb_header(bytes).map_or_else(Self::default, |h| Self::of_header(&h))
    }

    fn of_header(header: &Value) -> Self {
        let list = |key: &str| header[key].as_array().map_or(&[][..], Vec::as_slice);
        let (nodes, meshes, accessors) = (list("nodes"), list("meshes"), list("accessors"));
        let index = |v: &Value| v.as_u64().and_then(|i| usize::try_from(i).ok());
        let scene = &header["scenes"][index(&header["scene"]).unwrap_or(0)]["nodes"];
        let mut stack: Vec<(usize, Mat4)> = (scene.as_array().into_iter().flatten())
            .filter_map(|v| Some((index(v)?, Mat4::IDENTITY)))
            .collect();
        let mut items = Vec::new();
        // Un fichier abîmé peut faire tourner ses nœuds en rond.
        let mut left = nodes.len();
        while let Some((i, parent)) = stack.pop() {
            let (Some(node), true) = (nodes.get(i), left > 0) else {
                continue;
            };
            left -= 1;
            let world = parent * matrix(node);
            for child in node["children"].as_array().into_iter().flatten() {
                stack.extend(index(child).map(|c| (c, world)));
            }
            let (Some(name), Some(mesh)) = (
                node["name"].as_str(),
                index(&node["mesh"]).and_then(|m| meshes.get(m)),
            ) else {
                continue;
            };
            let role = match named(name) {
                Some(Named::One(role)) => role,
                _ => Role::Body,
            };
            let window = [
                Role::WindowFl,
                Role::WindowFr,
                Role::WindowRl,
                Role::WindowRr,
            ]
            .iter()
            .position(|w| *w == role && !name.contains('.'));
            let Some(part) = part(name).or(window.map(|w| Part::Window(w as u8))) else {
                continue;
            };
            // Boîte dans le repère de l'objet : elle suit son axe.
            let mut bounds: Option<(Vec3, Vec3)> = None;
            for primitive in mesh["primitives"].as_array().into_iter().flatten() {
                let points = index(&primitive["attributes"]["POSITION"])
                    .and_then(|a| accessors.get(a))
                    .and_then(|a| Some((vec3(&a["min"])?, vec3(&a["max"])?)));
                if let Some((lo, hi)) = points {
                    let (l, h) = bounds.unwrap_or((lo, hi));
                    bounds = Some((l.min(lo), h.max(hi)));
                }
            }
            let Some((low, high)) = bounds else { continue };
            let size = world.y_axis.truncate().length();
            let wide = (0..4).map(|k| {
                let p = Vec3::select(BVec3::new(k & 1 == 0, true, k & 2 == 0), low, high);
                Vec3::new(p.x, 0.0, p.z).length()
            });
            items.push(Item {
                name: name.to_owned(),
                part,
                holder: if role == Role::Body { Role::Body } else { role },
                pivot: world.w_axis.truncate(),
                axis: world.y_axis.truncate().normalize_or(Vec3::Y),
                reach: (low.y * size, high.y * size),
                radius: wide.clone().fold(0.0, f32::max) * size * std::f32::consts::FRAC_1_SQRT_2,
                center: world.transform_point3((low + high) * 0.5),
                rocks: part.on_engine(),
                span: wide.fold(0.0, f32::max) * size,
            });
        }
        items.sort_by(|a, b| a.name.cmp(&b.name));
        Self {
            items,
            ..Self::default()
        }
    }

    /// Pièces d'un modèle des assets, gardées en mémoire ; vide s'il n'en a pas.
    #[must_use]
    pub fn of_model(path: &str) -> Arc<Self> {
        type Seen = (Option<SystemTime>, Arc<Rig>);
        static KNOWN: Mutex<BTreeMap<String, Seen>> = Mutex::new(BTreeMap::new());
        /// Modèles gardés au plus.
        const MOST: usize = 64;
        let Some(file) = se_core::declared_asset(path) else {
            return Arc::default();
        };
        let date = file.metadata().ok().and_then(|m| m.modified().ok());
        let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((seen, rig)) = known.get(path)
            && *seen == date
        {
            return rig.clone();
        }
        let read = std::fs::File::open(&file).ok().and_then(glb_header);
        let rig = Arc::new(read.map_or_else(Self::default, |h| Self::of_header(&h)));
        if known.len() >= MOST {
            known.pop_first();
        }
        known.insert(path.to_owned(), (date, rig.clone()));
        rig
    }

    /// Le modèle n'a pas de pièce mécanique.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Rang de l'objet `name`.
    #[must_use]
    pub fn index(&self, name: &str) -> Option<usize> {
        self.items
            .binary_search_by(|i| i.name.as_str().cmp(name))
            .ok()
    }

    /// Première pièce de ce rôle.
    #[must_use]
    pub fn find(&self, part: Part) -> Option<&Item> {
        self.items.iter().find(|i| i.part == part)
    }

    /// Nombre de cylindres.
    #[must_use]
    pub fn cylinders(&self) -> usize {
        let pistons = self.items.iter().filter_map(|i| match i.part {
            Part::Piston(n) => Some(usize::from(n) + 1),
            _ => None,
        });
        pistons.max().unwrap_or(0)
    }

    /// Axe autour duquel la roue avant `wheel` braque : de la rotule du bras au haut de la jambe
    /// de force. `None` : autour de son centre.
    #[must_use]
    pub fn kingpin(&self, wheel: usize) -> Option<(Vec3, Vec3)> {
        let wheel = u8::try_from(wheel).ok().filter(|w| *w < 2)?;
        let foot = self.find(Part::Link(Link::Arm, wheel))?.far();
        let head = self.find(Part::Strut(wheel))?.pivot;
        let axis = (head - foot).try_normalize()?;
        (axis.y > 0.5).then_some((foot, axis))
    }

    /// Où le porte-moyeu de `wheel`, levé de `lift` (m) et braqué de `steer` (rad), emmène un
    /// point du modèle au repos. À l'avant, la roue pivote autour du vrai axe de sa rotule, et le
    /// bras garde sa longueur.
    #[must_use]
    pub fn hub(&self, wheel: usize, center: Vec3, lift: f32, steer: f32) -> Mat4 {
        let up = Mat4::from_translation(Vec3::Y * lift);
        let turned = |at: Vec3, axis: Vec3| {
            Mat4::from_translation(at)
                * Mat4::from_axis_angle(axis, steer)
                * Mat4::from_translation(-at)
        };
        let Some((foot, axis)) = self.kingpin(wheel) else {
            return up * turned(center, Vec3::Y);
        };
        let arm = self.find(Part::Link(Link::Arm, wheel as u8));
        let inward = arm.map_or(0.0, |arm| {
            let rest = foot - arm.pivot;
            let now = rest.y + lift;
            let across = (rest.x * rest.x + rest.y * rest.y - now * now).max(0.0);
            across.sqrt().copysign(rest.x) - rest.x
        });
        Mat4::from_translation(Vec3::X * inward) * up * turned(foot, axis)
    }

    /// Le modèle a un moteur dont le vilebrequin tourne.
    #[must_use]
    pub fn has_engine(&self) -> bool {
        self.find(Part::Crank).is_some()
    }

    /// Commandes, boutons et portières, par leur nom court, sans double.
    #[must_use]
    pub fn controls(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self.items.iter().filter_map(Item::control).collect();
        names.sort_unstable();
        names.dedup();
        names
    }

    /// Bouton visé depuis `eye` vers `look`, dans le repère du modèle : le plus proche du regard,
    /// à portée de main.
    #[must_use]
    pub fn control_at(&self, eye: Vec3, look: Vec3) -> Option<&Item> {
        let look = look.try_normalize()?;
        let seen = self.items.iter().filter(|i| i.control().is_some());
        seen.filter_map(|item| {
            let to = item.center - eye;
            let along = to.dot(look);
            if !(0.05..REACH).contains(&along) {
                return None;
            }
            let aside = (to - look * along).length();
            // Un petit bouton garde une cible d'au moins 1,2 cm.
            let miss = aside / item.radius.max(0.012);
            (miss < 1.25).then_some((miss, item))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, item)| item)
    }
}
