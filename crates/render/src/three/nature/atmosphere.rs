//! Le même modèle d'atmosphère que `common.wgsl`, côté CPU : couleur du soleil au sol
//! (coucher orangé), ciel au zénith (lumière ambiante) et à l'horizon (brouillard).

use glam::Vec3;

const EARTH_R: f32 = 6_360_000.0;
const ATMO_R: f32 = 6_420_000.0;
const BETA_R: Vec3 = Vec3::new(5.8e-6, 13.5e-6, 33.1e-6);
const BETA_M: f32 = 21e-6;
const H_R: f32 = 7994.0;
const H_M: f32 = 1200.0;
/// Soleil au-dessus de l'atmosphère, dans l'échelle des lumières du moteur.
pub(super) const SUN_INTENSITY: f32 = 3.4;
/// Le calcul ne suit qu'une diffusion ; les suivantes doublent à peu près la lumière. Le ciel
/// affiché est ainsi celui qui éclaire la scène. Même valeur dans `common.wgsl`.
const SUN_POWER: f32 = 2.0 * SUN_INTENSITY;

fn ray_sphere_exit(ro: Vec3, rd: Vec3, r: f32) -> f32 {
    let b = ro.dot(rd);
    let c = ro.dot(ro) - r * r;
    let h = b * b - c;
    if h < 0.0 { -1.0 } else { -b + h.sqrt() }
}

/// Transmittance de l'atmosphère vers le soleil depuis le sol (RGB, 0 à 1).
#[must_use]
pub fn sun_transmittance(to_sun: Vec3) -> Vec3 {
    let rd = Vec3::new(to_sun.x, to_sun.y.max(0.005), to_sun.z).normalize();
    let ro = Vec3::new(0.0, EARTH_R + 2.0, 0.0);
    let t = ray_sphere_exit(ro, rd, ATMO_R);
    let steps = 16;
    let seg = t / steps as f32;
    let (mut od_r, mut od_m) = (0.0, 0.0);
    for i in 0..steps {
        let p = ro + rd * (seg * (i as f32 + 0.5));
        let h = p.length() - EARTH_R;
        od_r += (-h / H_R).exp() * seg;
        od_m += (-h / H_M).exp() * seg;
    }
    let tau = BETA_R * od_r + Vec3::splat(BETA_M * 1.1 * od_m);
    Vec3::new((-tau.x).exp(), (-tau.y).exp(), (-tau.z).exp())
}

/// Luminance du ciel (HDR) dans la direction `dir`, soleil dans la direction `to_sun`.
#[must_use]
pub fn sky_radiance_cpu(dir: Vec3, to_sun: Vec3) -> Vec3 {
    let rd = Vec3::new(dir.x, dir.y.max(0.002), dir.z).normalize();
    let ro = Vec3::new(0.0, EARTH_R + 2.0, 0.0);
    let t = ray_sphere_exit(ro, rd, ATMO_R);
    let steps = 12;
    let seg = t / steps as f32;
    let (mut sum_r, mut sum_m) = (Vec3::ZERO, Vec3::ZERO);
    let (mut od_r, mut od_m) = (0.0, 0.0);
    let mu = rd.dot(to_sun);
    let phase_r = 3.0 / (16.0 * std::f32::consts::PI) * (1.0 + mu * mu);
    let g: f32 = 0.76;
    let phase_m = 3.0 / (8.0 * std::f32::consts::PI) * ((1.0 - g * g) * (1.0 + mu * mu))
        / ((2.0 + g * g) * (1.0 + g * g - 2.0 * g * mu).powf(1.5));
    for i in 0..steps {
        let p = ro + rd * (seg * (i as f32 + 0.5));
        let h = p.length() - EARTH_R;
        let hr = (-h / H_R).exp() * seg;
        let hm = (-h / H_M).exp() * seg;
        od_r += hr;
        od_m += hm;
        let tl = ray_sphere_exit(p, to_sun, ATMO_R);
        let segl = tl / 4.0;
        let (mut odl_r, mut odl_m) = (0.0, 0.0);
        let mut lit = true;
        for j in 0..4 {
            let pl = p + to_sun * (segl * (j as f32 + 0.5));
            let hl = pl.length() - EARTH_R;
            if hl < 0.0 {
                lit = false;
                break;
            }
            odl_r += (-hl / H_R).exp() * segl;
            odl_m += (-hl / H_M).exp() * segl;
        }
        if lit {
            let tau = BETA_R * (od_r + odl_r) + Vec3::splat(BETA_M * 1.1 * (od_m + odl_m));
            let att = Vec3::new((-tau.x).exp(), (-tau.y).exp(), (-tau.z).exp());
            sum_r += att * hr;
            sum_m += att * hm;
        }
    }
    (sum_r * BETA_R * phase_r + sum_m * BETA_M * phase_m) * SUN_POWER
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noon_sky_is_blue_and_sunset_sun_is_red() {
        let sun = Vec3::new(0.1, 1.0, 0.0).normalize();
        let zenith = sky_radiance_cpu(Vec3::Y, sun);
        assert!(zenith.z > zenith.x, "ciel bleu : {zenith}");
        let low = sun_transmittance(Vec3::new(1.0, 0.02, 0.0).normalize());
        assert!(low.x > low.z * 3.0, "soleil couchant rouge : {low}");
        let high = sun_transmittance(sun);
        assert!(high.min_element() > 0.6, "{high}");
    }
}
