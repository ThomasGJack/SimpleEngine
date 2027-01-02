//! Décor lointain fusionné (HLOD) : choix des carrés et remplacement des objets.

use super::*;

impl Renderer3d {
    /// Phase 92 : HLOD. Met à jour les carrés (signature, stabilité), fait fusionner
    /// les carrés lointains sur d'autres fils, choisit les objets encore dessinés un à un
    /// (`steady.list.kept`) et renvoie les instances des carrés fusionnés. Vrai si les objets
    /// gardés sont ceux de l'image d'avant.
    pub(super) fn hlod_pass(
        &mut self,
        gpu: &GpuContext,
        (frame, changed): (&Frame3d<'_>, &steady::Changed),
        settings: &PostSettings,
        focal: f32,
    ) -> Result<(bool, Vec<ModelInstance>), RenderError> {
        let distance = settings.culling.hlod_distance;
        self.hlod_stats = (0, 0);
        self.hlod.pending = PendingGrid::default();
        // Image isolée : objets d'origine. Les carrés fusionnés dépendent des images d'avant
        // (stabilité, distance de fusion) ; la capture en dépendrait aussi.
        let wanted = settings.culling.enabled && distance > 0.0;
        let mut steady = std::mem::take(&mut self.steady);
        steady.survey((frame, changed), &self.models, frame.continuous && wanted);
        if frame.continuous && !wanted {
            let HlodCache { cells, free, .. } = &mut self.hlod;
            free.extend(
                cells
                    .drain()
                    .filter_map(|(_, c)| c.built.map(|(_, id)| id))
                    .filter(|id| *id != hlod::EMPTY),
            );
        }
        let active = if frame.continuous && wanted && steady.cells.size != (0, 0) {
            self.follow_cells(gpu, frame, &mut steady, (settings, focal))?
        } else {
            Vec::new()
        };
        if active.is_empty() {
            steady.extras.clear();
        }
        let same = steady.choose(&active);
        let merged = steady.list.kept.as_ref();
        let merged = merged.map_or(0, |kept| frame.instances.len() - steady.absent - kept.len());
        self.steady = steady;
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
        self.hlod_stats = (instances.len() as u32, merged as u32);
        Ok((same, instances))
    }

    /// Carrés dont la version fusionnée remplace les objets, dans l'ordre.
    fn follow_cells(
        &mut self,
        gpu: &GpuContext,
        frame: &Frame3d<'_>,
        steady: &mut steady::Steady,
        (settings, focal): (&PostSettings, f32),
    ) -> Result<Vec<(i32, i32)>, RenderError> {
        let distance = settings.culling.hlod_distance;
        self.repair_cells(gpu, steady);
        self.hlod.pending = PendingGrid::new(steady.cells.min, steady.cells.size);
        // Un carré que des objets ont quitté garde une boîte trop grande : elle ne compte qu'une
        // fois son contenu stable, et n'est refaite qu'à ce moment.
        let settled = (steady.cells.sums.iter())
            .filter(|(key, sum)| {
                sum.loose
                    && self.hlod.cells.get(key).is_none_or(|c| {
                        c.moved || c.signature == sum.hash && c.stable + 1 >= hlod::STABLE_FRAMES
                    })
            })
            .map(|(key, _)| *key)
            .collect();
        steady.cells.tighten(&steady.info, &settled);
        let (seen, info) = (&steady.cells.sums, &steady.info);
        let mut rechosen = false;
        // Phase 113 : l'origine a changé, pas les objets : les fusions restent bonnes.
        for (key, sum) in seen {
            let moved = self
                .hlod
                .cells
                .get_mut(key)
                .is_some_and(|c| std::mem::take(&mut c.moved));
            if moved {
                self.hlod.renew(*key, sum.hash);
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
        for (key, sum) in seen {
            let (signature, lo, hi) = (&sum.hash, &sum.lo, &sum.hi);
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
            if d <= distance || sum.count < 2 {
                continue;
            }
            if cell.whole() {
                // Fusion à jour ou réparée ; refaite si la caméra a beaucoup bougé ou si elle est
                // trop usée (gardée en attendant).
                active.push(*key);
                let worn = cell.stable >= hlod::STABLE_FRAMES && cell.content.worn();
                if worn || !cell.fits(d) {
                    to_build.push(*key);
                }
                continue;
            }
            rechosen |= cell.content.forget_extras();
            if cell.stable < hlod::STABLE_FRAMES {
                // Décor tout juste apparu : il sera fusionné dans quelques images, ses objets
                // attendent déjà hors de la structure des rayons (y mettre 200 000 objets pour
                // huit images donnait les images les plus lentes). Un carré dont le contenu
                // bouge garde les siens.
                if !cell.changed {
                    pending.set(*key, true);
                }
                continue;
            }
            to_build.push(*key);
            pending.set(*key, true);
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
            let Some((result, content)) = merge.result.wait() else {
                continue;
            };
            let current = self
                .hlod
                .cells
                .get(&key)
                .filter(|c| c.signature == merge.signature && !merge.stale)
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
                cell.content = content;
                rechosen = true;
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
        let mut places: Vec<Vec<(u32, u64)>> = vec![Vec::new(); to_build.len()];
        if !to_build.is_empty() {
            let found = par_chunks(info, |part, start| {
                let mut found: Vec<(usize, usize, u64)> = Vec::new();
                for (index, i) in part.iter().enumerate() {
                    if let Some(i) = i
                        && let Some(k) = to_build.iter().position(|key| *key == i.0)
                    {
                        found.push((k, start + index, i.1));
                    }
                }
                found
            });
            for (k, index, hash) in found.into_iter().flatten() {
                members[k].push(frame.instances[index]);
                places[k].push((index as u32, hash));
            }
        }
        let min_screen_px = settings.culling.min_screen_px;
        for ((key, members), places) in to_build.into_iter().zip(members).zip(places) {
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
                stale: false,
                result: BackgroundJob::spawn(move || {
                    let (merged, shares) =
                        hlod::merge_cell(&members, |id| sources.get(&id).cloned(), origin, sizes);
                    let content = hlod::Content::new(&places, &shares);
                    let Some(merged) = merged else {
                        return (None, content);
                    };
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
                    (Some((merged, parts)), content)
                }),
            });
        }
        self.hlod.merges = running;
        active.sort_unstable();
        let extras = active.iter().filter_map(|key| self.hlod.cells.get(key));
        let extras = extras.flat_map(|cell| cell.content.extras());
        steady.extras = extras.collect();
        steady.extras.sort_unstable();
        if rechosen {
            steady.choose_again();
        }
        #[cfg(debug_assertions)]
        for (k, i) in (0_u32..).zip(&steady.info) {
            if let Some((cell, hash, ..)) = i
                && active.binary_search(cell).is_ok()
            {
                let merged = self.hlod.cells[cell].content.holds(k, *hash);
                let apart = steady.extras.binary_search(&k).is_ok();
                assert!(
                    merged != apart,
                    "objet {k} : fusionné {merged}, à part {apart}"
                );
            }
        }
        Ok(active)
    }

    /// Répare les carrés fusionnés dont le contenu vient de changer, sans les défaire : sinon, un
    /// objet qui démarre ferait dessiner un par un tous ceux de son carré jusqu'à la fusion
    /// suivante.
    fn repair_cells(&mut self, gpu: &GpuContext, steady: &mut steady::Steady) {
        let Some(moves) = steady.moves.take() else {
            let forget = |cell: &mut hlod::HlodCell| cell.content.forget_extras();
            if self
                .hlod
                .cells
                .values_mut()
                .fold(false, |any, c| forget(c) | any)
            {
                steady.choose_again();
            }
            for merge in &mut self.hlod.merges {
                merge.stale = true;
            }
            return;
        };
        let mut wiped: Vec<(i32, i32)> = Vec::new();
        for (k, old, new) in moves {
            let hash = |i: Option<HlodInfo>| i.map(|i| i.1);
            let (from, to) = (old.map(|i| i.0), new.map(|i| i.0));
            for merge in &mut self.hlod.merges {
                merge.stale |= from == Some(merge.cell) || to == Some(merge.cell);
            }
            if let Some(cell) = from.and_then(|key| self.hlod.cells.get_mut(&key)) {
                cell.repair(k, hash(old), hash(new).filter(|_| to == from));
                wiped.extend(from.filter(|_| !cell.content.wipe.is_empty()));
            }
            if to != from
                && let Some(cell) = to.and_then(|key| self.hlod.cells.get_mut(&key))
            {
                cell.repair(k, None, hash(new));
            }
        }
        wiped.sort_unstable();
        wiped.dedup();
        for key in wiped {
            let Some(cell) = self.hlod.cells.get_mut(&key) else {
                continue;
            };
            let shares = std::mem::take(&mut cell.content.wipe);
            if let Some((_, id)) = cell.built.filter(|(_, id)| *id != hlod::EMPTY) {
                self.wipe_vertices(gpu, id, &shares);
            }
        }
    }
}
