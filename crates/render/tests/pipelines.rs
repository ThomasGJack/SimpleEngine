//! Validation phase 120 : aucun shader n'est compilé en pleine partie. Une caméra avance dans
//! une scène où tout ce que le moteur sait dessiner apparaît tour à tour pour la première fois
//! (verre, lampes, contours, ciel, herbe, eau, particules, décals, styles, qualité automatique) :
//! le profil ne doit compter aucune création de pipeline après la première image.
//!
//! Rendu GPU réel (matériel ou logiciel). Sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.

#![allow(clippy::unwrap_used)]

use glam::{Mat4, Vec2, Vec3};
use se_render::{
    Camera3d, DecalInstance, DecalKind, Frame3d, GrassPatch, LiquidLook, MaterialOverride,
    ModelData, ModelInstance, OffscreenRenderer, ParticleParams, ParticleSystem, PointLight,
    PostSettings, Quality, Renderer3d, ShadingModel, Sky, StyleMode, StyleSettings, SurfaceLayer,
    SurfaceLayerKind, SurfaceLayerMask, TankLayer, TankSurface, WaterSurface, read_texture,
};

fn renderer() -> Option<OffscreenRenderer> {
    match OffscreenRenderer::new(160, 90) {
        Ok(r) => Some(r),
        Err(e) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
            eprintln!("test GPU ignoré : {e}");
            None
        }
        Err(e) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {e}"),
    }
}

/// Dessine deux images de chaque situation et renvoie celles où un pipeline a été créé.
fn walk(r: &mut OffscreenRenderer, quality: Quality) -> Vec<String> {
    let cube = r
        .load_model(&ModelData::cube(1.0, [0.8, 0.7, 0.6, 1.0]))
        .unwrap();
    let ground = r
        .load_model(&ModelData::plane(60.0, [0.3, 0.3, 0.3, 1.0]))
        .unwrap();
    let camera = Camera3d::look_at(Vec3::new(0.0, 2.0, 8.0), Vec3::ZERO);
    let object = |material: Option<MaterialOverride>| ModelInstance {
        material,
        ..ModelInstance::new(cube, Mat4::from_translation(Vec3::Y * 0.5))
    };
    let plain = [ModelInstance::new(ground, Mat4::IDENTITY), object(None)];
    let glass = [
        plain[0],
        object(Some(MaterialOverride {
            base_color: [0.6, 0.8, 1.0, 0.3],
            ..MaterialOverride::default()
        })),
    ];
    let outlined = [
        plain[0],
        object(Some(MaterialOverride {
            outline: 0.02,
            toon: true,
            ..MaterialOverride::default()
        })),
    ];
    let mut snowy = MaterialOverride::default();
    snowy.layers[0] = Some(SurfaceLayer {
        kind: SurfaceLayerKind::Dust,
        color: [0.9, 0.9, 1.0],
        amount: 0.5,
        mask: SurfaceLayerMask::Top,
        scale: 1.0,
        softness: 0.25,
    });
    let snowy = [plain[0], object(Some(snowy))];
    let lights = [PointLight {
        position: Vec3::new(1.0, 2.0, 1.0),
        shadows: true,
        ..PointLight::default()
    }];
    let grass = [GrassPatch {
        center: Vec3::ZERO,
        area: Vec2::splat(20.0),
        density: 4.0,
        height: 0.4,
        radius: 20.0,
        color: Vec3::new(0.2, 0.5, 0.1),
        ground: None,
    }];
    let water = [WaterSurface {
        ice: 0.0,
        center: Vec3::new(0.0, 0.1, 0.0),
        size: Vec2::splat(10.0),
        river: false,
        wave_height: 0.1,
        flow: Vec2::ZERO,
        depth: 2.0,
        wakes: None,
        look: LiquidLook::painted(Vec3::new(0.1, 0.3, 0.4)),
        flowing: None,
        sea: None,
    }];
    let tanks = [TankSurface {
        base: Vec3::ZERO,
        size: Vec3::ONE,
        ripples: Vec::new(),
        glass: true,
        layers: vec![TankLayer {
            top: 0.6,
            look: LiquidLook::painted(Vec3::new(0.1, 0.3, 0.4)),
        }],
    }];
    let particles = [ParticleSystem {
        key: 1,
        transform: Mat4::IDENTITY,
        params: ParticleParams::default(),
    }];
    let decals = [DecalInstance {
        transform: Mat4::from_translation(Vec3::Y * 0.1),
        color: [0.8, 0.1, 0.1, 1.0],
        shape: DecalKind::Splat,
        seed: 3,
    }];
    let mut base = Frame3d {
        continuous: true,
        post: PostSettings::preset(quality),
        ..Frame3d::new(camera, &plain)
    };
    // Elle a ses propres pipelines à rayons.
    base.post.ray_tracing.shadow_memory = quality == Quality::High;
    let styled = |mode| Frame3d {
        style: StyleSettings {
            mode,
            ..StyleSettings::default()
        },
        ..base.clone()
    };
    let mut cheap = base.clone();
    cheap.post.msaa = 1;
    cheap.post.render_scale = 0.7;
    let scenes: Vec<(&str, Frame3d<'_>)> = vec![
        ("départ", base.clone()),
        (
            "verre",
            Frame3d {
                instances: &glass,
                ..base.clone()
            },
        ),
        (
            "contours",
            Frame3d {
                instances: &outlined,
                ..base.clone()
            },
        ),
        (
            "couche de neige",
            Frame3d {
                instances: &snowy,
                ..base.clone()
            },
        ),
        (
            "lampe à ombre",
            Frame3d {
                point_lights: &lights,
                ..base.clone()
            },
        ),
        (
            "ciel, herbe et eau",
            Frame3d {
                sky: Some(Sky {
                    precipitation: 0.5,
                    ..Sky::default()
                }),
                grass: &grass,
                water: &water,
                ..base.clone()
            },
        ),
        (
            "cuve et verre, sans ciel",
            Frame3d {
                instances: &glass,
                tanks: &tanks,
                ..base.clone()
            },
        ),
        (
            "particules",
            Frame3d {
                particles: &particles,
                ..base.clone()
            },
        ),
        (
            "décals",
            Frame3d {
                decals: &decals,
                ..base.clone()
            },
        ),
        ("dessin animé", styled(StyleMode::Toon)),
        ("rétro", styled(StyleMode::Ps1)),
        ("peinture", styled(StyleMode::Painted)),
        ("qualité baissée", cheap),
        ("retour au départ", base.clone()),
    ];
    let mut late = Vec::new();
    for (name, frame) in &scenes {
        for image in 0..2 {
            r.draw_3d(frame).unwrap();
            r.gpu().wait_idle().unwrap();
            let p = r.renderer_3d().unwrap().profile();
            if p.pipelines_created > 0 && !(*name == "départ" && image == 0) {
                late.push(format!(
                    "{name}, image {image} : {} pipelines, {:.1} ms",
                    p.pipelines_created, p.pipelines_ms
                ));
            }
        }
        // Les pipelines que la première image n'a pas demandés se créent à côté.
        r.renderer_3d().unwrap().finish_pipelines();
    }
    let p = r.renderer_3d().unwrap().profile();
    assert_eq!(p.pipeline_stutters as usize, late.len(), "{late:?}");
    late
}

#[test]
fn no_pipeline_is_created_during_the_game() {
    for quality in [Quality::Medium, Quality::High] {
        let Some(mut r) = renderer() else { return };
        let late = walk(&mut r, quality);
        assert!(late.is_empty(), "{quality:?} : {late:#?}");
    }
}

/// Phase 147 : après une image hors écran sur un autre fil, qui a tout préparé, la première image
/// à l'écran ne compile plus rien.
#[test]
fn a_warm_up_on_another_thread_leaves_nothing_to_compile() {
    let Some(r) = renderer() else { return };
    let gpu = r.gpu().clone();
    let camera = Camera3d::look_at(Vec3::new(0.0, 2.0, 8.0), Vec3::ZERO);
    let (mut three, instances) = std::thread::spawn({
        let gpu = gpu.clone();
        move || {
            let mut three = Renderer3d::new(&gpu, wgpu::TextureFormat::Rgba8UnormSrgb).unwrap();
            let cube = three
                .load_model(&gpu, &ModelData::cube(1.0, [0.8, 0.7, 0.6, 1.0]))
                .unwrap();
            let instances = [ModelInstance::new(cube, Mat4::IDENTITY)];
            let frame = Frame3d {
                continuous: true,
                ..Frame3d::new(camera, &instances)
            };
            three.prepare_pipelines(&gpu, &frame.post);
            three.warm_up(&gpu, (160, 90), &frame).unwrap();
            (three, instances)
        }
    })
    .join()
    .unwrap();
    // Même les matières et les effets que l'image de préparation n'a pas montrés.
    let glass = [ModelInstance {
        material: Some(MaterialOverride {
            base_color: [0.6, 0.8, 1.0, 0.3],
            ..MaterialOverride::default()
        }),
        ..instances[0]
    }];
    let base = Frame3d {
        continuous: true,
        ..Frame3d::new(camera, &instances)
    };
    for frame in [
        base.clone(),
        Frame3d {
            instances: &glass,
            ..base.clone()
        },
    ] {
        three.warm_up(&gpu, (160, 90), &frame).unwrap();
        assert_eq!(three.profile().pipelines_created, 0);
    }
}

/// Après l'écran d'attente, ce que la scène ne montrait pas se compile à côté du jeu : un objet de
/// verre apparaît quand son pipeline est prêt, une caisse enneigée se montre d'abord sans neige,
/// et aucune image n'attend.
#[test]
fn a_new_kind_of_object_never_stops_the_game() {
    let Some(r) = renderer() else { return };
    let gpu = r.gpu().clone();
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let mut three = Renderer3d::new(&gpu, format).unwrap();
    let cube = three
        .load_model(&gpu, &ModelData::cube(1.0, [0.8, 0.7, 0.6, 1.0]))
        .unwrap();
    let object = |x: f32, material: Option<MaterialOverride>| ModelInstance {
        material,
        ..ModelInstance::new(cube, Mat4::from_translation(Vec3::X * x))
    };
    let plain = [object(0.0, None)];
    let everything = [
        plain[0],
        object(
            -2.0,
            Some(MaterialOverride {
                base_color: [0.6, 0.8, 1.0, 0.3],
                ..MaterialOverride::default()
            }),
        ),
        object(
            2.0,
            Some(MaterialOverride {
                toon: true,
                ..MaterialOverride::default()
            }),
        ),
    ];
    let camera = Camera3d::look_at(Vec3::new(0.0, 2.0, 8.0), Vec3::ZERO);
    let start = Frame3d {
        continuous: true,
        ..Frame3d::new(camera, &plain)
    };
    three.warm_up(&gpu, (160, 90), &start).unwrap();
    let view = gpu
        .device
        .create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 160,
                height: 90,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default());
    let pool = [WaterSurface {
        ice: 0.0,
        center: Vec3::new(0.0, 0.1, 0.0),
        size: Vec2::splat(10.0),
        river: false,
        wave_height: 0.1,
        flow: Vec2::ZERO,
        depth: 2.0,
        wakes: None,
        look: LiquidLook::painted(Vec3::new(0.1, 0.3, 0.4)),
        flowing: None,
        sea: None,
    }];
    let mut draw = |instances, reflections: bool| {
        let mut post = start.post.clone();
        post.ray_tracing.enabled = reflections;
        post.ray_tracing.shadows = false;
        let frame = Frame3d {
            instances,
            post,
            // L'eau apparaît en même temps que les nouveaux objets.
            water: if instances.len() > 1 { &pool } else { &[] },
            ..start.clone()
        };
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        three
            .draw(&gpu, &mut encoder, &view, (160, 90), &frame)
            .unwrap();
        three.submit(&gpu, encoder);
        gpu.wait_idle().unwrap();
        let p = three.profile();
        assert_eq!(p.pipelines_created, 0, "{}", p.summary());
        (p.instances, three.ray_tracing_stats().reflections)
    };
    assert_eq!(draw(&plain, false), (1, false));
    // Le joueur demande les reflets tracés : l'image s'en passe jusqu'à ce qu'ils soient prêts.
    let started = std::time::Instant::now();
    let traced = gpu.ray_tracing().ray_query;
    let mut waited = 0;
    while traced && !draw(&plain, true).1 {
        waited += 1;
        assert!(
            started.elapsed().as_secs() < 120,
            "les reflets n'arrivent pas"
        );
    }
    eprintln!("reflets tracés après {waited} images");
    // La caisse à style est déjà là, le verre se prépare.
    let first = draw(&everything, false).0;
    assert!((2..=3).contains(&first));
    let started = std::time::Instant::now();
    while draw(&everything, false).0 < 3 {
        assert!(started.elapsed().as_secs() < 120, "le verre n'arrive pas");
    }
}

/// Une partie commence en ultra sans attendre son éclairage, que le pilote met longtemps à
/// compiler : la haute qualité le remplace, puis il arrive tout seul. Un objet à style présent dès
/// l'ouverture ne bloque aucune image non plus.
#[test]
fn an_ultra_game_starts_before_its_light_is_compiled() {
    let Some(r) = renderer() else { return };
    let gpu = r.gpu().clone();
    if !gpu.ray_tracing().ray_query {
        return;
    }
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let mut three = Renderer3d::new(&gpu, format).unwrap();
    let cube = three
        .load_model(&gpu, &ModelData::cube(1.0, [0.8, 0.7, 0.6, 1.0]))
        .unwrap();
    let plain = [ModelInstance::new(cube, Mat4::IDENTITY)];
    let toon = [ModelInstance {
        material: Some(MaterialOverride {
            toon: true,
            ..MaterialOverride::default()
        }),
        ..plain[0]
    }];
    let camera = Camera3d::look_at(Vec3::new(0.0, 2.0, 8.0), Vec3::ZERO);
    let start = Frame3d {
        continuous: true,
        post: PostSettings::preset(Quality::Ultra),
        ..Frame3d::new(camera, &plain)
    };
    three.warm_up(&gpu, (160, 90), &start).unwrap();
    assert!(!three.ray_tracing_stats().path_lighting);
    let view = gpu
        .device
        .create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 160,
                height: 90,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default());
    let mut draw = |instances: &[ModelInstance]| {
        let frame = Frame3d {
            instances,
            ..start.clone()
        };
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        three
            .draw(&gpu, &mut encoder, &view, (160, 90), &frame)
            .unwrap();
        three.submit(&gpu, encoder);
        gpu.wait_idle().unwrap();
        let p = three.profile();
        // Les quatre petits filtres du débruitage se créent avec le premier éclairage.
        let stats = three.ray_tracing_stats();
        assert!(
            p.pipelines_created == 0 || stats.path_lighting,
            "{}",
            p.summary()
        );
        (
            stats.path_lighting,
            stats.path_fitted,
            stats.fallbacks.len(),
        )
    };
    assert_eq!(
        draw(&toon),
        (false, false, 1),
        "remplacé, et dit par les outils"
    );
    let started = std::time::Instant::now();
    while !draw(&toon).0 {
        assert!(
            started.elapsed().as_secs() < 240,
            "l'éclairage ultra n'arrive pas"
        );
    }
    // Phase 173 : un programme taillé pour la scène se compile à côté, puis le remplace.
    let started = std::time::Instant::now();
    while !draw(&toon).1 {
        assert!(
            started.elapsed().as_secs() < 240,
            "le programme taillé pour la scène n'arrive pas"
        );
    }
    // Du verre apparaît, qu'il ne connaît pas : le programme général revient à cette image même,
    // et le taillé dès que le verre s'en va.
    let glass = ModelInstance {
        material: Some(MaterialOverride {
            shading: ShadingModel::Glass,
            ..MaterialOverride::default()
        }),
        transform: Mat4::from_translation(Vec3::X * 2.0),
        ..plain[0]
    };
    let with_glass = draw(&[toon[0], glass]);
    assert!(with_glass.0 && !with_glass.1, "{with_glass:?}");
    let without = draw(&toon);
    assert!(without.0 && without.1, "{without:?}");
}

/// Une eau apparue en cours de partie se prépare sans arrêter l'image, puis se montre.
#[test]
fn water_that_appears_in_game_shows_up_without_stopping_it() {
    let Some(r) = renderer() else { return };
    let gpu = r.gpu().clone();
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let mut three = Renderer3d::new(&gpu, format).unwrap();
    let ground = three
        .load_model(&gpu, &ModelData::plane(60.0, [0.9, 0.1, 0.1, 1.0]))
        .unwrap();
    let scene = [ModelInstance::new(
        ground,
        Mat4::from_translation(Vec3::Y * -2.0),
    )];
    let camera = Camera3d::look_at(Vec3::new(0.0, 3.0, 8.0), Vec3::ZERO);
    let dry = Frame3d {
        continuous: true,
        ..Frame3d::new(camera, &scene)
    };
    let pool = [WaterSurface {
        ice: 0.0,
        center: Vec3::new(0.0, 0.1, 0.0),
        size: Vec2::splat(10.0),
        river: false,
        wave_height: 0.1,
        flow: Vec2::ZERO,
        depth: 2.0,
        wakes: None,
        look: LiquidLook::painted(Vec3::new(0.1, 0.3, 0.4)),
        flowing: None,
        sea: None,
    }];
    let wet = Frame3d {
        water: &pool,
        ..dry.clone()
    };
    three.warm_up(&gpu, (160, 90), &dry).unwrap();
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: 160,
            height: 90,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&wgpu::TextureViewDescriptor::default());
    // Rouge au centre de l'image : le fond, que l'eau assombrit.
    let mut red = |frame: &Frame3d<'_>| {
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        three
            .draw(&gpu, &mut encoder, &view, (160, 90), frame)
            .unwrap();
        three.submit(&gpu, encoder);
        let image = read_texture(&gpu, &target).unwrap();
        let p = three.profile();
        assert_eq!(p.pipelines_created, 0, "{}", p.summary());
        i32::from(image.rgba()[(45 * 160 + 80) * 4])
    };
    let before = red(&dry);
    let started = std::time::Instant::now();
    let mut waited = 0;
    while (red(&wet) - before).abs() < 30 {
        waited += 1;
        assert!(started.elapsed().as_secs() < 120, "l'eau n'arrive pas");
    }
    eprintln!("eau montrée après {waited} images");
    assert!((red(&dry) - before).abs() < 30);
}
