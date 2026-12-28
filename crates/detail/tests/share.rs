//! Le partage tient son budget, réagit dans l'image même et ne dépend pas de la machine.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use se_core::Engine;
use se_detail::{
    Detail, DetailRequest, DetailSettings, Law, Limit, Need, Pool, Spec, SystemId, describe,
    install_detail, register_detail_components, settings_command,
};

const DT: f32 = 1.0 / 60.0;

fn joined(detail: &mut Detail, name: &'static str, pool: Pool, zones: usize) -> SystemId {
    let law = Law::new(5, 4.0, 8.0);
    let spec = Spec::new(name, name, pool, law)
        .group("physics")
        .reference(0.001);
    let id = detail.join(spec);
    for i in 0..zones {
        let zones = detail.zones_mut(id);
        let zone = zones.add();
        zones.set(zone, need(i));
    }
    id
}

fn need(i: usize) -> Need {
    Need {
        error: 0.3 + (i * 37 % 101) as f32,
        work: 1.0,
    }
}

fn planned(detail: &Detail) -> f32 {
    detail.report().pools[0].planned_ms
}

fn levels(detail: &Detail, id: SystemId) -> Vec<u8> {
    let zones = detail.zones(id);
    zones.ids().map(|z| zones.level(z)).collect()
}

#[test]
fn with_enough_time_every_error_stays_under_a_pixel() {
    let mut d = Detail::default();
    let id = joined(&mut d, "a", Pool::Gpu, 200);
    d.plan(Pool::Gpu, DT);
    let report = d.report();
    assert_eq!(d.tolerance(Pool::Gpu), 1.0);
    assert!(report.systems[0].worst_error <= 1.0);
    assert!(report.systems[0].eased.is_none());
    // Et pas plus fin que nécessaire : un niveau de moins ne suffirait pas.
    for zone in d.zones(id).ids() {
        let level = d.zones(id).level(zone);
        let error = need(zone.0 as usize).error;
        assert!(level == 0 || error * d.law(id).error(level - 1) > 1.0);
    }
    assert!(report.systems[0].planned_ms < 0.6 * report.systems[0].full_ms);
}

#[test]
fn a_doubled_load_is_absorbed_in_the_same_frame() {
    let mut d = Detail::default();
    let id = joined(&mut d, "a", Pool::Gpu, 1000);
    d.set_settings(DetailSettings {
        frame_ms: Some(16.0),
        ..DetailSettings::default()
    });
    d.plan(Pool::Gpu, DT);
    let free = 16.0 * 0.9;
    assert!(planned(&d) <= free, "{}", planned(&d));
    let before = d.tolerance(Pool::Gpu);
    for i in 0..1000 {
        let zone = d.zones_mut(id).add();
        d.zones_mut(id).set(zone, need(i));
    }
    d.plan(Pool::Gpu, DT);
    assert!(planned(&d) <= free, "{}", planned(&d));
    assert!(d.tolerance(Pool::Gpu) > before);
    assert!(d.report().systems[0].eased.is_some());
}

/// Une machine deux fois plus lente que prévu : le coût appris ramène le temps sous le budget en
/// moins d'un quart de seconde.
#[test]
fn a_slow_machine_comes_back_under_budget_within_a_quarter_second() {
    let mut d = Detail::default();
    let id = joined(&mut d, "a", Pool::Cpu, 1000);
    d.set_target(16.0);
    let real = |d: &Detail| {
        let zones = d.zones(id);
        let work: f32 = zones.ids().map(|z| d.law(id).work(zones.level(z))).sum();
        work * 0.002 + 4.0
    };
    let mut late = 0;
    for image in 0..60 {
        d.plan(Pool::Cpu, DT);
        let ms = real(&d);
        if ms > 16.0 {
            late = image + 1;
        }
        d.spent(id, ms - 4.0);
        d.measured(Pool::Cpu, ms);
    }
    assert!(late < 15, "encore en retard à l'image {late}");
    assert!(real(&d) > 8.0, "le temps libre est perdu : {}", real(&d));
}

#[test]
fn the_error_is_shared_evenly_and_a_limit_only_touches_its_system() {
    let mut d = Detail::default();
    let (a, b) = (
        joined(&mut d, "a", Pool::Game, 300),
        joined(&mut d, "b", Pool::Game, 300),
    );
    d.set_settings(DetailSettings {
        game_ms: Some(8.0),
        ..DetailSettings::default()
    });
    d.plan(Pool::Game, 0.05);
    assert_eq!(levels(&d, a), levels(&d, b));
    assert!(planned(&d) <= 8.0);
    d.set_settings(DetailSettings {
        limits: vec![Limit {
            of: "a".into(),
            ms: 1.0,
        }],
        ..DetailSettings::default()
    });
    for _ in 0..400 {
        d.plan(Pool::Game, 0.05);
    }
    let report = d.report();
    let of = |name: &str| report.systems.iter().find(|s| s.name == name).unwrap();
    assert!(of("a").planned_ms <= 1.0 && of("a").tolerance > 1.0);
    assert_eq!(of("b").tolerance, 1.0);
}

/// Un système qui se donne un plafond le tient même quand l'image a du temps libre.
#[test]
fn a_ceiling_holds_when_the_frame_has_time_left() {
    let mut d = Detail::default();
    let id = joined(&mut d, "a", Pool::Gpu, 300);
    d.set_target(1000.0);
    d.plan(Pool::Gpu, 0.05);
    let free = planned(&d);
    assert!(free > 2.0, "{free}");
    let law = d.law(id).clone();
    d.join(se_detail::Spec::new("a", "a", Pool::Gpu, law).ceiling(free * 0.5 / 0.001));
    d.plan(Pool::Gpu, 0.05);
    assert!(planned(&d) <= free * 0.5, "{}", planned(&d));
}

/// Deux serveurs, dont un dix fois plus lent : mêmes niveaux, tick après tick.
#[test]
fn the_speed_of_a_machine_never_changes_the_game() {
    let play = |slow: f32| {
        let mut d = Detail::default();
        let id = joined(&mut d, "a", Pool::Game, 500);
        d.set_settings(DetailSettings {
            game_ms: Some(5.0),
            ..DetailSettings::default()
        });
        let mut all = Vec::new();
        for tick in 0..50 {
            for i in 0..500 {
                let zone = se_detail::ZoneId(i as u32);
                d.zones_mut(id).set(zone, need(i + tick * 7));
            }
            d.plan(Pool::Game, 0.05);
            d.spent(id, slow);
            d.measured(Pool::Game, slow * 3.0);
            all.extend(levels(&d, id));
        }
        all
    };
    assert_eq!(play(1.0), play(10.0));
}

#[test]
fn a_zone_at_the_threshold_does_not_flicker() {
    let mut d = Detail::default();
    let id = joined(&mut d, "a", Pool::Gpu, 1);
    let zone = d.zones(id).ids().next().unwrap();
    let mut changes = 0;
    let mut last = None;
    for i in 0..600 {
        // Autour de 1 pixel, à 10 % près.
        let error = 1.0 + 0.1 * (i as f32 * 0.7).sin();
        d.zones_mut(id).set(zone, Need { error, work: 1.0 });
        d.plan(Pool::Gpu, DT);
        let level = d.zones(id).level(zone);
        changes += u32::from(last.is_some_and(|l| l != level));
        last = Some(level);
    }
    assert!(changes <= 1, "{changes} changements");
}

#[test]
fn a_level_change_fades_and_neighbours_follow() {
    let mut d = Detail::default();
    let id = joined(&mut d, "a", Pool::Gpu, 4);
    let ids: Vec<_> = d.zones(id).ids().collect();
    let zones = d.zones_mut(id);
    for pair in ids.windows(2) {
        zones.link(pair[0], pair[1]);
    }
    for z in &ids {
        zones.set(
            *z,
            Need {
                error: 0.0,
                work: 1.0,
            },
        );
    }
    d.plan(Pool::Gpu, DT);
    assert_eq!(levels(&d, id), [0, 0, 0, 0]);
    d.zones_mut(id).raise(ids[0], 1e4);
    d.plan(Pool::Gpu, DT);
    assert_eq!(levels(&d, id), [4, 3, 2, 1]);
    assert_eq!(d.zones(id).fade(ids[0]), (0, 0.0));
    for _ in 0..20 {
        d.plan(Pool::Gpu, DT);
    }
    assert_eq!(d.zones(id).fade(ids[0]).1, 1.0);
}

#[test]
fn everything_computes_the_reference() {
    let mut d = Detail::default();
    let id = joined(&mut d, "a", Pool::Game, 20);
    d.set_settings(DetailSettings {
        everything: true,
        game_ms: Some(0.01),
        ..DetailSettings::default()
    });
    d.plan(Pool::Game, 0.05);
    assert!(levels(&d, id).iter().all(|l| *l == 4));
    assert_eq!(d.report().systems[0].worst_error, 0.0);
}

#[test]
fn settings_live_in_the_scene_and_say_what_they_cost() {
    let mut e = Engine::new(20.0).unwrap();
    register_detail_components(&mut e.registry).unwrap();
    install_detail(&mut e);
    joined(&mut e.world.resource_mut::<Detail>(), "a", Pool::Game, 300);
    let ask = |system: &str| DetailRequest {
        system: Some(system.into()),
        ms: Some(1.0),
        ..DetailRequest::default()
    };
    let error = settings_command(&mut e.world, ask("physique")).unwrap_err();
    assert!(error.contains("physics") && error.contains('a'), "{error}");
    let plan = settings_command(&mut e.world, ask("physics")).unwrap();
    assert!(
        plan.summary.contains("physics sous 1 ms"),
        "{}",
        plan.summary
    );
    let settings = DetailSettings {
        limits: vec![Limit {
            of: "physics".into(),
            ms: 1.0,
        }],
        ..DetailSettings::default()
    };
    e.world.spawn(settings.clone());
    e.run_ticks(1);
    e.world.resource_mut::<Detail>().plan(Pool::Game, 0.05);
    assert_eq!(*e.world.resource::<Detail>().settings(), settings);
    let text = describe(&e.world).to_string();
    assert!(text.contains("fois le seuil physique"), "{text}");
}

/// Deux systèmes d'une même part, partagés chacun à leur tour, arrivent à la même tolérance que
/// partagés ensemble.
#[test]
fn one_system_at_a_time_shares_like_all_at_once() {
    let build = || {
        let mut detail = Detail::default();
        detail.set_settings(DetailSettings {
            game_ms: Some(2.0),
            ..DetailSettings::default()
        });
        let ids = ["a", "b"].map(|name| {
            let spec = Spec::new(name, name, Pool::Game, Law::new(4, 4.0, 8.0)).reference(0.01);
            let id = detail.join(spec);
            for k in 1..=20 {
                let zone = detail.zones_mut(id).add();
                let need = Need {
                    error: k as f32,
                    work: 1.0,
                };
                detail.zones_mut(id).set(zone, need);
            }
            id
        });
        (detail, ids)
    };
    let (mut together, ids) = build();
    let (mut apart, _) = build();
    for _ in 0..40 {
        together.plan(Pool::Game, 0.05);
        for id in ids {
            apart.plan_system(id, 0.05);
        }
    }
    assert!(together.tolerance(Pool::Game) > 1.0);
    assert_eq!(together.tolerance(Pool::Game), apart.tolerance(Pool::Game));
    for id in ids {
        let levels = |d: &Detail| -> Vec<u8> {
            let zones = d.zones(id);
            zones.ids().map(|z| zones.level(z)).collect()
        };
        assert_eq!(levels(&together), levels(&apart));
    }
}

#[test]
fn an_impossible_budget_does_not_tolerate_more_than_it_gains() {
    let mut d = Detail::default();
    let id = joined(&mut d, "a", Pool::Gpu, 1000);
    d.set_settings(DetailSettings {
        frame_ms: Some(1e-6),
        ..DetailSettings::default()
    });
    d.plan(Pool::Gpu, 1.0 / 60.0);
    assert!(levels(&d, id).iter().all(|l| *l == 0));
    // Juste ce qu'il faut pour que la zone la plus exigeante tombe au plus grossier.
    let worst = d.report().systems[0].worst_error;
    assert!(d.tolerance(Pool::Gpu) < worst * 1.2);
}
