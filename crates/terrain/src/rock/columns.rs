//! Orgues de basalte : la lave qui refroidit se fend en prismes. Largeurs et irrégularité suivent
//! les relevés de Goehring et Morris (2008) : de 0,2 à 1 m et plus, cinq à sept pans.

use glam::{Vec2, Vec3};

use super::Rock;
use super::paint::Paint;
use crate::Heightmap;
use crate::exact;
use crate::mesh::TerrainMesh;
use crate::noise::hash_unit;

/// Pente (hauteur sur longueur) où les colonnes se voient.
pub const STEEP: f32 = 1.6;
/// Distance entre deux colonnes (m) : le haut des mesures, pour qu'elles se lisent de loin.
pub const PITCH: f32 = 1.1;

/// Centre de la colonne (`a`, `b`) du pavage hexagonal.
fn center(a: i32, b: i32) -> Vec2 {
    let half = if b.rem_euclid(2) == 1 { 0.5 } else { 0.0 };
    Vec2::new((a as f32 + half) * PITCH, b as f32 * PITCH * 0.866_025_4)
}

/// Sommet du pavage, déplacé au hasard : les voisins qui le partagent tombent sur le même.
fn corner(p: Vec2) -> Vec2 {
    let key = (p * 16.0).round();
    let (x, z) = (key.x as i32, key.y as i32);
    let jump = Vec2::new(hash_unit(x, z, 0xc01), hash_unit(x, z, 0xc02)) - 0.5;
    p + jump * PITCH * 0.34
}

/// Colonnes d'un rectangle (x, z) du terrain.
#[must_use]
pub fn mesh(map: &Heightmap, paint: &Paint<'_>, min: Vec2, max: Vec2) -> TerrainMesh {
    let mut out = TerrainMesh::default();
    if !paint.subsoil.beds.iter().any(|b| b.rock == Rock::Basalt) {
        return out;
    }
    let rows = (min.y / (PITCH * 0.866_025_4)).floor() as i32
        ..=(max.y / (PITCH * 0.866_025_4)).ceil() as i32;
    let rise = |p: Vec2| {
        let n = map.normal_at(p.x, p.y);
        Vec2::new(n.x, n.z).length() / n.y.max(1e-3)
    };
    // Une case plus loin aussi : au pied et au sommet, le sol raide ne doit pas dépasser.
    let far = map.spacing();
    let steep = |p: Vec2| {
        [Vec2::X, Vec2::Y, Vec2::NEG_X, Vec2::NEG_Y]
            .into_iter()
            .fold(rise(p), |m, to| m.max(rise(p + to * far)))
    };
    for b in rows {
        for a in (min.x / PITCH).floor() as i32 - 1..=(max.x / PITCH).ceil() as i32 {
            let c = center(a, b);
            if c.x < min.x || c.x >= max.x || c.y < min.y || c.y >= max.y || steep(c) < STEEP {
                continue;
            }
            let mut ring = [Vec2::ZERO; 6];
            for (k, r) in ring.iter_mut().enumerate() {
                let turn = std::f32::consts::TAU * (k as f32 + 0.5) / 6.0;
                let p = corner(c + Vec2::new(exact::cos(turn), exact::sin(turn)) * PITCH * 0.577);
                // Un doigt de vide entre deux colonnes.
                *r = c + (p - c) * 0.965;
            }
            let (low, high) = (ring.iter())
                .map(|p| map.height_at(p.x, p.y))
                .fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(v), h.max(v)));
            // La colonne couvre toute la pente de sa case, et descend derrière sa voisine.
            let reach = high - low;
            let luck = hash_unit(a, b, 0xc03);
            let top = high + 0.05 - (luck * 0.25 * reach.min(2.0)).min(0.3) * f32::from(luck > 0.6);
            let foot = low - reach - 4.0;
            if paint.subsoil.rock_at(Vec3::new(c.x, high, c.y)) != Rock::Basalt {
                continue;
            }
            column(&mut out, paint, (&ring, c), (foot, top), [a, b]);
        }
    }
    out
}

fn column(
    out: &mut TerrainMesh,
    paint: &Paint<'_>,
    (ring, c): (&[Vec2; 6], Vec2),
    (foot, top): (f32, f32),
    id: [i32; 2],
) {
    let shade = 0.82 + 0.36 * hash_unit(id[0], id[1], 0xc04);
    let mut face = |corners: &[Vec3], n: Vec3, tint: f32| {
        let first = out.positions.len() as u32;
        for p in corners {
            out.positions.push(p.to_array());
            out.normals.push(n.to_array());
            out.uvs.push([p.y, Rock::Basalt.layered()]);
            out.colors
                .push(super::linear(paint.block(*p, n, Rock::Basalt, tint)));
        }
        for k in 1..corners.len() as u32 - 1 {
            out.indices.extend([first, first + k + 1, first + k]);
        }
    };
    // Cassures en travers : la colonne est une pile de tambours, légèrement décalés.
    let mut y = top;
    let mut drum = 0;
    while y > foot {
        let key = |salt: u32| hash_unit(id[0] * 31 + drum, id[1], salt);
        let low = (y - 0.8 - 1.7 * key(0xc05)).max(foot);
        let slip = (Vec2::new(key(0xc06), key(0xc07)) - 0.5) * 0.05;
        let tint = shade * (0.92 + 0.16 * key(0xc08));
        let at = |k: usize, y: f32, grow: f32| {
            let p = c + (ring[k % 6] - c) * grow + slip;
            Vec3::new(p.x, y, p.y)
        };
        for k in 0..6 {
            let side = (ring[(k + 1) % 6] - ring[k]).perp();
            let n = Vec3::new(-side.x, 0.0, -side.y).normalize_or(Vec3::X);
            let n = if n.dot(at(k, 0.0, 1.0) - Vec3::new(c.x, 0.0, c.y)) < 0.0 {
                -n
            } else {
                n
            };
            face(
                &[
                    at(k, low, 1.0),
                    at(k + 1, low, 1.0),
                    at(k + 1, y, 1.0),
                    at(k, y, 1.0),
                ],
                n,
                tint,
            );
        }
        if drum == 0 {
            let lid: Vec<Vec3> = (0..6).map(|k| at(k, y, 1.0)).collect();
            face(&lid, Vec3::Y, tint * 1.12);
        }
        y = low;
        drum += 1;
    }
}
