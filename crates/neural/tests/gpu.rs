//! La carte graphique apprend comme le processeur, et rend les mêmes réponses que lui.

#![allow(clippy::unwrap_used)]

use se_neural::gpu::{self, Gpu};
use se_neural::math::BrainRng;
use se_neural::{Basis, Card, Domain, Examples, Learned, Mlp, Recipe, Scaling, Work, rms};

/// Six entrées, trois sorties : des tailles qui ne tombent pas juste sur des blocs de quatre.
fn draw(rng: &mut BrainRng, count: usize) -> Examples {
    let mut all = Examples::new(6, 3);
    for _ in 0..count {
        let x: [f32; 6] = std::array::from_fn(|_| rng.signed() * 2.0);
        let y = [
            (x[0] * x[1]).sin(),
            0.5 * x[2] - 0.3 * x[3],
            (x[4] - x[5]).tanh(),
        ];
        assert!(all.push(&x, &y));
    }
    all
}

fn learn(gpu: &Gpu) -> Learned {
    let mut known = draw(&mut BrainRng::new(3), 6000);
    let scaling = Scaling::of(&known);
    let mut scaled = Vec::new();
    for row in known.x.as_chunks_mut::<6>().0 {
        scaling.apply(row, &mut scaled);
        row.copy_from_slice(&scaled);
    }
    let mut net = Mlp::random(&[6, 24, 18, 3], 5);
    let before = rms(&net, &known);
    let recipe = Recipe {
        epochs: 120,
        rate: 1e-2,
        ..Recipe::default()
    };
    gpu::fit(gpu, &mut net, &known, &recipe, |_, _| true).unwrap();
    let after = rms(&net, &known);
    assert!(
        after < 0.08 && after < before * 0.2,
        "{before} puis {after}"
    );
    Learned {
        card: Card::default(),
        domain: Domain::of(&known, 0.999, 4.0),
        guard: Domain::default(),
        scaling,
        net,
        basis: Basis::default(),
    }
}

#[test]
fn the_card_learns_answers_like_the_processor_and_replays() {
    let gpu = Gpu::open().unwrap();
    let learned = learn(&gpu);
    assert_eq!(learn(&gpu).net, learned.net, "même graine, mêmes poids");

    let mut asked = draw(&mut BrainRng::new(9), 500);
    // Une situation étrangère sur cinq.
    for row in asked.x.as_chunks_mut::<6>().0.iter_mut().step_by(5) {
        row[2] = 40.0;
    }
    let told = gpu::run(&gpu, &learned, &asked.x).unwrap();
    let mut work = Work::default();
    let mut strange = 0;
    for (i, (known, y)) in told.iter().enumerate() {
        match learned.answer(asked.seen(i), &mut work) {
            Some(wanted) => {
                assert!(known, "{i}");
                for (a, b) in y.iter().zip(wanted) {
                    assert!((a - b).abs() < 2e-3, "{i} : {a} et {b}");
                }
            }
            None => {
                assert!(!known, "{i}");
                strange += 1;
            }
        }
    }
    assert!((100..110).contains(&strange), "{strange}");
}
