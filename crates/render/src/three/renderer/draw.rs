//! Déroulé d'une image, de la mise à jour des tampons au post-traitement.

use super::caustics_pass::CausticUse;
use super::skin_pass::SkinWay;
use super::*;
use crate::three::caustics::{CASTS_SUN, CausticPlan, WATER_ROWS};
use crate::three::lamp::lueur_rows;
use crate::three::lueur::LueurLamp;
use crate::three::massive::LampInputs;
use crate::three::panes::MOST_PANES;
use crate::three::raytrace::Lit;

/// Écart maximal entre un modèle simplifié affiché et le modèle complet que voient les rayons,
/// en part de la distance à la caméra.
fn lod_gap(settings: &PostSettings, focal: f32) -> f32 {
    let c = &settings.culling;
    if c.enabled {
        c.lod_error_px / focal
    } else {
        0.0
    }
}

impl Renderer3d {
    /// Dessine `frame`, volumes de fumée déjà simulés (voir [`Self::draw`]).
    pub(super) fn draw_frame(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        final_target: &wgpu::TextureView,
        target_size: (u32, u32),
        frame: &Frame3d<'_>,
    ) -> Result<(), RenderError> {
        let cpu_start = crate::clock::Instant::now();
        let changed = self.steady.changes(frame, &self.models);
        if let Err(e) = self.check_instances(frame.instances, &changed) {
            self.steady.forget();
            return Err(e);
        }
        let mut cpu = CpuTimer::start();
        let mut early_submit_ms = 0.0;
        self.timer.begin_frame(&gpu.device);
        if let Some(occlusion) = self.occlusion.as_mut() {
            occlusion.poll(&gpu.device);
        }
        let mut settings = frame.post.sanitized();
        // Phase 24 : l'agrandissement (FSR 1 ou bilinéaire) fixe l'échelle de rendu.
        if frame.upscaling.is_active() {
            settings.render_scale = frame.upscaling.scale;
        }
        if let Some(cap) = self.scale_cap {
            settings.render_scale = settings.render_scale.min(cap.clamp(0.25, 1.0));
        }
        // Phase 94 : budget de temps. Mesure = temps GPU (deux images de retard) s'il y a
        // des horodatages : les paliers allègent surtout le GPU, une image limitée par le
        // CPU ne doit pas faire baisser la qualité pour rien. Sinon : temps entre deux images.
        let dt = if frame.dt.is_finite() {
            frame.dt.max(0.0)
        } else {
            0.0
        };
        // Écran partagé : le temps n'avance qu'une fois par image, pas à chaque vue.
        let first_view = self.split.0 == 0;
        if first_view {
            self.clock += f64::from(dt);
        }
        let measured = if self.profile.gpu_timing {
            image_time(self.profile.gpu_ms, dt)
        } else {
            dt * 1000.0
        };
        // Image isolée (capture MCP, rendu hors écran) : même numéro d'image à chaque fois,
        // sinon le bruit qui en dépend (ombres douces, Myriade, gigue) change d'une capture à
        // l'autre selon le nombre d'images rendues avant (~520 px d'écart en 480×270 sur RTX).
        if !frame.continuous {
            self.forget_history();
        }
        // Phase 131 : le budget de temps vaut pour toute l'image, donc partagé entre les vues ;
        // les réglages attachés à une seule caméra sont coupés (voir `select_view`).
        if self.split.1 > 1 {
            settings.budget.target_ms /= self.split.1 as f32;
            settings.lueur.enabled &= self.borrows_light && self.lueur.stats().active;
            settings.shadows.cache = false;
        }
        // Une capture montre les réglages demandés, sans la baisse de qualité automatique.
        let out_size = (target_size.0.max(1), target_size.1.max(1));
        let budget_level = if !frame.continuous {
            0
        } else {
            let wanted = if first_view {
                self.budget.set_rays(settings.ray_tracing.wants_hybrid());
                self.budget.update(&settings.budget, measured, dt)
            } else {
                self.budget.level()
            };
            self.follow_level(gpu, frame, &settings, wanted, out_size)
        };
        apply_level(&mut settings, budget_level);
        // Décor fixe déjà éclairé : ni sondes, ni Lueur. Son champ de distance reste s'il fait les
        // ombres de lampes sans carte d'ombre.
        let traced = self.rt.is_some() && settings.ray_tracing.wants_hybrid();
        let traced = traced || settings.ray_tracing.wants_path_tracing();
        self.groups_dirty |= self.baked.choose(gpu, frame, &settings, traced);
        let mut field_only = false;
        if self.baked.status.active {
            settings.gi.enabled = false;
            let m = &settings.myriade;
            let maps = m.shadow_maps.min(MAX_SHADOWED_POINT_LIGHTS as u32) as usize;
            let shadowed = frame.point_lights.iter().filter(|l| l.shadows).count();
            field_only = settings.lueur.enabled
                && m.enabled
                && m.shadow_rays > 0
                && (shadowed > maps || !settings.shadows.enabled);
            settings.lueur.enabled = field_only;
        }
        if !self.borrows_light {
            self.lueur.set_field_only(field_only);
        }
        self.loading_frame = self.prepared_msaa.is_none() || self.warming || !frame.continuous;
        self.keep_ready_source(gpu, frame, &mut settings);
        // Phase 97 : lot de commandes à part pour Lueur (et la TLAS), soumis dès qu'il est
        // prêt, avant le tri des vues. Seulement en images continues (une capture isolée
        // reste un seul lot, déterministe).
        self.early_submitted = false;
        let mut early = (settings.cadence.early_submit
            && !self.borrows_light
            && settings.lueur.enabled
            && frame.continuous
            && !(frame.instances.is_empty() && self.maille.is_empty()))
        .then(|| {
            gpu.device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("se_render.early"),
                })
        });
        // La première marque ouvre l'image : son nom ne sert que si un calcul la précède.
        self.timer.mark(
            early.as_mut().unwrap_or(&mut *encoder),
            "feux et fumées (calcul)",
        );
        let rt_light = self.path_lit(frame, &settings);
        if rt_light {
            settings.msaa = 1;
        }
        // Phase 151 : l'image précédente dit si les rayons connaissent toute la scène.
        let covered = rt_light
            && settings.ray_tracing.path_skip_covered
            && frame.continuous
            && self.path_covers
            && self.only_known_surfaces(frame)
            && self.ready_without_rays(gpu, frame);
        if covered {
            settings.lueur.enabled = false;
            settings.gi.enabled = false;
            settings.reflections.enabled = false;
            settings.shadows.enabled = false;
            settings.contact_shadows.enabled = false;
            settings.ssao.enabled = false;
            settings.ssr.enabled = false;
            settings.ray_tracing.shadows = false;
            settings.ray_tracing.reflections = false;
            settings.ray_tracing.ao = false;
            settings.ray_tracing.bounce_light = false;
        }
        settings.msaa = self.post.msaa_for(settings.msaa);
        let msaa = settings.msaa;
        // Phase 96 : l'upscaling temporel passe par la TAA, qui sort à la taille de l'écran.
        if frame.upscaling.is_active() && frame.upscaling.mode == UpscaleMode::Temporal {
            settings.anti_aliasing = AntiAliasing::Taa;
        }
        let fsr = frame.upscaling.is_active() && frame.upscaling.mode == UpscaleMode::Fsr1;
        let layout = self.layout_of(gpu, frame, &settings, out_size);
        let (size, scale) = (layout.size, settings.render_scale);
        let temporal = layout.temporal();
        let spare = self.level_change.spares.targets.take();
        let old = self.post.ensure_targets(&gpu.device, layout, spare);
        self.level_change.retired.targets = old;
        // Avant de prévoir les pipelines : la mémoire des ombres a les siens.
        self.note_shadows(&settings);
        // Tout ce qui précède est du chargement ; la suite ne doit plus rien compiler.
        if frame.continuous {
            // La première image d'abord ; les pipelines qu'elle n'a pas demandés ensuite.
            self.start_background(false);
            // Hors écran, une image attend ce qui lui manque : autant tout préparer. En jeu, la
            // suite ne prépare que ce que les réglages utilisent (`shown_now`).
            if !self.warming && self.patient {
                self.start_spare();
            }
            self.plan_pipelines(gpu, &settings);
        }
        self.ensure_samples(&gpu.device, msaa);
        // Style (phase 23) : appliqué après le post-traitement, sur l'image finale (LDR).
        let styled = frame.style.is_active();
        if styled
            && self
                .style_target
                .as_ref()
                .is_none_or(|t| t.size != out_size)
        {
            let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("se_render.style_source"),
                size: wgpu::Extent3d {
                    width: out_size.0,
                    height: out_size.1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.target_format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            self.style_target = Some(StyleTarget {
                size: out_size,
                view: texture.create_view(&wgpu::TextureViewDescriptor::default()),
            });
        }

        cpu.mark("cibles et réglages");
        // Instances triées : opaques puis transparentes, par shader, contour, modèle ; puis dans
        // l'ordre de la scène. Seuls les objets changés depuis l'image d'avant sont relus.
        // Phase 92 : les objets immobiles des carrés lointains cèdent la place à leur HLOD.
        let focal = out_size.1 as f32 * 0.5 / (frame.camera.fov_y * 0.5).tan().max(1e-4);
        let (same, merged) = self.hlod_pass(gpu, (frame, &changed), &settings, focal)?;
        cpu.mark("HLOD");
        self.rank_models();
        self.steady.sort(&merged, &self.models, same);
        #[cfg(debug_assertions)]
        self.steady.verify(frame, &self.models);
        let mut bounds = self.steady.bounds();
        let any_morphs = self.steady.any_morphs();
        let mut list = std::mem::take(&mut self.steady.list);
        let kept = list.kept.as_ref();
        let drawn = kept.map_or(frame.instances.len(), Vec::len);
        let scene = |k: usize| match k.checked_sub(drawn) {
            Some(k) => &merged[k],
            None => &frame.instances[kept.map_or(k, |kept| kept[k] as usize)],
        };
        let heads: Vec<&ModelInstance> = (list.heads.iter())
            .map(|&k| scene(list.sorted[k as usize] as usize))
            .collect();
        let shown = self.shown_now(gpu, frame, &settings, &heads, || {
            par_map(drawn + merged.len(), scene)
        });
        let order: Vec<&ModelInstance> = match &shown {
            None => par_map(list.sorted.len(), |k| scene(list.sorted[k] as usize)),
            Some(shown) => {
                bounds = list.sort_shown(shown, &self.models);
                let sorted = &list.sorted;
                par_map(sorted.len(), |k| shown.instances[sorted[k] as usize])
            }
        };
        let (keys, spheres) = (&list.keys, &list.spheres);
        // Pipelines complets créés à la première image qui montre des couches ou un style.
        if list.any_key(key_layers_and_style) {
            self.ensure_pbr(
                &gpu.device,
                PbrVariant {
                    samples: msaa,
                    layers_and_style: true,
                    detail: false,
                    living: false,
                    relief: false,
                },
            );
            for living in [false, true] {
                if self.detail_used && (!living || self.living_used) {
                    self.ensure_pbr(
                        &gpu.device,
                        PbrVariant {
                            samples: msaa,
                            layers_and_style: true,
                            detail: true,
                            living,
                            relief: false,
                        },
                    );
                }
            }
        }
        self.ensure_detail(&gpu.device, msaa);
        self.relief_on = settings.relief.enabled;
        // Phase 93 : en pause, l'occlusion reste active pour les captures isolées.
        if frame.continuous {
            self.occlusion_pause = self.occlusion_pause.saturating_sub(1);
        }
        let occlusion_on = settings.culling.enabled
            && settings.culling.occlusion
            && self.occlusion.is_some()
            && (self.occlusion_pause == 0 || !frame.continuous);
        cpu.mark("tri des instances et bornes");

        let aspect = out_size.0 as f32 / out_size.1 as f32;
        let light = &frame.light;
        // Les rayons et Lueur ne lisent pas l'ombre des nuages : sous un ciel fermé, ils n'ont pas de
        // soleil du tout, et pas d'ombre à chercher.
        let sun_left = sun_left(frame);
        let mut crowd_shadows = false;
        if let Some(crowd) = self.crowd.as_mut() {
            crowd.prepare(gpu, frame, aspect)?;
            crowd_shadows = crowd.casts_shadows();
            if let Some((lo, hi)) = crowd.bounds() {
                bounds = Some(bounds.map_or((lo, hi), |(a, b)| (a.min(lo), b.max(hi))));
            }
        } else if !frame.crowd.is_empty() {
            return Err(RenderError::UnknownModel {
                requested: frame.crowd[0].model.0,
                existing: "aucun modèle de foule (Renderer3d::load_crowd_model)".to_owned(),
            });
        }
        if self.swarm.is_none() && !frame.swarms.is_empty() {
            let mut swarm = SwarmRenderer::new(gpu, &self.scene_layout);
            swarm.ensure_samples(&gpu.device, msaa);
            self.swarm = Some(swarm);
        }
        if let Some(swarm) = self.swarm.as_mut() {
            let camera = frame.camera.projection(aspect) * frame.camera.view();
            swarm.prepare(gpu, frame.swarms, &Frustum::from_view_proj(camera));
        }
        // Phase 73 : les modèles Maille comptent pour le volume des ombres.
        if let Some((lo, hi)) = self.maille.bounds() {
            bounds = Some(bounds.map_or((lo, hi), |(a, b)| (a.min(lo), b.max(hi))));
        }
        cpu.mark("foules");
        let empty = order.is_empty() && self.maille.is_empty();
        // Phase 70 : Lueur remplace les sondes de la phase 20 (qui restent le repli).
        let lueur_on = settings.lueur.enabled && !empty;
        if lueur_on {
            settings.gi.enabled = false;
        }
        let view = frame.camera.view();
        let proj = frame.camera.projection(aspect);
        // TAA : décalage sous-pixel de la projection, différent à chaque image.
        let taa = settings.anti_aliasing == AntiAliasing::Taa && frame.continuous;
        let jitter_px = if taa {
            let phases = if temporal {
                ((8.0 / (scale * scale)).ceil() as u32).clamp(8, 32)
            } else {
                8
            };
            taa_jitter(self.post.frame_index(), phases)
        } else {
            [0.0, 0.0]
        };
        let jitter_ndc = Mat4::from_translation(Vec3::new(
            jitter_px[0] * 2.0 / size.0 as f32,
            -jitter_px[1] * 2.0 / size.1 as f32,
            0.0,
        ));

        // Phase 20 : cascades, lumières ponctuelles, sondes de GI et de réflexion.
        // Un voile ne fait pas d'ombre.
        let pane = |k| key_transparent(k) && !key_veil(k);
        let glass = list.any_key(pane);
        self.vitrail.tinted = list.runs(pane).flat_map(|run| &order[run]).any(|i| {
            i.material
                .as_ref()
                .is_some_and(|m| m.is_tinted_glass(i.tint))
        });
        let mut plan = self.plan_lighting(
            gpu,
            frame,
            &settings,
            (aspect, bounds, [empty && !crowd_shadows, glass]),
        );
        if self.groups_dirty {
            self.rebuild_groups(&gpu.device);
        }
        // Phase 24 : TLAS de la scène pour les ombres ray tracées (et Lueur en RT matériel).
        self.rt_used = false;
        let sun_shadows = plan.uniform.sun_dir[3] > 0.5;
        // Les rayons ne voient pas les objets animés : leurs cartes d'ombre complètent.
        let animated = crowd_shadows
            || any_morphs
            || list.runs(|_| true).any(|run| {
                self.models
                    .get(order[run.start].model.0 as usize)
                    .is_some_and(|m| m.is_animated())
            });
        if sun_shadows && self.sun_shadows.layers > plan.cascade_count && animated {
            plan.uniform.sun_dir[3] = 2.0;
        }
        // Phase 104 : ray tracing complet (réglage `ray_tracing`, préréglages haut / ultra).
        let rts = settings.ray_tracing;
        let rt_shadows = ((frame.ray_traced_shadows && !covered) || rts.wants_shadows())
            && (sun_shadows || !plan.point_passes.is_empty());
        let rt_shadows = self.ready_rays(gpu, frame, &settings, rt_shadows);
        let rt_path = rts.wants_path_tracing() && !empty && self.rt.is_some();
        let rt_light = rt_light && !empty;
        let rt_hybrid = rts.wants_hybrid() && !empty && self.rt.is_some();
        let lueur_hw =
            lueur_on && !self.borrows_light && self.lueur.wants_hardware(&settings.lueur);
        // Phase 91 : pour Lueur seule, la TLAS ne garde que les objets à portée de ses
        // volumes (les ombres RT, les reflets, l'AO et le path tracing gardent toute la scène).
        let reach = (lueur_hw && !rt_shadows && !rt_hybrid && !rt_path && !rt_light).then(|| {
            LueurLayout::around(
                frame.shared_camera().position,
                settings.lueur.voxel_size,
                settings.lueur.cascades,
            )
            .reach()
        });
        // Phase 73 : arbres et modèles Maille proches, vus par Lueur et par les rayons.
        let rays = rt_shadows || rt_hybrid || rt_path || rt_light;
        if (lueur_on && !self.borrows_light) || rays {
            let eye = frame.camera.position;
            let lueur_radius = if lueur_on {
                let (lo, hi) =
                    LueurLayout::around(eye, settings.lueur.voxel_size, settings.lueur.cascades)
                        .reach();
                (eye - lo).max(hi - eye).max_element()
            } else {
                0.0
            };
            let radius = if rays {
                lueur_radius.max(MAILLE_RAY_DISTANCE)
            } else {
                lueur_radius
            };
            self.sync_maille_proxies(gpu);
            self.maille.update_near(eye, radius);
        }
        if !frame.continuous
            && let Some(rt) = self.rt.as_mut()
        {
            rt.tracer.forget_motion();
        }
        // Phase 212 : verres, eau et métaux polis dont la lumière est lancée en photons.
        let caustic_use = if rt_path {
            Some(CausticUse::World)
        } else if rt_light {
            Some(CausticUse::Ultra)
        } else {
            rt_shadows.then_some(CausticUse::Drawn { sun: sun_shadows })
        };
        let caustics = match caustic_use.filter(|_| rts.enabled && rts.caustics) {
            Some(used) => self.plan_caustics(gpu, frame, &order, used, (proj * view, msaa)),
            None => CausticPlan::default(),
        };
        let tlas_built = (rays || lueur_hw)
            && self
                .build_tlas(
                    gpu,
                    early.as_mut().unwrap_or(&mut *encoder),
                    &order,
                    spheres,
                    reach,
                    // L'image vient de ces rayons : rien n'y manque.
                    (rt_path || rt_light, !caustics.is_empty()),
                )
                .is_some();
        if tlas_built && rt_hybrid && rts.reflections {
            // Le shader des surfaces laisse aux rayons les reflets assez nets. Négatif : aucun
            // liquide ne relira leur luminance, il peut se passer de les chercher.
            let read = !frame.water.is_empty() || !frame.tanks.is_empty();
            plan.uniform.gi_spacing[3] = if read {
                rts.reflection_roughness
            } else {
                -rts.reflection_roughness
            };
        }
        if tlas_built
            && !caustics.is_empty()
            && let Some(color) = self.pool_color(&plan.uniform)
        {
            plan.uniform.set_pool_color(color);
        }
        if tlas_built && let Some(rt) = self.rt.as_mut() {
            let (marks, places): (Vec<_>, Vec<_>) = (rt.tracer.placed.iter().enumerate())
                .filter(|_| rt_shadows && !caustics.is_empty())
                .map(|(k, p)| {
                    let flags = caustics.flags(p.source, p.mesh) / CASTS_SUN;
                    let place = (flags != 0)
                        .then(|| self.models.get(p.model as usize))
                        .flatten()
                        .map(|m| world_box(&p.transform, m.bounds));
                    ((k as u32, flags), place)
                })
                .filter(|((_, flags), _)| *flags != 0)
                .unzip();
            rt.tracer.mark(gpu, marks, &places);
        }
        // Soleil renvoyé par les vitres : cherché seulement s'il y en a.
        let panes = if rt_shadows && rts.enabled && rts.caustics && sun_shadows && !rt_light {
            self.sun_panes(frame.camera.position, &order)
        } else {
            Vec::new()
        };
        if rt_shadows && self.rt.is_some() {
            self.drawn_panes = self.ready_panes(gpu, frame, &settings, !panes.is_empty());
        }
        let mut shadow_rays = None;
        if rt_shadows && let Some(rt) = self.rt.as_ref() {
            let cone = if rts.enabled {
                (rts.shadow_softness.to_radians() * 0.5).tan()
            } else {
                0.0
            };
            let samples = if rts.enabled && cone > 0.0 {
                // Image isolée (capture) : pas d'images suivantes pour lisser la pénombre.
                if frame.continuous {
                    rts.shadow_samples
                } else {
                    rts.shadow_samples.max(STILL_SHADOW_RAYS)
                }
            } else {
                1
            };
            let tlas = rt.tracer.tlas();
            let moves = tlas.is_some_and(|t| t.any_moving);
            let (lo, hi) = tlas.map_or_else(Default::default, |t| t.moving_box);
            gpu.queue.write_buffer(
                &rt.shadow_params,
                64,
                bytemuck::cast_slice(&caustics.rows()),
            );
            // Celles dont le faisceau passe hors du champ n'éclairent aucun pixel.
            let (panes, beams): (Vec<_>, Vec<_>) = {
                let (sun, eye) = (
                    -Vec3::from_slice(&plan.uniform.sun_dir).normalize_or_zero(),
                    frame.camera.position,
                );
                let seen = Frustum::from_view_proj(proj * view);
                (panes.into_iter())
                    .filter_map(|pane| Some((pane, pane.beam(sun, cone, eye, &seen)?)))
                    .unzip()
            };
            if !panes.is_empty() {
                let after = (4 + WATER_ROWS as u64) * 16;
                for (at, bytes) in [
                    (after, bytemuck::cast_slice(&panes)),
                    (after + MOST_PANES as u64 * 64, bytemuck::cast_slice(&beams)),
                ] {
                    gpu.queue.write_buffer(&rt.shadow_params, at, bytes);
                }
            }
            gpu.queue.write_buffer(
                &rt.shadow_params,
                0,
                bytemuck::cast_slice(&[
                    cone,
                    samples as f32,
                    self.post.frame_index() as f32,
                    f32::from(u8::from(animated)),
                    lod_gap(&settings, focal),
                    f32::from(u8::from(moves)),
                    panes.len() as f32,
                    0.0,
                    lo.x,
                    lo.y,
                    lo.z,
                    0.0,
                    hi.x,
                    hi.y,
                    hi.z,
                    0.0,
                ]),
            );
            shadow_rays = Some((cone, samples));
        }
        // Phase 70 : Lueur (champ de la scène, cache monde, cache de radiance).
        // Phase 84 : le second œil garde le résultat du premier ; la caméra d'un panneau, celui
        // de l'image principale.
        if self.borrows_light || (lueur_on && frame.stereo.is_some_and(|s| s.second)) {
            // Rien à recalculer.
        } else if lueur_on {
            let lueur_light = LueurLight {
                sun_dir: light.direction,
                sun_color: light.color * light.intensity.max(0.0) * sun_left,
                sun_on: light.intensity * sun_left > 0.0,
                // Ciel physique : lumière qu'il apporte vraiment (l'horizon affiché est dix
                // fois trop clair pour éclairer la scène). 0,883 : moyenne du dégradé de
                // `lueur_sky`.
                sky: frame.sky.map_or(
                    Vec3::new(
                        plan.uniform.sky[0],
                        plan.uniform.sky[1],
                        plan.uniform.sky[2],
                    ),
                    |s| s.diffuse_light() / 0.883,
                ),
                points: important_lights(frame.point_lights, frame.shared_camera().position)
                    .into_iter()
                    .map(|(_, p)| LueurLamp {
                        position: p.position,
                        range: p.range,
                        color: p.color * p.intensity,
                        shape: (!p.shape.is_plain())
                            .then(|| lueur_rows(&p.shape, &self.light_profiles)),
                    })
                    .collect(),
            };
            self.lueur
                .set_pixel_bounce(tlas_built && rt_hybrid && rts.bounce_light);
            let tlas = if lueur_hw && tlas_built {
                self.rt.as_ref().and_then(|rt| rt.tracer.scene())
            } else {
                None
            };
            if self.lueur.prepare(
                gpu,
                (
                    early.as_mut().unwrap_or(&mut *encoder),
                    Some(&mut self.timer),
                ),
                &settings.lueur,
                frame.shared_camera().position,
                &lueur_light,
                (&order, spheres),
                self.maille.near(),
                (
                    frame.dt,
                    frame.continuous,
                    settings.cadence.spread_lueur,
                    budget_level > 0,
                ),
                tlas,
            ) {
                self.groups_dirty = true;
            }
        } else {
            let reason = if settings.lueur.enabled {
                "scène vide"
            } else {
                "désactivé (réglage « lueur » ; repli : sondes « gi » de la phase 20)"
            };
            self.lueur.disable(&gpu.queue, reason);
        }
        if self.groups_dirty {
            self.rebuild_groups(&gpu.device);
        }
        // Phase 71 : Myriade (grappes de lumières, ombres par rayon).
        self.prepare_myriade(
            gpu,
            frame,
            &settings,
            (view, proj, size),
            (&plan.shadow_mapped, !empty, taa),
        );
        if self.groups_dirty {
            self.rebuild_groups(&gpu.device);
        }
        // Phase 97 : soumission anticipée. Le GPU calcule la TLAS et Lueur pendant que le
        // CPU trie les vues et enregistre la scène (wgpu n'a qu'une file : c'est la forme
        // portable du calcul asynchrone). Les écritures de tampons faites ensuite partent
        // avec le lot principal, soumis après celui-ci.
        if let Some(mut early) = early.take() {
            if let Some(clouds) = frame
                .clouds
                .filter(|_| frame.sky.as_ref().is_some_and(|s| s.living))
            {
                self.clouds.send(gpu, clouds);
            }
            self.timer.mark(&mut early, "Lueur (GI dynamique)");
            cpu.mark("Lueur et TLAS");
            if self.warming {
                self.warm_parts.push(early.finish());
            } else {
                gpu.queue.submit(std::iter::once(early.finish()));
            }
            early_submit_ms = cpu.mark(EARLY_SUBMIT_STAGE);
            self.early_submitted = true;
            self.timer.mark(encoder, EARLY_WAIT_PASS);
        } else {
            self.timer.mark(encoder, "Lueur (GI dynamique)");
            cpu.mark("Lueur et TLAS");
        }
        let main_view_proj = jitter_ndc * proj * view;
        let main_view = SceneUniform {
            view_proj: main_view_proj.to_cols_array_2d(),
            light_view_proj: plan.last_cascade.to_cols_array_2d(),
            // w : 0 pour la caméra principale, 1 pendant la capture d'une sonde.
            camera_pos: frame.camera.position.extend(0.0).to_array(),
            light_dir: plan.uniform.sun_dir,
            // w : lumière des couleurs dessinées telles quelles.
            light_color: (light.color * light.intensity.max(0.0))
                .extend(frame.drawn_light)
                .to_array(),
            // w : éclair en cours (ciel vivant).
            ambient: light
                .ambient
                .extend(
                    frame
                        .sky
                        .map_or(0.0, |s| if s.living { s.glow * s.scale() } else { 0.0 }),
                )
                .to_array(),
            shadow: [
                1.0 / self.sun_shadows.size as f32,
                frame.sky.map_or(0.0, |s| s.snow_cover),
                frame.time,
                self.sun_cascades.saturating_sub(1) as f32,
            ],
        };
        let capture_view = |view_proj: Mat4, position: Vec3| SceneUniform {
            view_proj: view_proj.to_cols_array_2d(),
            camera_pos: position.extend(1.0).to_array(),
            ..main_view
        };
        let mut views = vec![(MAIN_VIEW, main_view)];
        if let Some(grid) = &self.gi_grid {
            for &probe in &plan.gi_probes {
                let position = grid.position(probe);
                let faces = lighting::cube_faces(position, 0.01, 200.0);
                for (face, vp) in faces.iter().enumerate() {
                    views.push((
                        gi_view_slot(probe, face as u32),
                        capture_view(*vp, position),
                    ));
                }
            }
        }
        if let Some(position) = self.env_position {
            // Aussi loin que la caméra : une montagne se reflète dans un lac.
            let far = frame.shared_camera().far.max(500.0);
            let faces = lighting::cube_faces(position, 0.05, far);
            for &face in &plan.env_faces {
                views.push((
                    ENV_VIEW_BASE + face as u32,
                    capture_view(faces[face], position),
                ));
            }
        }
        views.sort_by_key(|(slot, _)| *slot);
        write_slots(&gpu.queue, &self.shadow_buffer, &plan.shadow_views);

        cpu.mark("plan d'éclairage et vues");
        // Phase 91 — Tamis : instances utiles à chaque vue, puis tampon d'instances.
        // Seuil de taille en pixels de l'image de sortie (indépendant de l'échelle de rendu).
        let cull_views = self.cull_views(frame, &settings, &plan, &views, (proj * view, focal));
        let culled = self.upload_instances(
            gpu,
            frame,
            (&order, keys, spheres, list.moved.as_deref()),
            (&settings, &plan, crowd_shadows),
            (cull_views, occlusion_on.then_some(focal)),
        );
        // Phase 94 : modèles en mémoire vidéo sous budget (avant les passes de dessin).
        if settings.streaming.enabled {
            self.note_model_needs(frame, &settings, (&order, spheres, &culled.visible), focal);
        }
        self.apply_streaming(gpu, &settings, frame.continuous);
        self.streaming_on = settings.streaming.enabled;
        self.stream_budget = u64::from(settings.streaming.budget_mb) * 1024 * 1024;
        self.profile.streaming = if self.streaming_on {
            self.residency.stats()
        } else {
            StreamingStats::default()
        };
        self.profile.budget = self.budget.stats(&settings.budget);
        self.fill_occlusion_profile();
        if self.groups_dirty {
            self.rebuild_groups(&gpu.device);
        }
        self.flesh.record(gpu, encoder, &self.joints, &self.models);
        // Phase 95 : une carte gardée se lit avec la matrice qui l'a dessinée.
        Self::apply_reused_shadows(&mut plan, &culled.kept, &mut views);
        let pieces: Vec<_> = (culled.kept.pieces.iter())
            .map(|p| (p.slot, p.view_proj.to_cols_array_2d()))
            .collect();
        write_slots(&gpu.queue, &self.shadow_buffer, &pieces);
        write_slots(&gpu.queue, &self.view_buffer, &views);
        gpu.queue
            .write_buffer(&self.lights_buffer, 0, bytemuck::bytes_of(&plan.uniform));
        self.mark_pass(gpu, encoder, "préparation (CPU → GPU)");
        cpu.mark("tri par vue, poses et envoi des instances");

        // Maille d'abord : ses clusters retenus pour la caméra projettent aussi leur ombre.
        self.wind.write(gpu, frame.wind_map);
        let mut foliage = frame.sky.as_ref().map(FoliageParams::from);
        if let Some(f) = foliage.as_mut() {
            // Les rafales traversent la forêt sans saut quand l'origine se déplace : leur
            // phase (`wind_offset`) compte la place de l'origine comme une avance de temps.
            f.time -= (self.origin.x * 0.11 + self.origin.z * 0.07) as f32 / 1.6;
        }
        self.maille.prepare(
            gpu,
            encoder,
            &MailleView {
                camera: &frame.camera,
                size,
                light: &frame.light,
                wind: foliage.map_or((glam::Vec2::ZERO, frame.time), |f| (f.wind, f.time)),
            },
        );
        self.timer
            .mark(encoder, "Maille (parcours et rastérisation logicielle)");
        // Avant les sondes : elles voient l'ombre des nuages de cette image, pas de la précédente.
        if let Some(sky) = &frame.sky {
            self.nature.ensure_samples(&gpu.device, msaa);
            self.nature
                .prepare(gpu, sky, &frame.camera, size, frame.grass);
        }
        self.mark_pass(gpu, encoder, "Maille et nature (préparation)");
        // Phase 106 : sans image précédente, le ciel est calculé en entier.
        let vault = settings.sky.enabled && frame.continuous && frame.sky.is_some();
        match (&frame.sky, frame.clouds) {
            (Some(sky), Some(clouds)) if sky.living => {
                // La Voûte a ses propres pipelines (phase 106).
                let samples = (!vault).then_some(msaa);
                if self.clouds.wake(gpu, self.nature.shared().0, samples) {
                    self.rebuild_groups(&gpu.device);
                }
                // Une capture isolée n'a pas d'images voisines pour lisser le grain.
                let steps = cloud_steps(settings.quality) * if frame.continuous { 1 } else { 3 };
                self.clouds.prepare(
                    gpu,
                    encoder,
                    self.nature.shared().1,
                    (sky, clouds, frame.camera.position),
                    (steps, frame.continuous),
                );
            }
            _ => self.clouds.rest(gpu),
        }
        let rain = frame.sky.as_ref().map(|sky| RainInput {
            sky,
            wheels: frame.clouds.map_or(&[], |c| c.water.wheels.as_slice()),
            cabin: frame.clouds.and_then(|c| c.water.cabin),
            lamps: frame.point_lights,
            eye: frame.camera.position,
            size,
            dt: if frame.continuous { frame.dt } else { 0.0 },
            detail: match settings.quality {
                Quality::Low => 0.3,
                Quality::Medium => 0.6,
                Quality::High | Quality::Ultra => 1.0,
            },
        });
        self.rain.prepare(gpu, self.nature.over_layouts(), rain);
        self.mark_pass(gpu, encoder, "ombre des nuages");
        self.shadow_passes(encoder, &culled, &plan, crowd_shadows);
        self.sun_tint_passes(encoder, &culled, &plan);
        self.mark_pass(gpu, encoder, "ombres");
        self.gi_passes(gpu, encoder, frame, &culled, &plan);
        self.mark_pass(gpu, encoder, "sondes GI");
        self.env_passes(gpu, encoder, frame, &culled, &plan);
        self.mark_pass(gpu, encoder, "sonde de reflets");
        if self.volumes.count() > 0 {
            self.light_volumes(gpu, encoder);
            self.mark_pass(gpu, encoder, "lumière dans la fumée");
            self.mark_pass(gpu, encoder, "lumière dans la fumée");
        }
        cpu.mark("ombres et sondes (enregistrement)");

        // Phase 121 : reflets tracés des vitres, que seul le verre à ombres par rayons sait lire.
        let mirrors = tlas_built
            && rt_shadows
            && rt_hybrid
            && rts.reflections
            && !rt_light
            && !rt_path
            && (self.loading_frame
                || self.patient
                || self.rt.as_ref().is_some_and(|rt| rt.hybrid.glass_ready()))
            && culled.main.iter().any(|g| self.mirrors(g));
        if let Some(rt) = self.rt.as_mut() {
            rt.glass.prepare(gpu, mirrors.then_some(size));
        }
        if let Some(rt) = self.rt.as_mut() {
            // Écran partagé, second œil : une seule mémoire ne suffit pas.
            let kept = shadow_rays.filter(|_| {
                rt.noted
                    && frame.continuous
                    && tlas_built
                    && !self.borrows_light
                    && frame.stereo.is_none()
                    && self.split.1 <= 1
            });
            let rows = match kept {
                Some((cone, samples)) => {
                    let lit = Lit {
                        sun: Vec3::from_slice(&plan.uniform.sun_dir),
                        cone,
                        samples,
                    };
                    let lamps: Vec<_> = important_lights(frame.point_lights, frame.camera.position)
                        .into_iter()
                        .map(|(_, p)| ((p.position, p.shape), p.range))
                        .collect();
                    (rt.memory).prepare(
                        gpu,
                        encoder,
                        size,
                        (main_view_proj, lit),
                        (&lamps, rt.tracer.changes()),
                    )
                }
                None => rt.memory.rest(),
            };
            let at = (4 + WATER_ROWS + 8 * MOST_PANES) as u64 * 16;
            gpu.queue
                .write_buffer(&rt.shadow_params, at, bytemuck::cast_slice(&rows));
        }
        let rt_group = if rt_shadows && tlas_built {
            self.rt_scene_group(gpu)
        } else {
            None
        };
        self.rt_used = rt_group.is_some();
        if !empty {
            self.drawn_rays = self.rt_used;
        }
        self.massive.prepare(
            gpu,
            encoder,
            (&frame.camera, aspect, frame.origin),
            (
                &frame.light,
                &LampInputs {
                    lights: &self.lights_buffer,
                    point_shadows: &self.point_shadows.view,
                    myriade: &self.myriade,
                },
            ),
            foliage,
            frame.continuous,
        );
        let has_glass = culled.main.iter().any(|g| self.shows_through(g));
        let has_liquid = !frame.water.is_empty() || !frame.tanks.is_empty();
        if has_liquid {
            // Un liquide arrêté garde sa couleur : une image sur deux si un objet bouge, quatre sur
            // cinq si c'est la caméra, bien plus longtemps si rien ne change. Le tour (2, 5, 25) ne
            // divise pas celui de la gigue (8) : chaque décalage de la TAA est quand même calculé.
            let alone = self.keeps_liquids
                && taa
                && msaa == 1
                && self.split.1 <= 1
                && frame.stereo.is_none()
                && !self.loading_frame;
            let objects = !frame.movers.is_empty()
                || !frame.joint_palette.is_empty()
                || !frame.crowd.is_empty()
                || !frame.swarms.is_empty()
                || !frame.particles.is_empty()
                || !frame.volumes.is_empty();
            let turns = self.post.previous_view_proj() != Some(proj * view);
            let (most, longest) = match (objects, turns) {
                (true, _) => (1, 0.1),
                (false, true) => (4, 0.1),
                (false, false) => (24, 0.5),
            };
            let sun = frame.light.direction * (frame.light.color * frame.light.intensity).length();
            let lamps = frame.point_lights.iter().map(|lamp| {
                let power = lamp.intensity * lamp.color.length();
                (lamp.position * power).extend(power)
            });
            let reuse = alone.then(|| Reuse {
                most,
                longest,
                still: !objects && !turns,
                objects: frame.instances.len(),
                light: sun.extend(frame.light.ambient.length()) + lamps.sum::<Vec4>(),
            });
            if frame.sky.is_none() {
                self.nature.prepare_without_sky(
                    gpu,
                    &frame.camera,
                    aspect,
                    (&frame.light, frame.clear_color, frame.time),
                );
            }
            self.liquid
                .get_or_insert_with(|| {
                    LiquidRenderer::new(gpu, self.nature.shared().0, self.clouds.shared().0)
                })
                .prepare(
                    gpu,
                    (msaa, size),
                    &SeaEye {
                        at: frame.camera.position,
                        view_proj: main_view_proj,
                        origin: frame.origin,
                        time: frame.time,
                        side: match settings.quality {
                            Quality::Low | Quality::Medium => 256,
                            Quality::High | Quality::Ultra => 512,
                        },
                        turn: if taa {
                            (self.post.frame_index() % 64 + 1) as f32
                        } else {
                            0.0
                        },
                        pixel: 2.0 * (0.5 * frame.camera.fov_y).tan() / size.1.max(1) as f32,
                        size,
                    },
                    (frame.water, frame.tanks),
                    // Sans photons, l'eau dessine elle-même la lumière au fond.
                    (has_glass, rts.caustics && caustics.is_empty()),
                    reuse,
                );
            self.hurry_liquids(frame, msaa);
            if let Some(liquid) = &self.liquid {
                self.timer.mark(encoder, "préparation (massif et nature)");
                liquid.draw_seas(encoder, self.patient || self.loading_frame);
                self.timer.mark(encoder, "mer (nappes)");
            }
        }
        self.effects.set_far_update(settings.budget.far_update_m);
        self.effects.prepare(
            gpu,
            encoder,
            &EffectsInput {
                camera: &frame.camera,
                view_proj: main_view_proj,
                size,
                time: frame.time,
                drawn_light: frame.drawn_light,
                continuous: frame.continuous,
                particles: frame.particles,
                decals: frame.decals,
                obstacles: frame.obstacles,
                grounds: frame.grounds,
            },
        );

        if fsr {
            self.upscaler.scene_target(gpu, size);
        }
        self.timer
            .mark(encoder, "préparation (massif, nature, effets)");
        cpu.mark("massif, nature, effets");
        // Phase 93 : pré-passe des occulteurs, pyramide Hi-Z, tri sur le GPU.
        if culled.occlusion.is_some() {
            self.record_occlusion(gpu, encoder, &culled, main_view_proj, (size, msaa));
            self.mark_pass(gpu, encoder, "pré-passe et occlusion (Hi-Z)");
        }
        let rt_frame = RtFrame {
            daylight: frame.drawn_light.max(1.0),
            lod_gap: lod_gap(&settings, focal),
            view_proj: jitter_ndc * proj * view,
            steady_view_proj: proj * view,
            lens: settings.camera.and_then(|c| c.thin_lens(proj.x_axis.x)),
            camera: frame.camera.position,
            sun_dir: light.direction,
            sun_color: light.color * light.intensity.max(0.0),
            sun_left: if light.intensity > 0.0 { sun_left } else { 0.0 },
            sky: frame.sky.map_or(
                {
                    let [r, g, b, _] = frame.clear_color.map(|c| c as f32);
                    [r, g, b, 0.0]
                },
                |_| [0.0, 0.0, 0.0, 1.0],
            ),
            ambient: light.ambient,
            // L'historique des rayons suit une seule caméra.
            reset: !frame.continuous || self.split.1 > 1,
        };
        // Phases 121 et 149 : matériaux, textures et lampes de la scène, lus par les rayons.
        self.reference_error = None;
        if tlas_built
            && (rt_path || rt_light || !caustics.is_empty())
            && let Err(e) = self.prepare_reference(
                gpu,
                encoder,
                frame,
                &order,
                (rts.shadow_softness, &caustics),
                rt_path,
            )
        {
            self.reference_error = Some(e);
        }
        let rt_light = rt_light && tlas_built && self.reference_error.is_none();
        self.path_covers = rt_light
            && self
                .rt
                .as_ref()
                .and_then(|rt| rt.reference.as_ref())
                .is_some_and(|r| r.stats.skipped == 0 && r.stats.simplified == 0);
        if rt_light {
            // Le verre est dessiné par les rayons, réfraction comprise.
            gpu.queue.write_buffer(
                &self.lights_buffer,
                (std::mem::offset_of!(LightsUniform, gi_counts) + 12) as u64,
                bytemuck::bytes_of(&1.0_f32),
            );
        }
        let volumes = self.volumes.count();
        let late = self.effects.has_late_work() || has_glass || volumes > 0;
        // Phase 123 : dès que deux sortes de transparents se mélangent (verre, fumée,
        // particules), tout passe par Vitrail : l'ordre est juste au pixel près.
        let ordered = has_glass
            || self.volumes.entangled(frame.camera.position)
            || (volumes > 0 && self.effects.has_particles())
            || self.effects.interleaved();
        let strands = self.prepare_strands(
            &gpu.device,
            &culled.main,
            (size, msaa, settings.culling.depth_first),
            rt_group.is_some(),
        );
        let skin = self.prepare_skin(
            &gpu.device,
            frame,
            &culled.main,
            (size, msaa, settings.culling.depth_first),
            rt_group.is_some(),
        );
        let groups = (&culled.main[..], culled.occlusion.as_ref());
        let laid = settings.culling.depth_first
            && !order.is_empty()
            && self.depth_prepass(encoder, groups, (msaa, strands));
        self.mark_pass(gpu, encoder, "profondeur d'abord");
        // Après la profondeur : le ciel que le décor cache n'est pas calculé.
        match &frame.sky {
            Some(sky) if vault => {
                let living = frame.clouds.filter(|_| sky.living);
                self.vault.wake(&gpu.device, living.is_some(), msaa);
                if living.is_some() {
                    let layouts = [self.nature.shared().0, self.clouds.shared().0];
                    self.vault.wake_over(&gpu.device, layouts);
                    if settings.sky.bounces > 0 {
                        let jobs = (self.vault).wake_bounce(&gpu.device, layouts, self.patient);
                        self.spare.run(jobs, false);
                    }
                }
                self.vault.prepare(
                    gpu,
                    encoder,
                    SkyGroups {
                        nature: self.nature.shared().1,
                        clouds: self.clouds.shared().1,
                    },
                    &VaultInput {
                        sky,
                        clouds: living,
                        camera: &frame.camera,
                        origin: frame.origin,
                        size,
                        settings: settings.sky,
                        view: frame.stereo.map_or(self.split.0, |s| usize::from(s.second)),
                        mirror: LiquidRenderer::mirrors_sky(
                            main_view_proj,
                            frame.camera.position,
                            frame.water,
                        ),
                        level: LiquidRenderer::highest(frame.water),
                        depth: (self.post.targets.as_ref())
                            .filter(|_| laid)
                            .map(|t| (&t.depth, msaa)),
                    },
                );
                self.mark_pass(gpu, encoder, "nuages (Voûte)");
            }
            _ => self.vault.rest(),
        }
        self.draw_scene(
            (&gpu.device, &mut *encoder),
            frame,
            (&culled.main, culled.occlusion.as_ref()),
            (order.is_empty(), strands, skin == Some(SkinWay::Together)),
            (msaa, late || has_liquid, laid),
            rt_group.as_ref(),
        );
        self.mark_pass(gpu, encoder, "scène (opaques, ciel, foules)");
        if let Some(way) = skin {
            self.spread_skin(
                gpu,
                encoder,
                frame,
                (proj * view, size, way),
                (&culled.main, culled.occlusion.as_ref()),
                rt_group.as_ref(),
            );
            self.mark_pass(gpu, encoder, "lumière sous la peau");
        }
        // Phase 124 : vitesse des objets, pour l'éclairage ultra, la TAA et le flou de mouvement.
        self.velocity_pass(
            gpu,
            encoder,
            frame,
            (view, proj, jitter_ndc),
            (
                LodMetric::Perspective {
                    eye: frame.camera.position,
                    focal,
                    tolerance: settings.culling.lod_error_px,
                },
                frame.continuous
                    && (rt_light
                        || self.between.is_some()
                        || rt_hybrid
                        || taa
                        || settings.motion_blur.enabled
                        || settings.camera.is_some_and(|c| c.motion_blur)),
            ),
        );
        self.mark_pass(gpu, encoder, "vitesse des objets");
        let mut lit_by_rays = None;
        if rt_light {
            lit_by_rays = self.run_path_light(
                gpu,
                encoder,
                &rts,
                &rt_frame,
                proj * view,
                !frame.continuous,
            );
            self.mark_pass(gpu, encoder, "éclairage ultra : écriture");
        }
        let traced = lit_by_rays.is_some();
        if traced && let Some(liquid) = &self.liquid {
            liquid.lit_by_rays(gpu, (frame.water, frame.tanks), &caustics);
        }
        let concentrated =
            tlas_built && !rt_path && !caustics.is_empty() && self.reference_error.is_none() && {
                self.post.copy_depth(&gpu.device, encoder);
                let waves = caustics.moves();
                self.run_caustics(
                    gpu,
                    encoder,
                    rts.caustic_photons,
                    &rt_frame,
                    (waves, traced),
                )
            };
        if concentrated {
            self.mark_pass(gpu, encoder, "caustiques");
        } else {
            self.rest_caustics();
        }
        let fresh = has_liquid && !self.liquid.as_ref().is_some_and(LiquidRenderer::reuses);
        if has_liquid {
            if has_glass && fresh {
                self.vitrail.ensure_samples(&gpu.device, 1);
                self.post.copy_depth(&gpu.device, encoder);
                if mirrors {
                    self.trace_glass(gpu, encoder, &culled.main, &rt_frame, frame);
                }
                let view = (size, msaa, false);
                self.accumulate_transparent(gpu, encoder, &settings, &culled, view, &rt_group);
                self.timer.mark(encoder, "liquides (verre)");
            }
            let view = (msaa, main_view_proj);
            self.draw_liquids(gpu, encoder, frame, view, (late, has_glass, taa));
            self.mark_pass(gpu, encoder, "liquides");
        }
        // Passe tardive : décals (profondeur lue), verre et particules (profondeur testée).
        // Maille relit aussi la profondeur (pyramide pour l'image suivante).
        let depth_copied = late || (msaa > 1 && !self.maille.is_empty());
        if depth_copied {
            self.post.copy_depth(&gpu.device, encoder);
        }
        if mirrors && !fresh {
            self.trace_glass(gpu, encoder, &culled.main, &rt_frame, frame);
            self.mark_pass(gpu, encoder, "reflets des vitres");
        }
        // Phase 75 : le verre passe par Vitrail (transparence sans tri) entre les décals et
        // les particules.
        if self.effects.has_particles() {
            self.bind_particles(gpu, encoder, size);
        }
        if volumes > 0
            && let Some(depth) = self.post.scene_views().map(|(d, _)| d)
        {
            let sun = &plan.uniform;
            self.volumes.prepare_draw(
                gpu,
                main_view_proj,
                frame.camera.position,
                (
                    Vec3::from_slice(&sun.sun_dir[..3]),
                    Vec3::from_slice(&sun.sun_color[..3]),
                ),
                size,
                settings.quality,
                depth,
                self.post.frame_index(),
            );
            if !ordered {
                self.volumes.draw_half(encoder, size);
            }
        }
        if late {
            if ordered {
                self.draw_late(gpu, encoder, LatePart::Decals, msaa);
                // Le verre éclairé avant les liquides ressert, sauf s'il se mêle à de la fumée ou des
                // particules : ses listes savent ce que les liquides cachent depuis.
                let alone = volumes == 0 && !self.effects.has_particles();
                let exact = settings.transparency.mode == crate::TransparencyMode::Exact;
                if !(fresh && has_glass && alone && exact) {
                    let view = (size, msaa, true);
                    self.accumulate_transparent(gpu, encoder, &settings, &culled, view, &rt_group);
                }
                self.timer
                    .mark(encoder, "décals, verre et fumée (éclairage)");
                self.draw_late(gpu, encoder, LatePart::Rest, msaa);
            } else {
                self.draw_late(gpu, encoder, LatePart::All, msaa);
            }
            self.timer
                .mark(encoder, "passe tardive (verre, décals, fumée, particules)");
        }
        if has_liquid {
            // La surface est dans la profondeur : ce qui est vu à travers ne doit pas être
            // tenu pour caché à l'image suivante.
            self.maille.invalidate_hzb();
        } else if frame.stereo.is_some() {
            // L'image suivante est celle de l'autre œil : une pyramide faite ici y cacherait
            // des objets visibles de lui seul.
            self.maille.invalidate_hzb();
        } else if let Some(targets) = self.post.targets.as_ref() {
            self.maille.build_hzb(
                &gpu.device,
                encoder,
                (targets.post_depth(), targets.msaa > 1, size),
            );
        }
        // Brouillard et pluie relisent la profondeur de la scène (copiée en R32Float si MSAA).
        if frame.sky.is_some() {
            if !depth_copied {
                self.post.copy_depth(&gpu.device, encoder);
            }
            if let (Some((depth, _)), Some(targets)) =
                (self.post.scene_views(), self.post.veil_targets())
            {
                if self.vault.active() {
                    let groups = SkyGroups {
                        nature: self.nature.shared().1,
                        clouds: self.clouds.shared().1,
                    };
                    self.vault
                        .draw_over(gpu, encoder, groups, targets, (depth, size));
                } else {
                    self.clouds
                        .draw_over(gpu, encoder, self.nature.shared().1, (targets, depth));
                }
                self.nature.draw_post(
                    gpu,
                    encoder,
                    (targets, depth),
                    self.cover.bindings(),
                    &self.rain,
                );
            }
            self.mark_pass(gpu, encoder, "brouillard et pluie");
        }

        // Phase 104 : reflets / AO ray tracés depuis le G-buffer, ou image path tracée.
        let (hybrid_out, path_done) = if tlas_built && (rt_hybrid || rt_path) {
            if !late && frame.sky.is_none() {
                self.post.copy_depth(&gpu.device, encoder);
            }
            let path = rt_path && self.reference_error.is_none();
            let out = self.run_ray_traced(gpu, encoder, &rts, &rt_frame, (rt_hybrid, path), frame);
            self.mark_pass(gpu, encoder, "rayons : fin");
            out
        } else {
            if let Some(rt) = self.rt.as_mut() {
                rt.hybrid.idle();
            }
            (None, false)
        };
        self.rt_stats = self.ray_tracing_report(
            gpu,
            &settings,
            (
                rt_shadows && sun_shadows && self.rt_used,
                hybrid_out.as_ref(),
                path_done,
            ),
            sun_shadows,
        );
        self.rt_stats.caustics = concentrated || (path_done && !caustics.is_empty());
        self.rt_stats.path_lighting = lit_by_rays.is_some();
        self.rt_stats.shadow_memory =
            self.rt_used && self.rt.as_ref().is_some_and(|rt| rt.memory.serves());
        self.rt_stats.path_fitted = lit_by_rays == Some(true);
        if self.light_waits(frame) {
            self.rt_stats.fallbacks.push(
                "éclairage ultra : shaders en préparation ; lumière de la haute qualité en attendant"
                    .to_owned(),
            );
        }
        self.post.set_ray_traced(hybrid_out, path_done);
        // Phase 210 : l'image calculée a déjà le flou de l'objectif.
        if let (true, true, Some(camera)) =
            (path_done, rt_frame.lens.is_some(), settings.camera.as_mut())
        {
            camera.depth_blur = false;
        }

        let still = self
            .rt
            .as_ref()
            .and_then(|rt| rt.light.as_ref())
            .filter(|_| rt_light)
            .map(|light| (light.settled(), light.posed()));
        let posed = still.map_or(0, |(_, frames)| self.settled_whole(frame, frames));
        let settled = still.map(|(frames, _)| frames.min(posed));
        let post_frame = PostFrame {
            view,
            proj,
            dt: frame.dt,
            time: frame.time,
            reset: !frame.continuous,
            jitter_uv: [jitter_px[0] / size.0 as f32, jitter_px[1] / size.1 as f32],
            light_dir: light.direction,
            drawn_light: frame.drawn_light,
            nits: scene_nits(settings.light_scale, light.intensity),
            // Avec les ombres par rayons, un objet posé touche déjà son ombre : l'écran ne
            // complète que les objets animés, que les rayons ne voient pas.
            contact_shadows: (settings.contact_shadows.enabled
                && (!rt_shadows || !self.rt_used || plan.uniform.sun_dir[3] > 1.5)
                && light.intensity > 0.0
                && light.direction.y < 0.0)
                .then_some((
                    settings.contact_shadows.length,
                    settings.contact_shadows.intensity,
                )),
            gi_strength: if lueur_on {
                settings.lueur.intensity
            } else if plan.gi_on {
                settings.gi.intensity
            } else {
                0.0
            },
            // Fond transparent (`clear_color` d'alpha < 1, sans ciel) : l'alpha est gardé.
            keep_alpha: frame.clear_color[3] < 1.0 && frame.sky.is_none(),
            settled,
            posed,
        };
        // Sortie du style (image finale avant style) ; avec FSR 1, le post-traitement
        // s'arrête à la taille de rendu et l'agrandissement écrit vers cette sortie.
        let styled_out = match (&self.style_target, styled) {
            (Some(t), true) => &t.view,
            _ => final_target,
        };
        let past_view = (self.post.previous_view_proj())
            .filter(|_| frame.continuous && !self.borrows_light && self.split.1 == 1);
        match (fsr, self.upscaler.scene_view()) {
            (true, Some(scene)) => {
                self.post.run(
                    gpu,
                    encoder,
                    scene,
                    size,
                    &settings,
                    &post_frame,
                    Some(&mut self.timer),
                );
                self.upscaler
                    .upscale(gpu, encoder, styled_out, (size, out_size), &frame.upscaling);
            }
            _ => self.post.run(
                gpu,
                encoder,
                styled_out,
                out_size,
                &settings,
                &post_frame,
                Some(&mut self.timer),
            ),
        }
        if let Some(between) = self.between.as_mut()
            && !self.borrows_light
            && let Some(targets) = self.post.targets.as_ref()
        {
            let motion = &self.post.motion;
            between.keep(
                gpu,
                encoder,
                &crate::three::between::RealFrame {
                    depth: targets.post_depth(),
                    velocity: (self.post.velocity_target(motion.current).map(|(v, _)| v))
                        .filter(|_| motion.live[motion.current]),
                    size,
                    view_proj: proj * view,
                    past: past_view,
                    proj,
                },
            );
            self.mark_pass(gpu, encoder, "distances gardées pour l'image créée");
        }
        if let (Some(source), true) = (&self.style_target, styled)
            && let Some((depth, _)) = self.post.scene_views()
        {
            self.effects.apply_style(
                gpu,
                encoder,
                (&source.view, depth),
                final_target,
                out_size,
                &frame.camera,
                &frame.style,
            );
        }
        self.mark_pass(gpu, encoder, "agrandissement FSR et style");
        if !frame.panels.is_empty() {
            self.post.copy_depth(&gpu.device, encoder);
            if let (Some(panels), Some((depth, _))) = (&self.panels, self.post.scene_views()) {
                let aspect = target_size.0.max(1) as f32 / target_size.1.max(1) as f32;
                panels.draw(
                    gpu,
                    encoder,
                    final_target,
                    depth,
                    (&frame.camera, aspect),
                    frame.panels,
                );
            }
            self.mark_pass(gpu, encoder, "panneaux d'interface");
        }
        if !self.more_to_come {
            self.timer.end_frame(encoder);
        }
        cpu.mark("scène et post-traitement (enregistrement)");
        self.profile.cpu_stages = cpu.stages;
        self.profile.cpu_ms = cpu_start.elapsed().as_secs_f32() * 1000.0;
        self.profile.submit_ms = early_submit_ms;
        let (created, ms) = crate::three::pipelines::take();
        if created > 0 && !self.loading_frame {
            self.pipeline_stutters += 1;
        }
        self.profile.pipelines_created = created;
        self.profile.pipelines_ms = ms;
        self.profile.pipeline_stutters = self.pipeline_stutters;
        self.profile.gpu_timing = self.timer.available();
        self.profile.passes.clone_from(&self.timer.last);
        self.profile.gpu_ms = busy_gpu_ms(&self.timer.last, self.timer.last_total);
        self.profile.early_submit = self.early_submitted;
        self.profile.lueur_cascades_updated = self.lueur.stats().cascades_updated;
        self.profile.far_particles_skipped = self.effects.far_skipped();
        self.steady.list = list;
        Ok(())
    }
}

/// Phase 210 : cd/m² par unité de lumière. À l'échelle d'origine, le soleil et les lampes n'ont pas
/// la même (phase 186) : le soleil décide dès qu'il éclaire vraiment.
fn scene_nits(scale: crate::LightScale, sun: f32) -> f32 {
    match scale {
        crate::LightScale::Real => crate::CANDELA_PER_UNIT,
        crate::LightScale::Classic => {
            let day = (sun.max(0.0) / 3.4).sqrt().min(1.0);
            crate::CANDELA_PER_UNIT * crate::REAL_DAYLIGHT.powf(day)
        }
    }
}

/// Pas de la marche dans les nuages.
/// Part du soleil que les nuages d'un ciel vivant laissent autour de la caméra.
pub(super) fn sun_left(frame: &Frame3d<'_>) -> f32 {
    match (&frame.sky, frame.clouds) {
        (Some(sky), Some(clouds)) if sky.living => {
            clouds.sun_left(frame.camera.position, -frame.light.direction)
        }
        _ => 1.0,
    }
}

fn cloud_steps(quality: Quality) -> u32 {
    match quality {
        Quality::Low => 48,
        Quality::Medium => 72,
        Quality::High => 104,
        Quality::Ultra => 144,
    }
}
