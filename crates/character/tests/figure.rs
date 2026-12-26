//! Phase 77 — Figure. Validation : 50 personnages réalistes tous différents, générés depuis
//! des descriptions en français, sauvegardés en `.sefigure` puis relus à l'identique.

#![allow(clippy::unwrap_used)]

use std::collections::HashSet;
use std::path::PathBuf;

use se_character::{Catalog, FACE_SLIDERS, Figure};
use serde_json::json;

fn catalog() -> Catalog {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    Catalog::load(&root).unwrap()
}

const WHO: [&str; 10] = [
    "un homme",
    "une femme",
    "une vieille femme",
    "un vieil homme de 80 ans",
    "un jeune homme",
    "une jeune femme de 24 ans",
    "un adolescent",
    "une femme dans la cinquantaine",
    "un homme de 40 ans",
    "une grand-mère",
];
const LOOK: [&str; 10] = [
    "grand et mince, cheveux longs blonds, yeux bleus",
    "petite et ronde, cheveux bouclés roux, taches de rousseur, yeux verts",
    "costaud, crâne rasé, barbe longue, peau foncée",
    "chauve avec une moustache, visage anguleux, nez busqué",
    "cheveux courts noirs, peau mate, yeux marron, pommettes hautes",
    "chignon gris, rides, lèvres fines, yeux gris",
    "cheveux afro, peau noire, grands yeux, maquillée",
    "cheveux mi-longs châtains, visage doux, une cicatrice",
    "cheveux hérissés bleus, yeux vairons, mâchoire carrée",
    "queue de cheval brune, peau claire, lèvres pulpeuses, yeux noisette",
];
const WEAR: [&str; 5] = [
    "en pull et pantalon avec des bottes",
    "en t-shirt, short et baskets",
    "en débardeur et jupe, avec une casquette",
    "avec une cape et un chapeau",
    "en pull, jean et bonnet",
];

fn descriptions() -> Vec<String> {
    (0..50)
        .map(|i| {
            format!(
                "{} {} {}",
                WHO[i % 10],
                LOOK[(i * 3 + i / 10) % 10],
                WEAR[(i / 2) % 5]
            )
        })
        .collect()
}

#[test]
fn cinquante_figures_differentes_sauvegardees_et_relues() {
    let catalog = catalog();
    let dir = std::env::temp_dir().join(format!("se_figure_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut prints = HashSet::new();
    let mut looks = HashSet::new();
    for (i, text) in descriptions().iter().enumerate() {
        let (fig, report) = Figure::from_description(text, i as u64, &catalog);
        fig.validate(&catalog)
            .unwrap_or_else(|e| panic!("{text} : {e}"));
        assert!(
            report.understood.len() >= 4,
            "{text} : compris {:?}, ignoré {:?}",
            report.understood,
            report.ignored
        );
        assert!(prints.insert(fig.fingerprint()), "{text} : doublon");
        // Différents aussi à l'œil : pièces + couleurs + proportions du rendu.
        let ch = fig.to_character(&catalog);
        ch.validate(&catalog).unwrap();
        looks.insert(format!("{:?}{:?}{:?}", ch.parts, ch.colors, ch.proportions));
        let path = dir.join(format!("figure_{i:02}.sefigure"));
        std::fs::write(&path, fig.to_pretty_json()).unwrap();
        let back = Figure::from_file(&path).unwrap();
        assert_eq!(back, fig, "{text} : relu différent");
        assert_eq!(back.to_character(&catalog), ch);
    }
    assert_eq!(prints.len(), 50);
    assert_eq!(looks.len(), 50, "rendus identiques");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn la_description_est_respectee() {
    let catalog = catalog();
    let (fig, report) = Figure::from_description(
        "Une vieille femme rousse aux yeux verts, petite et mince, avec des taches de rousseur, nommée Odette",
        7,
        &catalog,
    );
    assert!(fig.feminite > 0.9 && fig.age >= 70, "{report:?}");
    assert_eq!(fig.name, "Odette");
    assert_eq!(fig.body["taille"], -0.75);
    assert_eq!(fig.body["poids"], -0.75);
    assert!(fig.skin.rousseur >= 0.6);
    assert!(
        fig.skin.rides > 0.6,
        "rides selon l'âge : {}",
        fig.skin.rides
    );
    let iris = se_character::parse_hex(&fig.eyes.iris).unwrap();
    assert!(
        iris[1] > iris[0] && iris[1] > iris[2],
        "yeux verts : {}",
        fig.eyes.iris
    );
    let hair = se_character::parse_hex(&fig.hair.couleur).unwrap();
    assert!(
        hair[0] > hair[1] * 1.5,
        "cheveux roux : {}",
        fig.hair.couleur
    );
    assert_eq!(fig.to_character(&catalog).parts["corps"], "corps_mince");
    // Même texte + même graine → même Figure ; autre graine → autre Figure.
    let again = Figure::from_description(
        "Une vieille femme rousse aux yeux verts, petite et mince, avec des taches de rousseur, nommée Odette",
        7,
        &catalog,
    )
    .0;
    assert_eq!(again, fig);
    let other = Figure::from_description("Une vieille femme rousse", 8, &catalog).0;
    assert_ne!(other.fingerprint(), fig.fingerprint());
}

#[test]
fn visage_curseurs_et_melanges() {
    let catalog = catalog();
    let mut fig = Figure::random(&catalog, 3);
    fig.face.sliders.clear();
    fig.face.blend.clear();
    fig.face.blend.insert("anguleux".into(), 1.0);
    fig.face.blend.insert("rond".into(), 1.0);
    let v = fig.face_values();
    let i = FACE_SLIDERS.iter().position(|n| *n == "joues").unwrap();
    assert!(
        (v[i] - 0.15).abs() < 1e-5,
        "moyenne de -0,5 et 0,8 : {}",
        v[i]
    );
    // Un curseur s'ajoute au mélange.
    let next = fig
        .patched(
            &json!({ "face": { "sliders": { "joues": 0.5 } } }),
            &catalog,
        )
        .unwrap();
    assert!((next.face_values()[i] - 0.65).abs() < 1e-5);
    // Les erreurs disent ce qui existe.
    let err = fig
        .patched(&json!({ "body": { "nageoire": 0.5 } }), &catalog)
        .unwrap_err()
        .to_string();
    assert!(err.contains("nageoire") && err.contains("epaules"), "{err}");
    let err = fig
        .patched(&json!({ "hair": { "style": "dreadlocks" } }), &catalog)
        .unwrap_err()
        .to_string();
    assert!(err.contains("afro"), "{err}");
}

#[test]
fn an_adjective_before_its_noun_is_understood() {
    let c = catalog();
    for seed in 0..12 {
        let say = |t: &str| Figure::from_description(t, seed, &c).0;
        assert_eq!(say("femme rousse aux longs cheveux").hair.style, "long");
        // Une peau claire va avec des cheveux roux ; ce que dit la phrase passe avant.
        let luma = |f: &Figure| {
            let hex = u32::from_str_radix(&f.skin.teinte[1..], 16).unwrap();
            (hex >> 16) + ((hex >> 8) & 255) + (hex & 255)
        };
        let red = luma(&say("femme rousse"));
        let dark = luma(&say("femme rousse à la peau noire"));
        assert!(red > 480 && dark < 380, "{red} {dark}");
        assert_eq!(say("homme aux cheveux longs").hair.style, "long");
        assert_eq!(say("femme aux courts cheveux noirs").hair.style, "court");
        // « grands » parle des yeux, pas de la taille.
        let eyes = say("femme aux grands yeux verts");
        assert!((eyes.face.sliders["yeux_taille"] - 0.8).abs() < 1e-6);
    }
}

#[test]
fn what_a_sentence_refuses_is_taken_off() {
    let catalog = catalog();
    let text = "homme de 40 ans, sans chapeau, sans barbe, sans cape";
    for seed in 0..40 {
        let (fig, report) = Figure::from_description(text, seed, &catalog);
        assert!(!fig.outfit.contains_key("chapeau"), "{seed}");
        assert!(!fig.outfit.contains_key("cape"), "{seed}");
        assert_eq!(fig.hair.barbe, "aucune", "{seed}");
        assert!(report.ignored.is_empty(), "{:?}", report.ignored);
    }
}

#[test]
fn lod_meches_et_peau() {
    let catalog = catalog();
    let (fig, _) = Figure::from_description("une femme aux cheveux longs", 1, &catalog);
    let lods = fig.lods();
    assert_eq!(lods.len(), 5);
    assert!(lods.windows(2).all(|w| w[0].triangles > w[1].triangles
        && w[0].distance < w[1].distance
        && w[0].hair_strands >= w[1].hair_strands));
    assert!(lods[0].hair_strands > 10_000 && lods[2].hair_cards);
    let strands = fig.hair_strands(1);
    assert_eq!(strands.len(), lods[1].hair_strands as usize);
    for s in strands.iter().take(500) {
        let root = s.points[0];
        let tip = s.points[s.points.len() - 1];
        let r = (root[0].powi(2) + root[1].powi(2) + root[2].powi(2)).sqrt();
        assert!((r - 0.1).abs() < 1e-4, "racine sur le crâne");
        assert!(tip[1] < root[1], "les cheveux longs retombent");
    }
    assert!(fig.hair_strands(2).is_empty(), "LOD 2 : cartes");
    assert_eq!(fig.hair_strands(1), fig.hair_strands(1), "déterministe");
    let (bald, _) = Figure::from_description("un homme chauve", 1, &catalog);
    assert_eq!(bald.base_strands(), 0);
    assert!(!bald.lods()[2].hair_cards);

    let map = fig.skin_map(64);
    assert_eq!(map.len(), 64 * 64 * 4);
    let mut smooth = fig.clone();
    smooth.skin.pores = 0.0;
    smooth.skin.rides = 0.0;
    smooth.skin.rousseur = 0.0;
    assert!(
        smooth
            .skin_map(64)
            .chunks(4)
            .all(|p| p[0] == 128 && p[1] == 0 && p[2] == 0)
    );
    let mut freckled = smooth.clone();
    freckled.skin.rousseur = 1.0;
    freckled.skin.rides = 1.0;
    let m = freckled.skin_map(64);
    assert!(m.chunks(4).any(|p| p[2] > 0), "taches de rousseur");
    assert!(m.chunks(4).any(|p| p[1] > 100), "rides");
}

#[test]
fn dark_skin_comes_with_dark_hair_and_eyes_unless_told() {
    let catalog = catalog();
    let green = |hex: &str| u8::from_str_radix(&hex[3..5], 16).unwrap();
    for seed in 0..40 {
        let (f, _) = Figure::from_description("femme noire de 30 ans", seed, &catalog);
        assert!(green(&f.hair.couleur) < 60, "{f:?}");
        assert!(green(&f.eyes.iris) < 75, "{f:?}");
    }
    let told = "femme noire de 30 ans, cheveux blonds, yeux verts";
    let (f, _) = Figure::from_description(told, 1, &catalog);
    assert!(green(&f.hair.couleur) > 120, "{}", f.hair.couleur);
    assert!(green(&f.eyes.iris) > 90, "{}", f.eyes.iris);
}
