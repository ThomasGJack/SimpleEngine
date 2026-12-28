//! Phase 91 — Tamis : profil d'une image (temps GPU par passe, temps CPU, objets
//! dessinés ou écartés).
//!
//! Les temps GPU viennent de requêtes d'horodatage écrites entre les passes, quand
//! l'adaptateur les accepte (`TIMESTAMP_QUERY` + `TIMESTAMP_QUERY_INSIDE_ENCODERS`).
//! Ils arrivent avec deux images de retard (lecture sans attente) ; un banc d'essai
//! peut attendre avec [`super::Renderer3d::collect_profile`].

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use serde::Serialize;

use super::budget::BudgetStats;
use super::residency::StreamingStats;

/// Marques par image au plus.
const MAX_MARKS: u32 = 48;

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
            "CPU {:.2} ms (dont envoi au GPU {:.2}) | GPU {} | objets {} : caméra {} (hors champ {}, petits {}, simplifiés {}, cachés {} sur {} testés, {} occulteurs), ombres {} (écartés {}), cartes d'ombre {} redessinées / {} en cache / {} différées, sondes {} (écartés {}), {} vues, {} appels, {} triangles ({} cachés), HLOD {} carrés pour {} objets{}",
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
            self.shadow_maps_rendered,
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

/// État du tampon de relecture.
const FREE: u8 = 0;
const COPIED: u8 = 1;
const MAPPING: u8 = 2;
const MAPPED: u8 = 3;

/// Horodatages GPU entre les passes d'une image.
pub(crate) struct GpuTimer {
    query: Option<wgpu::QuerySet>,
    resolve: Option<wgpu::Buffer>,
    readback: Option<wgpu::Buffer>,
    period_ns: f32,
    /// Marques écrites dans l'image en cours d'enregistrement.
    marks: Vec<&'static str>,
    /// Marques de l'image copiée dans `readback`.
    copied: Vec<&'static str>,
    state: Arc<AtomicU8>,
    /// Dernier résultat lu.
    pub last: Vec<PassTime>,
    pub last_total: f32,
    recording: bool,
    /// Image déjà commencée par le calcul des feux et des fumées.
    opened: bool,
}

impl GpuTimer {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let wanted =
            wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
        let enabled = device.features().contains(wanted);
        let size = u64::from(MAX_MARKS) * 8;
        Self {
            query: enabled.then(|| {
                device.create_query_set(&wgpu::QuerySetDescriptor {
                    label: Some("se_render.profile_queries"),
                    ty: wgpu::QueryType::Timestamp,
                    count: MAX_MARKS,
                })
            }),
            resolve: enabled.then(|| {
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("se_render.profile_resolve"),
                    size,
                    usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                    mapped_at_creation: false,
                })
            }),
            readback: enabled.then(|| {
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("se_render.profile_readback"),
                    size,
                    usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                })
            }),
            period_ns: queue.get_timestamp_period(),
            marks: Vec::new(),
            copied: Vec::new(),
            state: Arc::new(AtomicU8::new(FREE)),
            last: Vec::new(),
            last_total: 0.0,
            recording: false,
            opened: false,
        }
    }

    pub fn available(&self) -> bool {
        self.query.is_some()
    }

    /// Début d'une image : lit le résultat prêt, lance la lecture de l'image copiée
    /// (soumise depuis), et décide si cette image peut être mesurée.
    pub fn begin_frame(&mut self, device: &wgpu::Device) {
        if std::mem::take(&mut self.opened) {
            return;
        }
        self.marks.clear();
        self.recording = false;
        if self.query.is_none() {
            return;
        }
        let _ = device.poll(wgpu::PollType::Poll);
        self.read_if_mapped();
        if self.state.load(Ordering::Acquire) == COPIED {
            self.start_map();
        }
        self.recording = self.state.load(Ordering::Acquire) == FREE;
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

    fn start_map(&mut self) {
        let Some(readback) = &self.readback else {
            return;
        };
        self.state.store(MAPPING, Ordering::Release);
        let state = Arc::clone(&self.state);
        readback.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            state.store(if r.is_ok() { MAPPED } else { FREE }, Ordering::Release);
        });
    }

    fn read_if_mapped(&mut self) {
        if self.state.load(Ordering::Acquire) != MAPPED {
            return;
        }
        let Some(readback) = &self.readback else {
            return;
        };
        if let Ok(data) = readback.slice(..).get_mapped_range() {
            let stamps: &[u64] = bytemuck::cast_slice(&data);
            let n = self.copied.len().min(stamps.len());
            let to_ms = |a: u64, b: u64| b.saturating_sub(a) as f32 * self.period_ns / 1.0e6;
            self.last = (1..n)
                .map(|i| PassTime {
                    name: self.copied[i].to_owned(),
                    ms: to_ms(stamps[i - 1], stamps[i]),
                })
                .collect();
            self.last_total = if n > 1 {
                to_ms(stamps[0], stamps[n - 1])
            } else {
                0.0
            };
        }
        readback.unmap();
        self.state.store(FREE, Ordering::Release);
    }

    /// Horodatage après le travail déjà enregistré ; `label` nomme ce travail.
    pub fn mark(&mut self, encoder: &mut wgpu::CommandEncoder, label: &'static str) {
        let Some(query) = &self.query else {
            return;
        };
        if !self.recording || self.marks.len() as u32 >= MAX_MARKS {
            return;
        }
        encoder.write_timestamp(query, self.marks.len() as u32);
        self.marks.push(label);
    }

    /// Fin d'une image : copie les horodatages vers le tampon de relecture.
    pub fn end_frame(&mut self, encoder: &mut wgpu::CommandEncoder) {
        let (Some(query), Some(resolve), Some(readback)) =
            (&self.query, &self.resolve, &self.readback)
        else {
            return;
        };
        if !self.recording || self.marks.len() < 2 {
            return;
        }
        let n = self.marks.len() as u32;
        encoder.resolve_query_set(query, 0..n, resolve, 0);
        encoder.copy_buffer_to_buffer(resolve, 0, readback, 0, u64::from(n) * 8);
        self.copied = std::mem::take(&mut self.marks);
        self.state.store(COPIED, Ordering::Release);
        self.recording = false;
    }

    /// Attend le résultat de la dernière image copiée (à appeler après sa soumission).
    pub fn collect_blocking(&mut self, device: &wgpu::Device) {
        if self.state.load(Ordering::Acquire) == COPIED {
            self.start_map();
        }
        if self.state.load(Ordering::Acquire) == MAPPING {
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
        }
        self.read_if_mapped();
    }
}
