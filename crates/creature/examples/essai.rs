//! Essai rapide : corps écrits à la main, apprentissage, course de 20 m.
use se_brain::{TrainProgress, train_custom};
use se_creature::train::{Fallen, Ground, Trial, Yard, rise_time, tumble};
use se_creature::{Brains, CreaturePlan, brain_spec, newborn};
use std::sync::{Arc, Mutex, atomic::AtomicBool};

fn body(kind: &str) -> CreaturePlan {
    let t = match kind {
        "2" => "une autruche",
        "4" => "un chien",
        "6" => "une araignée à six pattes, lourde devant",
        "8" => "une araignée",
        "a" => "un chien à trois pattes",
        t => t,
    };
    se_creature::describe(t).unwrap().plan
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let get = |k: &str, d: f32| {
        std::env::var(k)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(d)
    };
    let plan = Arc::new(body(&a[1]));
    plan.validate().unwrap();
    let leg = plan.leg_length();
    let mut spec = brain_spec("essai");
    {
        let t = spec.training.as_mut().unwrap();
        t.generations = get("GEN", 60.0) as u32;
        t.population = get("POP", 48.0) as u32;
        t.episodes = get("EP", 2.0) as u32;
        t.maps = 12;
        t.sigma = get("SIGMA", 0.05);
        t.learning_rate = get("LR", 0.03);
        t.max_minutes = get("MIN", 10.0);
    }
    let course = |net: &Brains| {
        let (mut ok, mut us, mut dist) = (0, 0.0, 0.0);
        for m in 0..10u64 {
            let mut y = Yard::new(plan.clone(), Ground::bumpy(1000 + m, leg), 60.0).unwrap();
            let o = y.run(
                net,
                &Trial {
                    seconds: 60.0,
                    pace: 1.0,
                    turn: 0.0,
                    shove: 0.0,
                    shove_at: 0.0,
                    shove_from: 0.0,
                    distance: 20.0,
                    again: false,
                },
                |_, _| {},
            );
            ok += u32::from(!o.fell && o.distance >= 20.0);
            us += o.brain_us / 10.0;
            dist += o.distance / 10.0;
            if std::env::var("V").is_ok() {
                println!("{o:?}");
            }
        }
        println!(
            "20 m : {ok}/10, distance moyenne {dist:.1}, cerveau {us:.1} µs/tick, allure {:.2} m/s",
            plan.cruise_speed()
        );
    };
    println!(
        "{} pattes, L {leg:.2} m, {:.0} kg",
        plan.legs.len(),
        plan.mass
    );
    let mut net = newborn(&spec, 1);
    {
        let mut y = Yard::new(plan.clone(), Ground::bumpy(1000, leg), 60.0).unwrap();
        let o = y.run(
            &Brains {
                walk: Arc::new(net.clone()),
                rise: None,
            },
            &Trial {
                seconds: 10.0,
                pace: 0.0,
                turn: 0.0,
                shove: 0.0,
                shove_at: 0.0,
                shove_from: 0.0,
                distance: 0.0,
                again: false,
            },
            |_, _| {},
        );
        println!("immobile {:.1}s note {:.2}", o.seconds, o.score);
    }
    if let Ok(f) = std::env::var("LOAD") {
        net.set_params(&serde_json::from_slice::<Vec<f32>>(&std::fs::read(f).unwrap()).unwrap());
    }
    let t0 = std::time::Instant::now();
    course(&Brains {
        walk: Arc::new(net.clone()),
        rise: None,
    });
    println!("{:.2}s", t0.elapsed().as_secs_f32());
    if get("GEN", 1.0) > 0.0 {
        let make = |map: u64| {
            let mut g = Ground::bumpy(map + 1, leg);
            g.bumps *= (map % 4) as f32 / 3.0;
            Yard::new(plan.clone(), g, 40.0)
        };
        let p = Mutex::new(TrainProgress::default());
        net = train_custom(&spec, &net, &make, &p, &AtomicBool::new(false)).unwrap();
        let p = p.lock().unwrap();
        for c in &p.curve {
            println!(
                "{:4} mean {:.3} eval {:.3} ok {:.2} {:.0}s",
                c.generation, c.mean_reward, c.eval_reward, c.success_rate, c.elapsed_s
            );
        }
        println!("x{:.0}", p.speedup);
        if let Ok(f) = std::env::var("SAVE") {
            std::fs::write(f, serde_json::to_vec(&net.params()).unwrap()).unwrap();
        }
        course(&Brains {
            walk: Arc::new(net.clone()),
            rise: None,
        });
    }
    let walk = Arc::new(net.clone());
    // Bousculades de côté.
    for shove in [0.3f32, 0.5, 0.7] {
        let mut held = 0;
        for m in 0..10u64 {
            let mut y = Yard::new(plan.clone(), Ground::bumpy(2000 + m, leg), 40.0).unwrap();
            let o = y.run(
                &Brains {
                    walk: walk.clone(),
                    rise: None,
                },
                &Trial {
                    seconds: 6.0,
                    pace: 1.0,
                    turn: 0.0,
                    shove,
                    shove_at: 3.0,
                    shove_from: if m % 2 == 0 {
                        0.0
                    } else {
                        std::f32::consts::PI
                    },
                    distance: 0.0,
                    again: false,
                },
                |_, _| {},
            );
            held += u32::from(!o.fell);
        }
        println!(
            "choc de côté {:.2} m/s : {held}/10 debout",
            shove * (leg * 9.81).sqrt()
        );
    }
    let rises = |brains: &Brains| {
        let r: Vec<_> = (0..20u64)
            .map(|m| {
                let mut y = Yard::new(plan.clone(), Ground::bumpy(3000 + m, leg), 20.0).unwrap();
                y.rise(brains, tumble(5000 + m), rise_time(&plan), |_, _| {})
            })
            .collect();
        println!(
            "relevé : {}/20 note {:.2}",
            r.iter().filter(|o| !o.fell).count(),
            r.iter().map(|o| o.score).sum::<f32>() / 20.0
        );
    };
    rises(&Brains {
        walk: walk.clone(),
        rise: Some(Arc::new(newborn(&spec, 2))),
    });
    if get("GEN2", 0.0) == 0.0 {
        return;
    }
    let make = |map: u64| {
        let mut g = Ground::bumpy(map + 1, leg);
        g.bumps *= (map % 4) as f32 / 3.0;
        Ok(Fallen {
            yard: Yard::new(plan.clone(), g, 20.0)?,
            walk: walk.clone(),
        })
    };
    {
        let t = spec.training.as_mut().unwrap();
        t.generations = get("GEN2", 60.0) as u32;
        t.sigma = get("SIGMA2", 0.1);
        t.max_minutes = get("MIN2", 1.0);
        t.learning_rate = get("LR2", 0.05);
    }
    let p = Mutex::new(TrainProgress::default());
    let rise = train_custom(
        &spec,
        &newborn(&spec, 2),
        &make,
        &p,
        &AtomicBool::new(false),
    )
    .unwrap();
    let p = p.lock().unwrap();
    for c in &p.curve {
        println!(
            "{:4} mean {:.3} eval {:.3} ok {:.2} {:.0}s",
            c.generation, c.mean_reward, c.eval_reward, c.success_rate, c.elapsed_s
        );
    }
    let brains = Brains {
        walk,
        rise: Some(Arc::new(rise)),
    };
    rises(&brains);
}
