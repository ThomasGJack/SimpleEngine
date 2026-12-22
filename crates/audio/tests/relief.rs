//! Validation de la phase 129 : position, pièce, porte, retard et Doppler, mesurés sur le son
//! produit et comparés à des références publiées.

#![allow(clippy::unwrap_used, clippy::panic)]

use glam::Vec3;
use se_audio::{
    check_door, check_localization, check_motion, check_position_cues, check_relief, check_room,
};

#[test]
fn position_cues_match_published_head_models() {
    for c in check_position_cues().unwrap() {
        println!("{c:?}");
        assert!((c.time_us - c.woodworth_us).abs() < 60.0, "{c:?}");
        assert!((c.level_500_db - c.sphere_500_db).abs() < 4.0, "{c:?}");
        assert!((c.level_1000_db - c.sphere_1000_db).abs() < 4.0, "{c:?}");
    }
}

#[test]
fn front_back_and_above_can_be_told_apart() {
    let c = check_localization().unwrap();
    println!("{c:?}");
    // Tête immobile, avec les oreilles d'un autre, on se trompe souvent entre devant et
    // derrière : le modèle le prédit, et le critère n'est tenu qu'en tournant la tête.
    assert!(c.correct > 0.7, "{c:?}");
    assert!(c.turning >= 0.8, "{c:?}");
    assert!((c.without_relief - 1.0 / 3.0).abs() < 0.1, "{c:?}");
}

#[test]
fn a_simple_room_dies_out_as_sabine_says() {
    for (size, material) in [
        (Vec3::new(8.0, 3.0, 6.0), "brick"),
        (Vec3::new(20.0, 8.0, 14.0), "concrete"),
    ] {
        let c = check_room(size, material).unwrap();
        println!("{c:?}");
        assert!(c.worst < 0.1, "{c:?}");
    }
    assert!(
        check_room(Vec3::ONE, "lave")
            .unwrap_err()
            .to_string()
            .contains("brick")
    );
}

#[test]
fn closing_a_wooden_door_mostly_kills_the_treble() {
    let c = check_door().unwrap();
    println!("{c:?}");
    assert!(c.treble_db > c.bass_db + 6.0, "{c:?}");
    assert!(c.treble_db > 20.0 && c.bass_db > 5.0, "{c:?}");
}

#[test]
fn sound_takes_time_and_bends_when_its_source_moves() {
    let c = check_motion().unwrap();
    println!("{c:?}");
    assert!((c.delay - c.expected_delay).abs() < 0.001, "{c:?}");
    assert!((c.heard_hz / c.expected_hz - 1.0).abs() < 0.002, "{c:?}");
}

#[test]
fn the_whole_criterion_holds_at_once() {
    let c = check_relief(Vec3::new(8.0, 3.0, 6.0), "brick").unwrap();
    assert!(c.ok, "{:?}", c.verdicts);
}
