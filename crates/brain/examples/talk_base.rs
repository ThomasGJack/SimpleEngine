//! Pré-entraîne le modèle de dialogue de base sur des mondes inventés et l'évalue.
//! `cargo run --release -p se_brain --example talk_base`
//! Reprendre un modèle : `FROM=base STEPS=1000 cargo run --release …`.
//! Variables : DIM, LAYERS, STEPS, BATCH, VOCAB, N (exemples).

use se_brain::talk::data::{Split, corpus, generic_dataset};
use se_brain::talk::eval::{evaluate, lexicon, sequences};
use se_brain::talk::file::{TalkSpec, TalkVersion, load_talk, save_talk};
use se_brain::talk::infer::Talker;
use se_brain::talk::model::{TalkConfig, TalkModel};
use se_brain::talk::tokenizer::Tokenizer;
use se_brain::talk::train::{AdamState, TalkTrainOptions, train_model};
use se_brain::talk::world::{Persona, TalkWorld};

fn env(name: &str, default: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

/// `FROM=base` : reprend un modèle existant (tokeniseur compris) au lieu de repartir de zéro.
fn resume(name: &str) -> Result<(), String> {
    let root = std::path::PathBuf::from("assets");
    let rel = format!("talk/{name}.setalk");
    let (mut spec, mut talker) = load_talk(&root, &rel).map_err(|e| e.to_string())?;
    let n = env("N", 40_000);
    let train = generic_dataset(n, 163, Split::Train);
    let lex = lexicon(
        corpus(&train, &TalkWorld::default())
            .iter()
            .map(String::as_str),
    );
    let evals = generic_dataset(200, 99, Split::Eval);
    let before = evaluate(&talker, &evals, &lex);
    println!("avant : {:.3} {:?}", before.score, before.by_topic);
    let seqs = sequences(&talker.tokenizer, &train, talker.model.config.context);
    let o = TalkTrainOptions {
        steps: env("STEPS", 1000),
        batch: env("BATCH", 16),
        learning_rate: env("LR_E6", 700) as f32 * 1e-6,
        warmup: 50,
        ..TalkTrainOptions::default()
    };
    let t = std::time::Instant::now();
    let _ = train_model(
        &mut talker.model,
        &mut AdamState::default(),
        &seqs,
        &o,
        None,
        |s, l| {
            if s % 50 == 0 {
                println!("pas {s} perte {l:.3} ({:.0} s)", t.elapsed().as_secs_f32());
            }
        },
    );
    let after = evaluate(&talker, &evals, &lex);
    println!("après : {:.3} {:?}", after.score, after.by_topic);
    for i in after.items.iter().filter(|i| !i.grounded).take(12) {
        println!("[{:?}] {} → {}", i.topic, i.question, i.answer);
    }
    if after.score <= before.score {
        return Err("pas meilleur : rien n'est enregistré".into());
    }
    spec.history.push(TalkVersion {
        version: spec.history.last().map_or(0, |v| v.version) + 1,
        score: after.score,
        examples: n,
        steps: o.steps,
        focus: vec!["souvenirs".into()],
        attempts: 1,
        improved: true,
    });
    let out = std::env::var("OUT_ROOT").unwrap_or_else(|_| "assets".into());
    save_talk(std::path::Path::new(&out), &rel, &mut spec, &talker).map_err(|e| e.to_string())?;
    println!("enregistré : {out}/{rel}");
    Ok(())
}

fn main() -> Result<(), String> {
    if let Ok(name) = std::env::var("FROM") {
        return resume(&name);
    }
    let n = env("N", 20_000);
    let train = generic_dataset(n, 1, Split::Train);
    let texts = corpus(&train, &TalkWorld::default());
    let mut all: Vec<String> = texts.clone();
    for e in &train {
        all.extend(e.world.lore.iter().map(|f| f.text.clone()));
        all.extend(
            e.world
                .quests
                .iter()
                .map(|q| format!("{} : {}", q.title, q.summary)),
        );
    }
    let t = std::time::Instant::now();
    let tok = Tokenizer::train(
        all.iter().take(40_000).map(String::as_str),
        env("VOCAB", 2048),
    );
    println!(
        "tokeniseur : {} jetons en {:.1} s",
        tok.vocab_size(),
        t.elapsed().as_secs_f32()
    );
    let cfg = TalkConfig {
        vocab: tok.vocab_size(),
        dim: env("DIM", 128),
        layers: env("LAYERS", 4),
        heads: 4,
        hidden: env("DIM", 128) * 3,
        context: 256,
    };
    let seqs = sequences(&tok, &train, cfg.context);
    let avg = seqs.iter().map(|s| s.tokens.len()).sum::<usize>() / seqs.len().max(1);
    println!(
        "{} séquences, {avg} jetons en moyenne, {} paramètres",
        seqs.len(),
        cfg.param_count()
    );
    let mut model = TalkModel::new(cfg, 1)?;
    let o = TalkTrainOptions {
        steps: env("STEPS", 1500),
        batch: env("BATCH", 16),
        learning_rate: 2e-3,
        warmup: 50,
        ..TalkTrainOptions::default()
    };
    let t = std::time::Instant::now();
    let _ = train_model(
        &mut model,
        &mut AdamState::default(),
        &seqs,
        &o,
        None,
        |s, l| {
            if s % 100 == 0 {
                println!("pas {s} perte {l:.3} ({:.0} s)", t.elapsed().as_secs_f32());
            }
        },
    );
    let talker = Talker {
        tokenizer: tok,
        model,
    };
    let lex = lexicon(texts.iter().map(String::as_str));
    let eval_set = generic_dataset(200, 99, Split::Eval);
    let ev = evaluate(&talker, &eval_set, &lex);
    println!(
        "score {:.3} intentions {:.2} ancrage {:.2} cohérence {:.2}",
        ev.score, ev.intents, ev.grounded, ev.consistent
    );
    println!("{:?}", ev.by_topic);
    for i in ev.items.iter().take(14) {
        println!(
            "[{:?}] {} → {} ({:?}) {:.2}",
            i.topic, i.question, i.answer, i.intent, i.score
        );
    }
    // Enregistre le modèle de base du moteur.
    let root = std::env::var("OUT_ROOT").unwrap_or_else(|_| "assets".into());
    // NAME=micro : modèle « micro » des machines faibles (phase 69).
    let name = std::env::var("NAME").unwrap_or_else(|_| "base".into());
    let mut spec = TalkSpec {
        version: 1,
        name: name.clone(),
        base: String::new(),
        precision: se_brain::Precision::I8,
        weights: String::new(),
        weights_sha256: String::new(),
        config: talker.model.config,
        persona: Persona::default(),
        world: TalkWorld::default(),
        history: vec![TalkVersion {
            version: 1,
            score: ev.score,
            examples: n,
            steps: o.steps,
            focus: vec!["générique".into()],
            attempts: 1,
            improved: true,
        }],
    };
    save_talk(
        std::path::Path::new(&root),
        &format!("talk/{name}.setalk"),
        &mut spec,
        &talker,
    )
    .map_err(|e| e.to_string())?;
    println!("enregistré : {root}/talk/{name}.setalk");
    Ok(())
}
