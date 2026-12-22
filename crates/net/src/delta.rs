//! Instantané à **delta par champ** (phase 100), type de paquet [`KIND_SNAPSHOT_DELTA`].
//!
//! Successeur de l'instantané compact de la phase 35 ([`crate::packed`]), pour la 2D **et**
//! la 3D (la 3D gardait jusque-là le format octet par octet de la phase 9, sans budget), avec
//! l'entité pilotée (véhicule, phase 30). Chaque entrée dit quels champs elle porte : un
//! champ qui n'a pas changé ne voyage pas, le client garde sa dernière valeur.
//!
//! ```text
//! 8, dimension u8 (2 ou 3), puis bits :
//!   tick 32 | ack gamma(ack+1) | origine 2 × f32
//!   a_joueur 1 [id gamma(id+1), x f32, y f32, rot 16, (3D) hauteur f32, drapeaux 8]
//!   a_contrôle 1 [id gamma(id+1), taille 8, taille × 8]
//!   n gamma(n+1) | si n > 0 : W 5 bits, (3D) WH 5 bits
//!   n × ( écart d'id gamma | masque : pos 1, rot 1, (3D) hauteur 1, drapeaux 1
//!         | [x zigzag W, y zigzag W] | [rot 8] | [hauteur zigzag WH] | [drapeaux 2] )
//! ```
//!
//! - positions : même quantification qu'en phase 9 (pas de 1/128 m autour de l'origine de
//!   la cellule du joueur), sur la plus petite largeur `W` qui contient l'instantané ;
//! - hauteur : quantifiée au même pas, **relative à la hauteur du joueur local** (zigzag sur
//!   `WH` bits) : dans une ville, quelques bits suffisent ;
//! - drapeaux : 2 bits (avatar, en mouvement) ;
//! - une entité immobile qui ne fait que tourner coûte son id + 4 bits de masque + 8 bits.
//!
//! Les envois ne sont pas acquittés : chaque champ modifié est répété sur 3 instantanés de
//! suite, et toute l'entrée est renvoyée régulièrement (rafraîchissement), comme le delta
//! par entité de la phase 9.

use glam::{Vec2, Vec3};

use crate::NetError;
use crate::bitpack::{BitReader, BitWriter, bits_needed, gamma_len, unzigzag, zigzag};
use crate::protocol::{
    CONTROL_STATE_MAX, ControlState, FIELD_FLAGS, FIELD_HEIGHT, FIELD_POSITION, FIELD_ROTATION,
    FIELDS_ALL, POSITION_STEP, SNAPSHOT_DIMENSION_2D, SNAPSHOT_DIMENSION_3D, Snapshot,
    SnapshotEntity, dequantize_angle, dequantize_coord, quantize_angle, quantize_coord,
};

/// Type de paquet de l'instantané à delta par champ.
pub const KIND_SNAPSHOT_DELTA: u8 = 8;

/// Octets fixes au plus d'un instantané sans entité ni contrôle (joueur local 3D compris), hors
/// [`OWN_FINE_BYTES`].
pub const DELTA_HEADER_BYTES: usize =
    2 + (32usize + 33 + 64 + 1 + 33 + 64 + 16 + 32 + 8 + 1 + 1 + 33 + 10).div_ceil(8);

/// Octets du reste exact de la position du joueur, envoyé loin du centre du monde (phase 113).
pub const OWN_FINE_BYTES: usize = 12;

/// Champs portés par une entrée de cette dimension.
#[must_use]
pub fn dimension_fields(dimension: u8) -> u8 {
    if dimension == SNAPSHOT_DIMENSION_3D {
        FIELDS_ALL
    } else {
        FIELD_POSITION | FIELD_ROTATION
    }
}

fn quantize_height(height: f32, base: f32) -> i32 {
    ((height - base) / POSITION_STEP)
        .round()
        .clamp(-(1 << 20) as f32, (1 << 20) as f32) as i32
}

fn own_rotation_q(r: f32) -> u32 {
    let turns = r.rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU;
    ((turns * 65536.0).round() as u32) % 65536
}

fn coord_bits(e: &SnapshotEntity, origin: Vec2) -> u32 {
    let x = zigzag(i32::from(quantize_coord(e.position.x, origin.x)));
    let y = zigzag(i32::from(quantize_coord(e.position.y, origin.y)));
    bits_needed(x.max(y))
}

/// Largeurs (bits) des coordonnées et des hauteurs pour ces entrées.
#[must_use]
pub fn widths(entities: &[SnapshotEntity], origin: Vec2, base_height: f32) -> (u32, u32) {
    let mut w = 1;
    let mut wh = 1;
    for e in entities {
        if e.fields & FIELD_POSITION != 0 {
            w = w.max(coord_bits(e, origin));
        }
        if e.fields & FIELD_HEIGHT != 0 {
            wh = wh.max(bits_needed(zigzag(quantize_height(e.height, base_height))));
        }
    }
    (w.min(17), wh.min(22))
}

/// Coût (bits) d'une entrée, l'écart d'id étant `gap` (ou `id + 1` pour la première).
#[must_use]
pub fn entry_bits(fields: u8, gap: u32, dimension: u8, w: u32, wh: u32) -> usize {
    let three_d = dimension == SNAPSHOT_DIMENSION_3D;
    let mut bits = gamma_len(gap.max(1)) as usize + if three_d { 4 } else { 2 };
    if fields & FIELD_POSITION != 0 {
        bits += 2 * w as usize;
    }
    if fields & FIELD_ROTATION != 0 {
        bits += 8;
    }
    if three_d && fields & FIELD_HEIGHT != 0 {
        bits += wh as usize;
    }
    if three_d && fields & FIELD_FLAGS != 0 {
        bits += 2;
    }
    bits
}

/// Coût exact (bits) des entrées, triées par identifiant.
#[must_use]
pub fn entities_bits(
    entities: &[SnapshotEntity],
    origin: Vec2,
    base_height: f32,
    dimension: u8,
) -> usize {
    let (w, wh) = widths(entities, origin, base_height);
    let mut prev: Option<u32> = None;
    let mut bits = 0;
    for e in entities {
        let gap = prev.map_or(e.net_id.saturating_add(1), |p| e.net_id.saturating_sub(p));
        bits += entry_bits(e.fields, gap, dimension, w, wh);
        prev = Some(e.net_id);
    }
    bits
}

/// Coût (bits) des entrées triées par identifiant, et coût qu'elles auraient avec tous les
/// champs `all` (mesure de l'économie du delta par champ), en une passe.
#[must_use]
pub fn entities_bits_vs_full(
    entities: &[SnapshotEntity],
    origin: Vec2,
    base_height: f32,
    dimension: u8,
    all: u8,
) -> (usize, usize) {
    let (w, wh) = widths(entities, origin, base_height);
    let mut prev: Option<u32> = None;
    let (mut bits, mut full) = (0, 0);
    for e in entities {
        let gap = prev.map_or(e.net_id.saturating_add(1), |p| e.net_id.saturating_sub(p));
        bits += entry_bits(e.fields, gap, dimension, w, wh);
        full += entry_bits(all, gap, dimension, w, wh);
        prev = Some(e.net_id);
    }
    (bits, full)
}

/// Encode un instantané à delta par champ (entités triées par identifiant, doublons
/// retirés ; les champs absents de la dimension sont ignorés).
#[must_use]
pub fn encode_delta(snapshot: &Snapshot) -> Vec<u8> {
    let three_d = snapshot.dimension == SNAPSHOT_DIMENSION_3D;
    let dimension = if three_d {
        SNAPSHOT_DIMENSION_3D
    } else {
        SNAPSHOT_DIMENSION_2D
    };
    let allowed = dimension_fields(dimension);
    let mut entities: Vec<SnapshotEntity> = snapshot
        .entities
        .iter()
        .map(|e| SnapshotEntity {
            fields: e.fields & allowed,
            ..*e
        })
        .collect();
    entities.sort_by_key(|e| e.net_id);
    entities.dedup_by_key(|e| e.net_id);
    let base_height = snapshot.own.map_or(0.0, |o| o.height);
    let mut w = BitWriter::with_prefix(vec![KIND_SNAPSHOT_DELTA, dimension]);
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
            if three_d {
                w.f32(own.height);
                w.bits(u32::from(own.flags), 8);
                let fine = snapshot.own_fine;
                w.bool(fine != Vec3::ZERO);
                if fine != Vec3::ZERO {
                    for rest in fine.to_array() {
                        w.f32(rest);
                    }
                }
            }
        }
        None => w.bool(false),
    }
    match &snapshot.control {
        Some(control) => {
            let len = control.data.len().min(CONTROL_STATE_MAX);
            w.bool(true);
            w.gamma(control.net_id.saturating_add(1));
            w.bits(len as u32, 16);
            for byte in &control.data[..len] {
                w.bits(u32::from(*byte), 8);
            }
        }
        None => w.bool(false),
    }
    w.gamma((entities.len() as u32).saturating_add(1));
    if !entities.is_empty() {
        let (cw, wh) = widths(&entities, snapshot.origin, base_height);
        w.bits(cw, 5);
        if three_d {
            w.bits(wh, 5);
        }
        let mut prev: Option<u32> = None;
        for e in &entities {
            match prev {
                None => w.gamma(e.net_id.saturating_add(1)),
                Some(p) => w.gamma(e.net_id - p),
            }
            prev = Some(e.net_id);
            w.bool(e.fields & FIELD_POSITION != 0);
            w.bool(e.fields & FIELD_ROTATION != 0);
            if three_d {
                w.bool(e.fields & FIELD_HEIGHT != 0);
                w.bool(e.fields & FIELD_FLAGS != 0);
            }
            if e.fields & FIELD_POSITION != 0 {
                w.bits(
                    zigzag(i32::from(quantize_coord(e.position.x, snapshot.origin.x))),
                    cw,
                );
                w.bits(
                    zigzag(i32::from(quantize_coord(e.position.y, snapshot.origin.y))),
                    cw,
                );
            }
            if e.fields & FIELD_ROTATION != 0 {
                w.bits(u32::from(quantize_angle(e.rotation)), 8);
            }
            if three_d && e.fields & FIELD_HEIGHT != 0 {
                w.bits(zigzag(quantize_height(e.height, base_height)), wh);
            }
            if three_d && e.fields & FIELD_FLAGS != 0 {
                w.bits(u32::from(e.flags & 3), 2);
            }
        }
    }
    w.finish()
}

/// Décode un instantané à delta par champ. Les champs absents valent 0 dans
/// [`SnapshotEntity`] : c'est [`SnapshotEntity::fields`] qui dit lesquels sont valides.
///
/// # Errors
/// [`NetError::Decode`] : paquet tronqué, d'un autre type ou d'une autre dimension.
pub fn decode_delta(bytes: &[u8]) -> Result<Snapshot, NetError> {
    let err = |reason: String| NetError::Decode {
        what: "instantané à delta par champ",
        reason,
    };
    let dimension = match bytes {
        [
            KIND_SNAPSHOT_DELTA,
            d @ (SNAPSHOT_DIMENSION_2D | SNAPSHOT_DIMENSION_3D),
            ..,
        ] => *d,
        [KIND_SNAPSHOT_DELTA, d, ..] => {
            return Err(err(format!(
                "dimension {d} non gérée par ce client (attendu {SNAPSHOT_DIMENSION_2D} ou {SNAPSHOT_DIMENSION_3D})"
            )));
        }
        [kind, ..] => {
            return Err(err(format!(
                "type {kind} reçu, {KIND_SNAPSHOT_DELTA} attendu"
            )));
        }
        [] => return Err(err("paquet vide".into())),
    };
    let three_d = dimension == SNAPSHOT_DIMENSION_3D;
    let mut r = BitReader::new(bytes, 2, "instantané à delta par champ");
    let tick = r.bits(32)?;
    let ack_input = r.gamma()? - 1;
    let origin = Vec2::new(r.f32()?, r.f32()?);
    let mut own_fine = Vec3::ZERO;
    let own = if r.bool()? {
        let net_id = r.gamma()? - 1;
        let position = Vec2::new(r.f32()?, r.f32()?);
        let rotation = r.bits(16)? as f32 / 65536.0 * std::f32::consts::TAU;
        let (height, flags) = if three_d {
            (r.f32()?, r.bits(8)? as u8)
        } else {
            (0.0, 0)
        };
        if three_d && r.bool()? {
            own_fine = Vec3::new(r.f32()?, r.f32()?, r.f32()?);
        }
        Some(SnapshotEntity {
            net_id,
            position,
            rotation,
            height,
            flags,
            fields: dimension_fields(dimension),
        })
    } else {
        None
    };
    let control = if r.bool()? {
        let net_id = r.gamma()? - 1;
        let len = r.bits(16)? as usize;
        let mut data = Vec::with_capacity(len.min(CONTROL_STATE_MAX));
        for _ in 0..len {
            data.push(r.bits(8)? as u8);
        }
        Some(ControlState { net_id, data })
    } else {
        None
    };
    let base_height = own.map_or(0.0, |o| o.height);
    let count = r.gamma()? - 1;
    if count as usize > bytes.len() * 8 {
        return Err(err(format!(
            "{count} entités annoncées dans {} octets",
            bytes.len()
        )));
    }
    let mut entities = Vec::with_capacity(count as usize);
    if count > 0 {
        let cw = r.bits(5)?;
        let wh = if three_d { r.bits(5)? } else { 0 };
        if cw > 17 || wh > 22 {
            return Err(err(format!("largeurs {cw} / {wh} bits trop grandes")));
        }
        let mut prev: Option<u32> = None;
        for _ in 0..count {
            let net_id = match prev {
                None => r.gamma()? - 1,
                Some(p) => p.wrapping_add(r.gamma()?),
            };
            prev = Some(net_id);
            let mut fields = 0;
            if r.bool()? {
                fields |= FIELD_POSITION;
            }
            if r.bool()? {
                fields |= FIELD_ROTATION;
            }
            if three_d {
                if r.bool()? {
                    fields |= FIELD_HEIGHT;
                }
                if r.bool()? {
                    fields |= FIELD_FLAGS;
                }
            }
            let mut e = SnapshotEntity {
                net_id,
                position: Vec2::ZERO,
                rotation: 0.0,
                height: 0.0,
                flags: 0,
                fields,
            };
            if fields & FIELD_POSITION != 0 {
                let clamp = |v: i32| v.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
                let qx = clamp(unzigzag(r.bits(cw)?));
                let qy = clamp(unzigzag(r.bits(cw)?));
                e.position = Vec2::new(
                    dequantize_coord(qx, origin.x),
                    dequantize_coord(qy, origin.y),
                );
            }
            if fields & FIELD_ROTATION != 0 {
                e.rotation = dequantize_angle(r.bits(8)? as u8);
            }
            if fields & FIELD_HEIGHT != 0 {
                e.height = base_height + unzigzag(r.bits(wh)?) as f32 * POSITION_STEP;
            }
            if fields & FIELD_FLAGS != 0 {
                e.flags = r.bits(2)? as u8;
            }
            entities.push(e);
        }
    }
    Ok(Snapshot {
        dimension,
        tick,
        ack_input,
        origin,
        own,
        own_fine,
        entities,
        control,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{FLAG_AVATAR, FLAG_MOVING};

    fn entity(id: u32, fields: u8) -> SnapshotEntity {
        SnapshotEntity {
            net_id: id,
            position: Vec2::new(id as f32 * 0.37 - 20.0, 13.0 - id as f32 * 0.21),
            rotation: (id as f32 * 0.4).rem_euclid(6.0),
            height: 3.0 + (id % 7) as f32,
            flags: FLAG_AVATAR | if id.is_multiple_of(2) { FLAG_MOVING } else { 0 },
            fields,
        }
    }

    fn snapshot(dimension: u8, entities: Vec<SnapshotEntity>) -> Snapshot {
        Snapshot {
            dimension,
            tick: 12_345,
            ack_input: 77,
            origin: Vec2::new(25.0, -75.0),
            own: Some(SnapshotEntity {
                height: 2.5,
                flags: FLAG_AVATAR,
                ..entity(3, FIELDS_ALL)
            }),
            own_fine: Vec3::ZERO,
            entities,
            control: Some(ControlState {
                net_id: 900,
                data: vec![1, 2, 3, 250],
            }),
        }
    }

    #[test]
    fn round_trip_3d_with_partial_fields() {
        let ents: Vec<SnapshotEntity> = (10..60)
            .map(|i| {
                entity(
                    i,
                    [FIELDS_ALL, FIELD_FLAGS, FIELD_POSITION, FIELD_ROTATION][i as usize % 4],
                )
            })
            .collect();
        let s = snapshot(SNAPSHOT_DIMENSION_3D, ents.clone());
        let bytes = encode_delta(&s);
        let d = decode_delta(&bytes).unwrap();
        assert_eq!(d.tick, s.tick);
        assert_eq!(d.ack_input, s.ack_input);
        let (own, sent) = (d.own.unwrap(), s.own.unwrap());
        assert_eq!(
            (own.net_id, own.position, own.height, own.flags),
            (sent.net_id, sent.position, sent.height, sent.flags)
        );
        assert!((own.rotation - sent.rotation).abs() < 1e-3);
        assert_eq!(d.control, s.control);
        assert_eq!(d.entities.len(), ents.len());
        for (a, b) in ents.iter().zip(&d.entities) {
            assert_eq!(a.net_id, b.net_id);
            assert_eq!(a.fields, b.fields);
            if a.fields & FIELD_POSITION != 0 {
                assert!(
                    a.position.distance(b.position) <= POSITION_STEP,
                    "{a:?} {b:?}"
                );
            }
            if a.fields & FIELD_ROTATION != 0 {
                assert_eq!(quantize_angle(a.rotation), quantize_angle(b.rotation));
            }
            if a.fields & FIELD_HEIGHT != 0 {
                assert!((a.height - b.height).abs() <= POSITION_STEP);
            }
            if a.fields & FIELD_FLAGS != 0 {
                assert_eq!(a.flags, b.flags);
            }
        }
        // Coût prévu = coût réel.
        let mut sorted = ents.clone();
        sorted.sort_by_key(|e| e.net_id);
        let header = encode_delta(&snapshot(SNAPSHOT_DIMENSION_3D, Vec::new()));
        let predicted = entities_bits(&sorted, s.origin, 2.5, SNAPSHOT_DIMENSION_3D);
        assert!(bytes.len() <= header.len() + predicted.div_ceil(8) + 2);
    }

    #[test]
    fn round_trip_2d_and_smaller_than_phase_9() {
        let ents: Vec<SnapshotEntity> = (100..400).map(|i| entity(i, FIELDS_ALL)).collect();
        let mut s = snapshot(SNAPSHOT_DIMENSION_2D, ents);
        s.control = None;
        let d = decode_delta(&encode_delta(&s)).unwrap();
        assert!(
            d.entities
                .iter()
                .all(|e| e.fields == FIELD_POSITION | FIELD_ROTATION)
        );
        // Format phase 9 (type 3, 3D) contre delta 3D : écarts d'id, largeur minimale, hauteur
        // relative et champs inchangés : au moins 40 % de moins.
        let ents3: Vec<SnapshotEntity> = (100..400)
            .map(|i| {
                entity(
                    i,
                    if i % 3 == 0 {
                        FIELDS_ALL
                    } else {
                        FIELD_POSITION
                    },
                )
            })
            .collect();
        let s3 = snapshot(SNAPSHOT_DIMENSION_3D, ents3);
        let old = s3.encode().len();
        let new = encode_delta(&s3).len();
        println!("300 entités 3D : phase 9 {old} o, phase 100 {new} o");
        assert!(new * 10 < old * 6, "{new} vs {old}");
    }

    #[test]
    fn rejects_garbage() {
        assert!(decode_delta(&[]).is_err());
        assert!(decode_delta(&[KIND_SNAPSHOT_DELTA, 9]).is_err());
        assert!(decode_delta(&[4, 2, 0]).is_err());
        assert!(decode_delta(&[KIND_SNAPSHOT_DELTA, 3, 1, 2]).is_err());
    }
}
