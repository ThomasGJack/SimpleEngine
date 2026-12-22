//! Phase 156 : gaz réels face aux tables de référence (CoolProp) et aux explosions mesurées.

#![allow(clippy::unwrap_used)]

use se_matter::{GAS_CONSTANT, GasMix, Library};

fn mix(parts: &[(&str, f64)]) -> GasMix {
    let library = Library::builtin().unwrap();
    let mut out = GasMix::default();
    for (name, moles) in parts {
        out.add(&library.gas(name).unwrap(), *moles);
    }
    out
}

fn bars(m: &GasMix, volume: f64, kelvin: f64) -> f64 {
    m.state(volume, kelvin).pressure / 1e5
}

/// Pressions (bar) de référence à 473,15 K d'un gaz mis à 20 °C sous la pression donnée.
#[test]
fn heated_tanks_follow_the_reference_tables() {
    for (gas, cold, hot) in [
        ("air", 6.0, 9.73),
        ("air", 50.0, 84.2),
        ("air", 200.0, 372.7),
        ("azote", 200.0, 369.8),
        ("oxygène", 200.0, 385.7),
        ("hydrogène", 200.0, 325.7),
        ("hélium", 200.0, 320.9),
        ("argon", 200.0, 382.9),
        ("méthane", 50.0, 88.4),
    ] {
        let m = mix(&[(gas, 1.0)]).filled(0.05, 293.15, cold * 1e5).unwrap();
        assert!((bars(&m, 0.05, 293.15) - cold).abs() < 1e-3);
        let found = bars(&m, 0.05, 473.15);
        assert!(
            (found / hot - 1.0).abs() < 0.02,
            "{gas} : {found} contre {hot}"
        );
    }
    // Sous 10 bars, c'est la loi des gaz parfaits.
    let m = mix(&[("air", 1.0)]).filled(1.0, 293.15, 2e5).unwrap();
    let ideal = m.moles() * GAS_CONSTANT * 293.15 / 1e5;
    assert!((ideal / 2.0 - 1.0).abs() < 0.002);
}

#[test]
fn a_propane_bottle_keeps_its_pressure_until_the_liquid_is_gone() {
    // 13 kg dans 30 L : 8,4 bars à 20 °C, 17,1 à 50 °C (tables).
    let m = mix(&[("propane", 13.0 / 0.044_096)]);
    let s = m.state(0.030, 293.15);
    assert!((s.pressure / 8.36e5 - 1.0).abs() < 0.03, "{}", s.pressure);
    // 500 kg/m³ de liquide.
    assert!((s.liquid[0].1 / s.liquid_volume - 500.0).abs() < 15.0);
    let hot = bars(&m, 0.030, 323.15);
    assert!((hot / 17.1 - 1.0).abs() < 0.03, "{hot}");
    let half = bars(&m.scaled(0.5), 0.030, 293.15);
    assert!((half - s.pressure / 1e5).abs() < 0.05);
    let error = mix(&[("propane", 1.0)])
        .filled(0.03, 293.15, 20e5)
        .unwrap_err();
    assert!(error.to_string().contains("se liquéfie"), "{error}");
}

#[test]
fn gas_explosions_reach_their_known_pressure() {
    let library = Library::builtin().unwrap();
    // Pression d'explosion à volume constant (bar absolus) : calculs d'équilibre publiés.
    for (gas, share, expected) in [
        ("méthane", 0.095, 8.9),
        ("propane", 0.0402, 9.4),
        ("hydrogène", 0.296, 8.1),
    ] {
        let m = mix(&[("air", 1.0 - share), (gas, share)])
            .filled(1.0, 298.15, 1.01325e5)
            .unwrap();
        assert!(m.explosive(), "{gas}");
        let burnt = m.burn(library, 1.0, 298.15).unwrap().unwrap();
        let found = bars(&burnt.products, 1.0, burnt.temperature);
        assert!(
            (found / expected - 1.0).abs() < 0.05,
            "{gas} : {found} bars, {} K",
            burnt.temperature
        );
        // Aucun atome perdu : la masse reste.
        assert!((burnt.products.mass() / m.mass() - 1.0).abs() < 2e-3);
    }
    assert!(!mix(&[("air", 0.97), ("méthane", 0.03)]).explosive());
    assert!(!mix(&[("air", 0.7), ("méthane", 0.3)]).explosive());
    assert!(!mix(&[("azote", 0.9), ("méthane", 0.1)]).explosive());
}
