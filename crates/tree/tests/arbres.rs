//! Ce qu'un arbre demandé en une phrase doit respecter (phase 178).

use se_tree::{DISTANT_STEPS, Detail, Habit, Piece, Recipe, STEPS, Shape, TREES, TreeMesh};

type Outcome = Result<(), Box<dyn std::error::Error>>;

/// Empreinte de tout ce qui se dessine : places, images, triangles (FNV-1a).
fn print_of(mesh: &TreeMesh) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut eat = |bytes: &[u8]| {
        for b in bytes {
            hash = (hash ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3);
        }
    };
    for part in &mesh.parts {
        for v in &part.vertices {
            for f in v.at.to_array().into_iter().chain(v.uv.to_array()) {
                eat(&f.to_bits().to_le_bytes());
            }
        }
        for i in &part.indices {
            eat(&i.to_le_bytes());
        }
        for picture in part.pictures.iter().flatten() {
            eat(&picture.rgba);
        }
    }
    hash
}

#[test]
fn every_tree_has_the_published_size_of_its_age() -> Outcome {
    for kind in &TREES {
        for age in kind.ages {
            for seed in 0..12 {
                let mut recipe = Recipe::new(kind.name, seed)?;
                recipe.age = age;
                let size = kind.size_at(age);
                let (height, trunk) = recipe.stature()?;
                assert!(
                    (size.height[0]..=size.height[1]).contains(&height),
                    "{} de {age} ans : {height} m, attendu {:?}",
                    kind.name,
                    size.height
                );
                assert!(
                    (size.trunk[0]..=size.trunk[1]).contains(&(trunk * 100.0)),
                    "{} de {age} ans : {} cm, attendu {:?}",
                    kind.name,
                    trunk * 100.0,
                    size.trunk
                );
            }
        }
    }
    Ok(())
}

/// La taille promise est bien celle du bois dessiné, pas seulement celle annoncée.
#[test]
fn the_grown_wood_matches_the_promised_size() -> Outcome {
    for kind in &TREES {
        for age in kind.ages {
            let mut recipe = Recipe::new(kind.name, 7)?;
            recipe.age = age;
            let size = kind.size_at(age);
            let growth = recipe.grow()?;
            let top = growth.nodes.iter().map(|n| n.at.y).fold(0.0, f32::max);
            assert!(
                top >= size.height[0] * 0.97 && top <= size.height[1] * 1.03,
                "{} de {age} ans : bois jusqu'à {top} m, attendu {:?}",
                kind.name,
                size.height
            );
            let trunk: Vec<_> = growth.nodes.iter().filter(|n| n.trunk).collect();
            let above = (trunk.iter().position(|n| n.at.y >= 1.3)).ok_or("tronc absent")?;
            let (low, high) = (trunk[above - 1], trunk[above]);
            let t = (1.3 - low.at.y) / (high.at.y - low.at.y);
            let across = (low.radius + (high.radius - low.radius) * t) * 200.0;
            assert!(
                across >= size.trunk[0] * 0.9 && across <= size.trunk[1] * 1.1,
                "{} de {age} ans : tronc de {across} cm à 1,30 m, attendu {:?}",
                kind.name,
                size.trunk
            );
        }
    }
    Ok(())
}

#[test]
fn the_same_seed_gives_the_same_tree_and_another_seed_another_one() -> Outcome {
    for phrase in [
        "un vieux chêne",
        "un jeune bouleau penché par le vent",
        "un sapin enneigé",
    ] {
        let mesh = |seed| -> Result<u64, se_tree::TreeError> {
            Ok(print_of(
                &Recipe::from_phrase(phrase, Some(seed))?
                    .grow()?
                    .mesh(Detail::Mass),
            ))
        };
        assert_eq!(mesh(3)?, mesh(3)?, "{phrase}");
        assert_ne!(mesh(3)?, mesh(4)?, "{phrase}");
    }
    Ok(())
}

/// Les mêmes nombres sur Windows et sur Linux : aucun calcul ne dépend de la machine.
#[test]
fn the_trees_are_the_same_on_every_machine() -> Outcome {
    let mut got = Vec::new();
    for (phrase, detail) in PRINTS.map(|(p, d, _)| (p, d)) {
        let mesh = Recipe::from_phrase(phrase, Some(1))?.grow()?.mesh(detail);
        got.push((phrase, format!("{:016x}", print_of(&mesh))));
    }
    let expected: Vec<_> = PRINTS
        .iter()
        .map(|(p, _, h)| (*p, (*h).to_owned()))
        .collect();
    assert_eq!(
        got, expected,
        "si le dessin a changé exprès, recopier les empreintes"
    );
    Ok(())
}

const PRINTS: [(&str, Detail, &str); 4] = [
    ("un vieux sapin enneigé", Detail::Near, "88a6479676e23b08"),
    ("un érable en automne", Detail::Near, "d576ca8e18fcd46b"),
    (
        "un bouleau penché par le vent",
        Detail::Mass,
        "bcd3c67b211f9180",
    ),
    ("un palmier", Detail::Mass, "a1ed13a1327df54f"),
];

#[test]
fn every_mesh_can_be_drawn() -> Outcome {
    for kind in &TREES {
        for detail in [Detail::Near, Detail::Mass] {
            let mut recipe = Recipe::new(kind.name, 2)?;
            recipe.snow = 12.0;
            let mesh = recipe.grow()?.mesh(detail);
            assert!(mesh.sway.len() <= 64, "{} : {}", kind.name, mesh.sway.len());
            for (i, joint) in mesh.sway.iter().enumerate() {
                assert!(joint.parent.is_none_or(|p| (p as usize) < i));
                assert!(joint.pulse.is_finite() && joint.pulse > 0.0);
            }
            for part in &mesh.parts {
                let count = part.vertices.len() as u32;
                assert!(part.indices.iter().all(|i| *i < count), "{}", part.name);
                for v in &part.vertices {
                    assert!(v.at.is_finite() && v.uv.is_finite());
                    assert!(
                        (v.normal.length() - 1.0).abs() < 0.01,
                        "{} {:?}",
                        part.name,
                        v
                    );
                    assert!((v.joint as usize) < mesh.sway.len());
                }
            }
            if detail == Detail::Mass {
                let triangles = mesh.triangles();
                assert!(triangles < 16_000, "{} léger : {triangles}", kind.name);
            }
        }
    }
    Ok(())
}

#[test]
fn snow_bends_the_boughs_and_wind_leans_the_tree() -> Outcome {
    let mean = |recipe: &Recipe| -> Result<(f32, f32), se_tree::TreeError> {
        let growth = recipe.grow()?;
        let boughs: Vec<_> = growth.nodes.iter().filter(|n| !n.trunk).collect();
        let count = boughs.len() as f32;
        Ok((
            boughs.iter().map(|n| n.at.y).sum::<f32>() / count,
            boughs.iter().map(|n| n.at.x).sum::<f32>() / count,
        ))
    };
    let bare = Recipe::new("fir", 5)?;
    let mut laden = bare.clone();
    laden.snow = 40.0;
    assert!(mean(&laden)?.0 < mean(&bare)?.0 - 0.1);
    let still = Recipe::new("birch", 5)?;
    let mut leaning = still.clone();
    leaning.wind = 1.0;
    leaning.wind_from = 270.0;
    assert!(
        mean(&leaning)?.1 > mean(&still)?.1 + 0.5,
        "le vent vient de -X"
    );
    Ok(())
}

#[test]
fn a_family_keeps_its_species_and_varies_its_shape() -> Outcome {
    let recipe = Recipe::from_phrase("un vieux pin", Some(9))?;
    assert_eq!(recipe.variant(0), recipe);
    let mut seen = vec![print_of(&recipe.grow()?.mesh(Detail::Mass))];
    for n in 1..8 {
        let other = recipe.variant(n);
        other.validate()?;
        assert_eq!(
            (other.species.as_str(), other.season),
            ("pine", recipe.season)
        );
        assert!((other.age / recipe.age - 1.0).abs() <= 0.151);
        let print = print_of(&other.grow()?.mesh(Detail::Mass));
        assert!(!seen.contains(&print));
        seen.push(print);
    }
    Ok(())
}

#[test]
fn the_file_comes_back_unchanged_and_says_what_is_wrong() -> Outcome {
    let recipe = Recipe::from_phrase("un vieux sapin enneigé", Some(42))?;
    assert_eq!(Recipe::from_json(&recipe.to_json())?, recipe);
    let error = |text: &str| Recipe::from_json(text).err().map(|e| e.to_string());
    let unknown = error(r#"{"species": "sequoia", "age": 10}"#).unwrap_or_default();
    assert!(
        unknown.contains("sequoia") && unknown.contains("oak"),
        "{unknown}"
    );
    let old = error(r#"{"species": "oak", "age": 5000}"#).unwrap_or_default();
    assert!(old.contains("age") && old.contains("1000"), "{old}");
    assert!(error(r#"{"species": "oak", "age": 50, "colour": 3}"#).is_some());
    Ok(())
}

#[test]
fn leaves_follow_the_season_and_the_species() -> Outcome {
    let leaves = |phrase: &str| -> Result<usize, se_tree::TreeError> {
        let mesh = Recipe::from_phrase(phrase, Some(1))?
            .grow()?
            .mesh(Detail::Near);
        Ok(mesh
            .parts
            .iter()
            .filter(|p| p.name == "feuillage")
            .map(|p| p.triangles())
            .sum())
    };
    assert_eq!(leaves("un chêne en hiver")?, 0);
    assert!(leaves("un chêne en été")? > 10_000);
    assert!(leaves("un sapin en hiver")? > 10_000);
    assert!(TREES.iter().any(|t| t.habit == Habit::Palm));
    Ok(())
}

/// Vu de loin, l'arbre s'allège sans changer de silhouette.
#[test]
fn far_levels_are_lighter_and_keep_the_shape() -> Outcome {
    for kind in &TREES {
        let growth = Recipe::new(kind.name, 3)?.grow()?;
        let (mut mesh, mut error) = (growth.mesh(Detail::Near), 0.0);
        let (low, high) = mesh.bounds();
        for step in 1..=STEPS {
            let next = growth.mesh(Detail::Step(step));
            assert!(
                (next.triangles() as f32) < mesh.triangles() as f32 * 0.75,
                "{} niveau {step} : {} triangles après {}",
                kind.name,
                next.triangles(),
                mesh.triangles()
            );
            assert!(growth.step_error(step) > error);
            let (a, b) = next.bounds();
            let gap = (a - low).abs().max((b - high).abs()).max_element();
            assert!(
                gap < growth.height * 0.09,
                "{} niveau {step} : {gap} m",
                kind.name
            );
            (mesh, error) = (next, growth.step_error(step));
        }
    }
    Ok(())
}

/// Couper ne change ni le tronc ni les feuilles : la souche et le haut refont l'arbre entier.
#[test]
fn the_pieces_of_a_cut_tree_make_the_whole_tree() -> Outcome {
    for kind in &TREES {
        let recipe = Recipe::new(kind.name, 4)?;
        let whole = recipe.grow()?;
        let mass = whole.mass();
        let stump = recipe.grow()?.piece(Piece::Stump { at: 0.7 })?;
        let top = recipe.grow()?.piece(Piece::Top { at: 0.7 })?;
        let sum = stump.mass() + top.mass();
        assert!(
            (sum / mass - 1.0).abs() < 0.01,
            "{} : {sum} kg pour {mass}",
            kind.name
        );
        let leaves = |g: &se_tree::Growth| -> usize {
            let mesh = g.mesh(Detail::Near);
            (mesh.parts.iter())
                .filter(|p| p.name == "feuillage")
                .map(se_tree::Part::triangles)
                .sum()
        };
        assert_eq!(
            leaves(&whole),
            leaves(&stump) + leaves(&top),
            "{}",
            kind.name
        );
        // Le haut est posé sur sa coupe, et chaque bout est fermé.
        for piece in [&stump, &top] {
            assert!(
                piece
                    .mesh(Detail::Near)
                    .parts
                    .iter()
                    .any(|p| p.name == "bois coupé")
            );
        }
        let to = whole.trunk_length().min(3.0);
        let log = recipe.grow()?.piece(Piece::Log { from: 0.7, to })?;
        let (low, high) = log.mesh(Detail::Near).bounds();
        assert!(
            low.y.abs() < 0.1 && (high.y - (to - 0.7)).abs() < 0.15,
            "{} {low} {high}",
            kind.name
        );
    }
    Ok(())
}

#[test]
fn a_model_name_is_enough_to_draw_the_piece_again() -> Outcome {
    let shape = Shape {
        recipe: Recipe::from_phrase("un vieux chêne", Some(3))?,
        piece: Piece::Log { from: 1.5, to: 4.0 },
    };
    let read = Shape::from_model(&shape.model()).ok_or("préfixe")??;
    assert_eq!(read.piece, shape.piece);
    assert_eq!(
        print_of(&read.grow()?.mesh(Detail::Near)),
        print_of(&shape.grow()?.mesh(Detail::Near))
    );
    assert!(Shape::from_model("@arbre").is_none());
    let bad = Shape {
        piece: Piece::Stump { at: 90.0 },
        ..shape
    };
    assert!(
        bad.grow()
            .is_err_and(|e| e.to_string().contains("piece.at"))
    );
    Ok(())
}

/// Tout au loin, un tronc plus fin qu'un pixel disparaît au lissage entre images (vu en qualité
/// haute : un pin sans tronc à 300 m). Quand un niveau commence, son écart annoncé fait un pixel :
/// le tronc en couvre assez, du pied à la couronne,
/// pour en faire encore un entier quand le niveau suivant prend la suite, sans dépasser cet écart de
/// chaque côté.
#[test]
fn a_distant_trunk_never_gets_thinner_than_a_pixel() {
    for phrase in ["un pin", "un hêtre", "un bouleau", "un palmier", "un sapin"] {
        let growth = Recipe::from_phrase(phrase, Some(3))
            .unwrap()
            .grow()
            .unwrap();
        for step in 1..=DISTANT_STEPS {
            let detail = Detail::Distant(step);
            let pixel = growth.height * detail.far_error();
            let mesh = growth.mesh(detail);
            let wood = &mesh.parts[0].vertices;
            // Chaque rangée du tronc, du pied au bas de la couronne.
            let bare = (growth.crown[0] * 0.9).min(growth.height * 0.8);
            let rows: Vec<_> = (wood.chunks(4).take_while(|r| r[0].at.y < bare)).collect();
            assert!(!rows.is_empty(), "{phrase} : pas de tronc");
            for foot in rows {
                let wide = |side: fn(&glam::Vec3) -> f32| {
                    let (lo, hi) = (foot.iter()).fold((f32::MAX, f32::MIN), |(lo, hi), v| {
                        (lo.min(side(&v.at)), hi.max(side(&v.at)))
                    });
                    hi - lo
                };
                // 1,5 pixel pour un tronc droit ; celui du palmier penche.
                for width in [wide(|v| v.x), wide(|v| v.z)] {
                    assert!(
                        width >= pixel * 2f32.sqrt()
                            && width <= (pixel * 2.01).max(growth.trunk * 2.0 + pixel),
                        "{phrase}, niveau {step} : tronc de {width} m pour un pixel de {pixel} m"
                    );
                }
            }
        }
    }
}
