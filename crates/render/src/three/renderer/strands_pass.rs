//! Phase 193 : cheveux et poils éclairés une seule fois par pixel. Les mèches rangent d'abord leur
//! direction et leur distance ; un triangle plein écran éclaire ensuite les pixels remplis. Une
//! mèche plus fine qu'un carré de quatre pixels ne fait plus éclairer le carré entier, et la
//! chevelure n'est dessinée qu'une fois au lieu de deux.

use super::*;

const WAYS_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const PLACE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const AHEAD_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;
const FORMATS: [wgpu::TextureFormat; 3] = [WAYS_FORMAT, PLACE_FORMAT, AHEAD_FORMAT];
const LIVING: [(&str, f64); 3] = [("LAYERS_AND_STYLE", 0.0), ("DETAIL", 1.0), ("LIVING", 1.0)];

struct StrandTargets {
    size: (u32, u32),
    views: [wgpu::TextureView; 3],
    /// Les mêmes images, à la place de celles d'un matériau.
    group: wgpu::BindGroup,
}

pub(super) struct StrandsPass {
    store: Later<RenderPipeline>,
    /// Ombres par cartes, puis par rayons.
    light: [Option<Later<RenderPipeline>>; 2],
    /// Matériau vide : la place existe dans le groupe, le shader ne la lit pas.
    material: wgpu::Buffer,
    targets: Option<StrandTargets>,
}

/// Mèches que cette passe sait dessiner ; les autres poils restent dans la passe de scène.
pub(super) fn strands_of(g: &DrawGroup, mesh: &GpuMesh) -> bool {
    mesh.hair
        && mesh.skin.is_some()
        && mesh.detail.is_some()
        && mesh.morph.is_none()
        && !(g.transparent || g.veil || g.layers_and_style || g.shader.is_some())
        && g.opaque
}

fn light_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
) -> Later<RenderPipeline> {
    let (device, layout, module) = (device.clone(), layout.clone(), module.clone());
    Later::new(move || {
        let options = wgpu::PipelineCompilationOptions {
            constants: &LIVING,
            ..Default::default()
        };
        let targets = scene_targets(None, SceneWrite::Surface);
        crate::three::pipelines::render(
            &device,
            &wgpu::RenderPipelineDescriptor {
                label: Some("se_render.strands_light"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs_strands_light"),
                    compilation_options: options.clone(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(false),
                    // Un objet dessiné devant après coup (foule, terrain) garde sa place.
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs_strands_light"),
                    compilation_options: options,
                    targets: &targets,
                }),
                multiview_mask: None,
                cache: None,
            },
        )
    })
}

impl StrandsPass {
    fn new(
        device: &wgpu::Device,
        scene: &wgpu::BindGroupLayout,
        module: &wgpu::ShaderModule,
    ) -> Self {
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.strands_layout"),
            bind_group_layouts: &[Some(scene)],
            immediate_size: 0,
        });
        let (own, module) = (device.clone(), module.clone());
        Self {
            store: Later::new(move || {
                make_pipeline(
                    &own,
                    "se_render.strands",
                    &layout,
                    (&module, "vs_detail_skinned"),
                    (true, 1),
                    Some(wgpu::FragmentState {
                        module: &module,
                        entry_point: Some("fs_strands"),
                        compilation_options: wgpu::PipelineCompilationOptions::default(),
                        targets: &FORMATS.map(|f| Some(f.into())),
                    }),
                    (wgpu::DepthBiasState::default(), true, None),
                )
            }),
            light: [None, None],
            material: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("se_render.strands_material"),
                size: std::mem::size_of::<MaterialUniform>() as u64,
                usage: wgpu::BufferUsages::UNIFORM,
                mapped_at_creation: false,
            }),
            targets: None,
        }
    }
}

impl Renderer3d {
    /// Prépare la passe des mèches ; `false` : les cheveux se dessinent dans la passe de scène.
    pub(super) fn prepare_strands(
        &mut self,
        device: &wgpu::Device,
        groups: &[DrawGroup],
        (size, msaa, depth_first): ((u32, u32), u32, bool),
        rays: bool,
    ) -> bool {
        // Avec plusieurs échantillons par pixel, chaque bord de mèche garde sa propre lumière.
        if msaa > 1 || !depth_first || !self.living_used {
            return false;
        }
        let shown = groups.iter().any(|g| {
            let model = self.models.get(g.model.0 as usize).filter(|m| m.living);
            model.is_some_and(|m| m.level(g.lod).iter().any(|mesh| strands_of(g, mesh)))
        });
        if !shown {
            return false;
        }
        let pass = self
            .strands
            .get_or_insert_with(|| StrandsPass::new(device, &self.scene_layout, &self.base_module));
        let rays = rays && self.rt.is_some();
        let light = pass.light[usize::from(rays)].get_or_insert_with(|| match &self.rt {
            Some(rt) if rays => light_pipeline(device, &rt.layouts.0, &rt.module),
            _ => light_pipeline(device, &self.pbr_layout, &self.base_module),
        });
        if !self.patient && !self.loading_frame && !(light.ready() && pass.store.ready()) {
            let mut jobs = Vec::new();
            pass.store.plan(&mut jobs);
            light.plan(&mut jobs);
            self.spare.first(jobs);
            return false;
        }
        if pass.targets.as_ref().is_none_or(|t| t.size != size) {
            let views = FORMATS.map(|format| {
                device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: Some("se_render.strands"),
                        size: wgpu::Extent3d {
                            width: size.0.max(1),
                            height: size.1.max(1),
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format,
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                            | wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                    })
                    .create_view(&wgpu::TextureViewDescriptor::default())
            });
            let image = |binding, view| wgpu::BindGroupEntry {
                binding,
                resource: wgpu::BindingResource::TextureView(view),
            };
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("se_render.strands_group"),
                layout: &self.material_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: pass.material.as_entire_binding(),
                    },
                    image(1, &views[0]),
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                    image(3, &views[1]),
                    image(4, &views[2]),
                    image(5, &self.white),
                ],
            });
            pass.targets = Some(StrandTargets { size, views, group });
        }
        true
    }

    /// Range les mèches visibles, après la profondeur des objets opaques.
    pub(super) fn store_strands(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        (groups, indirect): (&[DrawGroup], Option<&MainOcclusion>),
    ) {
        let (Some(strands), Some(depth)) = (&self.strands, &self.post.targets) else {
            return;
        };
        let Some(targets) = &strands.targets else {
            return;
        };
        let attachments = targets.views.each_ref().map(|view| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("se_render.strands"),
            color_attachments: &attachments,
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(strands.store.get());
        pass.set_bind_group(0, &self.groups.scene, &[slot_offset(MAIN_VIEW)]);
        pass.set_vertex_buffer(1, self.instances.slice(..));
        let mut compacted = false;
        for (index, g) in groups.iter().enumerate() {
            let Some(model) = self.models.get(g.model.0 as usize).filter(|m| m.living) else {
                continue;
            };
            let level = model.level(g.lod);
            if !level.iter().any(|mesh| strands_of(g, mesh)) {
                continue;
            }
            let sorted = self.group_source(&mut pass, (index, g), indirect, &mut compacted);
            for (mesh_index, mesh) in level.iter().enumerate() {
                let (true, Some(skin), Some(detail)) =
                    (strands_of(g, mesh), &mesh.skin, &mesh.detail)
                else {
                    continue;
                };
                pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                pass.set_vertex_buffer(2, skin.slice(..));
                pass.set_vertex_buffer(3, detail.slice(..));
                pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
                self.draw_mesh(&mut pass, g, sorted, (mesh_index, mesh.index_count));
            }
        }
    }

    /// Éclaire les pixels de cheveux rangés par [`Self::store_strands`], dans la passe de scène.
    pub(super) fn light_strands(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        rt_group: Option<&wgpu::BindGroup>,
    ) {
        let Some(strands) = &self.strands else {
            return;
        };
        let rt_group = rt_group.filter(|_| self.rt.is_some());
        let (Some(light), Some(targets)) = (
            &strands.light[usize::from(rt_group.is_some())],
            &strands.targets,
        ) else {
            return;
        };
        pass.set_pipeline(light.get());
        let scene = rt_group.unwrap_or(&self.groups.scene);
        pass.set_bind_group(0, scene, &[slot_offset(MAIN_VIEW)]);
        pass.set_bind_group(1, &targets.group, &[]);
        pass.draw(0..3, 0..1);
    }
}
