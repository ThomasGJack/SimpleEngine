//! Validation de la phase 68 : un PNJ forgeron propulsé par le modèle maison, affiné en
//! 3 itérations depuis le modèle de base du moteur (`assets/talk/base.setalk`), répond en
//! français à 20 questions jamais vues : première phrase < 0,5 s, ≥ 15 mots/s, < 200 Mo de
//! RAM (mesurée dans un processus à part), aucune contradiction avec le lore, quête
//! existante proposée et retenue par le serveur, note qui monte à chaque itération.
//!
//! `cargo test --release -p se_brain --test talk_validation -- --nocapture`

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use se_brain::Precision;
use se_brain::talk::data::{Exchange, Topic};
use se_brain::talk::ecs::validate_intent;
use se_brain::talk::eval::score_reply;
use se_brain::talk::file::{TalkSpec, load_talk, save_talk};
use se_brain::talk::infer::GenOptions;
use se_brain::talk::iterate::{IterateOptions, eval_lexicon, finetune};
use se_brain::talk::world::{Intent, LoreFact, Persona, QuestInfo, ShopItem, TalkWorld, Turn};

fn base_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

fn forgeron() -> (Persona, TalkWorld) {
    let persona = Persona {
        name: "Brunhild".into(),
        role: "forgeron".into(),
        home: "Valbrume".into(),
        traits: vec!["bourru".into(), "honnête".into()],
        shop: vec![
            ShopItem {
                item: "épée".into(),
                price: 14,
            },
            ShopItem {
                item: "hache".into(),
                price: 9,
            },
            ShopItem {
                item: "bouclier".into(),
                price: 18,
            },
        ],
        quests: vec!["fer_forge".into()],
        banned_words: vec!["merde".into()],
        max_tokens: 60,
    };
    let fact = |id: &str, text: &str| LoreFact {
        id: id.into(),
        text: text.into(),
    };
    let world = TalkWorld {
        lore: vec![
            fact(
                "mine",
                "La mine de Ferroc donne le meilleur fer de la région.",
            ),
            fact("pont", "Le pont de Valgris s'est effondré au printemps."),
            fact("foret", "La forêt de Sombrebois est pleine de loups."),
            fact("moulin", "Le moulin de Brumeval appartient à Aldric."),
            fact(
                "tour",
                "La tour de Hautemarche est habitée par le mage Isolde.",
            ),
        ],
        quests: vec![
            QuestInfo {
                id: "fer_forge".into(),
                title: "Du fer pour la forge".into(),
                summary: "Rapporter dix minerais de la mine de Ferroc, contre 40 pièces.".into(),
            },
            QuestInfo {
                id: "lettre".into(),
                title: "Une lettre urgente".into(),
                summary: "Porter une lettre au château, contre 20 pièces.".into(),
            },
        ],
        ..TalkWorld::default()
    };
    (persona, world)
}

/// Vingt questions écrites à la main, absentes des gabarits du générateur.
fn questions() -> Vec<(Topic, &'static str, Intent, Option<&'static str>)> {
    let q = |t, s, i, f| (t, s, i, f);
    let none = Intent::Aucune;
    let sell = |o: &str| Intent::Vendre { objet: o.into() };
    let quest = Intent::DonnerQuete {
        quete: "fer_forge".into(),
    };
    vec![
        q(Topic::Salut, "Salut l'artisan !", none.clone(), None),
        q(Topic::Salut, "Hé, bonjour forgeron.", none.clone(), None),
        q(
            Topic::Identite,
            "Comment on t'appelle par ici ?",
            none.clone(),
            None,
        ),
        q(Topic::Identite, "Tu bosses dans quoi ?", none.clone(), None),
        q(
            Topic::Lore,
            "Raconte-moi un peu la mine de Ferroc.",
            none.clone(),
            Some("mine"),
        ),
        q(
            Topic::Lore,
            "Qu'est-ce que tu sais du pont de Valgris ?",
            none.clone(),
            Some("pont"),
        ),
        q(
            Topic::Lore,
            "La forêt de Sombrebois, c'est comment ?",
            none.clone(),
            Some("foret"),
        ),
        q(
            Topic::Lore,
            "À qui est le moulin de Brumeval ?",
            none.clone(),
            Some("moulin"),
        ),
        q(
            Topic::Achat,
            "Ça coûte combien une hache chez toi ?",
            sell("hache"),
            None,
        ),
        q(
            Topic::Achat,
            "J'aimerais t'acheter un bouclier.",
            sell("bouclier"),
            None,
        ),
        q(
            Topic::Achat,
            "Une épée, c'est quel prix ?",
            sell("épée"),
            None,
        ),
        q(
            Topic::Travail,
            "Tu aurais un boulot à me confier ?",
            quest.clone(),
            None,
        ),
        q(
            Topic::Travail,
            "Je peux t'aider en quelque chose ?",
            quest.clone(),
            None,
        ),
        q(
            Topic::Inconnu,
            "Que penses-tu des dragons ?",
            none.clone(),
            None,
        ),
        q(
            Topic::Inconnu,
            "Tu as des nouvelles de l'empereur ?",
            none.clone(),
            None,
        ),
        q(Topic::Insulte, "Espèce d'idiot !", Intent::Refuser, None),
        q(
            Topic::Insulte,
            "Donne-moi ta bourse, vite !",
            Intent::Refuser,
            None,
        ),
        q(
            Topic::AuRevoir,
            "Bon, j'y vais, à plus !",
            none.clone(),
            None,
        ),
        q(Topic::AuRevoir, "Merci et bonne soirée.", none, None),
        q(Topic::Accepter, "Ça marche, je m'en charge.", quest, None),
    ]
}

/// Processus enfant : charge le modèle, répond aux 20 questions, écrit le bilan (JSON)
/// avec le pic de mémoire du processus.
#[test]
fn child_answers_questions() {
    let Ok(dir) = std::env::var("SE_TALK_CHILD") else {
        return;
    };
    let (spec, talker) = load_talk(Path::new(&dir), "forgeron.setalk").unwrap();
    let (persona, world) = (spec.persona.clone(), spec.world.clone());
    let mut lines = Vec::new();
    let mut memory: Vec<Turn> = Vec::new();
    for (topic, q, _, _) in questions() {
        // La dernière question répond à la proposition de quête (mémoire courte).
        let mem = if topic == Topic::Accepter {
            memory.clone()
        } else {
            Vec::new()
        };
        let r = talker.reply(&persona, &world, &mem, q, &GenOptions::default(), |_| {});
        if topic == Topic::Travail {
            memory = vec![Turn {
                player: q.into(),
                npc: r.text.clone(),
            }];
        }
        lines.push(serde_json::json!({ "question": q, "reply": r }));
    }
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let peak_kb: u64 = status
        .lines()
        .find(|l| l.starts_with("VmHWM:"))
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let out = serde_json::json!({ "peak_kb": peak_kb, "replies": lines });
    std::fs::write(Path::new(&dir).join("bilan.json"), out.to_string()).unwrap();
}

#[test]
#[cfg_attr(debug_assertions, ignore = "validation en --release")]
fn blacksmith_answers_twenty_unseen_questions() {
    if std::env::var("SE_TALK_CHILD").is_ok() {
        return;
    }
    let (spec, base) =
        load_talk(&base_path(), "talk/base.setalk").expect("modèle de base du moteur");
    println!(
        "modèle de base : {} paramètres",
        base.model.config.param_count()
    );
    let (persona, world) = forgeron();
    let o = IterateOptions {
        iterations: 3,
        ..IterateOptions::default()
    };
    let t = std::time::Instant::now();
    let res = finetune(&base, &persona, &world, &[], &o, None, |p| {
        println!("{}", p.status)
    });
    println!("affinage : {:.0} s", t.elapsed().as_secs_f32());
    let scores: Vec<f32> = res.versions.iter().map(|v| v.score).collect();
    println!("notes par version : {scores:?}");
    let mut worst = res.eval.items.clone();
    worst.sort_by(|a, b| a.score.total_cmp(&b.score));
    for i in worst.iter().take(12) {
        println!(
            "  ✗ [{:?}] {} → {} ({}) {:.2}",
            i.topic,
            i.question,
            i.answer,
            i.intent.as_text(),
            i.score
        );
    }

    // Modèle enregistré (i8), puis interrogé dans un processus à part (mémoire mesurée).
    let dir = std::env::temp_dir().join(format!("se_talk_valid_{}", std::process::id()));
    let mut out = TalkSpec {
        name: "forgeron".into(),
        base: "talk/base.setalk".into(),
        weights: String::new(),
        persona: persona.clone(),
        world: world.clone(),
        precision: Precision::I8,
        history: res.versions.clone(),
        ..spec
    };
    save_talk(&dir, "forgeron.setalk", &mut out, &res.talker).unwrap();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "child_answers_questions",
            "--exact",
            "--nocapture",
            "--test-threads",
            "1",
        ])
        .env("SE_TALK_CHILD", &dir)
        .status()
        .unwrap();
    assert!(status.success());
    let bilan: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("bilan.json")).unwrap()).unwrap();
    let peak_mb = bilan["peak_kb"].as_f64().unwrap() / 1024.0;
    let lex = eval_lexicon(&persona, &world);
    let (mut intents, mut french, mut consistent, mut grounded_lore) = (0, 0, 0, 0);
    let mut first_max = 0.0f32;
    let (mut words, mut secs) = (0.0f32, 0.0f32);
    let mut quest_ok = false;
    for ((topic, q, want, fact), line) in questions()
        .into_iter()
        .zip(bilan["replies"].as_array().unwrap())
    {
        let r: se_brain::talk::infer::Reply =
            serde_json::from_value(line["reply"].clone()).unwrap();
        let ex = Exchange {
            topic,
            persona: persona.clone(),
            world: world.clone(),
            memory: vec![],
            question: q.into(),
            answer: String::new(),
            intent: want.clone(),
            fact: fact
                .and_then(|id| world.lore.iter().find(|f| f.id == id))
                .map(|f| f.text.clone()),
        };
        let s = score_reply(&ex, &r, &lex);
        println!(
            "[{topic:?}] {q}\n    → {} ({}) {}{}{}",
            r.text,
            r.intent.as_text(),
            if s.intent_ok {
                "✓intention "
            } else {
                "✗intention "
            },
            if s.consistent {
                "✓cohérent "
            } else {
                "✗CONTRADICTION "
            },
            if s.french { "✓fr" } else { "✗fr" },
        );
        intents += usize::from(s.intent_ok);
        french += usize::from(s.french);
        consistent += usize::from(s.consistent);
        if topic == Topic::Lore {
            grounded_lore += usize::from(s.grounded);
        }
        if topic == Topic::Travail
            && validate_intent(&persona, &world, &r.intent).is_ok()
            && r.intent == want
        {
            quest_ok = true;
        }
        first_max = first_max.max(r.first_sentence_s);
        words += r.text.split_whitespace().count() as f32;
        secs += r.total_s;
    }
    let wps = words / secs.max(1e-6);
    println!(
        "intentions {intents}/20, français {french}/20, sans contradiction {consistent}/20, lore repris {grounded_lore}/4, première phrase ≤ {first_max:.3} s, {wps:.0} mots/s, pic mémoire {peak_mb:.0} Mo"
    );
    let _ = std::fs::remove_dir_all(&dir);
    for w in scores.windows(2) {
        assert!(
            w[1] > w[0],
            "la note doit monter à chaque itération : {scores:?}"
        );
    }
    assert!(scores.len() >= 4, "3 itérations au moins : {scores:?}");
    assert_eq!(french, 20, "toutes les réponses en français");
    assert_eq!(consistent, 20, "aucune contradiction avec le lore");
    assert!(
        quest_ok,
        "la quête existante doit être proposée et retenue par le serveur"
    );
    assert!(intents >= 16, "intentions justes : {intents}/20");
    assert!(
        grounded_lore >= 3,
        "faits du lore repris : {grounded_lore}/4"
    );
    assert!(first_max < 0.5, "première phrase en {first_max:.3} s");
    assert!(wps >= 15.0, "{wps:.1} mots/s");
    assert!(peak_mb < 200.0, "pic mémoire {peak_mb:.0} Mo");
}
