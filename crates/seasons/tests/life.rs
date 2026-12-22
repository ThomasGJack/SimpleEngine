//! Phase 162 : une année de végétation, comparée à des valeurs réelles.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use se_ecs::{Climate, PlantZone, Planting, Sown};
use se_seasons::climate::weather_of;
use se_seasons::{Ground, SPECIES, system::new_life};

fn planting(name: &str) -> Planting {
    let s = se_seasons::species(name).unwrap();
    Planting::new(
        [64.0, 64.0],
        vec![Sown {
            species: name.to_owned(),
            density: s.density,
        }],
    )
}

struct Run {
    ground: Ground,
    zone: PlantZone,
    climate: Climate,
    latitude: f32,
}

impl Run {
    fn new(planting: &Planting, climate: (Climate, f32), day: i64) -> Self {
        let ground = Ground::new(planting, 0.0).unwrap();
        let life = new_life(planting, &ground, &climate.0, climate.1, day);
        Self {
            ground,
            zone: life.zones[0].clone(),
            climate: climate.0,
            latitude: climate.1,
        }
    }

    fn until(&mut self, day: i64) {
        self.ground.advance(0, &mut self.zone, day, |d| {
            weather_of(&self.climate, self.latitude, d, 0.0)
        });
    }

    /// Récolte (t/ha).
    fn harvest(&self) -> f32 {
        let c = self.zone.cohorts.first();
        c.map_or(0.0, |c| {
            c.mass * SPECIES[self.index()].harvest * c.fruit * c.alive / 100.0
        })
    }

    fn index(&self) -> usize {
        SPECIES
            .iter()
            .position(|s| s.name == self.ground.species[0].name)
            .unwrap()
    }
}

#[test]
fn a_broadleaf_forest_goes_through_the_four_seasons_without_a_jump() {
    let mut run = Run::new(&planting("oak"), Climate::preset("temperate").unwrap(), 365);
    let (mut full, mut golden, mut bare) = (None, None, None);
    let mut last = run.zone.cohorts[0].clone();
    assert_eq!(last.leaves, 0.0, "en janvier, les branches sont nues");
    for day in 365..730 {
        run.until(day);
        let c = run.zone.cohorts[0].clone();
        for (name, a, b) in [
            ("feuilles", last.leaves, c.leaves),
            ("couleur", last.turn, c.turn),
            ("fleurs", last.bloom, c.bloom),
            ("taille", last.height, c.height),
            ("vivantes", last.alive, c.alive),
        ] {
            // La couleur se remet à zéro quand il n'y a plus de feuille.
            let hidden = name == "couleur" && c.leaves <= 0.0;
            assert!(
                (a - b).abs() < 0.2 || hidden,
                "jour {day}, {name} : {a} puis {b}"
            );
        }
        let date = day - 365;
        if c.leaves > 0.95 && full.is_none() {
            full = Some(date);
        }
        if c.turn > 0.5 && c.leaves > 0.5 && golden.is_none() {
            golden = Some(date);
        }
        if golden.is_some() && c.leaves < 0.05 && bare.is_none() {
            bare = Some(date);
        }
        last = c;
    }
    // En plaine tempérée : feuilles sorties fin avril, dorées en octobre, tombées en novembre.
    let (full, golden, bare) = (full.unwrap(), golden.unwrap(), bare.unwrap());
    assert!((100..135).contains(&full), "feuilles : jour {full}");
    assert!((275..310).contains(&golden), "couleurs : jour {golden}");
    assert!((305..345).contains(&bare), "branches nues : jour {bare}");
    assert!(
        run.zone.litter > 200.0,
        "feuilles au sol : {}",
        run.zone.litter
    );
}

/// Tapis d'aiguilles d'une pinède : 300 à 1500 g/m² mesurés, stables d'une année à l'autre.
#[test]
fn a_pine_forest_keeps_its_carpet_of_needles() {
    for climate in ["temperate", "mediterranean", "boreal"] {
        let climate = Climate::preset(climate).unwrap();
        let mut run = Run::new(&planting("pine"), climate, 365);
        for year in 1..8 {
            run.until(365 + 365 * year);
            println!("année {year} : {:.0} g/m²", run.zone.litter);
            assert!((200.0..1800.0).contains(&run.zone.litter));
        }
    }
}

#[test]
fn a_dry_field_dies_and_a_watered_one_gives_a_real_harvest() {
    // Tonnes par hectare en champ irrigué bien mené (FAO-66) : blé 6 à 9, maïs 9 à 13 ;
    // pommes de terre et tomates en matière sèche : 6 à 13 et 3 à 7.
    for (name, low, high) in [
        ("wheat", 5.5, 9.0),
        ("corn", 8.5, 13.5),
        ("potato", 6.0, 13.0),
        ("tomato", 3.0, 7.0),
    ] {
        let desert = Climate {
            rain: 0.0,
            ..Climate::preset("mediterranean").unwrap().0
        };
        let mut field = planting(name);
        field.regrows = false;
        let mut dry = Run::new(&field, (desert.clone(), 43.0), 365 + 85);
        field.irrigation = 8.0;
        let mut wet = Run::new(&field, (desert, 43.0), 365 + 85);
        let mut best = 0.0f32;
        for day in 365 + 85..365 + 300 {
            dry.until(day);
            wet.until(day);
            best = best.max(wet.harvest());
        }
        assert!(
            dry.zone.cohorts.is_empty(),
            "{name} sans eau : {:?}",
            dry.zone
        );
        assert!((low..=high).contains(&best), "{name} : {best} t/ha");
    }
}

#[test]
fn a_zone_left_alone_ends_where_a_continuous_one_does() {
    let mut mixed = planting("oak");
    for name in ["spruce", "bush", "poppy"] {
        mixed.plants.push(planting(name).plants[0].clone());
    }
    let start = Run::new(&mixed, Climate::preset("continental").unwrap(), 365 + 100);
    let (mut watched, mut left) = (start.zone.clone(), start.zone.clone());
    // Un orage de la scène arrose les deux le dixième jour.
    for zone in [&mut watched, &mut left] {
        se_seasons::system::pour(zone, 365 + 110, 25.0);
    }
    let day = |d| weather_of(&start.climate, start.latitude, d, 0.0);
    for d in 365 + 100..=365 + 130 {
        start.ground.advance(5, &mut watched, d, day);
    }
    start.ground.advance(5, &mut left, 365 + 130, day);
    assert_eq!(watched, left);
    assert_ne!(left, start.zone);
}

#[test]
fn a_forest_grows_back_after_a_cut_and_lasts_for_centuries() {
    let mut mixed = planting("oak");
    mixed.plants[0].density = 0.01;
    for (name, density) in [("spruce", 0.012), ("birch", 0.008)] {
        mixed.plants.push(Sown {
            species: name.to_owned(),
            density,
        });
    }
    let mut run = Run::new(&mixed, Climate::preset("temperate").unwrap(), 365);
    let trees = |run: &Run| -> f32 {
        run.zone
            .cohorts
            .iter()
            .map(|c| c.count as f32 * c.alive * c.height)
            .sum()
    };
    let before = trees(&run);
    assert!((before - 0.03 * 4096.0).abs() < 8.0, "{before}");
    run.zone.cohorts.clear();
    let mut heights = Vec::new();
    for year in [1, 5, 20, 60, 300] {
        run.until(365 + 365 * year);
        heights.push(trees(&run));
    }
    assert!(heights[0] < before * 0.1, "{heights:?}");
    assert!(
        heights.windows(2).take(3).all(|w| w[1] > w[0] * 1.1),
        "{heights:?}"
    );
    assert!(heights[3] > before * 0.6, "{heights:?}");
    assert!((0.5..1.6).contains(&(heights[4] / before)), "{heights:?}");
}
