//! Rayons matériels : structure d'accélération et passes hybrides.

use super::*;
use crate::three::caustics::CausticScreen;
use crate::three::lamp::RayLamps;
use crate::three::lamp_grid::LampGrid;
use crate::three::pipelines::RenderPipeline;
use crate::three::raytrace::{
    DRAWN_LAMPS, GLASS_FORMAT, GlassMirror, HitMaterial, LightRequest, MAX_LAMPS, PathLight,
    ShadowMemory, SunMaps,
};
use crate::three::reference::fitted::Fit;
use crate::three::reference::hash_words;

/// Images entre deux calculs du ciel vu dans les reflets, quand il change.
const SKY_REFRESH: u32 = 16;

/// Phase 121 : tirages par pixel d'une capture en ultra, au moins.
const STILL_LIGHT_SAMPLES: u32 = 16;

/// Phase 73 : distance (m) jusqu'à laquelle les modèles Maille entrent dans les ombres, les
/// reflets et le path tracing par rayons.
pub(super) const MAILLE_RAY_DISTANCE: f32 = 150.0;
/// Bit qui distingue un modèle Maille d'un [`ModelId`] dans les structures de ray tracing.
pub(super) const MAILLE_RAY_KEY: u32 = 1 << 31;

/// Bit des feuilles découpées d'un modèle ([`Cutout`]), à part de ses maillages.
pub(super) const CUTOUT_RAY_KEY: u32 = 1 << 30;

/// Phase 73 : géométrie d'un modèle Maille pour le ray tracing (sommets, indices ; absente
/// sans RT) et sa couleur moyenne.
pub(super) struct MailleRays {
    pub(super) buffers: Option<(wgpu::Buffer, wgpu::Buffer)>,
    pub(super) color: [f32; 3],
}

/// Lit les réponses (`ShadowNote`) d'une image : voir [`Renderer3d::spared_shadow_rays`].
fn spared(notes: &[[u32; 2]]) -> [f32; 3] {
    let mut counts = [[0_u32; 2]; 3];
    for &[_, word] in notes.iter().filter(|[_, word]| *word != 0) {
        for (k, count) in counts.iter_mut().enumerate() {
            let searched = match k {
                0 => word & 3 != 3,
                _ => word >> (10 * k - 5) & 31 != 31,
            };
            count[0] += u32::from(searched);
            count[1] += u32::from(searched && word >> (28 + k) & 1 == 1);
        }
    }
    counts.map(|[searched, spared]| spared as f32 / searched.max(1) as f32)
}

/// Un maillage d'un objet, tel que les rayons le voient. `source` : rang de l'objet.
fn traced(instance: &ModelInstance, mesh: usize, look: &GpuMesh, source: u32) -> TraceInstance {
    let t = instance.tint;
    let surface = &look.surface;
    let over = instance.material.as_ref();
    let own = over.filter(|m| !m.keep_model_color);
    let base = own.map_or(look.base_color, |m| m.base_color);
    let (metallic, roughness) = own.map_or((surface.metallic, surface.roughness), |m| {
        (m.metallic, m.roughness)
    });
    let lamp = over.is_some_and(|m| m.lamp);
    let glow = over
        .filter(|m| m.keep_model_color)
        .map_or(1.0, |m| m.glow.max(0.0));
    let mut emission = over
        .and_then(|m| m.emitted(t))
        .unwrap_or_else(|| surface.emissive.map(|e| e * glow));
    if lamp {
        // Signe lu par `hybrid.wgsl` : surface d'une lampe.
        emission = emission.map(|e| -e.max(1e-6));
    }
    // Verre ou découpe : ceux du matériau posé sur l'objet, sinon ceux du modèle.
    let clear = own.or(look.glass.as_deref()).or(over);
    let through = clear.map_or_else(|| instance.let_through(), |m| m.let_through(t));
    let glass = (look.flat.zip(clear))
        .filter(|(_, m)| through.is_some() && m.shading == ShadingModel::Glass)
        .map(|(flat, m)| (flat, m.ior));
    TraceInstance {
        model: instance.model.0,
        mesh,
        transform: instance.transform,
        material: HitMaterial {
            color: std::array::from_fn(|c| base[c] * look.texture_color[c] * t[c]),
            metallic,
            emission,
            roughness,
            through: through.unwrap_or_default(),
            flags: glass.map_or(0, |(flat, ior)| flat.flags(ior)),
        },
        through: through.is_some(),
        cutout: false,
        lamp,
        source,
    }
}

/// Les feuilles découpées d'un objet. `None` si leur matière n'est pas celle du modèle, ou si l'objet
/// s'efface : ses feuilles entières laissent alors la bonne part de lumière.
fn traced_cutout(instance: &ModelInstance, model: &GpuModel) -> Option<TraceInstance> {
    let first = *model.cutout.as_ref()?.meshes.first()?;
    let over = instance.material.as_ref();
    if instance.tint[3] < 1.0 || over.is_some_and(|m| !m.keep_model_color || m.is_transparent()) {
        return None;
    }
    let mut whole = traced(instance, first, model.meshes.get(first)?, NO_SOURCE);
    whole.model |= CUTOUT_RAY_KEY;
    whole.mesh = 0;
    whole.material.through = [0.0; 3];
    whole.material.flags = 0;
    Some(TraceInstance {
        through: false,
        cutout: !whole.lamp,
        ..whole
    })
}

/// Phase 73 : occurrence d'un modèle Maille (maillage grossier).
fn traced_maille(model: u32, transform: Mat4, color: [f32; 3]) -> TraceInstance {
    TraceInstance {
        model: MAILLE_RAY_KEY | model,
        mesh: 0,
        transform,
        material: HitMaterial {
            color,
            metallic: 0.0,
            emission: [0.0; 3],
            roughness: 1.0,
            through: [0.0; 3],
            flags: 0,
        },
        through: false,
        cutout: false,
        lamp: false,
        source: NO_SOURCE,
    }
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
    pub(super) pipelines: PbrSets,
    /// Les mêmes, avec le soleil renvoyé par les vitres plates : ce code coûte du temps GPU même
    /// quand aucune vitre n'est là.
    pub(super) pane_pipelines: PbrSets,
    /// Phase 149 : path tracer de référence, créé à la première demande.
    pub(super) reference: Option<ReferenceTracer>,
    pub(super) programs: TracePrograms,
    /// Ciel vu par les rayons (référence et reflets).
    pub(super) sky: SkyTable,
    /// Phase 104 : reflets, AO, path tracing temps réel et débruitage.
    pub(super) hybrid: HybridTracer,
    /// Lampes utiles à chaque endroit de la scène, pour les rayons.
    pub(super) lamp_grid: LampGrid,
    /// Phase 121 : éclairage du préréglage ultra, créé à la première demande.
    pub(super) light: Option<PathLight>,
    /// Phase 212 : caustiques du temps réel, créées à la première qui se voit.
    pub(super) caustics: Option<CausticScreen>,
    /// Phase 104 : uniforme des ombres RT douces.
    pub(super) shadow_params: wgpu::Buffer,
    /// Réponses des rayons d'ombre gardées d'une image à l'autre, et leurs pipelines en place.
    pub(super) memory: ShadowMemory,
    pub(super) noted: bool,
    /// La carte graphique sait tenir cette mémoire.
    pub(super) can_note: bool,
    /// Phase 121 : reflets des vitres.
    pub(super) glass: GlassMirror,
    /// Dessin de la vitre la plus proche (statique, avec squelette).
    pub(super) glass_front: [RenderPipeline; 2],
}

impl RtState {
    /// Choisit les pipelines qui tiennent la mémoire des ombres, ou les autres.
    pub(super) fn note_shadows(&mut self, noted: bool) {
        if self.noted != noted {
            self.noted = noted;
            self.pipelines.clear();
            self.pane_pipelines.clear();
            self.memory.forget();
        }
    }

    /// Pipelines des matières, avec ou sans le soleil renvoyé par les vitres.
    pub(super) fn sets(&self, panes: bool) -> &PbrSets {
        if panes {
            &self.pane_pipelines
        } else {
            &self.pipelines
        }
    }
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
                    let (vertices, indices) = (proxy.vertices.len(), proxy.indices.len());
                    let whole = vec![(0, vertices as u32, indices as u32)];
                    rt.tracer.set_meshes(MAILLE_RAY_KEY | id.0, &[whole]);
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
        (path_tracing, keep_placed): (bool, bool),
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
            // Version de la BLAS des feuilles découpées.
            let mut cut = None;
            // Version et maillages de chaque BLAS.
            let mut groups: Vec<(u64, Vec<(usize, &GpuMesh)>)> = Vec::new();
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
                    groups.clear();
                    merged = false;
                    // L'image exacte lit chaque triangle du modèle : elle garde les siens.
                    cut = (tracer.group((instance.model.0 | CUTOUT_RAY_KEY, 0)))
                        .filter(|_| !path_tracing)
                        .map(|(_, version)| version);
                    if let Some(model) = models.get(instance.model.0 as usize) {
                        merged = model.merged;
                        groups.extend((0..model.meshes.len()).filter_map(|first| {
                            let (parts, version) = tracer.group((instance.model.0, first))?;
                            let parts = parts.filter_map(|i| Some((i, model.meshes.get(i)?)));
                            Some((version, parts.collect()))
                        }));
                    }
                }
                if !instance.transform.is_finite() {
                    continue;
                }
                // Un voile n'arrête aucun rayon, sauf quand l'image vient d'eux.
                if !path_tracing
                    && (instance.material.as_ref()).is_some_and(MaterialOverride::is_veil)
                {
                    continue;
                }
                let model = models.get(instance.model.0 as usize);
                let leaves =
                    (cut.zip(model)).and_then(|(v, m)| Some((v, m, traced_cutout(instance, m)?)));
                if let Some((version, _, leaves)) = &leaves {
                    list.push(leaves.key(k as u32, merged, *version));
                }
                let replaced =
                    (leaves.and_then(|(_, m, _)| m.cutout.as_ref())).map_or(&[][..], |c| &c.meshes);
                for (version, parts) in &groups {
                    if parts.iter().any(|(mesh, _)| replaced.contains(mesh)) {
                        continue;
                    }
                    // Une seule clé pour la BLAS, celle de son premier maillage : elle change avec
                    // le matériau de chacun.
                    let keys = parts.iter().map(|(mesh, look)| {
                        traced(instance, *mesh, look, k as u32).key(k as u32, merged, *version)
                    });
                    list.extend(keys.reduce(|a, b| a.with(&b)));
                }
            }
            list
        })
        .concat();
        // Phase 73 : occurrences Maille proches de la caméra (maillage grossier).
        let near = self.maille.near().0;
        for (rank, near) in near.iter().enumerate() {
            let Some(rays) = self.maille_proxies.get(&near.model) else {
                continue;
            };
            let model = MAILLE_RAY_KEY | near.model;
            let Some((_, version)) = tracer
                .group((model, 0))
                .filter(|_| near.transform.is_finite())
            else {
                continue;
            };
            let whole = traced_maille(near.model, near.transform, rays.color);
            list.push(whole.key(rank as u32, false, version));
        }
        let proxies = &self.maille_proxies;
        let stride = std::mem::size_of::<Vertex3d>() as u64;
        rt.tracer.build(
            gpu,
            encoder,
            &list,
            (
                |key, mesh| {
                    if key.model & MAILLE_RAY_KEY != 0 {
                        let near = near.get(key.rank as usize)?;
                        let color = proxies.get(&near.model)?.color;
                        return Some(traced_maille(near.model, near.transform, color));
                    }
                    let instance = instances.get(key.rank as usize)?;
                    if key.model & CUTOUT_RAY_KEY != 0 {
                        let model = models.get((key.model & !CUTOUT_RAY_KEY) as usize)?;
                        return traced_cutout(instance, model);
                    }
                    let look = models.get(key.model as usize)?.meshes.get(mesh)?;
                    Some(traced(instance, mesh, look, key.rank))
                },
                |key| {
                    if key.model & MAILLE_RAY_KEY != 0 {
                        return None;
                    }
                    // Une forme qui change peut sortir de sa boîte.
                    let model = (models.get((key.model & !CUTOUT_RAY_KEY) as usize))
                        .filter(|m| !m.reshaped && !m.is_animated())
                        .filter(|m| m.morph_names.is_empty())?;
                    let (lo, hi) = model.bounds;
                    let instance = instances.get(key.rank as usize)?;
                    (lo.cmple(hi).all()).then(|| world_box(&instance.transform, (lo, hi)))
                },
                |m, i| {
                    if m & MAILLE_RAY_KEY != 0 {
                        let (vertices, indices) =
                            proxies.get(&(m & !MAILLE_RAY_KEY))?.buffers.as_ref()?;
                        return Some((vertices.slice(..), indices.slice(..), stride));
                    }
                    if m & CUTOUT_RAY_KEY != 0 {
                        let cut = (models.get((m & !CUTOUT_RAY_KEY) as usize))?;
                        let cut = cut.cutout.as_ref()?;
                        let size = std::mem::size_of::<Vec3>() as u64;
                        return Some((cut.vertices.slice(..), cut.indices.slice(..), size));
                    }
                    let mesh = models.get(m as usize)?.meshes.get(i)?;
                    Some((mesh.vertices.all(), mesh.indices.all(), stride))
                },
            ),
            path_tracing || keep_placed,
        );
        Some(())
    }

    /// Groupe 0 des pipelines à ombres RT (liaisons de la scène + TLAS).
    pub(super) fn rt_scene_group(&mut self, gpu: &GpuContext) -> Option<wgpu::BindGroup> {
        let notes = (self.rt.as_mut()).map(|rt| rt.memory.binding(&gpu.device).clone())?;
        let rt = self.rt.as_ref()?;
        let (tlas, materials) = rt.tracer.scene()?;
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
        entries.push(wgpu::BindGroupEntry {
            binding: RT_MATERIALS_BINDING,
            resource: materials.as_entire_binding(),
        });
        entries.push(wgpu::BindGroupEntry {
            binding: RT_GLASS_BINDING,
            resource: wgpu::BindingResource::TextureView(rt.glass.seen()),
        });
        entries.push(wgpu::BindGroupEntry {
            binding: RT_SHADOW_NOTES_BINDING,
            resource: notes.as_entire_binding(),
        });
        Some(gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.scene3d_rt_group"),
            layout: &rt.scene_layout,
            entries: &entries,
        }))
    }

    /// Phase 121 : reflets des vitres. Dessine la plus proche de chaque pixel, puis trace un rayon
    /// par pixel de verre ; à appeler quand la scène opaque est finie, avant de dessiner le verre.
    pub(super) fn trace_glass(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        groups: &[DrawGroup],
        f: &RtFrame,
        frame: &Frame3d<'_>,
    ) {
        self.draw_glass_front(encoder, groups);
        let (Some(rt), Some(g)) = (self.rt.as_mut(), self.post.gbuffer()) else {
            return;
        };
        if frame.sky.is_some() {
            let every = if frame.continuous { SKY_REFRESH } else { 0 };
            let sky = (self.nature.uniform(), self.nature.sky_key());
            rt.sky
                .update(gpu, encoder, sky, (self.post.frame_index(), every));
        }
        let Some((tlas, materials)) = rt.tracer.scene() else {
            return;
        };
        let lamps = near_lamps(frame, f.camera, &self.light_profiles, &mut rt.lamp_grid);
        let scene = RayScene {
            tlas,
            materials,
            sky: &rt.sky.buffer,
            lamps: &lamps,
            lueur: self.lueur.bindings(),
        };
        let rays = if frame.continuous { 1 } else { 8 };
        rt.hybrid
            .run_glass(gpu, encoder, &scene, &g, f, &rt.glass, rays);
    }

    /// Profondeur, normale et rugosité de la vitre la plus proche.
    fn draw_glass_front(&self, encoder: &mut wgpu::CommandEncoder, groups: &[DrawGroup]) {
        let Some(rt) = &self.rt else {
            return;
        };
        let Some([depth, normal, _]) = rt.glass.views() else {
            return;
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("se_render.glass_front"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: normal,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, &self.groups.scene, &[slot_offset(MAIN_VIEW)]);
        pass.set_vertex_buffer(1, self.instances.slice(..));
        let mut compacted = false;
        for (index, g) in groups.iter().enumerate().filter(|(_, g)| self.mirrors(g)) {
            let Some(model) = self.models.get(g.model.0 as usize) else {
                continue;
            };
            let sorted = self.group_source(&mut pass, (index, g), None, &mut compacted);
            for (mesh_index, mesh) in model.level(g.lod).iter().enumerate() {
                if !g.transparent && !mesh.see_through {
                    continue;
                }
                let Some(material) = model.materials.get(mesh.material) else {
                    continue;
                };
                if let Some(skin) = &mesh.skin {
                    pass.set_vertex_buffer(2, skin.slice(..));
                }
                pass.set_pipeline(&rt.glass_front[usize::from(mesh.skin.is_some())]);
                pass.set_bind_group(1, material, &[]);
                pass.set_vertex_buffer(0, mesh.vertices.all());
                pass.set_index_buffer(mesh.indices.all(), wgpu::IndexFormat::Uint32);
                self.draw_mesh(&mut pass, g, sorted, (mesh_index, mesh.index_count));
            }
        }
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
        let (Some(rt), Some(g)) = (self.rt.as_mut(), self.post.gbuffer()) else {
            return (None, false);
        };
        let Some(scene) = rt.tracer.scene() else {
            return (None, false);
        };
        // Capture (image unique) : plus de rayons d'un coup, faute d'historique.
        let capture = !frame.continuous;
        if path {
            let req = PathRequest {
                bounces: rts.path_bounces,
                max_samples: rts.path_max_samples,
                denoise: rts.denoise,
                samples_per_frame: if capture { reference_batch(g.size) } else { 1 },
                // En temps réel, un échantillon très lumineux isolé reste visible longtemps :
                // il est borné. L'image de référence ne l'est jamais.
                clamp: if capture { 0.0 } else { 64.0 },
                keep: self.reference_hold,
                lens: f.lens,
            };
            let Some(reference) = rt.reference.as_ref() else {
                return (None, false);
            };
            let done = rt
                .hybrid
                .run_path(gpu, encoder, (scene.0, reference), &g, f, &req, g.hdr);
            return (None, done);
        }
        if !hybrid {
            return (None, false);
        }
        let mut req = HybridRequest {
            reflections: rts.reflections,
            ao: rts.ao,
            bounce: rts.bounce_light,
            half_resolution: rts.half_resolution,
            smooth_only: false,
            denoise: rts.denoise,
            ao_radius: rts.ao_radius,
            ao_samples: rts.ao_samples,
            reflection_roughness: rts.reflection_roughness,
            rays_multiplier: if capture { 32 } else { 1 },
        };
        if frame.sky.is_some() {
            // Des nuages qui avancent : la table suit de temps en temps.
            let every = if capture { 0 } else { SKY_REFRESH };
            let sky = (self.nature.uniform(), self.nature.sky_key());
            rt.sky
                .update(gpu, encoder, sky, (self.post.frame_index(), every));
            self.timer.mark(encoder, "rayons : ciel");
        }
        let lamps = near_lamps(frame, f.camera, &self.light_profiles, &mut rt.lamp_grid);
        if lamps.count > DRAWN_LAMPS {
            // Chaque rayon trouve maintenant une lampe utile : la moitié donne moins de grain que
            // tous n'en donnaient avant la grille, et paie les rayons d'ombre en plus.
            req.ao_samples = req.ao_samples.div_ceil(2);
        }
        let scene = RayScene {
            tlas: scene.0,
            materials: scene.1,
            sky: &rt.sky.buffer,
            lamps: &lamps,
            lueur: self.lueur.bindings(),
        };
        let out = rt
            .hybrid
            .run_hybrid(gpu, encoder, &scene, &g, f, &req, &mut self.timer);
        (out, false)
    }

    /// Phase 151 : `frame` ne montre que des modèles ordinaires, sans rien que l'éclairage par
    /// rayons laisserait à la scène tramée ou qui en lirait la lumière (fumée, eau, particules).
    pub(super) fn only_known_surfaces(&self, frame: &Frame3d<'_>) -> bool {
        frame.crowd.is_empty()
            && frame.swarms.is_empty()
            && frame.grass.is_empty()
            && frame.water.is_empty()
            && frame.tanks.is_empty()
            && frame.particles.is_empty()
            && frame.volumes.is_empty()
            && frame.decals.is_empty()
            && self.maille.is_empty()
            && self.massive.is_empty()
    }

    /// Phase 121 : éclairage complet par rayons, posé dans l'image de la scène. `None` : rien n'a
    /// été éclairé ; sinon, vrai si le programme était taillé pour la scène (phase 173).
    pub(super) fn run_path_light(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        rts: &crate::three::post::RayTracingSettings,
        f: &RtFrame,
        steady_view_proj: Mat4,
        capture: bool,
    ) -> Option<bool> {
        let rt = self.rt.as_mut()?;
        let (Some(reference), Some(tlas), Some(g)) =
            (rt.reference.as_mut(), rt.tracer.tlas(), self.post.gbuffer())
        else {
            return None;
        };
        let motion = &self.post.motion;
        let velocity = self
            .post
            .velocity_target(motion.current)
            .filter(|_| motion.live[motion.current])
            .map(|(view, _)| view);
        let light = rt
            .light
            .get_or_insert_with(|| PathLight::new(&gpu.device, rt.programs.filters.clone()));
        let samples = if capture {
            reference_batch(g.size).max(STILL_LIGHT_SAMPLES)
        } else {
            1
        };
        let request = LightRequest {
            bounces: rts.path_bounces,
            samples,
            denoise: rts.denoise,
            stratified: rts.path_stratified,
            adaptive: rts.path_adaptive,
            cached: rts.path_cache,
            reuse: rts.path_reuse,
            guided: rts.path_guided,
            aimed: rts.path_aimed,
            fit: match (rts.path_fitted && !capture, self.patient) {
                (true, false) => Fit::WhenReady,
                (true, true) if self.fit_light_now => Fit::Now,
                _ => Fit::No,
            },
            still: capture,
            steady_view_proj,
        };
        let mut jobs = Vec::new();
        let fitted = light.run(
            gpu,
            (encoder, &mut self.timer),
            (tlas, reference),
            (g.depth, g.specular, g.size),
            velocity,
            f,
            &request,
            &mut jobs,
        );
        if !jobs.is_empty() {
            self.spare.run(jobs, false);
        }
        let (Some(attachments), Some(targets), Some(light)) = (
            self.scene_attachments(None, true),
            self.post.targets.as_ref(),
            self.rt.as_ref().and_then(|rt| rt.light.as_ref()),
        ) else {
            return None;
        };
        let sun = SunMaps {
            lights: &self.lights_buffer,
            map: &self.sun_shadows.view,
            sampler: &self.shadow_sampler,
        };
        let depth = &targets.depth;
        light.compose(gpu, encoder, &attachments, depth, rts.denoise, &sun);
        Some(fitted)
    }

    /// Images de suite où rien ne change du tout, sur les `frames` où ni la vue ni la scène des
    /// rayons n'ont changé. Les rayons ignorent les corps animés, les foules, la fumée, les
    /// plantes et les vagues : sans cette vérification, l'anticrénelage faisait la moyenne d'une
    /// vue qu'il croyait posée, et un corps en marche y restait en images fantômes.
    pub(super) fn settled_whole(&mut self, frame: &Frame3d<'_>, frames: u32) -> u32 {
        if frames == 0 {
            self.unseen = None;
            return 0;
        }
        let key = self.unseen_key(frame);
        let alike = match self.unseen {
            Some((before, n)) if before == key => n.saturating_add(1),
            _ => 0,
        };
        self.unseen = Some((key, alike));
        frames.min(alike)
    }

    /// Empreinte de ce qui se dessine sans que les rayons le voient.
    fn unseen_key(&self, frame: &Frame3d<'_>) -> u64 {
        fn part<T>(all: &[T], [start, count]: [u32; 2]) -> &[T] {
            let start = start as usize;
            all.get(start..start + count as usize).unwrap_or_default()
        }
        let mut key = 0xcbf2_9ce4_8422_2325;
        let mut flows = !frame.particles.is_empty()
            || !frame.volumes.is_empty()
            || !frame.water.is_empty()
            || !frame.tanks.is_empty()
            || !frame.panels.is_empty()
            || !frame.swarms.is_empty()
            || self.grains.is_some()
            || self.rubble.is_some();
        if let Some(sky) = &frame.sky {
            let plants =
                !frame.grass.is_empty() || !self.massive.is_empty() || self.maille.has_foliage();
            let wind = sky.wind != glam::Vec2::ZERO || frame.wind_map.is_some();
            flows |= sky.precipitation > 0.0 || sky.rain_rate > 0.0 || (plants && wind);
        }
        for i in frame.instances {
            let model = self.models.get(i.model.0 as usize);
            let Some(model) = model.filter(|m| m.is_animated() || i.morph_weights.is_some()) else {
                continue;
            };
            flows |= model.live;
            key = hash_words(key, bytemuck::bytes_of(&i.transform));
            if let Some(joints) = i.joints {
                key = hash_words(key, bytemuck::cast_slice(part(frame.joint_palette, joints)));
            } else if let Some(pose) = i.pose {
                let clip = pose.clip.map_or(u32::MAX, |c| c as u32);
                key = hash_words(key, bytemuck::cast_slice(&[clip, pose.time.to_bits()]));
            }
            if let Some(weights) = i.morph_weights {
                key = hash_words(
                    key,
                    bytemuck::cast_slice(part(frame.morph_weights, weights)),
                );
            }
            if let Some(f) = i.flesh {
                let cells = part(frame.flesh, [f.start, f.count]);
                key = hash_words(key, bytemuck::cast_slice(cells));
            }
        }
        for agent in frame.crowd {
            let clip = agent.clip.map_or(u32::MAX, |c| c as u32);
            key = hash_words(key, bytemuck::bytes_of(&agent.transform));
            key = hash_words(key, bytemuck::cast_slice(&[clip, agent.time.to_bits()]));
        }
        if flows {
            key = hash_words(key, bytemuck::bytes_of(&frame.time));
        }
        key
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
            bounce_light: hybrid.is_some_and(|h| h.bounce.is_some()),
            // Noté par `draw_frame`, qui sait si l'éclairage a été posé.
            path_lighting: false,
            path_fitted: false,
            shadow_memory: false,
            caustics: false,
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

    /// Part des pixels à qui la mémoire des ombres a épargné leurs rayons à la dernière image, parmi
    /// ceux qui en cherchaient : soleil, puis première et deuxième lampe. Attend la carte graphique :
    /// pour les tests et les bancs.
    #[must_use]
    pub fn spared_shadow_rays(&self, gpu: &GpuContext) -> Option<[f32; 3]> {
        let (notes, start, size) = self.rt.as_ref()?.memory.last()?;
        let words = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.shadow_memory_read"),
            size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(notes, start, &words, 0, size);
        gpu.queue.submit([encoder.finish()]);
        words.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
        let data = words.slice(..).get_mapped_range().ok()?;
        Some(spared(bytemuck::cast_slice(&data)))
    }

    /// Phase 24 : vrai si la dernière image a utilisé les ombres ray tracées.
    #[must_use]
    pub fn ray_traced_last_frame(&self) -> bool {
        self.rt_used
    }
}

/// Lampes vues par les rayons : les plus proches de la caméra, toujours dans l'ordre de la scène
/// (la grille reste bonne tant qu'elles ne changent pas).
fn near_lamps(
    frame: &Frame3d<'_>,
    camera: Vec3,
    profiles: &[LightProfile],
    grid: &mut LampGrid,
) -> RayLamps {
    let mut near: Vec<(usize, &PointLight)> = frame
        .point_lights
        .iter()
        .enumerate()
        .filter(|(_, p)| p.intensity > 0.0 && p.range > 0.0 && p.position.is_finite())
        .collect();
    if near.len() > MAX_LAMPS {
        let away = |p: &PointLight| p.position.distance(camera) - p.range;
        near.select_nth_unstable_by(MAX_LAMPS, |a, b| {
            away(a.1).total_cmp(&away(b.1)).then(a.0.cmp(&b.0))
        });
        near.truncate(MAX_LAMPS);
        near.sort_unstable_by_key(|(i, _)| *i);
    }
    let near: Vec<&PointLight> = near.into_iter().map(|(_, p)| p).collect();
    RayLamps::new(near.iter().copied(), profiles).with_grid(&near, grid)
}

/// Pipelines qui dessinent la vitre la plus proche (statique, avec squelette).
pub(super) fn glass_front_pipelines(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
) -> [RenderPipeline; 2] {
    [("vs_main", false), ("vs_skinned", true)].map(|(vs, skinned)| {
        make_pipeline(
            device,
            "se_render.glass_front",
            layout,
            (shader, vs),
            (skinned, 1),
            Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some("fs_glass_front"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(GLASS_FORMAT.into())],
            }),
            (wgpu::DepthBiasState::default(), true, None),
        )
    })
}
