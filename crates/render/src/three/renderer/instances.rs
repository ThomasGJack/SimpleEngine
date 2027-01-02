//! Instances envoyées au GPU : matières modifiées, animations et ordre de dessin.

use super::*;

/// Phase 105 : matériaux déjà écrits à cette image, retrouvés par leur couleur : une ville de
/// 200 000 objets n'a que quelques dizaines de matériaux différents. Une collision écrit
/// simplement le matériau une fois de plus.
struct OverrideCache {
    /// Indice dans la liste des matériaux (`u32::MAX` : case libre).
    slots: [u32; 256],
}

impl Default for OverrideCache {
    fn default() -> Self {
        Self {
            slots: [u32::MAX; 256],
        }
    }
}

impl OverrideCache {
    /// Indice de `material` dans `out`, où il est ajouté s'il n'y est pas déjà.
    fn place(
        &mut self,
        material: &MaterialOverride,
        extent: impl FnOnce() -> (Vec3, Vec3),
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
        if out
            .get(*slot as usize)
            .is_some_and(|o| bytemuck::bytes_of(o) == bytemuck::bytes_of(&entry))
        {
            return *slot;
        }
        out.push(entry);
        *slot = next;
        next
    }
}

/// Où commencent les matériaux de chaque bloc d'instances dans le tampon du GPU.
struct MaterialBlocks {
    /// Instances par bloc.
    chunk: usize,
    /// Matériaux des blocs précédents.
    first: Vec<u32>,
}

/// Écrit `base[k]` pour chaque `k` de `list` dans le tampon d'instances, directement dans la
/// mémoire de transfert et en parallèle : les dizaines de mégaoctets d'une grosse scène ne sont
/// copiés qu'une fois.
fn write_instances(
    gpu: &GpuContext,
    buffer: &wgpu::Buffer,
    (base, materials): (&[InstanceRaw], &MaterialBlocks),
    list: &[u32],
) {
    const SIZE: usize = std::mem::size_of::<InstanceRaw>();
    let Some(size) = wgpu::BufferSize::new((list.len() * SIZE) as u64) else {
        return;
    };
    let Some(mut view) = gpu.queue.write_buffer_with(buffer, 0, size) else {
        return; // taille refusée : l'erreur est déjà signalée par wgpu
    };
    // Pages de taille fixe : wgpu n'autorise qu'elles à passer d'un fil à l'autre.
    const PAGE: usize = 256;
    let bytes = |k: &u32| {
        let k = *k as usize;
        let mut r = base[k];
        if r.joints[2] != 0 {
            r.joints[2] += materials.first[k / materials.chunk];
        }
        bytemuck::cast::<InstanceRaw, [u8; SIZE]>(r)
    };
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

/// Objets dans l'ordre de dessin, leurs clés et leurs sphères ; places changées depuis la dernière
/// image, si on les connaît.
type Ordered<'a> = (
    &'a [&'a ModelInstance],
    &'a [u128],
    &'a [Sphere],
    Option<&'a [u32]>,
);

impl Renderer3d {
    /// Phase 91 — Tamis : trie les instances pour chaque vue, prépare leurs données
    /// (poses, matériaux, blend shapes) une seule fois, et écrit le tampon d'instances :
    /// un segment par vue. Remplit les compteurs du profil.
    pub(super) fn upload_instances(
        &mut self,
        gpu: &GpuContext,
        frame: &Frame3d<'_>,
        (order, keys, spheres, moved): Ordered<'_>,
        (settings, plan, crowd_shadows): (&PostSettings, &LightingPlan, bool),
        (mut views, occlusion_focal): (Vec<CullView>, Option<f32>),
    ) -> CulledViews {
        let cull = settings.culling.enabled;
        self.cull_grid.follow(spheres, moved);
        let queries: Vec<(Frustum, SizeTest)> = views.iter().map(|v| (v.frustum, v.size)).collect();
        let mut lists: Vec<(Vec<u32>, ViewCounts)> =
            self.cull_grid.query_many(spheres, &queries, cull);
        if let Some(k) = views
            .iter()
            .position(|v| v.slot == COVER_SLOT && v.kind == ViewKind::Shadow)
        {
            // Ce qui bouge ou s'anime n'abrite pas de la pluie.
            let moving = cover::moving(frame);
            let models = &self.models;
            lists[k].0.retain(|&i| {
                let instance = order[i as usize];
                instance.morph_weights.is_none()
                    && !moving.contains(&std::ptr::from_ref(instance))
                    && !models
                        .get(instance.model.0 as usize)
                        .is_some_and(|m| m.is_animated())
            });
        }
        // Données d'instance des seules instances vues au moins une fois.
        // Ces tampons gardent leur mémoire d'une image à l'autre : avec 200 000 objets, demander
        // des dizaines de mégaoctets au système à chaque image coûtait plus que les remplir.
        let InstanceScratch {
            mut slot_of,
            mut base,
            mut raw,
            mut overrides,
        } = std::mem::take(&mut self.instance_scratch);
        slot_of.clear();
        slot_of.resize(order.len(), u32::MAX);
        raw.clear();
        // Phase 95 : cartes d'ombre inchangées gardées de l'image précédente ; leurs objets
        // n'ont pas besoin de données d'instance.
        let mut kept = self.decide_shadows(
            frame,
            (order, spheres),
            (&lists, &views),
            (settings, plan, crowd_shadows),
        );
        // Chaque morceau de cascade à refaire est une vue de plus, avec ses seuls objets.
        for piece in &mut kept.pieces {
            let Some(whole) = views
                .iter()
                .find(|v| v.slot == piece.cascade && v.kind == ViewKind::Shadow)
            else {
                continue;
            };
            let slot = piece.slot;
            views.push(CullView { slot, ..*whole });
            let list = std::mem::take(&mut piece.list);
            let counts = ViewCounts {
                kept: list.len() as u32,
                ..ViewCounts::default()
            };
            lists.push((list, counts));
        }
        let views = views.as_slice();
        for ((list, _), v) in lists.iter().zip(views) {
            if v.kind == ViewKind::Shadow && kept.reused.contains_key(&v.slot) {
                continue;
            }
            for &i in list {
                slot_of[i as usize] = 0;
            }
        }
        let mut pose: Vec<Mat4> = vec![Mat4::IDENTITY];
        // Place 0 : aucune forme active.
        let mut weights: Vec<f32> = vec![0.0];
        let needed: Vec<u32> = par_chunks(&slot_of, |part, start| {
            (start as u32..)
                .zip(part)
                .filter(|(_, slot)| **slot != u32::MAX)
                .map(|(i, _)| i)
                .collect::<Vec<u32>>()
        })
        .concat();
        for (k, &index) in needed.iter().enumerate() {
            slot_of[index as usize] = k as u32;
        }
        // Matrices (dont la normale, inversée) et matériaux en parallèle : chaque bloc remplit
        // sa liste de matériaux, mises bout à bout dans le tampon du GPU.
        base.resize(needed.len(), InstanceRaw::EMPTY);
        let chunk = chunk_for(needed.len());
        let blocks = needed.len().div_ceil(chunk);
        overrides.resize_with(blocks.max(overrides.len()), Vec::new);
        let parts: Vec<_> = needed
            .chunks(chunk)
            .zip(base.chunks_mut(chunk))
            .zip(&mut overrides)
            .collect();
        let models = &self.models;
        par_each(parts, |((ids, out), overrides)| {
            overrides.clear();
            let mut recent = OverrideCache::default();
            for (&i, r) in ids.iter().zip(out) {
                let instance = order[i as usize];
                *r = InstanceRaw::from_instance(instance);
                if let Some(material) = &instance.material {
                    let extent = || {
                        let (lo, hi) = models
                            .get(instance.model.0 as usize)
                            .map_or((Vec3::ZERO, Vec3::ONE), |m| m.bounds);
                        (lo, hi)
                    };
                    r.joints[2] = 1 + recent.place(material, extent, overrides);
                } else if models
                    .get(instance.model.0 as usize)
                    .is_some_and(|m| m.living)
                {
                    let look = frame.living_look(instance).copied().unwrap_or_default();
                    r.joints[2] = 1 + look.push(overrides);
                }
            }
        });
        // Entrée 0 : aucun matériau ; puis les cartes d'usure (phase 206) ; puis les blocs.
        let mut materials = MaterialBlocks {
            chunk,
            first: Vec::with_capacity(blocks),
        };
        let mut override_count = 1 + self.wear.entries();
        for block in &overrides[..blocks] {
            materials.first.push(override_count - 1);
            override_count += block.len() as u32;
        }
        // Os et blend shapes dans l'ordre (leurs tampons se remplissent à la suite).
        // Phase 94 : poses lointaines quantifiées et partagées.
        let mut poses = PoseCache {
            eye: frame.camera.position,
            far: settings.budget.far_update_m,
            shared: HashMap::new(),
            hits: 0,
            jobs: Vec::new(),
        };
        let mut skins = Vec::new();
        self.flesh.begin();
        se_anim::next_clip_frame();
        if self
            .models
            .iter()
            .any(|m| m.skeleton.is_some() || !m.morph_names.is_empty())
        {
            for (r, &index) in base.iter_mut().zip(&needed) {
                let instance = order[index as usize];
                let skin = flesh_cache::SkinKey::of(&self.models, instance);
                let ready = self.flesh.find(skin);
                self.finish_instance_raw(
                    r,
                    instance,
                    frame,
                    (&mut pose, &mut poses, &mut weights),
                    ready.is_some(),
                );
                if ready.is_some() || (skin.known() && r.joints[3] != 0) {
                    let job = flesh_cache::SkinJob {
                        skin,
                        bones: r.joints[0],
                        cells: r.joints[3],
                    };
                    skins.push((r, job));
                }
            }
        }
        let (skins, wanted): (Vec<_>, Vec<_>) = skins.into_iter().unzip();
        let models = &self.models;
        let places = self.flesh.reserve(gpu, &wanted, |model| {
            models
                .get(model as usize)
                .map_or(0, GpuModel::skinned_vertices)
        });
        // Phase 126 : poses calculées sur tous les cœurs, chacune à sa place.
        self.fill_poses(&poses.jobs, &mut pose);
        let poses_shared = poses.hits;
        let mut regroup = false;
        let room = self
            .flesh
            .make_room(&gpu.device, &self.joints, pose.len().max(256));
        if let Some(joints) = room {
            self.joints = joints;
            regroup = true;
        }
        for (r, place) in skins.into_iter().zip(places) {
            if let Some(place) = place {
                r.joints[3] = self.flesh.mark(place);
            }
        }
        let mut fresh_overrides = false;
        if override_count as usize > self.override_capacity {
            fresh_overrides = true;
            self.override_capacity = (override_count as usize).next_power_of_two();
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
            .write_buffer(&self.overrides, 0, bytemuck::bytes_of(&OverrideGpu::none()));
        if let Some((at, bytes)) = self.wear.upload(fresh_overrides) {
            let first = std::mem::size_of::<OverrideGpu>() as u64;
            gpu.queue.write_buffer(&self.overrides, first + at, bytes);
        }
        for (block, &first) in overrides.iter().zip(&materials.first) {
            if !block.is_empty() {
                let offset = u64::from(first + 1) * std::mem::size_of::<OverrideGpu>() as u64;
                gpu.queue
                    .write_buffer(&self.overrides, offset, bytemuck::cast_slice(block));
            }
        }

        // Un segment par vue dans le tampon d'instances.
        let total: usize = lists
            .iter()
            .zip(views)
            .filter(|(_, v)| !kept.reused.contains_key(&v.slot) || v.kind != ViewKind::Shadow)
            .map(|((l, _), _)| l.len())
            .sum();
        raw.reserve(total);
        let mut culled = CulledViews {
            kept,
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
        let eye = frame.camera.position;
        // Une tâche par suite de même clé : la vue de la caméra est la plus longue, et de loin.
        let mut jobs: Vec<(usize, std::ops::Range<usize>)> = Vec::new();
        for (index, v) in views.iter().enumerate() {
            if v.kind == ViewKind::Shadow && culled.kept.reused.contains_key(&v.slot) {
                continue;
            }
            let mut start = 0;
            for run in lists[index]
                .0
                .chunk_by(|&a, &b| keys[a as usize] == keys[b as usize])
            {
                jobs.push((index, start..start + run.len()));
                start += run.len();
            }
        }
        let runs = par_jobs_if(work, jobs.len(), |k| {
            let (index, range) = &jobs[k];
            let v = &views[*index];
            let mut list = lists[*index].0[range.clone()].to_vec();
            if v.kind == ViewKind::Main {
                sort_by_depth(keys, spheres, eye, &mut list);
            }
            let lods = view_lods(models, (order, keys, spheres), v.lod, &mut list);
            (list, lods)
        });
        let mut sorted: Vec<(Vec<u32>, Vec<u8>)> = lists
            .iter()
            .map(|(l, _)| (Vec::with_capacity(l.len()), Vec::with_capacity(l.len())))
            .collect();
        for ((index, _), (list, lods)) in jobs.iter().zip(runs) {
            sorted[*index].0.extend(list);
            sorted[*index].1.extend(lods);
        }
        for (index, v) in views.iter().enumerate() {
            let (list, lods) = &sorted[index];
            let counts = lists[index].1;
            if v.kind == ViewKind::Shadow && culled.kept.reused.contains_key(&v.slot) {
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
                    par_append(&mut raw, list, |i| slot_of[i as usize]);
                    written.push((index, start));
                    start
                }
            };
            let mut groups = groups_of(order, keys, (list, lods), start);
            if v.kind != ViewKind::Main {
                for g in groups.iter_mut().filter(|g| g.range.len() == 1) {
                    let first = list.get((g.range.start - start) as usize);
                    if let (Some(&i), Some(model)) = (first, self.models.get(g.model.0 as usize)) {
                        let at = order[i as usize].transform;
                        g.parts = (model.level(g.lod).iter().enumerate())
                            .filter_map(|(k, m)| {
                                Some((k, m.cells.as_ref()?.0.seen(&v.frustum, at)))
                            })
                            .collect();
                    }
                }
            }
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
                    for g in &groups {
                        if let Some(model) = self.models.get(g.model.0 as usize) {
                            let part = |k| g.parts.iter().find(|(i, _)| *i == k);
                            let one: u64 = (model.level(g.lod).iter().enumerate())
                                .map(|(k, m)| match part(k) {
                                    Some((_, p)) => p.iter().map(|r| r.len() as u64 / 3).sum(),
                                    None => u64::from(m.index_count / 3),
                                })
                                .sum();
                            profile.shadow_triangles += one * g.range.len() as u64;
                        }
                    }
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
        profile.shadow_sun_drawn = culled.kept.drawn;
        if raw.len() > self.instance_capacity {
            self.instance_capacity = raw.len().next_power_of_two();
            self.instances = Self::create_instance_buffer(&gpu.device, self.instance_capacity);
        }
        write_instances(gpu, &self.instances, (&base, &materials), &raw);
        self.instance_scratch = InstanceScratch {
            slot_of,
            base,
            raw,
            overrides,
        };
        self.profile = profile;
        culled
    }

    /// Complète les données GPU d'une instance animée : os (ajoutés à `pose`), blend shapes, et
    /// chair si sa peau n'est pas déjà calculée (`skin_ready`).
    fn finish_instance_raw(
        &self,
        r: &mut InstanceRaw,
        instance: &ModelInstance,
        frame: &Frame3d<'_>,
        (pose, poses, weights): (&mut Vec<Mat4>, &mut PoseCache, &mut Vec<f32>),
        skin_ready: bool,
    ) {
        let model = self.models.get(instance.model.0 as usize);
        let morph_count = model.map_or(0, |m| m.morph_names.len());
        if let Some([start, n]) = instance.morph_weights
            && n as usize == morph_count
            && let Some(all) = frame
                .morph_weights
                .get(start as usize..(start + n) as usize)
        {
            // Seules les formes actives partent au GPU : un visage en a une cinquantaine, dont une
            // dizaine bougent à la fois.
            let place = weights.len();
            weights.push(0.0);
            for (k, w) in all.iter().enumerate().filter(|(_, w)| w.abs() > 1e-3) {
                weights.extend([k as f32, *w]);
            }
            let active = (weights.len() - place - 1) / 2;
            if active > 0 {
                weights[place] = active as f32;
                r.joints[1] = place as u32;
            } else {
                weights.truncate(place);
            }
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
                if skin_ready {
                    return;
                }
                if let Some((flesh, look)) = frame.flesh(instance) {
                    r.joints[3] = pose.len() as u32 | look.bits();
                    pose.extend_from_slice(flesh);
                }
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
                poses.push(instance.model, AnimationPose { time, ..p }, skeleton, pose);
                return;
            }
            poses.push(instance.model, p, skeleton, pose);
        } else if model.is_some_and(|m| m.live) {
            // `LIVE_MESH` de `pbr.wgsl` : les rayons ne voient pas ce maillage.
            r.joints[3] = u32::MAX;
        }
    }

    /// Calcule dans `palette` les poses demandées, rangées dans l'ordre de leur place.
    pub(super) fn fill_poses(&self, wanted: &[WantedPose], palette: &mut [Mat4]) {
        let jobs: Vec<se_anim::PoseJob<'_>> = wanted
            .iter()
            .filter_map(|w| {
                Some(se_anim::PoseJob {
                    skeleton: self.models.get(w.model)?.skeleton.as_ref()?,
                    clip: w.pose.clip,
                    time: w.pose.time,
                    looping: w.pose.looping,
                    start: w.start,
                })
            })
            .collect();
        se_anim::sample_poses(&jobs, palette);
    }
}

/// Pose à calculer, avec sa place dans la palette d'os.
pub(super) struct WantedPose {
    model: usize,
    pose: AnimationPose,
    start: usize,
}

impl WantedPose {
    /// Réserve la place d'une pose à la fin de `palette`.
    pub(super) fn reserve(
        model: ModelId,
        pose: AnimationPose,
        skeleton: &Skeleton,
        palette: &mut Vec<Mat4>,
    ) -> Self {
        let start = palette.len();
        palette.resize(start + skeleton.joint_count(), Mat4::IDENTITY);
        Self {
            model: model.0 as usize,
            pose,
            start,
        }
    }
}

impl PoseCache {
    fn push(&mut self, model: ModelId, pose: AnimationPose, s: &Skeleton, to: &mut Vec<Mat4>) {
        self.jobs.push(WantedPose::reserve(model, pose, s, to));
    }
}
