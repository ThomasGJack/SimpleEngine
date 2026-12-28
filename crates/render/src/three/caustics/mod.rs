//! Phase 212 : lumière concentrée par le verre, l'eau et le métal poli.
//!
//! Des photons partent du soleil et des lampes vers les seules surfaces qui dévient la lumière
//! ([`plan`]), les traversent selon Snell et Fresnel, chacun avec sa longueur d'onde, et déposent leur
//! énergie sur la première surface mate (`photons.wgsl`) :
//! - pour l'image de référence, dans le monde, avec une grille déplacée et resserrée à chaque
//!   lancer : l'erreur tend vers 0 ;
//! - en temps réel, dans les pixels de l'écran, puis lissés dans le temps ([`screen`]).
//!
//! Les rayons d'ombre s'arrêtent sur ces mêmes surfaces : aucune lumière ne compte deux fois. Un
//! modèle de vitre déjà plat, qui ne dévie rien, garde le trajet tout droit de la phase 121.

mod plan;
mod screen;

use glam::{Mat4, Vec3};

pub(crate) use plan::{
    Bender, CausticPlan, PlanInput, REALTIME_LAMPS, REFERENCE_LAMPS, WATER_ROWS,
};
pub(crate) use screen::{CausticScreen, ScreenInput};
#[cfg(test)]
pub(crate) use screen::{screen_source_add, screen_source_compute};

/// Drapeaux d'un objet dont la lumière est lancée en photons (`Instance.mesh.w` de `trace.wgsl`).
pub(crate) const CASTS_SUN: u32 = 256;
pub(crate) const CASTS_LAMPS: u32 = 512;

/// Étendues d'eau et cuves suivies (`MOST_WATERS`).
pub(crate) const MOST_WATERS: usize = 4;
/// Couples d'une lumière et d'une surface (`MOST_JOBS`).
pub(crate) const MOST_JOBS: usize = 64;
/// Travail qui vise une étendue d'eau (`JOB_WATER`).
const JOB_WATER: u32 = 0x8000_0000;
/// Cases de la table des photons rangés dans le monde.
pub(crate) const CELLS: u32 = 1 << 21;
/// Mots par case (`CELL_WORDS`).
pub(crate) const CELL_WORDS: u32 = 4;
/// Photons par groupe de calcul (`cs_photons`).
const GROUP: u32 = 64;
/// Photons de l'image de référence, par lancer.
const LAUNCH: (u32, u32) = (1 << 19, 1 << 21);
/// Unités entières pour l'éclairement de la lumière la plus forte.
const UNITS: f32 = 4096.0;

/// Eau ou cuve, comme `Water`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct WaterRaw {
    pub center: [f32; 4],
    pub size: [f32; 4],
    pub flow: [f32; 4],
    pub sigma: [f32; 4],
}

/// Photons d'une lumière vers une surface, comme `Job`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct JobRaw {
    pub center: [f32; 3],
    pub radius: f32,
    pub aim: u32,
    pub light: u32,
    pub first: u32,
    pub count: u32,
}

/// Comme `Caustics`.
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct CausticsRaw {
    grid: [f32; 4],
    shift: [f32; 4],
    counts: [u32; 4],
    screen: [u32; 4],
    view_proj: [[f32; 4]; 4],
    inv_view_proj: [[f32; 4]; 4],
    camera: [f32; 4],
    wind: [f32; 4],
    origin: [f32; 4],
    window: [f32; 4],
    waters: [WaterRaw; MOST_WATERS],
    jobs: [JobRaw; MOST_JOBS],
}

/// Ce que vise un lancer.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Launch {
    /// Image de référence : échantillons déjà faits, largeur d'un pixel à un mètre (0 : mesures sans
    /// caméra), place de la caméra, tirages de l'envoi.
    World {
        done: u32,
        pixel: f32,
        eye: Vec3,
        rays: u64,
    },
    /// Pixels de l'écran : photons, numéro de l'image, vue, taille.
    Screen {
        photons: u32,
        frame: u32,
        view_proj: Mat4,
        eye: Vec3,
        size: (u32, u32),
        /// « Ultra » éclaire cette image.
        traced: bool,
        /// Image isolée : aucune suivante n'efface le grain.
        still: bool,
    },
}

/// Lumières et surfaces d'une image, prêtes à être lancées.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CausticScene {
    pub jobs: Vec<Job>,
    pub waters: Vec<WaterRaw>,
    pub window: [f32; 4],
    pub wind: [f32; 2],
    pub origin: Vec3,
    pub time: f32,
    /// Éclairement de la lumière la plus forte sur une surface visée.
    pub brightest: f32,
}

/// Travail et part des photons qu'il reçoit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Job {
    pub raw: JobRaw,
    pub share: f32,
}

/// Côté d'une case du premier lancer (m) : un pixel, sans dépasser ce que la table peut contenir.
fn cell_size(scene: &CausticScene, pixel: f32, eye: Vec3, finer: f32) -> f32 {
    let mut size = f32::INFINITY;
    let mut area = 0.0;
    for Job { raw, .. } in &scene.jobs {
        let center = Vec3::from_array(raw.center);
        let own = if raw.aim >= JOB_WATER {
            area += 4.0 * raw.radius * raw.radius;
            0.02
        } else {
            area += (6.0 * raw.radius).powi(2);
            0.02 * raw.radius.min(1.0)
        };
        let near = (eye.distance(center) - raw.radius).max(0.3);
        size = size.min(if pixel > 0.0 { near * pixel } else { own });
    }
    // Une table trop pleine perdrait des photons : au plus un quart des cases.
    let room = f64::from(CELLS) * 0.25;
    (size.clamp(5e-4, 0.05) * finer).max((f64::from(area) / room).sqrt() as f32)
}

impl CausticsRaw {
    /// Unités entières par unité de lumière.
    pub(crate) fn units(&self) -> f32 {
        self.grid[1]
    }
}

/// Côté d'un pixel à un mètre, au milieu de l'image, lu sur la matrice.
pub(crate) fn pixel_size(view_proj: Mat4, eye: Vec3, height: u32) -> f32 {
    let back = view_proj.inverse();
    let at = |y: f32| (back.project_point3(Vec3::new(0.0, y, 0.5)) - eye).normalize_or_zero();
    let half = at(1.0).angle_between(at(-1.0)) * 0.5;
    2.0 * half.tan() / height.max(1) as f32
}

/// Uniforme d'un lancer, et ses photons.
pub(crate) fn launch(scene: &CausticScene, what: &Launch) -> (CausticsRaw, u32) {
    let mut raw = CausticsRaw {
        grid: [1.0, UNITS / scene.brightest.max(1e-6), 0.0, 0.0],
        shift: [0.0; 4],
        counts: [0, scene.waters.len() as u32, 0, CELLS - 1],
        screen: [0; 4],
        view_proj: Mat4::IDENTITY.to_cols_array_2d(),
        inv_view_proj: Mat4::IDENTITY.to_cols_array_2d(),
        camera: [0.0; 4],
        wind: [scene.wind[0], scene.wind[1], 0.0, 0.0],
        origin: scene.origin.extend(scene.time).to_array(),
        window: scene.window,
        waters: bytemuck::Zeroable::zeroed(),
        jobs: bytemuck::Zeroable::zeroed(),
    };
    for (to, from) in raw.waters.iter_mut().zip(&scene.waters) {
        *to = *from;
    }
    let mut most = None;
    let wanted = match *what {
        Launch::World {
            done,
            pixel,
            eye,
            rays,
        } => {
            // Une case plus fine à chaque lancer : le flou disparaît moins vite que le grain ne
            // monte (Hachisuka et Jensen 2009).
            let finer = (1.0 + done as f32 / 64.0).powf(-1.0 / 6.0);
            raw.grid[0] = cell_size(scene, pixel, eye, finer);
            raw.screen[2] = done.wrapping_add(1);
            raw.shift = std::array::from_fn(|k| {
                // Suite de Kronecker : une grille qui ne repasse jamais au même endroit.
                let step = [0.819_172_5, 0.671_043_6, 0.549_700_5, 0.450_260_9][k];
                (f64::from(done + 1) * step).fract() as f32
            });
            rays.clamp(u64::from(LAUNCH.0), u64::from(LAUNCH.1)) as u32
        }
        Launch::Screen {
            photons,
            frame,
            view_proj,
            eye,
            size,
            traced,
            still,
        } => {
            raw.grid[2] = if traced { 2.0 } else { 1.0 };
            let pixel = pixel_size(view_proj, eye, size.1);
            raw.grid[3] = 0.5 * pixel;
            most = (!still).then_some((eye, pixel));
            raw.screen = [size.0, size.1, frame, 0];
            raw.view_proj = view_proj.to_cols_array_2d();
            raw.inv_view_proj = view_proj.inverse().to_cols_array_2d();
            raw.camera = eye.extend(0.0).to_array();
            photons
        }
    };
    let total: f32 = scene.jobs.iter().map(|j| j.share).sum();
    let mut first = 0;
    for (to, job) in raw.jobs.iter_mut().zip(&scene.jobs) {
        let count = (wanted as f32 * job.share / total.max(1e-9)) as u32;
        let count = most.map_or(count, |(eye, pixel)| {
            count.min(enough(&job.raw, eye, pixel))
        });
        let count = count.div_ceil(GROUP).max(8) * GROUP;
        *to = JobRaw {
            first,
            count,
            ..job.raw
        };
        first += count;
        raw.counts[0] += 1;
    }
    raw.counts[2] = first;
    (raw, first)
}

/// Photons par pixel de la tache d'un objet au-delà desquels la moyenne n'y gagne plus rien.
const PER_PIXEL: f32 = 2.0;
/// Rayon de cette tache, en rayons de l'objet.
const PATCH: f32 = 3.0;

/// Photons qui suffisent à un travail : une petite tache à l'écran en demande peu.
fn enough(job: &JobRaw, eye: Vec3, pixel: f32) -> u32 {
    if job.aim >= JOB_WATER {
        return u32::MAX;
    }
    let near = (eye.distance(Vec3::from_array(job.center)) - job.radius).max(0.1);
    let wide = PATCH * job.radius / (near * pixel.max(1e-6));
    (PER_PIXEL * std::f32::consts::PI * wide * wide) as u32
}

/// Lissage du fond, en écarts entre deux photons voisins.
const SPREAD: f32 = 0.75;

/// Lignes `Screen.pools` d'un lancer à l'écran : le lissage suit l'écart entre les photons du soleil.
pub(crate) fn pools(scene: &CausticScene, what: &Launch) -> [[f32; 4]; 2 * MOST_WATERS] {
    let mut rows = [[0.0; 4]; 2 * MOST_WATERS];
    let (raw, _) = launch(scene, what);
    let pixel = 2.0 * raw.grid[3];
    for job in &raw.jobs[..raw.counts[0] as usize] {
        let rank = job.aim.wrapping_sub(JOB_WATER) as usize;
        let Some(w) = scene.waters.get(rank).filter(|w| w.size[3] < 0.5) else {
            continue;
        };
        // `radius` : demi-diagonale du rectangle éclairé.
        let area = (2.0 * job.radius * job.radius).min(w.size[0] * w.size[2]);
        let apart = (area / job.count.max(1) as f32).sqrt();
        let known = rows[2 * rank][3];
        let wide = SPREAD * apart;
        if known > 0.0 && known <= wide {
            continue;
        }
        rows[2 * rank] = [w.center[0], w.center[1], w.center[2], wide];
        rows[2 * rank + 1] = [w.size[0], w.size[1], w.size[2], pixel];
    }
    rows
}

/// Groupes de calcul d'un lancer.
pub(crate) fn groups(photons: u32) -> u32 {
    photons.div_ceil(GROUP).min(65_535)
}

/// Une fonction de `source`, avec son texte exact : les photons lisent les mêmes vagues que l'eau
/// dessinée.
fn function<'a>(source: &'a str, name: &str) -> &'a str {
    let Some(start) = source.find(&format!("fn {name}(")) else {
        return "";
    };
    let end = source[start..]
        .find("\n}")
        .map_or(source.len(), |e| start + e + 2);
    &source[start..end]
}

/// Morceau de `trace.wgsl` qui lit les photons et connaît l'eau, avec leur lancer si `throws`.
pub(crate) fn trace_part(throws: bool) -> String {
    let common = include_str!("../nature/common.wgsl");
    let liquid = include_str!("../nature/liquid.wgsl");
    let waves = [
        function(common, "hash31"),
        function(common, "noise3_from"),
        function(common, "fbm_from"),
        function(liquid, "gerstner"),
        function(liquid, "rippled"),
    ]
    .join("\n\n");
    let mut out = include_str!("water.wgsl").replacen("//#waves", &waves, 1);
    out.push_str(if throws {
        include_str!("photons.wgsl")
    } else {
        include_str!("grid.wgsl")
    });
    out
}

/// Fonctions vides des programmes sans photons.
pub(crate) const NO_PHOTONS: &str = include_str!("none.wgsl");
/// Ombre de l'eau et des cuves sur la lumière qui passe tout droit.
pub(crate) const SHADE_WGSL: &str = include_str!("shade.wgsl");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uniforms_have_wgsl_sizes() {
        assert_eq!(std::mem::size_of::<WaterRaw>(), 64);
        assert_eq!(std::mem::size_of::<JobRaw>(), 32);
        assert_eq!(
            std::mem::size_of::<CausticsRaw>(),
            4 * 16 + 2 * 64 + 4 * 16 + MOST_WATERS * 64 + MOST_JOBS * 32
        );
        let source = include_str!("water.wgsl");
        for line in [
            format!("MOST_WATERS: u32 = {MOST_WATERS}u"),
            format!("MOST_JOBS: u32 = {MOST_JOBS}u"),
            format!("CELL_WORDS: u32 = {CELL_WORDS}u"),
        ] {
            assert!(source.contains(&line), "{line}");
        }
    }

    #[test]
    fn waves_come_from_the_drawn_water() {
        let part = trace_part(false);
        for name in ["hash31", "noise3_from", "fbm_from", "gerstner", "rippled"] {
            assert!(part.contains(&format!("fn {name}(")), "{name}");
        }
    }

    #[test]
    fn every_job_gets_photons() {
        let job = |share, aim| Job {
            raw: JobRaw {
                center: [0.0, 1.0, 0.0],
                radius: 0.1,
                aim,
                light: 0,
                first: 0,
                count: 0,
            },
            share,
        };
        let scene = CausticScene {
            jobs: vec![job(1.0, 3), job(1e-6, 4)],
            waters: Vec::new(),
            window: [0.0; 4],
            wind: [0.0; 2],
            origin: Vec3::ZERO,
            time: 0.0,
            brightest: 3.0,
        };
        let (raw, photons) = launch(
            &scene,
            &Launch::World {
                done: 0,
                pixel: 0.001,
                eye: Vec3::ZERO,
                rays: 1,
            },
        );
        assert_eq!(raw.counts[0], 2);
        assert_eq!(raw.jobs[1].first, raw.jobs[0].count);
        assert_eq!(photons, raw.jobs[0].count + raw.jobs[1].count);
        assert!(raw.jobs[1].count >= 512 && raw.jobs[0].count >= LAUNCH.0);
    }

    #[test]
    fn a_small_patch_asks_for_few_photons() {
        let job = |aim| JobRaw {
            center: [0.0; 3],
            radius: 0.06,
            aim,
            light: 0,
            first: 0,
            count: 0,
        };
        let at = |far: f32| enough(&job(1), Vec3::Z * far, 0.001);
        // De près, tous les photons d'un préréglage restent utiles.
        assert!(at(0.6) > 1 << 18, "{}", at(0.6));
        assert!((10_000..40_000).contains(&at(4.0)), "{}", at(4.0));
        assert_eq!(enough(&job(JOB_WATER), Vec3::Z * 50.0, 0.001), u32::MAX);
    }
}
