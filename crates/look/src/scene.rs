//! `Environment` → ciel, `Camera3d` → caméra, `DirectionalLight` → soleil.

use glam::{DVec3, Vec3};
use se_ecs::Transform3d;
use se_render::{Camera3d, DirectionalLight, GrassPatch, Sky};

/// Ciel du moteur de rendu à partir de l'`Environment` du monde ; `time` anime nuages,
/// vagues, herbe et pluie.
#[must_use]
pub fn sky_from_environment(env: &se_ecs::Environment, time: f32) -> Sky {
    use se_ecs::Weather;
    let weather = env.weather;
    Sky {
        sun_direction: Vec3::from(env.sun_direction()),
        cloud_cover: weather.cloud_cover(),
        fog_density: weather.fog_density(),
        fog_height: if weather == Weather::Fog { 80.0 } else { 400.0 },
        precipitation: weather.precipitation(),
        rain_rate: 0.0,
        snowing: weather == Weather::Snow,
        snow_cover: env.snow,
        wind: glam::Vec2::from(env.wind),
        foliage_tint: Vec3::from(env.foliage_tint()),
        time,
        lightning: weather == Weather::Storm,
        vacuum: 0.0,
        eclipsed: false,
        planet: None,
        living: false,
        glow: 0.0,
        heavens: Some(crate::heavens::heavens_of(env, time)),
        daylight: 1.0,
    }
}

fn camera_up(transform: &Transform3d, camera: &se_ecs::Camera3d) -> Vec3 {
    let rotation = transform.quat();
    // Une caméra penchée (à bord d'un vaisseau) garde son propre haut ; les autres sont droites.
    if camera.target.is_none() && (rotation * Vec3::X).y.abs() > 1e-4 {
        rotation * Vec3::Y
    } else {
        Vec3::Y
    }
}

/// Caméra du rendu, mesurée depuis `origin`.
#[must_use]
pub fn to_render_camera(
    transform: &Transform3d,
    camera: &se_ecs::Camera3d,
    origin: DVec3,
) -> Camera3d {
    let position = transform.seen_from(origin).translation;
    let target = camera.target.map_or_else(
        || position + transform.forward(),
        |t| (t.as_dvec3() - origin).as_vec3(),
    );
    Camera3d {
        position,
        target,
        up: camera_up(transform, camera),
        fov_y: camera.fov.to_radians(),
        near: camera.near,
        far: camera.far,
        off_axis: None,
    }
}

/// Soleil du moteur de rendu ; l'éclairement en lux passe avant l'intensité.
#[must_use]
pub fn sun(light: &se_ecs::DirectionalLight) -> DirectionalLight {
    DirectionalLight {
        direction: light.direction,
        color: Vec3::from(light.color),
        intensity: light
            .lux
            .map_or(light.intensity, |lux| lux / se_render::LUX_PER_UNIT),
        ambient: Vec3::from(light.ambient),
        shadows: light.shadows,
    }
}

/// Herbe posée en `center` (repère de l'image), à plat : la carte du sol, un fichier des assets,
/// est ajoutée par le client.
#[must_use]
pub fn grass_patch(center: Vec3, grass: &se_ecs::GrassField) -> GrassPatch {
    GrassPatch {
        center,
        area: glam::Vec2::from(grass.area),
        density: grass.density,
        height: grass.height,
        radius: grass.radius,
        color: Vec3::from(grass.color),
        ground: None,
    }
}
