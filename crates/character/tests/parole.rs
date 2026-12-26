//! Phase 200 : dix phrases, dans les langues du moteur, dites par une bouche qui ferme sur chaque p, b
//! et m ; et un PNJ débutant qui a le bon visage sans qu'on l'anime.

#![allow(clippy::unwrap_used)]

use se_character::speech::{Language, Phone};
use se_character::{Catalog, Character, Emotion, Expression, Line, LipSync, say, world_time};
use se_core::{FixedStep, Tick};
use se_ecs::world::World;

/// Les dix phrases du critère : p, b et m partout, au début, au milieu et à la fin des mots.
const SENTENCES: [(&str, &str); 10] = [
    ("fr", "Papa m'a promis une belle pomme et un bon pain."),
    ("fr", "Maman ne répond jamais avant midi, même en décembre."),
    ("en", "Bob bumped into my lamp and broke the bulb."),
    ("en", "Maybe tomorrow we will climb the map room steps."),
    ("es", "Mi primo Pablo compra pan blanco por la mañana."),
    ("de", "Am Abend bringt Mama immer bunte Blumen mit."),
    ("it", "Il bambino mangia sempre pane e prosciutto."),
    ("pt", "A minha prima comprou um bom livro para mim."),
    ("pl", "Proszę, mam pomysł na bardzo dobry obiad."),
    ("ja", "まいばん ぱんを たべます。"),
];

#[test]
fn les_levres_ferment_sur_chaque_p_b_m_des_dix_phrases() {
    let mut seen = 0;
    for (code, text) in SENTENCES {
        let lip = LipSync::from_text(text, 1.0).in_language(Language::from_code(code).unwrap());
        let speech = lip.speech().unwrap();
        for (said, start, end) in speech.timed() {
            if !matches!(said.phone, Phone::P | Phone::B | Phone::M) {
                continue;
            }
            seen += 1;
            // Sur les images d'un écran à 60 Hz qui tombent dans le son, il y en a une bouche fermée.
            let closed = (0..=20)
                .map(|k| start + (end - start) * k as f32 / 20.0)
                .map(|t| lip.weights_at(t))
                .filter(|w| w[3] > 0.95 && w[0] < 0.03)
                .count();
            assert!(
                closed * 3 >= 20,
                "« {text} », son à {start:.2} s : {closed}/21"
            );
        }
    }
    assert!(seen > 60, "{seen} sons fermés");
}

fn levels_at(world: &World, npc: se_ecs::entity::Entity, t: f64) -> [f32; 8] {
    world.get::<Expression>(npc).unwrap().levels(t)
}

#[test]
fn une_replique_suffit_au_visage_d_un_pnj() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let catalog = Catalog::load(&root).unwrap();
    let mut world = World::new();
    world.insert_resource(FixedStep(0.05));
    world.insert_resource(Tick(400));
    assert!((world_time(&world) - 20.0).abs() < 1e-4);
    let npc = world.spawn(Character::random(&catalog, 3)).id();
    let text = "Quelle joie de te revoir ! Hélas, mon frère est mort hier.";
    let length = say(&mut world, npc, &Line::new(text)).unwrap().unwrap();
    let lip = world.get::<LipSync>(npc).unwrap();
    assert_eq!(lip.text, text);
    assert!((lip.start - 20.0).abs() < 1e-4 && length > 2.0);
    let early = levels_at(&world, npc, 20.0 + f64::from(length) * 0.3);
    let late = levels_at(&world, npc, 20.0 + f64::from(length) * 0.9);
    let (joy, sad) = (Emotion::Joy as usize, Emotion::Sadness as usize);
    assert!(early[joy] > 0.4 && early[sad] < 0.1, "début : {early:?}");
    assert!(late[sad] > 0.4 && late[joy] < late[sad], "fin : {late:?}");

    // Le jeu demandé passe avant les mots ; un mot inconnu dit ce qui existe.
    let angry = Line {
        tone: Some("avec colère puis regrette"),
        ..Line::new("D'accord, je viens.")
    };
    say(&mut world, npc, &angry).unwrap();
    let wrong = Line {
        tone: Some("avec zèle"),
        ..Line::new("Oui.")
    };
    let error = say(&mut world, npc, &wrong).unwrap_err();
    assert!(
        error.contains("colere") || error.contains("colère"),
        "{error}"
    );
    // Une pierre ne parle pas.
    let stone = world.spawn_empty().id();
    assert_eq!(
        say(&mut world, stone, &Line::new("Bonjour.")).unwrap(),
        None
    );
    assert!(world.get::<LipSync>(stone).is_none());
}
