//! Validation phase 106 — Voûte : le même ciel qu'en calcul complet, sans traînée quand la caméra
//! tourne, avance ou que l'heure change. `SE_SHOT_DIR=dossier` enregistre les images.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::sync::Arc;

use glam::{DVec3, Mat4, Quat, Vec2, Vec3};
use se_ecs::{CloudCover, Environment, LivingSky, WeatherSystem, WeatherSystemKind};
use se_render::{
    Camera3d, CloudFlash, CloudScene, FlowMesh, FlowVertex, FlowingSurface, Frame3d, Heavens,
    ImageData, LiquidLook, ModelData, ModelId, ModelInstance, MoonLook, OffscreenRenderer,
    PlanetBelow, PostSettings, Quality, Sky, SkyVault, WaterSurface, fold_normal,
};

#[path = "../../look/src/living.rs"]
mod living_view;
use living_view::{LivingView, weather_at};

const W: u32 = 640;
const H: u32 = 360;
const DT: f32 = 1.0 / 60.0;

fn save(name: &str, image: &ImageData) {
    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        let file = PathBuf::from(dir).join(format!("{name}.png"));
        std::fs::write(file, image.to_png().unwrap()).unwrap();
    }
}

fn renderer(width: u32, height: u32) -> Option<OffscreenRenderer> {
    match OffscreenRenderer::new(width, height) {
        Ok(r) => Some(r),
        Err(e) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
            eprintln!("test GPU ignoré : {e}");
            None
        }
        Err(e) => panic!("{e}"),
    }
}

/// Un ciel et son mouvement.
struct Case {
    name: &'static str,
    /// `None` : ciel simple.
    living: Option<LivingSky>,
    eye: Vec3,
    look: Vec3,
    sun: Vec3,
    /// Vitesses : regard (degrés/s), caméra (m/s), soleil (degrés/s).
    turn: f32,
    speed: Vec3,
    day: f32,
    /// Part de l'air laissée sous soi (phase 170).
    vacuum: f32,
    /// Hauteur des vagues d'un lac qui s'étend jusqu'à l'horizon.
    lake: Option<f32>,
    /// Boule de liquide versé devant l'œil (phase 185).
    poured: bool,
    /// Lune, étoiles (phase 211).
    heavens: Option<Heavens>,
    /// Rangée d'immeubles devant le ciel ; `true` : celui qu'ils cachent n'est pas calculé.
    street: Option<bool>,
}

impl Case {
    fn new(name: &'static str, living: Option<LivingSky>) -> Self {
        Self {
            name,
            living,
            eye: Vec3::new(0.0, 2.0, 0.0),
            look: Vec3::new(0.0, 0.35, -1.0),
            sun: Vec3::new(0.5, 0.75, 0.3),
            turn: 0.0,
            speed: Vec3::ZERO,
            day: 0.0,
            vacuum: 0.0,
            lake: None,
            poured: false,
            heavens: None,
            street: None,
        }
    }
}

fn still(cover: [f32; 4]) -> LivingSky {
    let [cumulus, stratus, cirrus, rain] = cover;
    let mut sky = LivingSky {
        cover: Some(CloudCover {
            cumulus,
            stratus,
            cirrus,
            rain,
        }),
        ..LivingSky::default()
    };
    sky.advance(1.0, &Environment::default());
    sky
}

fn storm() -> LivingSky {
    let mut sky = still([0.08, 0.0, 0.0, 0.0]);
    sky.add(WeatherSystem {
        velocity: Some([0.0, 0.0]),
        life: 0.0,
        ..WeatherSystem::of_kind(WeatherSystemKind::Storm, [0.0, -17000.0])
    });
    sky.advance(1500.0, &Environment::default());
    sky
}

/// Pleine lune devant la caméra, par une nuit claire.
fn moonlit() -> Heavens {
    Heavens {
        moons: [
            Some(MoonLook {
                direction: Vec3::new(0.15, 0.5, -1.0).normalize(),
                radius: 0.03,
                north: Vec3::Y,
                to_sun: Vec3::new(-0.3, -0.2, 1.0).normalize(),
                color: Vec3::ONE,
                lux: 0.25,
                shadow: (Vec3::ZERO, [0.0; 2]),
            }),
            None,
        ],
        measured: true,
        ..Heavens::default()
    }
}

fn cases() -> Vec<Case> {
    let fair = || Some(still([0.35, 0.0, 0.2, 0.0]));
    vec![
        Case::new("simple", None),
        Case {
            turn: 40.0,
            ..Case::new("simple, regard qui tourne", None)
        },
        Case::new("cumulus", fair()),
        Case {
            turn: 40.0,
            ..Case::new("cumulus, regard qui tourne", fair())
        },
        Case {
            day: 1.0,
            sun: Vec3::new(1.0, 0.15, -0.4),
            ..Case::new("cumulus, soir qui tombe", fair())
        },
        Case {
            sun: Vec3::new(0.3, -0.6, 1.0),
            turn: 20.0,
            heavens: Some(Heavens {
                measured: true,
                ..Heavens::default()
            }),
            ..Case::new("nuit étoilée, regard qui tourne", None)
        },
        Case {
            sun: Vec3::new(0.3, -0.6, 1.0),
            turn: 20.0,
            heavens: Some(moonlit()),
            ..Case::new("clair de lune, regard qui tourne", fair())
        },
        Case {
            sun: Vec3::new(0.3, 0.5, -1.0),
            ..Case::new("contre-jour", fair())
        },
        Case {
            sun: Vec3::new(0.7, 0.4, 0.3),
            look: Vec3::new(0.0, 0.25, -1.0),
            ..Case::new("orage", Some(storm()))
        },
        Case {
            eye: Vec3::new(0.0, 2600.0, 0.0),
            look: Vec3::new(0.0, -0.25, -1.0),
            speed: Vec3::new(0.0, 0.0, -150.0),
            ..Case::new("avion au-dessus", fair())
        },
        Case {
            eye: Vec3::new(0.0, 700.0, -6000.0),
            look: Vec3::new(0.0, -0.05, -1.0),
            speed: Vec3::new(0.0, 0.0, -80.0),
            sun: Vec3::new(0.7, 0.4, 0.3),
            ..Case::new("vers la pluie", Some(storm()))
        },
        Case {
            eye: Vec3::new(0.0, 5.0, 0.0),
            look: Vec3::new(0.0, -0.4, -1.0),
            turn: 20.0,
            lake: Some(0.0),
            ..Case::new("lac calme", fair())
        },
        Case {
            eye: Vec3::new(0.0, 5.0, 0.0),
            look: Vec3::new(0.0, -0.4, -1.0),
            turn: 20.0,
            lake: Some(0.25),
            ..Case::new("lac agité", fair())
        },
        Case {
            eye: Vec3::new(0.0, 5.0, 0.0),
            look: Vec3::new(0.0, -0.4, -1.0),
            turn: 20.0,
            lake: Some(0.0),
            ..Case::new("lac, ciel simple", None)
        },
    ]
}

/// Le sol et le moteur de rendu, communs à toutes les images.
struct Studio {
    r: OffscreenRenderer,
    cube: ModelId,
}

/// Une image de la suite.
#[derive(Clone, Copy)]
struct Shot {
    /// Rang de l'image, et rang de la première de la suite.
    at: u32,
    first: u32,
    vault: SkyVault,
    flash: bool,
    /// Origine de l'image (phase 113).
    origin: DVec3,
}

impl Shot {
    fn new(at: u32, first: u32, vault: SkyVault) -> Self {
        Self {
            at,
            first,
            vault,
            flash: false,
            origin: DVec3::ZERO,
        }
    }

    /// Même instant, image isolée : le calcul complet.
    fn truth(self) -> Self {
        Self {
            first: self.at,
            ..self
        }
    }
}

impl Studio {
    fn new(mut r: OffscreenRenderer) -> Self {
        let cube = r
            .load_model(&ModelData::cube(1.0, [0.2, 0.26, 0.12, 1.0]))
            .unwrap();
        Self { r, cube }
    }

    fn frame(&mut self, case: &Case, shot: Shot, view: &mut LivingView) -> ImageData {
        let env = Environment::default();
        let time = shot.at as f32 * DT;
        let angle = (case.turn * time).to_radians();
        let look = Mat4::from_rotation_y(angle).transform_vector3(case.look);
        let world = (case.eye + case.speed * time).as_dvec3();
        let eye = (world - shot.origin).as_vec3();
        let axis = case.sun.cross(Vec3::Y).normalize();
        let sun = Mat4::from_axis_angle(axis, -(case.day * time).to_radians())
            .transform_vector3(case.sun);
        let mut sky = Sky {
            sun_direction: -sun.normalize(),
            cloud_cover: 0.45,
            fog_density: 0.0,
            time: 100.0 + time,
            vacuum: case.vacuum,
            heavens: case.heavens,
            planet: (case.vacuum > 0.0).then(|| PlanetBelow {
                center: Vec3::new(0.0, -6_360.0 - world.y as f32 / 1_000.0, 0.0),
                radius: 6_360.0,
                turn: Quat::IDENTITY,
                altitude: world.y as f32 / 1_000.0,
                air: 8.0,
                alive: true,
            }),
            ..Sky::default()
        };
        let clouds: Option<CloudScene> = case.living.clone().map(|mut living| {
            living.advance(time, &env);
            let mut clouds = view.scene(&living, &env, (world, shot.origin), shot.at > shot.first);
            weather_at(&mut sky, (&living, &env), &clouds, (eye, shot.origin));
            clouds.flashes = if shot.flash {
                vec![CloudFlash {
                    position: Vec3::new(0.0, 1800.0, -2500.0) - shot.origin.as_vec3(),
                    power: 4.0,
                    foot: None,
                    seed: 0.4,
                }]
            } else {
                Vec::new()
            };
            clouds
        });
        let mut camera = Camera3d::look_at(eye, eye + look);
        camera.fov_y = 60f32.to_radians();
        (camera.near, camera.far) = (1.0, 60_000.0);
        let ground = [ModelInstance::new(
            self.cube,
            Mat4::from_translation(Vec3::new(eye.x, -0.5, eye.z))
                * Mat4::from_scale(Vec3::new(40_000.0, 1.0, 40_000.0)),
        )];
        // Des immeubles de 12 m tous les 20 m, à 25 m de l'œil : la moitié du ciel passe entre eux.
        let street: Vec<_> = (-20..=20)
            .map(|k| {
                let place = Vec3::new(k as f32 * 20.0, 30.0, -25.0);
                ModelInstance::new(
                    self.cube,
                    Mat4::from_translation(place) * Mat4::from_scale(Vec3::new(12.0, 80.0, 4.0)),
                )
            })
            .collect();
        let objects: &[_] = match case.street {
            Some(_) => &street,
            None if eye.y > 100.0 => &ground,
            None => &[],
        };
        let mut post = PostSettings {
            sky: shot.vault,
            ..PostSettings::off()
        };
        post.culling.depth_first = case.street.unwrap_or(post.culling.depth_first);
        let mut water: Vec<_> = (case.lake.iter())
            .map(|&wave_height| WaterSurface {
                center: Vec3::new(eye.x, -shot.origin.y as f32, eye.z),
                size: Vec2::splat(20_000.0),
                river: false,
                wave_height,
                flow: Vec2::ZERO,
                depth: 30.0,
                ice: 0.0,
                look: LiquidLook::painted(Vec3::new(0.02, 0.05, 0.06)),
                wakes: None,
                flowing: None,
                sea: None,
            })
            .collect();
        if case.poured {
            water.push(ball(eye + look.normalize() * 3.0));
        }
        let frame = Frame3d {
            water: &water,
            origin: shot.origin,
            light: sky.light(),
            sky: Some(sky),
            clouds: clouds.as_ref(),
            continuous: shot.at > shot.first,
            time: sky.time,
            post,
            ..Frame3d::new(camera, objects)
        };
        self.r.render_3d(&frame).unwrap()
    }

    /// Dernière image d'une suite, de `first` à `last`, et temps GPU médian de son ciel (ms).
    fn sequence(
        &mut self,
        case: &Case,
        first: u32,
        last: u32,
        vault: SkyVault,
    ) -> (ImageData, f32) {
        let mut view = LivingView::default();
        let mut times = Vec::new();
        let mut image = None;
        for at in first..=last {
            image = Some(self.frame(case, Shot::new(at, first, vault), &mut view));
            if at > first + 6 {
                times.push(self.sky_ms());
            }
        }
        times.sort_by(f32::total_cmp);
        (
            image.unwrap(),
            times.get(times.len() / 2).copied().unwrap_or(0.0),
        )
    }

    fn sky_ms(&mut self) -> f32 {
        let passes = &self.r.renderer_3d().unwrap().profile().passes;
        let of_sky = |name: &str| {
            ["ciel", "nuages", "brouillard", "liquides"]
                .iter()
                .any(|n| name.contains(n))
        };
        passes
            .iter()
            .filter(|p| of_sky(&p.name))
            .map(|p| p.ms)
            .sum()
    }

    /// Calcul complet de l'image `at`.
    fn truth(&mut self, case: &Case, at: u32) -> ImageData {
        let shot = Shot::new(at, at, plain());
        self.frame(case, shot, &mut LivingView::default())
    }
}

/// Boule de liquide versé d'un mètre de rayon : elle reflète tout le ciel d'un coup.
fn ball(center: Vec3) -> WaterSurface {
    let (rings, around) = (24_u16, 48_u16);
    let mut mesh = FlowMesh::default();
    for i in 0..=rings {
        let tilt = std::f32::consts::PI * f32::from(i) / f32::from(rings);
        for k in 0..=around {
            let turn = std::f32::consts::TAU * f32::from(k) / f32::from(around);
            let n = Vec3::new(tilt.sin() * turn.cos(), tilt.cos(), tilt.sin() * turn.sin());
            mesh.vertices.push(FlowVertex {
                position: (center + n).to_array(),
                slope: fold_normal(n),
                depth: 2.0,
                ..FlowVertex::default()
            });
            if i < rings && k < around {
                let (a, b) = (i * (around + 1) + k, (i + 1) * (around + 1) + k);
                mesh.indices.extend([a, a + 1, b, a + 1, b + 1, b]);
            }
        }
    }
    WaterSurface {
        center,
        size: Vec2::ONE,
        river: false,
        wave_height: 0.0,
        flow: Vec2::ZERO,
        depth: 1.0,
        ice: 0.0,
        look: LiquidLook::painted(Vec3::new(0.02, 0.05, 0.06)),
        wakes: None,
        flowing: Some(FlowingSurface {
            drops: true,
            meshes: vec![Arc::new(mesh)],
            lag: 0.0,
            foams: false,
        }),
        sea: None,
    }
}

/// Réglage de base sans les rebonds : une image isolée, à laquelle ces tests comparent, n'en a pas.
fn plain() -> SkyVault {
    SkyVault {
        bounces: 0,
        ..SkyVault::default()
    }
}

const OFF: SkyVault = SkyVault {
    enabled: false,
    resolution: 1,
    refresh: 1,
    bounces: 0,
};

/// Écart moyen, et écart que dépasse un pixel sur mille, en niveaux (0 à 255).
fn gap(a: &ImageData, b: &ImageData) -> (f32, f32) {
    let mut worst: Vec<f32> = a
        .rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba().as_chunks::<4>().0)
        .map(|(a, b)| {
            (0..3)
                .map(|c| (f32::from(a[c]) - f32::from(b[c])).abs())
                .sum::<f32>()
                / 3.0
        })
        .collect();
    let mean = worst.iter().sum::<f32>() / worst.len() as f32;
    worst.sort_by(f32::total_cmp);
    (mean, worst[worst.len() * 999 / 1000])
}

/// Le ciel repris d'une image à l'autre ressemble autant au calcul complet que l'image d'avant la
/// phase 106, même quand la caméra tourne ou avance.
#[test]
fn the_sky_looks_the_same_while_moving() {
    let Some(r) = renderer(W, H) else { return };
    let mut studio = Studio::new(r);
    for name in [
        "simple, regard qui tourne",
        "cumulus, regard qui tourne",
        "avion au-dessus",
        "nuit étoilée, regard qui tourne",
        "clair de lune, regard qui tourne",
    ] {
        let case = cases().into_iter().find(|c| c.name == name).unwrap();
        let truth = studio.truth(&case, 20);
        save(&format!("{name}, référence"), &truth);
        let before = gap(&truth, &studio.sequence(&case, 18, 20, OFF).0);
        for quality in [Quality::Low, Quality::Medium] {
            let vault = SkyVault {
                bounces: 0,
                ..PostSettings::preset(quality).sky
            };
            let image = studio.sequence(&case, 0, 20, vault).0;
            save(&format!("{name}, {quality:?}"), &image);
            let after = gap(&truth, &image);
            println!("{name}, {quality:?} : avant {before:?}, après {after:?}");
            assert!(
                after.0 < before.0.max(1.2) * 1.15,
                "{name} : {before:?} {after:?}"
            );
            assert!(
                after.1 < before.1.max(50.0) * 1.1,
                "{name} : {before:?} {after:?}"
            );
        }
    }
}

/// Le ciel caché par le décor n'est pas calculé, et celui qui se découvre est juste aussitôt, que la
/// caméra tourne ou passe vite devant des immeubles proches.
#[test]
fn hidden_sky_comes_back_right() {
    let Some(r) = renderer(W, H) else { return };
    let mut studio = Studio::new(r);
    let street = |turn, speed, hides| Case {
        turn,
        speed: Vec3::new(speed, 0.0, 0.0),
        street: Some(hides),
        ..Case::new("rue", Some(still([0.35, 0.0, 0.2, 0.0])))
    };
    for (turn, speed) in [(0.0, 0.0), (40.0, 0.0), (0.0, 30.0)] {
        for quality in [Quality::Low, Quality::High] {
            let vault = SkyVault {
                bounces: 0,
                ..PostSettings::preset(quality).sky
            };
            let truth = studio.truth(&street(turn, speed, true), 20);
            let (all, before) = studio.sequence(&street(turn, speed, false), 0, 20, vault);
            let (seen, after) = studio.sequence(&street(turn, speed, true), 0, 20, vault);
            let name = format!("rue, {turn}° et {speed} m par seconde, {quality:?}");
            save(&format!("{name}, tout"), &all);
            save(&format!("{name}, caché"), &seen);
            let (full, short, apart) = (gap(&truth, &all), gap(&truth, &seen), gap(&all, &seen));
            println!(
                "{name} : {before} puis {after} ms, écart au calcul complet {full:?} puis \
                 {short:?}, entre les deux {apart:?}"
            );
            assert!(
                short.0 < full.0 * 1.05 + 0.02,
                "{name} : {full:?} {short:?}"
            );
            assert!(short.1 < full.1 * 1.1 + 2.0, "{name} : {full:?} {short:?}");
        }
    }
}

/// De même pour le ciel que reflète un lac, entre des immeubles qui le cachent en partie.
#[test]
fn hidden_water_keeps_its_reflection_right() {
    let Some(r) = renderer(W / 2, H / 2) else {
        return;
    };
    let mut studio = Studio::new(r);
    for (height, turn, speed) in [(0.0, 0.0, 0.0), (0.25, 20.0, 0.0), (0.0, 0.0, 30.0)] {
        let street = |hides| Case {
            eye: Vec3::new(0.0, 5.0, 0.0),
            look: Vec3::new(0.0, -0.3, -1.0),
            turn,
            speed: Vec3::new(speed, 0.0, 0.0),
            lake: Some(height),
            street: Some(hides),
            ..Case::new("rue au bord du lac", Some(still([0.35, 0.0, 0.2, 0.0])))
        };
        let vault = SkyVault {
            bounces: 0,
            ..PostSettings::preset(Quality::High).sky
        };
        let truth = studio.truth(&street(true), 20);
        let (all, before) = studio.sequence(&street(false), 0, 20, vault);
        let (seen, after) = studio.sequence(&street(true), 0, 20, vault);
        let name = format!("lac, vagues {height}, {turn}° et {speed} m par seconde");
        save(&format!("{name}, tout"), &all);
        save(&format!("{name}, caché"), &seen);
        let (full, short, apart) = (gap(&truth, &all), gap(&truth, &seen), gap(&all, &seen));
        println!(
            "{name} : {before} puis {after} ms, écart au calcul complet {full:?} puis {short:?}, \
             entre les deux {apart:?}"
        );
        assert!(
            short.0 < full.0 * 1.05 + 0.02,
            "{name} : {full:?} {short:?}"
        );
        assert!(short.1 < full.1 * 1.1 + 2.0, "{name} : {full:?} {short:?}");
    }
}

/// L'eau reflète la couche des reflets comme elle reflétait le ciel entier. Celui-ci y est calculé
/// à gros pas : l'écart compte aussi ses erreurs à lui (voir `docs/lumiere.md`).
#[test]
fn a_lake_reflects_the_same_sky() {
    let Some(r) = renderer(W / 2, H / 2) else {
        return;
    };
    let mut studio = Studio::new(r);
    for case in cases().iter().filter(|c| c.lake.is_some()) {
        let truth = studio.truth(case, 12);
        let (image, _) = studio.sequence(case, 0, 12, plain());
        let now = gap(&truth, &image);
        println!("{} : {now:?}", case.name);
        assert!(now.0 < 5.0, "{} : {now:?}", case.name);
        // Une autre part du ciel est bien plus loin.
        let other = Case {
            eye: case.eye,
            look: Vec3::new(1.0, -0.4, 0.0),
            lake: case.lake,
            ..Case::new("ailleurs", case.living.clone())
        };
        let far = gap(&studio.truth(&other, 12), &image);
        assert!(now.0 < far.0 * 0.5, "{} : {now:?} {far:?}", case.name);
    }
}

/// Un liquide versé reflète de tous les côtés le ciel du calcul complet (phase 185). Même marge que
/// pour un lac : le ciel vu à travers la boule est lui aussi repris d'une image à l'autre.
#[test]
fn a_poured_liquid_reflects_the_same_sky() {
    let Some(r) = renderer(W / 2, H / 2) else {
        return;
    };
    let mut studio = Studio::new(r);
    for name in ["simple, regard qui tourne", "cumulus, regard qui tourne"] {
        let mut case = cases().into_iter().find(|c| c.name == name).unwrap();
        let bare = studio.truth(&case, 40);
        case.poured = true;
        let truth = studio.truth(&case, 40);
        // Assez d'images pour que toutes les bandes aient été refaites.
        let (image, _) = studio.sequence(&case, 0, 40, plain());
        save(&format!("{name}, versé, référence"), &truth);
        save(&format!("{name}, versé"), &image);
        let now = inside(&bare, &truth, &image);
        println!("{name} : {now:?}");
        assert!(
            now.0 < 5.0 && now.1 < now.0.max(1.0) * 20.0,
            "{name} : {now:?}"
        );
    }
}

/// [`gap`] entre `a` et `b`, sur les seuls pixels que la boule change par rapport à `bare`.
fn inside(bare: &ImageData, a: &ImageData, b: &ImageData) -> (f32, f32) {
    let far = |a: &[u8; 4], b: &[u8; 4]| {
        (0..3)
            .map(|c| (f32::from(a[c]) - f32::from(b[c])).abs())
            .sum::<f32>()
            / 3.0
    };
    let pixels = |i: &ImageData| i.rgba().as_chunks::<4>().0.to_vec();
    let mut worst: Vec<f32> = (pixels(bare).iter())
        .zip(pixels(a).iter().zip(&pixels(b)))
        .filter(|(bare, (a, _))| far(bare, a) > 4.0)
        .map(|(_, (a, b))| far(a, b))
        .collect();
    assert!(worst.len() > 1000, "boule absente : {} pixels", worst.len());
    worst.sort_by(f32::total_cmp);
    let mean = worst.iter().sum::<f32>() / worst.len() as f32;
    (mean, worst[worst.len() * 99 / 100])
}

/// Un éclair se voit dès son image, et ne laisse rien après lui.
#[test]
fn a_flash_leaves_no_trail() {
    let Some(r) = renderer(W / 2, H / 2) else {
        return;
    };
    let mut studio = Studio::new(r);
    let case = Case::new("éclair", Some(still([0.6, 0.0, 0.0, 0.0])));
    let mut view = LivingView::default();
    let mut shown = Vec::new();
    for at in 0..12 {
        let shot = Shot {
            flash: (8..10).contains(&at),
            ..Shot::new(at, 0, plain())
        };
        let image = studio.frame(&case, shot, &mut view);
        if at >= 7 {
            shown.push((shot, image));
        }
    }
    let calm = gap(
        &studio.frame(&case, shown[0].0.truth(), &mut LivingView::default()),
        &shown[0].1,
    );
    let lit = gap(&shown[0].1, &shown[1].1);
    println!("éclair : {lit:?}");
    assert!(lit.0 > 3.0, "éclair invisible : {lit:?}");
    for (shot, image) in &shown[1..] {
        let truth = studio.frame(&case, shot.truth(), &mut LivingView::default());
        let now = gap(&truth, image);
        println!(
            "image {}, éclair {} : {now:?}, au calme {calm:?}",
            shot.at, shot.flash
        );
        assert!(now.0 < calm.0 * 1.3 + 0.3, "{} : {now:?} {calm:?}", shot.at);
    }
}

/// Caméra qui tourne et lac : l'éclair se voit aussi bien qu'en calcul complet, dans le ciel et
/// dans l'eau.
#[test]
fn a_flash_is_right_while_turning_and_in_the_water() {
    let Some(r) = renderer(W / 2, H / 2) else {
        return;
    };
    let mut studio = Studio::new(r);
    let living = || Some(still([0.6, 0.0, 0.0, 0.0]));
    let sky = Case {
        turn: 40.0,
        ..Case::new("éclair, regard qui tourne", living())
    };
    let lake = Case {
        eye: Vec3::new(0.0, 5.0, 0.0),
        look: Vec3::new(0.0, -0.2, -1.0),
        lake: Some(0.0),
        ..Case::new("éclair sur un lac", living())
    };
    for case in [sky, lake] {
        let mut view = LivingView::default();
        let mut gaps = Vec::new();
        for at in 0..12 {
            let shot = Shot {
                flash: at >= 8,
                ..Shot::new(at, 0, plain())
            };
            let image = studio.frame(&case, shot, &mut view);
            if at == 7 || at == 11 {
                let truth = studio.frame(&case, shot.truth(), &mut LivingView::default());
                gaps.push(gap(&truth, &image));
                save(&format!("{} {at}", case.name), &image);
                save(&format!("{} {at} complet", case.name), &truth);
            }
        }
        println!("{} : calme {:?}, éclair {:?}", case.name, gaps[0], gaps[1]);
        assert!(
            gaps[1].0 < gaps[0].0 * 1.3 + 0.5,
            "{} : {gaps:?}",
            case.name
        );
    }
}

/// La nuit, l'éclair éclaire le sol dès son image et n'y laisse rien. Une pièce fermée reste noire.
#[test]
fn a_flash_lights_the_ground_but_not_a_closed_room() {
    let Some(r) = renderer(W / 4, H / 4) else {
        return;
    };
    let mut studio = Studio::new(r);
    let block = |center: [f32; 3], size: [f32; 3]| {
        let place = Mat4::from_translation(Vec3::from(center)) * Mat4::from_scale(size.into());
        ModelInstance::new(studio.cube, place)
    };
    let ground = block([0.0, -0.5, 0.0], [60.0, 1.0, 60.0]);
    let room = vec![
        ground,
        block([0.0, 4.5, 0.0], [10.0, 1.0, 10.0]),
        block([4.5, 2.0, 0.0], [1.0, 4.0, 10.0]),
        block([-4.5, 2.0, 0.0], [1.0, 4.0, 10.0]),
        block([0.0, 2.0, 4.5], [10.0, 4.0, 1.0]),
        block([0.0, 2.0, -4.5], [10.0, 4.0, 1.0]),
    ];
    let mut camera = Camera3d::look_at(Vec3::new(0.0, 2.0, 2.0), Vec3::new(0.0, 0.0, -1.0));
    camera.fov_y = 50f32.to_radians();
    let mut light_of = |instances: &[ModelInstance]| {
        let mut shown = Vec::new();
        for at in 0..44 {
            let sky = Sky {
                sun_direction: Vec3::new(0.5, 0.8, 0.2).normalize(),
                fog_density: 0.0,
                living: true,
                glow: if at == 41 { 1.0 } else { 0.0 },
                time: at as f32 * DT,
                ..Sky::default()
            };
            let frame = Frame3d {
                light: sky.light(),
                time: sky.time,
                sky: Some(sky),
                continuous: at > 0,
                post: PostSettings {
                    exposure: PostSettings::off().exposure,
                    sky: SkyVault {
                        bounces: 0,
                        ..SkyVault::default()
                    },
                    ..PostSettings::preset(Quality::Medium)
                },
                ..Frame3d::new(camera, instances)
            };
            let image = studio.r.render_3d(&frame).unwrap();
            let sum: u64 = image.rgba().iter().map(|&c| u64::from(c)).sum();
            shown.push(sum as f32 / image.rgba().len() as f32);
            if at == 41 {
                save(&format!("éclair au sol {}", instances.len()), &image);
            }
        }
        [shown[40], shown[41], shown[43]]
    };
    let outside = light_of(&[ground]);
    let inside = light_of(&room);
    println!("avant, pendant, après : dehors {outside:?}, pièce {inside:?}");
    assert!(outside[1] > outside[0] + 20.0, "sol noir : {outside:?}");
    assert!((outside[2] - outside[0]).abs() < 1.0, "{outside:?}");
    assert!(inside[1] < inside[0] + 2.0, "pièce éclairée : {inside:?}");
}

/// L'image ne ralentit pas pendant un éclair : le ciel n'est pas recalculé en entier.
#[test]
fn a_flash_costs_little() {
    let Some(r) = renderer(W, H) else { return };
    let mut studio = Studio::new(r);
    let case = Case::new("éclair", Some(still([0.6, 0.0, 0.0, 0.0])));
    let mut view = LivingView::default();
    let (mut calm, mut lit) = (Vec::new(), Vec::new());
    for at in 0..24 {
        let shot = Shot {
            flash: at >= 14,
            ..Shot::new(at, 0, plain())
        };
        studio.frame(&case, shot, &mut view);
        // Les temps du GPU arrivent quelques images plus tard.
        match at {
            6..=13 => calm.push(studio.sky_ms()),
            18.. => lit.push(studio.sky_ms()),
            _ => {}
        }
    }
    let median = |times: &mut Vec<f32>| {
        times.sort_by(f32::total_cmp);
        times[times.len() / 2]
    };
    let (calm, lit) = (median(&mut calm), median(&mut lit));
    println!("ciel : {calm:.2} ms au calme, {lit:.2} ms pendant un éclair");
    assert!(lit < calm * 2.5, "{calm} ms puis {lit} ms");
}

/// Les rebonds corrigent la lumière sans à-coup, même quand la caméra avance assez vite pour que
/// leur carte soit redressée plusieurs fois.
#[test]
fn bounces_change_the_light_without_a_jump() {
    let Some(r) = renderer(W / 4, H / 4) else {
        return;
    };
    let mut studio = Studio::new(r);
    let case = Case {
        speed: Vec3::new(400.0, 0.0, 0.0),
        ..Case::new("rebonds en vol", Some(still([0.5, 0.0, 0.0, 0.0])))
    };
    let mut run = |vault: SkyVault| {
        let mut view = LivingView::default();
        (0..48)
            .map(|at| studio.frame(&case, Shot::new(at, 0, vault), &mut view))
            .collect::<Vec<_>>()
    };
    let without = run(plain());
    let with = run(SkyVault {
        bounces: SkyVault::MOST_BOUNCES,
        ..plain()
    });
    // Les premières images découvrent le ciel.
    let jump = |images: &[ImageData]| {
        (images[8..].windows(2))
            .map(|two| gap(&two[0], &two[1]).0)
            .fold(0.0, f32::max)
    };
    let (before, after) = (jump(&without), jump(&with));
    let change = gap(&without[47], &with[47]);
    println!("d'une image à la suivante : {before:.2} sans, {after:.2} avec ; effet {change:?}");
    assert!(change.0 > 0.5, "aucun effet : {change:?}");
    assert!(after < before * 1.15 + 0.2, "{before} puis {after}");
}

/// Phase 113 : l'origine de l'image se déplace, les nuages non.
#[test]
fn moving_the_origin_does_not_move_the_clouds() {
    let Some(r) = renderer(W / 2, H / 2) else {
        return;
    };
    let mut studio = Studio::new(r);
    for living in [None, Some(still([0.5, 0.0, 0.0, 0.0]))] {
        let case = Case::new("origine", living);
        let mut run = |origin: DVec3| {
            let mut view = LivingView::default();
            let mut image = None;
            for at in 0..8 {
                let mut shot = Shot::new(at, 0, plain());
                if at >= 6 {
                    shot.origin = origin;
                }
                image = Some(studio.frame(&case, shot, &mut view));
            }
            image.unwrap()
        };
        let still = run(DVec3::ZERO);
        for origin in [
            DVec3::new(2048.0, 0.0, -1024.0),
            DVec3::new(0.0, 1024.0, 0.0),
        ] {
            let gap = gap(&still, &run(origin));
            assert!(gap.0 < 0.5, "{origin} : {gap:?}");
        }
    }
}

/// Phase 170 : un vaisseau qui monte voit la planète et le ciel noir, comme en calcul complet.
#[test]
fn a_climbing_ship_sees_the_same_sky() {
    let Some(r) = renderer(W / 2, H / 2) else {
        return;
    };
    let mut studio = Studio::new(r);
    let climb = [(9_000.0, 0.2), (12_000.0, 0.6), (60_000.0, 1.0)];
    for (altitude, vacuum) in climb {
        for living in [None, Some(still([0.35, 0.0, 0.2, 0.0]))] {
            let kind = if living.is_some() { "vivant" } else { "simple" };
            let case = Case {
                eye: Vec3::new(0.0, altitude, 0.0),
                look: Vec3::new(0.0, -0.1, -1.0),
                speed: Vec3::new(0.0, 100.0, 0.0),
                vacuum,
                ..Case::new("vaisseau", living)
            };
            let shot = |at, vault| Shot {
                origin: DVec3::new(0.0, f64::from(altitude), 0.0),
                ..Shot::new(at, 0, vault)
            };
            let mut run = |vault| {
                let mut view = LivingView::default();
                let images = (0..12).map(|at| studio.frame(&case, shot(at, vault), &mut view));
                images.last().unwrap()
            };
            let (vaulted, before) = (run(plain()), run(OFF));
            let truth = studio.frame(&case, shot(11, OFF).truth(), &mut LivingView::default());
            save(&format!("vaisseau {vacuum} {kind}"), &vaulted);
            let (now, old) = (gap(&truth, &vaulted), gap(&truth, &before));
            println!("vide {vacuum}, ciel {kind} : {now:?}, avant {old:?}");
            assert!(
                now.0 < old.0 * 1.3 + 0.5,
                "{vacuum} {kind} : {now:?} {old:?}"
            );
        }
    }
}

/// Tableau de `docs/lumiere.md`. `SE_ONLY` : un seul ciel ; `SE_COUNT` : images de chaque suite ;
/// `SE_SIZE` : hauteur de l'image.
#[test]
#[ignore = "mesure complète, plusieurs minutes sans carte graphique"]
fn measure_every_sky() {
    let number =
        |name: &str, default: u32| std::env::var(name).map_or(default, |v| v.parse().unwrap());
    let height = number("SE_SIZE", H);
    let Some(r) = renderer(height * 16 / 9, height) else {
        return;
    };
    let mut studio = Studio::new(r);
    let want = std::env::var("SE_ONLY").unwrap_or_default();
    let last = number("SE_COUNT", 40).max(2) - 1;
    for case in cases().iter().filter(|c| c.name.contains(&want)) {
        let truth = studio.truth(case, last);
        save(&format!("{} - complet", case.name), &truth);
        for (name, resolution, refresh) in [
            ("avant", 0, 0),
            ("1 sur 1 par 4", 1, 4),
            ("1 sur 1 par 16", 1, 16),
            ("1 sur 2 par 4", 2, 4),
        ] {
            let vault = SkyVault {
                enabled: resolution > 0,
                resolution,
                refresh,
                bounces: 0,
            };
            let (image, ms) = studio.sequence(case, 0, last, vault);
            let (mean, worst) = gap(&truth, &image);
            save(&format!("{} - {name}", case.name), &image);
            println!(
                "{:28} {name:15} écart {mean:5.2}, pire {worst:5.1} ; ciel {ms:7.3} ms",
                case.name
            );
        }
    }
}
