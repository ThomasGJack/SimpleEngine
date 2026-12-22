//! Phase 154 : profils thermiques et corps noir.
#![allow(clippy::unwrap_used)]

use se_matter::{CELSIUS, Library, Origin, blackbody, flame_height};

#[test]
fn every_solid_and_liquid_has_a_complete_profile() {
    let library = Library::builtin().unwrap();
    let mut burning = 0;
    for m in library.materials() {
        let Ok(t) = library.thermal(&m.id) else {
            continue;
        };
        assert!(
            t.specific_heat.value > 50.0 && t.specific_heat.value < 20_000.0,
            "{t:?}"
        );
        assert!(t.conductivity.value > 0.0, "{t:?}");
        assert!((0.0..=1.0).contains(&t.emissivity.value), "{t:?}");
        if let Some(f) = &t.fuel {
            burning += 1;
            assert!((1e6..1.5e8).contains(&f.combustion.value), "{} {f:?}", m.id);
            assert!((1e4..1e7).contains(&f.gasification.value), "{} {f:?}", m.id);
            assert!(
                (150.0..1000.0).contains(&f.ignition.value),
                "{} {f:?}",
                m.id
            );
        }
        println!(
            "{} c={:.0} k={} e={} Tf={:?} Teb={:?} {} {}",
            m.id,
            t.specific_heat.value,
            t.conductivity.value,
            t.emissivity.value,
            t.melting,
            t.boiling,
            t.fuel.as_ref().map_or("-".into(), |f| format!(
                "allume={:.0} dHc={:.1} L={:.2} r={} s={} x={}",
                f.ignition.value,
                f.combustion.value / 1e6,
                f.gasification.value / 1e6,
                f.residue.value,
                f.soot.value,
                f.radiant.value
            )),
            m.family,
        );
    }
    assert!(burning > 100, "{burning}");
}

#[test]
fn steel_wood_water_and_concrete() {
    let library = Library::builtin().unwrap();
    let steel = library.thermal("acier").unwrap();
    assert!(steel.fuel.is_none());
    assert!((steel.strength(500.0 + CELSIUS) - 0.78).abs() < 1e-9);
    assert!((steel.strength(20.0 + CELSIUS) - 1.0).abs() < 1e-9);
    let oak = library.thermal("chêne").unwrap();
    assert!(oak.fuel.unwrap().ignition.origin == Origin::Measured);
    let concrete = library.thermal("béton").unwrap();
    assert!(concrete.fuel.is_none());
    let water = library.thermal("eau").unwrap();
    assert!(water.fuel.is_none());
    assert!((water.boiling.unwrap() - 373.1).abs() < 0.3);
    assert!((water.vaporization.value - 2.256e6).abs() < 1e4);
    for h in [1e5, 8e5, 2e6] {
        let (kelvin, melted) = steel.state(h);
        assert!((0.0..=1.0).contains(&melted));
        if melted == 0.0 || melted == 1.0 {
            assert!((steel.enthalpy(kelvin) - h).abs() < 1.0);
        }
    }
}

#[test]
fn hot_metal_goes_from_red_to_white() {
    let (red, dim) = blackbody(900.0);
    let (orange, bright) = blackbody(1400.0);
    let (white, _) = blackbody(6500.0);
    assert!(red[0] > 5.0 * red[1] && red[2] < 0.1, "{red:?}");
    assert!(orange[1] > red[1] && bright > 1000.0 * dim);
    assert!(white.iter().all(|c| (0.8..1.2).contains(c)), "{white:?}");
    // Point de fusion du platine, 2042 K : 60 cd/cm², ancienne définition de la candela.
    let (_, platinum) = blackbody(2042.0);
    assert!((platinum / 6.0e5 - 1.0).abs() < 0.03, "{platinum}");
}

#[test]
fn flames_follow_heskestad() {
    // 1 MW sur 1 m : 0,235 × 1000^0,4 − 1,02 = 2,7 m.
    assert!((flame_height(1.0e6, 1.0) - 2.70).abs() < 0.02);
    assert!(flame_height(1.0, 1.0) == 0.0);
}
