//! Phase 161 : l'eau sur grille comparée aux lois connues.
#![allow(clippy::unwrap_used)]

use se_liquid::{Edge, FlowGrid, Flowing, Swell};

const G: f32 = 9.81;
/// Eau sans frottement, pour comparer aux solutions exactes.
const IDEAL: Flowing = Flowing {
    viscosity: 0.0,
    roughness: 0.0,
    ..Flowing::WATER
};

/// Fermé partout sauf en bas de la pente.
const DOWNHILL: [Edge; 4] = [Edge::Wall, Edge::Open, Edge::Wall, Edge::Wall];

fn grid(size: [u32; 2], cell: f32) -> FlowGrid {
    FlowGrid::new(size, cell).unwrap()
}

fn run(grid: &mut FlowGrid, flowing: Flowing, seconds: f32) {
    for _ in 0..(seconds / 0.05).round() as u32 {
        grid.step(flowing, 0.05);
    }
}

/// Position (m) où la surface passe sous `level`, en venant de la gauche.
fn front(grid: &FlowGrid, level: f32) -> f32 {
    let last = (0..grid.size()[0])
        .rev()
        .find(|x| grid.surface(*x, 1) > level)
        .unwrap_or(0);
    let (a, b) = (grid.surface(last, 1), grid.surface(last + 1, 1));
    (last as f32 + 0.5 + (a - level) / (a - b).max(1e-6)) * grid.cell()
}

/// Critère : dans 1 m d'eau, une onde avance à √(g·h) = 3,13 m/s, à 5 % près.
#[test]
fn a_wave_in_one_metre_of_water_runs_at_3_1_metres_per_second() {
    for (depth, cell) in [(1.0f32, 0.5f32), (0.25, 0.25), (4.0, 1.0), (1.0, 2.0)] {
        let mut pool = grid([600, 3], cell);
        let bump = 0.01 * depth;
        // Vague lisse contre le mur, longue devant une case : elle part d'un seul côté.
        for x in 0..600 {
            let s = x as f32 / 12.0;
            let height = depth + bump * (-s * s).exp();
            for z in 0..3 {
                pool.pour(x, z, f64::from(height * cell * cell));
            }
        }
        let crest = |pool: &FlowGrid| {
            // Centre du haut de la bosse qui part vers +X.
            let top = (20..600).max_by(|a, b| pool.surface(*a, 1).total_cmp(&pool.surface(*b, 1)));
            let top = top.unwrap();
            let (mut sum, mut at) = (0.0f64, 0.0f64);
            for x in top - 12..=(top + 12).min(599) {
                let rise = f64::from((pool.surface(x, 1) - depth).max(0.0));
                sum += rise;
                at += rise * f64::from((x as f32 + 0.5) * cell);
            }
            at / sum
        };
        let expected = (G * depth).sqrt();
        let first = 100.0 * cell / expected;
        run(&mut pool, IDEAL, first);
        let start = crest(&pool);
        let time = 150.0 * cell / expected;
        let ticks = (time / 0.05).round();
        run(&mut pool, IDEAL, time);
        let speed = (crest(&pool) - start) as f32 / (ticks * 0.05);
        println!("{depth} m d'eau, cases de {cell} m : {speed:.3} m/s, loi {expected:.3}");
        assert!((speed / expected - 1.0).abs() < 0.05, "{speed} m/s");
    }
}

/// Bassin qui balance : la période vaut 2L/√(g·h), et l'onde ne s'amortit pas toute seule.
#[test]
fn a_basin_sloshes_with_the_right_period() {
    let mut pool = grid([80, 4], 0.25);
    let length = 20.0f32;
    for x in 0..80 {
        let phase = std::f32::consts::PI * (x as f32 + 0.5) / 80.0;
        for z in 0..4 {
            pool.pour(x, z, f64::from((1.0 + 0.01 * phase.cos()) * 0.0625));
        }
    }
    let period = 2.0 * length / (G * 1.0).sqrt();
    let mut crossings = Vec::new();
    let mut last = pool.surface(0, 0) - 1.0;
    let mut highest = 0.0f32;
    for tick in 1..=(5.2 * period / 0.05) as u32 {
        pool.step(IDEAL, 0.05);
        let now = pool.surface(0, 0) - 1.0;
        if last < 0.0 && now >= 0.0 {
            crossings.push(tick as f32 * 0.05);
        }
        if tick as f32 * 0.05 > 4.0 * period {
            highest = highest.max(now);
        }
        last = now;
    }
    let measured = (crossings[crossings.len() - 1] - crossings[0]) / (crossings.len() - 1) as f32;
    println!(
        "période {measured:.2} s, loi {period:.2} s ; après 4 périodes il reste {highest:.4} m sur 0,01"
    );
    assert!((measured / period - 1.0).abs() < 0.03, "{measured}");
    assert!(highest > 0.008, "{highest}");
}

/// Barrage rompu sur un sol mouillé (Stoker, 1957) : hauteur et vitesse du front.
#[test]
fn a_broken_dam_follows_stoker() {
    let (left, right) = (2.0f32, 0.5f32);
    let mut canal = grid([1000, 3], 0.25);
    for x in 0..1000 {
        for z in 0..3 {
            let h = if x < 500 { left } else { right };
            canal.pour(x, z, f64::from(h * 0.0625));
        }
    }
    // Hauteur h du palier : résolution exacte par dichotomie.
    let bore = |h: f32| (h - right) * (0.5 * G * (h + right) / (h * right)).sqrt();
    let fan = |h: f32| 2.0 * ((G * left).sqrt() - (G * h).sqrt());
    let (mut low, mut high) = (right, left);
    for _ in 0..40 {
        let mid = 0.5 * (low + high);
        if bore(mid) < fan(mid) {
            low = mid
        } else {
            high = mid
        }
    }
    let (h, u) = (low, fan(low));
    let front_speed = h * u / (h - right);
    run(&mut canal, IDEAL, 10.0);
    let plateau = canal.depth(500 + (u * 10.0 / 0.25) as u32 / 2, 1);
    let first = front(&canal, 0.5 * (h + right));
    run(&mut canal, IDEAL, 10.0);
    let speed = (front(&canal, 0.5 * (h + right)) - first) / 10.0;
    let flow = canal.velocity(540, 1)[0];
    println!(
        "palier {plateau:.3} m (loi {h:.3}), courant {flow:.3} m/s (loi {u:.3}), front {speed:.3} m/s (loi {front_speed:.3})"
    );
    assert!((plateau / h - 1.0).abs() < 0.03, "{plateau}");
    assert!((flow / u - 1.0).abs() < 0.03, "{flow}");
    assert!((speed / front_speed - 1.0).abs() < 0.03, "{speed}");
}

/// Barrage rompu sur un sol sec (Ritter, 1892) : à l'endroit du barrage, 4/9 de la hauteur.
#[test]
fn a_broken_dam_on_dry_ground_follows_ritter() {
    let mut canal = grid([1200, 3], 0.25);
    canal.fill(1.0, |x, _| x < 600);
    run(&mut canal, IDEAL, 15.0);
    let at_dam = canal.depth(600, 1);
    let speed = canal.velocity(600, 1)[0];
    let c = G.sqrt();
    let toe = (front(&canal, 0.01) - 150.0) / 15.0;
    println!(
        "au barrage {at_dam:.3} m (loi 0,444), {speed:.3} m/s (loi {:.3}), front {toe:.2} m/s (loi {:.2} à 1 cm)",
        2.0 / 3.0 * c,
        2.0 * c - 3.0 * (G * 0.01).sqrt()
    );
    assert!((at_dam - 4.0 / 9.0).abs() < 0.03, "{at_dam}");
    assert!((speed / (2.0 / 3.0 * c) - 1.0).abs() < 0.05, "{speed}");
    assert!(
        (toe / (2.0 * c - 3.0 * (G * 0.01).sqrt()) - 1.0).abs() < 0.08,
        "{toe}"
    );
}

/// Rivière en pente : le frottement donne la vitesse de Manning, U = h^⅔ √pente / n.
#[test]
fn a_river_settles_at_the_speed_of_manning() {
    for (slope, rate) in [(0.005f32, 1.0f32), (0.02, 0.2), (0.1, 0.02)] {
        let mut river = grid([200, 3], 1.0);
        for x in 0..200 {
            for z in 0..3 {
                river.set_bed(x, z, (200 - x) as f32 * slope);
            }
        }
        river.set_edges(DOWNHILL);
        // `rate` m³/s par mètre de large.
        for _ in 0..12_000 {
            for z in 0..3 {
                river.pour(0, z, f64::from(rate * 0.05));
            }
            river.step(Flowing::WATER, 0.05);
        }
        let (depth, speed) = (river.depth(100, 1), river.velocity(100, 1)[0]);
        let law = depth.powf(2.0 / 3.0) * slope.sqrt() / 0.03;
        println!(
            "pente {slope} : {depth:.3} m, {speed:.3} m/s, Manning {law:.3}, débit {:.3}/{rate}",
            depth * speed
        );
        assert!((speed / law - 1.0).abs() < 0.05, "{speed} contre {law}");
        assert!((depth * speed / rate - 1.0).abs() < 0.02);
    }
}

/// Liquide épais sur une pente : film de Nusselt, U = ρ g pente h² / 3µ.
#[test]
fn honey_creeps_like_nusselt() {
    let honey = Flowing {
        density: 1420.0,
        viscosity: 10.0,
        roughness: 0.0,
        yield_stress: 0.0,
        gravity: G,
    };
    let mut plate = grid([100, 3], 0.05);
    for x in 0..100 {
        for z in 0..3 {
            plate.set_bed(x, z, (100 - x) as f32 * 0.05 * 0.2);
        }
    }
    plate.set_edges(DOWNHILL);
    for _ in 0..24_000 {
        for z in 0..3 {
            plate.pour(0, z, 2e-4 * 0.05 * 0.05);
        }
        plate.step(honey, 0.05);
    }
    let (depth, speed) = (plate.depth(50, 1), plate.velocity(50, 1)[0]);
    let law = 1420.0 * G * 0.2 * depth * depth / 30.0;
    println!(
        "miel : {:.1} mm, {:.2} mm/s, loi {:.2}",
        depth * 1e3,
        speed * 1e3,
        law * 1e3
    );
    assert!((speed / law - 1.0).abs() < 0.05);
}

/// Une boue garde une pente : elle s'arrête quand sa contrainte seuil porte son poids.
#[test]
fn mud_stops_on_a_slope_and_water_does_not() {
    let mud = Flowing {
        density: 1600.0,
        viscosity: 1.0,
        yield_stress: 200.0,
        ..Flowing::WATER
    };
    let spread = |flowing: Flowing| {
        let mut yard = grid([60, 60], 0.25);
        for _ in 0..400 {
            yard.pour(30, 30, 1.0 / 400.0);
            yard.step(flowing, 0.05);
        }
        run(&mut yard, flowing, 60.0);
        (yard.depth(30, 30), yard.substeps())
    };
    let (mud_height, mud_steps) = spread(mud);
    let (water_height, _) = spread(Flowing::WATER);
    println!("au centre : boue {mud_height:.3} m, eau {water_height:.4} m");
    assert!(mud_height > 0.1 && water_height < 0.01);
    assert_eq!(mud_steps, 0, "la boue arrêtée ne se calcule plus");
}

/// Canal de 40 m coupé au milieu : débit par mètre de large, retenue tenue à `head` m.
fn discharge(head: f32, tail: f32, close: impl Fn(&mut FlowGrid)) -> f32 {
    let mut canal = grid([80, 3], 0.5);
    canal.set_edges([Edge::Level(head), Edge::Level(tail), Edge::Wall, Edge::Wall]);
    canal.fill(head, |x, _| x < 40);
    canal.fill(tail, |x, _| x >= 40);
    close(&mut canal);
    run(&mut canal, Flowing::WATER, 120.0);
    let mut flow = 0.0;
    for _ in 0..400 {
        canal.step(Flowing::WATER, 0.05);
        flow += canal.velocity(45, 1)[0] * canal.depth(45, 1) / 400.0;
    }
    flow
}

/// Muret : q = 0,415 √(2g) H^1,5 (Rehbock). Vanne levée de a : q = 0,61 a √(2g H).
#[test]
fn walls_and_gates_let_the_right_flow_through() {
    for over in [0.2f32, 0.5] {
        let flow = discharge(2.0 + over, 0.3, |canal| {
            for z in 0..3 {
                canal.set_wall(39, z, 0, Some(2.0), None);
            }
        });
        let law = 0.415 * (2.0 * G).sqrt() * over.powf(1.5);
        println!("muret, lame de {over} m : {flow:.3} m²/s, loi {law:.3}");
        assert!((flow / law - 1.0).abs() < 0.1, "{flow} contre {law}");
    }
    for opening in [0.1f32, 0.3] {
        let flow = discharge(3.0, 0.0, |canal| {
            for z in 0..3 {
                canal.set_wall(39, z, 0, None, Some(opening));
            }
        });
        let law = 0.61 * opening * (2.0 * G * (3.0 - 0.61 * opening)).sqrt();
        println!("vanne levée de {opening} m : {flow:.3} m²/s, loi {law:.3}");
        assert!((flow / law - 1.0).abs() < 0.1, "{flow} contre {law}");
    }
}

/// L'eau plane reste plane, sur n'importe quel fond, et ne coûte plus rien.
#[test]
fn still_water_stays_still_and_costs_nothing() {
    let mut lake = grid([100, 100], 1.0);
    for z in 0..100 {
        for x in 0..100 {
            let (a, b) = (x as f32 * 0.31, z as f32 * 0.17);
            lake.set_bed(x, z, 700.0 + a.sin() * 2.0 + b.cos() * 3.0);
        }
    }
    lake.fill(701.0, |_, _| true);
    let before = lake.volume();
    run(&mut lake, IDEAL, 5.0);
    for z in 0..100 {
        for x in 0..100 {
            if lake.depth(x, z) > 0.0 {
                assert_eq!(lake.surface(x, z), 701.0);
            }
        }
    }
    assert_eq!((lake.substeps(), lake.activity()), (0, 0.0));
    assert_eq!(lake.volume(), before);
}

/// Critère : moins de 0,1 % de perte en une heure. Ici, aucune : le compte tombe juste au
/// micromètre près, avec pluie, pompe, bord ouvert, murets et terrain accidenté.
#[test]
fn not_a_drop_is_lost_in_an_hour() {
    let mut town = grid([64, 64], 2.0);
    for z in 0..64 {
        for x in 0..64 {
            let (a, b) = (x as f32 * 0.4, z as f32 * 0.3);
            town.set_bed(x, z, a.sin() * b.cos() * 2.0 + (64 - x) as f32 * 0.02);
        }
    }
    for z in 10..40 {
        town.set_wall(20, z, 0, Some(3.0), None);
    }
    town.set_edges(DOWNHILL);
    town.fill(4.0, |x, _| x <= 20);
    for tick in 0..72_000u32 {
        if tick % 10 == 0 {
            town.pour(tick % 64, (tick / 64) % 64, 0.05);
            town.pour(32, 32, -0.02);
        }
        town.step(Flowing::WATER, 0.05);
    }
    println!("{:.3} m³, {:?}", town.volume(), town.ledger());
    assert!(town.ledger().left > 100.0);
    assert_eq!(town.drift(), 0.0);
}

/// Le calcul ne dépend pas du nombre de fils : tous les clients voient la même inondation.
#[test]
fn any_number_of_threads_gives_the_same_flood() {
    let flood = |threads: usize| {
        se_core::set_worker_threads(threads);
        let mut town = grid([150, 90], 1.0);
        for z in 0..90 {
            for x in 40..150 {
                if x % 20 < 10 && z % 15 < 9 {
                    town.set_bed(x, z, 20.0);
                }
            }
        }
        town.fill(5.0, |x, _| x < 35);
        run(&mut town, Flowing::WATER, 20.0);
        town.fingerprint()
    };
    let one = flood(1);
    assert_eq!(one, flood(4));
    assert_eq!(one, flood(0));
}

/// Donne au fond d'un canal la hauteur `bed(x)`, `x` en mètres.
fn shape(canal: &mut FlowGrid, bed: impl Fn(f32) -> f32) {
    let (size, cell) = (canal.size(), canal.cell());
    for z in 0..size[1] {
        for x in 0..size[0] {
            canal.set_bed(x, z, bed((x as f32 + 0.5) * cell));
        }
    }
}

/// Hauteur des vagues (creux à crête) en quelques colonnes d'un canal, pendant `seconds`.
fn wave_heights(canal: &mut FlowGrid, flowing: Flowing, at: &[u32], seconds: f32) -> Vec<f32> {
    let mut range = vec![(f32::MAX, f32::MIN); at.len()];
    for _ in 0..(seconds / 0.05).round() as u32 {
        canal.step(flowing, 0.05);
        for (x, range) in at.iter().zip(&mut range) {
            let level = canal.surface(*x, 1);
            *range = (range.0.min(level), range.1.max(level));
        }
    }
    range.iter().map(|(low, high)| high - low).collect()
}

/// Loi de Green : en passant de 4 m à 1 m d'eau, une petite houle monte de 4^¼ = 1,41 (une
/// grande se redresse déjà). Au bout, elle
/// sort par le bord sans revenir.
#[test]
fn swell_rises_over_a_shoal_and_leaves_through_the_far_edge() {
    let mut canal = grid([800, 3], 0.5);
    let swell = |height| {
        Edge::Swell(Swell {
            level: 4.0,
            height,
            period: 10.0,
        })
    };
    shape(&mut canal, |x| (x - 100.0).clamp(0.0, 200.0) / 200.0 * 3.0);
    canal.fill(4.0, |_, _| true);
    canal.set_edges([swell(0.004), swell(0.0), Edge::Wall, Edge::Wall]);
    run(&mut canal, IDEAL, 120.0);
    let at: Vec<u32> = (0..10)
        .map(|i| 20 + i * 15)
        .chain((0..10).map(|i| 640 + i * 15))
        .collect();
    let heights = wave_heights(&mut canal, IDEAL, &at, 160.0);
    let mean = |h: &[f32]| h.iter().sum::<f32>() / h.len() as f32;
    let (deep, shallow) = (mean(&heights[..10]), mean(&heights[10..]));
    println!(
        "houle de {deep:.5} m, puis {shallow:.5} m : × {:.3}",
        shallow / deep
    );
    assert!((deep / 0.004 - 1.0).abs() < 0.05, "{deep}");
    assert!((shallow / deep / 4f32.powf(0.25) - 1.0).abs() < 0.05);
    // Une onde renvoyée ferait des ventres et des nœuds.
    assert!(
        heights[10..]
            .iter()
            .all(|h| (h / shallow - 1.0).abs() < 0.08)
    );
}

/// Sur une plage, les vagues montent, se brisent, et perdent leur hauteur avec la profondeur.
#[test]
fn swell_breaks_on_a_beach() {
    let mut beach = grid([400, 3], 0.5);
    shape(&mut beach, |x| x / 33.0);
    beach.fill(4.0, |_, _| true);
    let swell = Swell {
        level: 4.0,
        height: 1.2,
        period: 8.0,
    };
    beach.set_edges([Edge::Swell(swell), Edge::Wall, Edge::Wall, Edge::Wall]);
    run(&mut beach, Flowing::WATER, 120.0);
    let at: Vec<u32> = (0..27).map(|i| i * 10).collect();
    let heights = wave_heights(&mut beach, Flowing::WATER, &at, 160.0);
    let still = |x: u32| 4.0 - (x as f32 + 0.5) * 0.5 / 33.0;
    let highest = heights.iter().copied().fold(0.0, f32::max);
    println!("au large {:.2} m, au plus haut {highest:.2} m", heights[0]);
    assert!((heights[0] / 1.2 - 1.0).abs() < 0.1, "{}", heights[0]);
    assert!((1.35..1.7).contains(&highest), "{highest}");
    // Zone où elles se brisent : 0,4 à 0,8 fois la profondeur sur les plages mesurées.
    for (x, h) in at.iter().zip(&heights) {
        let depth = still(*x);
        if (1.0..2.5).contains(&depth) {
            println!(
                "{depth:.2} m d'eau : vagues de {h:.2} m, rapport {:.2}",
                h / depth
            );
            assert!((0.4..0.8).contains(&(h / depth)));
        }
    }
    assert_eq!(beach.drift(), 0.0);
}
