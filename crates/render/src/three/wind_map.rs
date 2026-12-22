//! Grille du vent local lue par l'herbe, les arbres et la pluie (phase 158). Le moteur de rendu
//! ne calcule pas de vent : il reçoit cette grille à chaque image.

use glam::Vec2;

use crate::GpuContext;

/// Shader commun (structure et lecture).
pub(crate) const SHADER: &str = include_str!("wind_map.wgsl");

/// Vent (X, Z) en m/s autour de la caméra, près du sol et à hauteur d'arbre.
#[derive(Debug, Clone, PartialEq)]
pub struct WindMap {
    /// Centre de la couche basse (X, Z).
    pub low_center: Vec2,
    /// Taille d'une cellule basse (m).
    pub low_cell: f32,
    /// [`Self::LOW`]² cellules, ligne par ligne vers +Z ; la cellule du centre est la
    /// 32e de la 32e ligne.
    pub low: Vec<[f32; 2]>,
    /// Centre de la couche haute (X, Z).
    pub high_center: Vec2,
    /// Taille d'une cellule haute (m).
    pub high_cell: f32,
    /// [`Self::HIGH`]² cellules.
    pub high: Vec<[f32; 2]>,
    /// Vent bas rapporté au vent haut, là où la couche basse s'arrête.
    pub low_ratio: f32,
}

impl WindMap {
    /// Côté de la couche basse.
    pub const LOW: usize = 64;
    /// Côté de la couche haute.
    pub const HIGH: usize = 32;
}

const WORDS: usize = 8 + WindMap::LOW * WindMap::LOW + WindMap::HIGH * WindMap::HIGH;

fn pack([x, z]: [f32; 2]) -> u32 {
    let one = |v: f32| u32::from((((v / 128.0).clamp(-1.0, 1.0) * 32767.0).round() as i16) as u16);
    one(x) | one(z) << 16
}

/// Tampon partagé par les passes de nature, massive et Maille.
pub(crate) struct WindBuffer {
    buffer: wgpu::Buffer,
    filled: bool,
    words: Vec<u32>,
}

impl WindBuffer {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        Self {
            // Rempli de zéros par wgpu : pas de grille.
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("se_render.wind_map"),
                size: WORDS as u64 * 4,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            filled: false,
            words: Vec::new(),
        }
    }

    pub(crate) fn buffer(&self) -> &wgpu::Buffer {
        &self.buffer
    }

    pub(crate) fn write(&mut self, gpu: &GpuContext, map: Option<&WindMap>) {
        let usable = map.filter(|m| {
            m.low.len() == WindMap::LOW * WindMap::LOW
                && m.high.len() == WindMap::HIGH * WindMap::HIGH
        });
        let Some(map) = usable else {
            if std::mem::take(&mut self.filled) {
                let empty = [0u32; 8];
                gpu.queue
                    .write_buffer(&self.buffer, 0, bytemuck::cast_slice(&empty));
            }
            return;
        };
        self.words.clear();
        let header = [
            map.low_center.x,
            map.low_center.y,
            map.high_center.x,
            map.high_center.y,
            map.low_cell.max(1e-3),
            map.high_cell.max(1e-3),
            map.low_ratio,
            1.0,
        ];
        self.words.extend(header.map(f32::to_bits));
        self.words
            .extend(map.low.iter().chain(&map.high).map(|v| pack(*v)));
        gpu.queue
            .write_buffer(&self.buffer, 0, bytemuck::cast_slice(&self.words));
        self.filled = true;
    }
}

/// Déclaration du vent pour un shader, au groupe et à la liaison donnés.
pub(crate) fn shader_block(group: u32, binding: u32) -> String {
    format!("{SHADER}\n@group({group}) @binding({binding}) var<uniform> wind_map: WindMap;\n")
}
