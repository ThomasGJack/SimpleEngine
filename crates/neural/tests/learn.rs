//! Un réseau apprend une surface connue, se range dans un fichier et refuse l'inconnu.

#![allow(clippy::unwrap_used)]

use se_neural::math::BrainRng;
use se_neural::{Basis, Card, Domain, Examples, Learned, Mlp, Recipe, Scaling, Work, fit, rms};

/// Formes de 60 nombres commandées par 3 réglages.
fn shape(a: &[f32]) -> Vec<f32> {
    (0..60)
        .map(|i| {
            let t = i as f32 / 60.0;
            a[0] * (6.0 * t).sin() + a[1] * a[2] * t + 0.3 * (a[0] * 2.0).sin() * (1.0 - t)
        })
        .collect()
}

fn learn(threads: usize) -> (Learned, Examples) {
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .unwrap();
    pool.install(|| {
        let mut rng = BrainRng::new(3);
        let mut draw = |count: usize| {
            let mut all = Examples::new(3, 60);
            for _ in 0..count {
                let x = [rng.signed() * 5.0, rng.signed(), rng.signed() * 0.1 + 2.0];
                assert!(all.push(&x, &shape(&[x[0] / 5.0, x[1], x[2]])));
            }
            all
        };
        let (known, unseen) = (draw(3000), draw(300));
        let basis = Basis::of(&known.y, 60, 4, 1);
        let scaling = Scaling::of(&known);
        let reduce = |of: &Examples| {
            let mut out = Examples::new(3, basis.len());
            let mut x = Vec::new();
            for i in 0..of.len() {
                scaling.apply(of.seen(i), &mut x);
                out.push(&x, &basis.reduce(of.wanted(i)));
            }
            out
        };
        let small = reduce(&known);
        let mut net = Mlp::random(&[3, 24, basis.len()], 5);
        let recipe = Recipe {
            epochs: 300,
            batch: 128,
            rate: 1e-2,
            ..Recipe::default()
        };
        fit(&mut net, &small, &recipe, |_, _| true).unwrap();
        assert!(
            rms(&net, &reduce(&unseen)) < 0.03,
            "{}",
            rms(&net, &reduce(&unseen))
        );
        let learned = Learned {
            card: Card {
                name: "essai".into(),
                ..Card::default()
            },
            domain: Domain::of(&small, 0.999, 4.0),
            guard: Domain::of(&small, 0.999, 4.0),
            scaling,
            net,
            basis,
        };
        (learned, unseen)
    })
}

#[test]
fn learns_a_shape_and_refuses_what_it_never_saw() {
    let (learned, unseen) = learn(4);
    let mut work = Work::default();
    let mut known = 0;
    for i in 0..unseen.len() {
        let Some(c) = learned.answer(unseen.seen(i), &mut work) else {
            continue;
        };
        known += 1;
        let mut out = vec![0.0; 60];
        learned.basis.expand(c, &mut out);
        let worst = out.iter().zip(unseen.wanted(i)).map(|(a, b)| (a - b).abs());
        assert!(worst.fold(0.0, f32::max) < 0.1);
    }
    assert!(known >= unseen.len() * 98 / 100, "{known}");
    for strange in [[25.0, 0.0, 2.0], [0.0, 0.0, 4.0], [f32::NAN, 0.0, 2.0]] {
        assert!(learned.answer(&strange, &mut work).is_none(), "{strange:?}");
    }
}

#[test]
fn same_seed_gives_the_same_file_on_any_number_of_cores() {
    let (one, _) = learn(1);
    let (four, _) = learn(4);
    let (card, numbers) = one.to_files().unwrap();
    assert_eq!(
        (&card, &numbers),
        (&four.to_files().unwrap().0, &four.to_files().unwrap().1)
    );
    let back = Learned::from_files("essai", &card, &numbers).unwrap();
    assert_eq!(back.net, one.net);
    let mut hurt = numbers.clone();
    hurt[100] ^= 1;
    assert!(
        Learned::from_files("essai", &card, &hurt)
            .unwrap_err()
            .to_string()
            .contains("empreinte")
    );
    let huge = card.replace("shape = 60", "shape = 99999999999");
    assert!(Learned::from_files("essai", &huge, &numbers).is_err());
}
