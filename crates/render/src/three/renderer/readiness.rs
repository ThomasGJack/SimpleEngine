//! Pipelines des matières pas encore compilés : ce que l'image demande passe devant, et ce qui
//! n'est pas prêt attend sans arrêter le jeu.
//!
//! Le shader des matières existe en une cinquantaine de variantes, qui font l'essentiel du temps
//! de compilation, et une scène n'en montre que quelques-unes. L'écran d'attente ne prépare que
//! celles-là ([`Renderer3d::warm_up`]) ; les autres se créent à côté du jeu. Un objet qui en
//! demande une avant l'heure la fait passer devant et apparaît quand elle est prête ; s'il lui
//! manque seulement ses couches (neige, boue) ou son style, il se montre d'abord sans eux.

use std::collections::{HashMap, HashSet};

use super::*;
use crate::three::pipelines::Job;

/// Variantes d'un maillage : un bit par combinaison de [`mesh_kind`].
pub(super) type Kinds = u16;

/// Maillage simple et opaque : le sol, les murs. Sans son pipeline, rien ne se dessine.
const PLAIN: Kinds = 1;

/// Combinaison cartes, squelette, blend shapes, transparent, en numéro de 0 à 15.
fn mesh_kind(detail: bool, skinned: bool, morph: bool, glass: bool) -> u32 {
    u32::from(detail)
        | u32::from(skinned) << 1
        // Le verre ignore les blend shapes.
        | u32::from(morph && !glass) << 2
        | u32::from(glass) << 3
}

/// Variantes que demandent `meshes`, pour un objet opaque et pour un objet transparent.
pub(super) fn mesh_kinds<'a>(meshes: impl Iterator<Item = &'a GpuMesh>) -> [Kinds; 2] {
    let mut kinds = [0; 2];
    for mesh in meshes {
        for (kinds, transparent) in kinds.iter_mut().zip([false, true]) {
            *kinds |= 1
                << mesh_kind(
                    mesh.detail.is_some(),
                    mesh.skin.is_some(),
                    mesh.morph.is_some(),
                    transparent || mesh.see_through,
                );
        }
    }
    kinds
}

/// Shader du jeu, et couches ou style : ce qui choisit les pipelines d'un objet en plus de ses
/// maillages.
type Family = (Option<ShaderId>, bool);

/// Pipelines utilisés par l'image : ombres par rayons, et échantillons MSAA.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Source {
    rays: bool,
    msaa: u32,
}

/// Objets montrés par une image dont tous les pipelines ne sont pas prêts.
pub(super) struct Shown<'a> {
    pub(super) instances: Vec<&'a ModelInstance>,
    /// Pour chacun : dessiné sans ses couches ni son style, en attendant.
    pub(super) without_layers: Vec<bool>,
}

impl Renderer3d {
    /// Pipelines que `settings` demande.
    fn source(&self, frame: &Frame3d<'_>, settings: &PostSettings) -> Source {
        // L'éclairage par pixel de l'ultra dessine sans MSAA.
        let lit_by_rays = settings.ray_tracing.wants_path_lighting()
            && self.rt.is_some()
            && frame.stereo.is_none()
            && self.split.1 <= 1;
        Source {
            rays: self.rt.is_some()
                && (frame.ray_traced_shadows || settings.ray_tracing.wants_shadows()),
            msaa: if lit_by_rays {
                1
            } else {
                self.post.msaa_for(settings.msaa)
            },
        }
    }

    /// Pipelines d'une famille, sans puis avec les matières à cartes.
    fn family_sets(&self, source: Source, (shader, layers): Family) -> [Option<&PbrSet>; 2] {
        let traced = self
            .rt
            .as_ref()
            .filter(|_| source.rays && shader.is_none())
            .map(|rt| &rt.pipelines);
        let custom = shader.and_then(|id| self.custom.get(&id));
        let sets = traced
            .or(custom.map(|c| &c.pipelines))
            .unwrap_or(&self.base);
        [false, true].map(|detail| {
            let variant = PbrVariant {
                samples: source.msaa,
                layers_and_style: layers,
                detail,
            };
            for_variant(sets, variant)
        })
    }

    /// Variantes d'une famille prêtes à dessiner.
    fn ready_kinds(&self, source: Source, family: Family) -> Kinds {
        let sets = self.family_sets(source, family);
        (0..16)
            .filter(|kind| {
                sets[(kind & 1) as usize].is_some_and(|set| {
                    set.slot(kind & 8 != 0, kind & 2 != 0, kind & 4 != 0)
                        .ready()
                })
            })
            .fold(0, |ready, kind| ready | 1 << kind)
    }

    /// Ajoute à `jobs` les variantes `kinds` d'une famille.
    fn plan_kinds(&self, source: Source, family: Family, kinds: Kinds, jobs: &mut Vec<Job>) {
        let sets = self.family_sets(source, family);
        for kind in (0..16).filter(|kind| kinds >> kind & 1 == 1) {
            if let Some(set) = sets[(kind & 1) as usize] {
                set.slot(kind & 8 != 0, kind & 2 != 0, kind & 4 != 0)
                    .plan(jobs);
            }
        }
    }

    fn family(i: &ModelInstance) -> (Family, bool) {
        let (transparent, layers, shader, ..) = draw_key(i);
        ((shader, layers), transparent)
    }

    fn instance_kinds(&self, i: &ModelInstance, transparent: bool) -> Kinds {
        self.models
            .get(i.model.0 as usize)
            .map_or(0, |model| model.kinds[usize::from(transparent)])
    }

    /// Travaux de compilation des matières que montre `frame`.
    pub(super) fn material_jobs(&mut self, gpu: &GpuContext, frame: &Frame3d<'_>) -> Vec<Job> {
        let settings = frame.post.sanitized();
        let source = self.source(frame, &settings);
        let mut wanted: HashMap<Family, Kinds> = HashMap::from([((None, false), PLAIN)]);
        for i in frame.instances {
            let (family, transparent) = Self::family(i);
            *wanted.entry(family).or_default() |= self.instance_kinds(i, transparent);
        }
        for (_, layers_and_style) in wanted.keys() {
            for detail in [false, true] {
                let variant = PbrVariant {
                    samples: source.msaa,
                    layers_and_style: *layers_and_style,
                    detail,
                };
                if !detail || self.detail_used {
                    self.ensure_pbr(&gpu.device, variant);
                }
            }
        }
        let mut jobs = Vec::new();
        for (family, kinds) in wanted {
            self.plan_kinds(source, family, kinds, &mut jobs);
        }
        jobs
    }

    /// Compile d'avance les matières les plus courantes, avant de savoir ce que montre la scène.
    pub(super) fn common_material_jobs(&self, settings: &PostSettings) -> Vec<Job> {
        let source = Source {
            rays: self.rt.is_some() && settings.ray_tracing.wants_shadows(),
            msaa: self.post.msaa_for(settings.msaa),
        };
        let mut jobs = Vec::new();
        // Le tracé des reflets d'abord : c'est le plus long.
        self.trace_jobs(settings, &mut jobs);
        self.plan_kinds(source, (None, false), PLAIN, &mut jobs);
        jobs
    }

    /// Ajoute à `jobs` les tracés des reflets, de l'occlusion et des vitres, si `settings` les
    /// demande.
    pub(super) fn trace_jobs(&self, settings: &PostSettings, jobs: &mut Vec<Job>) {
        if settings.ray_tracing.wants_hybrid()
            && let Some(rt) = &self.rt
        {
            rt.hybrid.plan(jobs);
        }
    }

    /// Reflets et occlusion tracés, demandés en jeu avant d'être compilés : l'image s'en passe
    /// en attendant, comme avec le ray tracing coupé.
    fn without_unready_traces(&mut self, settings: &mut PostSettings) {
        let ready = self.rt.as_ref().is_none_or(|rt| rt.hybrid.ready());
        if ready || self.loading_frame || self.patient || !settings.ray_tracing.wants_hybrid() {
            return;
        }
        let mut jobs = Vec::new();
        self.trace_jobs(settings, &mut jobs);
        self.spare.first(jobs);
        settings.ray_tracing.reflections = false;
        settings.ray_tracing.ao = false;
        settings.ray_tracing.bounce_light = false;
    }

    /// Éclairage par pixel de l'ultra, que le pilote met des dizaines de secondes à compiler au
    /// tout premier lancement : la partie commence sans lui, avec les reflets et la lumière
    /// indirecte de la haute qualité, et il prend le relais dès qu'il est prêt.
    fn without_unready_light(&mut self, frame: &Frame3d<'_>, settings: &mut PostSettings) {
        if !self.light_waits(frame) {
            return;
        }
        let mut jobs = Vec::new();
        if let Some(rt) = &self.rt {
            rt.programs
                .plan_light(settings.ray_tracing.path_reuse, &mut jobs);
        }
        self.spare.first(jobs);
        settings.ray_tracing.path_lighting = false;
        // Même échantillonnage que lui : le décor garde ses pipelines quand il arrive.
        settings.msaa = 1;
    }

    /// `frame` demande l'éclairage ultra, et il n'est pas encore compilé.
    pub(super) fn light_waits(&self, frame: &Frame3d<'_>) -> bool {
        let wanted = &frame.post.ray_tracing;
        !self.patient
            && wanted.wants_path_lighting()
            && self
                .rt
                .as_ref()
                .is_some_and(|rt| !rt.programs.light_ready(wanted.path_reuse))
    }

    /// Pipelines des liquides que montre `frame`.
    fn liquid_slots(&self, frame: &Frame3d<'_>, msaa: u32) -> Vec<&Later<RenderPipeline>> {
        let Some(liquid) = &self.liquid else {
            return Vec::new();
        };
        let order = liquid.order(frame.camera.position, frame.water, frame.tanks);
        order
            .into_iter()
            .flat_map(|item| liquid.slots(msaa, item, frame.water))
            .collect()
    }

    fn liquids_ready(&self, frame: &Frame3d<'_>, msaa: u32) -> bool {
        self.liquid_slots(frame, msaa).iter().all(|s| s.ready())
    }

    /// Ajoute à `jobs` les pipelines des liquides que montre `frame`.
    pub(super) fn liquid_jobs(&self, frame: &Frame3d<'_>, jobs: &mut Vec<Job>) {
        let source = self.source(frame, &frame.post.sanitized());
        for slot in self.liquid_slots(frame, source.msaa) {
            slot.plan(jobs);
        }
    }

    /// Un liquide apparu en jeu avant ses pipelines les fait passer devant ; il se montre quand
    /// ils sont prêts.
    pub(super) fn hurry_liquids(&mut self, frame: &Frame3d<'_>, msaa: u32) {
        if self.patient || self.loading_frame {
            return;
        }
        let mut jobs = Vec::new();
        for slot in self.liquid_slots(frame, msaa) {
            slot.plan(&mut jobs);
        }
        self.spare.first(jobs);
    }

    /// Garde les ombres par rayons et le MSAA de l'image d'avant tant que les pipelines du
    /// nouveau réglage ne savent pas dessiner le décor.
    pub(super) fn keep_ready_source(&mut self, frame: &Frame3d<'_>, settings: &mut PostSettings) {
        self.without_unready_light(frame, settings);
        let wanted = self.source(frame, settings);
        if let Some((before, ray_tracing, msaa)) = self.drawn_source
            && before != wanted
            && !self.loading_frame
            && !self.patient
            && self.ready_kinds(before, (None, false)) & PLAIN != 0
            && (self.ready_kinds(wanted, (None, false)) & PLAIN == 0
                || self.liquids_ready(frame, before.msaa)
                    && !self.liquids_ready(frame, wanted.msaa))
        {
            let mut jobs = Vec::new();
            for slot in self.liquid_slots(frame, wanted.msaa) {
                slot.plan(&mut jobs);
            }
            self.plan_kinds(wanted, (None, false), PLAIN, &mut jobs);
            self.spare.first(jobs);
            settings.ray_tracing = ray_tracing;
            settings.msaa = msaa;
        }
        let drawn = self.source(frame, settings);
        self.drawn_source = Some((drawn, settings.ray_tracing, settings.msaa));
        self.without_unready_traces(settings);
    }

    /// Objets de `all` à dessiner maintenant ; `None` : tous, tels quels. Ce qui manque aux
    /// autres passe devant.
    pub(super) fn shown_now<'a>(
        &mut self,
        frame: &Frame3d<'_>,
        settings: &PostSettings,
        all: &[&'a ModelInstance],
    ) -> Option<Shown<'a>> {
        if self.patient || self.loading_frame || self.spare.is_done() {
            return None;
        }
        let source = self.source(frame, settings);
        let mut ready: HashMap<Family, Kinds> = HashMap::new();
        let plain = self.ready_kinds(source, (None, false));
        // Sans le décor lui-même, cacher ce qui manque viderait l'image : elle attend.
        if plain & PLAIN == 0 {
            return None;
        }
        let mut missing: HashSet<(Family, Kinds)> = HashSet::new();
        let mut shown = Shown {
            instances: Vec::with_capacity(all.len()),
            without_layers: Vec::with_capacity(all.len()),
        };
        for i in all {
            let (family, transparent) = Self::family(i);
            let kinds = self.instance_kinds(i, transparent);
            let mut lacks = |family: Family| {
                kinds
                    & !*ready
                        .entry(family)
                        .or_insert_with(|| self.ready_kinds(source, family))
            };
            let lacking = lacks(family);
            let without_layers = lacking != 0;
            if without_layers {
                missing.insert((family, lacking));
                let bare = (family.0, false);
                if !family.1 || lacks(bare) != 0 {
                    continue;
                }
            }
            shown.instances.push(i);
            shown.without_layers.push(without_layers);
        }
        if missing.is_empty() {
            return None;
        }
        let mut jobs = Vec::new();
        for (family, kinds) in missing {
            self.plan_kinds(source, family, kinds, &mut jobs);
        }
        self.spare.first(jobs);
        Some(shown)
    }
}
