//! Validation phase 12 : une texture remplacée côté serveur est téléchargée en arrière-plan
//! par le client, puis affichée sans redémarrer ; l'ancienne disparaît du cache.
//!
//! Le rendu GPU est vérifié s'il y a un GPU (sinon ignoré, sauf `SE_REQUIRE_GPU=1`). Avec
//! `SE_SHOT_DIR=dossier`, la capture avant/après est écrite dans `phase12_avant_apres.png`.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use client::view::{SceneTextures, collect_sprites};
use glam::Vec2;
use se_assets::{AssetCache, AssetEvent, AssetServer, AssetStreamer, StreamerConfig, SyncReport};
use se_command::CommandHistory;
use se_core::Engine;
use se_ecs::{Sprite, Transform};
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_render::{Camera2d, ImageData, OffscreenRenderer};

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("se_p12_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Caisse 16×16 : cadre sombre, intérieur de couleur `fill`.
fn crate_png(fill: [u8; 3]) -> Vec<u8> {
    let mut rgba = Vec::with_capacity(16 * 16 * 4);
    for y in 0..16 {
        for x in 0..16 {
            let border = x < 2 || y < 2 || x > 13 || y > 13 || x == y || x + y == 15;
            let c = if border { [60, 40, 20] } else { fill };
            rgba.extend_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }
    ImageData::from_rgba(16, 16, rgba)
        .unwrap()
        .to_png()
        .unwrap()
}

fn renderer() -> Option<OffscreenRenderer> {
    match OffscreenRenderer::new(320, 240) {
        Ok(r) => Some(r),
        Err(err) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
            eprintln!("rendu GPU ignoré : {err}");
            None
        }
        Err(err) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {err}"),
    }
}

fn render(
    engine: &mut Engine,
    r: &mut OffscreenRenderer,
    textures: &mut SceneTextures,
) -> ImageData {
    let mut load = |path: &Path| {
        ImageData::from_png_file(path).and_then(|i| {
            let size = (i.width(), i.height());
            r.load_texture(&i).map(|id| (id, size))
        })
    };
    let sprites = collect_sprites(
        &mut engine.world,
        &engine.registry,
        1.0,
        textures,
        &mut load,
    )
    .unwrap();
    r.render(&Camera2d::new(Vec2::ZERO, 6.0), &sprites).unwrap()
}

fn next_sync(streamer: &AssetStreamer) -> SyncReport {
    match streamer.next_timeout(Duration::from_secs(20)) {
        Some(AssetEvent::Synced(report)) => report,
        Some(AssetEvent::Error(e)) => panic!("streaming : {e}"),
        None => panic!("aucune synchronisation en 20 s"),
    }
}

/// Pixel au centre d'une case intérieure de la caisse.
fn fill_pixel(image: &ImageData) -> [u8; 4] {
    image.pixel(160 + 40, 120).unwrap()
}

fn side_by_side(before: &ImageData, after: &ImageData) -> ImageData {
    let (w, h) = (before.width(), before.height());
    let gap = 8;
    let total = w * 2 + gap;
    let mut rgba = vec![255_u8; (total * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let a = before.pixel(x, y).unwrap();
            let b = after.pixel(x, y).unwrap();
            let i = ((y * total + x) * 4) as usize;
            rgba[i..i + 4].copy_from_slice(&a);
            let j = ((y * total + x + w + gap) * 4) as usize;
            rgba[j..j + 4].copy_from_slice(&b);
        }
    }
    ImageData::from_rgba(total, h, rgba).unwrap()
}

#[test]
fn replaced_texture_is_streamed_shown_and_old_one_purged() {
    // Serveur : dossier d'assets avec une texture commune et une texture de zone.
    let server_assets = temp("server");
    std::fs::create_dir_all(server_assets.join("textures")).unwrap();
    std::fs::create_dir_all(server_assets.join("zones/foret")).unwrap();
    std::fs::write(
        server_assets.join("textures/caisse.png"),
        crate_png([200, 30, 30]),
    )
    .unwrap();
    std::fs::write(
        server_assets.join("zones/foret/arbre.png"),
        crate_png([30, 200, 30]),
    )
    .unwrap();
    let asset_server = AssetServer::start(&server_assets, "127.0.0.1:0".parse().unwrap()).unwrap();

    // Client : aucun asset local, tout vient du streaming.
    let client_local = temp("client_local");
    let cache_dir = temp("client_cache");
    let mut config = StreamerConfig::new(asset_server.url(), &cache_dir);
    config.poll_wait = Duration::from_millis(500);
    let streamer = AssetStreamer::start(config).unwrap();
    let first = next_sync(&streamer);
    assert_eq!(
        first.downloaded,
        ["textures/caisse.png"],
        "zone forêt non demandée"
    );

    let mut engine = Engine::new(20.0).unwrap();
    let mut sprite = Sprite::new("textures/caisse.png");
    sprite.size = Vec2::splat(4.0);
    engine.world.spawn((Transform::from_xy(0.0, 0.0), sprite));
    let mut textures = SceneTextures::new(&client_local);
    let mut none = |_, _: &Path| Ok::<(), std::io::Error>(());
    textures.apply_sync(&first, &mut none).unwrap();

    let mut gpu = renderer();
    let before = gpu.as_mut().map(|r| {
        let image = render(&mut engine, r, &mut textures);
        let p = fill_pixel(&image);
        assert!(
            p[0] > 150 && p[2] < 80,
            "caisse rouge attendue, pixel {p:?}"
        );
        image
    });
    let old_hash = first.index.files["textures/caisse.png"].hash.clone();

    // Côté serveur : la texture est remplacée, puis l'IA appelle push_assets (MCP).
    std::fs::write(
        server_assets.join("textures/caisse.png"),
        crate_png([30, 60, 220]),
    )
    .unwrap();
    let mut server_engine = Engine::new(20.0).unwrap();
    let (mut history, mut run, mut log) = (
        CommandHistory::default(),
        RunState::default(),
        McpLog::default(),
    );
    let mut ctx = ToolContext {
        engine: &mut server_engine,
        history: &mut history,
        run: &mut run,
        log: &mut log,
        assets_root: &server_assets,
        screenshot: None,
        asset_server: Some(&asset_server),
    };
    let (request, mut reply) = McpRequest::new("test", "push_assets", serde_json::json!({}));
    handle_request(&mut ctx, request);
    let content = reply.try_recv().unwrap().unwrap();
    let ToolContent::Text(summary) = &content[1] else {
        panic!("résumé attendu : {content:?}")
    };
    assert!(
        summary.contains("révision 2") && summary.contains("1 modifié"),
        "{summary}"
    );

    // Le client est notifié, télécharge en arrière-plan et recharge la texture en place.
    let second = next_sync(&streamer);
    assert_eq!(second.revision, 2);
    assert_eq!(second.downloaded, ["textures/caisse.png"]);
    assert_eq!(second.purged, [format!("{old_hash}.png")]);
    let cache = AssetCache::open(&cache_dir).unwrap();
    let objects = cache.object_files().unwrap();
    assert_eq!(
        objects.len(),
        1,
        "seule la nouvelle caisse reste : {objects:?}"
    );
    assert!(!objects.contains(&format!("{old_hash}.png")));

    if let (Some(r), Some(before)) = (gpu.as_mut(), before) {
        let mut reload = |id, path: &Path| {
            ImageData::from_png_file(path).and_then(|i| r.replace_texture(id, &i))
        };
        assert_eq!(textures.apply_sync(&second, &mut reload).unwrap(), 1);
        assert_eq!(textures.len(), 1, "même texture, rechargée en place");
        let after = render(&mut engine, r, &mut textures);
        let p = fill_pixel(&after);
        assert!(
            p[2] > 150 && p[0] < 80,
            "caisse bleue attendue, pixel {p:?}"
        );
        if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
            let png = side_by_side(&before, &after).to_png().unwrap();
            std::fs::write(Path::new(&dir).join("phase12_avant_apres.png"), png).unwrap();
        }
    }
    drop(streamer);
    drop(asset_server);
    for dir in [server_assets, client_local, cache_dir] {
        let _ = std::fs::remove_dir_all(dir);
    }
}
