//! Validation phase 134 : le même projet donne un paquet PC et un paquet mobile, chacun avec
//! ses textures compressées.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use se_build::{BuildOptions, DistPlatform, MobileBuildOptions, build, build_mobile, mount_pak};
use se_render::ktx2::TextureFormat;
use se_render::{ImageData, ModelData};

const SIDE: u32 = 128;

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("se_textures_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Image de test : un dégradé, transparent ou non.
fn picture(alpha: bool) -> Vec<u8> {
    let rgba: Vec<u8> = (0..SIDE * SIDE)
        .flat_map(|i| {
            let (x, y) = ((i % SIDE) as u8, (i / SIDE) as u8);
            [x * 2, y * 2, 90, if alpha { 255 - x } else { 255 }]
        })
        .collect();
    se_assetpipe::encode_png(SIDE, SIDE, &rgba).unwrap()
}

fn normal_map() -> Vec<u8> {
    let rgba: Vec<u8> = (0..SIDE * SIDE)
        .flat_map(|i| {
            let slope = |v: u32| 0.5 * (v as f32 * 0.2).sin();
            let (x, y) = (slope(i % SIDE), slope(i / SIDE));
            let z = (1.0 - x * x - y * y).sqrt();
            let byte = |v: f32| ((v + 1.0) * 127.5).round() as u8;
            [byte(x), byte(y), byte(z), 255]
        })
        .collect();
    se_assetpipe::encode_png(SIDE, SIDE, &rgba).unwrap()
}

/// Image Radiance 64×64 : 4 fois la lumière d'un écran.
fn hdr() -> Vec<u8> {
    let mut file = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 64 +X 64\n".to_vec();
    file.extend([32_u8, 64, 128, 131].repeat(64 * 64));
    file
}

/// Un triangle avec une texture de couleur, en `.glb`.
fn model(png: &[u8]) -> Vec<u8> {
    let mut bin: Vec<u8> = Vec::new();
    for v in [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
        bin.extend(v.to_le_bytes());
    }
    for v in [0.0_f32, 0.0, 1.0, 0.0, 0.0, 1.0] {
        bin.extend(v.to_le_bytes());
    }
    bin.extend(png);
    let json = serde_json::json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "mesh": 0 }],
        "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0, "TEXCOORD_0": 1 }, "material": 0 }] }],
        "materials": [{ "pbrMetallicRoughness": { "baseColorTexture": { "index": 0 } } }],
        "textures": [{ "source": 0 }],
        "images": [{ "bufferView": 2, "mimeType": "image/png" }],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0] },
            { "bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC2" }
        ],
        "bufferViews": [
            { "buffer": 0, "byteOffset": 0, "byteLength": 36 },
            { "buffer": 0, "byteOffset": 36, "byteLength": 24 },
            { "buffer": 0, "byteOffset": 60, "byteLength": png.len() }
        ],
        "buffers": [{ "byteLength": bin.len() }]
    });
    let mut json = serde_json::to_vec(&json).unwrap();
    json.resize(json.len().next_multiple_of(4), b' ');
    bin.resize(bin.len().next_multiple_of(4), 0);
    let total = 28 + json.len() + bin.len();
    let mut out = b"glTF".to_vec();
    out.extend(2_u32.to_le_bytes());
    out.extend((total as u32).to_le_bytes());
    for (kind, chunk) in [(b"JSON", &json), (b"BIN\0", &bin)] {
        out.extend((chunk.len() as u32).to_le_bytes());
        out.extend(kind);
        out.extend(chunk.iter());
    }
    out
}

/// Projet avec une image opaque, une transparente, une normal map, une image HDR et un modèle.
fn project(root: &Path) -> PathBuf {
    let assets = root.join("assets");
    let write = |rel: &str, bytes: &[u8]| {
        let path = assets.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    };
    write("img/fond.png", &picture(false));
    write("img/vitre.png", &picture(true));
    write("img/fond_n.png", &normal_map());
    write("img/ciel.hdr", &hdr());
    write("models/panneau.glb", &model(&picture(false)));
    write(
        "scenes/main.sescene",
        br#"{"version": 2, "entities": [
            {"id": 1, "components": {
                "Sprite": {"image": "img/fond.png", "size": [4, 4], "region": [0, 0, 128, 128]},
                "SpriteNormal": {"image": "img/fond_n.png"}}},
            {"id": 2, "components": {"Sprite": {"image": "img/vitre.png", "size": [4, 4], "region": [0, 0, 64, 64]}}},
            {"id": 3, "components": {"Sprite": {"image": "img/ciel.hdr", "size": [9, 9]}}},
            {"id": 4, "components": {"Model": {"path": "models/panneau.glb"}}}
        ]}"#,
    );
    let path = root.join("jeu.seproj");
    std::fs::write(
        &path,
        "version = 1\nname = \"Jeu\"\nfilter = \"linear\"\nstart_scene = \"scenes/main.sescene\"\n\
         [pipeline]\natlas = false\n",
    )
    .unwrap();
    path
}

/// Format de chaque texture du paquet, après l'avoir relue comme le ferait le jeu.
fn formats(pak: &Path, cache: &Path) -> BTreeMap<&'static str, TextureFormat> {
    let mounted = mount_pak(pak, cache).unwrap();
    let assets = mounted.assets_dir();
    let mut out = BTreeMap::new();
    for name in ["fond", "vitre", "fond_n", "ciel"] {
        let image = ImageData::from_file(assets.join(format!("img/{name}.ktx2"))).unwrap();
        out.insert(name, image.compressed_format().unwrap());
        assert!(!assets.join(format!("img/{name}.png")).exists(), "{name}");
    }
    let model = ModelData::from_glb_file(assets.join("models/panneau.glb")).unwrap();
    assert_eq!(model.meshes[0].vertices.len(), 3);
    assert_eq!(model.meshes[0].vertices[1].position, [1.0, 0.0, 0.0]);
    let texture = &model.images[0];
    out.insert("panneau", texture.compressed_format().unwrap());
    // Les images de moitié en moitié sont dans le fichier : 64 et 32 pixels.
    let sides: Vec<u32> = se_render::image_pyramid(texture)
        .iter()
        .map(ImageData::width)
        .collect();
    assert_eq!(sides, [64, 32]);
    // L'image affichée reste celle du projet.
    let want = ImageData::from_png_bytes(&picture(false), "fond").unwrap();
    for (a, b) in texture.rgba().iter().zip(want.rgba()) {
        assert!(a.abs_diff(*b) <= 8, "{a} au lieu de {b}");
    }
    // La scène désigne les fichiers convertis.
    let scene = std::fs::read_to_string(mounted.start_scene()).unwrap();
    for name in ["fond", "vitre", "fond_n", "ciel"] {
        assert!(scene.contains(&format!("img/{name}.ktx2")), "{scene}");
    }
    out
}

#[test]
fn one_project_gives_a_pc_package_and_a_mobile_package() {
    use TextureFormat as F;
    let root = temp("two");
    let project = project(&root);
    let runtime = root.join("client");
    std::fs::write(&runtime, b"moteur").unwrap();
    let pc = build(&BuildOptions {
        project: project.clone(),
        out: root.join("pc"),
        steam: false,
        target: None,
        platform: Some(DistPlatform::Windows),
        runtime: Some(runtime),
        workspace: root.clone(),
        optimize: true,
    })
    .unwrap();
    let found = formats(&pc.game_dir.join("data.sepak"), &root.join("cache-pc"));
    let want = [
        ("ciel", F::Bc6hUfloat),
        ("fond", F::Bc7Srgb),
        ("fond_n", F::Bc5Unorm),
        ("panneau", F::Bc7Srgb),
        ("vitre", F::Bc7Srgb),
    ];
    assert_eq!(found, BTreeMap::from(want));
    assert!(pc.summary().contains("BC5"), "{}", pc.summary());

    let mobile = |textures: Option<&str>, name: &str| {
        let report = build_mobile(&MobileBuildOptions {
            project: project.clone(),
            out: root.join(name),
            workspace: root.clone(),
            textures: textures.map(str::to_owned),
        })
        .unwrap();
        assert_eq!(report.pipeline.textures.len(), 5, "{}", report.summary());
        let formats = formats(&report.pak_path, &root.join(format!("cache-{name}")));
        (report, formats)
    };
    let (astc, found) = mobile(None, "mobile");
    let want = [
        ("ciel", F::Rgb9e5Ufloat),
        ("fond", F::Astc4x4Srgb),
        ("fond_n", F::Astc4x4Unorm),
        ("panneau", F::Astc4x4Srgb),
        ("vitre", F::Astc4x4Srgb),
    ];
    assert_eq!(found, BTreeMap::from(want));
    assert_ne!(astc.pak.hash, pc.pak.hash);
    assert!(root.join("mobile/build_report.txt").is_file());

    let (_, found) = mobile(Some("etc2"), "etc2");
    let want = [
        ("ciel", F::Rgb9e5Ufloat),
        ("fond", F::Etc2RgbSrgb),
        ("fond_n", F::EacRgUnorm),
        ("panneau", F::Etc2RgbSrgb),
        ("vitre", F::Etc2RgbaSrgb),
    ];
    assert_eq!(found, BTreeMap::from(want));

    // L'application Android (phase 147) embarque exactement ce paquet mobile.
    se_platform::paths::set_base_dir(root.join("utilisateur"));
    let library = root.join("libfausse.so");
    std::fs::write(&library, b"moteur").unwrap();
    let apk = build(&BuildOptions {
        project: project.clone(),
        out: root.join("apk"),
        steam: false,
        target: None,
        platform: Some(DistPlatform::Android),
        runtime: Some(library),
        workspace: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."),
        optimize: true,
    })
    .unwrap();
    assert_eq!(apk.pak.hash, astc.pak.hash);

    // Un second build du même projet relit le cache et donne le même paquet.
    let (again, _) = mobile(None, "mobile");
    assert_eq!(again.pak.hash, astc.pak.hash);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn sheets_and_project_settings_are_followed() {
    let root = temp("settings");
    let path = project(&root);
    let assets = root.join("assets");
    // Le fond et le modèle restent en PNG : réglage de leur fiche.
    for rel in ["img/fond.png", "models/panneau.glb"] {
        let settings = se_core::ImportSettings {
            compress: Some("png".to_owned()),
            ..Default::default()
        };
        se_assetpipe::ids::plan_settings(&assets, rel, settings)
            .unwrap()
            .apply()
            .unwrap();
    }
    let options = |textures: Option<&str>| MobileBuildOptions {
        project: path.clone(),
        out: root.join("mobile"),
        workspace: root.clone(),
        textures: textures.map(str::to_owned),
    };
    let report = build_mobile(&options(None)).unwrap();
    let mut outputs: Vec<&str> = report
        .pipeline
        .textures
        .iter()
        .map(|t| t.output.as_str())
        .collect();
    outputs.sort_unstable();
    assert_eq!(
        outputs,
        ["img/ciel.ktx2", "img/fond_n.ktx2", "img/vitre.ktx2"]
    );

    let error = build_mobile(&options(Some("dxt"))).unwrap_err().to_string();
    assert!(error.contains("astc, etc2"), "{error}");
    let _ = std::fs::remove_dir_all(&root);
}
