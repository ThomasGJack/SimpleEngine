//! Retargeting Mixamo : le squelette de test au format Mixamo
//! (`tools/blender/mixamo_to_glb.py --demo` → `assets/models/mixamo_demo.glb`, os
//! « mixamorig:* », centimètres, regard +Z) rejoue son clip sur `personnage.glb`.

#![allow(clippy::unwrap_used)]

use glam::Mat4;
use se_anim::{AnimAssets, BoneMap, LocalPose};

#[test]
fn mixamo_wave_plays_on_engine_character() {
    let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let cache = AnimAssets::new(&assets);
    let source = cache.skeleton("models/mixamo_demo.glb").unwrap();
    let target = cache.skeleton("models/personnage.glb").unwrap();
    let map = BoneMap::auto(&source, &target);
    let sc = &source.clips[source.clip_index("salut_mixamo").unwrap()];
    let sh = source.node_index("mixamorig:RightHand").unwrap();
    for t in [0.0, 1.0] {
        let g = LocalPose::sample(&source, sc, t, false).globals(&source, Mat4::IDENTITY);
        println!(
            "source main droite t={t} : {} (durée {})",
            g[sh].w_axis, sc.duration
        );
    }
    println!("{:?}", map.names);
    assert_eq!(map.pairs.len(), 15, "{:?}", map.names);
    // Mixamo regarde +Z : demi-tour ; son bras droit tombe du côté +X du moteur (« .G »).
    assert!(map.mirrored);
    assert!(
        map.names
            .contains(&("mixamorig:RightArm".to_owned(), "bras.G".to_owned()))
    );
    assert!((map.scale - 0.95).abs() < 0.05, "{}", map.scale);
    let clip = cache
        .clip(
            "models/personnage.glb",
            "models/mixamo_demo.glb#salut_mixamo",
        )
        .unwrap();
    let bg = target.node_index("bras.G").unwrap();
    for c in clip.channels().iter().filter(|c| c.node == bg) {
        println!(
            "canal bras.G {:?} : {:?} … {:?}",
            c.property,
            c.values.first(),
            c.values.get(30)
        );
    }
    let start = LocalPose::sample(&target, &clip, 0.0, false).globals(&target, Mat4::IDENTITY);
    let end = LocalPose::sample(&target, &clip, 1.0, false).globals(&target, Mat4::IDENTITY);
    let hand = target.node_index("main.G").unwrap();
    let other = target.node_index("main.D").unwrap();
    let (h0, h1) = (start[hand].w_axis, end[hand].w_axis);
    println!("main.G : {h0} → {h1}");
    // Directions copiées de la source : T-pose au début (même si le repos du moteur a les
    // bras le long du corps), puis bras levé.
    assert!(h0.x > 0.55 && (h0.y - 1.5).abs() < 0.1, "T-pose : {h0}");
    assert!(h1.y > h0.y + 0.2, "main levée : {h0} → {h1}");
    assert!(
        (end[other].w_axis - start[other].w_axis).length() < 1e-3,
        "autre main immobile"
    );
}
