//! Pipelines des matières pas encore compilés : ce que l'image demande passe devant, et ce qui
//! n'est pas prêt attend sans arrêter le jeu.
//!
//! Le shader des matières existe en une cinquantaine de variantes, qui font l'essentiel du temps
//! de compilation, et une scène n'en montre que quelques-unes. L'écran d'attente ne prépare que
//! celles-là ([`Renderer3d::warm_up`]) ; celles que ses modèles demanderont sans doute se créent à
//! côté du jeu, et les autres quand un objet ou un réglage les demande. Un objet qui en
//! demande une avant l'heure la fait passer devant et apparaît quand elle est prête ; s'il lui
//! manque seulement ses couches (neige, boue) ou son style, il se montre d'abord sans eux.

use std::collections::{HashMap, HashSet};

use super::*;
use crate::three::pipelines::Job;

/// Variantes d'un maillage : un bit par combinaison de [`mesh_kind`].
pub(super) type Kinds = u64;

/// Maillage simple et opaque : le sol, les murs. Sans son pipeline, rien ne se dessine.
const PLAIN: Kinds = 1;

/// Maillage simple et transparent : n'importe quel objet peut le devenir en jeu.
const GLASS: Kinds = 1 << 8;

/// Place du relief dans une combinaison : les mêmes, avec cartes, 16 plus loin.
const RELIEF: u32 = 16;
/// Place des matières vivantes : les mêmes, avec cartes, 32 plus loin.
const LIVING: u32 = 32;
/// Nombre de combinaisons.
const KINDS: u32 = 48;

/// Combinaison cartes, squelette, blend shapes, transparent, en numéro de 0 à 15.
fn mesh_kind(detail: bool, skinned: bool, morph: bool, glass: bool) -> u32 {
    u32::from(detail)
        | u32::from(skinned) << 1
        // Le verre ignore les blend shapes.
        | u32::from(morph && !glass) << 2
        | u32::from(glass) << 3
}

/// Pipelines de la variante `kind` dans [`Renderer3d::family_sets`].
fn set_index(kind: u32) -> usize {
    if kind & LIVING != 0 {
        3
    } else if kind & RELIEF != 0 {
        2
    } else {
        (kind & 1) as usize
    }
}

/// Un feuillage de la variante `kind` ne se dessine qu'avec [`PbrSet::laid`] : la mémoire des ombres
/// teste la profondeur avant son shader, qui découpe trop tard.
fn needs_laid(source: Source, kind: u32) -> bool {
    source.rays && source.notes && kind & 15 == 1
}

/// Variantes que demandent `meshes`, pour un objet opaque et pour un objet transparent.
pub(super) fn mesh_kinds<'a>(meshes: impl Iterator<Item = &'a GpuMesh>) -> [Kinds; 2] {
    let mut kinds = [0; 2];
    for mesh in meshes {
        for (kinds, transparent) in kinds.iter_mut().zip([false, true]) {
            *kinds |= 1
                << (mesh_kind(
                    mesh.detail.is_some(),
                    mesh.skin.is_some(),
                    mesh.morph.is_some(),
                    transparent || mesh.see_through,
                ) + if mesh.living && mesh.detail.is_some() {
                    LIVING
                } else if mesh.relief && mesh.detail.is_some() && !transparent {
                    RELIEF
                } else {
                    0
                });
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
    /// Soleil renvoyé par les vitres ; ne compte qu'avec `rays`.
    panes: bool,
    /// Ombres gardées d'une image à l'autre ; ne compte qu'avec `rays`.
    notes: bool,
    /// Relief creusé montré.
    relief: bool,
    msaa: u32,
}

impl Source {
    /// Variantes à dessiner : relief coupé, un relief creusé redevient une matière à cartes.
    fn kinds(self, kinds: Kinds) -> Kinds {
        if self.relief {
            kinds
        } else {
            let hollow = ((1 << RELIEF) - 1) << RELIEF;
            kinds & !hollow | (kinds & hollow) >> RELIEF
        }
    }
}

/// Objets montrés par une image dont tous les pipelines ne sont pas prêts.
pub(super) struct Shown<'a> {
    pub(super) instances: Vec<&'a ModelInstance>,
    /// Pour chacun : dessiné sans ses couches ni son style, en attendant.
    pub(super) without_layers: Vec<bool>,
}

impl Renderer3d {
    /// Pipelines que `settings` demande, avec les ombres de la dernière image.
    fn source(&self, frame: &Frame3d<'_>, settings: &PostSettings) -> Source {
        // L'éclairage par pixel de l'ultra dessine sans MSAA.
        let lit_by_rays = settings.ray_tracing.wants_path_lighting()
            && self.rt.is_some()
            && frame.stereo.is_none()
            && self.split.1 <= 1;
        Source {
            rays: self.rt.is_some()
                && self.drawn_rays
                && (frame.ray_traced_shadows || settings.ray_tracing.wants_shadows()),
            panes: self.drawn_panes,
            notes: self.notes_shadows(settings),
            relief: settings.relief.enabled,
            msaa: if lit_by_rays {
                1
            } else {
                self.post.msaa_for(settings.msaa)
            },
        }
    }

    /// Les pipelines à rayons tiennent la mémoire des ombres. Une découpe doit être faite avant la
    /// scène (`depth_first`), qui la dessine alors sans écrire sa profondeur (`PbrSet::laid`).
    pub(super) fn notes_shadows(&self, settings: &PostSettings) -> bool {
        self.rt.as_ref().is_some_and(|rt| rt.can_note)
            && settings.ray_tracing.shadow_memory
            && settings.culling.depth_first
    }

    /// Choisit les pipelines à rayons, avec ou sans la mémoire des ombres ; rend vrai avec.
    pub(super) fn note_shadows(&mut self, settings: &PostSettings) -> bool {
        let notes = self.notes_shadows(settings);
        if let Some(rt) = self.rt.as_mut() {
            rt.note_shadows(notes);
        }
        notes
    }

    /// Pipelines d'une famille : sans cartes, avec, avec un relief creusé, puis vivants.
    fn family_sets(&self, source: Source, (shader, layers): Family) -> [Option<&PbrSet>; 4] {
        let traced = self
            .rt
            .as_ref()
            .filter(|_| source.rays && shader.is_none())
            .map(|rt| rt.sets(source.panes));
        let custom = shader.and_then(|id| self.custom.get(&id));
        let sets = traced
            .or(custom.map(|c| &c.pipelines))
            .unwrap_or(&self.base);
        let kinds = [
            (false, false, false),
            (true, false, false),
            (true, true, false),
            (true, false, true),
        ];
        kinds.map(|(detail, relief, living)| {
            let variant = PbrVariant {
                samples: source.msaa,
                layers_and_style: layers,
                detail,
                living,
                relief,
            };
            for_variant(sets, variant)
        })
    }

    /// Variantes d'une famille prêtes à dessiner.
    fn ready_kinds(&self, source: Source, family: Family) -> Kinds {
        let sets = self.family_sets(source, family);
        (0..KINDS)
            .filter(|kind| {
                sets[set_index(*kind)].is_some_and(|set| {
                    set.slot(kind & 8 != 0, kind & 2 != 0, kind & 4 != 0)
                        .ready()
                        && (!needs_laid(source, *kind) || set.laid().is_none_or(Later::ready))
                })
            })
            .fold(0, |ready, kind| ready | 1 << kind)
    }

    /// Ajoute à `jobs` les variantes `kinds` d'une famille.
    fn plan_kinds(&self, source: Source, family: Family, kinds: Kinds, jobs: &mut Vec<Job>) {
        let sets = self.family_sets(source, family);
        for kind in (0..KINDS).filter(|kind| kinds >> kind & 1 == 1) {
            if let Some(set) = sets[set_index(kind)] {
                set.slot(kind & 8 != 0, kind & 2 != 0, kind & 4 != 0)
                    .plan(jobs);
                if let Some(laid) = set.laid().filter(|_| needs_laid(source, kind)) {
                    laid.plan(jobs);
                }
            }
        }
    }

    /// Ajoute à `jobs` les pipelines des maillages dont la profondeur est déjà dessinée, pour ceux de
    /// `kinds` : en attendant, leurs pipelines ordinaires donnent la même image.
    fn plan_laid(&self, source: Source, kinds: Kinds, jobs: &mut Vec<Job>) {
        let sets = self.family_sets(source, (None, false));
        // Ni os, ni blend shapes, ni verre.
        for kind in (0..KINDS).filter(|kind| kinds >> kind & 1 == 1 && kind & 14 == 0) {
            if let Some(laid) = sets[set_index(kind)].and_then(PbrSet::laid) {
                laid.plan(jobs);
            }
        }
    }

    fn family(i: &ModelInstance) -> (Family, bool) {
        let (transparent, layers, shader, ..) = draw_key(i);
        ((shader, layers), transparent)
    }

    fn instance_kinds(&self, source: Source, i: &ModelInstance, transparent: bool) -> Kinds {
        let kinds = self
            .models
            .get(i.model.0 as usize)
            .map_or(0, |model| model.kinds[usize::from(transparent)]);
        source.kinds(kinds)
    }

    /// Variantes des matières que montre `frame`, le décor simple toujours compris.
    fn frame_kinds(&self, source: Source, frame: &Frame3d<'_>) -> HashMap<Family, Kinds> {
        let mut wanted: HashMap<Family, Kinds> = HashMap::from([((None, false), PLAIN)]);
        for i in frame.instances {
            let (family, transparent) = Self::family(i);
            *wanted.entry(family).or_default() |= self.instance_kinds(source, i, transparent);
        }
        wanted
    }

    /// Prévoit tous les pipelines des matières pour `source`, sans les compiler.
    fn ensure_source(&mut self, gpu: &GpuContext, source: Source) {
        if let Some(rt) = self.rt.as_mut() {
            rt.note_shadows(source.notes);
        }
        for kind in 0..6 {
            let (layers_and_style, detail, living) = (kind >= 3, kind % 3 > 0, kind % 3 == 2);
            let variant = PbrVariant {
                samples: source.msaa,
                layers_and_style,
                detail,
                living,
                relief: false,
            };
            if (!detail || self.detail_used) && (!living || self.living_used) {
                self.ensure_pbr(&gpu.device, variant);
            }
        }
    }

    /// Travaux de compilation des matières que montre `frame`.
    pub(super) fn material_jobs(&mut self, gpu: &GpuContext, frame: &Frame3d<'_>) -> Vec<Job> {
        let settings = frame.post.sanitized();
        let source = self.source(frame, &settings);
        self.ensure_source(gpu, source);
        let wanted = self.frame_kinds(source, frame);
        let mut jobs = Vec::new();
        for (family, kinds) in wanted {
            self.plan_kinds(source, family, kinds, &mut jobs);
        }
        jobs
    }

    /// Tout ce que montre `frame` peut se dessiner avec `source` ; sinon, ce qui manque passe
    /// devant.
    fn source_ready(&mut self, gpu: &GpuContext, frame: &Frame3d<'_>, source: Source) -> bool {
        self.ensure_source(gpu, source);
        if self.ready_kinds(source, (None, false)) & PLAIN != 0
            && self.all_ready(source, frame.instances)
        {
            return true;
        }
        let wanted = self.frame_kinds(source, frame);
        let mut jobs = Vec::new();
        let mut ready = true;
        for (family, kinds) in wanted {
            let lacking = kinds & !self.ready_kinds(source, family);
            ready &= lacking == 0;
            self.plan_kinds(source, family, lacking, &mut jobs);
        }
        self.spare.first(jobs);
        ready
    }

    /// Tout ce que montrent `items` a ses pipelines. Appelé à chaque image : une lecture par
    /// objet, sans table de hachage.
    fn all_ready<T: Borrow<ModelInstance> + Sync>(&self, source: Source, items: &[T]) -> bool {
        let both = |shader| [false, true].map(|layers| self.ready_kinds(source, (shader, layers)));
        let engine = both(None);
        let custom: Vec<_> = self
            .custom
            .keys()
            .map(|id| (*id, both(Some(*id))))
            .collect();
        par_chunks(items, |part, _| {
            part.iter().all(|i| {
                let ((shader, layers), transparent) = Self::family(i.borrow());
                let ready = shader
                    .and_then(|id| custom.iter().find(|(known, _)| *known == id))
                    .map_or(&engine, |(_, ready)| ready);
                self.instance_kinds(source, i.borrow(), transparent) & !ready[usize::from(layers)]
                    == 0
            })
        })
        .into_iter()
        .all(|ready| ready)
    }

    /// Lance à côté du jeu les variantes que les modèles chargés demanderont sans doute avec
    /// `source`, un verre simple, et tous les liquides si la scène en montre un. Le reste
    /// (couches, style, verre animé, autres réglages) attend d'être demandé : avec les ombres
    /// par rayons, un shader prend 7 s à compiler, et le jeu a un à-coup quand il se termine.
    fn plan_source(&mut self, frame: &Frame3d<'_>, source: Source) {
        if std::mem::take(&mut self.spare_planned) {
            self.spare_sources.clear();
            self.spare_liquids.clear();
        }
        let loaded =
            (self.models.iter()).fold(PLAIN | GLASS, |all, m| all | source.kinds(m.kinds[0]));
        let mut jobs = Vec::new();
        if !self.spare_sources.contains(&(source, loaded)) {
            self.spare_sources.retain(|(known, _)| *known != source);
            self.spare_sources.push((source, loaded));
            self.plan_kinds(source, (None, false), loaded, &mut jobs);
            self.plan_laid(source, loaded, &mut jobs);
            for shader in self.custom.keys() {
                self.plan_kinds(source, (Some(*shader), false), PLAIN, &mut jobs);
            }
        }
        let wet = !frame.water.is_empty() || !frame.tanks.is_empty();
        if wet && !self.spare_liquids.contains(&source.msaa) {
            self.spare_liquids.push(source.msaa);
            if let Some(liquid) = &self.liquid {
                liquid.plan_samples(source.msaa, &mut jobs);
            }
        }
        if !jobs.is_empty() {
            self.spare.run(jobs, false);
        }
    }

    /// Ombres par rayons de cette image, qui voudrait `wanted` : le soleil se couche, une lampe
    /// s'allume. Tant que les pipelines de l'autre sorte ne sont pas prêts, l'image garde ceux
    /// d'avant : sans lampe ni soleil, les rayons ne changent rien ; sans rayons, les cartes
    /// d'ombre les remplacent.
    pub(super) fn ready_rays(
        &mut self,
        gpu: &GpuContext,
        frame: &Frame3d<'_>,
        settings: &PostSettings,
        wanted: bool,
    ) -> bool {
        let before = self.source(frame, settings);
        if self.patient || self.loading_frame || self.rt.is_none() || before.rays == wanted {
            return wanted;
        }
        let source = Source {
            rays: wanted,
            ..before
        };
        if self.source_ready(gpu, frame, source) {
            wanted
        } else {
            before.rays
        }
    }

    /// Des vitres plates de `frame` renvoient-elles le soleil ? Pour préparer les bons pipelines
    /// avant la première image, qui décide ensuite elle-même.
    pub(super) fn wants_panes(&self, frame: &Frame3d<'_>) -> bool {
        let rays = frame.post.sanitized().ray_tracing;
        self.rt.is_some()
            && rays.enabled
            && rays.caustics
            && !rays.wants_path_lighting()
            && !self
                .sun_panes(frame.camera.position, frame.instances)
                .is_empty()
    }

    /// Soleil renvoyé par les vitres dans cette image, dont les ombres sont par rayons et qui
    /// voudrait `wanted`. Tant que les pipelines de l'autre sorte ne sont pas prêts, ceux d'avant
    /// servent : une vitre apparue renvoie le soleil un peu plus tard.
    pub(super) fn ready_panes(
        &mut self,
        gpu: &GpuContext,
        frame: &Frame3d<'_>,
        settings: &PostSettings,
        wanted: bool,
    ) -> bool {
        if self.patient || self.loading_frame || self.drawn_panes == wanted {
            return wanted;
        }
        let source = Source {
            rays: true,
            panes: wanted,
            ..self.source(frame, settings)
        };
        self.source_ready(gpu, frame, source) == wanted
    }

    /// L'éclairage ultra peut se passer des ombres par rayons de l'image ordinaire : les
    /// pipelines sans elles sont prêts.
    pub(super) fn ready_without_rays(&mut self, gpu: &GpuContext, frame: &Frame3d<'_>) -> bool {
        if self.patient || self.loading_frame {
            return true;
        }
        let source = Source {
            rays: false,
            panes: self.drawn_panes,
            notes: self.notes_shadows(&frame.post),
            relief: frame.post.relief.enabled,
            msaa: 1,
        };
        self.source_ready(gpu, frame, source)
    }

    /// Compile d'avance les matières les plus courantes, avant de savoir ce que montre la scène.
    pub(super) fn common_material_jobs(&self, settings: &PostSettings) -> Vec<Job> {
        let source = Source {
            rays: self.rt.is_some() && settings.ray_tracing.wants_shadows(),
            panes: self.drawn_panes,
            notes: self.notes_shadows(settings),
            relief: settings.relief.enabled,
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
    /// nouveau réglage ne savent pas dessiner tout ce que montre la scène.
    pub(super) fn keep_ready_source(
        &mut self,
        gpu: &GpuContext,
        frame: &Frame3d<'_>,
        settings: &mut PostSettings,
    ) {
        self.without_unready_light(frame, settings);
        let wanted = self.source(frame, settings);
        if let Some((before, ray_tracing, relief, msaa)) = self.drawn_source
            && before != wanted
            && !self.loading_frame
            && !self.patient
            && self.ready_kinds(before, (None, false)) & PLAIN != 0
            && (!self.source_ready(gpu, frame, wanted)
                || self.liquids_ready(frame, before.msaa)
                    && !self.liquids_ready(frame, wanted.msaa))
        {
            let mut jobs = Vec::new();
            for slot in self.liquid_slots(frame, wanted.msaa) {
                slot.plan(&mut jobs);
            }
            self.spare.first(jobs);
            settings.ray_tracing = ray_tracing;
            settings.relief = relief;
            settings.msaa = msaa;
        }
        let drawn = self.source(frame, settings);
        self.drawn_source = Some((drawn, settings.ray_tracing, settings.relief, settings.msaa));
        self.without_unready_traces(settings);
    }

    /// Objets de `all` à dessiner maintenant ; `None` : tous, tels quels. Ce qui manque aux
    /// autres passe devant.
    pub(super) fn shown_now<'a>(
        &mut self,
        gpu: &GpuContext,
        frame: &Frame3d<'_>,
        settings: &PostSettings,
        // Un objet par clé de tri suffit à savoir si tout est prêt.
        heads: &[&ModelInstance],
        all: impl FnOnce() -> Vec<&'a ModelInstance>,
    ) -> Option<Shown<'a>> {
        self.objects_wait = false;
        if self.patient || self.loading_frame && !self.show_when_ready {
            return None;
        }
        let source = self.source(frame, settings);
        self.ensure_source(gpu, source);
        self.plan_source(frame, source);
        if self.all_ready(source, heads) {
            return None;
        }
        let mut ready: HashMap<Family, Kinds> = HashMap::new();
        let plain = self.ready_kinds(source, (None, false));
        // Sans le décor lui-même, cacher ce qui manque viderait l'image : elle attend.
        if plain & PLAIN == 0 && !self.show_when_ready {
            return None;
        }
        let mut missing: HashSet<(Family, Kinds)> = HashSet::new();
        let all = all();
        let mut shown = Shown {
            instances: Vec::with_capacity(all.len()),
            without_layers: Vec::with_capacity(all.len()),
        };
        for i in all {
            let (family, transparent) = Self::family(i);
            let kinds = self.instance_kinds(source, i, transparent);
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
        if self.show_when_ready && plain & PLAIN == 0 {
            // Rien à l'écran ne se dispute encore les cœurs.
            self.spare.run(Vec::new(), true);
        }
        self.objects_wait = true;
        Some(shown)
    }

    /// Des objets de la dernière image ne sont pas montrés ou le sont sans leurs couches, en
    /// attendant leurs pipelines.
    #[must_use]
    pub fn waits_shaders(&self) -> bool {
        self.objects_wait
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::{Camera3d, MaterialOverride, ModelData, OffscreenRenderer, Quality};
    use glam::{Mat4, Vec3};

    /// Un jeu à l'écran ne compile à côté que ce que ses réglages utilisent. Quand le joueur en
    /// change, l'ancien reste jusqu'à ce que le nouveau sache tout dessiner : l'objet à style
    /// garde son style, et aucune image n'attend.
    #[test]
    fn a_game_only_prepares_what_its_settings_use() {
        let r = match OffscreenRenderer::new(160, 90) {
            Ok(r) => r,
            Err(e) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
                eprintln!("test GPU ignoré : {e}");
                return;
            }
            Err(e) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {e}"),
        };
        let gpu = r.gpu().clone();
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let mut three = Renderer3d::new(&gpu, format).unwrap();
        let cube = three
            .load_model(&gpu, &ModelData::cube(1.0, [0.8, 0.7, 0.6, 1.0]))
            .unwrap();
        let plain = ModelInstance::new(cube, Mat4::IDENTITY);
        let styled = ModelInstance {
            material: Some(MaterialOverride {
                npr: crate::three::material::NprStyle::Ink,
                ..MaterialOverride::default()
            }),
            ..ModelInstance::new(cube, Mat4::from_translation(Vec3::X * 2.0))
        };
        let instances = [plain, styled];
        let camera = Camera3d::look_at(Vec3::new(0.0, 2.0, 8.0), Vec3::ZERO);
        let mut start = Frame3d {
            continuous: true,
            post: PostSettings::preset(Quality::Medium),
            ..Frame3d::new(camera, &instances)
        };
        start.post.ray_tracing.enabled = false;
        start.post.msaa = 4;
        three.warm_up(&gpu, (160, 90), &start).unwrap();
        let view = gpu
            .device
            .create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d {
                    width: 160,
                    height: 90,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
            .create_view(&wgpu::TextureViewDescriptor::default());
        let draw = |three: &mut Renderer3d, frame: &Frame3d<'_>| {
            let mut encoder = gpu
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            three
                .draw(&gpu, &mut encoder, &view, (160, 90), frame)
                .unwrap();
            three.submit(&gpu, encoder);
            gpu.wait_idle().unwrap();
            let p = three.profile();
            assert_eq!(p.pipelines_created, 0, "{}", p.summary());
            assert_eq!(p.instances, 2, "un objet a disparu");
            three.drawn_source.unwrap().0
        };
        let used = draw(&mut three, &start);
        three.finish_pipelines();
        let family = (None, false);
        let ready = three.ready_kinds(used, family);
        assert_ne!(ready & GLASS, 0);
        let animated = 1 << mesh_kind(false, true, false, false);
        assert_eq!(ready & animated, 0, "aucun modèle animé");
        let other = Source { msaa: 1, ..used };
        // Le verre sert à tous les MSAA.
        let opaque = 0xff;
        let ready = three.ready_kinds(other, family) & opaque;
        assert_eq!(ready, 0, "MSAA pas demandé");
        if let Some(rt) = &three.rt {
            assert!(!rt.hybrid.ready(), "reflets tracés pas demandés");
        }
        let liquid = three.liquid.as_ref().unwrap();
        let mut left = Vec::new();
        liquid.plan(&mut left);
        // Quatre liquides par MSAA. La mer, longue à compiler, n'est jamais prévue d'avance.
        assert_eq!(left.len(), 8, "aucun liquide dans la scène");
        let sea = LiquidKinds {
            seas: true,
            ..LiquidKinds::default()
        };
        left.clear();
        liquid.plan_kinds(1, sea, &mut left);
        assert_eq!(left.len(), 4, "une scène de mer demande la sienne");

        let mut cheap = start.clone();
        cheap.post.msaa = 1;
        let started = std::time::Instant::now();
        while draw(&mut three, &cheap) != other {
            assert!(started.elapsed().as_secs() < 120, "le réglage n'arrive pas");
        }
        assert_ne!(three.ready_kinds(other, (None, true)) & PLAIN, 0);
    }

    /// La nuit tombe en « haut », puis un verre apparaît : sans ombre du soleil, les matières
    /// changent de pipelines, et l'image d'avant sert jusqu'à ce qu'ils soient prêts. Au jour, une
    /// vitre plate en change encore, puis s'en va.
    #[test]
    fn nightfall_and_dawn_never_stop_the_game() {
        let Ok(r) = OffscreenRenderer::new(160, 90) else {
            assert_ne!(std::env::var("SE_REQUIRE_GPU").as_deref(), Ok("1"));
            return;
        };
        let gpu = r.gpu().clone();
        if !gpu.ray_tracing().ray_query {
            return;
        }
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let mut three = Renderer3d::new(&gpu, format).unwrap();
        let cube = three
            .load_model(&gpu, &ModelData::cube(1.0, [0.8, 0.7, 0.6, 1.0]))
            .unwrap();
        let plain = ModelInstance::new(cube, Mat4::IDENTITY);
        let glass = ModelInstance {
            material: Some(MaterialOverride {
                base_color: [0.6, 0.8, 1.0, 0.3],
                ..MaterialOverride::default()
            }),
            ..ModelInstance::new(cube, Mat4::from_translation(Vec3::X * 2.0))
        };
        let pane = ModelInstance {
            material: Some(MaterialOverride {
                shading: ShadingModel::Glass,
                base_color: [0.9, 0.95, 1.0, 0.1],
                opacity: 0.1,
                roughness: 0.0,
                ..MaterialOverride::default()
            }),
            ..ModelInstance::new(
                cube,
                Mat4::from_translation(Vec3::X * -2.0)
                    * Mat4::from_scale(Vec3::new(1.0, 1.0, 0.005)),
            )
        };
        let (one, two, three_kinds) = ([plain], [plain, glass], [plain, glass, pane]);
        let camera = Camera3d::look_at(Vec3::new(0.0, 2.0, 8.0), Vec3::ZERO);
        let mut day = Frame3d {
            continuous: true,
            ..Frame3d::new(camera, &one)
        };
        day.post.ray_tracing.enabled = true;
        day.post.ray_tracing.shadows = true;
        day.post.ray_tracing.reflections = false;
        day.post.ray_tracing.ao = false;
        day.post.ray_tracing.bounce_light = false;
        day.light.shadows = true;
        let mut night = day.clone();
        night.light.intensity = 0.0;
        night.light.shadows = false;
        three.warm_up(&gpu, (160, 90), &day).unwrap();
        let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 160,
                height: 90,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = target.create_view(&wgpu::TextureViewDescriptor::default());
        // Dessine jusqu'à ce que tout se montre avec la sorte d'ombres voulue.
        let mut until = |frame: &Frame3d<'_>, rays: bool, panes: bool| {
            let started = std::time::Instant::now();
            loop {
                let mut encoder = gpu
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
                three
                    .draw(&gpu, &mut encoder, &view, (160, 90), frame)
                    .unwrap();
                three.submit(&gpu, encoder);
                gpu.wait_idle().unwrap();
                let p = three.profile();
                assert_eq!(p.pipelines_created, 0, "{}", p.summary());
                let all = p.instances as usize == frame.instances.len();
                if all && three.drawn_rays == rays && (!rays || three.drawn_panes == panes) {
                    break;
                }
                assert!(started.elapsed().as_secs() < 120, "rien ne change");
            }
        };
        until(&day, true, false);
        until(&night, false, false);
        until(
            &Frame3d {
                instances: &two,
                ..night.clone()
            },
            false,
            false,
        );
        for (instances, panes) in [(&two[..], false), (&three_kinds, true), (&two, false)] {
            let frame = Frame3d {
                instances,
                ..day.clone()
            };
            until(&frame, true, panes);
        }
    }
}
