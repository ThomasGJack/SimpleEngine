//! Enregistrement des passes : ombres, sondes, environnement, scène et transparence.

use super::skin_pass::skin_of;
use super::strands_pass::strands_of;
use super::*;
use crate::three::pipelines::RenderPipeline;

/// Morceau de la passe tardive (phase 75 : le verre de Vitrail s'intercale).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LatePart {
    /// Décals, verre et particules d'une traite (pas de transparents).
    All,
    /// Décals seulement (l'image MSAA est gardée).
    Decals,
    /// Composition de Vitrail puis particules.
    Rest,
}

/// Cible couleur de la passe HDR : la texture multiéchantillonnée `ms` résolue dans
/// `single`, ou `single` directement sans MSAA.
pub(super) fn scene_attachment<'a>(
    ms: Option<&'a wgpu::TextureView>,
    single: &'a wgpu::TextureView,
    load: wgpu::LoadOp<wgpu::Color>,
    store: wgpu::StoreOp,
) -> Option<wgpu::RenderPassColorAttachment<'a>> {
    let (view, resolve_target) = match ms {
        Some(ms) => (ms, Some(single)),
        None => (single, None),
    };
    Some(wgpu::RenderPassColorAttachment {
        view,
        depth_slice: None,
        resolve_target,
        ops: wgpu::Operations { load, store },
    })
}

/// Rebonds calculés d'un coup par les sondes de GI d'une capture isolée.
const GI_BOUNCES: u32 = 3;

/// Feuillage, grillage : la pré-passe de profondeur le découpe comme la scène.
fn holes(g: &DrawGroup, mesh: &GpuMesh) -> bool {
    mesh.cut
        && !mesh.see_through
        && !g.layers_and_style
        && mesh.skin.is_none()
        && mesh.morph.is_none()
}

/// Maillage plein et immobile de forme.
fn hides(g: &DrawGroup, mesh: &GpuMesh) -> bool {
    mesh.opaque
        && (mesh.opaque_texture || (mesh.detail.is_some() && !g.layers_and_style))
        && mesh.skin.is_none()
        && mesh.morph.is_none()
}

/// `depth_prepass` a dessiné la profondeur de ce maillage, que la scène dessine avec ses cartes
/// (`detailed`) ou sans : elle n'a plus à l'écrire.
fn laid(g: &DrawGroup, mesh: &GpuMesh, detailed: bool) -> bool {
    !(g.transparent || g.shader.is_some() || mesh.living)
        && ((detailed && holes(g, mesh)) || (g.opaque && hides(g, mesh)))
}

impl Renderer3d {
    /// Dessine les maillages opaques des groupes (ombres : sans matériau). Le verre laisse passer
    /// la lumière, et celle des lampes est calculée à part : ni l'un ni les autres ne sont dans les
    /// cartes d'ombre et les captures. `shadows` : pipelines des ombres découpées et de celles
    /// des visages à expressions ; sans eux, un maillage découpé n'est pas dessiné (occulteurs).
    pub(super) fn draw_models(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        groups: &[DrawGroup],
        [pipeline, skinned]: [&RenderPipeline; 2],
        shadows: Option<(Option<&[RenderPipeline; 2]>, &[RenderPipeline; 2])>,
        materials: bool,
    ) {
        pass.set_vertex_buffer(1, self.instances.slice(..));
        for g in groups.iter().filter(|g| !g.transparent && !g.lamp) {
            let Some(model) = self.models.get(g.model.0 as usize) else {
                continue;
            };
            let meshes = model.level(g.lod).iter().enumerate();
            for (index, mesh) in meshes.filter(|(_, m)| !m.see_through) {
                // Une matière découpée n'a sa vraie forme que si sa texture est lue.
                if mesh.cut && !materials {
                    if let (Some([plain, skinned]), Some(material), Some(detail)) = (
                        shadows.and_then(|s| s.0),
                        model.materials.get(mesh.material),
                        &mesh.detail,
                    ) {
                        pass.set_pipeline(if mesh.skin.is_some() { skinned } else { plain });
                        if let Some(skin) = &mesh.skin {
                            pass.set_vertex_buffer(2, skin.slice(..));
                        }
                        pass.set_vertex_buffer(3, detail.slice(..));
                        pass.set_bind_group(1, material, &[]);
                        pass.set_vertex_buffer(0, mesh.vertices.all());
                        pass.set_index_buffer(mesh.indices.all(), wgpu::IndexFormat::Uint32);
                        pass.draw_indexed(0..mesh.index_count, 0, g.range.clone());
                    }
                    continue;
                }
                match &mesh.skin {
                    Some(skin) => {
                        pass.set_pipeline(skinned);
                        pass.set_vertex_buffer(2, skin.slice(..));
                    }
                    None => pass.set_pipeline(pipeline),
                }
                if let (Some(group), Some((_, morphs))) = (&mesh.morph, shadows) {
                    pass.set_pipeline(&morphs[usize::from(mesh.skin.is_some())]);
                    pass.set_bind_group(1, group, &[]);
                }
                if materials {
                    let Some(material) = model.materials.get(mesh.material) else {
                        continue;
                    };
                    pass.set_bind_group(1, material, &[]);
                }
                pass.set_vertex_buffer(0, mesh.vertices.all());
                let parts = g.parts.iter().find(|(i, _)| *i == index);
                if let (Some((_, parts)), Some((_, sorted))) = (parts, &mesh.cells) {
                    pass.set_index_buffer(sorted.slice(..), wgpu::IndexFormat::Uint32);
                    for part in parts {
                        pass.draw_indexed(part.clone(), 0, g.range.clone());
                    }
                    continue;
                }
                pass.set_index_buffer(mesh.indices.all(), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..mesh.index_count, 0, g.range.clone());
            }
        }
    }

    /// Phase 121 : cartes de teinte du soleil, ce que les objets transparents laissent de chaque
    /// couleur.
    pub(super) fn sun_tint_passes(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        culled: &CulledViews,
        plan: &LightingPlan,
    ) {
        if self.sun_tint.size <= 1 {
            return;
        }
        for (slot, view) in (0..plan.cascade_count).zip(&self.sun_tint.layer_views) {
            let pieces = culled.pieces(slot);
            let kept = culled.kept.reused.contains_key(&slot);
            if kept && pieces.is_empty() {
                continue;
            }
            let load = if kept {
                wgpu::LoadOp::Load
            } else {
                wgpu::LoadOp::Clear(wgpu::Color::WHITE)
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("se_render.sun_tint_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if !kept {
                self.draw_tints(&mut pass, culled, slot);
            }
            for p in pieces {
                // Deux fois moins de texels que la carte d'ombre.
                let [x, y, w, h] = [p.corner[0], p.corner[1], p.size[0], p.size[1]].map(|v| v / 2);
                pass.set_scissor_rect(x, y, w, h);
                pass.set_bind_group(0, &self.groups.shadow, &[slot_offset(p.slot)]);
                pass.set_pipeline(&self.shadow_wipes[1]);
                pass.draw(0..3, 0..1);
                self.draw_tints(&mut pass, culled, p.slot);
            }
        }
    }

    /// Dessine ce que les objets transparents de la vue `slot` laissent passer.
    fn draw_tints(&self, pass: &mut wgpu::RenderPass<'_>, culled: &CulledViews, slot: u32) {
        pass.set_bind_group(0, &self.groups.shadow, &[slot_offset(slot)]);
        pass.set_vertex_buffer(1, self.instances.slice(..));
        let [plain, skinned] = &self.sun_tint_pipelines;
        for g in culled.shadow(slot).iter() {
            if !g.transparent || g.veil {
                continue;
            }
            let Some(model) = self.models.get(g.model.0 as usize) else {
                continue;
            };
            for mesh in model.level(g.lod) {
                match &mesh.skin {
                    Some(skin) => {
                        pass.set_pipeline(skinned);
                        pass.set_vertex_buffer(2, skin.slice(..));
                    }
                    None => pass.set_pipeline(plain),
                }
                pass.set_vertex_buffer(0, mesh.vertices.all());
                pass.set_index_buffer(mesh.indices.all(), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..mesh.index_count, 0, g.range.clone());
            }
        }
    }

    /// Cartes d'ombre : une passe par cascade du soleil (foule comprise) et par face de
    /// lumière ponctuelle.
    pub(super) fn shadow_passes(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        culled: &CulledViews,
        plan: &LightingPlan,
        crowd_shadows: bool,
    ) {
        // Couches des objets animés seuls (ombres par rayons).
        let animated = self
            .rt
            .as_ref()
            .filter(|_| plan.cascade_count > 0 && self.sun_shadows.layers > plan.cascade_count);
        let sun = (0..self.sun_shadows.layers.min(plan.cascade_count * 2)).filter_map(|layer| {
            let view = self.sun_shadows.layer_views.get(layer as usize)?;
            let first = layer < plan.cascade_count;
            (first || animated.is_some()).then(|| {
                let slot = if first {
                    layer
                } else {
                    layer - plan.cascade_count
                };
                (view, slot, true, first)
            })
        });
        let points = plan.point_passes.iter().map(|&(layer, slot)| {
            (
                &self.point_shadows.layer_views[layer as usize],
                slot,
                false,
                true,
            )
        });
        let cover = plan
            .cover
            .map(|_| (self.cover.bindings().0, COVER_SLOT, false, true));
        for (view, slot, is_sun, all) in sun.chain(points).chain(cover) {
            let pieces = if is_sun && all {
                culled.pieces(slot)
            } else {
                &[]
            };
            let kept = culled.kept.reused.contains_key(&slot);
            if kept && pieces.is_empty() {
                continue;
            }
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("se_render.shadow_pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view,
                    depth_ops: Some(wgpu::Operations {
                        load: if kept {
                            wgpu::LoadOp::Load
                        } else {
                            wgpu::LoadOp::Clear(1.0)
                        },
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.groups.shadow, &[slot_offset(slot)]);
            let pipelines = [&self.shadow_pipeline, &self.skinned_shadow_pipeline];
            let shadows = Some((self.cut_shadow.as_ref(), &self.morph_shadow_pipelines));
            for p in pieces {
                pass.set_scissor_rect(p.corner[0], p.corner[1], p.size[0], p.size[1]);
                pass.set_bind_group(0, &self.groups.shadow, &[slot_offset(p.slot)]);
                pass.set_pipeline(&self.shadow_wipes[0]);
                pass.draw(0..3, 0..1);
                self.draw_models(&mut pass, culled.shadow(p.slot), pipelines, shadows, false);
            }
            if kept {
                continue;
            }
            let groups = culled.shadow(slot);
            if let (false, Some(rt)) = (all, animated) {
                let unseen: Vec<DrawGroup> = groups
                    .iter()
                    .filter(|g| {
                        self.models.get(g.model.0 as usize).is_some_and(|m| {
                            (0..m.meshes.len()).any(|i| !rt.tracer.has_mesh((g.model.0, i)))
                        })
                    })
                    .cloned()
                    .collect();
                self.draw_models(&mut pass, &unseen, pipelines, shadows, false);
            } else {
                self.draw_models(&mut pass, groups, pipelines, shadows, false);
            }
            if is_sun
                && crowd_shadows
                && let Some(crowd) = &self.crowd
            {
                crowd.draw_shadow(&mut pass, (&self.groups.shadow, slot_offset(slot)));
            }
            if is_sun && all {
                self.maille
                    .draw_shadow(&mut pass, (&self.groups.shadow, slot_offset(slot)));
                if let Some(rubble) = &self.rubble {
                    rubble.draw_shadow(&mut pass, (&self.groups.shadow, slot_offset(slot)));
                }
            }
        }
    }

    /// Dessine la scène vers une face de sonde (couleur HDR seule).
    pub(super) fn capture_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        frame: &Frame3d<'_>,
        groups: &[DrawGroup],
        target: &CapturePass<'_>,
    ) {
        // Fond vu par les sondes : couleur du ciel physique (brouillard) s'il y en a un.
        let [r, g, b, a] = frame.sky.map_or(frame.clear_color, |sky| {
            let c = sky.fog_color().as_dvec3();
            // Alpha nul : rien de dessiné dans cette direction (reflets de l'eau).
            [c.x, c.y, c.z, 0.0]
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("se_render.probe_capture"),
            color_attachments: &[
                Some(wgpu::RenderPassColorAttachment {
                    view: target.color,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }),
                        store: wgpu::StoreOp::Store,
                    },
                }),
                None,
            ],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: target.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    // Lue par la projection des sondes de GI.
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, &self.groups.capture, &[slot_offset(target.view_slot)]);
        let [pipeline, skinned] = &self.capture_pipelines;
        let plain = pipeline.get();
        // Le programme des personnages est long à compiler : seulement s'il y en a un.
        let folk = groups.iter().any(|g| {
            let model = self.models.get(g.model.0 as usize);
            !g.transparent
                && !g.lamp
                && model.is_some_and(|m| m.level(g.lod).iter().any(|m| m.skin.is_some()))
        });
        let pipelines = [plain, if folk { skinned.get() } else { plain }];
        self.draw_models(&mut pass, groups, pipelines, None, true);
    }

    /// Sondes de GI : capture des 6 faces par lots, puis projection en harmoniques sphériques.
    pub(super) fn gi_passes(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        frame: &Frame3d<'_>,
        culled: &CulledViews,
        plan: &LightingPlan,
    ) {
        let Some(capture) = self.gi_capture.as_ref().filter(|_| plan.gi_on) else {
            return;
        };
        if plan.gi_reset {
            // Repart de zéro : rendu déterministe (une capture isolée ne dépend pas des
            // images précédentes).
            encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("se_render.gi_clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.sh_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        }
        // Lots de sondes consécutives (une colonne SH par sonde, une couche par face).
        let mut chunks: Vec<&[u32]> = Vec::new();
        let mut start = 0;
        for i in 1..=plan.gi_probes.len() {
            let split = i == plan.gi_probes.len()
                || plan.gi_probes[i] != plan.gi_probes[i - 1] + 1
                || i - start == GI_CHUNK as usize;
            if split {
                chunks.push(&plan.gi_probes[start..i]);
                start = i;
            }
        }
        chunks.truncate((MAX_GI_PROBES / GI_CHUNK) as usize);
        let params: Vec<(u32, [u32; 4])> = chunks
            .iter()
            .enumerate()
            .map(|(i, chunk)| (i as u32, [chunk[0], GI_CAPTURE_SIZE, 0, 0]))
            .collect();
        write_slots(&gpu.queue, &self.gi_params, &params);
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.gi_project_group"),
            layout: &self.gi_project_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: slot_binding(&self.gi_params, 16),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&capture.array_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&capture.depth_view),
                },
            ],
        });
        // Une capture isolée part de sondes noires : trois tours pour trois rebonds. En continu,
        // chaque mise à jour ajoute le sien.
        let rounds = if plan.gi_reset { GI_BOUNCES } else { 1 };
        for (chunk_index, chunk) in (0..rounds).flat_map(|_| chunks.iter().enumerate()) {
            // Les sondes d'un lot doivent être consécutives (une colonne par sonde).
            let first = chunk[0];
            for &probe in chunk.iter() {
                for face in 0..6 {
                    let layer = ((probe - first) * 6 + face) as usize;
                    let (Some(color), Some(depth)) = (
                        capture.layer_views.get(layer),
                        capture.layer_depths.get(layer),
                    ) else {
                        continue;
                    };
                    self.capture_pass(
                        encoder,
                        frame,
                        culled.capture(gi_view_slot(probe, face)),
                        &CapturePass {
                            color,
                            depth,
                            view_slot: gi_view_slot(probe, face),
                        },
                    );
                }
            }
            let last = chunk[chunk.len() - 1];
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("se_render.gi_project"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.sh_view,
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
            pass.set_pipeline(&self.gi_project);
            pass.set_blend_constant(wgpu::Color {
                r: f64::from(plan.gi_blend),
                g: f64::from(plan.gi_blend),
                b: f64::from(plan.gi_blend),
                a: f64::from(plan.gi_blend),
            });
            pass.set_bind_group(0, &group, &[slot_offset(chunk_index as u32)]);
            pass.set_viewport(first as f32, 0.0, (last - first + 1) as f32, 5.0, 0.0, 1.0);
            pass.draw(0..3, 0..1);
        }
    }

    /// Sonde de réflexion : capture des faces demandées puis chaîne de mips de ces faces.
    pub(super) fn env_passes(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        frame: &Frame3d<'_>,
        culled: &CulledViews,
        plan: &LightingPlan,
    ) {
        let Some(env) = self.env.as_ref() else {
            return;
        };
        for &face in &plan.env_faces {
            self.capture_pass(
                encoder,
                frame,
                culled.capture(ENV_VIEW_BASE + face as u32),
                &CapturePass {
                    color: &env.face_mips[face][0],
                    depth: &env.depth,
                    view_slot: ENV_VIEW_BASE + face as u32,
                },
            );
            for mip in 1..env.mips as usize {
                let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("se_render.env_mip_group"),
                    layout: &self.env_mip_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(
                                &env.face_mips[face][mip - 1],
                            ),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&self.env_sampler),
                        },
                    ],
                });
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("se_render.env_mip"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &env.face_mips[face][mip],
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(&self.env_mip);
                pass.set_bind_group(0, &group, &[]);
                pass.draw(0..3, 0..1);
            }
        }
        if let Some(env) = self.env.as_mut() {
            for &face in &plan.env_faces {
                env.captured[face] = true;
            }
        }
    }

    /// Cibles couleur HDR, normales, lumière indirecte et reflet de la scène (multiéchantillonnées si MSAA, avec leur
    /// résolution) ; `clear` : effacées, sinon rechargées. `keep` : garder les tampons MSAA
    /// pour une passe suivante.
    pub(super) fn scene_attachments(
        &self,
        clear: Option<[f64; 4]>,
        keep: bool,
    ) -> Option<[Option<wgpu::RenderPassColorAttachment<'_>>; 4]> {
        let targets = self.post.targets.as_ref()?;
        let msaa = targets.hdr_ms.is_some();
        let store = if msaa && !keep {
            wgpu::StoreOp::Discard
        } else {
            wgpu::StoreOp::Store
        };
        let [r, g, b, a] = clear.unwrap_or([0.0; 4]);
        let load = |color| {
            if clear.is_some() {
                wgpu::LoadOp::Clear(color)
            } else {
                wgpu::LoadOp::Load
            }
        };
        Some([
            scene_attachment(
                targets.hdr_ms.as_ref(),
                &targets.hdr[0],
                load(wgpu::Color { r, g, b, a }),
                store,
            ),
            scene_attachment(
                targets.normal_ms.as_ref(),
                &targets.normal,
                load(wgpu::Color {
                    r: 0.0,
                    g: 1.0,
                    b: 0.0,
                    a: 1.0,
                }),
                store,
            ),
            scene_attachment(
                targets.indirect_ms.as_ref(),
                &targets.indirect,
                load(wgpu::Color::TRANSPARENT),
                store,
            ),
            scene_attachment(
                targets.specular_ms.as_ref(),
                &targets.specular,
                load(wgpu::Color::TRANSPARENT),
                store,
            ),
        ])
    }

    /// Groupes communs du ciel et des nuages, pour la Voûte (phase 106).
    pub(super) fn sky_groups(&self) -> SkyGroups<'_> {
        SkyGroups {
            nature: self.nature.shared().1,
            clouds: self.clouds.shared().1,
        }
    }

    /// Passe principale : ciel, géométrie massive, objets opaques et herbe vers le
    /// tampon HDR + normales. `depth_first` : `depth_prepass` est passée.
    pub(super) fn draw_scene(
        &self,
        (device, encoder): (&wgpu::Device, &mut wgpu::CommandEncoder),
        frame: &Frame3d<'_>,
        (groups, indirect): (&[DrawGroup], Option<&MainOcclusion>),
        (empty, strands, skin): (bool, bool, bool),
        (msaa, keep, depth_first): (u32, bool, bool),
        rt_group: Option<&wgpu::BindGroup>,
    ) {
        // Mèches rangées ici, éclairées après les autres objets.
        let strands = strands && depth_first;
        if strands {
            self.store_strands(encoder, (groups, indirect));
        }
        let Some(targets) = self.post.targets.as_ref() else {
            return;
        };
        let Some(attachments) = self.scene_attachments(Some(frame.clear_color), keep) else {
            return;
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("se_render.pbr_pass"),
            color_attachments: &attachments,
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &targets.depth,
                depth_ops: Some(wgpu::Operations {
                    load: if depth_first {
                        wgpu::LoadOp::Load
                    } else {
                        wgpu::LoadOp::Clear(1.0)
                    },
                    // Brouillard, décals, verre, particules et style relisent la profondeur.
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let clouds = self.clouds.shared().1;
        if self.vault.active() {
            self.vault.draw(&mut pass, self.sky_groups(), msaa);
        } else if self.clouds.active() {
            self.clouds.draw(&mut pass, self.nature.shared().1, msaa);
        } else if frame.sky.is_some() {
            self.nature.draw_sky(&mut pass, msaa);
        }
        self.massive.draw(&mut pass, clouds, msaa);
        self.maille.draw(&mut pass, &self.groups.scene, msaa);
        if let Some(crowd) = &self.crowd {
            crowd.draw_main(&mut pass, &self.groups.scene, msaa);
        }
        if let Some(swarm) = &self.swarm {
            swarm.draw(&mut pass, &self.groups.scene, msaa);
        }
        if !empty {
            self.draw_groups(
                &mut pass,
                (groups, indirect),
                (false, strands, skin),
                rt_group,
                (msaa, depth_first),
            );
        }
        if strands {
            self.light_strands(&mut pass, rt_group);
        }
        if let Some(grains) = &self.grains {
            let material = |look: ModelId| self.models.get(look.0 as usize)?.materials.first();
            let scene = (&self.groups.scene, slot_offset(MAIN_VIEW));
            grains.draw(&mut pass, scene, material, msaa);
        }
        if let Some(rubble) = &self.rubble {
            let material = |look: ModelId| self.models.get(look.0 as usize)?.materials.first();
            let scene = (&self.groups.scene, slot_offset(MAIN_VIEW));
            rubble.draw(&mut pass, scene, material, msaa);
        }
        if frame.sky.is_some() {
            let lights = (
                &self.lights_buffer,
                &self.sun_shadows.view,
                &self.point_shadows.view,
            );
            self.nature
                .draw_grass(device, &mut pass, (clouds, lights), frame.grass, msaa);
        }
    }

    /// Le groupe a du verre ou une matière mélangée, par son matériau ou celle du modèle.
    pub(super) fn shows_through(&self, g: &DrawGroup) -> bool {
        g.transparent
            || self
                .models
                .get(g.model.0 as usize)
                .is_some_and(|m| m.see_through)
    }

    /// L'objet a une vitre où se reflète ce qui l'entoure ; un voile n'en reflète rien.
    pub(super) fn mirrors(&self, g: &DrawGroup) -> bool {
        !g.veil && self.shows_through(g)
    }

    /// Phase 75 : range les objets transparents dans les listes de Vitrail, devant la
    /// profondeur actuelle. Phase 123 : avec `smoke`, la fumée et les particules aussi, pour
    /// un ordre juste au pixel près.
    pub(super) fn accumulate_transparent(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        settings: &PostSettings,
        culled: &CulledViews,
        (size, msaa, smoke): ((u32, u32), u32, bool),
        rt_group: &Option<wgpu::BindGroup>,
    ) {
        let transparent = culled.main.iter().filter(|g| self.shows_through(g)).count() as u32;
        if let Some(depth) = self.post.scene_views().map(|(d, _)| d) {
            self.vitrail.prepare(
                gpu,
                encoder,
                size,
                &settings.transparency,
                depth,
                transparent,
            );
        }
        if let Some((mut pass, group)) = self.vitrail.begin_accumulate(encoder) {
            pass.set_bind_group(2, group, &[]);
            if transparent > 0 {
                let groups = (culled.main.as_slice(), None);
                self.draw_groups(
                    &mut pass,
                    groups,
                    (true, false, false),
                    rt_group.as_ref(),
                    (msaa, false),
                );
            }
            if smoke {
                pass.set_bind_group(2, group, &[]);
                self.volumes.draw_oit(&mut pass);
                self.effects.draw_particles_oit(&mut pass);
            }
        }
    }

    /// Phase 153 : liquides, du plus loin au plus proche. Chacun relit l'image où sont déjà dessinés
    /// ceux qu'il recouvre, pour voir une cuve à travers une autre ; ceux qui coulent sans se toucher à
    /// l'écran partagent une copie.
    pub(super) fn draw_liquids(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        frame: &Frame3d<'_>,
        (msaa, view_proj): (u32, Mat4),
        (late, has_glass, lasting): (bool, bool, bool),
    ) {
        let (Some(liquid), Some(targets)) = (&self.liquid, self.post.targets.as_ref()) else {
            return;
        };
        let mut order = liquid.order(frame.camera.position, frame.water, frame.tanks);
        if !self.patient && !self.loading_frame {
            order.retain(|item| {
                let slots = liquid.slots(msaa, *item, frame.water);
                slots.iter().all(|slot| slot.ready())
            });
        }
        let rounds = liquid.rounds(order, view_proj);
        let last = rounds.len().saturating_sub(1);
        let around = (self.env.as_ref())
            .filter(|e| e.captured.iter().all(|c| *c))
            .map(|e| &e.cube_view);
        for (i, round) in rounds.iter().enumerate() {
            // Depuis la copie précédente, seuls les liquides du tour d'avant ont changé l'image.
            let changed = (i.checked_sub(1)).and_then(|before| rounds[before].areas.as_deref());
            if !liquid.reuses() {
                match changed {
                    Some(areas) => self.post.copy_depth_in(&gpu.device, encoder, areas),
                    None => self.post.copy_depth(&gpu.device, encoder),
                }
                self.timer
                    .mark(encoder, "liquides (copie de la profondeur)");
                let image = (
                    &targets.hdr[0],
                    targets.post_depth(),
                    &targets.specular,
                    &targets.indirect,
                );
                liquid.copy_image(gpu, encoder, image, changed);
                self.timer.mark(encoder, "liquides (copie de l'image)");
                liquid.reduce_image(encoder, changed);
                if let Some(mut pass) = liquid.begin_glass(encoder).filter(|_| has_glass) {
                    match changed {
                        Some(areas) => {
                            for area in areas {
                                area.clip(&mut pass);
                                self.vitrail.composite(&mut pass, 1);
                            }
                        }
                        None => self.vitrail.composite(&mut pass, 1),
                    }
                }
                self.timer.mark(encoder, "liquides (copies réduites)");
            }
            // L'image MSAA ne sert plus après le dernier liquide, sauf à la passe tardive.
            let Some(attachments) = self.scene_attachments(None, late || i < last) else {
                return;
            };
            liquid.draw(
                gpu,
                encoder,
                (
                    self.nature.shared().1,
                    self.clouds.shared().1,
                    &self.vault.mirror(),
                    around,
                ),
                &round.items,
                &LiquidTargets {
                    depth: &targets.depth,
                    attachments: &attachments,
                    msaa,
                    before: self.post.last_image().filter(|_| lasting),
                },
            );
            self.timer.mark(encoder, "liquides (dessin)");
        }
        if let (Some(liquid), Some(targets)) = (&mut self.liquid, self.post.targets.as_ref())
            && !liquid.reuses()
        {
            liquid.keep(encoder, &targets.hdr[0], (view_proj, frame.origin));
        }
    }

    /// Passe tardive : décals, verre et particules, par-dessus la scène HDR.
    pub(super) fn draw_late(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        part: LatePart,
        msaa: u32,
    ) {
        let Some(targets) = self.post.targets.as_ref() else {
            return;
        };
        // Entre les deux moitiés, l'image MSAA doit être gardée.
        let keep = part == LatePart::Decals;
        let Some(attachments) = self.scene_attachments(None, keep) else {
            return;
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("se_render.late_pass"),
            color_attachments: &attachments,
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &targets.depth,
                depth_ops: None,
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if part != LatePart::Rest {
            self.effects
                .draw_decals(gpu, &mut pass, targets.post_depth(), msaa);
        }
        if part == LatePart::Rest {
            self.vitrail.composite(&mut pass, msaa);
        }
        // Après Vitrail, fumée et particules sont déjà dans l'image.
        if part == LatePart::All {
            self.volumes.draw(&mut pass, msaa);
            self.effects.draw_particles(&mut pass, msaa);
        }
    }

    /// Branche les instances du groupe `index` : compactées par le tri sur le GPU (phase 93, le
    /// dessin est alors indirect) ou telles quelles. `compacted` : ce qui est déjà branché.
    pub(super) fn group_source<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'_>,
        (index, g): (usize, &DrawGroup),
        indirect: Option<&MainOcclusion>,
        compacted: &mut bool,
    ) -> Option<((u32, u32), &'a Occlusion)> {
        let sorted = indirect
            .and_then(|w| w.first_entry.get(index).copied().flatten())
            .zip(self.occlusion.as_ref());
        if let Some((_, occlusion)) = sorted {
            let from = u64::from(g.range.start) * INSTANCE_BYTES;
            pass.set_vertex_buffer(1, occlusion.instances().slice(from..));
        } else if *compacted {
            pass.set_vertex_buffer(1, self.instances.slice(..));
        }
        *compacted = sorted.is_some();
        sorted
    }

    /// Dessine un maillage d'un groupe, avec les instances de [`Self::group_source`].
    pub(super) fn draw_mesh(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        g: &DrawGroup,
        sorted: Option<((u32, u32), &Occlusion)>,
        (mesh_index, index_count): (usize, u32),
    ) {
        match sorted {
            // Phase 94 : modèle renvoyé au GPU après le tri, sans entrée indirecte :
            // dessiné directement depuis le tampon complet (sans occlusion).
            Some(((_, count), occlusion)) if mesh_index as u32 >= count => {
                pass.set_vertex_buffer(1, self.instances.slice(..));
                pass.draw_indexed(0..index_count, 0, g.range.clone());
                let from = u64::from(g.range.start) * INSTANCE_BYTES;
                pass.set_vertex_buffer(1, occlusion.instances().slice(from..));
            }
            Some(((first, _), occlusion)) => pass
                .draw_indexed_indirect(occlusion.args(), u64::from(first + mesh_index as u32) * 20),
            None => pass.draw_indexed(0..index_count, 0, g.range.clone()),
        }
    }

    /// Profondeur des objets opaques, avant la scène : celle-ci n'éclaire plus que les pixels
    /// visibles. Un maillage qui se déforme, se découpe ou laisse voir à travers attend la scène.
    /// Avec `strands`, les mèches attendent `store_strands`. Renvoie `false` si rien n'est dessiné.
    pub(super) fn depth_prepass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        (groups, indirect): (&[DrawGroup], Option<&MainOcclusion>),
        (msaa, strands): (u32, bool),
    ) -> bool {
        let (Some(targets), Some(pipelines)) = (
            self.post.targets.as_ref(),
            for_samples(&self.depth_pipelines, msaa),
        ) else {
            return false;
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("se_render.depth_first"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &targets.depth,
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
        let [plain, ..] = pipelines;
        pass.set_pipeline(plain);
        pass.set_bind_group(0, &self.groups.scene, &[slot_offset(MAIN_VIEW)]);
        pass.set_vertex_buffer(1, self.instances.slice(..));
        let mut compacted = false;
        // Pipeline en place : 0 plein, 1 découpé, 2 mèches et corps, 3 visage à expressions,
        // 4 vêtement d'un personnage.
        let mut current = 0;
        for (index, g) in groups.iter().enumerate() {
            // Un shader de matériau peut jeter des pixels.
            if g.transparent || g.shader.is_some() {
                continue;
            }
            let Some(model) = self.models.get(g.model.0 as usize) else {
                continue;
            };
            let sorted = self.group_source(&mut pass, (index, g), indirect, &mut compacted);
            for (mesh_index, mesh) in model.level(g.lod).iter().enumerate() {
                if strands && strands_of(g, mesh) {
                    continue;
                }
                let holes = holes(g, mesh);
                // Un feuillage qui s'efface se découpe aussi : la scène ne jette aucun pixel qu'elle
                // n'ait pas déjà jeté ici (`fs_detail_noted`).
                if !g.opaque && !holes {
                    continue;
                }
                // Peau, mèches et vêtements d'un personnage : mêmes sommets que dans la scène.
                let solid = mesh.living || (mesh.opaque && mesh.opaque_texture);
                let bones =
                    (mesh.skin.as_ref()).filter(|_| model.living && solid && !g.layers_and_style);
                let kind = match (bones, &mesh.detail, &mesh.morph) {
                    _ if holes => 1,
                    (Some(_), Some(_), None) => 2,
                    (Some(_), Some(_), Some(_)) => 3,
                    (Some(_), None, None) => 4,
                    _ => 0,
                };
                let own = mesh
                    .detail
                    .as_ref()
                    .filter(|_| kind > 0)
                    .zip(model.materials.get(mesh.material));
                if own.is_some() || kind == 4 || (kind == 0 && hides(g, mesh)) {
                    if current != kind {
                        current = kind;
                        if let Some(pipeline) = pipelines.get(kind) {
                            pass.set_pipeline(pipeline);
                        }
                    }
                    if let Some((detail, material)) = own {
                        pass.set_bind_group(1, material, &[]);
                        pass.set_vertex_buffer(3, detail.slice(..));
                    }
                    if let Some(skin) = bones {
                        pass.set_vertex_buffer(2, skin.slice(..));
                    }
                    if let Some(morph) = mesh.morph.as_ref().filter(|_| kind == 3) {
                        pass.set_bind_group(2, morph, &[]);
                    }
                    pass.set_vertex_buffer(0, mesh.vertices.all());
                    pass.set_index_buffer(mesh.indices.all(), wgpu::IndexFormat::Uint32);
                    self.draw_mesh(&mut pass, g, sorted, (mesh_index, mesh.index_count));
                }
            }
        }
        true
    }

    /// Dessine les groupes opaques (`transparent == false`) ou transparents, et les coques
    /// de contour des groupes opaques.
    /// `strands` : les mèches sont déjà rangées par `store_strands`. `skin` : la peau proche est
    /// laissée à `spread_skin`.
    /// `rt_group` : groupe 0 avec la TLAS ; les groupes du shader du moteur utilisent alors
    /// les pipelines à ombres ray tracées (phase 24). `depth_first` : `depth_prepass` est passée.
    pub(super) fn draw_groups(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        (groups, indirect): (&[DrawGroup], Option<&MainOcclusion>),
        (transparent, strands, skin): (bool, bool, bool),
        rt_group: Option<&wgpu::BindGroup>,
        (msaa, depth_first): (u32, bool),
    ) {
        let Some([outline, outline_skinned]) = for_samples(&self.outlines, msaa) else {
            return;
        };
        pass.set_vertex_buffer(1, self.instances.slice(..));
        let mut compacted = false;
        // Groupe 0 relié seulement quand il change : à chaque liaison de la TLAS, wgpu
        // revérifie toutes ses instances à l'envoi (105 ms par image à 200 000 objets).
        let offset = [slot_offset(MAIN_VIEW)];
        let mut scene_bound: Option<bool> = None;
        let mut bind_scene = |pass: &mut wgpu::RenderPass<'_>, rt: Option<&wgpu::BindGroup>| {
            if scene_bound != Some(rt.is_some()) {
                pass.set_bind_group(0, rt.unwrap_or(&self.groups.scene), &offset);
                scene_bound = Some(rt.is_some());
            }
        };
        for (index, g) in groups
            .iter()
            .enumerate()
            .filter(|(_, g)| g.transparent == transparent || (transparent && self.shows_through(g)))
        {
            let Some(model) = self.models.get(g.model.0 as usize) else {
                continue;
            };
            let draw = self.group_source(pass, (index, g), indirect, &mut compacted);
            let variant = PbrVariant {
                samples: msaa,
                layers_and_style: g.layers_and_style,
                detail: false,
                living: false,
                relief: false,
            };
            let sets = |variant: PbrVariant| {
                let rt = match (rt_group, &self.rt, g.shader) {
                    (Some(group), Some(rt), None) => {
                        for_variant(rt.sets(self.drawn_panes), variant).map(|set| (group, set))
                    }
                    _ => None,
                };
                let set = match rt {
                    Some((_, set)) => Some(set),
                    None => g
                        .shader
                        .and_then(|id| self.custom.get(&id))
                        .and_then(|c| for_variant(&c.pipelines, variant))
                        .or_else(|| for_variant(&self.base, variant)),
                };
                set.map(|set| (rt.map(|(group, _)| group), set))
            };
            let plain = sets(variant);
            // Matières à cartes : leurs pipelines, sinon le dessin simple.
            let detailed = sets(PbrVariant {
                detail: true,
                ..variant
            });
            let living = sets(PbrVariant {
                detail: true,
                living: true,
                relief: false,
                ..variant
            });
            let hollowed = sets(PbrVariant {
                detail: true,
                living: false,
                relief: true,
                ..variant
            })
            .filter(|_| self.relief_on);
            for (mesh_index, mesh) in model.level(g.lod).iter().enumerate() {
                // Verre du modèle : avec les transparents, même si l'objet est opaque.
                if !g.transparent && mesh.see_through != transparent {
                    continue;
                }
                let detail = mesh
                    .detail
                    .as_ref()
                    .filter(|_| detailed.is_some() && !g.veil);
                let alive = living.filter(|_| mesh.living);
                // Le verre ne se creuse pas : il n'a pas ces pipelines.
                let relief = hollowed.filter(|_| mesh.relief && !transparent);
                let Some((rt, set)) = detail.and(alive.or(relief).or(detailed)).or(plain) else {
                    continue;
                };
                if let Some(detail) = detail {
                    pass.set_vertex_buffer(3, detail.slice(..));
                }
                let skinned = mesh.skin.is_some();
                if let Some(skin) = &mesh.skin {
                    pass.set_vertex_buffer(2, skin.slice(..));
                }
                // Blend shapes : pipelines « morph » (opaques) ; le verre les ignore.
                let morph = mesh.morph.as_ref().filter(|_| !transparent);
                if let Some(group) = morph {
                    pass.set_bind_group(2, group, &[]);
                }
                let Some(material) = model.materials.get(mesh.material) else {
                    continue;
                };
                bind_scene(pass, rt);
                pass.set_bind_group(1, material, &[]);
                pass.set_vertex_buffer(0, mesh.vertices.all());
                pass.set_index_buffer(mesh.indices.all(), wgpu::IndexFormat::Uint32);
                // La mémoire des ombres teste la profondeur avant son shader : le pipeline ordinaire
                // écrirait celle des pixels découpés, et cacherait ce qui est derrière.
                let must =
                    rt.is_some() && self.rt.as_ref().is_some_and(|rt| rt.noted) && holes(g, mesh);
                let known = (set.laid())
                    .filter(|laid| self.patient || must || laid.ready())
                    .filter(|_| depth_first && !transparent)
                    .filter(|_| laid(g, mesh, detail.is_some()));
                pass.set_pipeline(if let Some(known) = known {
                    known.get()
                } else if g.veil {
                    set.veil(skinned)
                } else {
                    set.get(transparent, skinned, morph.is_some())
                });
                if !(strands && strands_of(g, mesh) || skin && skin_of(g, mesh)) {
                    self.draw_mesh(pass, g, draw, (mesh_index, mesh.index_count));
                }
                if g.outline && !transparent {
                    bind_scene(pass, None);
                    pass.set_pipeline(if skinned { outline_skinned } else { outline });
                    self.draw_mesh(pass, g, draw, (mesh_index, mesh.index_count));
                }
            }
        }
    }
}
