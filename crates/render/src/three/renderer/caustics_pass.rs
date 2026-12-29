//! Phase 212 : lumière concentrée par le verre, l'eau et le métal poli, préparée puis ajoutée à
//! l'image.

use std::borrow::Borrow;

use super::*;
use crate::three::caustics::{
    Bender, CausticPlan, CausticScreen, Launch, PlanInput, REALTIME_LAMPS, REFERENCE_LAMPS,
    ScreenInput, pools as smoothed_pools,
};
use crate::three::panes::{PaneChoice, PaneRaw};
use crate::three::pipelines::Job;
use crate::three::raytrace::TraceInstance;
use crate::three::reference::{CausticLight, hash_words};

/// Photons d'une image isolée : aucune suivante ne la complète.
const STILL_PHOTONS: u32 = 1 << 22;
/// Rayon (m) au-delà duquel un métal ou un verre est un décor : une façade, une carrosserie.
const LARGEST: f32 = 1.5;
/// Un métal plus rugueux n'est pas un miroir (`MIRROR_ROUGHNESS` de `trace.wgsl`).
const MIRROR_ROUGHNESS: f32 = 0.25;
/// Part de l'image courante dans la moyenne : l'eau ondule ; des objets bougent quelque part.
const WAVES: f32 = 0.3;
const MOVES: f32 = 0.08;

/// Usage des caustiques à cette image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CausticUse {
    /// Image de référence : tout est calculé, même hors du champ.
    World,
    /// Éclairage « ultra ».
    Ultra,
    /// Surfaces dessinées, avec des ombres par rayons ; `sun` : le soleil en a.
    Drawn { sun: bool },
}

/// Forme du maillage `mesh` de `instance`, s'il concentre la lumière qui le traverse ou s'y reflète.
/// `exact` (image de référence) : aussi un cube aplati en vitre, dont le reflet éclaire ce qui est
/// devant ; le temps réel le calcule sans photon (`panes.rs`).
fn bends_light(instance: &ModelInstance, mesh: &GpuMesh, exact: bool) -> Option<Bender> {
    let shape = mesh.bend.filter(|_| !mesh.open)?;
    let own = (instance.material.as_ref()).filter(|m| !m.keep_model_color);
    let glass = own.or(mesh.glass.as_deref());
    let clear = glass.is_some_and(|m| m.shading == ShadingModel::Glass && m.opacity < 0.5);
    let (metallic, roughness) = own.map_or((mesh.surface.metallic, mesh.surface.roughness), |m| {
        (m.metallic, m.roughness)
    });
    let mirror = shape.curved && metallic > 0.5 && roughness < MIRROR_ROUGHNESS;
    if !clear && !mirror {
        return None;
    }
    let scale = instance.transform.to_scale_rotation_translation().0;
    let (radius, share) =
        (shape.stretched(scale)).or_else(|| exact.then(|| (shape.reach(scale), 1.0)))?;
    let sphere = Sphere {
        center: instance.transform.transform_point3(shape.center),
        radius,
    };
    (sphere.center.is_finite() && sphere.radius > 0.0 && sphere.radius < LARGEST).then_some(
        Bender {
            key: (0, 0),
            sphere,
            share,
        },
    )
}

impl Renderer3d {
    /// Lot 33 : vitres plates dont le reflet du soleil est calculé pour chaque surface dessinée.
    pub(super) fn sun_panes<T: Borrow<ModelInstance>>(
        &self,
        eye: Vec3,
        order: &[T],
    ) -> Vec<PaneRaw> {
        let mut panes = PaneChoice::new(eye);
        for instance in order.iter().map(Borrow::borrow) {
            let own = (instance.material.as_ref()).filter(|m| !m.keep_model_color);
            if own.is_some_and(|m| m.shading != ShadingModel::Glass) {
                continue;
            }
            let Some(model) = (self.models.get(instance.model.0 as usize))
                .filter(|m| m.bends && !m.is_animated() && !m.reshaped)
            else {
                continue;
            };
            for mesh in &model.meshes {
                if let (Some(shape), Some(glass)) = (
                    mesh.bend.filter(|_| !mesh.open),
                    own.or(mesh.glass.as_deref()),
                ) {
                    panes.add(&shape, glass, (instance.transform, instance.tint));
                }
            }
        }
        panes.rows()
    }

    /// Surfaces qui concentrent la lumière à cette image. Vide tant que leurs programmes se
    /// compilent : la lumière traverse alors tout droit.
    pub(super) fn plan_caustics(
        &mut self,
        gpu: &GpuContext,
        frame: &Frame3d<'_>,
        order: &[&ModelInstance],
        used: CausticUse,
        (view_proj, msaa): (Mat4, u32),
    ) -> CausticPlan {
        let models = &self.models;
        let exact = used == CausticUse::World;
        let surfaces: Vec<_> = par_chunks(order, |part, start| {
            let mut found = Vec::new();
            for (k, instance) in part.iter().enumerate() {
                let Some(model) = models.get(instance.model.0 as usize) else {
                    continue;
                };
                if !model.bends || model.is_animated() || model.reshaped {
                    continue;
                }
                for (m, mesh) in model.meshes.iter().enumerate() {
                    found.extend(bends_light(instance, mesh, exact).map(|b| Bender {
                        key: ((start + k) as u32, m),
                        ..b
                    }));
                }
            }
            found
        })
        .concat();
        if surfaces.is_empty() && frame.water.is_empty() && frame.tanks.is_empty() {
            return CausticPlan::default();
        }
        let drawn = matches!(used, CausticUse::Drawn { .. });
        let sun = if used == (CausticUse::Drawn { sun: false }) {
            0.0
        } else {
            frame.light.color.max_element() * frame.light.intensity
        };
        // Les mêmes lampes que l'image de référence, dans le même ordre.
        let lit = |p: &&PointLight| p.intensity > 0.0 && p.range > 0.0 && p.position.is_finite();
        let mut lamps: Vec<_> = frame.point_lights.iter().filter(lit).collect();
        if drawn && lamps.iter().any(|p| p.modelled) {
            lamps.clear();
        }
        lamps.retain(|p| !p.modelled);
        let plan = CausticPlan::new(&PlanInput {
            surfaces,
            water: frame.water,
            tanks: frame.tanks,
            sun,
            sun_dir: frame.light.direction,
            lamps,
            most_lamps: if drawn {
                REALTIME_LAMPS
            } else {
                REFERENCE_LAMPS
            },
            eye: frame.camera.position,
            forward: (frame.camera.target - frame.camera.position).normalize_or_zero(),
            view: (used != CausticUse::World).then_some(view_proj),
            wind: frame.sky.map_or(glam::Vec2::ZERO, |s| s.wind),
            origin: frame.origin.as_vec3(),
            time: frame.sky.map_or(frame.time, |s| s.time),
        });
        if plan.is_empty() || used == CausticUse::World || self.patient || self.loading_frame {
            return plan;
        }
        let Some(rt) = self.rt.as_mut() else {
            return CausticPlan::default();
        };
        let device = &gpu.device;
        let screen = (rt.caustics).get_or_insert_with(|| CausticScreen::new(device));
        if rt.programs.photons.ready() && screen.ready(msaa) && rt.programs.texels_ready() {
            return plan;
        }
        let mut jobs: Vec<Job> = Vec::new();
        rt.programs.plan_photons(&mut jobs);
        screen.plan(msaa, &mut jobs);
        self.spare.first(jobs);
        CausticPlan::default()
    }

    /// Couleur moyenne des surfaces au contact de l'eau `lit`, pesées par leur aire : la lumière du fond y
    /// rebondit plusieurs fois avant de ressortir. `None` si les rayons n'en connaissent aucune.
    pub(super) fn pool_color(&self, lit: &LightsUniform) -> Option<Vec3> {
        if lit.pool_center[3] < 0.5 {
            return None;
        }
        let rt = self.rt.as_ref()?;
        let size = Vec3::from_slice(&lit.pool_size);
        let middle = Vec3::from_slice(&lit.pool_center) - Vec3::Y * size.y * 0.5;
        // Une paroi pile au bord de l'eau en fait partie.
        let half = size * 0.5 + 0.05;
        let (mut sum, mut whole) = (Vec3::ZERO, 0.0);
        for p in rt.tracer.placed.iter().filter(|p| !p.through && !p.lamp) {
            let Some(model) = self.models.get(p.model as usize) else {
                continue;
            };
            let (lo, hi) = world_box(&p.transform, model.bounds);
            let inside = hi.min(middle + half) - lo.max(middle - half);
            if !inside.is_finite() || inside.cmple(Vec3::ZERO).any() {
                continue;
            }
            let area = inside.x * inside.y + inside.y * inside.z + inside.z * inside.x;
            let area = area / model.meshes.len().max(1) as f32;
            let diffuse = Vec3::from(p.material.color) * (1.0 - p.material.metallic);
            sum += diffuse * area;
            whole += area;
        }
        (whole > 0.0).then(|| (sum / whole).clamp(Vec3::ZERO, Vec3::splat(0.95)))
    }

    /// Lumière à lancer, une fois les objets des rayons rangés.
    pub(super) fn caustic_light(
        plan: &CausticPlan,
        placed: &[TraceInstance],
        world: bool,
    ) -> Option<CausticLight> {
        (!plan.is_empty()).then(|| CausticLight {
            scene: plan.scene(placed.iter().map(|p| (p.source, p.mesh))),
            rows: plan.rows(),
            world,
            moves: plan.moves(),
        })
    }

    /// Lance les photons de l'image et ajoute leur lumière aux surfaces mates.
    pub(super) fn run_caustics(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        photons: u32,
        f: &RtFrame,
        (waves, traced): (bool, bool),
    ) -> bool {
        let Some(rt) = self.rt.as_mut() else {
            return false;
        };
        let (Some(reference), Some(tlas), Some(g), Some(targets)) = (
            rt.reference.as_ref(),
            rt.tracer.tlas(),
            self.post.gbuffer(),
            self.post.targets.as_ref(),
        ) else {
            return false;
        };
        let screen = (rt.caustics).get_or_insert_with(|| CausticScreen::new(&gpu.device));
        let Some(light) = reference.screen_caustics() else {
            screen.rest();
            return false;
        };
        let mut key = 0;
        for job in &light.scene.jobs {
            // Sans le numéro de l'objet, qui change quand un autre arrive.
            let raw = &job.raw;
            key = hash_words(key, bytemuck::cast_slice(&raw.center));
            key = hash_words(
                key,
                bytemuck::cast_slice(&[raw.radius.to_bits(), raw.light]),
            );
        }
        let floor = if waves {
            WAVES
        } else if tlas.any_moving {
            MOVES
        } else {
            0.0
        };
        let buffer = screen.photons(&gpu.device, encoder, g.size);
        let launch = Launch::Screen {
            photons: if f.reset { STILL_PHOTONS } else { photons },
            frame: self.post.frame_index(),
            view_proj: f.view_proj,
            eye: f.camera,
            size: g.size,
            traced,
            still: f.reset,
        };
        let pools = smoothed_pools(&light.scene, &launch);
        let units = reference.throw_to_screen(gpu, encoder, tlas, &launch, (&buffer, g.depth));
        self.timer.mark(encoder, "caustiques : photons");
        let Some(units) = units else {
            return false;
        };
        let Some(color) = scene_attachment(
            targets.hdr_ms.as_ref(),
            &targets.hdr[0],
            wgpu::LoadOp::Load,
            wgpu::StoreOp::Store,
        ) else {
            return false;
        };
        screen.show(
            gpu,
            encoder,
            &ScreenInput {
                depth: g.depth,
                view_proj: f.view_proj,
                eye: f.camera,
                units,
                key,
                sun: (f.sun_dir, f.sun_color),
                floor,
                reset: f.reset,
                pools,
            },
            (color, targets.msaa),
        );
        self.timer.mark(encoder, "caustiques : lissage");
        true
    }

    /// Aucune caustique à cette image.
    pub(super) fn rest_caustics(&mut self) {
        if let Some(screen) = self.rt.as_mut().and_then(|rt| rt.caustics.as_mut()) {
            screen.rest();
        }
    }
}
