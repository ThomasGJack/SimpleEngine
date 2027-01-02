//! Phase 91 — Tamis : profil d'une image (temps GPU par passe, temps CPU, objets
//! dessinés ou écartés).
//!
//! Les temps GPU viennent de requêtes d'horodatage écrites entre les passes, quand
//! l'adaptateur les accepte (`TIMESTAMP_QUERY` + `TIMESTAMP_QUERY_INSIDE_ENCODERS`).
//! Ils arrivent avec deux images de retard (lecture sans attente) ; un banc d'essai
//! peut attendre avec [`super::Renderer3d::collect_profile`].

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use serde::Serialize;

use super::budget::BudgetStats;
use super::residency::StreamingStats;

/// Marques par image au plus.
const MAX_MARKS: u32 = 64;

/// Temps d'une passe.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PassTime {
    /// Nom de la passe.
    pub name: String,
    /// Durée GPU, en millisecondes.
    pub ms: f32,
}

/// Profil de la dernière image mesurée.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct RenderProfile {
    /// Le GPU fournit des horodatages (sinon seuls les compteurs et le temps CPU).
    pub gpu_timing: bool,
    /// Temps GPU total entre la première et la dernière marque, en millisecondes.
    pub gpu_ms: f32,
    /// Temps GPU par passe, dans l'ordre de l'image.
    pub passes: Vec<PassTime>,
    /// Temps CPU de l'image dans le moteur de rendu (tri, poses, tri des vues, envois,
    /// enregistrement des passes, remise des commandes au GPU), en ms.
    pub cpu_ms: f32,
    /// Phase 105 : part de `cpu_ms` passée à finir les commandes et à les remettre au GPU
    /// (`queue.submit`, soumission anticipée comprise). Elle grandit avec les ressources
    /// liées : une TLAS de 200 000 instances y est revérifiée en entier.
    pub submit_ms: f32,
    /// Phase 120 : pipelines créés pendant l'image (shaders compilés). Zéro en jeu : un
    /// pipeline créé en route fige l'image.
    pub pipelines_created: u32,
    /// Phase 120 : temps passé à les créer (ms).
    pub pipelines_ms: f32,
    /// Phase 120 : images continues qui ont créé au moins un pipeline après la première.
    pub pipeline_stutters: u32,
    /// Temps CPU par étape, dans l'ordre de l'image.
    pub cpu_stages: Vec<PassTime>,
    /// Instances reçues.
    pub instances: u32,
    /// Instances gardées par le tri CPU de la caméra (avant l'occlusion de la phase 93).
    pub main_drawn: u32,
    /// Écartées par la caméra : hors champ.
    pub main_outside: u32,
    /// Écartées par la caméra : trop petites (moins de `culling.min_screen_px`).
    pub main_small: u32,
    /// Instances dessinées par la caméra avec un niveau de détail simplifié (phase 92).
    pub main_lod: u32,
    /// Carrés lointains fusionnés (HLOD) dessinés (phase 92).
    pub hlod_cells: u32,
    /// Objets remplacés par ces carrés fusionnés (non comptés dans `instances`).
    pub hlod_merged: u32,
    /// Phase 93 : occlusion Hi-Z active sur la dernière image.
    pub occlusion: bool,
    /// Phase 93 : occulteurs dessinés dans la pré-passe de profondeur.
    pub occluders: u32,
    /// Phase 93 : instances opaques testées sur le GPU (deux images de retard).
    pub main_tested: u32,
    /// Phase 93 : parmi elles, cachées par la pré-passe et non dessinées (deux images de
    /// retard). Instances réellement dessinées : `main_drawn - main_occluded`.
    pub main_occluded: u32,
    /// Phase 93 : triangles non dessinés grâce à l'occlusion (deux images de retard).
    pub triangles_occluded: u64,
    /// Phase 93 : occlusion en pause (elle cachait moins d'un objet testé sur dix) ;
    /// elle réessaie après quelques secondes.
    pub occlusion_paused: bool,
    /// Instances dessinées dans toutes les cartes d'ombre.
    pub shadow_drawn: u32,
    /// Triangles dessinés dans toutes les cartes d'ombre (foules et Maille à part).
    pub shadow_triangles: u64,
    /// Part des cascades du soleil redessinée, en nombre de cartes entières : une voiture qui
    /// passe ne fait refaire que les carrés sous elle.
    pub shadow_sun_drawn: f32,
    /// Instances écartées des cartes d'ombre.
    pub shadow_culled: u32,
    /// Instances dessinées dans les captures de sondes (GI, reflets).
    pub capture_drawn: u32,
    /// Instances écartées des captures de sondes.
    pub capture_culled: u32,
    /// Vues dessinées (caméra, cascades, faces de lumières et de sondes).
    pub views: u32,
    /// Phase 95 : cartes d'ombre redessinées cette image.
    pub shadow_maps_rendered: u32,
    /// Phase 95 : cartes d'ombre gardées de l'image précédente (rien n'a changé).
    pub shadow_maps_reused: u32,
    /// Phase 95 : cartes d'ombre qui ont changé mais attendent une image suivante
    /// (cascade lointaine, budget des lumières ponctuelles).
    pub shadow_maps_deferred: u32,
    /// Appels de dessin de la passe principale (objets classiques).
    pub draw_calls: u32,
    /// Triangles de la passe principale (objets classiques), avant l'occlusion de la
    /// phase 93 (triangles dessinés : `triangles - triangles_occluded`).
    pub triangles: u64,
    /// Phase 94 : modèles en mémoire vidéo (budget, occupation, envois, déchargements).
    pub streaming: StreamingStats,
    /// Phase 94 : budget de temps par image (palier de qualité automatique).
    pub budget: BudgetStats,
    /// Phase 94 : instances lointaines qui ont partagé une pose déjà calculée.
    pub far_poses_shared: u32,
    /// Phase 124 : objets en mouvement redessinés pour leur vitesse (TAA, flou de mouvement).
    pub movers: u32,
    /// Phase 94 : simulations de particules lointaines sautées.
    pub far_particles_skipped: u32,
    /// Phase 97 : Lueur (et la TLAS) sont partis au GPU dans un lot à part, avant le tri
    /// des vues (soumission anticipée).
    pub early_submit: bool,
    /// Phase 97 : cascades de Lueur mises à jour dans cette image (0 si Lueur est coupé).
    pub lueur_cascades_updated: u32,
}

impl RenderProfile {
    /// Profil en JSON (outils MCP, journaux).
    #[must_use]
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or(serde_json::Value::Null)
    }

    /// Résumé d'une ligne par passe, pour la console.
    #[must_use]
    pub fn summary(&self) -> String {
        let mut s = format!(
            "CPU {:.2} ms (dont envoi au GPU {:.2}) | GPU {} | objets {} : caméra {} (hors champ {}, petits {}, simplifiés {}, cachés {} sur {} testés, {} occulteurs), ombres {} (écartés {}, {} triangles), cartes d'ombre {} redessinées (soleil : {:.2} carte) / {} en cache / {} différées, sondes {} (écartés {}), {} vues, {} appels, {} triangles ({} cachés), HLOD {} carrés pour {} objets{}",
            self.cpu_ms,
            self.submit_ms,
            if self.gpu_timing {
                format!("{:.2} ms", self.gpu_ms)
            } else {
                "non mesuré (pas d'horodatage sur ce GPU)".to_owned()
            },
            self.instances,
            self.main_drawn,
            self.main_outside,
            self.main_small,
            self.main_lod,
            self.main_occluded,
            self.main_tested,
            self.occluders,
            self.shadow_drawn,
            self.shadow_culled,
            self.shadow_triangles,
            self.shadow_maps_rendered,
            self.shadow_sun_drawn,
            self.shadow_maps_reused,
            self.shadow_maps_deferred,
            self.capture_drawn,
            self.capture_culled,
            self.views,
            self.draw_calls,
            self.triangles,
            self.triangles_occluded,
            self.hlod_cells,
            self.hlod_merged,
            if self.occlusion_paused {
                ", occlusion en pause"
            } else {
                ""
            },
        );
        if self.streaming.enabled {
            let st = &self.streaming;
            s.push_str(&format!(
                "\n Mémoire vidéo des modèles : {:.0} / {:.0} Mo (pic {:.0}, tout chargé {:.0}), {} résidents, {} déchargés, {} en attente, {} textures réduites, envoyé {:.1} Mo{}",
                st.resident_mb,
                st.budget_mb,
                st.peak_mb,
                st.full_mb,
                st.resident_models,
                st.evicted_models,
                st.pending_models,
                st.degraded_models,
                st.uploaded_mb,
                if st.over_budget { " — BUDGET INSUFFISANT" } else { "" }
            ));
        }
        if self.budget.enabled {
            s.push_str(&format!(
                "\n Budget de temps : {:.2} / {:.2} ms, palier {}",
                self.budget.measured_ms, self.budget.target_ms, self.budget.level
            ));
        }
        if self.pipelines_created > 0 || self.pipeline_stutters > 0 {
            s.push_str(&format!(
                "\n Pipelines : {} créés dans l'image ({:.1} ms), {} images figées par une compilation",
                self.pipelines_created, self.pipelines_ms, self.pipeline_stutters
            ));
        }
        if !self.cpu_stages.is_empty() {
            s.push_str("\n CPU :");
        }
        for p in &self.cpu_stages {
            s.push_str(&format!("\n  {:<36} {:>8.3} ms", p.name, p.ms));
        }
        if !self.passes.is_empty() {
            s.push_str("\n GPU :");
        }
        for p in &self.passes {
            s.push_str(&format!("\n  {:<36} {:>8.3} ms", p.name, p.ms));
        }
        s
    }
}

/// Étape CPU : fin et envoi des commandes de l'image.
pub(crate) const SUBMIT_STAGE: &str = "envoi au GPU (submit)";
/// Étape CPU : envoi anticipé de Lueur et de la TLAS (phase 97).
pub(crate) const EARLY_SUBMIT_STAGE: &str = "envoi anticipé au GPU (submit)";

/// Temps CPU par étape d'une image.
pub(crate) struct CpuTimer {
    last: crate::clock::Instant,
    pub stages: Vec<PassTime>,
}

impl CpuTimer {
    pub fn start() -> Self {
        Self {
            last: crate::clock::Instant::now(),
            stages: Vec::new(),
        }
    }

    /// Fin de l'étape `label` (temps depuis la marque précédente) ; renvoie sa durée (ms).
    pub fn mark(&mut self, label: &str) -> f32 {
        let now = crate::clock::Instant::now();
        let ms = (now - self.last).as_secs_f32() * 1000.0;
        self.stages.push(PassTime {
            name: label.to_owned(),
            ms,
        });
        self.last = now;
        ms
    }
}

/// Temps entre les deux moitiés d'une image coupée pour montrer la précédente.
pub(crate) const HALF_WAIT_PASS: &str = "attente entre les deux moitiés";

/// Passe dont la fin coupe l'image au plus près de la moitié, parmi `cuts`, celles où l'image peut
/// être coupée. Rend sa place dans `passes`.
fn half_pass(passes: &[PassTime], cuts: &[&str]) -> Option<usize> {
    let work = |p: &PassTime| {
        if p.name.starts_with("attente") {
            0.0
        } else {
            p.ms
        }
    };
    let half = passes.iter().map(work).sum::<f32>() / 2.0;
    let mut done = 0.0;
    (passes.iter().enumerate())
        .map(|(i, p)| {
            done += work(p);
            (i, (done - half).abs())
        })
        .filter(|(i, _)| cuts.contains(&passes[*i].name.as_str()))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// `label` est la passe de la moitié, ou une suivante si celle-ci manque à cette image : sans
/// coupure, la carte resterait sans travail jusqu'à la présentation de l'image d'avant.
fn cuts_at(passes: &[PassTime], cuts: &[&str], label: &str) -> bool {
    let at = passes.iter().position(|p| p.name == label);
    match (at, half_pass(passes, cuts)) {
        (Some(at), Some(half)) => at >= half,
        _ => label.starts_with("scène"),
    }
}

/// État du tampon de relecture.
const FREE: u8 = 0;
const COPIED: u8 = 1;
const MAPPING: u8 = 2;
const MAPPED: u8 = 3;

/// Images mesurées à la fois quand on les suit toutes ([`GpuTimer::follow`]).
const FOLLOWED: usize = 4;
/// Images gardées en attendant qu'on les prenne : au-delà, les plus vieilles partent.
const KEPT: usize = 256;

/// Passage d'une image sur la carte (phase 184). Les instants partagent la même origine : l'écart
/// entre la fin d'une image et le début de la suivante est du temps où la carte n'en dessinait
/// aucune.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GpuImage {
    /// Numéro de l'image, celui de [`crate::Renderer3d::gpu_image`].
    pub image: u64,
    /// Début de son travail sur la carte (ms).
    pub start_ms: f64,
    /// Fin de son travail sur la carte (ms).
    pub end_ms: f64,
}

/// Requêtes et relecture d'une image mesurée.
struct Slot {
    query: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    readback: wgpu::Buffer,
    /// Marques de l'image copiée dans `readback`.
    copied: Vec<&'static str>,
    /// Son numéro.
    image: u64,
    state: Arc<AtomicU8>,
}

impl Slot {
    fn new(device: &wgpu::Device) -> Self {
        let size = u64::from(MAX_MARKS) * 8;
        Self {
            query: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("se_render.profile_queries"),
                ty: wgpu::QueryType::Timestamp,
                count: MAX_MARKS,
            }),
            resolve: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("se_render.profile_resolve"),
                size,
                usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }),
            readback: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("se_render.profile_readback"),
                size,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            copied: Vec::new(),
            image: 0,
            state: Arc::new(AtomicU8::new(FREE)),
        }
    }

    fn state(&self) -> u8 {
        self.state.load(Ordering::Acquire)
    }

    fn start_map(&self) {
        self.state.store(MAPPING, Ordering::Release);
        let state = Arc::clone(&self.state);
        self.readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |r| {
                state.store(if r.is_ok() { MAPPED } else { FREE }, Ordering::Release);
            });
    }
}

/// Horodatages GPU entre les passes d'une image.
pub(crate) struct GpuTimer {
    /// Vide si la carte n'horodate pas ; une image à la fois, sauf si on les suit toutes.
    slots: Vec<Slot>,
    /// Celui de l'image en cours d'enregistrement.
    current: usize,
    period_ns: f32,
    /// Marques écrites dans l'image en cours d'enregistrement.
    marks: Vec<&'static str>,
    /// Passes à la fin desquelles l'image peut être coupée en deux.
    cuts: Vec<&'static str>,
    /// Dernier résultat lu.
    pub last: Vec<PassTime>,
    pub last_total: f32,
    /// Numéro de l'image en cours.
    pub image: u64,
    /// Images suivies, déjà relues ([`Self::follow`]).
    pub images: VecDeque<GpuImage>,
    recording: bool,
    /// Image déjà commencée par le calcul des feux et des fumées.
    opened: bool,
}

impl GpuTimer {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let wanted =
            wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
        let enabled = device.features().contains(wanted);
        Self {
            slots: enabled.then(|| Slot::new(device)).into_iter().collect(),
            current: 0,
            period_ns: queue.get_timestamp_period(),
            marks: Vec::new(),
            cuts: Vec::new(),
            last: Vec::new(),
            last_total: 0.0,
            image: 0,
            images: VecDeque::new(),
            recording: false,
            opened: false,
        }
    }

    pub fn available(&self) -> bool {
        !self.slots.is_empty()
    }

    /// Mesure toutes les images, et plus une sur deux ou trois (bancs).
    pub fn follow(&mut self, device: &wgpu::Device) {
        if self.available() {
            self.slots.resize_with(FOLLOWED, || Slot::new(device));
        }
    }

    /// Début d'une image : lit les résultats prêts, lance la lecture des images copiées
    /// (soumises depuis), et décide si cette image peut être mesurée.
    pub fn begin_frame(&mut self, device: &wgpu::Device) {
        if std::mem::take(&mut self.opened) {
            return;
        }
        self.image += 1;
        self.marks.clear();
        self.recording = false;
        if !self.available() {
            return;
        }
        let _ = device.poll(wgpu::PollType::Poll);
        self.read_mapped();
        for slot in self.slots.iter().filter(|s| s.state() == COPIED) {
            slot.start_map();
        }
        if let Some(free) = self.slots.iter().position(|s| s.state() == FREE) {
            self.current = free;
            self.recording = true;
        }
    }

    /// Commence l'image avant [`Self::begin_frame`], pour un travail soumis à part.
    pub fn open_frame(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        self.opened = false;
        self.begin_frame(device);
        if self.recording {
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("se_render.profile_open"),
            });
            self.mark(&mut encoder, "début");
            queue.submit(std::iter::once(encoder.finish()));
        }
        // Mesurée ou non, l'image est ouverte : la mesurer sans ce travail la ferait croire légère.
        self.opened = true;
    }

    /// Lit les images prêtes, de la plus ancienne à la plus récente.
    fn read_mapped(&mut self) {
        let mut ready: Vec<usize> = (0..self.slots.len())
            .filter(|i| self.slots[*i].state() == MAPPED)
            .collect();
        ready.sort_by_key(|i| self.slots[*i].image);
        for i in ready {
            self.read(i);
        }
    }

    fn read(&mut self, slot: usize) {
        let slot = &self.slots[slot];
        if let Ok(data) = slot.readback.slice(..).get_mapped_range() {
            let stamps: &[u64] = bytemuck::cast_slice(&data);
            let n = slot.copied.len().min(stamps.len());
            let to_ms = |a: u64, b: u64| b.saturating_sub(a) as f32 * self.period_ns / 1.0e6;
            self.last = (1..n)
                .map(|i| PassTime {
                    name: slot.copied[i].to_owned(),
                    ms: to_ms(stamps[i - 1], stamps[i]),
                })
                .collect();
            self.last_total = if n > 1 {
                to_ms(stamps[0], stamps[n - 1])
            } else {
                0.0
            };
            if n > 1 && self.slots.len() > 1 {
                let at = |stamp: u64| stamp as f64 * f64::from(self.period_ns) / 1.0e6;
                self.images.push_back(GpuImage {
                    image: slot.image,
                    start_ms: at(stamps[0]),
                    end_ms: at(stamps[n - 1]),
                });
                if self.images.len() > KEPT {
                    self.images.pop_front();
                }
            }
        }
        slot.readback.unmap();
        slot.state.store(FREE, Ordering::Release);
    }

    /// Horodatage après le travail déjà enregistré ; `label` nomme ce travail.
    pub fn mark(&mut self, encoder: &mut wgpu::CommandEncoder, label: &'static str) {
        if !self.recording || self.marks.len() as u32 >= MAX_MARKS {
            return;
        }
        let query = &self.slots[self.current].query;
        encoder.write_timestamp(query, self.marks.len() as u32);
        self.marks.push(label);
    }

    /// L'image peut être coupée en deux à la fin de la passe `label`. `true` si c'est le moment, au
    /// plus près de la moitié du travail d'après la dernière image mesurée. Sans horodatage : la
    /// scène, presque toujours au milieu.
    pub fn is_half(&mut self, label: &'static str) -> bool {
        if !self.cuts.contains(&label) {
            self.cuts.push(label);
        }
        cuts_at(&self.last, &self.cuts, label)
    }

    /// Travail jusqu'à la fin de la passe `label`, à la dernière image mesurée (ms).
    pub fn until(&self, label: &str) -> f32 {
        let end = self.last.iter().position(|p| p.name == label);
        let passes = &self.last[..end.map_or(0, |i| i + 1)];
        let work = passes.iter().filter(|p| !p.name.starts_with("attente"));
        work.map(|p| p.ms).sum()
    }

    /// Fin d'une image : copie les horodatages vers le tampon de relecture.
    pub fn end_frame(&mut self, encoder: &mut wgpu::CommandEncoder) {
        if !self.recording || self.marks.len() < 2 {
            return;
        }
        let n = self.marks.len() as u32;
        let slot = &mut self.slots[self.current];
        encoder.resolve_query_set(&slot.query, 0..n, &slot.resolve, 0);
        encoder.copy_buffer_to_buffer(&slot.resolve, 0, &slot.readback, 0, u64::from(n) * 8);
        slot.copied = std::mem::take(&mut self.marks);
        slot.image = self.image;
        slot.state.store(COPIED, Ordering::Release);
        self.recording = false;
    }

    /// Attend le résultat de la dernière image copiée (à appeler après sa soumission).
    pub fn collect_blocking(&mut self, device: &wgpu::Device) {
        for slot in self.slots.iter().filter(|s| s.state() == COPIED) {
            slot.start_map();
        }
        if self.slots.iter().any(|s| s.state() == MAPPING) {
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
        }
        self.read_mapped();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cut_is_near_half_and_never_missed() {
        let passes = |list: &[(&str, f32)]| -> Vec<PassTime> {
            let pass = |&(name, ms): &(&str, f32)| PassTime {
                name: name.to_owned(),
                ms,
            };
            list.iter().map(pass).collect()
        };
        let cuts = ["ciel", "scène", "post"];
        let heavy_water = passes(&[
            ("ciel", 4.0),
            ("scène", 5.0),
            (HALF_WAIT_PASS, 30.0),
            ("eau", 4.0),
            ("rayons", 9.0),
            ("post", 1.0),
        ]);
        // La moitié (11,5 ms) tombe après l'eau, où l'image ne peut pas être coupée.
        assert!(!cuts_at(&heavy_water, &cuts, "ciel"));
        assert!(cuts_at(&heavy_water, &cuts, "scène"));
        // La scène manque à cette image : la coupure se fait à la passe suivante.
        assert!(cuts_at(&heavy_water, &cuts, "post"));
        // Rien de mesuré, ou passe inconnue : la scène.
        assert!(cuts_at(&[], &cuts, "scène (opaques)"));
        assert!(!cuts_at(&heavy_water, &cuts, "ombres"));
    }
}
