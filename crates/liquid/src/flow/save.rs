//! Enregistrement d'une étendue qui coule : les carreaux mouillés, compressés, au bit près.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use glam::Vec3;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::field::FlowField;
use super::grid::{CELLS, Counts, Faces, FlowGrid};

/// Taille maximale d'un carreau enregistré : 5 grandeurs de 4 octets par case, plus 9 octets.
const TILE_BYTES: usize = CELLS * 20 + 9;
const LEVEL: i32 = 3;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    size: [u32; 2],
    cell: f32,
    origin: Vec3,
    filled: bool,
    last_dt: f32,
    /// Où en est la houle de chaque bord.
    #[serde(default)]
    swell: [[f32; 2]; 4],
    /// Versé, retiré, sorti, échangé, en unités de hauteur.
    counts: [i64; 4],
    /// Place prise par les corps plongés : case, unités de hauteur.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    taken: Vec<(u32, u32, i32)>,
    /// Carreaux mouillés : `zstd` puis base64.
    water: String,
}

fn pack(grid: &FlowGrid) -> Result<String, String> {
    let mut raw = Vec::new();
    for (tile, (depth, faces)) in grid.depth.iter().zip(&grid.faces).enumerate() {
        if faces.speed == 0.0 && depth.iter().all(|d| *d == 0) {
            continue;
        }
        raw.extend_from_slice(&(tile as u32).to_le_bytes());
        raw.push(u8::from(grid.hot[tile]));
        raw.extend_from_slice(&faces.calm.to_le_bytes());
        for ints in [depth, &faces.fx, &faces.fz] {
            ints.iter()
                .for_each(|v| raw.extend_from_slice(&v.to_le_bytes()));
        }
        for floats in [&faces.u, &faces.v] {
            floats
                .iter()
                .for_each(|v| raw.extend_from_slice(&v.to_le_bytes()));
        }
    }
    let packed = zstd::bulk::compress(&raw, LEVEL).map_err(|e| e.to_string())?;
    Ok(STANDARD.encode(packed))
}

fn unpack(grid: &mut FlowGrid, water: &str) -> Result<(), String> {
    let packed = STANDARD.decode(water).map_err(|e| e.to_string())?;
    let limit = grid.depth.len() * TILE_BYTES;
    let raw = zstd::bulk::decompress(&packed, limit).map_err(|e| e.to_string())?;
    if raw.len() % TILE_BYTES != 0 {
        return Err("carreau incomplet".to_owned());
    }
    for bytes in raw.as_chunks::<TILE_BYTES>().0 {
        let (head, cells) = bytes.split_at(9);
        let tile = u32::from_le_bytes([head[0], head[1], head[2], head[3]]) as usize;
        if tile >= grid.depth.len() {
            return Err(format!("carreau {tile} hors de la grille"));
        }
        grid.hot[tile] = head[4] != 0;
        let word = |at: usize| [0, 1, 2, 3].map(|b| cells[at * 4 + b]);
        let mut faces = Faces::still();
        faces.calm = f32::from_le_bytes([head[5], head[6], head[7], head[8]]);
        for c in 0..CELLS {
            // Un fichier abîmé ne doit ni créer de volume négatif, ni de vitesse infinie.
            grid.depth[tile][c] = i32::from_le_bytes(word(c)).clamp(0, 1 << 30);
            faces.fx[c] = i32::from_le_bytes(word(CELLS + c));
            faces.fz[c] = i32::from_le_bytes(word(2 * CELLS + c));
            let speed = |at: usize| {
                let v = f32::from_le_bytes(word(at));
                if v.is_finite() {
                    v.clamp(-1e4, 1e4)
                } else {
                    0.0
                }
            };
            faces.u[c] = speed(3 * CELLS + c);
            faces.v[c] = speed(4 * CELLS + c);
            faces.speed = faces.speed.max(faces.u[c].abs()).max(faces.v[c].abs());
        }
        grid.faces[tile] = faces;
    }
    Ok(())
}

impl Serialize for FlowField {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let c = self.grid().counts;
        Saved {
            size: self.grid().size(),
            cell: self.grid().cell(),
            origin: self.view.origin,
            filled: self.filled,
            last_dt: self.grid().last_dt,
            swell: self.grid().swell,
            counts: [c.added, c.removed, c.left, c.exchanged],
            taken: (self.grid().taken.iter())
                .map(|(&(x, z), &t)| (x, z, t))
                .collect(),
            water: pack(self.grid()).map_err(serde::ser::Error::custom)?,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for FlowField {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let saved = Saved::deserialize(deserializer)?;
        if !saved.origin.is_finite() {
            return Err(D::Error::custom("coin de l'étendue invalide"));
        }
        let mut grid = FlowGrid::new(saved.size, saved.cell).map_err(D::Error::custom)?;
        unpack(&mut grid, &saved.water)
            .map_err(|e| D::Error::custom(format!("eau enregistrée illisible : {e}")))?;
        if saved.last_dt.is_finite() && saved.last_dt > 0.0 {
            grid.last_dt = saved.last_dt;
        }
        grid.swell = (saved.swell).map(|s| s.map(|t| if t.is_finite() { t } else { 0.0 }));
        let [added, removed, left, exchanged] = saved.counts;
        grid.counts = Counts {
            added,
            removed,
            left,
            exchanged,
        };
        grid.taken = (saved.taken.into_iter())
            .filter(|(x, z, _)| *x < saved.size[0] && *z < saved.size[1])
            .map(|(x, z, t)| ((x, z), t))
            .collect();
        Ok(Self::restored(grid, saved.origin, saved.filled))
    }
}
