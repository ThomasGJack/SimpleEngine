//! Image de référence (phase 149) : scène transmise au traceur et accumulation.

use super::*;
use crate::three::caustics::CausticPlan;
use crate::three::panes::PaneChoice;

/// Échantillons par pixel d'un envoi au GPU : assez peu pour qu'il réponde en moins d'une
/// seconde (au-delà de 2 s, Windows réinitialise le pilote).
pub(crate) fn reference_batch(size: (u32, u32)) -> u32 {
    let pixels = u64::from(size.0.max(1)) * u64::from(size.1.max(1));
    (8_000_000 / pixels).clamp(1, 64) as u32
}

impl Renderer3d {
    /// Phase 149 : range la scène de l'image de référence dans les tampons du GPU.
    pub(super) fn prepare_reference(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        frame: &Frame3d<'_>,
        order: &[&ModelInstance],
        (sun_degrees, caustics): (f32, &CausticPlan),
        world: bool,
    ) -> Result<(), String> {
        let Some(rt) = self.rt.as_mut() else {
            return Err("ray tracing matériel absent".to_owned());
        };
        let mut list = Vec::with_capacity(rt.tracer.placed.len());
        let mut panes = PaneChoice::new(frame.camera.position);
        for placed in &rt.tracer.placed {
            if placed.source == NO_SOURCE {
                let Some((vertices, indices)) = self
                    .maille_proxies
                    .get(&(placed.model & !MAILLE_RAY_KEY))
                    .and_then(|p| p.buffers.as_ref())
                else {
                    return Err(format!("modèle Maille {} sans maillage", placed.model));
                };
                let [r, g, b] = placed.material.color;
                list.push(SceneInstance {
                    mesh: SceneMesh {
                        key: (placed.model, placed.mesh),
                        vertices: vertices.slice(..),
                        indices: indices.slice(..),
                        texture: None,
                        surface: MeshSurface {
                            base_color: [r, g, b, 1.0],
                            metallic: 0.0,
                            roughness: 0.9,
                            emissive: [0.0; 3],
                            nature: Nature::None,
                            only_soils: false,
                            texture: None,
                        },
                        maps: None,
                    },
                    transform: placed.transform,
                    tint: [1.0; 4],
                    material: None,
                    transparent: false,
                    approximate: true,
                    lamp: false,
                    open: false,
                    cut: false,
                    coated: false,
                    casts: 0,
                    living: None,
                    wear: None,
                    radius: 0.0,
                    center: Vec3::ZERO,
                });
                continue;
            }
            let (Some(instance), Some(model)) = (
                order.get(placed.source as usize),
                self.models.get(placed.model as usize),
            ) else {
                return Err(format!("modèle {} absent de la scène", placed.model));
            };
            let Some(mesh) = model.meshes.get(placed.mesh) else {
                return Err(format!(
                    "maillage {} du modèle {} déchargé de la mémoire vidéo",
                    placed.mesh, placed.model
                ));
            };
            if !world && frame.post.ray_tracing.caustics {
                let own = (instance.material.as_ref()).filter(|m| !m.keep_model_color);
                if let (Some(shape), Some(glass)) = (
                    mesh.bend.filter(|_| !mesh.open),
                    own.or(mesh.glass.as_deref()),
                ) {
                    panes.add(&shape, glass, (instance.transform, instance.tint));
                }
            }
            let mut surface = mesh.surface;
            if let Some(m) = instance.material.as_ref().filter(|m| m.keep_model_color) {
                surface.emissive = surface.emissive.map(|e| e * m.glow.max(0.0));
            }
            let middle = (model.bounds.0 + model.bounds.1) * 0.5;
            list.push(SceneInstance {
                center: placed.transform.transform_point3(middle),
                mesh: SceneMesh {
                    key: (placed.model, placed.mesh),
                    vertices: mesh.vertices.all(),
                    indices: mesh.indices.all(),
                    texture: mesh
                        .surface
                        .texture
                        .and_then(|t| model.textures.get(t))
                        .map(|t| &**t),
                    surface,
                    maps: mesh
                        .maps
                        .as_deref()
                        .zip(mesh.detail.as_ref())
                        .map(|(maps, detail)| SceneMaps {
                            maps,
                            detail,
                            textures: maps
                                .textures
                                .map(|t| t.and_then(|t| model.textures.get(t)).map(|t| &**t)),
                        }),
                },
                transform: placed.transform,
                tint: instance.tint,
                // Un style par objet peut garder l'aspect du modèle (phase 76).
                material: instance
                    .material
                    .as_ref()
                    .filter(|m| !m.keep_model_color)
                    .map(OverrideGpu::from),
                transparent: placed.through,
                casts: caustics.flags(placed.source, placed.mesh),
                lamp: placed.lamp,
                open: mesh.open,
                living: (mesh.living && instance.material.is_none())
                    .then(|| frame.living_look(instance).copied().unwrap_or_default()),
                wear: instance.material.as_ref().and_then(|m| m.wear),
                cut: mesh.cut
                    && instance
                        .material
                        .as_ref()
                        .is_none_or(|m| m.keep_model_color),
                coated: mesh
                    .maps
                    .as_ref()
                    .is_some_and(|m| m.uniform.finish[0] > 0.0)
                    && instance
                        .material
                        .as_ref()
                        .is_none_or(|m| m.keep_model_color),
                // Peau, yeux et cheveux gardent leur rendu ordinaire en « ultra ».
                approximate: instance.material.as_ref().map_or(mesh.living, |m| {
                    !m.matches_reference() || (mesh.living && m.keep_model_color)
                }),
                radius: model.radius
                    * placed
                        .transform
                        .to_scale_rotation_translation()
                        .0
                        .abs()
                        .max_element(),
            });
        }
        let reference = rt
            .reference
            .get_or_insert_with(|| ReferenceTracer::new(gpu, rt.programs.clone()));
        reference.stats.skipped = order
            .iter()
            .filter(|i| {
                self.models.get(i.model.0 as usize).is_some_and(|m| {
                    (0..m.meshes.len()).any(|k| !rt.tracer.has_mesh((i.model.0, k)))
                })
            })
            .count() as u32;
        reference.stats.simplified = order
            .iter()
            .filter_map(|i| i.material.as_ref())
            .filter(|m| !m.matches_reference())
            .count() as u32;
        let background = match &frame.sky {
            Some(_) => Background::Sky(self.nature.uniform(), self.nature.sky_key()),
            None => {
                let [r, g, b, _] = frame.clear_color.map(|c| c as f32);
                Background::Color([r, g, b])
            }
        };
        reference.prepare(
            gpu,
            encoder,
            (&list, rt.tracer.revision()),
            SceneLight {
                caustics: Self::caustic_light(caustics, &rt.tracer.placed, world),
                panes: panes.rows(),
                sun: DirectionalLight {
                    intensity: frame.light.intensity * super::draw::sun_left(frame),
                    ..frame.light
                },
                sun_degrees,
                points: frame.point_lights,
                profiles: &self.light_profiles,
                background,
                drawn_light: frame.drawn_light,
                snow: frame.sky.map_or(0.0, |s| s.snow_cover),
                worn: (&self.overrides, self.wear.revision),
            },
            &mut rt.sky,
        )?;
        if world {
            reference.fit_reference(gpu);
        }
        Ok(())
    }

    /// Phase 149 : prochaine image dessinée = image de référence, calculée en plusieurs envois
    /// (l'accumulation est gardée d'un dessin à l'autre). À refermer avec `false`.
    pub(crate) fn hold_reference(&mut self, on: bool) {
        self.reference_hold = on;
    }

    /// Phase 149 : ajoute `samples` échantillons à l'image de référence en cours ; vrai s'il en
    /// reste à tracer.
    pub(crate) fn accumulate_reference(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        samples: u32,
    ) -> bool {
        let Some(rt) = self.rt.as_mut() else {
            return false;
        };
        let (Some(reference), Some(tlas)) = (rt.reference.as_ref(), rt.tracer.tlas()) else {
            return false;
        };
        rt.hybrid.accumulate(gpu, encoder, reference, tlas, samples)
    }

    /// Phase 186 : envoie des mesures de lumière au GPU, dans la scène de la dernière image de
    /// référence (`probes` : voir `meter::probe_texture`). `false` : pas de scène.
    pub(crate) fn measure_probes(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        probes: (&wgpu::TextureView, u32),
        (done, samples, bounces): (u32, u32, u32),
        out: &wgpu::TextureView,
    ) -> bool {
        let Some(rt) = self.rt.as_ref() else {
            return false;
        };
        let (Some(reference), Some(tlas)) = (rt.reference.as_ref(), rt.tracer.tlas()) else {
            return false;
        };
        let request = TraceRequest {
            view_proj: Mat4::IDENTITY,
            camera: Vec3::ZERO,
            size: (0, 0),
            done,
            samples,
            bounces,
            clamp: 0.0,
            stratified: false,
            cached: false,
            reuse: None,
            guided: true,
            aimed: false,
            lens: None,
        };
        reference.dispatch_meter(gpu, encoder, tlas, &request, probes, out);
        true
    }

    /// Phase 212 : la scène mesurée reçoit de la lumière en photons.
    pub(crate) fn measures_photons(&self) -> bool {
        let reference = self.rt.as_ref().and_then(|rt| rt.reference.as_ref());
        reference.is_some_and(ReferenceTracer::has_photons)
    }

    /// Phase 149 : image de référence accumulée (HDR linéaire, RGBA32F).
    pub(crate) fn reference_texture(&self) -> Option<&wgpu::Texture> {
        self.rt.as_ref()?.hybrid.accumulated()
    }

    /// Phase 149 : contenu de la dernière image de référence, ou pourquoi elle manque.
    ///
    /// # Errors
    /// Raison lisible si la scène n'a pas pu être tracée.
    pub fn reference_stats(&self) -> Result<ReferenceStats, String> {
        if let Some(e) = &self.reference_error {
            return Err(e.clone());
        }
        self.rt
            .as_ref()
            .and_then(|rt| rt.reference.as_ref())
            .map(|r| r.stats)
            .ok_or_else(|| "aucune image de référence calculée".to_owned())
    }
}
