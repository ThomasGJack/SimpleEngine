//! Phase 191 : essai d'un feu, comme en laboratoire.
//!
//! Le feu brûle seul dans l'air calme (ou le vent donné). Ses températures et ses vitesses sont
//! relevées sur l'axe à chaque pas ; sa hauteur est celle où l'on voit la flamme la moitié du
//! temps, la définition de la loi de Heskestad ; ses battements viennent du spectre de la vitesse
//! sur l'axe juste au-dessus du foyer, là où naissent les bouffées (Cetegen).

use glam::Vec3;

use super::gpu::{GpuVolume, StepParams};
use super::{Obstacle, ObstacleSet, Quality, VolumeGrid, VolumeRenderer, VolumeSystem};
use crate::GpuContext;

/// Écart entre deux hauteurs lues (m).
const READ_STEP: f32 = 0.05;
/// Une flamme se voit quand elle émet plus de cette part de la lumière de l'endroit le plus
/// brillant du profil moyen (fiche 16).
const VISIBLE: f32 = 0.01;
/// Fenêtre du spectre des battements, en battements attendus (√m de diamètre → s). Courte : les
/// bouffées d'un feu ne sont jamais tout à fait régulières, et plus de fenêtres font un pic plus sûr.
const WINDOW: f32 = 5.0;
/// Hauteurs, en diamètres du foyer, où naissent les bouffées : leurs spectres s'ajoutent.
const BEATS: [f32; 3] = [0.1, 0.25, 0.5];

/// Ce qui est demandé à un essai.
#[derive(Debug, Clone, Copy)]
pub struct FireTrialAsk {
    /// Finesse du calcul, celle de l'image.
    pub quality: Quality,
    /// Durée laissée au feu pour s'installer (s).
    pub settle: f32,
    /// Durée du relevé (s) ; une moyenne demande au moins 30 s.
    pub seconds: f32,
}

impl Default for FireTrialAsk {
    fn default() -> Self {
        Self {
            quality: Quality::High,
            settle: 6.0,
            seconds: 30.0,
        }
    }
}

/// Moyennes à une hauteur de l'axe.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FireSample {
    /// Hauteur au-dessus du foyer (m).
    pub height: f32,
    /// Température du gaz au-dessus de l'air (K).
    pub excess: f32,
    /// Vitesse verticale (m/s).
    pub rise: f32,
    /// Part du temps où l'on y voit une flamme (0 à 1).
    pub presence: f32,
    /// Chaleur dégagée par mètre (kW/m).
    pub heat: f32,
}

/// Résultat d'un essai.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FireTrial {
    /// Durée relevée (s).
    pub seconds: f32,
    /// Chaleur dégagée (kW).
    pub heat_kw: f32,
    /// Hauteur où la flamme se voit la moitié du temps (m).
    pub flame_height: f32,
    /// Battements par seconde.
    pub puffing: f32,
    /// Profil moyen, tous les 5 cm.
    pub samples: Vec<FireSample>,
    /// Cellules calculées, et côté des plus fines (m).
    pub cells: u32,
    /// Voir `cells`.
    pub cell: f32,
}

impl FireTrial {
    /// Moyennes à la hauteur `z` (m), entre les deux relevés voisins.
    #[must_use]
    pub fn at(&self, z: f32) -> FireSample {
        let Some(last) = self.samples.last() else {
            return FireSample::default();
        };
        let i = self.samples.partition_point(|s| s.height < z);
        if i == 0 {
            return self.samples[0];
        }
        let Some(b) = self.samples.get(i) else {
            return *last;
        };
        let a = self.samples[i - 1];
        let f = (z - a.height) / (b.height - a.height);
        let mix = |a: f32, b: f32| a + (b - a) * f;
        FireSample {
            height: z,
            excess: mix(a.excess, b.excess),
            rise: mix(a.rise, b.rise),
            presence: mix(a.presence, b.presence),
            heat: mix(a.heat, b.heat),
        }
    }

    /// Tire les moyennes d'un relevé : `rows[pas][couche]` = température sur l'axe (K), vitesse,
    /// lumière et chaleur par mètre ; `heights` : hauteurs des couches au-dessus du foyer, `thick`
    /// leurs épaisseurs ; `diameter` : celui du foyer (m).
    fn read(
        rows: &[&[[f32; 4]]],
        heights: &[f32],
        thick: &[f32],
        step: f32,
        diameter: f32,
    ) -> Self {
        let n = rows.len().max(1) as f32;
        let layers = heights.len();
        let mean = |k: usize, layer: usize| rows.iter().map(|r| r[layer][k]).sum::<f32>() / n;
        let light = (0..layers).map(|l| mean(2, l)).fold(0.0, f32::max) * VISIBLE;
        let presence =
            |layer: usize| rows.iter().filter(|r| r[layer][2] > light).count() as f32 / n;
        let profile: Vec<[f32; 4]> = (0..layers)
            .map(|l| {
                [
                    mean(0, l) - super::gas::AIR_TEMPERATURE,
                    mean(1, l),
                    presence(l),
                    mean(3, l) * 1e-3,
                ]
            })
            .collect();
        let first = heights.partition_point(|h| *h < 0.0);
        let read = |z: f32| {
            let i = heights
                .partition_point(|h| *h < z)
                .clamp(first + 1, layers - 1);
            let f = ((z - heights[i - 1]) / (heights[i] - heights[i - 1])).clamp(0.0, 1.0);
            let v: [f32; 4] = std::array::from_fn(|k| {
                profile[i - 1][k] + (profile[i][k] - profile[i - 1][k]) * f
            });
            FireSample {
                height: z,
                excess: v[0],
                rise: v[1],
                presence: v[2],
                heat: v[3],
            }
        };
        let top = heights.last().copied().unwrap_or(0.0);
        let samples: Vec<FireSample> = (1..)
            .map(|i| i as f32 * READ_STEP)
            .take_while(|z| *z < 0.95 * top)
            .map(read)
            .collect();
        let flame_height = samples
            .windows(2)
            .rev()
            .find(|w| w[0].presence >= 0.5 && w[1].presence < 0.5)
            .map_or(0.0, |w| {
                let f = (w[0].presence - 0.5) / (w[0].presence - w[1].presence);
                w[0].height + f * READ_STEP
            });
        let beats = BEATS.map(|share| {
            let layer = heights
                .partition_point(|h| *h < share * diameter)
                .min(layers.saturating_sub(1));
            rows.iter().map(|r| r[layer][1]).collect::<Vec<f32>>()
        });
        Self {
            seconds: rows.len() as f32 * step,
            heat_kw: (0..layers).map(|l| profile[l][3] * thick[l]).sum(),
            flame_height,
            puffing: main_frequency(&beats, step, WINDOW * diameter.sqrt()),
            samples,
            ..Self::default()
        }
    }
}

/// Fréquence la plus forte de plusieurs signaux (Hz) : somme de leurs spectres, chacun ramené à la
/// même énergie et moyenné sur des fenêtres de `window` secondes à moitié superposées (Welch).
/// Multiplié par la fréquence comme pour toute turbulence, sinon les dérives lentes l'emportent.
fn main_frequency(signals: &[Vec<f32>], dt: f32, window: f32) -> f32 {
    let length = signals.iter().map(Vec::len).min().unwrap_or(0);
    let size = ((window / dt) as usize).min(length);
    if size < 8 {
        return 0.0;
    }
    let bins = size / 2;
    let hertz = |k: f32| k / (size as f32 * dt);
    let mut power = vec![0.0f64; bins];
    for signal in signals {
        let mut own = vec![0.0f64; bins];
        for start in (0..=length - size).step_by((size / 2).max(1)) {
            add_spectrum(&signal[start..start + size], &mut own);
        }
        let energy: f64 = own.iter().sum();
        for (sum, v) in power.iter_mut().zip(own) {
            *sum += v / energy.max(1e-30);
        }
    }
    // Lissé sur trois cases ; sous une demi-oscillation par seconde, c'est le feu qui dérive.
    let smooth = |k: usize| {
        let sum = power[k - 1] + 2.0 * power[k] + power.get(k + 1).copied().unwrap_or(0.0);
        k as f64 * sum
    };
    let best = (2..bins)
        .filter(|k| hertz(*k as f32) >= 0.5)
        .max_by(|a, b| smooth(*a).total_cmp(&smooth(*b)));
    let Some(k) = best else {
        return 0.0;
    };
    // Centre du pic.
    let around = k - 1..=(k + 1).min(bins - 1);
    let (sum, weight) = around.fold((0.0, 0.0), |(s, w), i| {
        (s + i as f64 * power[i], w + power[i])
    });
    if weight <= 0.0 {
        0.0
    } else {
        hertz((sum / weight) as f32)
    }
}

/// Ajoute à `power` le spectre d'énergie de `part` (fenêtre de Hann, moyenne retirée).
fn add_spectrum(part: &[f32], power: &mut [f64]) {
    let size = part.len() as f64;
    let mean = part.iter().sum::<f32>() / part.len() as f32;
    for (k, sum) in power.iter_mut().enumerate().skip(1) {
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, v) in part.iter().enumerate() {
            let turn = std::f64::consts::TAU * i as f64 / size;
            let hann = 0.5 - 0.5 * turn.cos();
            let (sin, cos) = (turn * k as f64).sin_cos();
            let v = f64::from(v - mean) * hann;
            re += v * cos;
            im += v * sin;
        }
        *sum += re * re + im * im;
    }
}

impl VolumeRenderer {
    /// Fait brûler `system` seul pendant `ask.settle + ask.seconds` secondes et le mesure. Attend
    /// le GPU ; les feux affichés ne changent pas.
    pub(crate) fn trial(
        &self,
        gpu: &GpuContext,
        system: &VolumeSystem,
        obstacles: &[Obstacle],
        ask: &FireTrialAsk,
    ) -> Option<FireTrial> {
        let mut system = *system;
        system.params.brightness = 1.0;
        system.params.duration = 0.0;
        system.params.repeat = 0.0;
        let grid = VolumeGrid::new(&system, ask.quality);
        let settle = (ask.settle.max(0.0) / grid.step) as u32;
        let count = (ask.seconds.max(1.0) / grid.step) as u32;
        let layers = grid.dims[1] as usize;
        let row = layers as u64 * 16;
        let steps = settle + count;
        let trace = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.volume_trace"),
            size: row * u64::from(steps),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let kept = wgpu::BufferDescriptor {
            label: Some("se_render.volume_trace_read"),
            size: row * u64::from(count),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        };
        let kept = gpu.device.create_buffer(&kept);
        let (pipeline, group) = self.pipelines.profile(gpu, &trace);
        let mut volume = GpuVolume::new(gpu, &self.pipelines, grid, &system, (0.0, 0));
        let size = grid.size();
        let center = grid.origin + size * 0.5;
        let step = StepParams {
            params: system.params,
            source: system.position,
            obstacles: ObstacleSet::gather(obstacles, None, center, size.length() * 0.5),
            light: Vec3::MAX,
        };
        let mut left = steps;
        while left > 0 {
            // Par morceaux : une seule file de 1 000 pas ferait croire à une carte bloquée.
            let batch = left.min(32);
            volume.simulate(
                gpu,
                &self.pipelines,
                &step,
                batch,
                true,
                Some((&pipeline, &group)),
            );
            left -= batch;
        }
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(
            &trace,
            row * u64::from(settle),
            &kept,
            0,
            row * u64::from(count),
        );
        gpu.queue.submit(std::iter::once(encoder.finish()));
        kept.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        #[cfg(not(target_arch = "wasm32"))]
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        let data = kept.slice(..).get_mapped_range().ok()?;
        let values: &[[f32; 4]] = bytemuck::cast_slice(&data);
        let rows: Vec<&[[f32; 4]]> = values.chunks_exact(layers).collect();
        let source = system.position.y - grid.origin.y;
        let face = |i: usize| grid.place(Vec3::splat(i as f32)).y;
        let heights: Vec<f32> = (0..layers)
            .map(|i| grid.place(Vec3::splat(i as f32 + 0.5)).y - source)
            .collect();
        let thick: Vec<f32> = (0..layers).map(|i| face(i + 1) - face(i)).collect();
        Some(FireTrial {
            cells: grid.cells(),
            cell: grid.cell,
            ..FireTrial::read(
                &rows,
                &heights,
                &thick,
                grid.step,
                2.0 * system.params.radius,
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP: f32 = 1.0 / 30.0;

    #[test]
    fn a_known_signal_gives_its_height_and_its_frequency() {
        // Flamme de 1 m qui monte et descend de 30 cm, 2,4 fois par seconde.
        let heights: Vec<f32> = (0..60).map(|i| (i as f32 + 0.5) * 0.04).collect();
        let thick = vec![0.04; 60];
        let steps: Vec<Vec<[f32; 4]>> = (0..900)
            .map(|i| {
                let t = i as f32 * STEP;
                let tip = 1.0 + 0.3 * (std::f32::consts::TAU * 2.4 * t).sin();
                let lit = |z: f32| if z < tip { 1.0 } else { 0.0 };
                heights
                    .iter()
                    .map(|z| [293.15 + 100.0 * z, 1.0 + tip, lit(*z), 1000.0 * lit(*z)])
                    .collect()
            })
            .collect();
        let rows: Vec<&[[f32; 4]]> = steps.iter().map(Vec::as_slice).collect();
        let trial = FireTrial::read(&rows, &heights, &thick, STEP, 0.4);
        assert!((trial.flame_height - 1.0).abs() < 0.06, "{trial:?}");
        assert!((trial.puffing - 2.4).abs() < 0.1, "{}", trial.puffing);
        assert!((trial.heat_kw - 1.0).abs() < 0.05, "{}", trial.heat_kw);
        assert!((trial.at(0.62).excess - 62.0).abs() < 0.5);
        assert!((trial.at(0.62).presence - 1.0).abs() < 1e-3);
    }
}
