//! Lumières d'une image : cascades, ombres réutilisées, sondes et Myriade.

use super::level_change::Spares;
use super::*;
use crate::three::floors::Above;
use crate::three::lights_gpu::POOL_ALBEDO;
use crate::three::pipelines::RenderPipeline;
use glam::Vec3Swizzles;

/// Phase 105 : rayons d'ombre par pixel d'une image isolée (une image continue en lance un
/// ou deux et compte sur le TAA).
pub(super) const STILL_SHADOW_RAYS: u32 = 32;

/// Lumières valides et leur rang dans `lights`, [`MAX_POINT_LIGHTS`] au plus : les plus
/// importantes vues de `camera` d'abord quand il y en a davantage (une longue rue garde ses
/// lampadaires proches).
pub(super) fn important_lights(lights: &[PointLight], camera: Vec3) -> Vec<(usize, &PointLight)> {
    let mut valid: Vec<(usize, &PointLight)> = lights
        .iter()
        .enumerate()
        .filter(|(_, p)| p.intensity > 0.0 && p.range > 0.0 && p.position.is_finite())
        .collect();
    if valid.len() > MAX_POINT_LIGHTS {
        let mut ranked: Vec<(f32, usize, &PointLight)> = valid
            .iter()
            .map(|&(i, p)| (cluster_light(p, 0), i, p))
            .map(|(light, i, p)| (myriade::priority(&light, camera), i, p))
            .collect();
        let order = |a: &(f32, usize, &PointLight), b: &(f32, usize, &PointLight)| {
            b.0.total_cmp(&a.0).then(a.1.cmp(&b.1))
        };
        ranked.select_nth_unstable_by(MAX_POINT_LIGHTS - 1, order);
        ranked.truncate(MAX_POINT_LIGHTS);
        ranked.sort_unstable_by(order);
        valid = ranked.into_iter().map(|(_, i, p)| (i, p)).collect();
    }
    valid
}

/// Lumière telle que Myriade la range.
fn cluster_light(p: &PointLight, shape: u32) -> ClusterLight {
    ClusterLight {
        position: p.position,
        range: p.range,
        color: p.color * p.intensity,
        ray_shadows: p.shadows,
        shape,
        beam: myriade::Beam::of(&p.shape),
    }
}

/// Phase 95 — Tamis : lumières ponctuelles qui reçoivent une carte d'ombre, avec leur
/// importance (1 = la plus proche, 0 = la plus lointaine) ; l'emplacement est l'indice dans
/// la liste. Seules les lumières dont la sphère d'influence touche le champ de la caméra
/// comptent ; les plus proches gagnent ; une lumière déjà ombrée garde son emplacement
/// (`slots`, mis à jour), donc sa carte en cache.
pub(super) fn select_shadowed_lights(
    points: &[(usize, &PointLight)],
    (eye, camera): (Vec3, &Frustum),
    max_maps: usize,
    slots: &mut [Option<(Vec3, f32)>; MAX_SHADOWED_POINT_LIGHTS],
) -> Vec<(usize, f32)> {
    let mut candidates: Vec<(usize, (f32, f32))> = points
        .iter()
        .enumerate()
        .filter(|(_, (_, p))| {
            p.shadows && camera.sphere(p.position, p.range) != crate::three::cull::Side::Outside
        })
        .map(|(i, (_, p))| {
            let away = p.position.distance(eye);
            // Dans la portée de plusieurs lampes, la plus proche d'abord.
            (i, ((away - p.range).max(0.0), away))
        })
        .collect();
    candidates.sort_by(|a, b| {
        let ((gap_a, away_a), (gap_b, away_b)) = (a.1, b.1);
        gap_a
            .total_cmp(&gap_b)
            .then(away_a.total_cmp(&away_b))
            .then(a.0.cmp(&b.0))
    });
    candidates.truncate(max_maps.min(MAX_SHADOWED_POINT_LIGHTS));
    let n = candidates.len();
    let importance = |rank: usize| {
        if n <= 1 {
            1.0
        } else {
            1.0 - rank as f32 / (n - 1) as f32
        }
    };
    let same = |p: &PointLight, (pos, range): (Vec3, f32)| {
        p.position.distance(pos) < 1e-3 && (p.range - range).abs() < 1e-3
    };
    let mut out: Vec<Option<(usize, f32)>> = vec![None; n];
    let mut free: Vec<usize> = Vec::new();
    let mut placed = vec![false; n];
    // Lumières qui gardent leur emplacement.
    for (slot, out_slot) in out.iter_mut().enumerate() {
        let Some(prev) = slots[slot] else {
            free.push(slot);
            continue;
        };
        match candidates
            .iter()
            .enumerate()
            .find(|(k, (i, _))| !placed[*k] && same(points[*i].1, prev))
        {
            Some((k, &(i, _))) => {
                placed[k] = true;
                *out_slot = Some((i, importance(k)));
            }
            None => free.push(slot),
        }
    }
    // Les autres prennent les emplacements libres.
    let mut free = free.into_iter();
    for (k, &(i, _)) in candidates.iter().enumerate() {
        if !placed[k]
            && let Some(slot) = free.next()
        {
            out[slot] = Some((i, importance(k)));
        }
    }
    let out: Vec<(usize, f32)> = out.into_iter().flatten().collect();
    *slots = [None; MAX_SHADOWED_POINT_LIGHTS];
    for (slot, &(i, _)) in out.iter().enumerate() {
        slots[slot] = Some((points[i].1.position, points[i].1.range));
    }
    out
}

/// Vrai si la face `face` de la carte d'ombre de `p` éclaire quelque chose que la caméra peut voir.
pub(super) fn face_matters(p: &PointLight, face: usize, camera: &Frustum) -> bool {
    let axis = [
        Vec3::X,
        Vec3::NEG_X,
        Vec3::Y,
        Vec3::NEG_Y,
        Vec3::Z,
        Vec3::NEG_Z,
    ][face.min(5)];
    // Hors du cône d'un projecteur : une face couvre jusqu'à 54,74° autour de son axe.
    if p.shape.kind == crate::LampKind::Spot {
        let away = p.shape.axis.angle_between(axis).to_degrees();
        let cone = p.shape.cones.1.clamp(-1.0, 1.0).acos().to_degrees();
        if away > cone + 54.75 {
            return false;
        }
    }
    let (u, v) = (axis.yzx() * p.range, axis.zxy() * p.range);
    let far = p.position + axis * p.range;
    camera.may_see(&[
        p.position,
        far + u + v,
        far + u - v,
        far - u + v,
        far - u - v,
    ])
}

/// Une passe de dessin de la scène vers une face de sonde.
pub(super) struct CapturePass<'a> {
    pub(super) color: &'a wgpu::TextureView,
    pub(super) depth: &'a wgpu::TextureView,
    pub(super) view_slot: u32,
}

/// La grille de sondes doit-elle être refaite (scène agrandie ou déplacée) ?
pub(super) fn grid_changed(old: Option<&ProbeGrid>, new: &ProbeGrid) -> bool {
    match old {
        None => true,
        Some(old) => {
            let tolerance = old.spacing.min_element() * 0.25;
            old.counts != new.counts
                || (old.origin - new.origin).abs().max_element() > tolerance
                || (old.spacing - new.spacing).abs().max_element() > tolerance
        }
    }
}

/// Pipelines des captures de sondes (statique, avec squelette) : couleur HDR seule, sans
/// MSAA (les sondes ne passent pas par le post-traitement).
pub(super) fn capture_set(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
) -> [Later<RenderPipeline>; 2] {
    let make = |label: &'static str, vs: &'static str, skinned: bool| {
        let (device, layout, shader) = (device.clone(), layout.clone(), shader.clone());
        Later::new(move || {
            let targets = [
                Some(wgpu::ColorTargetState {
                    format: HDR_FORMAT,
                    // L'alpha n'est pas une opacité, mais une distance (`probe_distance`).
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                }),
                None,
            ];
            make_sided_pipeline(
                &device,
                label,
                &layout,
                (&shader, vs),
                (skinned, 1),
                Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_probe"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &targets,
                }),
                // Prises à l'envers, les faces d'un cube éclaireraient chaque surface par derrière : un
                // sol au soleil serait noir dans les reflets.
                (
                    wgpu::DepthBiasState::default(),
                    true,
                    (wgpu::FrontFace::Cw, None),
                ),
            )
        })
    };
    [
        make("se_render.probe_capture", "vs_main", false),
        make("se_render.probe_capture_skinned", "vs_skinned", true),
    ]
}

/// Texels du diamètre de la vue dans une cascade : `wanted`, si la carte tient sur ce GPU.
pub(super) fn cascade_texels(device: &wgpu::Device, wanted: u32) -> u32 {
    wanted.min(device.limits().max_texture_dimension_2d - PAGE)
}

/// Ce que les cartes d'ombre demandent à cette image, une fois comparées à la précédente.
#[derive(Default)]
pub(super) struct ShadowWork {
    /// Cartes gardées, en tout ou en partie : emplacement, et matrice pour les lire.
    pub(super) reused: HashMap<u32, Mat4>,
    /// Place du coin de chaque cascade dans sa carte.
    pub(super) turns: [[f32; 2]; MAX_CASCADES],
    /// Morceaux de cascades à redessiner.
    pub(super) pieces: Vec<SunPiece>,
    /// Part redessinée des cascades, en nombre de cartes entières.
    pub(super) drawn: f32,
}

/// Morceau d'une cascade à redessiner seul.
pub(super) struct SunPiece {
    pub(super) cascade: u32,
    /// Emplacement de sa matrice.
    pub(super) slot: u32,
    pub(super) view_proj: Mat4,
    pub(super) corner: [u32; 2],
    pub(super) size: [u32; 2],
    /// Objets qui le touchent, dans l'ordre de dessin.
    pub(super) list: Vec<u32>,
}

/// Signe ce qu'un objet dessine dans une carte d'ombre ; faux s'il s'anime sans qu'on sache si
/// sa pose a changé.
fn sign_caster(models: &[GpuModel], instance: &ModelInstance, sig: &mut Signature) -> bool {
    let model = models.get(instance.model.0 as usize);
    let mut known = true;
    if instance.morph_weights.is_some() || model.is_some_and(|m| m.is_animated()) {
        // Un corps dont la chair et les os n'ont pas changé garde son ombre.
        let key = instance.still_key();
        known = key != 0;
        sig.add(key as u32);
        sig.add((key >> 32) as u32);
    }
    sig.add(instance.model.0);
    sig.add(model.map_or(0, |m| m.revision));
    sig.add_matrix(&instance.transform.to_cols_array_2d());
    if let Some(through) = instance.let_through() {
        through.iter().for_each(|c| sig.add(c.to_bits()));
    }
    known
}

/// Un voile ne fait pas d'ombre : elle se garde quand il bouge.
fn is_veil(instance: &ModelInstance) -> bool {
    (instance.material.as_ref()).is_some_and(MaterialOverride::is_veil)
}

/// Éclairage préparé pour une image (phase 20).
pub(super) struct LightingPlan {
    pub(super) uniform: LightsUniform,
    /// (emplacement, matrice) des passes d'ombre.
    pub(super) shadow_views: Vec<(u32, [[f32; 4]; 4])>,
    pub(super) cascade_count: u32,
    /// Carte de l'abri de la pluie, s'il en faut une.
    pub(super) cover: Option<CoverView>,
    /// Matrice de la dernière cascade (ombre simple des foules).
    pub(super) last_cascade: Mat4,
    /// (couche de la carte des lumières ponctuelles, emplacement de la matrice).
    pub(super) point_passes: Vec<(u32, u32)>,
    /// Fenêtre de chaque cascade, et première cascade lointaine (phase 95).
    pub(super) windows: Vec<PageWindow>,
    pub(super) far_from: usize,
    /// Phase 95 : (position, portée, importance 0..1) de chaque lumière ombrée, par
    /// emplacement.
    pub(super) point_info: Vec<(Vec3, f32, f32)>,
    /// Faces de ces lumières qui éclairent quelque chose dans le champ de la caméra.
    pub(super) point_seen: Vec<bool>,
    pub(super) gi_on: bool,
    /// Sondes à recapturer, triées.
    pub(super) gi_probes: Vec<u32>,
    /// Constante d'hystérésis (part de l'ancienne valeur).
    pub(super) gi_blend: f32,
    /// Remise à zéro des sondes avant la mise à jour.
    pub(super) gi_reset: bool,
    pub(super) env_faces: Vec<usize>,
    /// Indices (dans `Frame3d::point_lights`) des lumières ombrées par cubemap.
    pub(super) shadow_mapped: Vec<usize>,
}

/// Distance (m) laissée entre la sonde de réflexion et la boîte d'un objet.
const PROBE_MARGIN: f32 = 0.3;
/// Hauteur (m) de la sonde de réflexion posée d'office au-dessus du sol.
const PROBE_HEIGHT: f32 = 1.5;

/// Ce qui entoure un point de la scène.
#[derive(Default)]
struct Around {
    /// Objets dont la boîte le contient.
    boxes: u32,
    /// Première surface d'un sol ou d'un plafond au-dessus de lui.
    above: Option<Above>,
}

/// `p`, ou le milieu de l'étendue d'eau qui le recouvre, juste au-dessus : sous l'eau, une sonde
/// ne verrait que le fond ; du milieu, elle voit toutes les rives.
fn above_water(p: Vec3, water: &[WaterSurface]) -> Vec3 {
    water
        .iter()
        .filter(|w| w.flowing.is_none())
        .find(|w| {
            let d = (p.xz() - w.center.xz()).abs() * 2.0;
            d.x < w.size.x && d.y < w.size.y && p.y < w.center.y + 2.0
        })
        .map_or(p, |w| w.center + Vec3::Y * 2.0)
}

impl Renderer3d {
    /// Ce qui entoure `p` : objets dont la boîte le contient, première surface au-dessus.
    fn around(&self, instances: &[ModelInstance], p: Vec3) -> Around {
        // Les grandes villes ont des dizaines de milliers d'objets : un bloc par fil.
        par_chunks(instances, |part, _| self.around_in(part, p))
            .into_iter()
            .fold(Around::default(), |sum, part| Around {
                boxes: sum.boxes + part.boxes,
                above: Above::lowest(sum.above, part.above),
            })
    }

    fn around_in(&self, instances: &[ModelInstance], p: Vec3) -> Around {
        let mut around = Around::default();
        for i in instances {
            let Some(model) = self.models.get(i.model.0 as usize) else {
                continue;
            };
            // Loin de tout l'objet : inutile de décomposer sa matrice.
            let axes = [i.transform.x_axis, i.transform.y_axis, i.transform.z_axis];
            let largest = axes
                .iter()
                .fold(0.0f32, |m, a| m.max(a.truncate().length_squared()))
                .sqrt();
            let (lo, hi) = model.bounds;
            let middle = i.transform.transform_point3((lo + hi) * 0.5);
            let far = model.radius * largest * 1.001 + PROBE_MARGIN;
            // Un sol peut passer bien au-dessus du point : seul l'écart à plat compte.
            if (middle - p).xz().length_squared() > far * far {
                continue;
            }
            if let Some(floors) = &model.floors {
                let above = floors.above_in_world(i.transform, p);
                around.above = Above::lowest(around.above, above);
            }
            if middle.distance_squared(p) > far * far {
                continue;
            }
            let (scale, _, origin) = i.transform.to_scale_rotation_translation();
            if !origin.is_finite() {
                continue;
            }
            let local = i.transform.inverse().transform_point3(p);
            let margin = Vec3::splat(PROBE_MARGIN) / scale.abs().max(Vec3::splat(1e-4));
            if local.cmpge(lo - margin).all() && local.cmple(hi + margin).all() {
                around.boxes += 1;
            }
        }
        around
    }

    /// Remonte `p` au-dessus des sols qui le recouvrent, et compte les boîtes autour de lui.
    fn unburied(&self, instances: &[ModelInstance], mut p: Vec3) -> (Vec3, u32) {
        let mut around = self.around(instances, p);
        // Un terrain peut en cacher un autre ; quelques étages suffisent.
        for _ in 0..4 {
            let Some(Above::Ground(ground)) = around.above else {
                break;
            };
            p.y = ground + PROBE_HEIGHT;
            around = self.around(instances, p);
        }
        (p, around.boxes)
    }

    /// Point libre le plus proche de `wanted` : jamais sous un sol, et celui que le moins de
    /// boîtes d'objets contiennent (une pièce d'un seul maillage contient tous les points, elle
    /// ne change rien au choix).
    fn free_point(&self, instances: &[ModelInstance], wanted: Vec3) -> (Vec3, u32) {
        let mut best = self.unburied(instances, wanted);
        let start = best.0;
        for ring in [0.5, 1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0] {
            if best.1 == 0 {
                break;
            }
            for k in 0..8 {
                let (sin, cos) = (k as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                let side = start + Vec3::new(cos * ring, 0.0, sin * ring);
                let tried = self.unburied(instances, side);
                if tried.1 < best.1 {
                    best = tried;
                }
            }
            let tried = self.unburied(instances, start + Vec3::Y * ring);
            if tried.1 < best.1 {
                best = tried;
            }
        }
        best
    }

    /// Phase 71 : range les lumières dans les grappes de la caméra et envoie le tout au GPU.
    pub(super) fn prepare_myriade(
        &mut self,
        gpu: &GpuContext,
        frame: &Frame3d<'_>,
        settings: &PostSettings,
        (view, proj, size): (Mat4, Mat4, (u32, u32)),
        (shadow_mapped, has_scene, taa): (&[usize], bool, bool),
    ) {
        let m = &settings.myriade;
        let valid: Vec<(usize, &PointLight)> = frame
            .point_lights
            .iter()
            .enumerate()
            .filter(|(_, p)| p.intensity > 0.0 && p.range > 0.0 && p.position.is_finite())
            .collect();
        let active = m.enabled && has_scene;
        let ray_field = self.lueur.stats().active;
        let rays = if ray_field { m.shadow_rays } else { 0 };
        let mut lights: Vec<ClusterLight> = valid
            .iter()
            .copied()
            .filter(|(i, _)| !shadow_mapped.contains(i))
            .map(|(i, p)| cluster_light(p, self.lamp_shapes.get(i).copied().unwrap_or(0)))
            .collect();
        let camera = frame.camera.position;
        // `total_cmp` des priorités, qui sont positives : l'ordre de leurs bits.
        lights.sort_by_cached_key(|l| std::cmp::Reverse(myriade::priority(l, camera).to_bits()));
        lights.truncate(myriade::MAX_MYRIADE_LIGHTS);
        let near = frame.camera.near.max(1e-4);
        let far = frame.camera.far.max(near * 2.0);
        let clusters = if active {
            myriade::build_clusters(view, proj, near, far, &lights)
        } else {
            myriade::Clusters::default()
        };
        let stochastic = m.stochastic && taa;
        let flags = u32::from(active)
            | (u32::from(stochastic) << 1)
            | (u32::from(rays > 0) << 2)
            | (u32::from(!m.half_res) << 3)
            | (u32::from(std::env::var("SE_MYRIADE_DEBUG").as_deref() == Ok("1")) << 4);
        let params = MyriadeParams {
            grid: [
                myriade::CLUSTER_X,
                myriade::CLUSTER_Y,
                myriade::CLUSTER_Z,
                flags,
            ],
            screen: [
                size.0 as f32,
                size.1 as f32,
                near,
                myriade::CLUSTER_Z as f32 / (far / near).ln(),
            ],
            shadow: [
                rays,
                m.ray_steps,
                self.post.frame_index(),
                lights.len() as u32,
            ],
        };
        self.myriade.upload(&gpu.queue, &params, &lights, &clusters);
        self.myriade_stats = MyriadeStats {
            active,
            lights: valid.len() as u32,
            clustered: if active { lights.len() as u32 } else { 0 },
            visible: clusters.visible,
            shadow_mapped: shadow_mapped.len() as u32,
            ray_shadowed: if active && rays > 0 {
                lights.iter().filter(|l| l.ray_shadows).count() as u32
            } else {
                0
            },
            shadow_rays: if active { rays } else { 0 },
            stochastic: active && stochastic && rays > 0,
            half_res: active && rays > 0 && m.half_res,
            ray_field,
            clusters_used: clusters.used,
            max_per_cluster: clusters.max_per_cluster,
            dropped: clusters.dropped,
        };
    }

    /// Distance, devant la caméra, de la tête la plus proche qu'elle voit (phase 193).
    fn nearest_face(&self, frame: &Frame3d<'_>) -> Option<f32> {
        if !self.living_used {
            return None;
        }
        let camera = frame.shared_camera();
        let forward = (camera.target - camera.position).normalize_or(Vec3::NEG_Z);
        let cone = (camera.fov_y * 0.5).cos() * 0.7;
        (frame.instances.iter())
            .filter_map(|i| {
                let model = self.models.get(i.model.0 as usize)?;
                // Une tête ou des yeux, pas un corps entier.
                let size = i.transform.x_axis.truncate().length() * model.radius;
                if !model.living || size > 0.5 {
                    return None;
                }
                let to = i
                    .transform
                    .transform_point3((model.bounds.0 + model.bounds.1) * 0.5)
                    - camera.position;
                let ahead = to.dot(forward);
                (ahead > 0.0 && ahead + size > to.length() * cone).then_some(ahead)
            })
            .min_by(f32::total_cmp)
    }

    /// Prépare l'éclairage de l'image : cascades, lumières ponctuelles, textures d'ombre,
    /// sondes à mettre à jour, uniforme des lumières.
    pub(super) fn plan_lighting(
        &mut self,
        gpu: &GpuContext,
        frame: &Frame3d<'_>,
        settings: &PostSettings,
        (aspect, bounds, [empty, glass]): (f32, Option<(Vec3, Vec3)>, [bool; 2]),
    ) -> LightingPlan {
        let device = &gpu.device;
        let light = &frame.light;
        let sh = &settings.shadows;
        let (min, max) = bounds.unwrap_or((Vec3::splat(-5.0), Vec3::splat(5.0)));
        let center = (min + max) * 0.5;
        let radius = ((max - min).length() * 0.5).max(1.0);
        let sun_dir = light.direction.normalize_or(Vec3::NEG_Y);

        // Soleil : cascades.
        let sun_on = sh.enabled && light.shadows && !empty && light.intensity > 0.0;
        // Phase 95 : quand leur contenu change, les cascades lointaines peuvent attendre quelques
        // images (`far_cascade_interval`).
        let far_from = match sh.cascades {
            0 | 1 => MAX_CASCADES,
            2 => 1,
            _ => 2,
        };
        self.cascade_anchors = CascadeAnchors {
            origin: self.origin,
            face: self.nearest_face(frame),
        };
        let resolution = cascade_texels(device, sh.resolution);
        let cascades = if sun_on {
            lighting::cascades(
                frame.shared_camera(),
                aspect,
                sun_dir,
                (sh.distance, sh.cascades as usize, resolution),
                radius,
                &self.cascade_anchors,
            )
        } else {
            Vec::new()
        };
        let ray_traced =
            self.rt.is_some() && (frame.ray_traced_shadows || settings.ray_tracing.wants_shadows());
        self.sun_cascades = if sun_on { sh.cascades } else { 1 };
        let sun_size = if sun_on {
            (
                lighting::cascade_side(resolution),
                sh.cascades * if ray_traced { 2 } else { 1 },
            )
        } else {
            (1, 1)
        };
        if (self.sun_shadows.size, self.sun_shadows.layers) != sun_size {
            let spare = &mut self.level_change.spares.sun;
            let next = Spares::depth(spare, device, SUN_SHADOWS, sun_size);
            self.level_change.retired.sun = Some(std::mem::replace(&mut self.sun_shadows, next));
            self.groups_dirty = true;
            self.shadow_cache.clear();
        }

        // Teinte du soleil derrière le verre : les rayons la calculent eux-mêmes.
        let tinted = sun_on && !ray_traced && glass;
        let tint_size = if tinted {
            (lighting::cascade_side(resolution) / 2, sh.cascades)
        } else {
            (1, 1)
        };
        if (self.sun_tint.size, self.sun_tint.layers) != tint_size {
            self.sun_tint = TintArray::new(device, tint_size.0, tint_size.1);
            self.groups_dirty = true;
            self.shadow_cache.clear();
        }

        // Lumières ponctuelles : les premières avec `shadows` reçoivent une cubemap d'ombre.
        // Avec beaucoup de lumières, les plus importantes vues de la caméra d'abord (cartes
        // d'ombre pour les proches, rayons pour les autres avec Myriade).
        let points = important_lights(frame.point_lights, frame.camera.position);
        let max_maps = if settings.myriade.enabled {
            (settings.myriade.shadow_maps as usize).min(MAX_SHADOWED_POINT_LIGHTS)
        } else {
            4
        };
        let point_shadows_on = sh.enabled && sh.point_shadows && !empty;
        // Phase 95 : les lumières ombrées sont choisies par importance (les plus proches
        // de la caméra, parmi celles qui touchent le champ), et gardent leur emplacement.
        let shadowed = if point_shadows_on {
            let camera_frustum =
                Frustum::from_view_proj(frame.camera.projection(aspect) * frame.camera.view());
            select_shadowed_lights(
                &points,
                (frame.camera.position, &camera_frustum),
                max_maps,
                &mut self.point_slots,
            )
        } else {
            self.point_slots = [None; MAX_SHADOWED_POINT_LIGHTS];
            Vec::new()
        };
        let shadow_mapped: Vec<usize> = shadowed.iter().map(|&(i, _)| points[i].0).collect();
        // Phase 121 : projecteurs, panneaux, tubes et profils.
        let lamps = LampTable::new(
            frame.point_lights,
            self.rt.is_some()
                && settings.ray_tracing.wants_hybrid()
                && settings.ray_tracing.reflections,
        );
        self.myriade.write_shapes(&gpu.queue, &lamps.words);
        self.lamp_shapes = lamps.index;
        let mut raw_points = [PointLightRaw::default(); MAX_POINT_LIGHTS];
        for (i, (index, p)) in points.iter().enumerate() {
            let slot = shadowed
                .iter()
                .position(|&(index, _)| index == i)
                .map_or(-1.0, |slot| slot as f32);
            raw_points[i] = PointLightRaw {
                pos_range: p.position.extend(p.range).to_array(),
                color_shadow: (p.color * p.intensity).extend(slot).to_array(),
                shape: [self.lamp_shapes[*index] as f32, 0.0, 0.0, 0.0],
            };
        }
        // La texture ne rétrécit pas : une lampe qui sort du champ ne fait pas oublier les cartes
        // déjà dessinées, ni celles du soleil.
        let (old_size, old_layers) = (self.point_shadows.size, self.point_shadows.layers);
        let layers = shadowed.len() as u32 * 6;
        let point_size = if shadowed.is_empty() {
            (old_size, old_layers)
        } else if old_size == sh.point_resolution {
            (old_size, old_layers.max(layers))
        } else {
            (sh.point_resolution, layers)
        };
        if (old_size, old_layers) != point_size {
            let spare = &mut self.level_change.spares.points;
            let next = Spares::depth(spare, device, POINT_SHADOWS, point_size);
            self.level_change.retired.points =
                Some(std::mem::replace(&mut self.point_shadows, next));
            self.groups_dirty = true;
            self.shadow_cache.clear();
        }
        let mut point_vp = [[[0.0; 4]; 4]; MAX_SHADOWED_POINT_LIGHTS * 6];
        let mut shadow_views: Vec<(u32, [[f32; 4]; 4])> = cascades
            .iter()
            .enumerate()
            .map(|(i, c)| (i as u32, c.view_proj.to_cols_array_2d()))
            .collect();
        let mut point_passes = Vec::new();
        let mut point_info = Vec::with_capacity(shadowed.len());
        let mut point_seen = Vec::with_capacity(shadowed.len() * 6);
        let camera_frustum =
            Frustum::from_view_proj(frame.camera.projection(aspect) * frame.camera.view());
        for (slot, &(index, priority)) in shadowed.iter().enumerate() {
            let p = points[index].1;
            point_info.push((p.position, p.range, priority));
            for (face, vp) in lighting::point_faces(p.position, p.range)
                .iter()
                .enumerate()
            {
                let cols = vp.to_cols_array_2d();
                point_vp[slot * 6 + face] = cols;
                point_seen.push(face_matters(p, face, &camera_frustum));
                shadow_views.push((point_shadow_slot(slot, face), cols));
                point_passes.push(((slot * 6 + face) as u32, point_shadow_slot(slot, face)));
            }
        }

        // Abri de la pluie : une vue de dessus.
        let cover = CoverView::of(frame, self.origin);
        if self.cover.prepare(gpu, cover) {
            self.groups_dirty = true;
            self.shadow_cache.clear();
        }
        if let Some(cover) = cover {
            shadow_views.push((COVER_SLOT, cover.view_proj().to_cols_array_2d()));
        }

        // Une sonde mise à jour pendant un éclair en garderait la lumière plusieurs images après
        // lui : les sondes déjà prêtes attendent qu'il passe.
        let flashing = frame.continuous
            && (frame.sky).is_some_and(|s| if s.living { s.glow } else { s.flash() } > 0.01);

        // GI par sondes : grille ajustée à la scène, mise à jour progressive.
        let gi_on = settings.gi.enabled && !empty;
        if !self.borrows_light {
            self.main_probes = [gi_on, settings.reflections.enabled && !empty];
        }
        let [borrowed_gi, borrowed_env] = self.main_probes.map(|on| on && self.borrows_light);
        // Une caméra de panneau garde les siennes d'une image à l'autre.
        let unused = self.borrows_light || self.feed_histories.is_empty();
        let mut gi_probes = Vec::new();
        let mut gi_blend = 0.0;
        let mut gi_reset = false;
        if borrowed_gi {
            // Les sondes de l'image principale, telles quelles.
        } else if gi_on {
            let grid = ProbeGrid::fit(min, max, settings.gi.probe_spacing);
            let changed = grid_changed(self.gi_grid.as_ref(), &grid);
            if changed {
                self.gi_grid = Some(grid);
                self.gi_cursor = 0;
            }
            let count = self.gi_grid.map_or(0, |g| g.len());
            if changed || !frame.continuous {
                gi_probes = (0..count).collect();
                gi_reset = true;
            } else if !flashing {
                let n = settings.gi.probes_per_frame.clamp(1, count.max(1));
                gi_probes = (0..n).map(|i| (self.gi_cursor + i) % count).collect();
                gi_probes.sort_unstable();
                gi_probes.dedup();
                self.gi_cursor = (self.gi_cursor + n) % count;
                gi_blend = settings.gi.hysteresis;
            }
            if self.gi_capture.is_none() {
                self.gi_capture = Some(GiCapture::new(device));
            }
        } else if unused {
            self.gi_grid = None;
        }

        // Sonde de réflexion.
        let reflections_on = settings.reflections.enabled && !empty;
        let mut env_faces = Vec::new();
        if borrowed_env {
            // Les reflets de l'image principale, tels quels.
        } else if reflections_on {
            let size = settings.reflections.resolution.clamp(8, 1024);
            if self.env.as_ref().is_none_or(|e| e.size != size) {
                self.env = Some(EnvCube::new(device, size));
                self.groups_dirty = true;
            }
            let wanted = frame.reflection_probe.map_or_else(
                || {
                    let low = Vec3::new(center.x, min.y + PROBE_HEIGHT, center.z);
                    above_water(low, frame.water)
                },
                |p| p.position,
            );
            // Phase 121 : une sonde placée d'office sort des objets et du sol ; elle ne bouge que
            // si la scène change de place ou si un objet ou le terrain vient sur elle.
            let kept = self
                .env_position
                .filter(|_| self.env_wanted.distance(wanted) <= 0.25)
                .filter(|p| {
                    frame.reflection_probe.is_some() || {
                        let around = self.around(frame.instances, *p);
                        let buried = matches!(around.above, Some(Above::Ground(_)));
                        around.boxes <= self.env_boxes && !buried
                    }
                });
            let moved = kept.is_none();
            if moved {
                self.env_wanted = wanted;
                let (position, boxes) = if frame.reflection_probe.is_some() {
                    (wanted, 0)
                } else {
                    self.free_point(frame.instances, wanted)
                };
                self.env_position = Some(position);
                self.env_boxes = boxes;
            }
            let all_captured = self
                .env
                .as_ref()
                .is_some_and(|e| e.captured.iter().all(|c| *c));
            if moved || !frame.continuous || !all_captured {
                env_faces = (0..6).collect();
            } else if !flashing {
                env_faces = vec![self.env_cursor];
                self.env_cursor = (self.env_cursor + 1) % 6;
            }
        } else if self.env.is_some() && unused {
            self.env = None;
            self.env_position = None;
            self.groups_dirty = true;
        }

        // Repère du choix des cascades : la caméra qui les a placées.
        let shared = frame.shared_camera();
        let forward = (shared.target - shared.position).normalize_or(Vec3::NEG_Z);
        let mut cascade_vp = [[[0.0; 4]; 4]; MAX_CASCADES];
        let mut cascade_far = [0.0; 4];
        let mut cascade_texel = [0.0; 4];
        for (i, c) in cascades.iter().enumerate() {
            cascade_vp[i] = c.view_proj.to_cols_array_2d();
            cascade_far[i] = c.far;
            cascade_texel[i] = c.texel;
        }
        let grid = self.gi_grid.filter(|_| gi_on);
        // Couleur du ciel (reflets sans sonde) : brouillard du ciel physique, sinon le fond.
        let [r, g, b] = frame.sky.map_or(
            [
                frame.clear_color[0] as f32,
                frame.clear_color[1] as f32,
                frame.clear_color[2] as f32,
            ],
            |s| s.fog_color().to_array(),
        );
        let to_camera = |w: &WaterSurface| {
            let away = (shared.position - w.center).abs();
            glam::Vec2::new(away.x - w.size.x * 0.5, away.z - w.size.y * 0.5)
                .max(glam::Vec2::ZERO)
                .length()
        };
        let pool = (frame.water.iter())
            .filter(|w| !w.river)
            .min_by(|a, b| to_camera(a).total_cmp(&to_camera(b)));
        let baked = (frame.baked)
            .filter(|_| self.baked.status.active)
            .map(|b| b.uniform(frame.origin));
        let drowned = (frame.water.iter())
            .filter(|w| w.flowing.is_none())
            .min_by(|a, b| to_camera(a).total_cmp(&to_camera(b)));
        let mut uniform = LightsUniform {
            sun_dir: sun_dir.extend(f32::from(u8::from(sun_on))).to_array(),
            sun_color: (light.color * light.intensity.max(0.0))
                .extend(settings.relief.for_shader())
                .to_array(),
            ambient: light
                .ambient
                .extend(match (baked.is_some(), grid.is_some()) {
                    (true, _) => 2.0,
                    (_, true) => 1.0,
                    _ => 0.0,
                })
                .to_array(),
            sky: [
                r,
                g,
                b,
                if reflections_on {
                    settings.reflections.intensity
                } else {
                    0.0
                },
            ],
            main_cam_pos: shared.position.extend(cascades.len() as f32).to_array(),
            main_cam_fwd: forward
                .extend(if sh.filter == ShadowFilter::Pcss {
                    1.0
                } else {
                    0.0
                })
                .to_array(),
            cascade_vp,
            cascade_far,
            cascade_texel,
            shadow: [
                1.0 / self.sun_shadows.size as f32,
                sh.softness,
                points.len() as f32,
                1.0 / self.point_shadows.size as f32,
            ],
            points: raw_points,
            point_vp,
            gi_origin: grid
                .map_or(Vec3::ZERO, |g| g.origin)
                .extend(settings.gi.intensity)
                .to_array(),
            gi_spacing: grid.map_or(Vec3::ONE, |g| g.spacing).extend(0.0).to_array(),
            gi_counts: {
                let [x, y, z] = grid.map_or([1, 1, 1], |g| g.counts);
                [x as f32, y as f32, z as f32, 0.0]
            },
            baked_air: baked.map_or([0.0; 4], |b| b.air),
            baked_counts: baked.map_or([0; 4], |b| b.air_counts),
            probe: self
                .env_position
                .unwrap_or(Vec3::ZERO)
                .extend(self.env.as_ref().map_or(0.0, |e| (e.mips - 1) as f32))
                .to_array(),
            brdf_table: crate::three::brdf::table_rows(),
            pool_center: pool.map_or([0.0; 4], |w| w.center.extend(1.0 + POOL_ALBEDO).to_array()),
            pool_size: pool.map_or([0.0; 4], |w| [w.size.x, w.depth, w.size.y, POOL_ALBEDO]),
            pool_sigma: pool.map_or([0.0; 4], |w| {
                Vec3::from(w.look.absorption(w.depth))
                    .extend(POOL_ALBEDO)
                    .to_array()
            }),
            cascade_turn: [[0.0; 4]; MAX_CASCADES],
            drowned: drowned.map_or([0.0; 4], |w| [w.center.x, w.center.z, w.center.y, 1.0]),
            drowned_half: drowned.map_or([0.0; 4], |w| [w.size.x * 0.5, w.size.y * 0.5, 0.0, 0.0]),
        };
        if let Some(b) = baked {
            uniform.gi_origin = b.origin;
            uniform.gi_spacing[..3].copy_from_slice(&b.spacing);
            uniform.gi_counts[..3].copy_from_slice(&b.counts);
        }
        LightingPlan {
            uniform,
            shadow_views,
            cascade_count: cascades.len() as u32,
            cover,
            last_cascade: cascades.last().map_or(Mat4::IDENTITY, |c| c.view_proj),
            point_passes,
            windows: cascades.iter().map(|c| c.window).collect(),
            far_from,
            point_info,
            point_seen,
            gi_on: grid.is_some(),
            gi_probes,
            gi_blend,
            gi_reset,
            env_faces,
            shadow_mapped,
        }
    }

    /// Phase 95 — Tamis : compare ce que chaque carte d'ombre doit contenir à ce qu'elle
    /// contient déjà, et décide de ce qui est à redessiner. Les cascades du soleil le sont carré
    /// par carré ([`crate::three::shadow_pages`]), les autres cartes d'un bloc.
    pub(super) fn decide_shadows(
        &mut self,
        frame: &Frame3d<'_>,
        (order, spheres): (&[&ModelInstance], &[Sphere]),
        (lists, views): (&[(Vec<u32>, ViewCounts)], &[CullView]),
        (settings, plan, crowd_shadows): (&PostSettings, &LightingPlan, bool),
    ) -> ShadowWork {
        let sh = &settings.shadows;
        let (suns, others): (Vec<usize>, Vec<usize>) = (0..views.len())
            .filter(|&v| views[v].kind == ViewKind::Shadow)
            .partition(|&v| views[v].slot < plan.cascade_count);
        if suns.is_empty() && others.is_empty() {
            self.shadow_cache.counts = Default::default();
            return ShadowWork::default();
        }
        let models = &self.models;
        // Phase 105 : une vue par fil. Avec 200 000 objets, les cascades en contiennent presque
        // autant chacune, et les parcourir l'une après l'autre coûtait plusieurs millisecondes.
        let work: usize = others.iter().map(|&v| lists[v].0.len()).sum();
        let signatures: Vec<Option<u64>> = par_jobs_if(work, others.len(), |k| {
            let mut sig = Signature::default();
            for &i in &lists[others[k]].0 {
                let instance = order[i as usize];
                if !is_veil(instance) && !sign_caster(models, instance, &mut sig) {
                    return None;
                }
            }
            Some(sig.finish())
        });
        let requests: Vec<ShadowRequest> = others
            .iter()
            .zip(&signatures)
            .filter_map(|(&v, &signature)| {
                let slot = views[v].slot;
                let (_, cols) = plan.shadow_views.iter().find(|(s, _)| *s == slot)?;
                let kind = if slot == COVER_SLOT {
                    ShadowKind::Cascade {
                        index: usize::MAX,
                        center: plan.cover?.center,
                        radius: CoverView::HALF,
                    }
                } else {
                    let layer = plan.point_passes.iter().find(|(_, s)| *s == slot)?.0;
                    let (position, range, priority) = *plan.point_info.get(layer as usize / 6)?;
                    ShadowKind::PointFace {
                        priority,
                        position,
                        range,
                        visible: plan.point_seen.get(layer as usize) != Some(&false),
                    }
                };
                Some(ShadowRequest {
                    slot,
                    kind,
                    view_proj: Mat4::from_cols_array_2d(cols),
                    signature,
                })
            })
            .collect();
        let policy = CachePolicy {
            enabled: sh.cache,
            far_from: plan.far_from,
            far_interval: sh.far_cascade_interval,
            point_faces_per_frame: sh.point_faces_per_frame,
        };
        let decisions = self
            .shadow_cache
            .decide(&requests, policy, frame.continuous);
        let reused = requests
            .iter()
            .zip(decisions)
            .filter_map(|(r, d)| match d {
                ShadowDecision::Reuse(m) => Some((r.slot, m)),
                ShadowDecision::Render => None,
            })
            .collect();
        let mut out = ShadowWork {
            reused,
            ..ShadowWork::default()
        };

        // Soleil. Foule animée, gravats et Maille se dessinent d'un bloc, comme les couches à part
        // des objets animés quand le reste de l'ombre vient des rayons.
        let rubble = (self.rubble.as_ref()).is_some_and(RubbleRenderer::casts_shadows);
        let redraw = if crowd_shadows || rubble || self.maille.casts_shadows() {
            Redraw::Always
        } else if self.sun_shadows.layers > plan.cascade_count {
            Redraw::Together
        } else {
            Redraw::Pages
        };
        let number = self.shadow_cache.frame();
        let keep = sh.cache && frame.continuous;
        let mut maps = std::mem::take(&mut self.shadow_cache.sun);
        if !keep {
            maps = Default::default();
        }
        let mut steps: Vec<Option<SunStep>> = suns.iter().map(|_| None).collect();
        let parts: Vec<_> = (maps.iter_mut()).zip(&suns).zip(&mut steps).collect();
        // Peu d'objets : réveiller des fils coûterait plus que le travail.
        let work: usize = suns.iter().map(|&v| lists[v].0.len()).sum();
        par_each_if(work, parts, |((map, &v), out)| {
            let index = views[v].slot as usize;
            let (Some(window), Some((_, cols))) =
                (plan.windows.get(index), plan.shadow_views.get(index))
            else {
                return;
            };
            let lod = views[v].lod;
            let (ids, casters): (Vec<u32>, Vec<Caster>) = (lists[v].0.iter())
                .filter(|&&i| !is_veil(order[i as usize]))
                .map(|&i| {
                    let mut sig = Signature::default();
                    if !sign_caster(models, order[i as usize], &mut sig) {
                        sig.add(number as u32);
                    }
                    let signature = sig.finish();
                    let sphere = spheres[i as usize];
                    let instance = order[i as usize];
                    let model = models.get(instance.model.0 as usize);
                    let solid = !draw_key(instance).0;
                    let level = model.map_or(&[][..], |m| {
                        m.level(lod.pick(m, (&instance.transform, &sphere), solid))
                    });
                    let weight = level.iter().map(|m| m.index_count as f32 / 3.0).sum();
                    let caster = Caster {
                        sphere,
                        signature,
                        weight,
                        split: level.iter().any(|m| m.cells.is_some()),
                    };
                    (i, caster)
                })
                .unzip();
            let wait = if index >= plan.far_from {
                sh.far_cascade_interval
            } else {
                1
            };
            let held = map
                .as_ref()
                .and_then(|m| Some((m.held(window, (number, wait))?, m.clone())));
            let view = (window, Mat4::from_cols_array_2d(cols));
            let mut step = PageMap::step(map, view, &casters, (number, redraw));
            let mut waits = false;
            if let Some((view, old)) = held
                && step.work != PageWork::Keep
            {
                // Changée, mais refaite il y a peu : elle attend telle quelle.
                *map = Some(old);
                step = PageStep {
                    work: PageWork::Keep,
                    view,
                    drawn: 0.0,
                };
                waits = true;
            }
            if let PageWork::Pieces(pieces) = &mut step.work {
                for id in pieces.iter_mut().flat_map(|p| &mut p.casters) {
                    *id = ids[*id as usize];
                }
            }
            *out = Some((step, waits));
        });
        self.shadow_cache.sun = maps;
        let counts = &mut self.shadow_cache.counts;
        for (cascade, step) in steps.into_iter().enumerate() {
            let Some((step, waits)) = step else { continue };
            out.turns[cascade] = step.view.turn;
            out.drawn += step.drawn;
            if step.work == PageWork::Whole {
                counts.rendered += 1;
                continue;
            }
            out.reused.insert(cascade as u32, step.view.view_proj);
            let PageWork::Pieces(pieces) = step.work else {
                if waits {
                    counts.deferred += 1;
                } else {
                    counts.reused += 1;
                }
                continue;
            };
            counts.rendered += 1;
            out.pieces
                .extend(pieces.into_iter().enumerate().map(|(k, p)| SunPiece {
                    cascade: cascade as u32,
                    slot: piece_slot(cascade, k),
                    view_proj: p.view_proj,
                    corner: p.corner,
                    size: p.size,
                    list: p.casters,
                }));
        }
        out
    }

    /// Phase 95 : remplace dans l'uniforme des lumières (et dans les vues, pour la
    /// dernière cascade) la matrice des cartes gardées par celle qui les a dessinées.
    pub(super) fn apply_reused_shadows(
        plan: &mut LightingPlan,
        work: &ShadowWork,
        views: &mut [(u32, SceneUniform)],
    ) {
        for (to, turn) in plan.uniform.cascade_turn.iter_mut().zip(work.turns) {
            to[..2].copy_from_slice(&turn);
        }
        if work.reused.is_empty() {
            return;
        }
        for (&slot, m) in &work.reused {
            let cols = m.to_cols_array_2d();
            if slot < plan.cascade_count {
                plan.uniform.cascade_vp[slot as usize] = cols;
                if slot + 1 == plan.cascade_count {
                    plan.last_cascade = *m;
                }
            } else if let Some(&(layer, _)) = plan.point_passes.iter().find(|(_, s)| *s == slot)
                && let Some(vp) = plan.uniform.point_vp.get_mut(layer as usize)
            {
                *vp = cols;
            }
        }
        let last = plan.last_cascade.to_cols_array_2d();
        // Maille ne lit que cette vue : la place du coin y voyage avec le numéro de la couche.
        let [x, y] = work.turns[plan.cascade_count.saturating_sub(1) as usize]
            .map(|t| (t / (plan.uniform.shadow[0] * PAGE as f32)).round());
        for (_, v) in views.iter_mut() {
            v.light_view_proj = last;
            v.shadow[3] += 8.0 * (x + 128.0 * y);
        }
    }
}

/// Décision d'une cascade ; vrai si elle a changé mais attend.
type SunStep = (PageStep, bool);
