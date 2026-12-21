//! Validation de la phase 67 (distillation) : un planificateur GOAP écrit à la main est
//! copié dans un petit réseau, qui décide ≥ 10× plus vite avec ≥ 95 % de décisions
//! identiques sur des situations jamais vues.

#![allow(clippy::unwrap_used)]

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, HashMap};
use std::time::Instant;

use se_brain::math::BrainRng;
use se_brain::{
    Action, ActionTarget, Activation, BrainSpec, NetKind, Network, Precision, Scratch, Sense,
    agreement, distill,
};

const ACTIONS: [&str; 9] = [
    "chercher_eau",
    "boire",
    "acheter_repas",
    "manger",
    "travailler",
    "rentrer",
    "dormir",
    "sortir",
    "flaner",
];

/// Action GOAP classique (faits nommés, comme dans la plupart des moteurs) :
/// préconditions, effets, coût.
struct GoapAction {
    name: &'static str,
    pre: Vec<(&'static str, bool)>,
    post: Vec<(&'static str, bool)>,
    cost: u32,
}

type Facts = BTreeMap<&'static str, bool>;

fn goap_actions() -> Vec<GoapAction> {
    let a = |name, pre: &[(&'static str, bool)], post: &[(&'static str, bool)], cost| GoapAction {
        name,
        pre: pre.to_vec(),
        post: post.to_vec(),
        cost,
    };
    vec![
        a(
            "chercher_eau",
            &[("a_eau", false), ("maison", false), ("seau", true)],
            &[("a_eau", true)],
            2,
        ),
        a(
            "boire",
            &[("a_eau", true)],
            &[("desaltere", true), ("a_eau", false)],
            1,
        ),
        a(
            "acheter_repas",
            &[("argent", true), ("a_repas", false), ("maison", false)],
            &[("a_repas", true), ("argent", false)],
            2,
        ),
        a(
            "manger",
            &[("a_repas", true)],
            &[("rassasie", true), ("a_repas", false)],
            1,
        ),
        a(
            "travailler",
            &[
                ("nuit", false),
                ("maison", false),
                ("argent", false),
                ("outil", true),
            ],
            &[("argent", true)],
            3,
        ),
        a("rentrer", &[("maison", false)], &[("maison", true)], 1),
        a("dormir", &[("maison", true)], &[("repose", true)], 1),
        a("sortir", &[("maison", true)], &[("maison", false)], 1),
        a("flaner", &[], &[], 50),
        // Actions annexes du village : le planificateur les explore aussi.
        a(
            "prendre_seau",
            &[("maison", true), ("seau", false)],
            &[("seau", true)],
            1,
        ),
        a(
            "prendre_outil",
            &[("maison", true), ("outil", false)],
            &[("outil", true)],
            1,
        ),
        a(
            "cueillir",
            &[("maison", false), ("nuit", false), ("a_repas", false)],
            &[("a_repas", true)],
            4,
        ),
        a(
            "puiser_riviere",
            &[("maison", false), ("a_eau", false)],
            &[("a_eau", true)],
            5,
        ),
        a(
            "mendier",
            &[("maison", false), ("argent", false)],
            &[("argent", true)],
            6,
        ),
        a("discuter", &[("maison", false)], &[("social", true)], 2),
        a("ranger", &[("maison", true)], &[("range", true)], 2),
    ]
}

/// Planificateur GOAP (A* sans heuristique sur les faits) : première action du plan le
/// moins cher pour atteindre `goal`.
fn plan(start: &Facts, goal: &[(&'static str, bool)], actions: &[GoapAction]) -> Option<usize> {
    let satisfied = |f: &Facts, conds: &[(&'static str, bool)]| {
        conds
            .iter()
            .all(|(k, v)| f.get(k).copied().unwrap_or(false) == *v)
    };
    let mut open = BinaryHeap::new();
    let mut seen: HashMap<Facts, u32> = HashMap::new();
    let mut tie = 0u32;
    open.push(Reverse((0u32, tie, start.clone(), usize::MAX)));
    while let Some(Reverse((cost, _, facts, first))) = open.pop() {
        if satisfied(&facts, goal) {
            return (first != usize::MAX).then_some(first);
        }
        if seen.get(&facts).is_some_and(|&c| c <= cost) {
            continue;
        }
        seen.insert(facts.clone(), cost);
        for (i, a) in actions.iter().enumerate() {
            if !satisfied(&facts, &a.pre) || a.post.is_empty() {
                continue;
            }
            let mut next = facts.clone();
            for (k, v) in &a.post {
                next.insert(k, *v);
            }
            if next == facts {
                continue;
            }
            tie += 1;
            let f = if first == usize::MAX { i } else { first };
            open.push(Reverse((cost + a.cost, tie, next, f)));
        }
    }
    None
}

/// Le professeur : choisit un but selon les besoins, puis planifie.
/// Entrées : soif, faim, fatigue, argent, a_eau, a_repas, maison, nuit, biais.
fn goap_teacher(i: &[f32], actions: &[GoapAction]) -> usize {
    let (thirst, hunger, fatigue, money) = (i[0], i[1], i[2], i[3]);
    let night = i[7] > 0.5;
    let mut facts: Facts = BTreeMap::new();
    facts.insert("a_eau", i[4] > 0.5);
    facts.insert("a_repas", i[5] > 0.5);
    facts.insert("maison", i[6] > 0.5);
    facts.insert("nuit", night);
    facts.insert("argent", money > 0.3);
    facts.insert("seau", true);
    facts.insert("outil", true);
    let goal: &[(&'static str, bool)] = if fatigue > 0.75 || (night && fatigue > 0.4) {
        &[("repose", true)]
    } else if thirst.max(hunger) > 0.5 {
        if thirst >= hunger {
            &[("desaltere", true)]
        } else {
            &[("rassasie", true)]
        }
    } else if money <= 0.3 && !night {
        &[("argent", true)]
    } else {
        return 8;
    };
    plan(&facts, goal, actions).filter(|&a| a < 8).unwrap_or(8)
}

fn spec() -> BrainSpec {
    let var = |n: &str| Sense::Var {
        name: n.into(),
        scale: 1.0,
    };
    BrainSpec {
        version: 1,
        name: "villageois_distille".into(),
        kind: NetKind::Mlp,
        hidden: vec![32, 32],
        activation: Activation::Tanh,
        precision: Precision::F32,
        rate_hz: 2.0,
        lod: None,
        weights: String::new(),
        weights_sha256: String::new(),
        training: None,
        senses: vec![
            var("soif"),
            var("faim"),
            var("fatigue"),
            var("argent"),
            var("a_eau"),
            var("a_repas"),
            var("maison"),
            var("nuit"),
            Sense::Bias,
        ],
        actions: vec![Action::Choice {
            name: "action".into(),
            options: ACTIONS.iter().map(|s| (*s).to_owned()).collect(),
        }],
    }
}

fn situations(n: usize, seed: u64) -> Vec<Vec<f32>> {
    let mut rng = BrainRng::new(seed);
    let mut u = move || rng.signed() * 0.5 + 0.5;
    (0..n)
        .map(|_| {
            let mut v: Vec<f32> = (0..4).map(|_| u()).collect();
            v.extend((0..4).map(|_| if u() > 0.5 { 1.0 } else { 0.0 }));
            v.push(1.0);
            v
        })
        .collect()
}

fn run(train_n: usize, epochs: u32) -> (f32, f64) {
    let spec = spec();
    let actions = goap_actions();
    for (k, name) in ACTIONS.iter().enumerate() {
        assert_eq!(actions[k].name, *name, "options du cerveau = actions GOAP");
    }
    let teacher = |i: &[f32]| vec![ActionTarget::Index(goap_teacher(i, &actions))];
    let mut net = Network::random(&spec, 3);
    let train = situations(train_n, 1);
    let unseen = situations(5000, 99);
    let fit = distill(&mut net, &spec, &train, teacher, epochs, 0.003, 5).unwrap();
    let agree = agreement(&net, &spec, &unseen, teacher);

    // Vitesse : professeur contre réseau, mêmes situations.
    let start = Instant::now();
    let mut sink = 0usize;
    for i in &unseen {
        sink = sink.wrapping_add(goap_teacher(i, &actions));
    }
    let teacher_ns = start.elapsed().as_nanos() as f64 / unseen.len() as f64;
    let (mut mem, mut scratch, mut out) = (Vec::new(), Scratch::default(), Vec::new());
    let start = Instant::now();
    for i in &unseen {
        net.forward(i, &mut mem, &mut scratch, &mut out);
        sink = sink.wrapping_add(out.len());
    }
    let net_ns = start.elapsed().as_nanos() as f64 / unseen.len() as f64;
    let speedup = teacher_ns / net_ns.max(1e-9);
    eprintln!(
        "GOAP {teacher_ns:.0} ns, réseau {net_ns:.0} ns (×{speedup:.1}) ; accord {:.1} % (apprentissage {:.1} %, perte {:.3}) [{sink}]",
        agree * 100.0,
        fit.accuracy * 100.0,
        fit.loss
    );
    (agree, speedup)
}

/// Version rapide (debug) : la copie suit déjà le professeur dans la plupart des cas.
#[test]
fn distilled_goap_follows_teacher() {
    let (agree, _) = run(3000, 15);
    assert!(agree >= 0.8, "accord {agree}");
}

/// Critère de la phase 67 : ≥ 10× plus rapide, ≥ 95 % de décisions identiques.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "release uniquement : cargo test --release -p se_brain --test distill"
)]
fn distilled_goap_ten_times_faster() {
    let (agree, speedup) = run(40_000, 60);
    assert!(agree >= 0.95, "accord {agree}");
    assert!(speedup >= 10.0, "×{speedup}");
}
