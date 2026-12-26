//! Phase 151 — cache de lumière de l'éclairage « ultra ».
//!
//! La lumière qui repart des surfaces rugueuses est gardée dans le monde, par cases de quelques
//! centimètres (plus grandes au loin) rangées dans une table de hachage du GPU. Un chemin qui
//! arrive sur une case bien connue s'y arrête au lieu de poursuivre ses rebonds ; un sur huit
//! continue et tient la case à jour. Une case ne distingue que quatre directions de regard : le
//! premier rebond, qui éclaire directement ce qu'on voit, est donc toujours calculé sans elle. Technique : « path
//! space filtering » (Binder et al. 2019) avec la table de Gautron 2020.

use super::{Small, bind, buffer_type, layout_entry, pipeline};
use crate::GpuContext;
use crate::three::pipelines::Later;

/// Cases de la table (puissance de deux, comme `CACHE_CELLS` de `trace.wgsl`).
const CELLS: u32 = 1 << 19;
/// Mots de 32 bits par case.
const WORDS: u32 = 10;
/// Part de l'ancienne moyenne gardée à chaque image quand la scène change (32 images environ).
const MOVING_KEEP: f32 = 0.96;
/// Images sans visite avant de libérer une case.
const MAX_AGE: u32 = 240;
/// La table est rangée par tranches, une par image : la parcourir coûte autant dans une scène vide
/// que dans une scène pleine.
const SLICES: u32 = 4;

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Info {
    keep: f32,
    max_age: u32,
    first: u32,
    pad: u32,
}

pub(crate) struct LightCache {
    resolve: Later<Small>,
    info: wgpu::Buffer,
    /// Table lue et remplie par `cs_light`.
    pub(crate) cells: wgpu::Buffer,
    /// Vrai si la table contient des restes à effacer.
    dirty: bool,
    /// Tranche à ranger à la prochaine image.
    slice: u32,
}

/// Range la lumière déposée dans la table.
pub(super) fn resolve_pipeline(device: &wgpu::Device) -> Small {
    use wgpu::BufferBindingType::{Storage, Uniform};
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("se_render.light_cache_layout"),
        entries: &[
            layout_entry(0, buffer_type(Uniform)),
            layout_entry(1, buffer_type(Storage { read_only: false })),
        ],
    });
    let resolve = pipeline(
        device,
        "se_render.light_cache",
        &layout,
        include_str!("cache.wgsl").to_owned(),
        "cs_resolve",
    );
    (layout, resolve)
}

impl LightCache {
    pub(crate) fn new(device: &wgpu::Device, resolve: Later<Small>) -> Self {
        let buffer = |label: &str, size: u64, usage: wgpu::BufferUsages| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        Self {
            resolve,
            info: buffer(
                "se_render.light_cache_info",
                std::mem::size_of::<Info>() as u64,
                wgpu::BufferUsages::UNIFORM,
            ),
            cells: buffer(
                "se_render.light_cache_cells",
                u64::from(CELLS * WORDS) * 4,
                wgpu::BufferUsages::STORAGE,
            ),
            dirty: false,
            slice: 0,
        }
    }

    /// Vide la table si elle a servi.
    pub(crate) fn clear(&mut self, encoder: &mut wgpu::CommandEncoder) {
        if std::mem::take(&mut self.dirty) {
            encoder.clear_buffer(&self.cells, 0, None);
        }
    }

    /// Range la lumière déposée dans une tranche de la table. `still` : la scène n'a pas changé, la moyenne
    /// peut s'allonger sans fin.
    pub(crate) fn resolve(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        still: bool,
    ) {
        self.dirty = true;
        let info = Info {
            keep: if still {
                1.0
            } else {
                MOVING_KEEP.powi(SLICES as i32)
            },
            max_age: MAX_AGE / SLICES,
            first: self.slice * (CELLS / SLICES),
            pad: 0,
        };
        self.slice = (self.slice + 1) % SLICES;
        gpu.queue
            .write_buffer(&self.info, 0, bytemuck::bytes_of(&info));
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.light_cache_group"),
            layout: &self.resolve.get().0,
            entries: &[bind(0, &self.info), bind(1, &self.cells)],
        });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("se_render.light_cache"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.resolve.get().1);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(CELLS / SLICES / 64 / 32, 32, 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_matches_the_shaders() {
        let trace = include_str!("trace.wgsl");
        assert!(trace.contains(&format!("CACHE_CELLS: u32 = {CELLS}u")));
        for source in [trace, include_str!("cache.wgsl")] {
            assert!(source.contains(&format!("CACHE_WORDS: u32 = {WORDS}u")));
            assert!(source.contains("CACHE_SCALE: f32 = 4096.0"));
        }
    }
}
