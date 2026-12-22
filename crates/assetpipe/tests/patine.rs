//! Phase 172 : un jeu exporté emporte les images de ses matières Patine, compressées, et rien
//! des matières inutilisées.

#![allow(clippy::unwrap_used)]

use se_assetpipe::{PipelineOptions, TextureMode, optimize};
use se_render::ImageData;
use serde_json::json;

#[test]
fn an_exported_game_keeps_the_images_of_its_materials() {
    let root = std::env::temp_dir().join(format!("se_export_patine_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (assets, out) = (root.join("assets"), root.join("out"));
    let picture = ImageData::from_rgba(64, 64, [90, 60, 200, 255].repeat(64 * 64)).unwrap();
    for name in ["mur", "oubli"] {
        let folder = assets.join(format!("matieres/{name}.patine"));
        std::fs::create_dir_all(&folder).unwrap();
        for map in ["color", "normal", "surface", "height"] {
            let png = picture.to_png().unwrap();
            std::fs::write(folder.join(format!("{map}.png")), png).unwrap();
        }
        std::fs::write(folder.join("patine.json"), "{}").unwrap();
        let file = assets.join(format!("matieres/{name}.sepatine"));
        std::fs::write(file, r#"{"version": 1, "graph": {}}"#).unwrap();
    }
    let scene = json!({ "version": 1, "entities": [{ "components": {
        "Material3d": { "patine": { "file": "matieres/mur.sepatine" } } } }] });
    std::fs::write(assets.join("jeu.sescene"), scene.to_string()).unwrap();

    let options = PipelineOptions {
        textures: TextureMode::Compressed,
        ..PipelineOptions::for_scene("jeu.sescene")
    };
    let report = optimize(&assets, &out, &options).unwrap();
    let mut kept: Vec<String> = std::fs::read_dir(out.join("matieres/mur.patine"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    kept.sort();
    assert_eq!(
        kept,
        ["color.ktx2", "normal.ktx2", "patine.json", "surface.ktx2"]
    );
    assert!(!out.join("matieres/oubli.sepatine").exists());
    let format = |name: &str| {
        let found = report.textures.iter().find(|t| t.output.ends_with(name));
        found.unwrap().format.clone()
    };
    assert!(format("color.ktx2").contains("sRGB"));
    assert!(!format("normal.ktx2").contains("sRGB"));
    let read = ImageData::from_file(out.join("matieres/mur.patine/color.ktx2")).unwrap();
    assert_eq!((read.width(), read.height()), (64, 64));
    let _ = std::fs::remove_dir_all(&root);
}
