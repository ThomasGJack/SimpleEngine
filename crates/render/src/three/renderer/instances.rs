//! Instances envoyées au GPU : matières modifiées, animations et ordre de dessin.

use super::*;

/// Phase 105 : matériaux déjà écrits à cette image, retrouvés par leur couleur : une ville de
/// 200 000 objets n'a que quelques dizaines de matériaux différents. Une collision écrit
/// simplement le matériau une fois de plus.
struct OverrideCache {
    /// Indice dans le tampon des matériaux (0 : case libre).
    slots: [u32; 256],
}

impl Default for OverrideCache {
    fn default() -> Self {
        Self { slots: [0; 256] }
    }
}

impl OverrideCache {
    /// Indice de `material` dans `out`, où il est ajouté s'il n'y est pas déjà.
    fn place(
        &mut self,
        material: &MaterialOverride,
        extent: impl FnOnce() -> (f32, f32),
        out: &mut Vec<OverrideGpu>,
    ) -> u32 {
        let next = out.len() as u32;
        if material.has_layers_or_style() {
            OverrideGpu::push(material, extent, out);
            return next;
        }
        let entry = OverrideGpu::from(material);
        let hash = [
            entry.base_color()[0],
            entry.base_color()[1],
            entry.base_color()[2],
            material.roughness,
        ]
        .iter()
        .fold(0u32, |h, v| {
            (h.rotate_left(5) ^ v.to_bits()).wrapping_mul(0x9E37_79B9)
        });
        let slot = &mut self.slots[(hash >> 24) as usize];
        if *slot != 0 && bytemuck::bytes_of(&out[*slot as usize]) == bytemuck::bytes_of(&entry) {
            return *slot;
        }
        out.push(entry);
        *slot = next;
        next
    }
}

/// Écrit `base[k]` pour chaque `k` de `list` dans le tampon d'instances, directement dans la
/// mémoire de transfert et en parallèle : les dizaines de mégaoctets d'une grosse scène ne sont
/// copiés qu'une fois.
fn write_instances(gpu: &GpuContext, buffer: &wgpu::Buffer, base: &[InstanceRaw], list: &[u32]) {
    const SIZE: usize = std::mem::size_of::<InstanceRaw>();
    let Some(size) = wgpu::BufferSize::new((list.len() * SIZE) as u64) else {
        return;
    };
    let Some(mut view) = gpu.queue.write_buffer_with(buffer, 0, size) else {
        return; // taille refusée : l'erreur est déjà signalée par wgpu
    };
    // Pages de taille fixe : wgpu n'autorise qu'elles à passer d'un fil à l'autre.
    const PAGE: usize = 256;
    let bytes = |k: &u32| bytemuck::cast::<InstanceRaw, [u8; SIZE]>(base[*k as usize]);
    let (pages, rest) = view.slice(..).into_chunks::<SIZE>().0.into_chunks::<PAGE>();
    let (full, last) = list.as_chunks::<PAGE>();
    rest.write_iter(last.iter().map(bytes));
    let mut pages = pages.into_iter().zip(full);
    let per_thread = chunk_for(list.len()).div_ceil(PAGE);
    let mut parts = Vec::new();
    loop {
        let part: Vec<_> = pages.by_ref().take(per_thread).collect();
        if part.is_empty() {
            break;
        }
        parts.push(part);
    }
    par_each(parts, |part| {
        for (out, ids) in part {
            let out: wgpu::WriteOnly<'_, [[u8; SIZE]]> = out.into();
            out.write_iter(ids.iter().map(bytes));
        }
    });
}

impl Renderer3d {
    /// Phase 91 — Tamis : trie les instances pour chaque vue, prépare leurs données
    /// (poses, matériaux, blend shapes) une seule fois, et écrit le tampon d'instances :
    /// un segment par vue. Remplit les compteurs du profil.
    pub(super) fn upload_instances(
        &mut self,
        gpu: &GpuContext,
        frame: &Frame3d<'_>,
        (order, keys, spheres): (&[&ModelInstance], &[u128], &[Sphere]),
        (settings, plan, crowd_shadows): (&PostSettings, &LightingPlan, bool),
        (views, occlusion_focal): (&[CullView], Option<f32>),
    ) -> CulledViews {
        let cull = settings.culling.enabled;
        self.cull_grid.build(spheres);
        let queries: Vec<(Frustum, SizeTest)> = views.iter().map(|v| (v.frustum, v.size)).collect();
        let lists: Vec<(Vec<u32>, ViewCounts)> = self.cull_grid.query_many(spheres, &queries, cull);
        // Données d'instance des seules instances vues au moins une fois.
        // Ces tampons gardent leur mémoire d'une image à l'autre : avec 200 000 objets, demander
        // des dizaines de mégaoctets au système à chaque image coûtait plus que les remplir.
        let InstanceScratch {
            mut slot_of,
            mut base,
            mut raw,
        } = std::mem::take(&mut self.instance_scratch);
        slot_of.clear();
        slot_of.resize(order.len(), u32::MAX);
        raw.clear();
        // Phase 95 : cartes d'ombre inchangées gardées de l'image précédente ; leurs objets
        // n'ont pas besoin de données d'instance.
        let reused = self.decide_shadows(
            frame,
            order,
            (&lists, views),
            (settings, plan, crowd_shadows),
        );
        for ((list, _), v) in lists.iter().zip(views) {
            if v.kind == ViewKind::Shadow && reused.contains_key(&v.slot) {
                continue;
            }
            for &i in list {
                slot_of[i as usize] = 0;
            }
        }
        let mut pose: Vec<Mat4> = vec![Mat4::IDENTITY];
        let mut overrides: Vec<OverrideGpu> = vec![OverrideGpu::none()];
        let mut weights: Vec<f32> = vec![0.0; MAX_MORPH_TARGETS];
        weights.extend_from_slice(frame.morph_weights);
        // Matrices (dont la normale, inversée) en parallèle, puis os et matériaux dans
        // l'ordre (leurs tampons se remplissent à la suite).
        let needed: Vec<u32> = (0..order.len() as u32)
            .filter(|&i| slot_of[i as usize] != u32::MAX)
            .collect();
        par_fill(&mut base, needed.len(), |k| {
            InstanceRaw::from_instance(order[needed[k] as usize])
        });
        // Phase 94 : poses lointaines quantifiées et partagées.
        let mut poses = PoseCache {
            eye: frame.camera.position,
            far: settings.budget.far_update_m,
            shared: HashMap::new(),
            hits: 0,
        };
        let mut recent = OverrideCache::default();
        for (k, &index) in needed.iter().enumerate() {
            slot_of[index as usize] = k as u32;
            self.finish_instance_raw(
                &mut base[k],
                order[index as usize],
                frame,
                (&mut pose, &mut poses),
                (&mut overrides, &mut recent),
            );
        }
        let poses_shared = poses.hits;
        let mut regroup = false;
        if pose.len() > self.joint_capacity {
            self.joint_capacity = pose.len().next_power_of_two();
            self.joints = joint_buffer(&gpu.device, self.joint_capacity);
            regroup = true;
        }
        if overrides.len() > self.override_capacity {
            self.override_capacity = overrides.len().next_power_of_two();
            self.overrides = override_buffer(&gpu.device, self.override_capacity);
            regroup = true;
        }
        if weights.len() > self.morph_weight_capacity {
            self.morph_weight_capacity = weights.len().next_power_of_two();
            self.morph_weights = weight_buffer(&gpu.device, self.morph_weight_capacity);
            regroup = true;
        }
        if regroup {
            self.groups_dirty = true;
        }
        gpu.queue
            .write_buffer(&self.morph_weights, 0, bytemuck::cast_slice(&weights));
        let pose_cols: Vec<[[f32; 4]; 4]> = pose.iter().map(Mat4::to_cols_array_2d).collect();
        gpu.queue
            .write_buffer(&self.joints, 0, bytemuck::cast_slice(&pose_cols));
        gpu.queue
            .write_buffer(&self.overrides, 0, bytemuck::cast_slice(&overrides));

        // Un segment par vue dans le tampon d'instances.
        let total: usize = lists
            .iter()
            .zip(views)
            .filter(|(_, v)| !reused.contains_key(&v.slot) || v.kind != ViewKind::Shadow)
            .map(|((l, _), _)| l.len())
            .sum();
        raw.reserve(total);
        let mut culled = CulledViews {
            reused,
            ..CulledViews::default()
        };
        let mut profile = RenderProfile {
            instances: order.len() as u32,
            far_poses_shared: poses_shared,
            hlod_cells: self.hlod_stats.0,
            hlod_merged: self.hlod_stats.1,
            ..RenderProfile::default()
        };
        // Taille maximale du tampon d'instances : au-delà, les vues secondaires (ombres,
        // sondes) qui ne tiennent plus sont sautées plutôt que de planter.
        let max_raw = (gpu.device.limits().max_buffer_size
            / std::mem::size_of::<InstanceRaw>() as u64) as usize;
        // Segments déjà écrits (vues secondaires de même contenu : un seul segment).
        let mut written: Vec<(usize, u32)> = Vec::new();
        // Phase 92 : niveau de détail de chaque instance dans chaque vue ; dans chaque suite de
        // même clé, les instances sont regroupées par niveau (tri stable : la vue principale
        // garde son ordre de profondeur à l'intérieur d'un niveau). Une vue par fil.
        let work = lists.iter().map(|(l, _)| l.len()).sum();
        let models = &self.models;
        let sorted: Vec<(Vec<u32>, Vec<u8>)> = par_jobs_if(work, views.len(), |index| {
            let v = &views[index];
            if v.kind == ViewKind::Shadow && culled.reused.contains_key(&v.slot) {
                return (Vec::new(), Vec::new());
            }
            let mut list = lists[index].0.clone();
            if v.kind == ViewKind::Main {
                sort_by_depth(keys, spheres, frame.camera.position, &mut list);
            }
            let lods = view_lods(models, (order, keys, spheres), v.lod, &mut list);
            (list, lods)
        });
        for (index, v) in views.iter().enumerate() {
            let (list, lods) = &sorted[index];
            let counts = lists[index].1;
            if v.kind == ViewKind::Shadow && culled.reused.contains_key(&v.slot) {
                continue;
            }
            let same = (v.kind != ViewKind::Main)
                .then(|| {
                    written
                        .iter()
                        .find(|(w, _)| {
                            views[*w].kind != ViewKind::Main && sorted[*w] == sorted[index]
                        })
                        .map(|&(_, start)| start)
                })
                .flatten();
            let start = match same {
                Some(start) => start,
                None if raw.len() + list.len() > max_raw && v.kind != ViewKind::Main => {
                    if !self.warned_instances {
                        eprintln!(
                            "[rendu] tampon d'instances plein ({} instances au plus) : des vues d'ombre ou de sonde sont sautées",
                            max_raw
                        );
                        self.warned_instances = true;
                    }
                    continue;
                }
                None => {
                    let start = raw.len() as u32;
                    raw.extend(list.iter().map(|&i| slot_of[i as usize]));
                    written.push((index, start));
                    start
                }
            };
            let groups = groups_of(order, keys, (list, lods), start);
            if v.kind == ViewKind::Main {
                profile.main_lod = lods.iter().filter(|&&l| l > 0).count() as u32;
            }
            match v.kind {
                ViewKind::Main => {
                    profile.main_drawn = counts.kept;
                    profile.main_outside = counts.outside;
                    profile.main_small = counts.small;
                    for g in &groups {
                        if let Some(model) = self.models.get(g.model.0 as usize) {
                            let n = g.range.len() as u64;
                            let calls = if g.outline && !g.transparent { 2 } else { 1 };
                            let meshes = model.level(g.lod);
                            profile.draw_calls += meshes.len() as u32 * calls;
                            profile.triangles += meshes
                                .iter()
                                .map(|m| u64::from(m.index_count / 3) * n)
                                .sum::<u64>();
                        }
                    }
                    // Phase 93 : candidats du tri GPU et occulteurs de la pré-passe.
                    let fits = list.len() as u64 * INSTANCE_BYTES
                        <= gpu.device.limits().max_storage_buffer_binding_size;
                    if let Some(focal) = occlusion_focal.filter(|_| fits && start == 0) {
                        let work = self.main_occlusion(
                            (order, keys, spheres),
                            (list, &groups),
                            (frame.camera.position, focal),
                            (&mut raw, &slot_of),
                            max_raw,
                        );
                        profile.occlusion = true;
                        profile.occluders =
                            work.occluders.iter().map(|g| g.range.len() as u32).sum();
                        culled.occlusion = Some(work);
                    }
                    culled.main = groups;
                    culled.visible.clone_from(list);
                }
                ViewKind::Shadow => {
                    profile.shadow_drawn += counts.kept;
                    profile.shadow_culled += counts.outside + counts.small;
                    culled.shadows.insert(v.slot, groups);
                }
                ViewKind::Capture => {
                    profile.capture_drawn += counts.kept;
                    profile.capture_culled += counts.outside + counts.small;
                    culled.captures.insert(v.slot, groups);
                }
            }
        }
        profile.views = views.len() as u32;
        let cache = self.shadow_cache.counts;
        profile.shadow_maps_rendered = cache.rendered;
        profile.shadow_maps_reused = cache.reused;
        profile.shadow_maps_deferred = cache.deferred;
        if raw.len() > self.instance_capacity {
            self.instance_capacity = raw.len().next_power_of_two();
            self.instances = Self::create_instance_buffer(&gpu.device, self.instance_capacity);
        }
        write_instances(gpu, &self.instances, &base, &raw);
        self.instance_scratch = InstanceScratch { slot_of, base, raw };
        self.profile = profile;
        culled
    }

    /// Complète les données GPU d'une instance : os (ajoutés à `pose`), matériau (ajouté à
    /// `overrides`), blend shapes.
    fn finish_instance_raw(
        &self,
        r: &mut InstanceRaw,
        instance: &ModelInstance,
        frame: &Frame3d<'_>,
        (pose, poses): (&mut Vec<Mat4>, &mut PoseCache),
        (overrides, recent): (&mut Vec<OverrideGpu>, &mut OverrideCache),
    ) {
        if let Some(material) = &instance.material {
            let extent = || {
                let (lo, hi) = self
                    .model_bounds(instance.model)
                    .unwrap_or((Vec3::ZERO, Vec3::ONE));
                (lo.y, hi.y)
            };
            r.joints[2] = recent.place(material, extent, overrides);
        }
        let model = self.models.get(instance.model.0 as usize);
        let morph_count = model.map_or(0, |m| m.morph_names.len());
        if let Some([start, n]) = instance.morph_weights
            && n as usize == morph_count
            && (start + n) as usize <= frame.morph_weights.len()
        {
            r.joints[1] = MAX_MORPH_TARGETS as u32 + start;
        }
        if let Some(skeleton) = model.and_then(|m| m.skeleton.as_ref()) {
            r.joints[0] = pose.len() as u32;
            if let Some(joints) = instance
                .joints
                .filter(|[_, n]| *n as usize == skeleton.joint_count())
                .and_then(|[start, n]| {
                    frame
                        .joint_palette
                        .get(start as usize..(start as usize + n as usize))
                })
            {
                pose.extend_from_slice(joints);
                return;
            }
            let p = instance.pose.unwrap_or(AnimationPose {
                clip: None,
                time: 0.0,
                looping: true,
            });
            // Phase 94 : au loin, temps arrondi à 15 puis 7,5 Hz et pose partagée entre les
            // instances du même clip au même instant.
            let distance = instance.transform.w_axis.truncate().distance(poses.eye);
            let period = far_update_period(distance, poses.far);
            if period > 0.0 && p.time.is_finite() {
                let time = (p.time / period).floor() * period;
                let key = (
                    instance.model.0,
                    p.clip.map_or(u32::MAX, |c| c as u32),
                    time.to_bits(),
                    p.looping,
                );
                if let Some(&start) = poses.shared.get(&key) {
                    r.joints[0] = start;
                    poses.hits += 1;
                    return;
                }
                poses.shared.insert(key, r.joints[0]);
                skeleton.sample_pose(p.clip, time, p.looping, pose);
                return;
            }
            skeleton.sample_pose(p.clip, p.time, p.looping, pose);
        }
    }
}
