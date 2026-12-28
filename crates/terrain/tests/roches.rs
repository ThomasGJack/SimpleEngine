//! Phase 198 : une phrase donne un pays de roche, comparé aux relevés d'altitude réels.

#![allow(clippy::unwrap_used)]

use glam::Vec3;
use se_terrain::river::drain::Drainage;
use se_terrain::rock::blocks::Quarry;
use se_terrain::rock::land::Landscape;
use se_terrain::rock::skin;
use se_terrain::rock::surveys::{REAL_BASINS, SURVEYS, Shape, basins, measure};
use se_terrain::rock::{Rock, Subsoil};
use se_terrain::{
    Brush, BrushKind, Falloff, Feature, Heightmap, Terrain, recipe_from_text, terrain_colliders,
};

/// Les dix phrases de la phase, avec la forme et la roche attendues.
const TEN: [(&str, Landscape, Rock); 10] = [
    (
        "falaise de calcaire sur la mer",
        Landscape::Coast,
        Rock::Limestone,
    ),
    ("orgues de basalte", Landscape::Scarp, Rock::Basalt),
    (
        "éboulis sous un sommet de granite",
        Landscape::Peaks,
        Rock::Granite,
    ),
    (
        "un canyon de grès dans le désert",
        Landscape::Canyon,
        Rock::Sandstone,
    ),
    ("des dunes de sable", Landscape::Dunes, Rock::Sand),
    (
        "une vallée de montagne avec une falaise en strates",
        Landscape::Peaks,
        Rock::Limestone,
    ),
    (
        "des buttes de grès dans le désert",
        Landscape::Mesas,
        Rock::Sandstone,
    ),
    ("des dômes de granite", Landscape::Domes, Rock::Granite),
    (
        "une falaise de craie sur la mer",
        Landscape::Coast,
        Rock::Chalk,
    ),
    (
        "des montagnes enneigées de schiste",
        Landscape::Peaks,
        Rock::Shale,
    ),
];

#[test]
fn ten_sentences_name_ten_countries() {
    for (sentence, landscape, rock) in TEN {
        let read = recipe_from_text(sentence);
        let land = read.recipe.rockland().unwrap_or_else(|| {
            panic!("« {sentence} » ne donne pas de roche : {:?}", read.notes);
        });
        assert_eq!(land.landscape, landscape, "{sentence}");
        assert!(
            land.subsoil.beds.iter().any(|b| b.rock == rock),
            "{sentence} : {:?}",
            land.subsoil.beds
        );
        assert!(read.ignored.is_empty(), "{sentence} : {:?}", read.ignored);
    }
    let layered = recipe_from_text(TEN[5].0).recipe;
    assert!(layered.rockland().unwrap().subsoil.beds.len() >= 4);
}

/// Les phrases d'avant la phase 198 gardent leur terrain.
#[test]
fn a_plain_landscape_is_still_an_ordinary_terrain() {
    for sentence in [
        "une île avec une montagne et une plage",
        "des collines avec une forêt et une route",
        "une rivière qui descend de la montagne à la mer",
    ] {
        let recipe = recipe_from_text(sentence).recipe;
        assert!(recipe.rockland().is_none(), "{sentence}");
    }
}

fn country(sentence: &str, size: u32, step: f32, seed: u32) -> Terrain {
    let text = format!("{sentence}. Région de {size} m x {size} m. graine {seed}");
    let mut recipe = recipe_from_text(&text).recipe;
    recipe.resolution = step;
    recipe.generate().unwrap()
}

/// Trois paysages de 4 km restent dans la fourchette (5e au 95e centile) du relevé réel : pente du
/// milieu, pente raide, creux et rugosité, en moyenne sur quatre pays.
#[test]
fn three_countries_match_the_real_surveys() {
    for (sentence, survey) in [
        ("une vallée de montagne avec une falaise en strates", 0),
        ("un canyon", 1),
        ("des dunes de sable", 2),
    ] {
        let mut mean = Shape::default();
        for seed in 1..=4 {
            let text = format!("{sentence}. Région de 4000 m x 4000 m. graine {seed}");
            let mut recipe = recipe_from_text(&text).recipe;
            // Le pas des relevés est de 27 m ; la mesure moyenne notre sol à ce pas.
            recipe.resolution = 8.0;
            let seen = measure(&recipe.rockland().unwrap().shape().unwrap().0);
            mean.relief += seen.relief / 4.0;
            mean.slope += seen.slope / 4.0;
            mean.steep += seen.steep / 4.0;
            mean.hollow += seen.hollow / 4.0;
            mean.rough += seen.rough / 4.0;
        }
        let survey = &SURVEYS[survey];
        println!("{sentence} : {mean:.1?} ({})", survey.place);
        let misses = survey.misses(&mean);
        assert!(
            misses.is_empty(),
            "{sentence}, {} : {misses:?}",
            survey.name
        );
    }
}

/// Une montagne basse suit la loi de Hack, comme les bassins de la phase 197 ; une haute montagne
/// raide a les bassins ramassés des vraies Écrins, mesurés de la même façon.
#[test]
fn mountain_valleys_have_real_basins() {
    let mean = |sentence: &str, exponent: &dyn Fn(&Heightmap) -> Option<f32>| {
        let each = (1..=4).map(|seed| {
            let text = format!("{sentence}. Région de 4000 m x 4000 m. graine {seed}");
            let mut recipe = recipe_from_text(&text).recipe;
            recipe.resolution = 8.0;
            exponent(&recipe.rockland().unwrap().shape().unwrap().0).unwrap()
        });
        each.sum::<f32>() / 4.0
    };
    let said = "une vallée de montagne avec une falaise en strates";
    let high = mean(said, &basins);
    println!("haute montagne : {high}");
    assert!((REAL_BASINS.0..=REAL_BASINS.1).contains(&high), "{high}");
    let low = mean(&format!("{said}. hauteur de 300 m"), &|map| {
        Drainage::new(map, |at| map.data()[at] <= 0.0).hack_exponent(8000.0)
    });
    println!("montagne de 300 m : {low}");
    assert!((0.50..=0.57).contains(&low), "{low}");
}

/// Empreinte du sol, des matières et des blocs, au bit près.
fn print_of(terrain: &Terrain) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let mut eat = |bits: u32| {
        hash = (hash ^ u64::from(bits)).wrapping_mul(0x0000_0100_0000_01b3);
    };
    for h in terrain.heights.data() {
        eat(h.to_bits());
    }
    for w in terrain.layers.raw() {
        eat(u32::from(*w));
    }
    for b in &terrain.rocks {
        for v in b.at.to_array().into_iter().chain(b.turn.to_array()) {
            eat(v.to_bits());
        }
    }
    hash
}

/// Même phrase, même graine : même pays, bit pour bit, sous Windows comme sous Linux.
#[test]
fn the_same_sentence_gives_the_same_country_everywhere() {
    let expected = [
        (
            "éboulis sous un sommet de granite",
            16_097_141_459_414_972_504,
        ),
        (
            "un canyon de grès dans le désert",
            4_138_735_128_705_734_895,
        ),
        ("falaise de calcaire sur la mer", 3_912_615_813_981_690_105),
        ("des dunes de sable", 1_122_900_114_152_199_837),
    ];
    let seen = expected.map(|(s, _)| (s, print_of(&country(s, 800, 4.0, 7))));
    assert_eq!(seen, expected);
}

/// Les blocs ont trouvé leur équilibre : la physique qui les reprend une minute ne les bouge pas.
fn at_rest(terrain: &Terrain, seconds: f32) {
    let mut bare = terrain.clone();
    bare.rocks.clear();
    let mut quarry = Quarry::new(&terrain_colliders(&bare), &terrain.rocks).unwrap();
    quarry.run(seconds);
    let mut moved: Vec<f32> = (terrain.rocks.iter().enumerate())
        .map(|(k, b)| quarry.read(k).unwrap().0.distance(b.at))
        .collect();
    moved.sort_by(f32::total_cmp);
    let far = moved[moved.len() - 1];
    println!("{} blocs, {seconds} s : au plus {far} m", moved.len());
    assert!(far < 0.02, "un bloc a bougé de {far} m");
}

#[test]
fn blocks_lie_still() {
    let terrain = country("éboulis sous un sommet de granite", 1000, 2.0, 3);
    assert!(terrain.rocks.len() > 200, "{} blocs", terrain.rocks.len());
    at_rest(&terrain, 20.0);
    // Un pays qui a plus de blocs que permis : le surplus ne laisse personne sans appui.
    let text = "un canyon de grès dans le désert. Région de 1000 m x 1000 m. graine 1";
    let mut crowded = recipe_from_text(text).recipe;
    for feature in &mut crowded.features {
        if let Feature::Rockland { blocks, .. } = feature {
            *blocks = 300;
        }
    }
    let crowded = crowded.generate().unwrap();
    let count = crowded.rocks.len();
    assert!((200..=300).contains(&count), "{count} blocs");
    at_rest(&crowded, 20.0);
}

/// Critère complet de la phase, plus long : `cargo test --release -p se_terrain --test roches -- --ignored`.
#[test]
#[ignore = "plusieurs minutes sans optimisation"]
fn ten_thousand_blocks_lie_still_for_a_minute() {
    let text = "éboulis sous un sommet de granite. Région de 3000 m x 3000 m. graine 3";
    let mut recipe = recipe_from_text(text).recipe;
    for f in &mut recipe.features {
        if let Feature::Rockland { blocks, .. } = f {
            *blocks = 12_000;
        }
    }
    let terrain = recipe.generate().unwrap();
    assert!(
        terrain.rocks.len() >= 10_000,
        "{} blocs",
        terrain.rocks.len()
    );
    at_rest(&terrain, 60.0);
}

/// Creuser sous un bloc le fait descendre avec le sol ; le fichier garde tout.
#[test]
fn blocks_follow_the_ground_and_the_file() {
    let mut terrain = country("éboulis sous un sommet de granite", 800, 4.0, 3);
    let block = terrain.rocks[0];
    let gap = |t: &Terrain| t.rocks[0].at.y - t.height_at(block.at.x, block.at.z);
    let before = gap(&terrain);
    let dig = Brush {
        kind: BrushKind::Lower,
        radius: 30.0,
        strength: 5.0,
        falloff: Falloff::Smooth,
    };
    terrain.sculpt(&dig, block.at.x, block.at.z).unwrap();
    assert!(terrain.rocks[0].at.y < block.at.y - 1.0);
    assert!((gap(&terrain) - before).abs() < 1e-3);

    let dir = std::env::temp_dir().join(format!("se_roches_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("pays.seterrain");
    terrain.save(&path).unwrap();
    let back = Terrain::load(&path).unwrap();
    assert_eq!(back.rocks.len(), terrain.rocks.len());
    for (a, b) in back.rocks.iter().zip(&terrain.rocks) {
        assert!(a.at.distance(b.at) < 0.002, "{a:?} {b:?}");
        assert_eq!((a.rock, a.shape), (b.rock, b.shape));
    }
    for (a, b) in back.heights.data().iter().zip(terrain.heights.data()) {
        assert!((a - b).abs() < 0.02, "{a} {b}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Les parois d'un grand canyon tiennent dans le nombre de triangles demandé.
#[test]
fn walls_stay_within_their_triangles() {
    let terrain = country("un canyon de grès dans le désert", 1000, 4.0, 3);
    let (map, paint) = (&terrain.heights, terrain.rock_paint().unwrap());
    let whole = ([0, 0], [map.cols(), map.rows()]);
    for most in [60_000, 200_000] {
        let step = skin::step_within(map, &paint, most);
        let made = skin::mesh(map, &paint, whole, (step, &[])).indices.len() / 3;
        println!("{most} demandés, {made} faits, un point tous les {step:.2} m");
        assert!(made <= most && made > most / 5, "{made} pour {most}");
    }
}

#[test]
fn ground_behind_a_wall_is_not_drawn() {
    let terrain = country("un canyon de grès dans le désert", 512, 2.0, 3);
    let map = &terrain.heights;
    let paint = terrain.rock_paint().unwrap();
    let hidden = skin::hidden_ground(map, &paint, &terrain.holes);
    let wide = map.cols() - 1;
    let cells: Vec<_> = (0..hidden.len()).filter(|k| hidden[*k]).collect();
    assert!(cells.len() > 500, "{} cases cachées", cells.len());
    // Le sol affiché : les deux triangles de la case.
    let ground = |x: f32, z: f32| {
        let g = map.grid_coords(x, z).max(glam::Vec2::ZERO);
        let (i, j) = (g.x as isize, g.y as isize);
        let (u, v) = (g.x.fract(), g.y.fract());
        let (right, low) = (map.get(i + 1, j), map.get(i, j + 1));
        if u + v <= 1.0 {
            let h = map.get(i, j);
            h + (right - h) * u + (low - h) * v
        } else {
            let h = map.get(i + 1, j + 1);
            h + (low - h) * (1.0 - u) + (right - h) * (1.0 - v)
        }
    };
    // La peau est bien là, devant le sol retiré.
    let mut deepest = 0.0_f32;
    for (i, j) in cells.iter().map(|k| (k % wide, k / wide)) {
        let zone = ([i, j], [i + 1, j + 1]);
        let mesh = skin::mesh(map, &paint, zone, (0.8, &terrain.holes));
        assert!(!mesh.indices.is_empty(), "case ({i}, {j}) sans peau");
        for p in &mesh.positions {
            // Dans un creux, la peau peut passer un peu sous le pli du sol, sans s'ouvrir.
            deepest = deepest.max(ground(p[0], p[2]) - p[1]);
        }
    }
    println!("au plus {deepest:.2} m sous le sol");
    assert!(deepest < 0.5, "{deepest} m");
}

/// Le rendu lit la hauteur dans les couches et la part feuilletée : une couche plus haut, d'autres
/// lits ; un granite n'en a pas.
#[test]
fn bare_rock_tells_the_renderer_its_layers() {
    let beds = Subsoil::layered(&[(Rock::Shale, 4.0), (Rock::Granite, 6.0)]);
    let at = |y: f32| beds.grain_at(Vec3::new(12.0, y, -7.0));
    let low = at(1.0);
    assert!((at(3.0)[0] - low[0] - 2.0).abs() < 1e-3, "{low:?}");
    let seen: Vec<f32> = (0..20).map(|k| at(k as f32 * 0.5)[1]).collect();
    assert!(seen.contains(&1.0) && seen.contains(&0.0), "{seen:?}");
}
