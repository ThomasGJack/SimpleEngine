//! Réseaux sur la carte graphique : apprentissage ([`fit`]) et code WGSL d'un calcul appris
//! ([`kernel`]), à appeler depuis n'importe quel shader du moteur.

mod kernel;
mod train;

pub use kernel::{kernel, numbers, run, time};
pub use train::fit;

use crate::error::NeuralError;

/// Carte graphique ouverte pour apprendre, sans fenêtre.
#[derive(Debug)]
pub struct Gpu {
    /// Périphérique.
    pub device: wgpu::Device,
    /// File de travail.
    pub queue: wgpu::Queue,
    /// Nom de la carte.
    pub name: String,
}

impl Gpu {
    /// Ouvre la carte la plus rapide, avec toute la mémoire qu'elle sait lier.
    ///
    /// # Errors
    /// Aucune carte graphique, ou pilote qui refuse.
    pub fn open() -> Result<Self, NeuralError> {
        let fail = |message: String| NeuralError::Gpu(message);
        let instance = wgpu::Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .map_err(|e| fail(format!("aucune carte graphique utilisable ({e})")))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("se_neural"),
            required_features: adapter.features() & wgpu::Features::TIMESTAMP_QUERY,
            required_limits: adapter.limits(),
            ..Default::default()
        }))
        .map_err(|e| fail(format!("la carte graphique refuse de s'ouvrir ({e})")))?;
        Ok(Self {
            device,
            queue,
            name: adapter.get_info().name,
        })
    }

    /// Exemples de `values` nombres que [`fit`] sait apprendre d'un coup.
    #[must_use]
    pub fn room(&self, values: usize) -> usize {
        self.device.limits().max_storage_buffer_binding_size as usize / 4 / values.max(1)
    }
}

/// Tampon de `size` octets.
fn buffer(device: &wgpu::Device, size: usize, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("se_neural"),
        size: (size as u64).next_multiple_of(16).max(16),
        usage,
        mapped_at_creation: false,
    })
}

/// Relit `count` nombres de `from`.
fn read(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    from: &wgpu::Buffer,
    count: usize,
) -> Result<Vec<f32>, NeuralError> {
    let size = count * 4;
    let back = buffer(
        device,
        size,
        wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
    );
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(from, 0, &back, 0, size as u64);
    queue.submit([encoder.finish()]);
    let slice = back.slice(..size as u64);
    let (send, receive) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |done| {
        let _ = send.send(done);
    });
    let lost = |e: String| NeuralError::Gpu(format!("la carte graphique ne répond plus ({e})"));
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|e| lost(e.to_string()))?;
    receive
        .recv()
        .map_err(|e| lost(e.to_string()))?
        .map_err(|e| lost(e.to_string()))?;
    let view = slice.get_mapped_range().map_err(|e| lost(e.to_string()))?;
    Ok(view
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect())
}
