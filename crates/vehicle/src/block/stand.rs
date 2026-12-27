//! Moteur seul, en modèle 3D : sur un établi, dans une vitrine, ou au milieu du cadre d'une moto.
//!
//! Le chemin du modèle contient tout ce qu'il faut pour le dessiner : le serveur, chaque joueur et
//! une partie rechargée obtiennent la même pièce sans fichier à envoyer.

use glam::Vec3;
use se_audio::motor::{EngineLayout, EngineSound, Exhaust};

use crate::mechanism::works::{EnginePlan, Finish, GearPlan, Group, Place, Solid, Works};
use crate::models::{Mesh, write_glb_looks};
use crate::real::RealCarParams;

/// Début du chemin d'un moteur seul.
pub const STAND_PREFIX: &str = "@atelier/moteur-";
/// Nombres d'un chemin, avant l'ordre d'allumage.
const NUMBERS: usize = 17;

/// Chemin du modèle du moteur `e`. `line` : avec son échappement, posé au sol sur ses quatre côtés ;
/// sinon nu, vilebrequin en travers et centré, pour le cadre d'une moto.
#[must_use]
pub fn stand_path(e: &EngineSound, line: bool) -> String {
    let e = e.safe();
    let x = e.exhaust_parts();
    let layout = match e.layout {
        EngineLayout::APlat => 2,
        EngineLayout::V => 1,
        _ => 0,
    };
    let on = |v: bool| i64::from(v);
    let whole = |v: f32| v.round() as i64;
    let numbers: [i64; NUMBERS] = [
        on(line),
        layout,
        i64::from(e.cylinders),
        on(e.cross_plane),
        whole(e.displacement * 1000.0),
        whole(e.vee()),
        on(e.turbo > 0.05),
        on(e.supercharger > 0.05),
        on(e.diesel > 0.3),
        whole(e.redline_rpm),
        whole(x.header_mm),
        whole(x.pipe_mm),
        whole(x.pipe_length * 10.0),
        whole(x.catalyst_l * 10.0),
        whole(x.resonator_l * 10.0),
        whole(x.muffler_l * 10.0),
        i64::from(x.outlets),
    ];
    let order = e.firing_order.iter().map(|n| i64::from(*n));
    let all: Vec<String> = (numbers.into_iter().chain(order))
        .map(|n| n.to_string())
        .collect();
    format!("{STAND_PREFIX}{}", all.join("-"))
}

/// Moteur écrit dans le chemin `path`, et s'il montre son échappement.
fn read(path: &str) -> Option<(EngineSound, bool)> {
    let text = path.strip_prefix(STAND_PREFIX)?;
    let all: Vec<u32> = (text.split('-').map(|n| n.parse().ok())).collect::<Option<_>>()?;
    let (n, order) = all.split_at_checked(NUMBERS)?;
    let on = |i: usize| n[i] != 0;
    let e = EngineSound {
        layout: match n[1] {
            0 => EngineLayout::EnLigne,
            1 => EngineLayout::V,
            _ => EngineLayout::APlat,
        },
        cylinders: n[2],
        cross_plane: on(3),
        displacement: n[4] as f32 / 1000.0,
        bank_angle: n[5] as f32,
        turbo: f32::from(u8::from(on(6))),
        supercharger: f32::from(u8::from(on(7))),
        diesel: f32::from(u8::from(on(8))),
        redline_rpm: n[9] as f32,
        firing_order: order.iter().filter_map(|n| u8::try_from(*n).ok()).collect(),
        exhaust: Some(Exhaust {
            header_mm: n[10] as f32,
            pipe_mm: n[11] as f32,
            pipe_length: n[12] as f32 / 10.0,
            catalyst_l: n[13] as f32 / 10.0,
            resonator_l: n[14] as f32 / 10.0,
            muffler_l: n[15] as f32 / 10.0,
            outlets: n[16],
            outlet_mm: n[11] as f32,
            ..Exhaust::default()
        }),
        ..EngineSound::default()
    };
    Some((e.safe(), on(0)))
}

/// Modèle `.glb` de `path` ([`stand_path`]). `None` : ce n'est pas le chemin d'un moteur.
#[must_use]
pub fn stand_glb(path: &str) -> Option<Vec<u8>> {
    let (engine, line) = read(path)?;
    let plan = EnginePlan::of_sound(&engine)?;
    let long = (engine.exhaust_parts().pipe_length + 0.6).clamp(2.0, 4.0);
    let place = Place {
        wheels: [
            Vec3::new(-0.75, 0.3, 0.0),
            Vec3::new(0.75, 0.3, 0.0),
            Vec3::new(-0.75, 0.3, long - 0.7),
            Vec3::new(0.75, 0.3, long - 0.7),
        ],
        radius: 0.3,
        floor: 0.0,
        hood: 3.0,
        rear: long,
        lengthwise: line,
        driven: [!line, line],
    };
    let works = Works::build(
        Some(&plan),
        &GearPlan::of(&RealCarParams::default()),
        &place,
    );
    // Sans carter ouvert, l'intérieur ne se verrait pas ; dans une moto, ni ventilateur ni courroie
    // d'accessoires.
    let car_only = ["fan", "belt", "accessories", "pulley"];
    let shown = |name: &str, group: Group| match group {
        Group::Engine => line || !car_only.iter().any(|w| name.contains(w)),
        Group::Exhaust => line,
        _ => false,
    };
    let mut whole = Solid::default();
    for (item, piece) in works.rig.items.iter().zip(&works.pieces) {
        if item.part.inside() || !shown(&item.name, piece.group) {
            continue;
        }
        let mut solid = works.models.get(piece.shape)?.sharp.clone();
        let (_, turn, at) = piece.rest.to_scale_rotation_translation();
        solid.place(turn, at);
        whole.join(solid);
    }
    let (mut low, mut high) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    for (mesh, _) in &whole.groups {
        for p in &mesh.positions {
            (low, high) = (low.min(Vec3::from(*p)), high.max(Vec3::from(*p)));
        }
    }
    let mut middle = (low + high) * 0.5;
    if line {
        middle.y = low.y;
    }
    whole.place(glam::Quat::IDENTITY, -middle);
    let opaque = |f: Finish| {
        let ([r, g, b, _], metal, rough) = f.look();
        ([r, g, b, 1.0], (metal, rough))
    };
    let looks: Vec<([f32; 4], (f32, f32))> = whole.groups.iter().map(|g| opaque(g.1)).collect();
    let meshes: Vec<(Mesh, [f32; 4])> = (whole.groups.into_iter())
        .map(|(mesh, finish)| (mesh, opaque(finish).0))
        .collect();
    Some(write_glb_looks("moteur", &meshes, &|color| {
        (looks.iter().find(|l| l.0 == color)).map_or((0.0, 0.7), |l| l.1)
    }))
}
