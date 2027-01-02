//! Occlusion : objets masqueurs, tri par le GPU et bilan dans le profil.

use super::*;

impl Renderer3d {
    /// Phase 93 : candidats du tri GPU (instances opaques de la caméra, segment au début du
    /// tampon), appels indirects par maillage, et occulteurs (les plus gros objets opaques
    /// et rigides à l'écran) ajoutés en segment à part.
    pub(super) fn main_occlusion(
        &self,
        (order, keys, spheres): (&[&ModelInstance], &[u128], &[Sphere]),
        (list, groups): (&[u32], &[DrawGroup]),
        (eye, focal): (Vec3, f32),
        (raw, slot_of): (&mut Vec<u32>, &[u32]),
        max_raw: usize,
    ) -> MainOcclusion {
        let mut first_entry = Vec::with_capacity(groups.len());
        let mut candidates = Vec::with_capacity(list.len());
        let mut group_starts = Vec::new();
        let mut group_first = Vec::new();
        let mut group_sizes = Vec::new();
        let mut entries = Vec::new();
        let mut occluders: Vec<(f32, u32, u8)> = Vec::new();
        let mut pieces = Vec::new();
        let mut tested = 0usize;
        for g in groups {
            let Some(model) = self
                .models
                .get(g.model.0 as usize)
                .filter(|_| !g.transparent)
            else {
                first_entry.push(None);
                continue;
            };
            let gpu_group = group_starts.len() as u32;
            group_starts.push(g.range.start);
            group_first.push(tested as u32);
            // Phase 92 : les appels indirects dessinent le niveau de détail du groupe.
            let meshes = model.level(g.lod);
            group_sizes.push((
                g.range.len() as u32,
                meshes
                    .iter()
                    .map(|m| u64::from(m.index_count / 3))
                    .sum::<u64>(),
            ));
            first_entry.push(Some((entries.len() as u32, meshes.len() as u32)));
            entries.extend(meshes.iter().map(|m| ArgEntry {
                group: gpu_group,
                index_count: m.index_count,
            }));
            // Boîte de test : exacte pour un modèle rigide, celle de la sphère (agrandie
            // pour les os et blend shapes) sinon ; lo > hi : bornes inconnues, gardé.
            let deformable = model.is_animated() || !model.morph_names.is_empty();
            let (lo, hi) = model.bounds;
            // Coque de contour : elle dépasse de la boîte du modèle, donc jamais écartée.
            let exact = !deformable && lo.cmple(hi).all() && lo.is_finite() && hi.is_finite();
            // Un occulteur doit cacher exactement sa forme : ni os, ni blend shapes, ni
            // shader de matériau (qui pourrait jeter des pixels).
            let rigid = g.shader.is_none() && !deformable;
            let bounds = exact.then_some(model.bounds);
            let mut from = g.range.start;
            while from < g.range.end {
                let to = g.range.end.min(from + 2048);
                pieces.push((gpu_group, g, bounds, rigid, from..to));
                from = to;
            }
            tested += g.range.len();
        }
        // Phase 105 : boîtes et occulteurs par morceaux, répartis entre les fils.
        let done = par_jobs_if(tested, pieces.len(), |k| {
            let (group, g, bounds, rigid, range) = &pieces[k];
            let mut candidates = Vec::with_capacity(range.len());
            let mut occluders: Vec<(f32, u32, u8)> = Vec::new();
            for slot in range.clone() {
                let Some(&i) = list.get(slot as usize) else {
                    continue;
                };
                let sphere = spheres[i as usize];
                let (lo, hi) = if g.outline {
                    (Vec3::ONE, Vec3::ZERO)
                } else if let Some(bounds) = *bounds {
                    world_box(&order[i as usize].transform, bounds)
                } else if sphere.radius >= 0.0 {
                    (
                        sphere.center - Vec3::splat(sphere.radius),
                        sphere.center + Vec3::splat(sphere.radius),
                    )
                } else {
                    (Vec3::ONE, Vec3::ZERO)
                };
                candidates.push(Candidate {
                    lo: lo.to_array(),
                    group: *group,
                    hi: hi.to_array(),
                    src: slot,
                });
                if *rigid && sphere.radius > 0.0 {
                    let distance = sphere.center.distance(eye).max(sphere.radius);
                    let pixels = 2.0 * sphere.radius * focal / distance;
                    if pixels >= OCCLUDER_MIN_PX {
                        occluders.push((pixels, i, g.lod));
                    }
                }
            }
            (candidates, occluders)
        });
        for (c, o) in done {
            candidates.extend(c);
            occluders.extend(o);
        }
        if occluders.len() > MAX_OCCLUDERS {
            occluders.select_nth_unstable_by(MAX_OCCLUDERS - 1, |a, b| b.0.total_cmp(&a.0));
            occluders.truncate(MAX_OCCLUDERS);
        }
        // Même niveau de détail que la passe principale : le modèle complet peut dépasser du
        // modèle simplifié et cacher un objet que l'image montre.
        let mut occluder_list: Vec<(u32, u8)> = occluders.iter().map(|o| (o.1, o.2)).collect();
        if raw.len() + occluder_list.len() > max_raw {
            occluder_list.clear();
        }
        occluder_list.sort_unstable_by_key(|&(i, lod)| (keys[i as usize], lod, i));
        let (occluder_list, occluder_lods): (Vec<u32>, Vec<u8>) = occluder_list.into_iter().unzip();
        let start = raw.len() as u32;
        raw.extend(occluder_list.iter().map(|&i| slot_of[i as usize]));
        MainOcclusion {
            first_entry,
            candidates,
            group_starts,
            group_first,
            group_sizes,
            entries,
            occluders: groups_of(order, keys, (&occluder_list, &occluder_lods), start),
            main_len: list.len() as u32,
        }
    }

    /// Phase 93 : pré-passe des occulteurs puis pyramide, tri GPU et arguments indirects.
    pub(super) fn record_occlusion(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        culled: &CulledViews,
        view_proj: Mat4,
        (size, samples): ((u32, u32), u32),
    ) {
        let (Some(mut occlusion), Some(work)) = (self.occlusion.take(), culled.occlusion.as_ref())
        else {
            return;
        };
        occlusion.ensure_targets(&gpu.device, size, samples);
        gpu.queue.write_buffer(
            &self.shadow_buffer,
            u64::from(OCCLUDER_SLOT) * SLOT_STRIDE,
            bytemuck::bytes_of(&view_proj.to_cols_array_2d()),
        );
        occlusion.prepare(
            gpu,
            &OcclusionInput {
                candidates: &work.candidates,
                group_starts: &work.group_starts,
                group_first: &work.group_first,
                group_sizes: &work.group_sizes,
                entries: &work.entries,
                view_proj,
                test: true,
            },
            work.main_len,
        );
        self.occluder_prepass(encoder, &occlusion, &work.occluders, samples);
        occlusion.record(&gpu.device, encoder, &self.instances, work.main_len);
        self.occlusion = Some(occlusion);
    }

    /// Profondeur des occulteurs seuls, lus dans `self.instances`. Faux si le pipeline de ce
    /// nombre d'échantillons n'est pas prêt : rien n'a été dessiné.
    pub(super) fn occluder_prepass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        occlusion: &Occlusion,
        occluders: &[DrawGroup],
        samples: u32,
    ) -> bool {
        let (Some(depth), Some(pipeline)) = (
            occlusion.depth_view(),
            for_samples(&self.occluder_pipelines, samples),
        ) else {
            return false;
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("se_render.occluder_prepass"),
            color_attachments: &[],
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
        pass.set_bind_group(0, &self.groups.shadow, &[slot_offset(OCCLUDER_SLOT)]);
        self.draw_models(&mut pass, occluders, [pipeline, pipeline], None, false);
        true
    }

    /// Phase 93 : compteurs d'occlusion lus sur le GPU (deux images de retard) dans le
    /// profil ; met l'occlusion en pause quand elle ne cache presque rien.
    pub(super) fn fill_occlusion_profile(&mut self) {
        let Some(occlusion) = self.occlusion.as_mut() else {
            return;
        };
        if let Some(c) = occlusion.take_fresh()
            && c.tested > 0
            && (c.tested - c.visible.min(c.tested)) * OCCLUSION_MIN_SHARE < c.tested
        {
            self.occlusion_pause = OCCLUSION_PAUSE_FRAMES;
        }
        self.profile.occlusion_paused = self.occlusion_pause > 0;
        if !self.profile.occlusion {
            return;
        }
        if let Some(OcclusionCounts {
            tested,
            visible,
            triangles_hidden,
        }) = occlusion.last_counts()
        {
            self.profile.main_tested = tested;
            self.profile.main_occluded = tested.saturating_sub(visible);
            self.profile.triangles_occluded = triangles_hidden;
        }
    }
}
