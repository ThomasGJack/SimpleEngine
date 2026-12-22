//! Phase 120 — Images de référence : des scènes du dépôt sont dessinées et comparées aux
//! images gardées dans `tests/images/`. Un changement du rendu qui se voit fait échouer le test
//! et montre où.
//!
//! La comparaison est perceptuelle (celle de `compare_with_reference`) : deux cartes
//! graphiques arrondissent un peu différemment, un œil ne le voit pas, le test non plus.
//!
//! Après un changement voulu, regarder les nouvelles images puis les enregistrer :
//!
//! ```text
//! SE_UPDATE_IMAGES=1 cargo test -p client --test images_reference
//! ```
//!
//! `SE_SHOT_DIR=dossier` enregistre l'image obtenue et la carte des écarts. Rendu GPU réel
//! (matériel ou logiciel) ; sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use client::capture::Capturer;
use se_core::Engine;
use se_ecs::{RenderQuality, RenderSettings};
use se_mcp::ScreenshotRequest;
use se_render::{CompareSettings, ImageData, TextureFilter, compare_images};

/// Écart perceptuel moyen accepté (0 : identiques, 1 : écart maximal).
const MAX_MEAN: f32 = 0.02;
/// Part des pixels dont l'écart se voit sans chercher.
const MAX_VISIBLE: f32 = 0.02;

/// Scènes : nom de l'image, scène, et caméra si la scène n'en a pas (œil, point regardé).
type View = Option<([f32; 3], [f32; 3])>;
const SCENES: [(&str, &str, View); 8] = [
    ("sprites_2d", "scenes/demo.sescene", None),
    ("donjon_2d", "scenes/donjon_2d.sescene", None),
    ("village", "scenes/village3d.sescene", None),
    ("foret", "scenes/foret.sescene", None),
    ("rue_nuit", "scenes/lumiere/rue_mouillee_nuit.sescene", None),
    ("soleil", "scenes/lumiere/exterieur_soleil.sescene", None),
    ("metal", "scenes/lumiere/metal_rugueux.sescene", None),
    ("verre", "scenes/lumiere/verre.sescene", None),
];

fn save(dir: &Path, name: &str, image: &ImageData) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join(format!("{name}.png")), image.to_png().unwrap()).unwrap();
}

#[test]
fn scenes_still_look_like_their_reference_image() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let assets = root.join("../../assets");
    let images = root.join("tests/images");
    let shots = std::env::var("SE_SHOT_DIR").ok().map(PathBuf::from);
    let update = std::env::var("SE_UPDATE_IMAGES").as_deref() == Ok("1");
    let mut wrong = Vec::new();
    for (name, scene, view) in SCENES {
        let mut engine = Engine::new(20.0).unwrap();
        engine.load_scene(assets.join(scene)).unwrap();
        // Sans réglages, une scène prend la qualité conseillée pour la carte : basse en rendu
        // logiciel, haute sur une RTX. Les références sont en qualité basse.
        let world = &mut engine.world;
        if world
            .query::<&RenderSettings>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn(RenderSettings {
                quality: Some(RenderQuality::Low),
                ..RenderSettings::default()
            });
        }
        let mut capturer = Capturer::new(assets.clone(), TextureFilter::Linear);
        let request = ScreenshotRequest {
            width: 320,
            height: 180,
            center: None,
            // De près : au cadrage par défaut d'un jeu 2D (10 m de haut), les sprites sont minuscules.
            view_height: (name == "sprites_2d").then_some(1.61),
            eye: view.map(|(eye, _)| eye),
            look_at: view.map(|(_, target)| target),
        };
        let png = match capturer.capture(&mut engine, &request) {
            Ok(png) => png,
            Err(e) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
                eprintln!("test GPU ignoré : {e}");
                return;
            }
            Err(e) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {e}"),
        };
        let image = ImageData::from_png_bytes(&png, name).unwrap();
        if update {
            save(&images, name, &image);
            continue;
        }
        let path = images.join(format!("{name}.png"));
        let reference = ImageData::from_png_file(&path).unwrap_or_else(|e| {
            panic!("{e} ; la créer avec SE_UPDATE_IMAGES=1");
        });
        let c = compare_images(&reference, &image, CompareSettings::default()).unwrap();
        println!(
            "{name} : écart moyen {:.4}, visible sur {:.2} % des pixels",
            c.mean,
            c.visible * 100.0
        );
        if let Some(dir) = &shots {
            save(dir, name, &image);
            save(dir, &format!("{name}_ecart"), &c.heatmap);
        }
        if c.mean > MAX_MEAN || c.visible > MAX_VISIBLE {
            let place = c.regions.first().map_or_else(String::new, |r| {
                format!(", surtout vers ({}, {})", r.x, r.y)
            });
            wrong.push(format!(
                "{name} : écart moyen {:.3} (au plus {MAX_MEAN}), {:.1} % de pixels visiblement différents (au plus {:.0} %){place}",
                c.mean,
                c.visible * 100.0,
                MAX_VISIBLE * 100.0
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "{}\nSi le changement est voulu : SE_UPDATE_IMAGES=1 cargo test -p client --test images_reference",
        wrong.join("\n")
    );
}

/// Les bornes laissent passer les arrondis d'une autre carte, pas un vrai changement : ici,
/// l'image décalée de 3 pixels et l'image un peu plus sombre.
#[test]
fn a_visible_change_is_caught() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/images/soleil.png");
    let image = ImageData::from_png_file(path).unwrap();
    let (w, h) = (image.width() as usize, image.height() as usize);
    let source = image.rgba();
    let mut shifted = source.to_vec();
    for y in 0..h {
        for x in 3..w {
            let (to, from) = ((y * w + x) * 4, (y * w + x - 3) * 4);
            shifted[to..to + 4].copy_from_slice(&source[from..from + 4]);
        }
    }
    let darker = source
        .iter()
        .enumerate()
        .map(|(k, &v)| {
            if k % 4 == 3 {
                v
            } else {
                (f32::from(v) * 0.85) as u8
            }
        })
        .collect();
    for (name, rgba) in [("décalée", shifted), ("assombrie", darker)] {
        let changed = ImageData::from_rgba(image.width(), image.height(), rgba).unwrap();
        let c = compare_images(&image, &changed, CompareSettings::default()).unwrap();
        println!(
            "{name} : écart moyen {:.4}, visible {:.4}",
            c.mean, c.visible
        );
        assert!(c.mean > MAX_MEAN || c.visible > MAX_VISIBLE, "{name}");
    }
}
