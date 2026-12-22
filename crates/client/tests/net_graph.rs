//! Phase 140 : graphique réseau à l'écran, dessiné par-dessus la scène.
//!
//! GPU requis si `SE_REQUIRE_GPU=1` (sinon ignoré sans GPU). Avec `SE_SHOT_DIR=dossier`,
//! écrit `phase140_graphique_reseau.png`.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use client::net_graph::NetGraph;
use glam::Vec2;
use se_net::{ConnectionMonitor, NetSample};
use se_render::{Camera2d, OffscreenRenderer};

fn assets() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

/// 12 s d'une connexion qui se dégrade : un instantané sur vingt manque.
fn bad_connection() -> ConnectionMonitor {
    let mut monitor = ConnectionMonitor::default();
    for i in 0..120u32 {
        monitor.received(1);
        monitor.received(if i > 30 && i % 9 == 0 { 2 } else { 1 });
        monitor.push(NetSample {
            rtt_ms: 118.0,
            delay_ms: 100.0 + (i.saturating_sub(30) as f32 * 2.5).min(85.0),
            jitter_ms: 48.0,
            extended: u32::from(i > 30 && i % 17 == 0),
            received: 4120.0,
            sent: 1240.0,
            ..NetSample::default()
        });
    }
    monitor
}

#[test]
fn graph_opens_draws_and_reuses_its_textures() {
    let mut renderer = match OffscreenRenderer::new(960, 540) {
        Ok(r) => r,
        Err(e) if std::env::var("SE_REQUIRE_GPU").is_err() => {
            eprintln!("ignoré, pas de GPU : {e}");
            return;
        }
        Err(e) => panic!("{e}"),
    };
    let camera = Camera2d::new(Vec2::ZERO, 14.0);
    let mut monitor = bad_connection();
    let mut graph = NetGraph::new(assets(), false);
    let size = (960, 540);
    assert!(
        graph
            .sprites(&monitor, &mut renderer, &camera, size)
            .unwrap()
            .is_empty()
    );
    graph.toggle();
    let sprites = graph
        .sprites(&monitor, &mut renderer, &camera, size)
        .unwrap();
    assert!(sprites.len() > 120, "une barre par mesure");
    let image = renderer.render(&camera, &sprites).unwrap();
    let is_red = |p: [u8; 4]| p[0] > 180 && p[1] < 110;
    let count = |wanted: fn([u8; 4]) -> bool| {
        (0..540)
            .flat_map(|y| (0..960).map(move |x| (x, y)))
            .filter(|(x, y)| wanted(image.pixel(*x, *y).unwrap()))
            .count()
    };
    assert!(count(is_red) > 100, "instantanés perdus en rouge");
    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        let path = Path::new(&dir).join("phase140_graphique_reseau.png");
        std::fs::write(path, image.to_png().unwrap()).unwrap();
    }
    // Des chiffres qui changent sans cesse n'ajoutent pas de textures.
    let mut highest = Vec::new();
    for i in 0..200u32 {
        monitor.received(1);
        monitor.push(NetSample {
            rtt_ms: 100.0 + i as f32,
            ..NetSample::default()
        });
        let sprites = graph
            .sprites(&monitor, &mut renderer, &camera, size)
            .unwrap();
        highest.push(sprites.iter().map(|s| s.texture.0).max().unwrap());
    }
    assert_eq!(highest[20], highest[199], "textures réemployées");
}
