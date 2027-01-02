//! Images des modèles compressées à côté du jeu : quatre fois moins de mémoire vidéo sans
//! relancer, la même image à l'écran, et un original gardé quand la compression se verrait.
//!
//! Un seul test : le cache des assets préparés vaut pour tout le programme.
#![allow(clippy::unwrap_used)]

use std::time::{Duration, Instant};

use glam::{Mat4, Vec3};
use se_render::{
    Camera3d, Frame3d, ImageData, ModelData, ModelInstance, OffscreenRenderer, PostSettings,
    Quality, images_to_lighten, set_prepared_cache_dir,
};

/// Cube de 1 m dont la couleur est `image`, tel qu'un logiciel 3D l'écrit.
fn cube_glb(image: &ImageData) -> Vec<u8> {
    let cube = ModelData::cube(1.0, [1.0; 4]);
    let mesh = &cube.meshes[0];
    let mut bin: Vec<u8> = Vec::new();
    let mut views = Vec::new();
    let mut view = |bytes: &[u8]| {
        views.push(serde_json::json!({
            "buffer": 0, "byteOffset": bin.len(), "byteLength": bytes.len()
        }));
        bin.extend_from_slice(bytes);
        bin.resize(bin.len().next_multiple_of(4), 0);
    };
    let floats =
        |values: Vec<f32>| -> Vec<u8> { values.iter().flat_map(|v| v.to_le_bytes()).collect() };
    view(&floats(
        mesh.vertices.iter().flat_map(|v| v.position).collect(),
    ));
    view(&floats(
        mesh.vertices.iter().flat_map(|v| v.normal).collect(),
    ));
    view(&floats(mesh.vertices.iter().flat_map(|v| v.uv).collect()));
    let indices: Vec<u8> = mesh.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
    view(&indices);
    view(&image.to_png().unwrap());
    let n = mesh.vertices.len();
    let json = serde_json::json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{
            "attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2},
            "indices": 3, "material": 0
        }]}],
        "materials": [{"pbrMetallicRoughness": {
            "baseColorTexture": {"index": 0}, "metallicFactor": 0.0
        }}],
        "textures": [{"source": 0}],
        "images": [{"bufferView": 4, "mimeType": "image/png"}],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": n, "type": "VEC3",
             "min": [-0.5, -0.5, -0.5], "max": [0.5, 0.5, 0.5]},
            {"bufferView": 1, "componentType": 5126, "count": n, "type": "VEC3"},
            {"bufferView": 2, "componentType": 5126, "count": n, "type": "VEC2"},
            {"bufferView": 3, "componentType": 5125, "count": mesh.indices.len(),
             "type": "SCALAR"},
        ],
        "bufferViews": views,
        "buffers": [{"byteLength": bin.len()}],
    });
    let mut text = json.to_string().into_bytes();
    text.resize(text.len().next_multiple_of(4), b' ');
    let mut glb = b"glTF".to_vec();
    let size = |n: usize| (n as u32).to_le_bytes();
    glb.extend(size(2));
    glb.extend(size(12 + 8 + text.len() + 8 + bin.len()));
    glb.extend(size(text.len()));
    glb.extend(b"JSON");
    glb.extend(text);
    glb.extend(size(bin.len()));
    glb.extend(b"BIN\0");
    glb.extend(bin);
    glb
}

/// Motif doux, comme un mur peint ; `rough` : du bruit, que la compression abîme, assez grand
/// pour occuper le fil qui compresse pendant que le jeu s'ouvre.
fn picture(rough: bool) -> ImageData {
    let side = if rough { 2048 } else { 256 };
    let mut seed = 77_u32;
    let pixels = (0..side * side).flat_map(|i| {
        let (x, y) = ((i % side) as f32, (i / side) as f32);
        let wave = |k: f32| (127.0 + 90.0 * (x * k).sin() * (y * 0.03).cos()) as u8;
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        if rough {
            [
                (seed >> 8) as u8,
                (seed >> 16) as u8,
                (seed >> 24) as u8,
                255,
            ]
        } else {
            [wave(0.02), wave(0.05), 90, 255]
        }
    });
    ImageData::from_rgba(side, side, pixels.collect()).unwrap()
}

fn wait() {
    let start = Instant::now();
    while images_to_lighten() > 0 {
        assert!(start.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn images_get_lighter_while_the_game_runs_and_look_the_same() {
    let (soft, rough) = (cube_glb(&picture(false)), cube_glb(&picture(true)));
    let read = |glb: &[u8]| ModelData::from_glb_bytes(glb, "cube").unwrap();
    let packed = |model: &ModelData| model.images[0].compressed_format().is_some();

    let mut gpu = OffscreenRenderer::new(160, 90).ok();
    let mut post = PostSettings::preset(Quality::Low);
    post.streaming.keep_seconds = 1e6;
    let camera = Camera3d::look_at(Vec3::new(0.9, 0.8, 1.4), Vec3::ZERO);
    let draw = |r: &mut OffscreenRenderer, id| {
        let instances = [ModelInstance::new(id, Mat4::IDENTITY)];
        let frame = Frame3d {
            post: post.clone(),
            ..Frame3d::new(camera, &instances)
        };
        r.render_3d(&frame).unwrap()
    };

    // Sans cache (captures, tests), toujours les pixels d'origine.
    let plain = read(&soft);
    assert!(!packed(&plain));
    assert_eq!(images_to_lighten(), 0);
    let original = plain.images[0].rgba().to_vec();
    let before = gpu.as_mut().map(|r| {
        let id = r.load_model(&plain).unwrap();
        draw(r, id)
    });
    drop((plain, gpu.take()));

    let dir = std::env::temp_dir().join(format!("se_images_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    set_prepared_cache_dir(Some(dir.clone()));
    gpu = OffscreenRenderer::new(160, 90).ok();
    if let Some(r) = &mut gpu {
        r.renderer_3d().unwrap();
    }
    // Le bruit passe d'abord : l'image douce est encore entière à l'ouverture.
    let noisy = read(&rough);
    let (first, twin) = (read(&soft), read(&soft));
    let opened = gpu.as_mut().map(|r| {
        let id = r.load_model(&first).unwrap();
        (id, r.renderer_3d().unwrap().model_memory())
    });
    assert_eq!(
        first.images[0].rgba().as_ptr(),
        twin.images[0].rgba().as_ptr(),
        "la même image est deux fois en mémoire"
    );
    wait();

    // Le jeu déjà ouvert échange ses textures.
    if let (Some(r), Some(before), Some((id, full))) = (&mut gpu, before, opened) {
        draw(r, id);
        let after = draw(r, id);
        let lighter = r.renderer_3d().unwrap().model_memory();
        let features = r.gpu_and_renderer_3d().unwrap().0.device.features();
        if features.contains(wgpu::Features::TEXTURE_COMPRESSION_BC) {
            let (full, lighter) = (full[0].video, lighter[0].video);
            assert!(lighter * 3 < full, "mémoire vidéo : {full} puis {lighter}");
        }
        // Quelques pixels d'arête changent plus : compressée, l'image a ses versions réduites.
        let gaps: Vec<u8> = (before.rgba().iter().zip(after.rgba()))
            .map(|(a, b)| a.abs_diff(*b))
            .collect();
        let mean = gaps.iter().map(|g| f64::from(*g)).sum::<f64>() / gaps.len() as f64;
        let seen = gaps.iter().filter(|g| **g > 4).count();
        assert!(
            mean < 0.5 && seen * 500 < gaps.len(),
            "écart moyen de {mean} sur 255, {seen} valeurs à plus de 4"
        );
    }

    // Au lancement suivant, l'image est lue compressée, et le bruit garde ses pixels.
    drop((first, twin, gpu));
    let noise = noisy.images[0].rgba().to_vec();
    drop(noisy);
    let (again, noisy) = (read(&soft), read(&rough));
    assert!(packed(&again) && !packed(&noisy));
    assert_eq!(images_to_lighten(), 0, "une image refusée est réessayée");
    assert_eq!(noisy.images[0].rgba(), noise);
    let gap = (again.images[0].rgba().iter().zip(&original))
        .map(|(a, b)| f64::from(a.abs_diff(*b)).powi(2))
        .sum::<f64>()
        / original.len() as f64;
    assert!(gap < 10.4, "erreur quadratique de {gap} (38 dB : 10,3)");
    set_prepared_cache_dir(None);
    let _ = std::fs::remove_dir_all(&dir);
}
