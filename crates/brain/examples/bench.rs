//! Banc d'essai : coût d'une décision (réseau seul) et d'un tick complet.
//! `cargo run --release -p se_brain --example bench`
use std::time::Instant;

use se_brain::{Action, BrainSpec, Network, Precision, Scratch, Sense, Target};

fn main() {
    let spec = BrainSpec {
        version: 1,
        name: "bench".into(),
        kind: se_brain::NetKind::Mlp,
        hidden: vec![64, 48],
        activation: if std::env::var("RELU").is_ok() {
            se_brain::Activation::Relu
        } else {
            se_brain::Activation::Tanh
        },
        precision: Precision::I8,
        rate_hz: 20.0,
        lod: None,
        weights: String::new(),
        weights_sha256: String::new(),
        training: None,
        senses: vec![
            Sense::Rays {
                count: 20,
                range: 4.0,
            },
            Sense::Bias,
        ],
        actions: vec![Action::MoveTo {
            targets: vec![Target::Point([0.0; 3]); 7],
        }],
    };
    let f = Network::random(&spec, 1);
    let q = f.quantize();
    for (label, net) in [("f32", &f), ("i8", &q)] {
        let input: Vec<f32> = (0..net.inputs).map(|i| (i as f32 * 0.37).sin()).collect();
        let (mut m, mut o, mut s) = (Vec::new(), Vec::new(), Scratch::default());
        let n: u32 = std::env::var("N")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(100_000);
        let t = Instant::now();
        for _ in 0..n {
            net.forward(&input, &mut m, &mut s, &mut o);
        }
        let per = t.elapsed().as_secs_f64() * 1e6 / f64::from(n);
        println!(
            "{label} : {} paramètres, {per:.2} µs par décision → 1000 PNJ = {:.3} ms",
            net.param_count(),
            per
        );
    }
}
