//! Phase 193 : étalement de la lumière sous la peau des visages proches. La passe n'existe que
//! quand un visage est assez près pour que cela se voie.

use super::*;

/// Lumière entrée dans la peau, et part qui en ressort vers l'œil.
const LIGHT_FORMAT: wgpu::TextureFormat = HDR_FORMAT;
const SHARE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgb10a2Unorm;

/// Coût des six cibles de [`SkinWay::Together`], en octets par pixel.
const TOGETHER_BYTES: u32 = 48;

/// Façon de noter la lumière entrée dans la peau proche.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SkinWay {
    /// En même temps que la surface : la passe de scène laisse cette peau de côté.
    Together,
    /// La peau est redessinée après la passe de scène.
    After,
}

/// Peau que [`SkinWay::Together`] sait dessiner.
pub(super) fn skin_of(g: &DrawGroup, mesh: &GpuMesh) -> bool {
    mesh.skin_deep
        && mesh.detail.is_some()
        && !mesh.see_through
        && g.opaque
        && !(g.transparent || g.veil || g.outline || g.layers_and_style || g.shader.is_some())
}

/// Pipelines de `fs_skin` ou `fs_skin_light` : statique, avec os, blend shapes, os et blend shapes.
type LightSet = [Later<RenderPipeline>; 4];

pub(super) struct SkinPass {
    /// Par [`SkinWay`], puis ombres par cartes et par rayons.
    light: [[Option<LightSet>; 2]; 2],
    spread: Later<RenderPipeline>,
    layout: wgpu::BindGroupLayout,
    params: wgpu::Buffer,
    targets: Option<((u32, u32), [wgpu::TextureView; 2])>,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ParamsRaw {
    view_proj: [[f32; 4]; 4],
    inv_view_proj: [[f32; 4]; 4],
    spread: [f32; 4],
}

fn light_set(
    device: &wgpu::Device,
    (layout, morph_layout): (&wgpu::PipelineLayout, &wgpu::PipelineLayout),
    module: &wgpu::ShaderModule,
    way: SkinWay,
) -> LightSet {
    [
        ("vs_detail", false, false),
        ("vs_detail_skinned", true, false),
        ("vs_detail_morph", false, true),
        ("vs_detail_morph_skinned", true, true),
    ]
    .map(|(vs, skinned, morph)| {
        let layout = if morph { morph_layout } else { layout }.clone();
        let (device, module) = (device.clone(), module.clone());
        Later::new(move || {
            let constants = [("LAYERS_AND_STYLE", 0.0), ("DETAIL", 1.0), ("LIVING", 1.0)];
            let own = [LIGHT_FORMAT, SHARE_FORMAT].map(|format| Some(format.into()));
            let (entry, targets) = match way {
                SkinWay::Together => (
                    "fs_skin",
                    [&scene_targets(None, SceneWrite::Surface)[..], &own].concat(),
                ),
                SkinWay::After => ("fs_skin_light", own.to_vec()),
            };
            make_pipeline(
                &device,
                "se_render.skin_light",
                &layout,
                (&module, vs),
                (skinned, 1),
                Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: wgpu::PipelineCompilationOptions {
                        constants: &constants,
                        ..Default::default()
                    },
                    targets: &targets,
                }),
                (
                    wgpu::DepthBiasState::default(),
                    way == SkinWay::Together,
                    None,
                ),
            )
        })
    })
}

impl SkinPass {
    fn new(device: &wgpu::Device) -> Self {
        let texture = |binding, sample_type| {
            texture_entry(binding, sample_type, wgpu::TextureViewDimension::D2)
        };
        let float = wgpu::TextureSampleType::Float { filterable: false };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.skin_spread_layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                texture(1, float),
                texture(2, float),
                texture(3, wgpu::TextureSampleType::Depth),
            ],
        });
        let (own, own_layout) = (device.clone(), layout.clone());
        Self {
            light: [[None, None], [None, None]],
            spread: Later::new(move || {
                let shader = own.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("se_render.skin_spread"),
                    source: wgpu::ShaderSource::Wgsl(include_str!("skin_spread.wgsl").into()),
                });
                let add = wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Add,
                };
                fullscreen_pipeline(
                    &own,
                    "se_render.skin_spread",
                    &own_layout,
                    (&shader, "fs_spread"),
                    wgpu::ColorTargetState {
                        format: HDR_FORMAT,
                        blend: Some(wgpu::BlendState {
                            color: add,
                            alpha: add,
                        }),
                        write_mask: wgpu::ColorWrites::COLOR,
                    },
                )
            }),
            layout,
            params: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("se_render.skin_spread_params"),
                size: std::mem::size_of::<ParamsRaw>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            targets: None,
        }
    }

    fn ensure_targets(&mut self, device: &wgpu::Device, size: (u32, u32)) {
        if self.targets.as_ref().is_some_and(|(s, _)| *s == size) {
            return;
        }
        let views = [
            ("se_render.skin_light", LIGHT_FORMAT),
            ("se_render.skin_share", SHARE_FORMAT),
        ]
        .map(|(label, format)| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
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
        self.targets = Some((size, views));
    }
}

impl Renderer3d {
    /// Un visage est assez proche pour que l'étalement dépasse un pixel : distance de diffusion à
    /// utiliser.
    fn close_skin(&self, frame: &Frame3d<'_>, height: u32) -> Option<[f32; 3]> {
        let ahead = self.cascade_anchors.face?;
        let pixel = 2.0 * ahead * (frame.camera.fov_y * 0.5).tan() / height.max(1) as f32;
        let spread = frame
            .living
            .first()
            .map_or_else(|| LivingLook::default().spread, |l| l.spread);
        (pixel < spread[0]).then_some(spread)
    }

    /// Prépare l'étalement avant la passe de scène ; `None` : rien à étaler, ou shaders pas prêts.
    pub(super) fn prepare_skin(
        &mut self,
        device: &wgpu::Device,
        frame: &Frame3d<'_>,
        groups: &[DrawGroup],
        (size, msaa, depth_first): ((u32, u32), u32, bool),
        rays: bool,
    ) -> Option<SkinWay> {
        // Avec plusieurs échantillons par pixel, la peau garde son calcul local.
        if msaa > 1 || !self.living_used {
            return None;
        }
        self.close_skin(frame, size.1)?;
        let mut wanted = [false; 4];
        let mut simple = true;
        for g in groups {
            let model = self.models.get(g.model.0 as usize);
            for mesh in model.map_or(&[][..], |m| m.level(g.lod)) {
                if mesh.skin_deep {
                    wanted[skin_slot(mesh)] = true;
                    simple &= skin_of(g, mesh);
                }
            }
        }
        let limits = device.limits();
        let room = limits.max_color_attachments >= 6
            && limits.max_color_attachment_bytes_per_sample >= TOGETHER_BYTES;
        let way = if depth_first && simple && room {
            SkinWay::Together
        } else {
            SkinWay::After
        };
        let rays = rays && self.rt.is_some();
        let pass = self.skin.get_or_insert_with(|| SkinPass::new(device));
        let light =
            pass.light[way as usize][usize::from(rays)].get_or_insert_with(|| match &self.rt {
                Some(rt) if rays => {
                    light_set(device, (&rt.layouts.0, &rt.layouts.1), &rt.module, way)
                }
                _ => light_set(
                    device,
                    (&self.pbr_layout, &self.pbr_morph_layout),
                    &self.base_module,
                    way,
                ),
            });
        // Pas d'à-coup quand un visage approche : l'étalement attend que ses shaders soient prêts.
        if !self.patient && !self.loading_frame {
            let mut jobs = Vec::new();
            for (slot, _) in light.iter().zip(wanted).filter(|(s, w)| *w && !s.ready()) {
                slot.plan(&mut jobs);
            }
            if !pass.spread.ready() {
                pass.spread.plan(&mut jobs);
            }
            if !jobs.is_empty() {
                self.spare.first(jobs);
                return None;
            }
        }
        pass.ensure_targets(device, size);
        Some(way)
    }

    /// Dessine la peau proche, ou seulement sa lumière selon `way`, puis étale cette lumière.
    pub(super) fn spread_skin(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        frame: &Frame3d<'_>,
        (view_proj, size, way): (Mat4, (u32, u32), SkinWay),
        (groups, indirect): (&[DrawGroup], Option<&MainOcclusion>),
        rt_group: Option<&wgpu::BindGroup>,
    ) {
        let device = &gpu.device;
        let (Some(spread), Some(skin)) = (self.close_skin(frame, size.1), &self.skin) else {
            return;
        };
        let rays = self.rt.is_some();
        gpu.queue.write_buffer(
            &skin.params,
            0,
            bytemuck::bytes_of(&ParamsRaw {
                view_proj: view_proj.to_cols_array_2d(),
                inv_view_proj: view_proj.as_dmat4().inverse().as_mat4().to_cols_array_2d(),
                spread: [
                    spread[0],
                    spread[1],
                    spread[2],
                    (self.post.frame_index() % 64) as f32,
                ],
            }),
        );
        let (Some(targets), Some((_, [light, share]))) = (&self.post.targets, &skin.targets) else {
            return;
        };
        self.draw_skin_light(
            encoder,
            ([light, share], way),
            &targets.depth,
            (groups, indirect),
            rt_group.filter(|_| rays),
        );
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.skin_spread"),
            layout: &skin.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: skin.params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(light),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(share),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&targets.depth),
                },
            ],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("se_render.skin_spread"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &targets.hdr[0],
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(skin.spread.get());
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }

    fn draw_skin_light(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        (views, way): ([&wgpu::TextureView; 2], SkinWay),
        depth: &wgpu::TextureView,
        (groups, indirect): (&[DrawGroup], Option<&MainOcclusion>),
        rt_group: Option<&wgpu::BindGroup>,
    ) {
        let rays = usize::from(rt_group.is_some());
        let Some(set) = (self.skin.as_ref()).and_then(|s| s.light[way as usize][rays].as_ref())
        else {
            return;
        };
        let Some(scene) = self.scene_attachments(None, true) else {
            return;
        };
        let attachments = views.map(|view| {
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
        let attachments = match way {
            SkinWay::Together => scene.into_iter().chain(attachments).collect(),
            SkinWay::After => Vec::from(attachments),
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("se_render.skin_light"),
            color_attachments: &attachments,
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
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
        pass.set_bind_group(
            0,
            rt_group.unwrap_or(&self.groups.scene),
            &[slot_offset(MAIN_VIEW)],
        );
        pass.set_vertex_buffer(1, self.instances.slice(..));
        let mut compacted = false;
        for (index, g) in groups.iter().enumerate() {
            if g.transparent || g.shader.is_some() {
                continue;
            }
            let Some(model) = self.models.get(g.model.0 as usize).filter(|m| m.living) else {
                continue;
            };
            let sorted = self.group_source(&mut pass, (index, g), indirect, &mut compacted);
            for (mesh_index, mesh) in model.level(g.lod).iter().enumerate() {
                let (Some(detail), Some(material)) = (
                    mesh.detail.as_ref().filter(|_| mesh.skin_deep),
                    model.materials.get(mesh.material),
                ) else {
                    continue;
                };
                pass.set_pipeline(set[skin_slot(mesh)].get());
                pass.set_bind_group(1, material, &[]);
                if let Some(group) = &mesh.morph {
                    pass.set_bind_group(2, group, &[]);
                }
                pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                if let Some(skin) = &mesh.skin {
                    pass.set_vertex_buffer(2, skin.slice(..));
                }
                pass.set_vertex_buffer(3, detail.slice(..));
                pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
                self.draw_mesh(&mut pass, g, sorted, (mesh_index, mesh.index_count));
            }
        }
    }
}

/// Place d'un maillage dans un [`LightSet`].
fn skin_slot(mesh: &GpuMesh) -> usize {
    usize::from(mesh.skin.is_some()) + 2 * usize::from(mesh.morph.is_some())
}
