//! Plusieurs moteurs de rendu ouvrent et ferment le pilote de la carte graphique en même temps, dans
//! un seul programme : le testeur de jeux et les fils des matières le font. Aucun ne doit planter ni
//! se figer.
//!
//! Réglages d'un essai long sur une vraie carte : `SE_PILOTE_S` (durée, s), `SE_PILOTE_FILS`,
//! `SE_PILOTE_3D=1` (chaque fil prépare aussi le moteur 3D), `SE_PILOTE_GARDE=1` (un pilote reste
//! ouvert du début à la fin).

#![allow(clippy::unwrap_used)]

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use glam::{Mat4, Vec3};
use se_render::{Camera3d, Frame3d, GpuContext, ModelData, ModelInstance, OffscreenRenderer};

/// Un moteur qui n'avance plus depuis ce temps est figé.
const FROZEN: Duration = Duration::from_secs(90);

fn setting(name: &str) -> Option<u64> {
    std::env::var(name).ok()?.parse().ok()
}

/// Où en est chaque fil : son étape, et depuis quand.
type Steps = Mutex<Vec<(&'static str, Instant)>>;

fn live(steps: &Steps, me: usize, full: bool) {
    let step = |name| steps.lock().unwrap()[me] = (name, Instant::now());
    step("ouvre le pilote");
    let gpu = GpuContext::new_headless().unwrap();
    step("prépare le rendu");
    let mut renderer = OffscreenRenderer::with_gpu(gpu, 64, 64).unwrap();
    if full {
        step("prépare la 3D");
        let cube = renderer
            .load_model(&ModelData::cube(1.0, [1.0; 4]))
            .unwrap();
        step("dessine en 3D");
        let instances = [ModelInstance::new(cube, Mat4::IDENTITY)];
        let camera = Camera3d::look_at(Vec3::splat(3.0), Vec3::ZERO);
        renderer
            .render_3d(&Frame3d::new(camera, &instances))
            .unwrap();
    } else {
        step("dessine");
        renderer
            .render(&se_render::Camera2d::default(), &[])
            .unwrap();
    }
    step("ferme le pilote");
    drop(renderer);
    step("a fini");
}

#[test]
fn engines_open_and_close_the_driver_side_by_side() {
    let kept = match GpuContext::new_headless() {
        Ok(gpu) => gpu,
        Err(e) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
            eprintln!("test GPU ignoré : {e}");
            return;
        }
        Err(e) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {e}"),
    };
    let kept = setting("SE_PILOTE_GARDE").map(|_| kept);
    let threads = setting("SE_PILOTE_FILS").unwrap_or(4) as usize;
    let long = Duration::from_secs(setting("SE_PILOTE_S").unwrap_or(4));
    let full = setting("SE_PILOTE_3D").is_some();
    let start = Instant::now();
    let steps: Steps = Mutex::new(vec![("attend", start); threads]);
    let (opened, done) = (AtomicUsize::new(0), AtomicBool::new(false));
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !done.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(100));
                let now = steps.lock().unwrap().clone();
                let stuck =
                    |(name, since): &(&str, Instant)| *name != "a fini" && since.elapsed() > FROZEN;
                if now.iter().any(stuck) {
                    // Un fil figé ne rend jamais la main : seule la fin du programme le montre.
                    eprintln!("FIGÉ après {} ouvertures :", opened.load(Ordering::Relaxed));
                    for (name, since) in &now {
                        eprintln!("  {name} depuis {:.0} s", since.elapsed().as_secs_f32());
                    }
                    std::process::exit(3);
                }
            }
        });
        let workers: Vec<_> = (0..threads)
            .map(|me| {
                let (steps, opened) = (&steps, &opened);
                scope.spawn(move || {
                    while start.elapsed() < long {
                        live(steps, me, full);
                        opened.fetch_add(1, Ordering::Relaxed);
                    }
                })
            })
            .collect();
        let ended: Vec<_> = workers.into_iter().map(|w| w.join()).collect();
        done.store(true, Ordering::Relaxed);
        assert!(ended.iter().all(Result::is_ok), "un moteur s'est arrêté");
    });
    drop(kept);
    let count = opened.into_inner();
    println!(
        "{count} ouvertures sur {threads} fils en {:.0} s",
        start.elapsed().as_secs_f32()
    );
    assert!(count >= threads);
}
