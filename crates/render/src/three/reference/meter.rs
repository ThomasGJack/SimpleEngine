//! Phase 186 : luxmètre et luminancemètre. Mesure la lumière reçue en un point, sa part directe
//! et celle des rebonds, avec le même tracé de chemins que l'image de référence (`cs_meter` de
//! `trace.wgsl`). Rien n'est calculé ni compilé tant qu'aucune mesure n'est demandée.

use glam::Vec3;
use wgpu::util::DeviceExt;

/// Côté du carré de texels d'une mesure (`METER_TILE`).
pub(crate) const TILE: u32 = 32;
/// Mesures par rangée (`METER_ROW`).
const ROW: u32 = 64;
/// Mesures par envoi au GPU.
pub(crate) const MAX_PROBES: usize = 256;
/// Distance (m) au-delà de laquelle un point est dit dégagé (`METER_REACH`).
pub(crate) const REACH: f32 = 60.0;

/// Ce que mesure un [`LightProbe`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LightProbe {
    /// Éclairement d'une surface : ce que lit un luxmètre posé en `position`, tourné vers
    /// `normal`.
    Received {
        /// Point de la surface.
        position: Vec3,
        /// Direction vers laquelle le capteur est tourné.
        normal: Vec3,
    },
    /// Éclairement indirect : ciel, surfaces lumineuses et rebonds, sans le soleil ni les lampes
    /// en direct. C'est la lumière que garde [`crate::BakedLight`].
    Bounced {
        /// Point de la surface.
        position: Vec3,
        /// Direction vers laquelle la surface est tournée.
        normal: Vec3,
    },
    /// Alentours d'un point du côté de `normal`, qui ne sont pas une lumière. Rouge : part des
    /// rayons qui voient le dedans d'un objet fermé (1 : point enfoui). Vert : distance libre
    /// devant le point, en part de 60 m, à la puissance huit.
    Around {
        /// Point regardé.
        position: Vec3,
        /// Côté regardé.
        normal: Vec3,
    },
    /// Luminance : lumière qui arrive en `eye` depuis `position`.
    Seen {
        /// Point visé.
        position: Vec3,
        /// Place de l'œil.
        eye: Vec3,
    },
    /// Place, par rapport à `eye`, de ce que l'on voit de `eye` vers `toward` : ce n'est pas une
    /// lumière mais un vecteur, nul si rien n'est touché.
    Hit {
        /// Point visé.
        toward: Vec3,
        /// Place de l'œil.
        eye: Vec3,
    },
    /// Normale de ce que l'on voit de `eye` vers `toward`.
    HitNormal {
        /// Point visé.
        toward: Vec3,
        /// Place de l'œil.
        eye: Vec3,
    },
}

impl LightProbe {
    /// La même mesure, `shift` plus loin.
    #[must_use]
    pub fn moved(mut self, shift: Vec3) -> Self {
        let (at, eye) = match &mut self {
            Self::Received { position, .. }
            | Self::Bounced { position, .. }
            | Self::Around { position, .. } => (position, None),
            Self::Seen { position, eye } => (position, Some(eye)),
            Self::Hit { toward, eye } | Self::HitNormal { toward, eye } => (toward, Some(eye)),
        };
        *at += shift;
        if let Some(eye) = eye {
            *eye += shift;
        }
        self
    }
}

/// Lumière mesurée, en unités du moteur.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ProbeLight {
    /// Rouge, vert, bleu : éclairement, ou luminance.
    pub color: [f32; 3],
    /// Erreur type de la luminosité, même unité.
    pub error: f32,
}

impl ProbeLight {
    /// Luminosité.
    #[must_use]
    pub fn value(&self) -> f32 {
        super::luminance(self.color)
    }
}

/// Taille de la texture de sortie pour `count` mesures.
pub(crate) fn target_size(count: u32) -> (u32, u32) {
    (
        count.clamp(1, ROW) * TILE,
        count.div_ceil(ROW).max(1) * TILE,
    )
}

/// Mesures rangées pour `cs_meter` : une colonne chacune.
pub(crate) fn probe_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    probes: &[LightProbe],
) -> wgpu::Texture {
    let seen = |at: Vec3, eye: Vec3, kind| [at.extend(kind), Vec3::Y.extend(0.0), eye.extend(0.0)];
    let faced = |at: Vec3, normal: Vec3, kind| {
        [
            at.extend(kind),
            normal.normalize_or(Vec3::Y).extend(0.0),
            Vec3::ZERO.extend(0.0),
        ]
    };
    let mut rows = [const { Vec::<[f32; 4]>::new() }; 3];
    for p in probes {
        let cells = match *p {
            LightProbe::Received { position, normal } => faced(position, normal, 0.0),
            LightProbe::Bounced { position, normal } => faced(position, normal, 4.0),
            LightProbe::Around { position, normal } => faced(position, normal, 5.0),
            LightProbe::Seen { position, eye } => seen(position, eye, 1.0),
            LightProbe::Hit { toward, eye } => seen(toward, eye, 2.0),
            LightProbe::HitNormal { toward, eye } => seen(toward, eye, 3.0),
        };
        for (row, cell) in rows.iter_mut().zip(cells) {
            row.push(cell.to_array());
        }
    }
    device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor {
            label: Some("se_render.meter_probes"),
            size: wgpu::Extent3d {
                width: probes.len().max(1) as u32,
                height: 3,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        bytemuck::cast_slice(&rows.concat()),
    )
}

/// Sommes des carrés de texels, d'un envoi à l'autre.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Tally {
    count: f64,
    sum: [f64; 3],
    lum: f64,
    lum2: f64,
    /// Envois, et somme des carrés de leurs moyennes : les photons d'un envoi (phase 212) sont
    /// communs à tous ses texels, dont l'écart ne dit alors pas tout.
    batches: f64,
    means2: f64,
}

impl Tally {
    /// Ajoute les texels de la mesure `index` d'une sortie de largeur `width`.
    pub(crate) fn add(&mut self, index: u32, pixels: &[[f32; 3]], width: u32) {
        let before = (self.count, self.lum);
        let (left, top) = (index % ROW * TILE, index / ROW * TILE);
        for y in top..top + TILE {
            for x in left..left + TILE {
                let Some(c) = pixels.get((y * width + x) as usize) else {
                    continue;
                };
                let l = f64::from(super::luminance(*c));
                self.count += 1.0;
                self.lum += l;
                self.lum2 += l * l;
                for (sum, v) in self.sum.iter_mut().zip(c) {
                    *sum += f64::from(*v);
                }
            }
        }
        let mean = (self.lum - before.1) / (self.count - before.0).max(1.0);
        self.batches += 1.0;
        self.means2 += mean * mean;
    }

    /// Assez d'envois pour juger de l'écart entre eux.
    pub(crate) fn repeated(&self) -> bool {
        self.batches >= 8.0
    }

    /// Moyenne et son erreur type, multipliées par `scale`.
    pub(crate) fn light(&self, scale: f64) -> ProbeLight {
        let n = self.count.max(1.0);
        let mean = self.lum / n;
        let spread = (self.lum2 / n - mean * mean).max(0.0);
        let mut error = (spread / n).sqrt();
        if self.batches > 1.0 {
            let apart = (self.means2 / self.batches - mean * mean).max(0.0);
            error = error.max((apart / (self.batches - 1.0)).sqrt());
        }
        ProbeLight {
            color: self.sum.map(|s| (s / n * scale) as f32),
            error: (error * scale) as f32,
        }
    }
}
