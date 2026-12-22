//! Vêtements simulés des personnages (phase 32) : composant `Cloth` → `se_cloth::GpuCloth`.
//!
//! Purement visuel, côté client. Le vêtement choisi est chargé une seconde fois, sans
//! skinning, comme modèle propre au personnage : le calcul WGSL écrit directement les
//! positions (repère du monde) et normales dans son tampon de sommets. Les sommets du haut du
//! vêtement suivent le squelette (épingles) ; le corps est approché par des capsules sur les
//! os, recalculées à chaque image depuis la palette d'os partagée.

use std::collections::HashMap;
use std::path::PathBuf;

use anyhow::{Context, Result};
use bevy_ecs::entity::Entity;
use glam::{DVec3, Mat4, Vec3};
use se_character::Cloth;
use se_cloth::{Capsule, ClothModel, ClothParams, GpuCloth, NedoWeights, SolverKind};
use se_render::{GpuContext, ModelData, ModelId, Renderer3d, SkinVertex};

use crate::character_view::CharacterSlot;

/// Poids NeDO livrés avec le moteur (convertis du checkpoint officiel, Apache 2.0).
pub const NEDO_WEIGHTS: &str = "nedo/nedo-2026-12-05.senedo";

/// Capsules du corps : (os, os de bout ou `None` = 0,45 m vers le bas, rayon en m).
const BODY_CAPSULES: [(&str, Option<&str>, f32); 9] = [
    ("bassin", Some("torse"), 0.15),
    ("torse", Some("tete"), 0.17),
    ("tete", None, 0.12),
    ("bras.G", None, 0.06),
    ("bras.D", None, 0.06),
    ("cuisse.G", Some("tibia.G"), 0.08),
    ("cuisse.D", Some("tibia.D"), 0.08),
    ("tibia.G", None, 0.06),
    ("tibia.D", None, 0.06),
];

/// Distance (m) entre un vêtement et l'origine de son calcul au-delà de laquelle il en change.
const CLOTH_REACH: f32 = 4096.0;
/// Longueur d'onde du battement d'un vêtement (m).
const FLUTTER: f32 = 0.6;

struct Pin {
    rest: Vec3,
    skin: SkinVertex,
}

const NO_SKIN: SkinVertex = SkinVertex {
    joints: [0; 4],
    weights: [1.0, 0.0, 0.0, 0.0],
};

struct ClothState {
    key: String,
    model: ModelId,
    cloth: GpuCloth,
    pins: Vec<Pin>,
    /// Repos et peau de chaque sommet simulé (mise en place à la première image).
    all: Vec<Pin>,
    /// Pour chaque capsule : indices (os de départ, os de bout) dans la palette.
    bones: Vec<(usize, Option<usize>, f32)>,
    /// Points de départ des os dans le repère de liaison.
    heads: Vec<Vec3>,
    placed: bool,
    /// Phase 113 : point du monde d'où sont mesurées les positions du tissu.
    anchor: DVec3,
    last_capsules: Vec<Capsule>,
}

/// Simulations en cours, par entité (ressource non-`Send` du monde côté client).
pub struct ClothSystem {
    asset_root: PathBuf,
    weights: Option<Option<NedoWeights>>,
    /// Par (moteur de rendu, entité) : les modèles appartiennent à un moteur 3D précis.
    states: HashMap<(usize, Entity), ClothState>,
    /// Dernier message d'erreur (affiché par l'outil `get_logs` / la console).
    pub last_error: Option<String>,
    last_tick: Option<std::time::Instant>,
}

fn skin_point(pose: &[Mat4], rest: Vec3, skin: &SkinVertex) -> Vec3 {
    let mut m = Mat4::ZERO;
    for k in 0..4 {
        if skin.weights[k] > 0.0 {
            m += pose
                .get(skin.joints[k] as usize)
                .copied()
                .unwrap_or(Mat4::IDENTITY)
                * skin.weights[k];
        }
    }
    m.transform_point3(rest)
}

impl ClothSystem {
    /// Système vide ; les vêtements et les poids NeDO sont cherchés dans `asset_root`.
    #[must_use]
    pub fn new(asset_root: impl Into<PathBuf>) -> Self {
        Self {
            asset_root: asset_root.into(),
            weights: None,
            states: HashMap::new(),
            last_error: None,
            last_tick: None,
        }
    }

    /// Le GPU a été perdu (phase 120) : les tissus repartent de leur pose.
    pub fn gpu_lost(&mut self) {
        self.states.clear();
    }

    /// Temps réel écoulé depuis l'appel précédent (borné entre 1/300 et 1/30 s).
    pub fn tick(&mut self) -> f32 {
        let now = std::time::Instant::now();
        let dt = self
            .last_tick
            .map_or(1.0 / 60.0, |t| now.duration_since(t).as_secs_f32());
        self.last_tick = Some(now);
        dt.clamp(1.0 / 300.0, 1.0 / 30.0)
    }

    /// `true` si l'optimiseur appris NeDO est utilisé par le vêtement de `entity`.
    #[must_use]
    pub fn uses_nedo(&self, entity: Entity) -> Option<bool> {
        self.states
            .iter()
            .find(|((_, e), _)| *e == entity)
            .map(|(_, s)| s.cloth.uses_nedo())
    }

    /// Positions simulées (monde) du vêtement de `entity` et distance minimale (m) aux
    /// capsules du corps à la dernière image (négative = le tissu traverse). Tests, débogage.
    ///
    /// # Errors
    /// Lecture GPU impossible.
    pub fn inspect(&self, gpu: &GpuContext, entity: Entity) -> Result<Option<(Vec<Vec3>, f32)>> {
        let Some((_, state)) = self.states.iter().find(|((_, e), _)| *e == entity) else {
            return Ok(None);
        };
        let positions = state.cloth.positions(gpu)?;
        let gap = positions
            .iter()
            .flat_map(|p| state.last_capsules.iter().map(move |c| c.distance(*p)))
            .fold(f32::MAX, f32::min);
        Ok(Some((positions, gap)))
    }

    fn weights(&mut self) -> Option<&NedoWeights> {
        if self.weights.is_none() {
            let path = self.asset_root.join(NEDO_WEIGHTS);
            self.weights = Some(NedoWeights::from_file(&path).ok());
        }
        self.weights.as_ref().and_then(Option::as_ref)
    }

    fn create(
        &mut self,
        gpu: &GpuContext,
        renderer: &mut Renderer3d,
        model_path: &str,
        cloth: &Cloth,
        key: String,
    ) -> Result<ClothState> {
        let mut data = ModelData::from_glb_file(se_core::asset_path(&self.asset_root, model_path))?;
        let skeleton = data.skeleton.clone();
        let mesh = data
            .meshes
            .first()
            .cloned()
            .with_context(|| format!("vêtement « {model_path} » sans maillage"))?;
        if mesh.skin.len() != mesh.vertices.len() {
            anyhow::bail!("vêtement « {model_path} » sans skinning : impossible de l'attacher");
        }
        let positions: Vec<Vec3> = mesh
            .vertices
            .iter()
            .map(|v| Vec3::from(v.position))
            .collect();
        let top = positions.iter().map(|p| p.y).fold(f32::MIN, f32::max);
        let threshold = top - cloth.pin_height;
        let model = ClothModel::new(model_path, &positions, &mesh.indices, |p| p.y >= threshold)?;
        // Peau de chaque sommet simulé épinglé (premier sommet rendu correspondant).
        let mut skin_of = vec![None; model.vertex_count()];
        for (r, &s) in model.render_map.iter().enumerate() {
            skin_of[s as usize].get_or_insert(mesh.skin[r]);
        }
        let all: Vec<Pin> = (0..model.vertex_count())
            .map(|i| Pin {
                rest: model.rest[i],
                skin: skin_of[i].unwrap_or(NO_SKIN),
            })
            .collect();
        let pins: Vec<Pin> = (0..model.vertex_count())
            .filter(|&i| model.pinned[i])
            .map(|i| Pin {
                rest: model.rest[i],
                skin: skin_of[i].unwrap_or(NO_SKIN),
            })
            .collect();
        if pins.is_empty() {
            anyhow::bail!(
                "aucun sommet attaché : augmenter « pin_height » ({})",
                cloth.pin_height
            );
        }
        // Os des capsules (indices dans la palette, toutes peaux à la suite).
        let mut joint_names = Vec::new();
        let mut heads = Vec::new();
        for skin in &skeleton.skins {
            for (joint, inverse_bind) in skin.joints.iter().zip(&skin.inverse_bind) {
                joint_names.push(
                    skeleton
                        .nodes
                        .get(*joint)
                        .map(|n| n.name.clone())
                        .unwrap_or_default(),
                );
                heads.push(inverse_bind.inverse().transform_point3(Vec3::ZERO));
            }
        }
        let index = |name: &str| joint_names.iter().position(|n| n == name);
        let bones = BODY_CAPSULES
            .iter()
            .filter_map(|(a, b, r)| Some((index(a)?, b.and_then(index), *r)))
            .collect();
        // Modèle propre, sans skinning : le calcul écrit des positions du monde.
        for m in &mut data.meshes {
            m.skin.clear();
        }
        data.meshes.truncate(1);
        data.skeleton = se_render::Skeleton::default();
        let id = renderer.load_model(gpu, &data)?;
        let buffer = renderer
            .mesh_vertex_buffer(id, 0)
            .context("tampon de sommets du vêtement introuvable")?
            .clone();
        let params = ClothParams {
            iterations: cloth.iterations,
            density: cloth.density,
            tri_ke: cloth.stretch,
            edge_ke: cloth.bend,
            solver: match cloth.solver.as_str() {
                "nedo" => SolverKind::Nedo,
                "classique" => SolverKind::Classique,
                _ => SolverKind::Auto,
            },
            ..ClothParams::default()
        };
        let weights = self.weights().cloned();
        let sim = GpuCloth::new(gpu, &model, params, weights.as_ref(), Some(&buffer))?;
        Ok(ClothState {
            key,
            model: id,
            cloth: sim,
            pins,
            all,
            bones,
            heads,
            placed: false,
            anchor: DVec3::ZERO,
            last_capsules: Vec::new(),
        })
    }

    /// Simule les vêtements des personnages de l'image (après `Scene3d::apply_animations`,
    /// qui a calculé leurs palettes d'os) et remplace leur instance par le tissu simulé.
    /// `origin` : point du monde d'où sont mesurées les instances ; `dt` : temps écoulé depuis
    /// l'image précédente (s) ; `air` : vent et instant affiché.
    pub fn simulate(
        &mut self,
        gpu: &GpuContext,
        renderer: &mut Renderer3d,
        slots: &[CharacterSlot],
        instances: &mut [se_render::ModelInstance],
        palette: &[Mat4],
        (origin, dt, air): (DVec3, f32, Option<(&se_wind::WindField, f64)>),
    ) {
        let mut seen = Vec::new();
        let owner = std::ptr::from_ref::<Renderer3d>(renderer) as usize;
        for slot in slots {
            let (Some(entity), Some(cloth)) = (slot.entity, slot.cloth.as_ref()) else {
                continue;
            };
            if !cloth.enabled {
                continue;
            }
            let Some(k) = slot.parts.iter().position(|p| p.slot == cloth.garment) else {
                continue;
            };
            let part = &slot.parts[k];
            let key = format!(
                "{}|{}",
                part.model,
                serde_json::to_string(cloth).unwrap_or_default()
            );
            let entity = (owner, entity);
            seen.push(entity);
            let count = renderer.model_count();
            if self
                .states
                .get(&entity)
                .is_none_or(|s| s.key != key || s.model.0 as usize >= count)
            {
                match self.create(gpu, renderer, &part.model, cloth, key) {
                    Ok(state) => {
                        self.states.insert(entity, state);
                    }
                    Err(e) => {
                        self.last_error = Some(format!("tissu « {} » : {e:#}", cloth.garment));
                        self.states.remove(&entity);
                        continue;
                    }
                }
            }
            let (Some(state), Some(instance)) = (
                self.states.get_mut(&entity),
                instances.get_mut(slot.first + k),
            ) else {
                continue;
            };
            let Some([start, count]) = instance.joints else {
                continue;
            };
            let Some(pose) = palette.get(start as usize..(start + count) as usize) else {
                continue;
            };
            // Le tissu garde son propre repère quand l'origine de l'image se déplace.
            let mut world = instance.transform;
            let offset = (origin - state.anchor).as_vec3();
            let place = world.w_axis.truncate() + offset;
            if !state.placed || place.with_y(0.0).length() > CLOTH_REACH {
                state.placed = false;
                state.anchor = origin;
            } else {
                world.w_axis = place.extend(1.0);
            }
            let pins: Vec<Vec3> = state
                .pins
                .iter()
                .map(|p| world.transform_point3(skin_point(pose, p.rest, &p.skin)))
                .collect();
            let scale = world.transform_vector3(Vec3::X).length();
            let capsules: Vec<Capsule> = state
                .bones
                .iter()
                .map(|&(a, b, r)| {
                    let head = |j: usize| {
                        world.transform_point3(
                            pose.get(j)
                                .copied()
                                .unwrap_or(Mat4::IDENTITY)
                                .transform_point3(
                                    state.heads.get(j).copied().unwrap_or(Vec3::ZERO),
                                ),
                        )
                    };
                    let tail = match b {
                        Some(b) => head(b),
                        None => {
                            let bind_tail = state.heads.get(a).copied().unwrap_or(Vec3::ZERO)
                                + if r > 0.1 {
                                    Vec3::Y * 0.2
                                } else {
                                    Vec3::NEG_Y * 0.42
                                };
                            world.transform_point3(
                                pose.get(a)
                                    .copied()
                                    .unwrap_or(Mat4::IDENTITY)
                                    .transform_point3(bind_tail),
                            )
                        }
                    };
                    Capsule {
                        a: head(a),
                        b: tail,
                        radius: r * scale,
                    }
                })
                .collect();
            if !state.placed {
                // Première image : vêtement « skinné » à sa place, puis simulé.
                state.placed = true;
                let start: Vec<Vec3> = state
                    .all
                    .iter()
                    .map(|p| world.transform_point3(skin_point(pose, p.rest, &p.skin)))
                    .collect();
                state.cloth.set_positions(gpu, &start);
            }
            // Sans vent, le tissu reste dans le vide comme avant : les poids NeDO y sont appris.
            state.cloth.set_air(
                air.filter(|(field, _)| !field.is_calm())
                    .zip(capsules.first())
                    .map(|((field, time), body)| se_cloth::ClothAir {
                        wind: field.at(body.b + state.anchor.as_vec3()),
                        flutter: FLUTTER,
                        time,
                    }),
            );
            let substeps = ((dt / ClothParams::default().dt).round() as u32).clamp(1, 12);
            state.cloth.step(gpu, substeps, &pins, &capsules);
            // Le tissu est dans le repère du monde : sa boîte suit le corps.
            let (low, high) = capsules
                .iter()
                .flat_map(|c| [c.a, c.b])
                .fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(lo, hi), p| {
                    (lo.min(p), hi.max(p))
                });
            if low.is_finite() {
                let margin = Vec3::splat(scale);
                renderer.set_model_bounds(state.model, (low - margin, high + margin));
            }
            state.last_capsules = capsules;
            instance.model = state.model;
            instance.transform = Mat4::from_translation((state.anchor - origin).as_vec3());
            instance.joints = None;
            instance.morph_weights = None;
        }
        self.states.retain(|e, _| e.0 != owner || seen.contains(e));
    }
}
