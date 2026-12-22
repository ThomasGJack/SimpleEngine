//! Instantané **compact** (phase 35), type de paquet [`KIND_SNAPSHOT_PACKED`].
//!
//! Même contenu que [`Snapshot`] (format phase 9, type 3), mais écrit bit à bit :
//!
//! ```text
//! 4, dimension u8 (2), puis bits :
//!   tick 32 | ack gamma(ack+1) | origine 2 × f32
//!   a_joueur 1 [id gamma(id+1), x f32, y f32, rot 16]
//!   n gamma(n+1) | si n > 0 : largeur W (5 bits)
//!   n × ( écart d'id gamma | x zigzag W | y zigzag W | rot_non_nulle 1 [rot 8] )
//! ```
//!
//! Les entités sont triées par identifiant : seul l'écart avec la précédente voyage
//! (code gamma, ≈ 5 à 9 bits dans une foule au lieu de 16 en varint). `W` est la plus
//! petite largeur qui contient toutes les coordonnées quantifiées de l'instantané (même
//! pas de [`POSITION_STEP`] qu'en phase 9). Une entité sans rotation coûte 1 bit de rotation.

use glam::{Vec2, Vec3};

use crate::NetError;
use crate::bitpack::{BitReader, BitWriter, bits_needed, gamma_len, unzigzag, zigzag};
use crate::protocol::{
    SNAPSHOT_DIMENSION_2D, Snapshot, SnapshotEntity, dequantize_angle, dequantize_coord,
    quantize_angle, quantize_coord,
};

#[cfg(doc)]
use crate::protocol::POSITION_STEP;

/// Type de paquet de l'instantané compact.
pub const KIND_SNAPSHOT_PACKED: u8 = 4;

/// Octets fixes d'un instantané compact sans entité, joueur local compris (au plus).
pub const PACKED_HEADER_BYTES: usize =
    2 + (32usize + 33 + 64 + 1 + 33 + 64 + 16 + 33 + 5).div_ceil(8);

fn own_rotation_q(r: f32) -> u32 {
    let turns = r.rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU;
    ((turns * 65536.0).round() as u32) % 65536
}

/// Coût exact (en bits) des entrées d'entités, pour un ensemble déjà trié par identifiant.
#[must_use]
pub fn entities_bits(entities: &[SnapshotEntity], origin: Vec2) -> usize {
    let width = coord_width(entities, origin);
    let mut prev = None;
    let mut bits = 0usize;
    for e in entities {
        bits += id_bits(prev, e.net_id) as usize + 2 * width as usize + 1;
        if quantize_angle(e.rotation) != 0 {
            bits += 8;
        }
        prev = Some(e.net_id);
    }
    bits
}

fn id_bits(prev: Option<u32>, id: u32) -> u32 {
    match prev {
        None => gamma_len(id.saturating_add(1)),
        Some(p) => gamma_len(id.saturating_sub(p)),
    }
}

/// Largeur (bits) nécessaire aux coordonnées quantifiées des entités.
#[must_use]
pub fn coord_width(entities: &[SnapshotEntity], origin: Vec2) -> u32 {
    entities
        .iter()
        .map(|e| {
            let x = zigzag(i32::from(quantize_coord(e.position.x, origin.x)));
            let y = zigzag(i32::from(quantize_coord(e.position.y, origin.y)));
            bits_needed(x.max(y))
        })
        .max()
        .unwrap_or(0)
        .max(1)
}

/// Encode un instantané au format compact (les entités sont triées par identifiant ;
/// un identifiant en double n'est écrit qu'une fois).
#[must_use]
pub fn encode_packed(snapshot: &Snapshot) -> Vec<u8> {
    let mut entities = snapshot.entities.clone();
    entities.sort_by_key(|e| e.net_id);
    entities.dedup_by_key(|e| e.net_id);
    let mut w = BitWriter::with_prefix(vec![KIND_SNAPSHOT_PACKED, SNAPSHOT_DIMENSION_2D]);
    w.bits(snapshot.tick, 32);
    w.gamma(snapshot.ack_input.saturating_add(1));
    w.f32(snapshot.origin.x);
    w.f32(snapshot.origin.y);
    match &snapshot.own {
        Some(own) => {
            w.bool(true);
            w.gamma(own.net_id.saturating_add(1));
            w.f32(own.position.x);
            w.f32(own.position.y);
            w.bits(own_rotation_q(own.rotation), 16);
        }
        None => w.bool(false),
    }
    w.gamma((entities.len() as u32).saturating_add(1));
    if !entities.is_empty() {
        let width = coord_width(&entities, snapshot.origin);
        w.bits(width, 5);
        let mut prev: Option<u32> = None;
        for e in &entities {
            match prev {
                None => w.gamma(e.net_id.saturating_add(1)),
                Some(p) => w.gamma(e.net_id - p),
            }
            prev = Some(e.net_id);
            w.bits(
                zigzag(i32::from(quantize_coord(e.position.x, snapshot.origin.x))),
                width,
            );
            w.bits(
                zigzag(i32::from(quantize_coord(e.position.y, snapshot.origin.y))),
                width,
            );
            let rot = quantize_angle(e.rotation);
            w.bool(rot != 0);
            if rot != 0 {
                w.bits(u32::from(rot), 8);
            }
        }
    }
    w.finish()
}

/// Décode un instantané compact.
///
/// # Errors
/// [`NetError::Decode`] : paquet tronqué, d'un autre type ou d'une autre dimension.
pub fn decode_packed(bytes: &[u8]) -> Result<Snapshot, NetError> {
    let err = |reason: String| NetError::Decode {
        what: "instantané compact",
        reason,
    };
    match bytes {
        [KIND_SNAPSHOT_PACKED, SNAPSHOT_DIMENSION_2D, ..] => {}
        [KIND_SNAPSHOT_PACKED, dim, ..] => {
            return Err(err(format!(
                "dimension {dim} non gérée par ce client (attendu {SNAPSHOT_DIMENSION_2D})"
            )));
        }
        [kind, ..] => {
            return Err(err(format!(
                "type {kind} reçu, {KIND_SNAPSHOT_PACKED} attendu"
            )));
        }
        [] => return Err(err("paquet vide".into())),
    }
    let mut r = BitReader::new(bytes, 2, "instantané compact");
    let tick = r.bits(32)?;
    let ack_input = r.gamma()? - 1;
    let origin = Vec2::new(r.f32()?, r.f32()?);
    let own = if r.bool()? {
        let net_id = r.gamma()? - 1;
        let position = Vec2::new(r.f32()?, r.f32()?);
        let rotation = r.bits(16)? as f32 / 65536.0 * std::f32::consts::TAU;
        Some(SnapshotEntity {
            fields: crate::protocol::FIELDS_ALL,
            height: 0.0,
            flags: 0,
            net_id,
            position,
            rotation,
        })
    } else {
        None
    };
    let count = r.gamma()? - 1;
    if count as usize > bytes.len() * 8 {
        return Err(err(format!(
            "{count} entités annoncées dans {} octets",
            bytes.len()
        )));
    }
    let mut entities = Vec::with_capacity(count as usize);
    if count > 0 {
        let width = r.bits(5)?;
        if width > 17 {
            return Err(err(format!("largeur de coordonnées {width} > 17 bits")));
        }
        let mut prev: Option<u32> = None;
        for _ in 0..count {
            let net_id = match prev {
                None => r.gamma()? - 1,
                Some(p) => p.wrapping_add(r.gamma()?),
            };
            prev = Some(net_id);
            let qx = unzigzag(r.bits(width)?).clamp(i32::from(i16::MIN), i32::from(i16::MAX));
            let qy = unzigzag(r.bits(width)?).clamp(i32::from(i16::MIN), i32::from(i16::MAX));
            let rotation = if r.bool()? {
                dequantize_angle(r.bits(8)? as u8)
            } else {
                0.0
            };
            entities.push(SnapshotEntity {
                fields: crate::protocol::FIELDS_ALL,
                height: 0.0,
                flags: 0,
                net_id,
                position: Vec2::new(
                    dequantize_coord(qx as i16, origin.x),
                    dequantize_coord(qy as i16, origin.y),
                ),
                rotation,
            });
        }
    }
    Ok(Snapshot {
        dimension: crate::protocol::SNAPSHOT_DIMENSION_2D,
        tick,
        ack_input,
        origin,
        own,
        own_fine: Vec3::ZERO,
        entities,
        // Le format compact ne porte pas d'entité pilotée (phase 30) : le serveur repasse au
        // format type 3 quand le joueur conduit.
        control: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::POSITION_STEP;

    fn crowd(n: u32) -> Snapshot {
        let entities = (0..n)
            .map(|i| SnapshotEntity {
                fields: crate::protocol::FIELDS_ALL,
                height: 0.0,
                flags: 0,
                net_id: 100 + i * 7,
                position: Vec2::new(
                    -40.0 + (i * 37 % 80) as f32 + 0.3,
                    -40.0 + (i * 53 % 80) as f32,
                ),
                rotation: if i % 5 == 0 { 1.0 } else { 0.0 },
            })
            .collect();
        Snapshot {
            dimension: crate::protocol::SNAPSHOT_DIMENSION_2D,
            tick: 123_456,
            ack_input: 77,
            origin: Vec2::new(25.0, 25.0),
            own: Some(SnapshotEntity {
                fields: crate::protocol::FIELDS_ALL,
                height: 0.0,
                flags: 0,
                net_id: 99,
                position: Vec2::new(10.123, -3.5),
                rotation: 0.5,
            }),
            own_fine: Vec3::ZERO,
            entities,
            control: None,
        }
    }

    #[test]
    fn packed_round_trip_and_smaller() {
        let snap = crowd(60);
        let packed = encode_packed(&snap);
        let legacy = snap.encode();
        let back = decode_packed(&packed).unwrap();
        assert_eq!(back.tick, snap.tick);
        assert_eq!(back.ack_input, 77);
        let own = back.own.unwrap();
        assert_eq!(own.net_id, 99);
        assert_eq!(own.position, Vec2::new(10.123, -3.5));
        assert!((own.rotation - 0.5).abs() < 1e-3);
        assert_eq!(back.entities.len(), 60);
        for (a, b) in back.entities.iter().zip(&snap.entities) {
            assert_eq!(a.net_id, b.net_id);
            assert!((a.position - b.position).length() < POSITION_STEP);
            assert!((a.rotation - b.rotation).abs() < 0.03);
        }
        let bits = entities_bits(&snap.entities, snap.origin);
        assert!(packed.len() <= PACKED_HEADER_BYTES + bits.div_ceil(8));
        println!(
            "60 entités : format phase 9 = {} o, compact = {} o",
            legacy.len(),
            packed.len()
        );
        assert!(
            packed.len() * 10 < legacy.len() * 8,
            "au moins 20 % de gain"
        );
        // Le décodeur général accepte les deux formats.
        assert_eq!(Snapshot::decode(&packed).unwrap(), back);
    }

    #[test]
    fn empty_and_errors() {
        let snap = Snapshot {
            dimension: crate::protocol::SNAPSHOT_DIMENSION_2D,
            tick: 1,
            ack_input: 0,
            origin: Vec2::ZERO,
            own: None,
            own_fine: Vec3::ZERO,
            entities: Vec::new(),
            control: None,
        };
        let bytes = encode_packed(&snap);
        assert!(bytes.len() <= PACKED_HEADER_BYTES);
        assert_eq!(decode_packed(&bytes).unwrap(), snap);
        let full = encode_packed(&crowd(10));
        let err = decode_packed(&full[..full.len() - 3])
            .unwrap_err()
            .to_string();
        assert!(err.contains("tronqué"), "{err}");
        assert!(decode_packed(&[3, 2]).is_err());
        assert!(
            decode_packed(&[4, 3])
                .unwrap_err()
                .to_string()
                .contains("dimension")
        );
    }
}
