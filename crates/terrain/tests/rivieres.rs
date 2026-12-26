//! Phase 197 : une rivière née du relief, comparée aux lois mesurées sur le terrain.

#![allow(clippy::unwrap_used)]

use glam::Vec2;
use se_terrain::river::drain::Drainage;
use se_terrain::river::net::Role;
use se_terrain::river::regime;
use se_terrain::{Terrain, recipe_from_text};

const SENTENCE: &str = "une rivière qui descend de la montagne à la mer";

fn country(seed: u32) -> Terrain {
    let mut recipe = recipe_from_text(SENTENCE).recipe;
    recipe.seed = seed;
    recipe.generate().unwrap()
}

/// Une phrase donne une rivière complète, qui descend toujours, avec un lit à la bonne taille.
#[test]
fn one_sentence_gives_a_river_that_flows_to_the_sea() {
    for seed in [1, 2, 3] {
        let terrain = country(seed);
        let rivers = terrain.rivers().expect("réseau");
        let main = rivers.main();
        for (role, channel) in &rivers.list {
            for w in channel.levels.windows(2) {
                assert!(
                    w[1] <= w[0] + 1e-3,
                    "graine {seed}, {role:?} : remonte {w:?}"
                );
            }
        }
        assert!(main.levels[0] > 60.0, "source à {} m", main.levels[0]);
        let mouth = main.line[main.line.len() - 1];
        assert!(terrain.height_at(mouth.x, mouth.y) < 0.5, "embouchure");
        assert!(main.sinuosity() > 1.3, "sinuosité {}", main.sinuosity());
        assert!(!main.falls().is_empty(), "graine {seed} : aucune cascade");
        let roles = |r: Role| rivers.list.iter().filter(|(q, _)| *q == r).count();
        assert!(roles(Role::Branch) >= 2, "affluents");
        assert_eq!(roles(Role::Arm), 2, "bras du delta");
        // L'eau est dans son lit : du fond à la berge, sur tout le cours.
        let water = main.usual_water(0.0);
        let mut dry = 0;
        for (p, level) in main.line.iter().zip(&water) {
            dry += usize::from(terrain.height_at(p.x, p.y) > *level);
        }
        assert!(
            dry * 50 < water.len(),
            "{dry} points à sec sur {}",
            water.len()
        );
        // Le profil est concave, comme celui d'une vraie rivière.
        let half = main.line.len() / 2;
        assert!(main.levels[half] < main.levels[0] * 0.35, "profil");
    }
}

/// Hack (1957) : la longueur des cours d'eau croît comme la surface du bassin à la puissance
/// 0,50 à 0,57.
#[test]
fn streams_follow_the_law_of_hack() {
    let mut mean = 0.0;
    for seed in 1..=4 {
        let terrain = country(seed);
        let net = Drainage::new(&terrain.heights, |at| terrain.heights.data()[at] <= 0.0);
        let exponent = net.hack_exponent(8000.0).unwrap();
        println!("graine {seed} : exposant {exponent}");
        mean += exponent / 4.0;
    }
    assert!((0.50..=0.57).contains(&mean), "exposant {mean}");
}

/// Mille ans : la rivière a changé de lit, et chaque mètre cube arraché se retrouve.
#[test]
fn a_thousand_years_move_the_river_and_lose_nothing() {
    let mut terrain = country(5);
    let before = terrain.clone();
    let volume = |t: &Terrain| {
        let cell = f64::from(t.heights.spacing()).powi(2);
        t.heights.data().iter().map(|h| f64::from(*h)).sum::<f64>() * cell
    };
    let start = std::time::Instant::now();
    let ledger = terrain.age(1000.0).unwrap();
    println!("mille ans en {:?} : {ledger:?}", start.elapsed());
    let gone = volume(&before) - volume(&terrain);
    // Mesuré sur le relief, pas dans le compte tenu par le calcul.
    assert!(
        (gone - ledger.offshore).abs() < 0.01 * ledger.dug,
        "{gone} m³ partis, {} comptés, {} arrachés",
        ledger.offshore,
        ledger.dug
    );
    assert!(ledger.lost() < 0.01, "{ledger:?}");
    assert!(ledger.laid > 0.3 * ledger.dug, "{ledger:?}");
    let (old, new) = (before.rivers().unwrap(), terrain.rivers().unwrap());
    let width = new.main().width();
    let moved = new
        .main()
        .line
        .iter()
        .map(|p| {
            old.main()
                .line
                .iter()
                .map(|q| q.distance(*p))
                .fold(f32::INFINITY, f32::min)
        })
        .fold(0.0f32, f32::max);
    assert!(moved > width, "la rivière n'a bougé que de {moved} m");
    assert!((new.years - 1000.0).abs() < 1.0);
    let (a, b) = (old.delta.unwrap().radius, new.delta.unwrap().radius);
    assert!(b > a, "le delta n'avance pas : {a} puis {b} m");
}

/// Le temps long en deux fois, avec une sauvegarde au milieu.
#[test]
fn a_saved_river_keeps_its_story() {
    let mut terrain = country(6);
    terrain.age(200.0).unwrap();
    let files = terrain.to_files("t").unwrap();
    let json = String::from_utf8(files[0].1.clone()).unwrap();
    let mut back = Terrain::from_files(&json, "t.seterrain", |name| {
        Ok(files.iter().find(|(n, _)| n == name).unwrap().1.clone())
    })
    .unwrap();
    assert_eq!(back.splines, terrain.splines);
    back.age(200.0).unwrap();
    assert!((back.rivers().unwrap().years - 400.0).abs() < 1.0);
}

/// Le lit est plus profond à l'extérieur des virages qu'à l'intérieur.
#[test]
fn bends_are_deep_outside_and_shallow_inside() {
    let terrain = country(7);
    let rivers = terrain.rivers().unwrap();
    let main = rivers.main();
    let width = main.width();
    let (mut right, mut all) = (0, 0);
    for (k, bend) in main.curvature().into_iter().enumerate() {
        if bend.abs() * width < 0.2 || main.levels[k] > 6.0 {
            continue;
        }
        let out = -main.left(k) * bend.signum() * width * 0.3;
        let at = |p: Vec2| terrain.height_at(p.x, p.y);
        let p = main.line[k];
        all += 1;
        right += usize::from(at(p + out) < at(p - out));
    }
    assert!(
        all > 30 && right * 10 > all * 8,
        "{right} virages sur {all}"
    );
}

/// Une largeur demandée est respectée, et l'erreur d'un terrain trop petit dit quoi changer.
#[test]
fn the_wished_width_is_the_width() {
    let mut recipe =
        recipe_from_text("une rivière large de 25 m qui descend de la montagne à la mer").recipe;
    recipe.resolution = 4.0;
    let rivers = recipe.generate().unwrap().rivers().unwrap();
    assert!((rivers.main().width() - 25.0).abs() < 2.0);
    assert!(regime::depth(rivers.main().flow) > 0.8);
    let mut tiny = Terrain::flat("t", Vec2::splat(60.0), 2.0, 5.0).unwrap();
    let e = tiny.add_rivers(&se_terrain::river::net::RiverWish::default());
    assert!(e.unwrap_err().to_string().contains("agrandir le terrain"));
}
