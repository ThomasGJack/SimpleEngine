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

use client::fidelity::images::{MAX_MEAN, MAX_VISIBLE, SCENES, compare, draw, folder};
use se_render::ImageData;

fn save(dir: &Path, name: &str, image: &ImageData) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join(format!("{name}.png")), image.to_png().unwrap()).unwrap();
}

#[test]
fn scenes_still_look_like_their_reference_image() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let assets = root.join("../../assets");
    let images = folder();
    let shots = std::env::var("SE_SHOT_DIR").ok().map(PathBuf::from);
    let update = std::env::var("SE_UPDATE_IMAGES").as_deref() == Ok("1");
    let mut wrong = Vec::new();
    for (name, scene) in SCENES {
        let image = match draw(&assets, name, scene) {
            Ok((image, _)) => image,
            Err(e) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
                eprintln!("test GPU ignoré : {e}");
                return;
            }
            Err(e) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {e}"),
        };
        if update {
            save(&images, name, &image);
            continue;
        }
        let path = images.join(format!("{name}.png"));
        let reference = ImageData::from_png_file(&path).unwrap_or_else(|e| {
            panic!("{e} ; la créer avec SE_UPDATE_IMAGES=1");
        });
        let c = compare(&reference, &image).unwrap();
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
            let place = c
                .place
                .map_or_else(String::new, |(x, y)| format!(", surtout vers ({x}, {y})"));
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
        let c = compare(&image, &changed).unwrap();
        println!(
            "{name} : écart moyen {:.4}, visible {:.4}",
            c.mean, c.visible
        );
        assert!(c.mean > MAX_MEAN || c.visible > MAX_VISIBLE, "{name}");
    }
}
