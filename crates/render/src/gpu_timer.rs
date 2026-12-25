//! Temps GPU d'une image avec les requêtes d'horodatage wgpu (phase 63).
//!
//! [`GpuTimer::begin`] et [`GpuTimer::end`] encadrent le travail d'un encodeur par deux
//! passes de calcul vides qui écrivent un horodatage ; la différence est le temps passé
//! par le GPU sur ce travail. La relecture est asynchrone ([`GpuTimer::after_submit`]
//! puis [`GpuTimer::poll`] à l'image suivante) : aucune attente sur la boucle de rendu.
//!
//! Sans la fonctionnalité `TIMESTAMP_QUERY` (certains pilotes, WebGL), [`GpuTimer::new`]
//! renvoie `None` : l'appelant l'affiche comme « temps GPU indisponible ».

use std::sync::{Arc, Mutex, PoisonError};

use crate::GpuContext;

type MapResult = Arc<Mutex<Option<Result<(), wgpu::BufferAsyncError>>>>;

enum State {
    /// Tampon de lecture libre.
    Idle,
    /// Copie enregistrée dans l'encodeur, pas encore soumise.
    Recorded,
    /// Lecture demandée, en attente du GPU.
    Mapping(MapResult),
}

/// Minuterie GPU (deux horodatages par image).
pub struct GpuTimer {
    query_set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    readback: wgpu::Buffer,
    period_ns: f64,
    state: State,
    last_ms: Option<f64>,
}

impl GpuTimer {
    /// `true` si le périphérique sait horodater les passes.
    #[must_use]
    pub fn supported(gpu: &GpuContext) -> bool {
        gpu.device
            .features()
            .contains(wgpu::Features::TIMESTAMP_QUERY)
    }

    /// Crée la minuterie, ou `None` si le GPU ne gère pas les horodatages.
    #[must_use]
    pub fn new(gpu: &GpuContext) -> Option<Self> {
        if !Self::supported(gpu) {
            return None;
        }
        let query_set = gpu.device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("se_render.gpu_timer"),
            ty: wgpu::QueryType::Timestamp,
            count: 2,
        });
        let size = 2 * std::mem::size_of::<u64>() as u64;
        let resolve = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.gpu_timer.resolve"),
            size,
            usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.gpu_timer.readback"),
            size,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Some(Self {
            query_set,
            resolve,
            readback,
            period_ns: f64::from(gpu.queue.get_timestamp_period()),
            state: State::Idle,
            last_ms: None,
        })
    }

    fn can_record(&self) -> bool {
        matches!(self.state, State::Idle)
    }

    /// Premier horodatage (à appeler avant le travail mesuré, dans le même encodeur).
    pub fn begin(&self, encoder: &mut wgpu::CommandEncoder) {
        if !self.can_record() {
            return;
        }
        drop(encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("se_render.gpu_timer.begin"),
            timestamp_writes: Some(wgpu::ComputePassTimestampWrites {
                query_set: &self.query_set,
                beginning_of_pass_write_index: Some(0),
                end_of_pass_write_index: None,
            }),
        }));
    }

    /// Second horodatage et copie vers le tampon de lecture.
    pub fn end(&mut self, encoder: &mut wgpu::CommandEncoder) {
        if !self.can_record() {
            return;
        }
        drop(encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("se_render.gpu_timer.end"),
            timestamp_writes: Some(wgpu::ComputePassTimestampWrites {
                query_set: &self.query_set,
                beginning_of_pass_write_index: None,
                end_of_pass_write_index: Some(1),
            }),
        }));
        encoder.resolve_query_set(&self.query_set, 0..2, &self.resolve, 0);
        encoder.copy_buffer_to_buffer(&self.resolve, 0, &self.readback, 0, self.resolve.size());
        self.state = State::Recorded;
    }

    /// À appeler juste après `queue.submit` : demande la lecture des horodatages.
    pub fn after_submit(&mut self) {
        if !matches!(self.state, State::Recorded) {
            return;
        }
        let result: MapResult = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&result);
        self.readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |r| {
                *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(r);
            });
        self.state = State::Mapping(result);
    }

    /// Relit le résultat s'il est prêt (`wait` : attend le GPU). Renvoie le dernier temps
    /// GPU connu, en millisecondes.
    pub fn poll(&mut self, gpu: &GpuContext, wait: bool) -> Option<f64> {
        let State::Mapping(result) = &self.state else {
            return self.last_ms;
        };
        let poll = if wait {
            wgpu::PollType::wait_indefinitely()
        } else {
            wgpu::PollType::Poll
        };
        let _ = gpu.device.poll(poll);
        let done = result.lock().unwrap_or_else(PoisonError::into_inner).take();
        match done {
            None => {}
            Some(Ok(())) => {
                if let Ok(data) = self.readback.get_mapped_range(..) {
                    let mut ts = [0u64; 2];
                    for (slot, chunk) in ts.iter_mut().zip(data.as_chunks::<8>().0) {
                        *slot = u64::from_le_bytes(*chunk);
                    }
                    // Horodatages invalides (pilote) : on garde l'ancienne valeur. Un premier
                    // horodatage jamais écrit vaut zéro, et la différence serait une date.
                    if ts[0] != 0 && ts[1] > ts[0] {
                        #[allow(clippy::cast_precision_loss)]
                        let ns = (ts[1] - ts[0]) as f64 * self.period_ns;
                        self.last_ms = Some(ns / 1e6);
                    }
                }
                self.readback.unmap();
                self.state = State::Idle;
            }
            Some(Err(_)) => self.state = State::Idle,
        }
        self.last_ms
    }

    /// Dernier temps GPU mesuré (ms).
    #[must_use]
    pub fn last_ms(&self) -> Option<f64> {
        self.last_ms
    }
}
