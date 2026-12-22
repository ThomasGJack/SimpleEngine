//! Rayons matériels : structure d'accélération et passes hybrides.

use super::*;

/// Phase 73 : distance (m) jusqu'à laquelle les modèles Maille entrent dans les ombres, les
/// reflets et le path tracing par rayons.
pub(super) const MAILLE_RAY_DISTANCE: f32 = 150.0;
/// Bit qui distingue un modèle Maille d'un [`ModelId`] dans les structures de ray tracing.
pub(super) const MAILLE_RAY_KEY: u32 = 1 << 31;

/// Phase 73 : géométrie d'un modèle Maille pour le ray tracing (sommets, indices ; absente
/// sans RT) et sa couleur moyenne.
pub(super) struct MailleRays {
    pub(super) buffers: Option<(wgpu::Buffer, wgpu::Buffer)>,
    pub(super) color: [f32; 3],
}

/// Ray tracing matériel : structures d'accélération, pipelines PBR à ombres RT (par nombre
/// d'échantillons MSAA), path tracer.
pub(super) struct RtState {
    pub(super) tracer: RayTracer,
    pub(super) scene_layout: wgpu::BindGroupLayout,
    pub(super) module: wgpu::ShaderModule,
    pub(super) layouts: (
        wgpu::PipelineLayout,
        wgpu::PipelineLayout,
        wgpu::PipelineLayout,
    ),
    pub(super) pipelines: Vec<(u32, PbrSet)>,
    /// Phase 149 : path tracer de référence, créé à la première demande.
    pub(super) reference: Option<ReferenceTracer>,
    /// Phase 104 : reflets, AO, path tracing temps réel et débruitage.
    pub(super) hybrid: HybridTracer,
    /// Phase 104 : uniforme des ombres RT douces.
    pub(super) shadow_params: wgpu::Buffer,
}

impl Renderer3d {
    /// Phase 73 : prépare le double (champ de Lueur, BLAS) des nouveaux modèles Maille et
    /// oublie celui des modèles retirés.
    pub(super) fn sync_maille_proxies(&mut self, gpu: &GpuContext) {
        let ids = self.maille.model_ids();
        let removed: Vec<u32> = self
            .maille_proxies
            .keys()
            .copied()
            .filter(|id| !ids.contains(&MailleModelId(*id)))
            .collect();
        for id in removed {
            self.maille_proxies.remove(&id);
            self.lueur.set_maille_field(id, None);
            if let Some(rt) = self.rt.as_mut() {
                rt.tracer.remove_mesh((MAILLE_RAY_KEY | id, 0));
            }
        }
        for id in ids {
            if self.maille_proxies.contains_key(&id.0) {
                continue;
            }
            let Some((mesh, foliage)) = self.maille.source(id) else {
                continue;
            };
            let proxy = mesh.proxy(foliage);
            self.lueur.set_maille_field(id.0, proxy.field);
            let buffers = self
                .rt
                .as_mut()
                .filter(|_| !proxy.indices.is_empty())
                .map(|rt| {
                    rt.tracer.add_mesh(
                        &gpu.device,
                        (MAILLE_RAY_KEY | id.0, 0),
                        proxy.vertices.len() as u32,
                        proxy.indices.len() as u32,
                    );
                    let init = |label: &str, contents: &[u8]| {
                        gpu.device
                            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                                label: Some(label),
                                contents,
                                usage: wgpu::BufferUsages::BLAS_INPUT
                                    | wgpu::BufferUsages::COPY_SRC,
                            })
                    };
                    (
                        init(
                            "se_render.maille_ray_vertices",
                            bytemuck::cast_slice(&proxy.vertices),
                        ),
                        init(
                            "se_render.maille_ray_indices",
                            bytemuck::cast_slice(&proxy.indices),
                        ),
                    )
                });
            self.maille_proxies.insert(
                id.0,
                MailleRays {
                    buffers,
                    color: proxy.color,
                },
            );
        }
    }

    /// Construit les BLAS en attente et la TLAS des `instances` ; `None` sans ray tracing.
    pub(super) fn build_tlas(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        instances: &[&ModelInstance],
        spheres: &[Sphere],
        reach: Option<(Vec3, Vec3)>,
        path_tracing: bool,
    ) -> Option<()> {
        let rt = self.rt.as_mut()?;
        let models = &self.models;
        // Phase 105 : pendant la fusion du décor lointain, les objets en attente entrent
        // dans la TLAS avec leur carré fusionné, pas un par un. Le path tracing dessine la scène
        // avec ces rayons : rien n'y manque.
        let pending = (!path_tracing
            && instances.len() > hlod::DEFER_RAYS_ABOVE
            && !self.hlod.pending.is_empty())
        .then_some(&self.hlod.pending);
        let tracer = &rt.tracer;
        // Phase 105 : un bloc par fil sur les grosses scènes, dans l'ordre.
        let mut list = par_chunks(instances, |part, start| {
            let mut list = Vec::new();
            // Les instances se suivent par modèle : ses maillages (numéro, couleur, version de
            // la BLAS) ne sont cherchés qu'une fois par suite.
            let mut current = None;
            let mut merged = false;
            let mut meshes: Vec<(usize, [f32; 4], u64)> = Vec::new();
            for (k, instance) in part.iter().enumerate() {
                let k = start + k;
                if let (Some((lo, hi)), Some(s)) = (reach, spheres.get(k))
                    && s.radius >= 0.0
                    && s.center.clamp(lo, hi).distance_squared(s.center) > s.radius * s.radius
                {
                    continue;
                }
                if let (Some(pending), Some(s)) = (pending, spheres.get(k))
                    && pending.contains(hlod::hlod_cell(s.center))
                {
                    continue;
                }
                if current != Some(instance.model) {
                    current = Some(instance.model);
                    meshes.clear();
                    merged = false;
                    if let Some(model) = models.get(instance.model.0 as usize) {
                        merged = model.merged;
                        meshes.extend(model.meshes.iter().enumerate().filter_map(|(index, m)| {
                            let version = tracer.mesh_version((instance.model.0, index))?;
                            Some((index, m.base_color, version))
                        }));
                    }
                }
                if !instance.transform.is_finite() {
                    continue;
                }
                for &(mesh, base_color, version) in &meshes {
                    let base = instance
                        .material
                        .as_ref()
                        .map_or(base_color, |m| m.base_color);
                    let t = instance.tint;
                    list.push(
                        TraceInstance {
                            model: instance.model.0,
                            mesh,
                            transform: instance.transform,
                            color: [base[0] * t[0], base[1] * t[1], base[2] * t[2], 1.0],
                            transparent: instance
                                .material
                                .as_ref()
                                .is_some_and(MaterialOverride::is_transparent),
                            merged,
                            source: k as u32,
                            hash: 0,
                        }
                        .hashed(version),
                    );
                }
            }
            list
        })
        .concat();
        // Phase 73 : occurrences Maille proches de la caméra (maillage grossier).
        for near in self.maille.near().0 {
            let Some(rays) = self.maille_proxies.get(&near.model) else {
                continue;
            };
            let model = MAILLE_RAY_KEY | near.model;
            let Some(version) = tracer
                .mesh_version((model, 0))
                .filter(|_| near.transform.is_finite())
            else {
                continue;
            };
            let [r, g, b] = rays.color;
            list.push(
                TraceInstance {
                    model,
                    mesh: 0,
                    transform: near.transform,
                    color: [r, g, b, 1.0],
                    transparent: false,
                    merged: false,
                    source: NO_SOURCE,
                    hash: 0,
                }
                .hashed(version),
            );
        }
        let proxies = &self.maille_proxies;
        rt.tracer.build(
            &gpu.device,
            encoder,
            &list,
            |m, i| {
                if m & MAILLE_RAY_KEY != 0 {
                    let (vertices, indices) =
                        proxies.get(&(m & !MAILLE_RAY_KEY))?.buffers.as_ref()?;
                    return Some((vertices, indices));
                }
                let mesh = models.get(m as usize)?.meshes.get(i)?;
                Some((&mesh.vertices, &mesh.indices))
            },
            std::mem::size_of::<Vertex3d>() as u64,
            path_tracing,
        );
        Some(())
    }

    /// Groupe 0 des pipelines à ombres RT (liaisons de la scène + TLAS).
    pub(super) fn rt_scene_group(&self, gpu: &GpuContext) -> Option<wgpu::BindGroup> {
        let rt = self.rt.as_ref()?;
        let tlas = rt.tracer.tlas()?;
        let inputs = self.group_inputs();
        let mut entries = scene_group_entries(&inputs, inputs.env);
        entries.push(wgpu::BindGroupEntry {
            binding: RT_TLAS_BINDING,
            resource: wgpu::BindingResource::AccelerationStructure(tlas.still),
        });
        entries.push(wgpu::BindGroupEntry {
            binding: RT_TLAS_MOVING_BINDING,
            resource: wgpu::BindingResource::AccelerationStructure(tlas.moving),
        });
        entries.push(wgpu::BindGroupEntry {
            binding: RT_SHADOW_PARAMS_BINDING,
            resource: rt.shadow_params.as_entire_binding(),
        });
        Some(gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.scene3d_rt_group"),
            layout: &rt.scene_layout,
            entries: &entries,
        }))
    }

    /// Phase 104 : passe hybride (reflets, AO) ou path tracing temps réel de l'image.
    pub(super) fn run_ray_traced(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        rts: &crate::three::post::RayTracingSettings,
        f: &RtFrame,
        (hybrid, path): (bool, bool),
        frame: &Frame3d<'_>,
    ) -> (Option<HybridOutput>, bool) {
        let (Some(rt), Some((depth, normal, hdr, size))) = (self.rt.as_mut(), self.post.gbuffer())
        else {
            return (None, false);
        };
        let Some(tlas) = rt.tracer.tlas() else {
            return (None, false);
        };
        let g = GBuffer {
            depth,
            normal,
            hdr,
            size,
        };
        // Capture (image unique) : plus de rayons d'un coup, faute d'historique.
        let capture = !frame.continuous;
        if path {
            let req = PathRequest {
                bounces: rts.path_bounces,
                max_samples: rts.path_max_samples,
                denoise: rts.denoise,
                samples_per_frame: if capture { reference_batch(size) } else { 1 },
                // En temps réel, un échantillon très lumineux isolé reste visible longtemps :
                // il est borné. L'image de référence ne l'est jamais.
                clamp: if capture { 0.0 } else { 64.0 },
                keep: self.reference_hold,
            };
            let Some(reference) = rt.reference.as_ref() else {
                return (None, false);
            };
            let done = rt
                .hybrid
                .run_path(gpu, encoder, (tlas, reference), &g, f, &req, hdr);
            return (None, done);
        }
        if !hybrid {
            return (None, false);
        }
        let req = HybridRequest {
            reflections: rts.reflections,
            ao: rts.ao,
            half_resolution: rts.half_resolution,
            denoise: rts.denoise,
            ao_radius: rts.ao_radius,
            ao_samples: rts.ao_samples,
            reflection_roughness: rts.reflection_roughness,
            rays_multiplier: if capture { 8 } else { 1 },
        };
        let out = rt
            .hybrid
            .run_hybrid(gpu, encoder, (tlas, &rt.tracer.colors), &g, f, &req);
        (out, false)
    }

    /// Phase 104 : ce que le ray tracing a fait à cette image, et les replis utilisés.
    pub(super) fn ray_tracing_report(
        &self,
        gpu: &GpuContext,
        settings: &PostSettings,
        (shadows, hybrid, path): (bool, Option<&HybridOutput>, bool),
        sun_shadows: bool,
    ) -> RayTracingStats {
        let support = gpu.ray_tracing();
        let rts = &settings.ray_tracing;
        let mut fallbacks = Vec::new();
        let status = if !support.ray_query {
            if rts.enabled {
                fallbacks.push(
                    "ombres : carte d'ombre ; reflets : SSR + sonde ; occlusion : SSAO".to_owned(),
                );
            }
            format!("repli sans ray tracing : {}", support.reason)
        } else if !rts.enabled {
            "ray tracing disponible mais coupé par le réglage (préréglages haut et ultra l'activent)"
                .to_owned()
        } else {
            if rts.path_tracing && !path {
                fallbacks.push(format!(
                    "path tracing : {}",
                    self.reference_error.as_deref().unwrap_or("scène vide")
                ));
            }
            if rts.shadows && !sun_shadows {
                fallbacks.push("ombres : pas de soleil ombré dans la scène".to_owned());
            }
            "ray tracing matériel actif".to_owned()
        };
        let (instances, rebuilds, path_samples, vertex_return) =
            self.rt.as_ref().map_or((0, [0; 2], 0, false), |rt| {
                (
                    rt.tracer.instance_count,
                    rt.tracer.rebuilds(),
                    rt.hybrid.path_samples(),
                    rt.hybrid.vertex_return(),
                )
            });
        RayTracingStats {
            supported: support.ray_query,
            vertex_return,
            status,
            shadows,
            reflections: hybrid.is_some_and(|h| h.reflections.is_some()),
            ao: hybrid.is_some_and(|h| h.ao.is_some()),
            path_tracing: path,
            denoise: (hybrid.is_some() || path) && rts.denoise,
            trace_size: match (hybrid, path) {
                (Some(h), _) => {
                    let s = self.post.internal_size();
                    if h.half {
                        [s.0.div_ceil(2), s.1.div_ceil(2)]
                    } else {
                        [s.0, s.1]
                    }
                }
                (None, true) => {
                    let s = self.post.internal_size();
                    [s.0, s.1]
                }
                _ => [0, 0],
            },
            instances,
            rebuilds,
            path_samples: if path { path_samples } else { 0 },
            fallbacks,
        }
    }

    /// Phase 104 : état du ray tracing après la dernière image (outil MCP `get_ray_tracing`).
    #[must_use]
    pub fn ray_tracing_stats(&self) -> &RayTracingStats {
        &self.rt_stats
    }

    /// Phase 24 : vrai si la dernière image a utilisé les ombres ray tracées.
    #[must_use]
    pub fn ray_traced_last_frame(&self) -> bool {
        self.rt_used
    }
}
