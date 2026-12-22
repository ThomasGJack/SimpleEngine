//! Critère de la phase 153, côté données et lois physiques.

#![allow(clippy::unwrap_used)]

use se_matter::{Library, Origin, Property, fresnel, pipe_flow};

fn library() -> &'static Library {
    Library::builtin().unwrap()
}

#[test]
fn enough_liquids_and_gases_with_what_the_engine_needs() {
    let library = library();
    let liquids = library.search("", Some("liquid"));
    let gases = library.search("", Some("gas"));
    assert!(liquids.len() >= 60, "{} liquides", liquids.len());
    assert!(gases.len() >= 20, "{} gaz", gases.len());
    for m in liquids.iter().chain(&gases) {
        assert!(m.value(Property::Density).is_some(), "{} : densité", m.id);
        assert!(library.fluid(&m.id).is_ok(), "{}", m.id);
        assert!(library.liquid_optics(&m.id).is_ok(), "{}", m.id);
    }
    for (name, density) in [
        ("eau", 998.0),
        ("eau de mer", 1025.0),
        ("huile", 913.0),
        ("essence", 735.0),
        ("alcool", 789.0),
        ("lait", 1029.0),
        ("sang", 1060.0),
        ("miel", 1420.0),
        ("mercure", 13_546.0),
        ("lave", 2600.0),
    ] {
        let fluid = library.fluid(name).unwrap();
        assert!((fluid.density / density - 1.0).abs() < 0.03, "{name}");
        assert_eq!(fluid.viscosity.origin, Origin::Measured, "{name}");
    }
    // Un gaz ordinaire pèse environ mille fois moins qu'un liquide.
    assert!(
        gases
            .iter()
            .all(|g| library.fluid(&g.id).unwrap().density < 10.0)
    );
    assert!(library.fluid("acier").is_err());
}

/// Comparaison à une seconde écriture des équations de Fresnel (angles, et non indices).
#[test]
fn reflection_follows_fresnel_at_every_angle() {
    let water = library().liquid_optics("eau").unwrap();
    for tenth in 1..900 {
        let i = (f64::from(tenth) / 10.0).to_radians();
        let t = (i.sin() / water.ior).asin();
        let s = ((i - t).sin() / (i + t).sin()).powi(2);
        let p = ((i - t).tan() / (i + t).tan()).powi(2);
        let expected = (s + p) / 2.0;
        let got = water.reflectance(i.cos());
        assert!(
            (got / expected - 1.0).abs() < 1e-6,
            "{tenth} : {got} {expected}"
        );
        assert!((fresnel(1.0, water.ior, i.cos()) - got).abs() < 1e-15);
    }
}

#[test]
fn deep_water_is_blue_and_a_glass_of_water_is_clear_with_the_same_values() {
    let water = library().liquid_optics("eau").unwrap();
    let glass = water.transmission(0.08);
    assert!(glass.iter().all(|c| *c > 0.97), "verre d'eau : {glass:?}");
    assert!(water.glow(0.08).iter().all(|c| *c < 0.001));
    let pool = water.transmission(5.0);
    assert!(
        pool[0] < pool[1] && pool[1] < pool[2] + 0.02,
        "piscine : {pool:?}"
    );
    let deep = water.glow(200.0);
    assert!(
        deep[2] > 3.0 * deep[1] && deep[2] > 20.0 * deep[0],
        "profonde : {deep:?}"
    );
    // Réflectance de l'océan le plus clair, mesurée vers 440 nm : 4 à 12 %.
    assert!((0.03..0.15).contains(&deep[2]), "{deep:?}");

    let milk = library().liquid_optics("lait").unwrap();
    assert!(
        milk.glow(0.05).iter().all(|c| *c > 0.75),
        "{:?}",
        milk.glow(0.05)
    );
    assert!(milk.transmission(0.005).iter().all(|c| *c < 0.01));
    let wine = library()
        .liquid_optics("vin rouge")
        .unwrap()
        .transmission(0.05);
    assert!(wine[0] > 50.0 * wine[2], "vin : {wine:?}");
}

#[test]
fn honey_flows_as_much_slower_as_it_is_more_viscous() {
    let (water, honey) = (
        library().fluid("eau").unwrap(),
        library().fluid("miel").unwrap(),
    );
    let flow = |f: &se_matter::Fluid| pipe_flow(f.density, f.viscosity.value, 1000.0, 1.0, 1e-3);
    let ratio = flow(&water).volume_per_second / flow(&honey).volume_per_second;
    let viscosities = honey.viscosity.value / water.viscosity.value;
    assert!(
        (ratio / viscosities - 1.0).abs() < 0.01,
        "{ratio} contre {viscosities}"
    );
}

#[test]
fn mercury_reflects_like_the_metal_it_is() {
    let mercury = library().liquid_optics("mercure").unwrap();
    let color = mercury.opaque.unwrap();
    assert!(color.iter().all(|c| (0.65..0.85).contains(c)), "{color:?}");
}
