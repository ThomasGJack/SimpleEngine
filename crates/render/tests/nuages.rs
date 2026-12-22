//! Validation phase 159 : le ciel vivant à l'image.
//! `SE_SHOT_DIR=dossier` enregistre les images.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use glam::{Mat4, Vec3};
use se_ecs::{CloudCover, Environment, LivingSky, WeatherSystem, WeatherSystemKind};
use se_render::{
    Camera3d, Frame3d, ImageData, MaterialOverride, ModelData, ModelInstance, OffscreenRenderer,
    PostSettings, Quality, Sky,
};

#[path = "../../client/src/living_view.rs"]
mod living_view;
use living_view::{LivingView, glow_at};
use se_sky::SkyNow;

const W: u32 = 480;
const H: u32 = 270;

fn save(name: &str, image: &ImageData) {
    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            PathBuf::from(dir).join(format!("{name}.png")),
            image.to_png().unwrap(),
        )
        .unwrap();
    }
}

fn cover(cumulus: f32, stratus: f32, cirrus: f32, rain: f32) -> CloudCover {
    CloudCover {
        cumulus,
        stratus,
        cirrus,
        rain,
    }
}

/// Ciel vu depuis `eye` vers `look`, soleil dans la direction `sun`.
fn shot(
    r: &mut OffscreenRenderer,
    living: &LivingSky,
    (eye, look): (Vec3, Vec3),
    sun: Vec3,
    fov: f32,
) -> ImageData {
    let env = Environment {
        wind: [6.0, 0.0],
        ..Environment::default()
    };
    let clouds = LivingView::default().scene(living, &env, eye, false);
    let sky = Sky {
        sun_direction: -sun.normalize(),
        cloud_cover: 0.2,
        fog_density: 0.0,
        living: true,
        glow: glow_at(&clouds.flashes, eye),
        ..Sky::default()
    };
    let mut camera = Camera3d::look_at(eye, eye + look);
    camera.fov_y = fov.to_radians();
    (camera.near, camera.far) = (1.0, 60_000.0);
    let plane = r.load_model(&ModelData::cube(1.0, [1.0; 4])).unwrap();
    let mut ground = ModelInstance::new(
        plane,
        Mat4::from_translation(Vec3::new(eye.x, -0.5, eye.z))
            * Mat4::from_scale(Vec3::new(40_000.0, 1.0, 40_000.0)),
    );
    ground.material = Some(MaterialOverride {
        base_color: [0.2, 0.26, 0.12, 1.0],
        roughness: 0.95,
        ..MaterialOverride::default()
    });
    let ground = [ground];
    let frame = Frame3d {
        light: sky.light(),
        sky: Some(sky),
        clouds: Some(&clouds),
        post: PostSettings::preset(Quality::Medium),
        ..Frame3d::new(camera, if eye.y > 100.0 { &ground } else { &[] })
    };
    r.render_3d(&frame).unwrap()
}

#[test]
#[ignore = "images à regarder, pas de vérification"]
fn gallery() {
    let mut r = OffscreenRenderer::new(W, H).unwrap();
    let ground = Vec3::new(0.0, 2.0, 0.0);
    let noon = Vec3::new(0.5, 0.75, 0.3);
    let still = |c: CloudCover| {
        let mut sky = LivingSky {
            cover: Some(c),
            ..LivingSky::default()
        };
        let env = Environment::default();
        sky.advance(1.0, &env);
        sky
    };
    let want = std::env::var("SE_ONLY").unwrap_or_default();
    let mut make = |name: &str, sky: &LivingSky, view: (Vec3, Vec3), sun: Vec3, fov: f32| {
        if name.contains(&want) {
            let t = std::time::Instant::now();
            save(name, &shot(&mut r, sky, view, sun, fov));
            println!("{name} : {:.1} s", t.elapsed().as_secs_f32());
        }
    };
    let up = |x: f32, y: f32, z: f32| (ground, Vec3::new(x, y, z));
    make(
        "cumulus",
        &still(cover(0.35, 0.0, 0.0, 0.0)),
        up(0.0, 0.3, -1.0),
        noon,
        60.0,
    );
    make(
        "stratus",
        &still(cover(0.0, 0.9, 0.0, 0.0)),
        up(0.0, 0.3, -1.0),
        noon,
        60.0,
    );
    make(
        "cirrus",
        &still(cover(0.0, 0.0, 0.7, 0.0)),
        up(0.5, 0.75, 0.3),
        noon,
        70.0,
    );
    let high = (Vec3::new(0.0, 2600.0, 0.0), Vec3::new(0.0, -0.4, -1.0));
    make(
        "dessus",
        &still(cover(0.3, 0.0, 0.0, 0.0)),
        high,
        noon,
        60.0,
    );
    let mut storm = still(cover(0.08, 0.0, 0.0, 0.0));
    storm.add(WeatherSystem {
        velocity: Some([0.0, 0.0]),
        life: 0.0,
        ..WeatherSystem::of_kind(WeatherSystemKind::Storm, [0.0, -17000.0])
    });
    storm.advance(1500.0, &Environment::default());
    make(
        "orage",
        &storm,
        up(0.0, 0.25, -1.0),
        Vec3::new(0.7, 0.4, 0.3),
        65.0,
    );
    make(
        "couchant",
        &still(cover(0.35, 0.0, 0.3, 0.0)),
        up(1.0, 0.25, 0.0),
        Vec3::new(1.0, 0.06, 0.1),
        60.0,
    );
    let env = Environment::default();
    let strike = SkyNow::new(&storm, &env)
        .strikes(storm.clock, storm.clock + 600.0)
        .into_iter()
        .find(|s| s.ground)
        .unwrap();
    let mut night = storm.clone();
    night.advance((strike.at - storm.clock) as f32 + 0.004, &env);
    make(
        "eclair",
        &night,
        up(0.0, 0.25, -1.0),
        Vec3::new(0.7, -0.4, 0.3),
        65.0,
    );
    let pilot = (Vec3::new(0.0, 700.0, -9000.0), Vec3::new(0.0, -0.05, -1.0));
    make("rideau", &storm, pilot, Vec3::new(0.7, 0.4, 0.3), 65.0);
    let mut bow = still(cover(0.1, 0.0, 0.0, 0.0));
    bow.add(WeatherSystem {
        velocity: Some([0.0, 0.0]),
        life: 0.0,
        ..WeatherSystem::of_kind(WeatherSystemKind::Shower, [0.0, -2600.0])
    });
    bow.advance(1500.0, &Environment::default());
    make(
        "arc",
        &bow,
        up(0.0, 0.35, -1.0),
        Vec3::new(0.0, 0.35, 1.0),
        80.0,
    );
}
