//! Trente objets, 17 familles, deux mains : la vraie peau ne traverse pas, aucun doigt utile ne
//! flotte.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;
use std::path::Path;

use se_hands::catalog::things;
use se_hands::trials::grasp_all;

const BODY: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/models/corps_reference.glb"
);

fn grasp_everything(right: bool) {
    let list = grasp_all(Path::new(BODY), right).unwrap();
    let mut bad = Vec::new();
    for g in &list {
        println!(
            "{:20} {:?} (attendu {:?}) peau enfoncée {:.1} mm, plus grand écart {:.1} mm",
            g.name,
            g.grip,
            g.expected,
            g.depth * 1e3,
            g.gap * 1e3
        );
        if g.depth > 0.002 || g.gap > 0.003 {
            bad.push(g.name);
        }
    }
    let expected = list.iter().filter(|g| g.grip == Some(g.expected)).count();
    println!("{expected} prises attendues sur {}", list.len());
    assert!(bad.is_empty(), "{bad:?}");
    assert!(expected >= 25, "{expected} prises attendues sur 30");
}

#[test]
fn thirty_objects_cover_the_seventeen_families() {
    let list = things();
    assert_eq!(list.len(), 30);
    let families: BTreeSet<u8> = list.iter().map(|t| t.expected.family()).collect();
    assert_eq!(families.len(), 17, "{families:?}");
}

#[test]
fn right_hand_grasps_thirty_objects() {
    grasp_everything(true);
}

#[test]
fn left_hand_grasps_thirty_objects() {
    grasp_everything(false);
}
