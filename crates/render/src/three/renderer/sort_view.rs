//! Ce que le tri garde et retire pour une caméra donnée, objet par objet.
//!
//! Le moteur ne dessine pas ce qui est hors du champ, caché derrière autre chose ou trop petit
//! (phases 91 et 93). Ici le même tri est refait à part pour une caméra que l'on regarde d'ailleurs
//! (« Montrer ce que le moteur dessine » de l'éditeur) : même grille, mêmes seuils, même pré-passe
//! et même shader d'occlusion que l'image du jeu. Rien ne tourne tant que personne ne le demande.

use super::*;
use crate::three::cull::Side;
use crate::three::post::Culling;

/// Sort d'un objet pour une caméra.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fate {
    /// Dessiné.
    Drawn,
    /// Derrière la caméra ou hors du champ.
    Outside,
    /// Caché derrière d'autres objets.
    Hidden,
    /// Trop petit à l'écran pour se voir.
    Small,
}

/// Bilan du tri pour une caméra.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SortReport {
    /// Un sort par instance, dans l'ordre donné ; une place vide est dite dessinée, sans compter.
    pub fates: Vec<Fate>,
    /// Objets dessinés.
    pub drawn: u32,
    /// Objets hors du champ.
    pub outside: u32,
    /// Objets cachés par d'autres.
    pub hidden: u32,
    /// Objets trop petits.
    pub small: u32,
    /// Triangles de tous les objets, au niveau de détail que cette caméra demande.
    pub triangles: u64,
    /// Triangles des objets dessinés.
    pub triangles_drawn: u64,
    /// Distance de l'objet dessiné le plus loin (m).
    pub reach: f32,
    /// Les objets cachés ont été cherchés (carte graphique capable, réglage actif).
    pub occlusion: bool,
}

impl Renderer3d {
    /// Trie `instances` comme pour une image de `size` pixels vue par `camera`, sans rien
    /// dessiner. Attend la carte graphique : pour montrer le tri, pas pour jouer.
    pub fn sort_report(
        &mut self,
        gpu: &GpuContext,
        instances: &[ModelInstance],
        camera: &Camera3d,
        size: (u32, u32),
        culling: &Culling,
    ) -> SortReport {
        let size = (size.0.max(1), size.1.max(1));
        let focal = size.1 as f32 * 0.5 / (camera.fov_y * 0.5).tan().max(1e-4);
        let eye = camera.position;
        let view_proj = camera.projection(size.0 as f32 / size.1 as f32) * camera.view();
        let frustum = Frustum::from_view_proj(view_proj);
        self.rank_models();
        // Même rangement que `draw` : par clé, puis dans l'ordre de la scène.
        let models = &self.models;
        let key = |i: usize| {
            let rank = models.get(instances[i].model.0 as usize);
            pack_key(draw_key(&instances[i]), rank.map_or(u32::MAX, |m| m.rank))
        };
        let (mut sorted, mut keys) = (Vec::new(), Vec::new());
        group_by_key(instances.len(), key, &mut sorted, &mut keys);
        let order: Vec<&ModelInstance> = par_map(sorted.len(), |k| &instances[sorted[k] as usize]);
        let spheres: Vec<Sphere> = par_map(order.len(), |k| {
            models
                .get(order[k].model.0 as usize)
                .map_or_else(Sphere::unknown, |m| instance_bounds(order[k], m).0)
        });
        let test = if culling.min_screen_px > 0.0 {
            SizeTest::Perspective {
                eye,
                focal,
                min_pixels: culling.min_screen_px,
            }
        } else {
            SizeTest::None
        };
        let lod = if culling.enabled && culling.lod_error_px > 0.0 {
            LodMetric::Perspective {
                eye,
                focal,
                tolerance: culling.lod_error_px,
            }
        } else {
            LodMetric::Full
        };
        let mut grid = CullGrid::default();
        grid.build(&spheres);
        let mut list = Vec::new();
        grid.query(&spheres, &frustum, test, culling.enabled, &mut list);
        // Une place vide (objet disparu) n'est pas un objet.
        list.retain(|&k| !order[k as usize].is_absent());
        // Ce que la grille écarte est hors du champ, sinon trop petit.
        let mut fates: Vec<Fate> = par_map(order.len(), |k| {
            let s = spheres[k];
            if frustum.sphere(s.center, s.radius) == Side::Outside {
                Fate::Outside
            } else {
                Fate::Small
            }
        });
        for &k in &list {
            fates[k as usize] = Fate::Drawn;
        }
        sort_by_depth(&keys, &spheres, eye, &mut list);
        let lods = view_lods(models, (&order, &keys, &spheres), lod, &mut list);
        let mut occlusion = false;
        if culling.enabled && culling.occlusion && !list.is_empty() {
            let groups = groups_of(&order, &keys, (&list, &lods), 0);
            let slots: Vec<u32> = (0..order.len() as u32).collect();
            let mut raw = Vec::new();
            let work = self.main_occlusion(
                (&order, &keys, &spheres),
                (&list, &groups),
                (eye, focal),
                (&mut raw, &slots),
                usize::MAX,
            );
            let blockers: Vec<InstanceRaw> = raw
                .iter()
                .map(|&k| InstanceRaw::from_instance(order[k as usize]))
                .collect();
            if let Some(marks) = self.occlusion_marks(gpu, &work, &blockers, view_proj, size) {
                occlusion = true;
                for (k, candidate) in work.candidates.iter().enumerate() {
                    let seen = marks.get(k / 32).is_none_or(|w| w >> (k % 32) & 1 == 1);
                    if !seen && let Some(&place) = list.get(candidate.src as usize) {
                        fates[place as usize] = Fate::Hidden;
                    }
                }
            }
        }
        let models = &self.models;
        let costs: Vec<u64> = par_map(order.len(), |k| {
            models.get(order[k].model.0 as usize).map_or(0, |m| {
                let level = lod.pick(m, (&order[k].transform, &spheres[k]), false);
                let meshes = m.level(level).iter();
                meshes.map(|mesh| u64::from(mesh.index_count / 3)).sum()
            })
        });
        let mut report = SortReport {
            fates: vec![Fate::Drawn; order.len()],
            occlusion,
            ..SortReport::default()
        };
        for (k, &fate) in fates.iter().enumerate() {
            if order[k].is_absent() {
                continue;
            }
            report.fates[sorted[k] as usize] = fate;
            report.triangles += costs[k];
            match fate {
                Fate::Drawn => {
                    report.drawn += 1;
                    report.triangles_drawn += costs[k];
                    report.reach = report.reach.max(spheres[k].center.distance(eye));
                }
                Fate::Outside => report.outside += 1,
                Fate::Hidden => report.hidden += 1,
                Fate::Small => report.small += 1,
            }
        }
        report
    }

    /// Un bit par candidat que les occulteurs laissent voir ; `None` si la carte graphique ne sait
    /// pas faire, ou si ses programmes ne sont pas encore prêts (première image).
    fn occlusion_marks(
        &mut self,
        gpu: &GpuContext,
        work: &MainOcclusion,
        blockers: &[InstanceRaw],
        view_proj: Mat4,
        size: (u32, u32),
    ) -> Option<Vec<u32>> {
        self.occlusion.as_ref()?;
        // Échantillons de la dernière image, sinon le dernier pipeline prêt : le test garde ses
        // propres cibles.
        let ready = |n: &u32| for_samples(&self.occluder_pipelines, *n).is_some();
        let samples = (self.prepared_msaa.filter(ready))
            .or_else(|| self.occluder_pipelines.last().map(|p| p.0))?;
        if blockers.is_empty() {
            return None;
        }
        let mut occlusion =
            (self.sort_occlusion.take()).unwrap_or_else(|| Box::new(Occlusion::new(&gpu.device)));
        occlusion.ensure_targets(&gpu.device, size, samples);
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
            1,
        );
        // Lot à part, envoyé avant l'image : elle réécrit ensuite cette case pour sa caméra.
        gpu.queue.write_buffer(
            &self.shadow_buffer,
            u64::from(OCCLUDER_SLOT) * SLOT_STRIDE,
            bytemuck::bytes_of(&view_proj.to_cols_array_2d()),
        );
        let buffer = Self::create_instance_buffer(&gpu.device, blockers.len());
        gpu.queue
            .write_buffer(&buffer, 0, bytemuck::cast_slice(blockers));
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("se_render.sort_view"),
            });
        let kept = std::mem::replace(&mut self.instances, buffer);
        let drawn = self.occluder_prepass(&mut encoder, &occlusion, &work.occluders, samples);
        let marks = drawn
            .then(|| occlusion.record_marks(&gpu.device, &mut encoder, &self.instances))
            .flatten();
        self.instances = kept;
        self.sort_occlusion = Some(occlusion);
        let marks = marks?;
        gpu.queue.submit([encoder.finish()]);
        marks.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
        let data = marks.slice(..).get_mapped_range().ok()?;
        Some(bytemuck::cast_slice(&data).to_vec())
    }
}
