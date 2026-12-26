//! Trente objets, 17 familles, deux mains : la vraie peau ne traverse pas, aucun doigt utile ne
//! flotte.

use std::collections::BTreeSet;
use std::path::Path;

use glam::Affine3A;
use se_hands::poles::needed;
use se_hands::{HandSkin, Item, Mesh, Need, catalog::things, plans};

const BODY: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/models/corps_reference.glb"
);

fn grasp_everything(right: bool) {
    let skin = HandSkin::load(Path::new(BODY), right).unwrap();
    let skeleton = se_anim::skeleton::load_skeleton_glb(Path::new(BODY)).unwrap();
    let shape = &skeleton.hands[usize::from(!right)].as_ref().unwrap().shape;
    let list = things();
    let results = se_core::par_map(&list, 1, |_, thing| {
        let item = Item::new(
            Mesh::new(thing.triangles.iter().copied()).unwrap(),
            Need::new(thing.name, thing.mass),
        );
        let best = plans(&item, shape).into_iter().next();
        best.map(|best| {
            let place = Affine3A::from_rotation_translation(best.turn, best.at);
            let check = skin.check(&best.closed, &item.mesh, place);
            let gap = needed(best.grip)
                .iter()
                .zip(check.gaps)
                .filter(|(n, _)| **n)
                .map(|(_, g)| g)
                .fold(0.0, f32::max);
            (best.grip, check.depth, gap)
        })
    });
    let mut expected = 0;
    let mut bad = Vec::new();
    for (thing, result) in list.iter().zip(results) {
        let Some((grip, depth, gap)) = result else {
            bad.push(format!("{} : aucune prise", thing.name));
            continue;
        };
        expected += u32::from(grip == thing.expected);
        println!(
            "{:20} {grip:?} (attendu {:?}) peau enfoncée {:.1} mm, plus grand écart {:.1} mm",
            thing.name,
            thing.expected,
            depth * 1e3,
            gap * 1e3
        );
        if depth > 0.002 || gap > 0.003 {
            bad.push(format!("{} : {depth} {gap}", thing.name));
        }
    }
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
