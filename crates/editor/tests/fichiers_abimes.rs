//! Chasse aux bugs (phase 107) : un fichier de jeu abîmé (disque, téléchargement coupé, mod,
//! édition à la main) est refusé avec un message ou lu quand même, jamais fatal. Chaque format
//! part d'un vrai fichier, abîmé des centaines de fois : octets changés, coupures, nombres
//! démesurés. Le contenu accepté est aussi utilisé.
//!
//! `SE_FORMAT=<nom>` limite à un format, `SE_FORMAT_GRAINE=N` change les tirages,
//! `SE_FORMAT_ESSAIS=N` leur nombre. Un essai qui échoue est gardé dans le dossier temporaire.

#![allow(clippy::unwrap_used)]

use se_assetpipe::textures::{TextureTarget, TextureUsage, rgba_to_ktx2};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::{DVec3, Vec3};
use serde_json::json;

/// Un fichier abîmé plus long à lire fige la fenêtre.
const TOO_SLOW: Duration = Duration::from_secs(3);

/// Temps donné à chaque format quand le nombre d'essais n'est pas imposé.
const BUDGET: Duration = Duration::from_secs(1);

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

const NUMBERS: [&str; 14] = [
    "0",
    "-1",
    "1",
    "0.0",
    "1e30",
    "-1e30",
    "3.4e38",
    "1e-30",
    "4294967295",
    "4294967296",
    "18446744073709551615",
    "-9223372036854775808",
    "1e300",
    "65536",
];

/// Remplace un nombre du texte, pris au hasard.
fn break_number(text: &str, rng: &mut Rng) -> String {
    let bytes = text.as_bytes();
    let digit = |i: usize| bytes.get(i).is_some_and(u8::is_ascii_digit);
    let start = rng.below(bytes.len());
    let Some(mut from) = (start..bytes.len()).chain(0..start).find(|i| digit(*i)) else {
        return text.to_owned();
    };
    let part = |i: usize| digit(i) || bytes.get(i).is_some_and(|b| b"-+.eE".contains(b));
    while from > 0 && part(from - 1) {
        from -= 1;
    }
    let mut to = from;
    while part(to) {
        to += 1;
    }
    let number = NUMBERS[rng.below(NUMBERS.len())];
    format!("{}{number}{}", &text[..from], &text[to..])
}

fn break_bytes(bytes: &mut Vec<u8>, rng: &mut Rng) {
    if bytes.is_empty() {
        return;
    }
    // La moitié des coups portent sur l'en-tête, où vivent tailles et décalages.
    let place = |bytes: &[u8], rng: &mut Rng| {
        let end = if rng.next().is_multiple_of(2) {
            bytes.len().min(256)
        } else {
            bytes.len()
        };
        rng.below(end)
    };
    match rng.below(6) {
        0 => bytes.truncate(rng.below(bytes.len())),
        1 | 2 => {
            let i = place(bytes, rng);
            bytes[i] = rng.next() as u8;
        }
        3 => {
            let i = place(bytes, rng);
            let value: u32 = [0, 1, 0x7FFF_FFFF, u32::MAX, 0xFFFF, 0x0100_0000][rng.below(6)];
            for (k, b) in value.to_le_bytes().into_iter().enumerate() {
                if let Some(slot) = bytes.get_mut(i + k) {
                    *slot = b;
                }
            }
        }
        4 => {
            let from = rng.below(bytes.len());
            let to = (from + rng.below(64)).min(bytes.len());
            bytes.drain(from..to);
        }
        _ => {
            let i = place(bytes, rng);
            bytes[i] ^= 1 << rng.below(8);
        }
    }
}

/// `.glb` : un nombre de la partie JSON est changé, les tailles restent justes.
fn break_glb(bytes: &[u8], rng: &mut Rng) -> Option<Vec<u8>> {
    let len = u32::from_le_bytes(bytes.get(12..16)?.try_into().ok()?) as usize;
    let json = std::str::from_utf8(bytes.get(20..20 + len)?).ok()?;
    let mut json = break_number(json, rng).trim_end().to_owned();
    while !json.len().is_multiple_of(4) {
        json.push(' ');
    }
    let mut out = bytes[..12].to_vec();
    out.extend((json.len() as u32).to_le_bytes());
    out.extend(&bytes[16..20]);
    out.extend(json.as_bytes());
    out.extend(&bytes[20 + len..]);
    let total = out.len() as u32;
    out[8..12].copy_from_slice(&total.to_le_bytes());
    Some(out)
}

fn damaged(sample: &[u8], rng: &mut Rng) -> Vec<u8> {
    if sample.starts_with(b"glTF")
        && !rng.next().is_multiple_of(4)
        && let Some(out) = break_glb(sample, rng)
    {
        return out;
    }
    if !rng.next().is_multiple_of(4)
        && let Ok(text) = std::str::from_utf8(sample)
    {
        let mut text = break_number(text, rng);
        if rng.next().is_multiple_of(3) {
            text = break_number(&text, rng);
        }
        return text.into_bytes();
    }
    let mut bytes = sample.to_vec();
    for _ in 0..=rng.below(3) {
        break_bytes(&mut bytes, rng);
    }
    bytes
}

type Reader = Box<dyn Fn(&[u8]) -> Result<(), String>>;

const PREFAB: &str = r#"{"version": 2, "entities": [{"name": "caisse", "components": {
    "Sprite": {"image": "caisse.png", "size": [2.0, 1.0]},
    "Transform": {"translation": [0.0, 0.5], "rotation": 0.0, "scale": [1.0, 1.0]}}}]}"#;

const SCENE: &str = r#"{"version": 2, "entities": [{"id": 1, "components": {"Name": "a",
    "Transform": {"translation": [1.0, 2.0]}}}]}"#;

struct Format {
    name: &'static str,
    samples: Vec<Vec<u8>>,
    read: Reader,
}

fn text(bytes: &[u8]) -> Result<&str, String> {
    std::str::from_utf8(bytes).map_err(|e| e.to_string())
}

fn formats(assets: &Path, scratch: &Path) -> Vec<Format> {
    let file = |rel: &str| std::fs::read(assets.join(rel)).unwrap();
    let every = |ext: &str| -> Vec<Vec<u8>> {
        let mut stack = vec![assets.to_owned(), assets.join("../examples")];
        let mut paths: Vec<PathBuf> = Vec::new();
        while let Some(dir) = stack.pop() {
            for path in std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()) {
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|e| e == ext) {
                    paths.push(path);
                }
            }
        }
        paths.sort();
        paths.iter().map(|p| std::fs::read(p).unwrap()).collect()
    };
    let small = |mut all: Vec<Vec<u8>>, max: usize| -> Vec<Vec<u8>> {
        all.retain(|b| b.len() < max);
        assert!(!all.is_empty());
        all
    };
    let person = file("models/personnage.glb");
    let skeleton = Arc::new(se_anim::skeleton::skeleton_from_glb_bytes(&person).unwrap());
    let mut list: Vec<Format> = Vec::new();
    let mut add = |name, samples: Vec<Vec<u8>>, read: Reader| {
        list.push(Format {
            name,
            samples,
            read,
        });
    };
    add(
        "glb",
        small(every("glb"), 400_000),
        Box::new(|b| {
            let skeleton = se_anim::skeleton::skeleton_from_glb_bytes(b);
            se_render::ModelData::from_glb_bytes(b, "essai.glb").map_err(|e| e.to_string())?;
            skeleton.map(|_| ())
        }),
    );
    add(
        "png",
        small(every("png"), 200_000),
        Box::new(|b| {
            let _ = se_pixel::Canvas::from_png(b);
            se_render::ImageData::from_png_bytes(b, "essai.png")
                .map(|_| ())
                .map_err(|e| e.to_string())
        }),
    );
    let pixels: Vec<u8> = (0..32 * 32 * 4).map(|i| (i * 7) as u8).collect();
    add(
        "ktx2",
        // Phase 134 : formats du PC et des téléphones, avec les images réduites.
        [
            TextureTarget::Pc,
            TextureTarget::Mobile,
            TextureTarget::MobileEtc2,
        ]
        .map(|target| {
            rgba_to_ktx2((32, 32), &pixels, target, TextureUsage::Color, true)
                .unwrap()
                .0
        })
        .to_vec(),
        Box::new(|b| {
            se_render::ImageData::from_ktx2_bytes(b, "essai.ktx2")
                .map(|_| ())
                .map_err(|e| e.to_string())
        }),
    );
    let sound = scratch.join("essai.ogg");
    add(
        "ogg",
        small(every("ogg"), 60_000),
        Box::new(move |b| {
            std::fs::write(&sound, b).unwrap();
            let mut audio = se_audio::AudioEngine::new_silent().unwrap();
            audio
                .play(se_audio::Bus::Effects, &sound)
                .map_err(|e| e.to_string())?;
            audio.render_silent(4);
            Ok(())
        }),
    );
    let font = assets.join("fonts/Manrope.ttf");
    let font = if font.exists() {
        font
    } else {
        std::fs::read_dir(assets.join("fonts"))
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().is_some_and(|e| e == "ttf"))
            .unwrap()
    };
    add(
        "seui",
        every("seui"),
        Box::new(move |b| {
            let doc = se_ui::ScreenDoc::parse(text(b)?, "essai.seui").map_err(|e| e.to_string())?;
            let mut ui = se_ui::Ui::new(se_ui::Font::from_file(&font).unwrap());
            se_ui::build_screen(&mut ui, &doc, &|_| None, &|_| None).map_err(|e| e.to_string())?;
            ui.layout(1280.0, 720.0).map_err(|e| e.to_string())
        }),
    );
    add(
        "sesprite",
        every("sesprite"),
        Box::new(|b| {
            let doc = se_pixel::SpriteDoc::from_json(text(b)?, "essai.sesprite")
                .map_err(|e| e.to_string())?;
            for frame in 0..doc.frames.len().min(4) {
                doc.flatten(frame).map_err(|e| e.to_string())?;
            }
            Ok(())
        }),
    );
    add(
        "seanimgraph",
        every("seanimgraph"),
        Box::new(|b| {
            let asset = se_anim::AnimGraphAsset::from_json(text(b)?)?;
            let mut graph = se_anim::AnimGraph::new("essai.seanimgraph");
            for _ in 0..5 {
                graph.advance(&asset, 0.05, &|_| None);
            }
            Ok(())
        }),
    );
    let (clip, _) = se_anim::pantin::from_text(
        "il marche puis salue de la main",
        &skeleton,
        "models/personnage.glb",
        "essai",
        2.0,
    )
    .unwrap();
    add(
        "seclip",
        vec![clip.to_json().into_bytes()],
        Box::new(move |b| {
            let clip = se_anim::AuthoredClip::from_json(text(b)?, "essai.seclip")?;
            for t in [0.0, 0.5, 1e9] {
                clip.pose_at(&skeleton, t)?;
            }
            se_anim::pantin::bake(&clip, &skeleton).map(|_| ())
        }),
    );
    let mut cine = se_cine::Cinematic::new("essai", 5.0, 30).unwrap();
    for (t, height) in [(0.0, 5.0), (4.0, 12.0)] {
        let key = serde_json::json!({ "t": t, "value": height });
        cine.add_camera_key("view_height", serde_json::from_value(key).unwrap())
            .unwrap();
    }
    cine.add_event(1.0, "début").unwrap();
    add(
        "secine",
        vec![cine.to_json().into_bytes()],
        Box::new(|b| {
            let cine = se_cine::Cinematic::from_json(text(b)?, "essai.secine")
                .map_err(|e| e.to_string())?;
            let _ = cine.frame_count(30);
            for t in [-1.0, 0.0, 2.5, 1e12] {
                let _ = cine.camera_at(t);
                let _ = cine.sample_tracks(t);
                let _ = cine.events_between(0.0, t).count();
            }
            Ok(())
        }),
    );
    let kit = se_populate::default_kit();
    let graphs = ["un niveau de plateforme 2D", "un donjon de 8 salles"];
    add(
        "seproc",
        graphs
            .iter()
            .map(|t| {
                let mut made = se_proc::graph_from_text(t, 3);
                // Un terrain de 1,5 km, même intact, prend deux secondes sans optimisation : sur un
                // petit, on voit ce que coûte l'abîme lui-même, et bien plus de fichiers y passent.
                for node in &mut made.graph.nodes {
                    if let Some(size) = node.params.get_mut("size").filter(|s| s.is_number()) {
                        *size = 256.0.into();
                    }
                }
                made.graph.to_json().into_bytes()
            })
            .collect(),
        Box::new(move |b| {
            let graph = se_proc::ProcGraph::from_json(text(b)?).map_err(|e| e.to_string())?;
            se_proc::run_graph(&graph, None, &kit)
                .map(|_| ())
                .map_err(|e| e.to_string())
        }),
    );
    let mut relief =
        se_terrain::Relief::flat("essai", Vec3::splat(-16.0), Vec3::splat(16.0), 0.5, 16, 0.0)
            .unwrap();
    let op = serde_json::json!({ "mode": "dig", "shape": { "sphere": {
        "center": [0.0, 0.0, 0.0], "radius": 4.0 } } });
    if let Ok(op) = serde_json::from_value(op) {
        relief.sculpt(op).unwrap();
    }
    add(
        "serelief",
        vec![relief.to_json().unwrap().into_bytes()],
        Box::new(|b| {
            let relief = se_terrain::Relief::from_json(text(b)?, "essai.serelief")
                .map_err(|e| e.to_string())?;
            for p in [Vec3::ZERO, Vec3::splat(9.0), Vec3::splat(1e9)] {
                let _ = relief.ground_below(p.x, p.y, p.z);
                let _ = relief.normal_at(p);
            }
            for key in relief
                .chunks_touching(Vec3::splat(-1.0), Vec3::ONE)
                .iter()
                .take(2)
            {
                let _ = se_terrain::relief_chunk_mesh(&relief, *key);
            }
            Ok(())
        }),
    );
    let path = [
        DVec3::ZERO,
        DVec3::new(5.0, 0.0, 0.0),
        DVec3::new(5.0, 0.0, 5.0),
    ];
    let trail = se_trail::TrailFile::from_waypoints(
        "essai",
        se_trail::TrailKind::parse("vehicle").unwrap(),
        20.0,
        &path,
        &[8.0],
    )
    .unwrap();
    add(
        "setrail",
        vec![trail.to_json().into_bytes()],
        Box::new(|b| {
            let trail = se_trail::TrailFile::from_json(text(b)?, "essai.setrail")
                .map_err(|e| e.to_string())?;
            let lengths = trail.cumulative_lengths();
            for t in [-1.0, 0.0, 0.1, 1e30] {
                let _ = trail.sample_at(t);
                let _ = trail.at_distance(&lengths, t);
            }
            Ok(())
        }),
    );
    let spec = String::from_utf8(file("resources/mini-vie/data/villageois.sebrain")).unwrap();
    add(
        "sebrain",
        vec![spec.clone().into_bytes()],
        Box::new(|b| {
            se_brain::BrainSpec::from_toml_str(text(b)?, "essai.sebrain")
                .map(|_| ())
                .map_err(|e| e.to_string())
        }),
    );
    let spec = se_brain::BrainSpec::from_toml_str(&spec, "essai.sebrain").unwrap();
    add(
        "sebrain.bin",
        vec![file("resources/mini-vie/data/villageois.sebrain.bin")],
        Box::new(move |b| {
            se_brain::Network::from_bytes(b, &spec, "essai.sebrain.bin")
                .map(|_| ())
                .map_err(|e| e.to_string())
        }),
    );
    add(
        "seprefab",
        vec![PREFAB.as_bytes().to_vec()],
        Box::new(move |b| {
            se_core::PrefabFile::from_json(text(b)?, "essai.seprefab")
                .map(|_| ())
                .map_err(|e| e.to_string())
        }),
    );
    add(
        "seproj",
        every("seproj"),
        Box::new(|b| {
            se_build::ProjectFile::from_toml(text(b)?, "essai.seproj")
                .map(|_| ())
                .map_err(|e| e.to_string())
        }),
    );
    list
}

/// Fichiers de jeu, de personnages, de mods et de réglages.
fn game_formats(assets: &Path, scratch: &Path) -> Vec<Format> {
    let file = |rel: &str| std::fs::read(assets.join(rel)).unwrap();
    let json = |value: serde_json::Value| vec![value.to_string().into_bytes()];
    let mut list: Vec<Format> = Vec::new();
    let mut add = |name, samples: Vec<Vec<u8>>, read: Reader| {
        list.push(Format {
            name,
            samples,
            read,
        });
    };
    let tmx = assets.join("../crates/tilemap/tests/data");
    add(
        "tmx",
        vec![std::fs::read(tmx.join("village.tmx")).unwrap()],
        Box::new(move |b| {
            let options = se_tilemap::TmxOptions::default();
            let map =
                se_tilemap::import_tmx_str(text(b)?, &tmx, &options).map_err(|e| e.to_string())?;
            for (_, layer) in &map.layers {
                let _ = se_tilemap::tile_quads(layer, (64, 64));
                let _ = se_tilemap::map_bounds(layer);
                let _ = se_tilemap::occluder_rects(layer);
            }
            Ok(())
        }),
    );
    add(
        "sepalette",
        vec![se_pixel::Palette::simple16().to_json().into_bytes()],
        Box::new(|b| {
            se_pixel::Palette::from_json(text(b)?, "essai.sepalette")
                .map(|_| ())
                .map_err(|e| e.to_string())
        }),
    );
    add(
        "semodpack",
        vec![se_mods::ModPack::new("pack", "jeu").to_toml().into_bytes()],
        Box::new(|b| {
            se_mods::ModPack::from_toml(text(b)?, "essai.semodpack")
                .map(|_| ())
                .map_err(|e| e.to_string())
        }),
    );
    add(
        "mod.toml",
        vec![
            se_mods::ModManifest::new("fr.essai", "Essai", "jeu")
                .to_toml()
                .into_bytes(),
        ],
        Box::new(|b| {
            let manifest =
                se_mods::ModManifest::from_toml(text(b)?, "mod.toml").map_err(|e| e.to_string())?;
            se_mods::load_order(&[&manifest])
                .map(|_| ())
                .map_err(|e| e.to_string())
        }),
    );
    add(
        "seres",
        vec![
            se_resources::ResourceManifest::new("essai")
                .to_toml()
                .into_bytes(),
        ],
        Box::new(|b| {
            se_resources::ResourceManifest::from_toml(text(b)?, "essai.seres")
                .map(|_| ())
                .map_err(|e| e.to_string())
        }),
    );
    add(
        "seserver",
        vec![file("server.seserver"), file("ville_rp.seserver")],
        Box::new(|b| {
            se_net::ServerConfig::from_toml(text(b)?, "essai.seserver")
                .map(|_| ())
                .map_err(|e| e.to_string())
        }),
    );
    add(
        "input.toml",
        vec![file("pong/input.toml")],
        Box::new(|b| {
            se_input::InputMap::from_toml_str(text(b)?, Path::new("input.toml"))
                .map(|_| ())
                .map_err(|e| e.to_string())
        }),
    );
    let music = scratch.join("music.toml");
    add(
        "music.toml",
        vec![file("audio/music.toml")],
        Box::new(move |b| {
            std::fs::write(&music, b).unwrap();
            let config = se_audio::MusicConfig::load(&music).map_err(|e| e.to_string())?;
            let states: Vec<String> = config.states.iter().map(|s| s.name.clone()).collect();
            let mut director = se_audio::MusicDirector::new(config);
            for state in states {
                let _ = director.trigger(&state);
                let _ = director.request(&state, None);
                director.update(0.05);
                director.release(&state);
                director.update(1e9);
            }
            Ok(())
        }),
    );
    add(
        "catalog.json",
        vec![file("characters/catalog.json")],
        Box::new(|b| {
            let catalog = se_character::Catalog::from_json(text(b)?, "catalog.json")
                .map_err(|e| e.to_string())?;
            let character = se_character::Character::random(&catalog, 3);
            let _ = character.draw_parts(&catalog);
            let _ = character.validate(&catalog);
            Ok(())
        }),
    );
    let catalog = Arc::new(se_character::Catalog::load(assets).unwrap());
    let figures = [1, 2, 3]
        .map(|seed| serde_json::to_vec(&se_character::Figure::random(&catalog, seed)).unwrap());
    let dressed = Arc::clone(&catalog);
    add(
        "sefigure",
        figures.to_vec(),
        Box::new(move |b| {
            let figure: se_character::Figure =
                serde_json::from_slice(b).map_err(|e| e.to_string())?;
            figure.validate(&dressed).map_err(|e| e.to_string())?;
            let character = figure.to_character(&dressed);
            let _ = character.draw_parts(&dressed);
            Ok(())
        }),
    );
    let voice: Vec<f32> = (0..8_000).map(|i| (i as f32 * 0.2).sin() * 0.5).collect();
    let face = se_character::analyze_voice(&voice, 16_000);
    let path = scratch.join("essai.seface");
    add(
        "seface",
        vec![face.to_pretty_json().into_bytes()],
        Box::new(move |b| {
            std::fs::write(&path, b).unwrap();
            let clip = se_character::FaceClip::from_file(&path).map_err(|e| e.to_string())?;
            let mut character = se_character::Character::random(&catalog, 1);
            for t in [-1.0, 0.0, 0.1, clip.duration(), 1e30, f32::NAN] {
                let _ = clip.mouth_at(t);
                clip.apply_to(&mut character, &catalog, t);
            }
            Ok(())
        }),
    );
    add(
        "seflow",
        json(
            json!({"version": 1, "script": "essai.luau", "summary": "s", "steps": [
            {"id": "a", "title": "Début", "lines": [1, 2], "next": ["b"]},
            {"id": "b", "title": "Fin", "lines": [3, 4]}]}),
        ),
        Box::new(|b| {
            let flow = se_script::ScriptFlow::from_json(text(b)?, "essai.seflow")?;
            flow.validate(10)
        }),
    );
    let materials = std::fs::read_dir(assets.join("../crates/matter/data/materials"))
        .unwrap()
        .flatten()
        .map(|e| std::fs::read(e.path()).unwrap())
        .collect();
    add(
        "semat",
        materials,
        Box::new(|b| {
            let mut library = se_matter::Library::builtin()
                .map_err(|e| e.to_string())?
                .clone();
            library
                .add_text("essai.semat", text(b)?)
                .map(|_| ())
                .map_err(|e| e.to_string())
        }),
    );
    let mut engine = se_core::Engine::new(20.0).unwrap();
    let scene = scratch.join("essai.sescene");
    std::fs::write(&scene, SCENE).unwrap();
    engine.load_scene(&scene).unwrap();
    engine.start_recording(20, 7).unwrap();
    for _ in 0..5 {
        engine.tick();
    }
    let session = engine.stop_recording().unwrap().to_json().unwrap();
    let engine = std::cell::RefCell::new(engine);
    add(
        "sesession",
        vec![session.into_bytes()],
        Box::new(move |b| {
            let session = se_core::Session::from_json(text(b)?, "essai.sesession")
                .map_err(|e| e.to_string())?;
            let mut engine = engine.borrow_mut();
            engine
                .replay_session(&session, se_core::ReplayOptions::default())
                .map(|_| ())
                .map_err(|e| e.to_string())
        }),
    );
    let talk = scratch.join("talk");
    std::fs::create_dir_all(&talk).unwrap();
    let spec = String::from_utf8(file("talk/micro.setalk")).unwrap();
    let weights = file("talk/micro.setalk.bin");
    std::fs::write(talk.join("micro.setalk.bin"), &weights).unwrap();
    let dir = talk.clone();
    add(
        "setalk",
        vec![spec.clone().into_bytes()],
        Box::new(move |b| {
            std::fs::write(dir.join("essai.setalk"), b).unwrap();
            se_brain::talk::file::load_talk(&dir, "essai.setalk")
                .map(|_| ())
                .map_err(|e| e.to_string())
        }),
    );
    let intact = se_brain::sha256_hex(&weights);
    add(
        "setalk.bin",
        vec![weights],
        Box::new(move |b| {
            std::fs::write(talk.join("abime.bin"), b).unwrap();
            let spec = spec
                .replace(&intact, &se_brain::sha256_hex(b))
                .replace("micro.setalk.bin", "abime.bin");
            std::fs::write(talk.join("abime.setalk"), spec).unwrap();
            se_brain::talk::file::load_talk(&talk, "abime.setalk")
                .map(|_| ())
                .map_err(|e| e.to_string())
        }),
    );
    list
}

/// Troisième groupe : fichiers d'atelier et de monde (sons, animations, terrains, mods…).
fn workshop_formats(assets: &Path, scratch: &Path) -> Vec<Format> {
    let json = |value: serde_json::Value| vec![value.to_string().into_bytes()];
    let mut list: Vec<Format> = Vec::new();
    let mut add = |name, samples: Vec<Vec<u8>>, read: Reader| {
        list.push(Format {
            name,
            samples,
            read,
        });
    };
    add(
        "seanim",
        json(
            json!({ "version": 1, "image": "feu.png", "frame_size": [16, 16],
            "frames": [{ "rect": [0, 0, 16, 16], "duration_ms": 80 },
                { "rect": [16, 0, 16, 16], "duration_ms": 120 }],
            "clips": [{ "name": "brule", "from": 0, "to": 1, "looping": true },
                { "name": "eteint", "from": 1, "to": 1, "looping": false }] }),
        ),
        Box::new(|b| {
            let sheet = se_pixel::AnimSheet::from_json(text(b)?, "essai.seanim")
                .map_err(|e| e.to_string())?;
            for clip in &sheet.clips {
                for time in [0.0, 0.1, 5.0, 1e12] {
                    let i = sheet.frame_at(clip, time);
                    assert!(i < sheet.frames.len());
                }
            }
            Ok(())
        }),
    );
    let card = se_core::AssetMeta::new("a/b.png", b"contenu");
    add(
        "semeta",
        vec![card.to_toml().unwrap().into_bytes()],
        Box::new(|b| se_core::AssetMeta::from_toml(text(b)?, "essai.semeta").map(|_| ())),
    );
    let small = scratch.join("petit");
    std::fs::create_dir_all(small.join("scenes")).unwrap();
    std::fs::write(small.join("scenes/debut.sescene"), SCENE).unwrap();
    std::fs::write(small.join("caisse.txt"), "bois ".repeat(400)).unwrap();
    let manifest = se_assets::AssetManifest::scan(&small).unwrap();
    let mut newer = manifest.clone();
    newer.revision += 1;
    add(
        "semanifest",
        vec![
            manifest.to_json().into_bytes(),
            newer.to_json().into_bytes(),
        ],
        Box::new(move |b| {
            let read = se_assets::AssetManifest::from_json(text(b)?, "essai.semanifest")
                .map_err(|e| e.to_string())?;
            let _ = manifest.changes_to(&read);
            let _ = read.changes_to(&manifest);
            Ok(())
        }),
    );
    let project = se_build::ProjectFile::from_toml(
        "version = 1\nname = \"Essai\"\nstart_scene = \"scenes/debut.sescene\"\n",
        "essai.seproj",
    )
    .unwrap();
    let pak = scratch.join("essai.sepak");
    let paks = [
        se_build::PakCompression::Zstd,
        se_build::PakCompression::Deflate,
    ]
    .map(|compression| {
        se_build::pak::write_pak_with(&project, &small, &pak, compression).unwrap();
        std::fs::read(&pak).unwrap()
    });
    let mounts = scratch.join("montages");
    add(
        "sepak",
        paks.to_vec(),
        Box::new(move |b| {
            std::fs::write(&pak, b).unwrap();
            se_build::mount_pak(&pak, &mounts)
                .map(|_| ())
                .map_err(|e| e.to_string())
        }),
    );
    let folder = scratch.join("mod");
    std::fs::create_dir_all(folder.join("assets")).unwrap();
    std::fs::write(
        folder.join("mod.toml"),
        se_mods::ModManifest::new("fr.essai", "Essai", "jeu").to_toml(),
    )
    .unwrap();
    std::fs::write(folder.join("assets/texte.txt"), "lame ".repeat(400)).unwrap();
    let archive = scratch.join("essai.semod");
    se_mods::write_semod(&folder, &archive).unwrap();
    let cache = scratch.join("cache_mods");
    add(
        "semod",
        vec![std::fs::read(&archive).unwrap()],
        Box::new(move |b| {
            std::fs::write(&archive, b).unwrap();
            let read = se_mods::ModPackage::open(&archive, &cache);
            let _ = std::fs::remove_dir_all(&cache);
            read.map(|_| ()).map_err(|e| e.to_string())
        }),
    );
    let mut terrain =
        se_terrain::Terrain::flat("essai", glam::Vec2::splat(64.0), 2.0, 3.0).unwrap();
    terrain
        .add_cave(se_terrain::Cave {
            points: vec![[-10.0, 3.0, 0.0], [0.0, -4.0, 0.0], [10.0, -6.0, 4.0]],
            radius: 3.0,
        })
        .unwrap();
    for kind in [se_terrain::SplineKind::Road, se_terrain::SplineKind::River] {
        terrain
            .add_spline(se_terrain::TerrainSpline {
                kind,
                points: vec![[-20.0, -20.0], [0.0, 10.0], [20.0, 20.0]],
                width: 4.0,
                depth: 1.0,
                water_levels: Vec::new(),
                bed: None,
            })
            .unwrap();
    }
    let head = scratch.join("essai.seterrain");
    terrain.save(&head).unwrap();
    add(
        "seterrain",
        vec![std::fs::read(&head).unwrap()],
        Box::new(move |b| {
            std::fs::write(&head, b).unwrap();
            let terrain = se_terrain::Terrain::load(&head).map_err(|e| e.to_string())?;
            for (x, z) in [(0.0, 0.0), (-10.0, 0.0), (1e6, -1e6)] {
                let _ = terrain.sample(x, z);
                let _ = terrain.ground_below(x, 1.0, z);
                let _ = terrain.water_surface_at(x, z);
            }
            for coord in terrain.chunks_in_radius(0.0, 0.0, 20.0, 64.0) {
                let _ = se_terrain::chunk_mesh_skirted(&terrain, coord, 64.0, 0);
            }
            let _ = se_terrain::water_mesh(&terrain);
            let _ = terrain.summary();
            Ok(())
        }),
    );
    add(
        "sereplay",
        json(
            json!({ "version": 1, "tick_rate": 20.0, "start_tick": 10, "end_tick": 30,
            "frames": [
                { "tick": 10, "set": { "1": { "Transform": { "translation": [0.0, 1.0] } } } },
                { "tick": 20, "removed": { "1": ["Transform"] }, "despawned": [1] }] }),
        ),
        Box::new(|b| {
            let replay = se_cine::Replay::from_json(text(b)?, "essai.sereplay")
                .map_err(|e| e.to_string())?;
            assert!(replay.duration() >= 0.0);
            for seconds in [0.0, 0.5, 1e9] {
                let _ = replay.state_at(replay.tick_at(seconds));
            }
            Ok(())
        }),
    );
    let kit = se_populate::default_kit();
    add(
        "sekit",
        vec![kit.to_json().into_bytes()],
        Box::new(|b| {
            let kit =
                se_populate::Kit::from_json(text(b)?, "essai.sekit").map_err(|e| e.to_string())?;
            let city = se_populate::CityParams {
                size: [120.0, 120.0],
                ..se_populate::CityParams::default()
            };
            se_populate::City::generate(&city, &kit)
                .map(|_| ())
                .map_err(|e| e.to_string())
        }),
    );
    let species = se_populate::default_species(&kit);
    let plants = se_populate::InstancesFile::from_instances(
        &[se_populate::Instance {
            species: species[0].name.clone(),
            position: Vec3::new(1.0, 0.0, 2.0),
            yaw_degrees: 30.0,
            scale: 1.0,
        }],
        &species,
    );
    add(
        "seinstances",
        vec![plants.to_json().into_bytes()],
        Box::new(|b| {
            se_populate::InstancesFile::from_json(text(b)?, "essai.seinstances")
                .map(|f| drop(f.instances()))
                .map_err(|e| e.to_string())
        }),
    );
    add(
        "secluster",
        vec![std::fs::read(assets.join("net/monde.secluster")).unwrap()],
        Box::new(|b| {
            let map = se_shard::ClusterMap::from_toml(text(b)?, "essai.secluster")
                .map_err(|e| e.to_string())?;
            for p in [glam::Vec2::ZERO, glam::Vec2::splat(1e9)] {
                let _ = map.zone_at(p);
                for zone in 0..map.zones.len() {
                    let _ = map.next_owner(zone, p);
                    let _ = map.ghost_targets(zone, p).count();
                }
            }
            let _ = map.bounds().center();
            Ok(())
        }),
    );
    let scene: se_core::SceneFile = serde_json::from_str(SCENE).unwrap();
    let world = se_world::partition_scene(&scene, &se_world::PartitionOptions::default())
        .unwrap()
        .world;
    add(
        "seworld",
        vec![world.to_json().into_bytes()],
        Box::new(|b| {
            let world = se_world::WorldFile::from_json(text(b)?, "essai.seworld")
                .map_err(|e| e.to_string())?;
            let _ = world.size_m();
            for tile in &world.tiles {
                let _ = tile.coord.distance_to(glam::Vec2::ZERO, world.tile_size);
                let _ = world.extent.contains(tile.coord);
            }
            Ok(())
        }),
    );
    add(
        "sestore",
        json(
            json!({ "version": 1, "items": [{ "id": "chapeau", "name": "Chapeau",
            "category": "tenues", "price": 50 }] }),
        ),
        Box::new(|b| {
            let shop = se_store::StoreCatalog::from_json(text(b)?, "essai.sestore")
                .map_err(|e| e.to_string())?;
            for item in &shop.items {
                let _ = item.closed_reason(1_000);
            }
            Ok(())
        }),
    );
    let cloth = std::fs::read_dir(assets.join("nedo")).unwrap().flatten();
    let cloth = cloth
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|e| e == "senedo"))
        .unwrap();
    add(
        "senedo",
        vec![std::fs::read(cloth).unwrap()],
        Box::new(|b| {
            se_cloth::NedoWeights::from_bytes(b, "essai.senedo")
                .map(|_| ())
                .map_err(|e| e.to_string())
        }),
    );
    let mut sky = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb32F(image::Rgb32FImage::from_fn(32, 16, |x, y| {
        image::Rgb([x as f32, y as f32 * 0.1, 4.0])
    }))
    .write_to(&mut sky, image::ImageFormat::Hdr)
    .unwrap();
    add(
        "hdr",
        vec![sky.into_inner()],
        Box::new(|b| {
            se_render::ImageData::from_hdr_bytes(b, "essai.hdr")
                .map(|_| ())
                .map_err(|e| e.to_string())
        }),
    );
    let wav = scratch.join("essai.wav");
    let wave: Vec<f32> = (0..2_000).map(|i| (i as f32 * 0.1).sin()).collect();
    se_audio::write_wav(&wav, &[wave.clone(), wave]).unwrap();
    add(
        "wav",
        vec![std::fs::read(&wav).unwrap()],
        Box::new(move |b| {
            std::fs::write(&wav, b).unwrap();
            let _ = se_audio::sound_info(&wav);
            let _ = se_audio::sound_samples(&wav);
            let mut audio = se_audio::AudioEngine::new_silent().unwrap();
            audio
                .play(se_audio::Bus::Effects, &wav)
                .map_err(|e| e.to_string())?;
            audio.play_music(&wav).map_err(|e| e.to_string())?;
            audio.render_silent(4);
            Ok(())
        }),
    );
    let mixer = se_audio::MixerConfig::default().to_toml().unwrap();
    add(
        "mixer.toml",
        vec![mixer.into_bytes()],
        Box::new(|b| {
            let mixer = se_audio::MixerConfig::parse(text(b)?)?;
            let mut audio = se_audio::AudioEngine::new_silent().unwrap();
            audio.set_mixer(&mixer).map_err(|e| e.to_string())?;
            audio.render_silent(4);
            Ok(())
        }),
    );
    add(
        "touch.toml",
        ["circuit", "pong"]
            .map(|g| {
                let path = format!("../examples/{g}/assets/touch.toml");
                std::fs::read(assets.join(path)).unwrap()
            })
            .to_vec(),
        Box::new(|b| {
            let layout = se_input::TouchLayout::from_toml_str(text(b)?, Path::new("touch.toml"))
                .map_err(|e| e.to_string())?;
            let mut touch = se_input::TouchControls::new(layout);
            for (id, at) in [[0.1, 0.9], [0.9, 0.9], [0.5, 0.5]].into_iter().enumerate() {
                touch.start(id as u64, at, 1.8);
                touch.moved(id as u64, [at[0] + 0.05, at[1]], 1.8);
            }
            let _ = touch.outputs(1.8, 0.05);
            let _ = touch.shapes(1.8);
            Ok(())
        }),
    );
    let journeys = std::fs::read_dir(assets.join("../crates/editor/parcours"))
        .unwrap()
        .flatten()
        .map(|e| std::fs::read(e.path()).unwrap())
        .collect();
    add(
        "sejourney",
        journeys,
        Box::new(|b| editor::journey::Journey::parse(text(b)?).map(|_| ())),
    );
    list
}

#[test]
fn damaged_files_are_never_fatal() {
    check("contenu", formats);
}

#[test]
fn damaged_game_files_are_never_fatal() {
    check("jeu", game_formats);
}

#[test]
fn damaged_workshop_files_are_never_fatal() {
    check("atelier", workshop_formats);
}

fn check(group: &str, formats: impl Fn(&Path, &Path) -> Vec<Format>) {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let scratch = std::env::temp_dir().join(format!("se_abimes_{group}_{}", std::process::id()));
    std::fs::create_dir_all(&scratch).unwrap();
    let only = std::env::var("SE_FORMAT").ok();
    let number = |name: &str| std::env::var(name).ok().map(|s| s.parse::<u64>().unwrap());
    let seed = number("SE_FORMAT_GRAINE").unwrap_or(0);
    let tries = number("SE_FORMAT_ESSAIS");
    let mut failures = Vec::new();
    for format in formats(&assets, &scratch) {
        if only.as_ref().is_some_and(|o| o != format.name) {
            continue;
        }
        // Quelques modèles du dépôt n'ont pas de maillage ou de squelette.
        let refused: Vec<String> = format
            .samples
            .iter()
            .filter_map(|sample| (format.read)(sample).err())
            .collect();
        assert!(
            refused.len() < format.samples.len(),
            "{} : aucun fichier intact accepté : {refused:?}",
            format.name
        );
        let mut rng = Rng(0x5E_F11E ^ (seed << 32));
        let started = Instant::now();
        let (mut done, mut accepted) = (0_u64, 0_u64);
        while tries.map_or(started.elapsed() < BUDGET, |n| done < n) {
            let sample = &format.samples[rng.below(format.samples.len())];
            let bytes = damaged(sample, &mut rng);
            // Écrit avant : un arrêt brutal (mémoire) laisse le fichier coupable.
            let culprit = scratch.join(format!("en_cours.{}", format.name));
            std::fs::write(&culprit, &bytes).unwrap();
            let start = Instant::now();
            let outcome = catch_unwind(AssertUnwindSafe(|| (format.read)(&bytes)));
            let took = start.elapsed();
            done += 1;
            let problem = match outcome {
                Err(_) => "panique".to_owned(),
                Ok(_) if took > TOO_SLOW => format!("{} ms", took.as_millis()),
                Ok(result) => {
                    accepted += u64::from(result.is_ok());
                    continue;
                }
            };
            let kept = scratch.join(format!("echec_{}.{}", failures.len(), format.name));
            std::fs::rename(&culprit, &kept).unwrap();
            failures.push(format!("{} : {problem} : {}", format.name, kept.display()));
            if failures.len() > 30 {
                break;
            }
        }
        eprintln!("{} : {done} essais, {accepted} acceptés", format.name);
        assert!(done > 2, "{} : {done} essais seulement", format.name);
    }
    assert!(
        failures.is_empty(),
        "{} échec(s) :\n{}",
        failures.len(),
        failures.join("\n")
    );
    let _ = std::fs::remove_dir_all(&scratch);
}
