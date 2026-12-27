//! Pneu mesuré (phase 207), face aux campagnes d'usure et aux bancs publiés.
//!
//! Mesures : « wear/… », « depth/… », « front/reference », « float/pression », « drum/… »,
//! « stiffness/charge », « grip/température ».

use se_vehicle::real::RealCarParams;
use se_vehicle::real::rubber::Warmth;
use se_vehicle::real::tyre_bench::{
    Drive, ROUTES, Setting, Sweep, campaign_car, floats_at, reference_test, rolling_test, wear_of,
};

use super::timed;
use crate::probe::{Ask, Curve, Probe, ProbeError, Reading};

/// Voir le module.
#[derive(Debug, Clone, Copy, Default)]
pub struct Tyres;

impl Probe for Tyres {
    fn name(&self) -> &'static str {
        "tyre"
    }

    fn sources(&self) -> &'static [&'static str] {
        &["crates/vehicle"]
    }

    fn measure(&mut self, ask: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        let mut out = Vec::new();
        let mut put = |name: String, value: f32, ms: f64| {
            out.push(Reading::new(name, f64::from(value)).costing(ms, "essai"));
        };
        if ask.wants("wear/") || ask.wants("depth/") || ask.wants("front/") {
            let (p, drive) = reference_test();
            let (w, ms) = timed(|| wear_of(&p, &drive));
            put("wear/reference".into(), w.mg_km / (p.mass / 1000.0), ms);
            put("depth/front".into(), w.depth_mm[0], ms);
            put("depth/rear".into(), w.depth_mm[1], ms);
            put("front/reference".into(), 100.0 * w.front, ms);
            let car = campaign_car();
            for r in ROUTES {
                let (w, ms) = timed(|| wear_of(&car, &r.drive));
                put(format!("wear/{}", r.name), w.mg_km, ms);
            }
            let (mean, ms) = timed(|| {
                let same = |d: &Drive| Drive {
                    outside: 20.0,
                    ..*d
                };
                let all = ROUTES.iter().map(|r| wear_of(&car, &same(&r.drive)).mg_km);
                all.sum::<f32>() / ROUTES.len() as f32
            });
            put("wear/mean".into(), mean, ms);
        }
        let p = RealCarParams {
            tyre_measured: 1.0,
            ..RealCarParams::default()
        };
        if ask.wants("float/") {
            for bar in [1.6, 2.3, 3.0] {
                let (kmh, ms) = timed(|| floats_at(&p, bar));
                put(format!("float/{bar}"), kmh, ms);
            }
        }
        if ask.wants("drum/") {
            let (run, ms) = timed(|| rolling_test(&p));
            put("drum/skin".into(), run.warmth.skin, ms);
            put("drum/core".into(), run.warmth.core, ms);
        }
        // Le pneu même des essais : indice de charge 94, 670 kg.
        let tested = RealCarParams {
            tyre_max_load: 670.0 * se_vehicle::GRAVITY,
            ..p
        };
        let at = Setting {
            load: 4000.0,
            ..Setting::of(&tested)
        };
        if ask.wants("stiffness/") {
            for load in [2000.0, 4000.0, 6000.0] {
                let (k, ms) = timed(|| Setting { load, ..at }.cornering_stiffness(&tested));
                put(format!("stiffness/{load}"), k, ms);
            }
        }
        if ask.wants("grip/") {
            let grip = |skin: f32| {
                let warmth = Warmth::even(skin);
                Setting { warmth, ..at }.tyre(&tested).mu
            };
            let best = grip(88.0);
            for skin in [65.0, 110.0] {
                let (mu, ms) = timed(|| grip(skin));
                put(format!("grip/{skin}"), mu / best, ms);
            }
            let (curve, ms) = timed(|| Sweep::Temperature.run(&tested, &at));
            let points = |from: &[[f32; 2]]| -> Vec<[f64; 2]> {
                from.iter().map(|p| p.map(f64::from)).collect()
            };
            let gap = curve
                .expected
                .iter()
                .map(|[t, mu]| (grip(*t) - mu).abs())
                .fold(0.0, f32::max);
            out.push(
                Reading::new("grip/courbe", f64::from(gap))
                    .costing(ms, "essai")
                    .drawn(Curve {
                        x: curve.x.into(),
                        y: curve.y.into(),
                        measured: points(&curve.points),
                        expected: points(&curve.expected),
                    }),
            );
        }
        Ok(out)
    }
}
