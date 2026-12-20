//! Validation phase 46 : 20 objets 3D générés depuis du texte, importés dans le village
//! (chargés par le lecteur `.glb` du moteur), avec un style cohérent (guide de style).

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use se_gen::{
    AudioProvider, BuiltinGenerator, GeneratedManifest, ModelRequest, StyleGuide, TextureProvider,
    apply_style, check_wav, generate_model_files, generate_model_from_image, text_to_model,
};
use se_render::ModelData;

/// Les 20 objets du village.
pub const PROMPTS: [(&str, &str); 20] = [
    ("chene", "un grand chêne"),
    ("sapin", "un sapin"),
    ("buisson", "un buisson"),
    ("rocher", "un rocher moussu"),
    ("maison", "une maison de village"),
    ("tour", "une tour de guet"),
    ("puits", "un vieux puits en pierre"),
    ("tonneau", "un tonneau"),
    ("caisse", "une caisse en bois"),
    ("coffre", "un coffre au trésor"),
    ("cloture", "une clôture en bois"),
    ("lampadaire", "un lampadaire"),
    ("banc", "un banc"),
    ("table", "une table de taverne"),
    ("charrette", "une charrette"),
    ("tente", "une tente de marchand"),
    ("fontaine", "une fontaine"),
    ("champignon", "un champignon géant"),
    ("etal", "un étal de marché"),
    ("villageois", "un villageois"),
];

fn out_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("se_gen_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn twenty_objects_generated_imported_and_style_coherent() {
    let style = StyleGuide::default();
    let dir = out_dir("village");
    let mut provider = BuiltinGenerator;
    for (i, (name, prompt)) in PROMPTS.iter().enumerate() {
        let req = ModelRequest {
            prompt: (*prompt).to_owned(),
            name: (*name).to_owned(),
            seed: i as u64,
            lods: true,
        };
        let entry = generate_model_files(&mut provider, &req, &style, &dir).unwrap();
        // Importé par le lecteur .glb du moteur (celui du rendu 3D).
        let model = ModelData::from_glb_file(dir.join(&entry.file)).unwrap();
        assert!(model.triangle_count() > 0, "{name}");
        assert_eq!(model.triangle_count(), entry.triangles, "{name}");
        assert!(
            entry.style.is_coherent(),
            "{name} : {:?}",
            entry.style.issues
        );
        assert!(
            entry.style.score >= 80,
            "{name} : note {}",
            entry.style.score
        );
        // Taille plausible pour un village (1 unité = 1 m).
        assert!(
            entry.size[1] > 0.2 && entry.size[1] < 10.0,
            "{name} : {:?}",
            entry.size
        );
        // LOD : moins de triangles à chaque niveau, et lisibles aussi.
        assert_eq!(entry.lods.len(), 2, "{name}");
        let mut prev = entry.triangles;
        for lod in &entry.lods {
            let m = ModelData::from_glb_file(dir.join(&lod.file)).unwrap();
            assert!(
                lod.triangles <= prev,
                "{name} : LOD {} ({} > {prev})",
                lod.file,
                lod.triangles
            );
            assert_eq!(m.triangle_count(), lod.triangles);
            prev = lod.triangles;
        }
        assert!(
            prev < entry.triangles,
            "{name} : le dernier LOD doit être plus léger"
        );
    }
    let manifest = GeneratedManifest::load_or_new(&dir, &style).unwrap();
    assert_eq!(manifest.models.len(), 20);
    // Le villageois a un squelette (glTF « skin ») lisible par la bibliothèque glTF.
    let villager = manifest
        .models
        .iter()
        .find(|m| m.name == "villageois")
        .unwrap();
    assert_eq!(villager.bones, 7);
    let bytes = std::fs::read(dir.join(&villager.file)).unwrap();
    let gltf = gltf::Gltf::from_slice(&bytes).unwrap();
    assert_eq!(gltf.skins().count(), 1);
    assert_eq!(gltf.skins().next().unwrap().joints().count(), 7);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn same_seed_same_model_and_unknown_prompt_is_explained() {
    let style = StyleGuide::default();
    let a = text_to_model("un arbre", "a", &style, 7).unwrap().model;
    let b = text_to_model("un arbre", "a", &style, 7).unwrap().model;
    let c = text_to_model("un arbre", "a", &style, 8).unwrap().model;
    assert_eq!(a, b);
    assert_ne!(a, c);
    let err = text_to_model("un vaisseau spatial", "x", &style, 0)
        .err()
        .unwrap()
        .to_string();
    assert!(
        err.contains("objets du générateur intégré") && err.contains("puits"),
        "{err}"
    );
}

#[test]
fn image_to_3d_textures_sounds_music_voice_and_restyle() {
    let style = StyleGuide::default();
    let dir = out_dir("divers");
    let mut builtin = BuiltinGenerator;
    // Image → 3D : un sprite 16×16 du projet extrudé en volume.
    let png = std::fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/test/smiley_16.png"),
    )
    .unwrap();
    let req = ModelRequest {
        prompt: "smiley".into(),
        name: "smiley3d".into(),
        seed: 0,
        lods: false,
    };
    let entry = generate_model_from_image(&mut builtin, &png, &req, &style, &dir).unwrap();
    assert!(entry.style.is_coherent(), "{:?}", entry.style.issues);
    ModelData::from_glb_file(dir.join(&entry.file)).unwrap();

    // Textures : PNG lisibles, teintées par la palette.
    let tex = builtin.texture("bois", &style, 64, 1).unwrap();
    let img = image::load_from_memory(&tex).unwrap().to_rgb8();
    assert_eq!(img.dimensions(), (64, 64));
    assert!(builtin.texture("plastique", &style, 64, 1).is_err());

    // Sons, musique, voix : WAV lisibles par le moteur audio.
    for (bytes, min_secs) in [
        (builtin.sound("bruit de pas", 3).unwrap(), 0.1),
        (
            builtin.music("ambiance calme du village", 4, 3).unwrap(),
            5.0,
        ),
        (
            builtin
                .voice("Bonjour voyageur, bienvenue au village !", 220.0, 3)
                .unwrap(),
            0.5,
        ),
    ] {
        let secs = check_wav(&bytes).unwrap();
        assert!(secs >= min_secs, "{secs}");
        let path = dir.join("son.wav");
        std::fs::write(&path, &bytes).unwrap();
        let info = se_audio::sound_info(&path).unwrap();
        assert!(info.peak > 0.05, "{info:?}");
    }

    // Un modèle « importé » aux couleurs vives est ramené à la palette du guide.
    let mut foreign = text_to_model("une caisse", "c", &style, 0).unwrap().model;
    for p in &mut foreign.parts {
        p.material.base_color = [0.0, 0.0, 1.0, 1.0];
    }
    assert!(!style.score(&foreign).is_coherent());
    assert!(apply_style(&mut foreign, &style) > 0);
    assert!(style.score(&foreign).is_coherent());
    let _ = std::fs::remove_dir_all(&dir);
}
