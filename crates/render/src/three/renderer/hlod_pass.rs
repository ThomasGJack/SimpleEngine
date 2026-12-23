//! Décor lointain fusionné (HLOD) : choix des carrés et remplacement des objets.

use super::*;

impl Renderer3d {
    /// Phase 92 : HLOD. Met à jour les carrés (signature, stabilité), fait fusionner
    /// les carrés lointains sur d'autres fils, et renvoie les indices des
    /// instances encore dessinées une à une (`None` = toutes) et les instances des carrés
    /// fusionnés.
    pub(super) fn hlod_pass(
        &mut self,
        gpu: &GpuContext,
        frame: &Frame3d<'_>,
        settings: &PostSettings,
        focal: f32,
    ) -> Result<(Option<Vec<u32>>, Vec<ModelInstance>), RenderError> {
        let distance = settings.culling.hlod_distance;
        self.hlod_stats = (0, 0);
        self.hlod.pending = PendingGrid::default();
        self.hlod.held = hlod::HeldCells::default();
        // Image isolée : objets d'origine. Les carrés fusionnés dépendent des images d'avant
        // (stabilité, distance de fusion) ; la capture en dépendrait aussi.
        if !frame.continuous {
            return Ok((None, Vec::new()));
        }
        if !settings.culling.enabled || distance <= 0.0 {
            let HlodCache { cells, free, .. } = &mut self.hlod;
            free.extend(
                cells
                    .drain()
                    .filter_map(|(_, c)| c.built.map(|(_, id)| id))
                    .filter(|id| *id != hlod::EMPTY),
            );
            return Ok((None, Vec::new()));
        }
        let models = &self.models;
        // Carré, empreinte et rayon de chaque instance (None : jamais fusionnée).
        let mut info = std::mem::take(&mut self.hlod_scratch);
        par_fill(&mut info, frame.instances.len(), |index| {
            let i = &frame.instances[index];
            let (transparent, layers_and_style, shader, outline, _, lamp) = draw_key(i);
            let model = models.get(i.model.0 as usize)?;
            if transparent
                || lamp
                || layers_and_style
                || shader.is_some()
                || outline
                || i.pose.is_some()
                || i.joints.is_some()
                || i.morph_weights.is_some()
                || model.hlod_source.is_none()
                || i.material.as_ref().is_some_and(|m| {
                    m.shading != ShadingModel::Standard
                        || m.pattern != SurfacePattern::None
                        || m.toon
                        || m.emissive != [0.0; 3]
                })
            {
                return None;
            }
            let center = i
                .transform
                .transform_point3((model.bounds.0 + model.bounds.1) * 0.5);
            let scale = i
                .transform
                .x_axis
                .truncate()
                .length()
                .max(i.transform.y_axis.truncate().length())
                .max(i.transform.z_axis.truncate().length());
            Some((
                hlod::hlod_cell(center),
                hlod::instance_hash(i),
                center,
                model.radius * scale,
            ))
        });
        // Cumul par carré dans une grille dense (bien plus rapide qu'une table de hachage
        // sur des centaines de milliers d'objets) ; au-delà de 4 M de carrés, pas de HLOD.
        let (mut min, mut max) = ((i32::MAX, i32::MAX), (i32::MIN, i32::MIN));
        for (lo, hi) in par_chunks(&info, |part, _| {
            let (mut lo, mut hi) = ((i32::MAX, i32::MAX), (i32::MIN, i32::MIN));
            for (cell, ..) in part.iter().flatten() {
                lo = (lo.0.min(cell.0), lo.1.min(cell.1));
                hi = (hi.0.max(cell.0), hi.1.max(cell.1));
            }
            (lo, hi)
        }) {
            min = (min.0.min(lo.0), min.1.min(lo.1));
            max = (max.0.max(hi.0), max.1.max(hi.1));
        }
        let width = i64::from(max.0) - i64::from(min.0) + 1;
        let depth = i64::from(max.1) - i64::from(min.1) + 1;
        if min.0 > max.0 || width * depth > 1 << 22 {
            self.hlod_scratch = info;
            return Ok((None, Vec::new()));
        }
        let width = width as usize;
        let slot = |cell: (i32, i32)| (cell.0 - min.0) as usize + (cell.1 - min.1) as usize * width;
        let empty = (0_u64, Vec3::splat(f32::MAX), Vec3::splat(f32::MIN), 0_u32);
        let cells_count = width * depth as usize;
        self.hlod.pending = PendingGrid::new(min, (width, depth as usize));
        let mut grid: Vec<(u64, Vec3, Vec3, u32)> = vec![empty; cells_count];
        for part in par_chunks(&info, |part, _| {
            let mut local = vec![empty; cells_count];
            for (cell, hash, center, radius) in part.iter().flatten() {
                let e = &mut local[slot(*cell)];
                e.0 = e.0.wrapping_add(*hash);
                e.1 = e.1.min(*center - Vec3::splat(*radius));
                e.2 = e.2.max(*center + Vec3::splat(*radius));
                e.3 += 1;
            }
            local
        }) {
            for (e, l) in grid.iter_mut().zip(part) {
                e.0 = e.0.wrapping_add(l.0);
                e.1 = e.1.min(l.1);
                e.2 = e.2.max(l.2);
                e.3 += l.3;
            }
        }
        let seen: HashMap<(i32, i32), (u64, Vec3, Vec3, u32)> = grid
            .iter()
            .enumerate()
            .filter(|(_, e)| e.3 > 0)
            .map(|(k, e)| {
                let cell = (min.0 + (k % width) as i32, min.1 + (k / width) as i32);
                (cell, *e)
            })
            .collect();
        // Phase 113 : l'origine a changé, pas les objets : les fusions restent bonnes.
        for (key, (signature, ..)) in &seen {
            let moved = self
                .hlod
                .cells
                .get_mut(key)
                .is_some_and(|c| std::mem::take(&mut c.moved));
            if moved {
                self.hlod.renew(*key, *signature);
            }
        }
        // Carrés disparus : leurs modèles fusionnés sont libérés.
        let HlodCache {
            cells,
            free,
            pending,
            ..
        } = &mut self.hlod;
        cells.retain(|key, c| {
            let keep = seen.contains_key(key);
            if !keep
                && let Some((_, id)) = c.built
                && id != hlod::EMPTY
            {
                free.push(id);
            }
            keep
        });
        let eye = frame.camera.position;
        let mut active: Vec<(i32, i32)> = Vec::new();
        let mut to_build: Vec<(i32, i32)> = Vec::new();
        for (key, (signature, lo, hi, count)) in &seen {
            let fresh = !cells.contains_key(key);
            let cell = cells.entry(*key).or_default();
            if cell.signature == *signature {
                cell.stable = cell.stable.saturating_add(1);
            } else {
                cell.signature = *signature;
                cell.stable = 0;
                cell.changed |= !fresh;
            }
            cell.bounds = (*lo, *hi);
            let d = eye.clamp(*lo, *hi).distance(eye);
            if d <= distance || *count < 2 {
                cell.in_rays = true;
                continue;
            }
            if cell.stable < hlod::STABLE_FRAMES {
                // Décor tout juste apparu : il sera fusionné dans quelques images, ses objets
                // attendent déjà hors de la structure des rayons (y mettre 200 000 objets pour
                // huit images donnait les images les plus lentes). Un carré dont le contenu
                // bouge garde les siens.
                cell.in_rays |= cell.changed;
                if !cell.in_rays {
                    pending.set(*key, true);
                }
                continue;
            }
            match cell.built {
                // Fusion à jour ; refaite si la caméra a beaucoup bougé (gardée en attendant).
                Some((built, _)) if built == *signature => {
                    active.push(*key);
                    if !cell.fits(d) {
                        to_build.push(*key);
                    }
                }
                _ => {
                    to_build.push(*key);
                    pending.set(*key, !cell.in_rays);
                }
            }
        }
        // Nouveaux carrés d'abord, puis les plus proches : ce sont ceux qui coûtent le plus
        // en objets séparés.
        let rank = |k: &(i32, i32)| {
            let (lo, hi) = cells.get(k).map_or((eye, eye), |c| c.bounds);
            let refresh = active.contains(k);
            (refresh, eye.clamp(lo, hi).distance_squared(eye))
        };
        to_build.sort_by(|a, b| {
            let (ra, rb) = (rank(a), rank(b));
            ra.0.cmp(&rb.0).then(ra.1.total_cmp(&rb.1))
        });
        // Phase 105 : fusions finies sur les autres fils. Une fenêtre n'attend jamais : une fusion
        // peut durer plus d'une seconde sur un petit processeur.
        let (mut done, mut running) = (Vec::new(), Vec::new());
        for mut merge in std::mem::take(&mut self.hlod.merges) {
            merge.age += 1;
            if merge.result.is_finished() || (self.patient && merge.age >= hlod::MERGE_MAX_AGE) {
                done.push(merge);
            } else {
                running.push(merge);
            }
        }
        for merge in done {
            let key = merge.cell;
            let Some(result) = merge.result.wait() else {
                continue;
            };
            let current = self
                .hlod
                .cells
                .get(&key)
                .filter(|c| c.signature == merge.signature)
                .map(|c| c.built.map(|(_, id)| id).filter(|id| *id != hlod::EMPTY));
            let Some(old) = current else {
                continue; // le carré a changé ou disparu pendant la fusion
            };
            self.hlod.pending.set(key, false);
            to_build.retain(|k| *k != key);
            let id = match result {
                // Rien de visible à cette distance : carré vide, ses objets sont écartés.
                None => {
                    self.hlod.free.extend(old);
                    hlod::EMPTY
                }
                Some((merged, parts)) => {
                    let slot = old.or_else(|| self.hlod.free.pop());
                    self.upload_model(gpu, &merged, UploadKind::Hlod(slot, parts))?
                }
            };
            if let Some(cell) = self.hlod.cells.get_mut(&key) {
                cell.built = Some((merge.signature, id));
                cell.built_distance = merge.distance;
                if !active.contains(&key) {
                    active.push(key);
                }
            }
        }
        // Nouvelles fusions sur les fils libres.
        to_build.retain(|key| running.iter().all(|m| m.cell != *key));
        to_build.truncate(hlod::MERGES_AT_ONCE.saturating_sub(running.len()));
        // Objets des carrés choisis, en un seul parcours, dans l'ordre de la scène.
        let mut members: Vec<Vec<ModelInstance>> = vec![Vec::new(); to_build.len()];
        if !to_build.is_empty() {
            let found = par_chunks(&info, |part, start| {
                let mut found: Vec<(usize, usize)> = Vec::new();
                for (index, i) in part.iter().enumerate() {
                    if let Some(i) = i
                        && let Some(k) = to_build.iter().position(|key| *key == i.0)
                    {
                        found.push((k, start + index));
                    }
                }
                found
            });
            for (k, index) in found.into_iter().flatten() {
                members[k].push(frame.instances[index]);
            }
        }
        let min_screen_px = settings.culling.min_screen_px;
        for (key, members) in to_build.into_iter().zip(members) {
            let Some(cell) = self.hlod.cells.get(&key) else {
                continue;
            };
            // Distance de la caméra au carré, qui fixe la taille d'un pixel : les objets de
            // moins de `min_screen_px` y disparaissent, ceux de moins de 3 pixels deviennent
            // des boîtes.
            let d = eye.clamp(cell.bounds.0, cell.bounds.1).distance(eye);
            let pixel = d / focal.max(1.0);
            let sizes = hlod::MergeSizes {
                drop_below: min_screen_px * pixel,
                box_below: 3.0 * pixel,
            };
            let origin = Vec3::new(
                (key.0 as f32 + 0.5) * hlod::HLOD_CELL,
                0.0,
                (key.1 as f32 + 0.5) * hlod::HLOD_CELL,
            );
            let mut sources: HashMap<ModelId, Arc<HlodSource>> = HashMap::new();
            for m in &members {
                if !sources.contains_key(&m.model)
                    && let Some(source) = self
                        .models
                        .get(m.model.0 as usize)
                        .and_then(|model| model.hlod_source.clone())
                {
                    sources.insert(m.model, source);
                }
            }
            let (device, rays) = (gpu.device.clone(), self.rt.is_some());
            running.push(hlod::Merge {
                cell: key,
                signature: cell.signature,
                distance: d,
                age: 0,
                result: BackgroundJob::spawn(move || {
                    let merged =
                        hlod::merge_cell(&members, |id| sources.get(&id).cloned(), origin, sizes)?;
                    let parts = hlod::MergedParts {
                        color: hlod::mean_color(&merged),
                        buffers: merged
                            .meshes
                            .iter()
                            .filter(|m| !m.indices.is_empty())
                            .map(|m| mesh_buffers(&device, m, rays))
                            .collect(),
                        bounds: merged.bounds().unwrap_or((Vec3::ZERO, Vec3::ZERO)),
                    };
                    Some((merged, parts))
                }),
            });
        }
        self.hlod.merges = running;
        if active.is_empty() {
            self.hlod_scratch = info;
            return Ok((None, Vec::new()));
        }
        let mut active_grid = vec![false; grid.len()];
        for key in &active {
            active_grid[slot(*key)] = true;
        }
        let kept: Vec<u32> = par_chunks(&info, |part, start| {
            part.iter()
                .enumerate()
                .filter(|(_, i)| i.as_ref().is_none_or(|i| !active_grid[slot(i.0)]))
                .map(|(k, _)| (start + k) as u32)
                .collect::<Vec<u32>>()
        })
        .concat();
        let merged_count = frame.instances.len() - kept.len();
        let instances: Vec<ModelInstance> = active
            .iter()
            .filter_map(|key| {
                let (_, id) = self.hlod.cells.get(key)?.built?;
                (id != hlod::EMPTY).then_some(())?;
                Some(ModelInstance::new(
                    id,
                    Mat4::from_translation(Vec3::new(
                        (key.0 as f32 + 0.5) * hlod::HLOD_CELL,
                        0.0,
                        (key.1 as f32 + 0.5) * hlod::HLOD_CELL,
                    )),
                ))
            })
            .collect();
        self.hold_in_rays(&active, &info, slot);
        self.hlod_stats = (instances.len() as u32, merged_count as u32);
        self.hlod_scratch = info;
        Ok((Some(kept), instances))
    }

    /// Carrés fusionnés à l'écran dont les objets étaient déjà un par un dans la structure des
    /// rayons : ils y restent, à la place du carré. Trop nombreux, ils en sortent ensemble.
    fn hold_in_rays(
        &mut self,
        active: &[(i32, i32)],
        info: &[Option<HlodInfo>],
        slot: impl Fn((i32, i32)) -> usize + Sync,
    ) {
        if self.rt.is_none() {
            return;
        }
        let cells = &mut self.hlod.cells;
        let mut grid = Vec::new();
        let mut models = Vec::new();
        for key in active {
            let Some(cell) = cells.get(key).filter(|c| c.in_rays) else {
                continue;
            };
            let at = slot(*key);
            if grid.len() <= at {
                grid.resize(at + 1, false);
            }
            grid[at] = true;
            models.extend(cell.built.map(|(_, id)| id));
        }
        if models.is_empty() {
            return;
        }
        let objects = par_chunks(info, |part, start| {
            part.iter()
                .enumerate()
                .filter(|(_, i)| {
                    i.as_ref()
                        .is_some_and(|i| grid.get(slot(i.0)).is_some_and(|held| *held))
                })
                .map(|(k, _)| (start + k) as u32)
                .collect::<Vec<u32>>()
        })
        .concat();
        if objects.len() > info.len() / hlod::HELD_SHARE {
            for key in active {
                if let Some(cell) = cells.get_mut(key) {
                    cell.in_rays = false;
                }
            }
            return;
        }
        self.hlod.held = hlod::HeldCells { objects, models };
    }
}
