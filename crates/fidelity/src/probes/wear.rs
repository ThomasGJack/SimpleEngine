//! Corrosion, rayures et saleté (phase 206), face aux normes et aux mesures publiées.
//!
//! Mesures : « first/métal/lieu », « growth/métal/années », « gap/lieu/années », « key/matière »,
//! « wash/mud » et « dust/5 ».

use se_ecs::{Tarnish, Wear as State, WearPlace};
use se_wear::age::{self, Days, Site};
use se_wear::clean::{Method, clean};
use se_wear::laws::{Air, YEAR};
use se_wear::scratch::{Tool, mark};
use se_wear::state::{cell, summary};

use super::timed;
use crate::probe::{Ask, Probe, ProbeError, Reading};

/// Voir le module.
#[derive(Debug, Clone, Copy, Default)]
pub struct Wear;

/// Plaque nue laissée dehors `years` années (µm perdus).
fn plate(metal: Tarnish, place: WearPlace, years: f64) -> f64 {
    let mut wear = State {
        tarnish: metal,
        wall: 5.0,
        day: 7300.0,
        ..State::default()
    };
    let site = Site::open(Air::of(place));
    age::advance(
        &mut wear,
        &site,
        &mut Days::default(),
        7300.0 + years * YEAR,
    );
    f64::from(summary(&wear).loss)
}

impl Probe for Wear {
    fn name(&self) -> &'static str {
        "wear"
    }

    fn sources(&self) -> &'static [&'static str] {
        &["crates/wear", "crates/ecs", "crates/matter"]
    }

    fn measure(&mut self, ask: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        let mut out = Vec::new();
        let metals = [("steel", Tarnish::Rust), ("zinc", Tarnish::Zinc)];
        for (name, metal) in metals {
            for place in WearPlace::ALL.iter().filter(|p| **p != WearPlace::Auto) {
                let what = format!("first/{name}/{}", place.name());
                if ask.wants(&what) {
                    let (loss, ms) = timed(|| plate(metal, *place, 1.0));
                    out.push(Reading::new(what, loss).costing(ms, "année"));
                }
            }
            let what = format!("growth/{name}/20");
            if ask.wants(&what) {
                let (ratio, ms) = timed(|| {
                    plate(metal, WearPlace::Coast, 20.0) / plate(metal, WearPlace::Coast, 1.0)
                });
                out.push(Reading::new(what, ratio).costing(ms, "essai"));
            }
        }
        if ask.wants("gap/") {
            let (gap, ms) =
                timed(|| 100.0 * se_wear::authoring::catch_up_gap(WearPlace::Coast, 10.0));
            out.push(Reading::new("gap/coast/10", gap).costing(ms, "essai"));
        }
        if ask.wants("key/")
            && let Ok(library) = se_matter::Library::builtin()
        {
            for name in ["aluminium", "glass"] {
                let under = (library.material(name).ok()).and_then(se_wear::laws::hardness);
                let (width, ms) =
                    timed(|| mark(0.0, under, Tool::Key.hardness(), 20.0).map_or(0.0, |m| m.width));
                out.push(
                    Reading::new(format!("key/{name}"), f64::from(width)).costing(ms, "essai"),
                );
            }
        }
        if ask.wants("wash/") {
            let mut car = State::default();
            car.map.mud.fill(1000.0);
            let ((), ms) = timed(|| {
                car.map.mud.fill(1000.0);
                clean(&mut car, glam::Quat::IDENTITY, Method::Jet);
            });
            let gone = 100.0 - f64::from(summary(&car).mud) / 10.0;
            out.push(Reading::new("wash/mud", gone).costing(ms, "essai"));
        }
        if ask.wants("dust/") {
            let mut pane = State::default();
            pane.map.dust.fill(5.0);
            let (hidden, ms) = timed(|| 100.0 * f64::from(cell(&pane, 0).dust));
            out.push(Reading::new("dust/5", hidden).costing(ms, "essai"));
        }
        Ok(out)
    }
}
