//! Validation phase 123 (fumée, feu, particules) sur un vrai GPU (lavapipe en CI, ta carte en
//! local). Les grandeurs calculées sont comparées à des lois mesurées sur de vrais feux :
//! puissance, part rayonnée, hauteur de flamme (Heskestad), vitesse du panache (McCaffrey),
//! masse de fumée. Puis l'image : une explosion de nuit éclaire sa fumée et le sol, ses
//! étincelles rebondissent, l'ordre avec le verre est juste.
//!
//! `SE_SHOT_DIR=dossier` enregistre les images.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use glam::{Mat4, Vec3};
use se_ecs::{plume_temperature, plume_velocity};
use se_render::{
    Camera3d, DirectionalLight, FireTrialAsk, Frame3d, ImageData, MaterialOverride, ModelData,
    ModelInstance, Obstacle, ObstacleShape, OffscreenRenderer, ParticleParams, ParticleSystem,
    PostSettings, Quality, ShadingModel, VolumeParams, VolumeReport, VolumeSystem, flame_height,
};

const W: u32 = 240;
const H: u32 = 160;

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

fn night() -> DirectionalLight {
    DirectionalLight {
        intensity: 0.0,
        ambient: Vec3::splat(0.002),
        shadows: false,
        ..DirectionalLight::default()
    }
}

fn camera() -> Camera3d {
    Camera3d::look_at(Vec3::new(0.0, 2.0, 9.0), Vec3::new(0.0, 1.8, 0.0))
}

fn post() -> PostSettings {
    PostSettings::preset(Quality::Low)
}

fn system(params: VolumeParams) -> VolumeSystem {
    VolumeSystem {
        key: 1,
        position: Vec3::ZERO,
        params,
    }
}

fn floor(r: &mut OffscreenRenderer) -> ModelInstance {
    let cube = r.load_model(&ModelData::cube(1.0, [1.0; 4])).unwrap();
    let mut i = ModelInstance::new(
        cube,
        Mat4::from_translation(Vec3::new(0.0, -0.5, 0.0))
            * Mat4::from_scale(Vec3::new(30.0, 1.0, 30.0)),
    );
    i.material = Some(MaterialOverride {
        base_color: [0.5, 0.5, 0.5, 1.0],
        roughness: 0.9,
        ..MaterialOverride::default()
    });
    i
}

fn report(r: &mut OffscreenRenderer) -> VolumeReport {
    r.renderer_3d().unwrap().volume_reports()[0].1
}

/// Luminance moyenne d'un rectangle (parts de l'image).
fn brightness(image: &ImageData, x: [f32; 2], y: [f32; 2]) -> f32 {
    let (w, h) = (image.width() as f32, image.height() as f32);
    let (mut sum, mut n) = (0.0, 0.0);
    for j in (y[0] * h) as usize..(y[1] * h) as usize {
        for i in (x[0] * w) as usize..(x[1] * w) as usize {
            let p = &image.rgba()[(j * image.width() as usize + i) * 4..][..3];
            sum += p.iter().map(|v| f32::from(*v)).sum::<f32>() / 3.0;
            n += 1.0;
        }
    }
    sum / n
}

/// Écart moyen entre deux images (niveaux).
fn difference(a: &ImageData, b: &ImageData) -> f32 {
    let sum: f32 = a
        .rgba()
        .iter()
        .zip(b.rgba())
        .map(|(p, q)| (f32::from(*p) - f32::from(*q)).abs())
        .sum();
    sum / a.rgba().len() as f32
}

/// Le calcul du feu part avant le reste de l'image : ce que la carte attend ensuite a son propre
/// nom et ne compte pas dans son temps de travail, que suit la qualité automatique.
#[test]
fn waiting_for_the_processor_is_not_counted_as_fire_work() {
    let mut r = OffscreenRenderer::new(64, 64).unwrap();
    if !r.gpu_timing_supported() {
        eprintln!("test ignoré : carte sans horodatage");
        return;
    }
    let volumes = [system(VolumeParams::default())];
    for i in 0..6 {
        let frame = Frame3d {
            volumes: &volumes,
            time: i as f32 * 0.05,
            dt: 0.05,
            continuous: true,
            post: post(),
            ..Frame3d::new(camera(), &[])
        };
        r.render_3d(&frame).unwrap();
        r.gpu().wait_idle().unwrap();
    }
    let p = r.renderer_3d().unwrap().profile();
    let of = |name: &str| {
        let found = p.passes.iter().filter(|x| x.name.starts_with(name));
        found.map(|x| x.ms).sum::<f32>()
    };
    assert!(of("feux et fumées (calcul)") > 0.0, "{:?}", p.passes);
    assert!(of("attente du CPU (feux") > 0.0, "{:?}", p.passes);
    let all: f32 = p.passes.iter().map(|x| x.ms).sum();
    let work = all - of("attente du CPU");
    assert!(
        (p.gpu_ms - work).abs() < 0.01 * all,
        "{} ms, {work} de travail",
        p.gpu_ms
    );
}

#[test]
fn a_fire_follows_the_laws_measured_on_real_fires() {
    let mut r = OffscreenRenderer::new(64, 64).unwrap();
    let volumes = [system(VolumeParams::default())];
    // Comme une fenêtre : images qui se suivent ; mesures une fois le feu installé.
    let mut mean = VolumeReport::default();
    let mut n = 0.0;
    for i in 0..42 {
        let frame = Frame3d {
            volumes: &volumes,
            time: i as f32 * 0.15,
            dt: 0.15,
            continuous: true,
            post: post(),
            ..Frame3d::new(camera(), &[])
        };
        r.render_3d(&frame).unwrap();
        if i >= 18 {
            let v = report(&mut r);
            mean.heat_release += v.heat_release;
            mean.radiated += v.radiated;
            mean.hottest = mean.hottest.max(v.hottest);
            mean.divergence = mean.divergence.max(v.divergence);
            n += 1.0;
        }
    }
    // Moyennes dans l'axe, comme les thermocouples des mesures : quinze secondes, pour que les
    // bouffées s'y compensent.
    let (gpu, three) = r.gpu_and_renderer_3d().unwrap();
    let ask = FireTrialAsk {
        quality: Quality::Low,
        seconds: 15.0,
        ..FireTrialAsk::default()
    };
    let trial = three.fire_trial(gpu, &volumes[0], &[], &ask).unwrap();
    let mut law_gap: f32 = 0.0;
    for k in 0..9 {
        let z = 0.3 + 0.5 * k as f32;
        let (s, law) = (trial.at(z), plume_velocity(300.0, z));
        println!(
            "{z:.1} m : +{:.0} K, {:.1} m/s (McCaffrey : {law:.1})",
            s.excess, s.rise
        );
        law_gap = law_gap.max((s.rise / law - 1.0).abs());
    }
    let height = trial.flame_height;
    let power = mean.heat_release / n / 1000.0;
    let radiated = mean.radiated / mean.heat_release;
    // Hauteur où la flamme est visible une image sur deux (Heskestad).
    let law_height = flame_height(300.0, 0.8);
    println!(
        "puissance {power:.0} kW (300), rayonnée {:.0} % (30 à 40), flamme {height:.2} m \
         ({law_height:.2}), vitesse à {:.0} % de la loi, {:.0} K au plus, \
         divergence {:.2}/s",
        radiated * 100.0,
        law_gap * 100.0,
        mean.hottest,
        mean.divergence
    );
    assert!((power / 300.0 - 1.0).abs() < 0.12, "{power} kW");
    assert!((0.28..0.45).contains(&radiated), "{radiated}");
    assert!((0.75..1.3).contains(&(height / law_height)), "{height} m");
    assert!(law_gap < 0.3, "{law_gap}");
    assert!(mean.hottest < 2300.0, "{} K", mean.hottest);
    assert!(mean.divergence < 5.0);
}

/// Phase 191 : essai court, à la finesse la plus basse. L'essai complet (30 s, 60 et 300 kW, chaque
/// qualité) est celui du tableau de fidélité.
#[test]
fn a_trial_reads_the_published_laws_along_the_axis() {
    let mut r = OffscreenRenderer::new(16, 16).unwrap();
    let (gpu, three) = r.gpu_and_renderer_3d().unwrap();
    let fire = system(VolumeParams {
        size: Vec3::new(1.9, 2.8, 1.9),
        radius: 0.2,
        heat_kw: 60.0,
        soot_yield: 0.015,
        ..VolumeParams::default()
    });
    let ask = FireTrialAsk {
        quality: Quality::Low,
        settle: 5.0,
        seconds: 12.0,
    };
    let t = three.fire_trial(gpu, &fire, &[], &ask).unwrap();
    println!(
        "{:.1} kW, flamme {:.2} m, {:.2} Hz",
        t.heat_kw, t.flame_height, t.puffing
    );
    assert!((t.heat_kw / 60.0 - 1.0).abs() < 0.1, "{} kW", t.heat_kw);
    // Quelques % de plus que les écarts admis : la moyenne est courte.
    let law = flame_height(60.0, 0.4);
    assert!((t.flame_height / law - 1.0).abs() < 0.2);
    for z in [0.3, 0.6, 0.9, 1.2, 1.5] {
        let s = t.at(z);
        let heat = s.excess / plume_temperature(60.0, z);
        let speed = s.rise / plume_velocity(60.0, z);
        println!("{z} m : {heat:.2} et {speed:.2} fois la loi");
        assert!((0.7..1.45).contains(&heat) && (0.78..1.2).contains(&speed));
    }
}

/// Couché par le vent, mais pas au ras du sol.
#[test]
fn the_wind_leans_the_top_of_a_flame_more_than_its_foot() {
    let mut r = OffscreenRenderer::new(16, 16).unwrap();
    let volumes = [system(VolumeParams {
        size: Vec3::new(3.0, 2.8, 3.0),
        radius: 0.2,
        heat_kw: 60.0,
        wind: Vec3::X * 2.0,
        wind_height: 2.0,
        ..VolumeParams::default()
    })];
    r.render_3d(&Frame3d {
        volumes: &volumes,
        time: 3.0,
        post: post(),
        ..Frame3d::new(camera(), &[])
    })
    .unwrap();
    let (gpu, three) = r.gpu_and_renderer_3d().unwrap();
    // Loin du feu, au vent : le profil du sol.
    let away = [0.05, 0.4, 2.0].map(|y| Vec3::new(-0.8, y, 0.9));
    let speed: Vec<f32> = three
        .probe_volume(gpu, 1, &away)
        .into_iter()
        .map(|s| s.unwrap().velocity.x)
        .collect();
    println!("vent à 5 cm, 40 cm et 2 m : {speed:.2?} m/s");
    assert!(speed[0] < 0.6 * speed[2] && speed[1] > speed[0]);
    // Place du gaz chaud, à deux hauteurs.
    let hot = |y: f32| {
        let line: Vec<Vec3> = (0..40)
            .map(|i| Vec3::new(-0.4 + 0.05 * i as f32, y, 0.0))
            .collect();
        let states = three.probe_volume(gpu, 1, &line);
        let (mut sum, mut weight) = (0.0, 0.0);
        for (p, s) in line.iter().zip(states) {
            let excess = s.map_or(0.0, |s| s.temperature - 293.15);
            sum += p.x * excess;
            weight += excess;
        }
        sum / weight
    };
    let (foot, tip) = (hot(0.1), hot(0.7));
    println!("chaleur à {foot:.2} m du foyer en bas, {tip:.2} m en haut");
    assert!(tip > foot + 0.1);
}

#[test]
fn smoke_mass_is_kept_and_captures_are_reproducible() {
    let mut r = OffscreenRenderer::new(W, H).unwrap();
    let ground = floor(&mut r);
    let volumes = [system(VolumeParams {
        heat_kw: 0.0,
        smoke_rate: 1.0,
        size: Vec3::new(4.0, 6.0, 4.0),
        ..VolumeParams::default()
    })];
    let shot = |time| Frame3d {
        volumes: &volumes,
        time,
        post: post(),
        ..Frame3d::new(camera(), std::slice::from_ref(&ground))
    };
    let first = r.render_3d(&shot(4.0)).unwrap();
    let smoke = report(&mut r).smoke;
    // 1 g/s pendant 4 s, rien n'est encore sorti de la zone.
    assert!((smoke * 1000.0 - 4.0).abs() < 0.2, "{smoke} kg");
    r.render_3d(&shot(1.0)).unwrap();
    let again = r.render_3d(&shot(4.0)).unwrap();
    assert_eq!(first.rgba(), again.rgba());
    save("fumee_jour", &first);
}

fn explosion() -> VolumeSystem {
    system(VolumeParams {
        size: Vec3::splat(9.0),
        heat_kw: 0.0,
        burst_kg: 0.6,
        soot_yield: 0.08,
        ..VolumeParams::default()
    })
}

#[test]
fn a_night_explosion_lights_its_smoke_and_the_ground() {
    let mut r = OffscreenRenderer::new(W, H).unwrap();
    let ground = floor(&mut r);
    let on = [explosion()];
    let mut dark = on;
    dark[0].params.light = false;
    let shot = |volumes| Frame3d {
        volumes,
        time: 0.4,
        light: night(),
        clear_color: [0.001, 0.001, 0.002, 1.0],
        post: post(),
        ..Frame3d::new(camera(), std::slice::from_ref(&ground))
    };
    let lit = r.render_3d(&shot(&on)).unwrap();
    let v = report(&mut r);
    let unlit = r.render_3d(&shot(&dark)).unwrap();
    save("explosion", &lit);
    println!("{v:?}");
    assert!(v.heat_release > 5e6 && v.light.max_element() > 1.0);
    let at = |i: &ImageData| brightness(i, [0.08, 0.2], [0.75, 0.9]);
    assert!(at(&lit) > at(&unlit) + 4.0, "{} {}", at(&lit), at(&unlit));
    // La boule de feu et la fumée qu'elle éclaire.
    assert!(brightness(&lit, [0.4, 0.6], [0.4, 0.6]) > 60.0);
}

/// Une seule particule lâchée sans vitesse d'un mètre de haut.
fn drop(collide: bool) -> ParticleSystem {
    ParticleSystem {
        key: 5,
        transform: Mat4::from_translation(Vec3::new(0.0, 1.05, 0.0)),
        params: ParticleParams {
            max_particles: 4,
            rate: 0.0,
            burst: 1,
            lifetime: [5.0, 5.0],
            speed: [0.0, 0.0],
            gravity: Vec3::new(0.0, -9.81, 0.0),
            size: [0.2, 0.2],
            color_start: [1.0; 4],
            color_end: [1.0; 4],
            intensity: 5.0,
            collide,
            bounce: 0.7,
            ..ParticleParams::default()
        },
    }
}

/// Hauteur (m) de la tache claire, vue de face par une caméra orthogonale à la chute.
fn spot_height(image: &ImageData) -> Option<f32> {
    let w = image.width() as usize;
    let (mut sum, mut weight) = (0.0f32, 0.0f32);
    for (i, p) in image.rgba().as_chunks::<4>().0.iter().enumerate() {
        let v = f32::from(p[2]) - 60.0;
        if v > 0.0 {
            sum += (i / w) as f32 * v;
            weight += v;
        }
    }
    (weight > 0.0).then(|| {
        // Champ vertical de 60° à 3 m : 3,464 m de haut, centré à 0,5 m.
        let y = (sum / weight + 0.5) / image.height() as f32;
        0.5 + (0.5 - y) * 2.0 * 3.0 * (30f32.to_radians()).tan()
    })
}

#[test]
fn sparks_bounce_as_high_as_the_law_says() {
    let mut r = OffscreenRenderer::new(W, W).unwrap();
    let mut look = Camera3d::look_at(Vec3::new(0.0, 0.5, 3.0), Vec3::new(0.0, 0.5, 0.0));
    look.fov_y = 60f32.to_radians();
    let obstacles = [Obstacle {
        center: Vec3::new(0.0, -0.5, 0.0),
        rotation: glam::Quat::IDENTITY,
        shape: ObstacleShape::Box(Vec3::new(5.0, 0.5, 5.0)),
    }];
    let mut at = |time: f32, collide: bool| {
        let particles = [drop(collide)];
        let image = r
            .render_3d(&Frame3d {
                particles: &particles,
                obstacles: &obstacles,
                time,
                clear_color: [0.0, 0.0, 0.0, 1.0],
                post: PostSettings::off(),
                ..Frame3d::new(look, &[])
            })
            .unwrap();
        save(&format!("rebond_{time}_{collide}"), &image);
        spot_height(&image)
    };
    // Chute de 1 m (rayon de contact 5 cm) : sol à √(2h/g) = 0,4515 s, puis v = e √(2gh).
    let fall = (2.0f32 / 9.81).sqrt();
    let speed = 0.7 * (2.0f32 * 9.81).sqrt();
    for dt in [0.1f32, 0.2, 0.3158, 0.45] {
        let law = 0.05 + speed * dt - 0.5 * 9.81 * dt * dt;
        let seen = at(fall + dt, true).unwrap();
        assert!(
            (seen - law).abs() < 0.05,
            "{dt} s : {seen} m au lieu de {law}"
        );
    }
    // Sans collision, elle a traversé le sol.
    assert!(at(1.0, false).is_none_or(|y| y < -0.4));
}

#[test]
fn smoke_glass_and_particles_are_drawn_in_depth_order() {
    // Bouffées versées une par une dans Vitrail, puis réunies en voile.
    for veil in [false, true] {
        glass_and_puffs(veil);
    }
}

fn glass_and_puffs(veil: bool) {
    let mut r = OffscreenRenderer::new(W, H).unwrap();
    let ground = floor(&mut r);
    let pane = |z: f32| {
        let mut i = ground;
        i.transform = Mat4::from_translation(Vec3::new(0.0, 1.5, z))
            * Mat4::from_scale(Vec3::new(3.0, 3.0, 0.02));
        i.material = Some(MaterialOverride {
            shading: ShadingModel::Unlit,
            base_color: [0.0, 0.0, 1.0, 0.8],
            ..MaterialOverride::default()
        });
        i
    };
    let puff = |z: f32| ParticleSystem {
        key: 9,
        transform: Mat4::from_translation(Vec3::new(0.0, 1.5, z)),
        params: ParticleParams {
            max_particles: 64,
            rate: 40.0,
            speed: [0.0, 0.0],
            size: [1.0, 1.0],
            color_start: [1.0, 0.0, 0.0, 0.9],
            color_end: [1.0, 0.0, 0.0, 0.9],
            additive: false,
            veil,
            ..ParticleParams::default()
        },
    };
    let center = |image: &ImageData| {
        let i = ((H / 2 + 5) * W + W / 2) as usize * 4;
        [image.rgba()[i], image.rgba()[i + 2]].map(i32::from)
    };
    let (front, back) = ([ground, pane(1.5)], [ground, pane(-1.5)]);
    let particles = [puff(0.0)];
    let mut shot = |instances: &[ModelInstance], name: &str| {
        let image = r
            .render_3d(&Frame3d {
                particles: &particles,
                time: 1.0,
                post: PostSettings {
                    transparency: PostSettings::preset(Quality::Medium).transparency,
                    ..PostSettings::off()
                },
                ..Frame3d::new(camera(), instances)
            })
            .unwrap();
        save(name, &image);
        center(&image)
    };
    // Vitre bleue devant : le bleu domine ; derrière : la bouffée rouge la cache.
    let [red, blue] = shot(&front, "vitre_devant");
    assert!(blue > red + 60, "{red} {blue}");
    let [red, blue] = shot(&back, "vitre_derriere");
    assert!(red > blue + 60, "{red} {blue}");
}

#[test]
fn both_ways_of_drawing_a_volume_agree() {
    let mut r = OffscreenRenderer::new(W, H).unwrap();
    let ground = floor(&mut r);
    // Des poteaux devant, dans et derrière la flamme : la fumée s'arrête net à leur bord.
    let mut scene = vec![ground];
    for (x, z) in [(-0.5, 1.5), (0.1, 0.0), (0.5, -1.5)] {
        let mut post = ground;
        post.transform = Mat4::from_translation(Vec3::new(x, 1.5, z))
            * Mat4::from_scale(Vec3::new(0.12, 3.0, 0.12));
        scene.push(post);
    }
    let volumes = [system(VolumeParams {
        size: Vec3::new(4.0, 6.0, 4.0),
        ..VolumeParams::default()
    })];
    // Une lueur hors champ suffit à passer par le tri au pixel (Vitrail).
    let away = [ParticleSystem {
        key: 9,
        transform: Mat4::from_translation(Vec3::new(0.0, 0.0, 100.0)),
        params: ParticleParams::default(),
    }];
    let mut shot = |particles: &[ParticleSystem]| {
        r.render_3d(&Frame3d {
            volumes: &volumes,
            particles,
            time: 2.0,
            post: PostSettings {
                transparency: PostSettings::preset(Quality::Medium).transparency,
                ..post()
            },
            ..Frame3d::new(camera(), &scene)
        })
        .unwrap()
    };
    let direct = shot(&[]);
    let sorted = shot(&away);
    save("volume_direct", &direct);
    save("volume_trie", &sorted);
    let gap = difference(&direct, &sorted);
    let far = direct.rgba().iter().zip(sorted.rgba());
    let far = far.filter(|(a, b)| a.abs_diff(**b) > 24).count() as f32;
    let far = far / direct.rgba().len() as f32;
    println!("{gap} niveaux, {far} de valeurs loin");
    assert!(gap < 1.0, "{gap} niveaux");
    assert!(far < 0.002, "{far} de l'image");
}

/// Un nuage de six cents bouffées : la couche des voiles ressemble au dessin bouffée par bouffée,
/// et une vitre dans l'image n'y laisse aucune cassure.
#[test]
fn a_thick_veil_looks_like_its_puffs() {
    let mut r = OffscreenRenderer::new(W, H).unwrap();
    let ground = floor(&mut r);
    let mut pane = ground;
    pane.transform = Mat4::from_translation(Vec3::new(0.0, 1.5, -2.5))
        * Mat4::from_scale(Vec3::new(6.0, 3.0, 0.02));
    pane.material = Some(MaterialOverride {
        shading: ShadingModel::Unlit,
        base_color: [0.0, 0.0, 0.0, 0.02],
        ..MaterialOverride::default()
    });
    let mut shot = |veil: bool, glass: bool| {
        let particles = [ParticleSystem {
            key: 9,
            transform: Mat4::from_translation(Vec3::new(0.0, 0.6, 0.0)),
            params: ParticleParams {
                max_particles: 600,
                rate: 300.0,
                lifetime: [1.8, 2.0],
                speed: [0.1, 0.6],
                spread: 180.0,
                size: [0.6, 1.4],
                color_start: [0.5, 0.5, 0.5, 0.12],
                color_end: [0.5, 0.5, 0.5, 0.0],
                additive: false,
                soft: 0.3,
                veil,
                ..ParticleParams::default()
            },
        }];
        let both = [ground, pane];
        let image = r
            .render_3d(&Frame3d {
                particles: &particles,
                time: 1.0,
                post: PostSettings {
                    transparency: PostSettings::preset(Quality::High).transparency,
                    ..PostSettings::off()
                },
                ..Frame3d::new(camera(), if glass { &both } else { &both[..1] })
            })
            .unwrap();
        save(&format!("voile_{veil}_{glass}"), &image);
        image
    };
    let truth = shot(false, false);
    let (veil, behind_glass) = (shot(true, false), shot(true, true));
    let empty = difference(&truth, &shot(true, false));
    println!(
        "voile contre bouffées {empty}, avec vitre {}",
        difference(&veil, &behind_glass)
    );
    assert!(empty < 2.0, "{empty}");
    assert!(difference(&veil, &behind_glass) < 2.0);
}
