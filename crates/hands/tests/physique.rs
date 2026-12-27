//! La loi de tenue comparée au moteur physique : un objet pressé contre une paroi tient ou glisse
//! au même serrage des deux côtés, à 10 % près.

#![allow(clippy::unwrap_used)]

use se_hands::force::skin_friction;
use se_hands::trials::thresholds;

#[test]
fn the_hand_lets_go_when_the_physics_engine_does() {
    for (family, wet) in [
        ("glass", false),
        ("glass", true),
        ("wood", false),
        ("metal", false),
    ] {
        let mu = skin_friction(Some(family), wet);
        for mass in [0.05, 0.4, 3.0] {
            let (engine, law) = thresholds(mass, mu).unwrap();
            let gap = law / engine - 1.0;
            println!("{family} mouillé {wet}, {mass} kg : moteur {engine:.2} N, main {law:.2} N");
            assert!(
                gap.abs() < 0.10,
                "{family} {mass} kg : {engine} N et {law} N"
            );
        }
    }
}
