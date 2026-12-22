//! Phase 84 — le crate face à un **vrai runtime OpenXR** : Monado et son casque simulé
//! (paquet `libopenxr1-monado` d'Ubuntu, licence Boost). Sans Monado sur la machine, le
//! test le dit et passe.
//!
//! Vérifie, sur le GPU de la machine (lavapipe en CI) : ouverture par le chargeur de
//! Khronos **et** par négociation directe avec le runtime, périphérique Vulkan partagé avec
//! wgpu, tête et yeux suivis, rendu 3D stéréo dans les images du casque, envoi, fermeture
//! propre.
//!
//! `cargo test -p se_openxr --test monado -- --nocapture`

#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use glam::{Mat4, Vec3};
use se_openxr::{OpenXrHeadset, XrStep};
use se_render::{Camera3d, Frame3d, ModelData, ModelInstance, OffscreenRenderer, PostSettings};
use se_render::{Quality, StereoEye};

/// Service Monado à part (son propre dossier d'exécution), arrêté à la fin.
struct Monado {
    service: Child,
    dir: std::path::PathBuf,
}

impl Monado {
    fn start(name: &str) -> Option<Self> {
        let installed = ["/usr/bin/monado-service", "/usr/local/bin/monado-service"]
            .into_iter()
            .any(|p| Path::new(p).is_file());
        if !installed {
            println!("Monado absent (apt install libopenxr1-monado) : test sauté");
            return None;
        }
        let dir = std::env::temp_dir().join(format!("se_monado_{name}_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Son entrée standard doit rester ouverte : un tube, jamais /dev/null.
        let service = Command::new("monado-service")
            .env("XDG_RUNTIME_DIR", &dir)
            .env("SIMULATED_ENABLE", "1")
            .env("SIMULATED_LEFT", "simple")
            .env("SIMULATED_RIGHT", "simple")
            .env("XRT_COMPOSITOR_NULL", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let monado = Self { service, dir };
        let socket = monado.dir.join("monado_comp_ipc");
        let start = Instant::now();
        while !socket.exists() {
            assert!(start.elapsed() < Duration::from_secs(20), "Monado muet");
            std::thread::sleep(Duration::from_millis(50));
        }
        Some(monado)
    }

    /// Rejoue `test` (ignoré par défaut) de ce fichier dans un processus relié à ce Monado.
    fn run(&self, test: &str, env: &[(&str, &str)]) {
        let status = Command::new(std::env::current_exe().unwrap())
            .args([test, "--exact", "--ignored", "--nocapture"])
            .env("XDG_RUNTIME_DIR", &self.dir)
            .envs(env.iter().copied())
            .status()
            .unwrap();
        assert!(status.success(), "« {test} » a échoué ({env:?})");
    }
}

impl Drop for Monado {
    fn drop(&mut self) {
        let _ = self.service.kill();
        let _ = self.service.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn a_real_openxr_runtime_shows_a_stereo_scene() {
    let Some(monado) = Monado::start("loader") else {
        return;
    };
    monado.run("stereo_session", &[]);
    monado.run("stereo_session", &[("SE_OPENXR_LOADER", "off")]);
}

#[test]
#[ignore = "lancé par a_real_openxr_runtime_shows_a_stereo_scene, avec Monado"]
fn stereo_session() {
    let mut headset = OpenXrHeadset::open("Test Immersion", 0.5).unwrap();
    println!(
        "{:?} sur {}",
        headset.info(),
        headset.gpu().adapter_summary()
    );
    assert!(headset.info().runtime.contains("Monado"));
    let mut renderer = OffscreenRenderer::with_gpu(headset.gpu().clone(), 16, 16).unwrap();
    let cube = renderer
        .load_model(&ModelData::cube(0.4, [0.9, 0.1, 0.1, 1.0]))
        .unwrap();
    let start = Instant::now();
    let mut shown = 0;
    let mut pixels = Vec::new();
    while shown < 5 {
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "le casque n'a affiché que {shown} image(s)"
        );
        let frame = match headset.begin_frame().unwrap() {
            XrStep::Render(frame) => frame,
            XrStep::Hidden => continue,
            XrStep::Exit => panic!("fermeture inattendue"),
        };
        assert!(frame.head_tracked);
        let eyes = frame.eyes.expect("yeux donnés par le runtime");
        assert!(
            eyes[1].pose.position.distance(eyes[0].pose.position) > 0.04,
            "écart des yeux : {eyes:?}"
        );
        let head = frame.head;
        let object = [ModelInstance::new(
            cube,
            Mat4::from_translation(head.position + head.forward() * 1.5),
        )];
        let camera = |pose: se_xr::XrPose, off_axis| Camera3d {
            position: pose.position,
            target: pose.position + pose.forward(),
            up: pose.orientation * Vec3::Y,
            fov_y: 100f32.to_radians(),
            near: 0.05,
            far: 100.0,
            off_axis,
        };
        let center = camera(head, None);
        let images = headset.acquire().unwrap();
        for (i, eye) in eyes.iter().enumerate() {
            let fov = eye.fov;
            let tangents = [fov.left, fov.right, fov.up, fov.down].map(f32::tan);
            let image = Frame3d {
                post: PostSettings::preset(Quality::Low).for_vr(),
                clear_color: [0.0, 0.0, 0.2, 1.0],
                stereo: Some(StereoEye {
                    center,
                    second: i == 1,
                }),
                ..Frame3d::new(camera(eye.pose, Some(tangents)), &object)
            };
            renderer.draw_3d_into(&images[i], &image).unwrap();
        }
        pixels = images
            .iter()
            .map(|image| image.read(headset.gpu()).unwrap())
            .collect();
        headset.submit().unwrap();
        shown += 1;
    }
    // Le cube est vu par les deux yeux, plus à droite pour l'œil gauche.
    let center_x = |image: &se_render::ImageData| {
        let (mut sum, mut count) = (0.0, 0u32);
        for (i, p) in image.rgba().chunks(4).enumerate() {
            if p[0] > 40 && p[0] > p[2] {
                sum += (i as u32 % image.width()) as f32 / image.width() as f32;
                count += 1;
            }
        }
        assert!(count > 50, "cube invisible ({count} pixels)");
        sum / count as f32
    };
    let [left, right] = [center_x(&pixels[0]), center_x(&pixels[1])];
    println!("centre du cube : œil gauche {left:.3}, œil droit {right:.3}");
    assert!((left - right).abs() > 0.005, "pas de relief");

    // Une image commencée puis abandonnée ne bloque pas la suivante.
    loop {
        if let XrStep::Render(_) = headset.begin_frame().unwrap() {
            headset.acquire().unwrap();
            break;
        }
    }
    headset.begin_frame().unwrap();
    // Fermeture demandée par le jeu.
    headset.request_exit();
    let start = Instant::now();
    while headset.begin_frame().unwrap() != XrStep::Exit {
        assert!(start.elapsed() < Duration::from_secs(20), "jamais fermé");
    }
}
