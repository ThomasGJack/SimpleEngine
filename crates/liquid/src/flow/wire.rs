//! Eau qui coule sur le réseau : carrés arrondis, écrits par différence puis compressés.

use se_terrain::{WEAR_SIDE, WearKey};

use super::sheet::{PATCH_SIDE, Patch, PatchKey, SUNK, VALUES, Wet};
use super::silt::MURK;

/// Sorte de trame de module (voir `se_net::NetServer::send_frame`).
pub(super) const FRAME_KIND: u8 = 161;
/// Pas des hauteurs au niveau le plus fin (m) ; double à chaque niveau.
const HEIGHT: f32 = 0.005;
/// Pas du sol (m) : il sert seulement à savoir si l'on est dessous.
const BED: f32 = 0.1;
/// Pas du courant (m/s).
const FLOW: f32 = 0.1;
const LEVEL: i32 = 3;

/// Carré arrondi, tel que le client le connaît.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Rounded {
    pub height: Vec<i32>,
    pub bed: Vec<i32>,
    pub flow: [Vec<i32>; 2],
    pub wet: Vec<u8>,
    pub murk: [u8; MURK],
}

fn step(level: u8) -> f32 {
    HEIGHT * f32::from(1_u16 << level.min(8))
}

impl Rounded {
    /// Carré inconnu : tout sec.
    pub fn empty() -> Self {
        Self {
            height: vec![0; VALUES],
            bed: vec![0; VALUES],
            flow: [vec![0; VALUES], vec![0; VALUES]],
            wet: vec![0; VALUES],
            murk: [0; MURK],
        }
    }

    pub fn of(patch: &Patch) -> Self {
        let step = step(patch.key.level);
        let round = |v: f32, by: f32| (v / by).round() as i32;
        let fastest = patch.flow.iter().map(|f| f[0].hypot(f[1]));
        // Dans une eau qui déferle, quelques centimètres ne se voient pas : des nombres plus
        // ronds pèsent deux fois moins.
        let coarse = match fastest.fold(0.0, f32::max) {
            v if v > 2.0 => 8,
            v if v > 0.5 => 4,
            v if v > 0.1 => 2,
            _ => 1,
        };
        let coarse = (coarse >> patch.key.level.min(3)).max(1);
        let rough = |v: f32, by: f32| round(v, by * coarse as f32) * coarse;
        let along = |axis: usize| {
            patch
                .flow
                .iter()
                .map(|f| rough(f[axis], FLOW).clamp(-120, 120))
                .collect()
        };
        Self {
            height: (patch.height.iter().zip(&patch.bed).zip(&patch.wet))
                .map(|((h, b), wet)| {
                    if *wet == Wet::Shore && (0.0..SUNK).contains(&(b - h)) {
                        // Sous le sol au bord d'un film : arrondi au plus près, il y remonterait.
                        let by = step * coarse as f32;
                        return (h / by).floor() as i32 * coarse;
                    }
                    rough(*h, step)
                })
                .collect(),
            bed: patch.bed.iter().map(|b| round(*b, BED)).collect(),
            flow: [along(0), along(1)],
            wet: patch.wet.iter().map(|w| *w as u8).collect(),
            // Un demi-doublement : l'œil n'en voit pas moins.
            murk: patch.murk.map(|m| if m < 8 { m.min(1) } else { m / 8 * 8 }),
        }
    }

    pub fn patch(&self, key: PatchKey) -> Patch {
        let step = step(key.level);
        Patch {
            key,
            height: self.height.iter().map(|h| *h as f32 * step).collect(),
            bed: self.bed.iter().map(|b| *b as f32 * BED).collect(),
            flow: (0..VALUES)
                .map(|i| [0, 1].map(|axis| self.flow[axis][i] as f32 * FLOW))
                .collect(),
            wet: self
                .wet
                .iter()
                .map(|w| match w {
                    2 => Wet::Wet,
                    1 => Wet::Shore,
                    _ => Wet::Dry,
                })
                .collect(),
            murk: self.murk,
        }
    }

    pub fn is_wet(&self) -> bool {
        self.wet.contains(&(Wet::Wet as u8))
    }

    /// Plus grand écart visible avec `other` (m).
    pub fn gap(&self, other: &Self, level: u8) -> f32 {
        let step = step(level);
        // Une eau qui se trouble ou s'éclaircit d'un doublement se voit.
        let clouded = (self.murk.iter().zip(&other.murk)).any(|(a, b)| a.abs_diff(*b) >= 16);
        (0..VALUES)
            .filter(|i| self.wet[*i] != 0 || other.wet[*i] != 0)
            .map(|i| {
                if self.wet[i] != other.wet[i] {
                    // L'eau qui arrive (ou s'en va) compte pour toute son épaisseur.
                    let deep = |r: &Self| {
                        let bottom = r.bed[i] as f32 * BED;
                        f32::from(r.wet[i] / 2) * (r.height[i] as f32 * step - bottom)
                    };
                    return deep(self).max(deep(other)).max(0.1);
                }
                let height = (self.height[i] - other.height[i]).abs() as f32 * step;
                let flow = |axis: usize| (self.flow[axis][i] - other.flow[axis][i]).abs() as f32;
                height.max(flow(0).max(flow(1)) * FLOW * 0.05)
            })
            .fold(if clouded { 2.0 * step } else { 0.0 }, f32::max)
    }
}

/// Écart au-delà duquel un carré est renvoyé (m).
pub(super) fn tolerance(level: u8) -> f32 {
    1.5 * step(level)
}

fn put(out: &mut Vec<u8>, value: i32) {
    let mut v = ((value << 1) ^ (value >> 31)) as u32;
    while v >= 0x80 {
        out.push(v as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn take(bytes: &mut &[u8]) -> Option<i32> {
    let mut v = 0_u32;
    for shift in (0..35).step_by(7) {
        let (first, rest) = bytes.split_first()?;
        *bytes = rest;
        v |= u32::from(first & 0x7f).checked_shl(shift)?;
        if first & 0x80 == 0 {
            return Some((v >> 1) as i32 ^ -((v & 1) as i32));
        }
    }
    None
}

/// Prévision d'une différence : celle du voisin de gauche, sinon du dessus.
fn guess(d: &[i32], i: usize) -> i32 {
    if !i.is_multiple_of(PATCH_SIDE) {
        d[i - 1]
    } else if i >= PATCH_SIDE {
        d[i - PATCH_SIDE]
    } else {
        0
    }
}

fn plane(out: &mut Vec<u8>, from: &[i32], to: &[i32], used: impl Fn(usize) -> bool, smooth: bool) {
    let mut d = [0_i32; VALUES];
    for i in 0..VALUES {
        let expected = guess(&d, i);
        if used(i) {
            d[i] = to[i].wrapping_sub(from[i]);
            let rest = if smooth {
                d[i].wrapping_sub(expected)
            } else {
                d[i]
            };
            put(out, rest);
        } else {
            d[i] = expected;
        }
    }
}

fn read_plane(
    bytes: &mut &[u8],
    from: &mut [i32],
    used: impl Fn(usize) -> bool,
    smooth: bool,
) -> Option<()> {
    let mut d = [0_i32; VALUES];
    for i in 0..VALUES {
        let expected = guess(&d, i);
        d[i] = if used(i) {
            let rest = take(bytes)?;
            let change = if smooth {
                rest.wrapping_add(expected)
            } else {
                rest
            };
            from[i] = from[i].wrapping_add(change);
            change
        } else {
            expected
        };
    }
    Some(())
}

/// Écrit `to` en ne disant que ce qui change depuis `from`.
pub(super) fn encode(from: &Rounded, to: &Rounded, fresh: bool) -> Vec<u8> {
    let pack = |smooth: bool| {
        let mut raw = Vec::with_capacity(VALUES * 4);
        raw.push(u8::from(smooth));
        raw.extend(from.wet.iter().zip(&to.wet).map(|(a, b)| a ^ b));
        raw.extend(from.murk.iter().zip(&to.murk).map(|(a, b)| a ^ b));
        let shown = |i: usize| to.wet[i] != 0;
        let wet = |i: usize| to.wet[i] == Wet::Wet as u8;
        plane(&mut raw, &from.height, &to.height, shown, smooth);
        plane(&mut raw, &from.bed, &to.bed, wet, smooth);
        for axis in 0..2 {
            plane(&mut raw, &from.flow[axis], &to.flow[axis], wet, smooth);
        }
        // Compresser une petite zone mémoire ne peut pas échouer ; vide, elle serait ignorée.
        zstd::bulk::compress(&raw, LEVEL).unwrap_or_default()
    };
    let smooth = pack(true);
    if fresh {
        return smooth;
    }
    let plain = pack(false);
    if plain.len() < smooth.len() {
        plain
    } else {
        smooth
    }
}

/// Applique une trame à ce que le client connaît déjà.
pub(super) fn decode(from: &Rounded, bytes: &[u8]) -> Option<Rounded> {
    let raw = zstd::bulk::decompress(bytes, VALUES * 24).ok()?;
    let (smooth, rest) = raw.split_first()?;
    let smooth = *smooth != 0;
    let (mask, mut rest) = rest.split_at_checked(VALUES)?;
    let mut out = from.clone();
    for (w, m) in out.wet.iter_mut().zip(mask) {
        *w = (*w ^ m).min(2);
    }
    let (clouds, after) = rest.split_at_checked(MURK)?;
    rest = after;
    for (known, change) in out.murk.iter_mut().zip(clouds) {
        *known ^= change;
    }
    let kinds = out.wet.clone();
    let shown = |i: usize| kinds[i] != 0;
    let wet = |i: usize| kinds[i] == Wet::Wet as u8;
    read_plane(&mut rest, &mut out.height, shown, smooth)?;
    read_plane(&mut rest, &mut out.bed, wet, smooth)?;
    for along in &mut out.flow {
        read_plane(&mut rest, along, wet, smooth)?;
    }
    Some(out)
}

/// Points d'un carreau d'usure.
const POINTS: usize = WEAR_SIDE * WEAR_SIDE;
/// Pas de l'usure du terrain (m).
const WORN: f32 = 0.01;

/// Usure arrondie d'un carreau de terrain.
pub(super) fn round_wear(rise: &[f32; POINTS]) -> Vec<i32> {
    rise.iter().map(|r| (r / WORN).round() as i32).collect()
}

pub(super) fn encode_wear(rounded: &[i32]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(POINTS * 2);
    for (i, value) in rounded.iter().enumerate() {
        put(&mut raw, value - wear_guess(rounded, i));
    }
    zstd::bulk::compress(&raw, LEVEL).unwrap_or_default()
}

/// `None` si la trame est abîmée.
pub(super) fn decode_wear(data: &[u8]) -> Option<[f32; POINTS]> {
    let raw = zstd::bulk::decompress(data, POINTS * 5).ok()?;
    let mut rest = &raw[..];
    let mut rounded = Vec::with_capacity(POINTS);
    for i in 0..POINTS {
        let value = take(&mut rest)?.wrapping_add(wear_guess(&rounded, i));
        rounded.push(value.clamp(-20_000, 20_000));
    }
    Some(std::array::from_fn(|i| rounded[i] as f32 * WORN))
}

/// Un sol usé ressemble au point d'avant.
fn wear_guess(known: &[i32], i: usize) -> i32 {
    if !i.is_multiple_of(WEAR_SIDE) {
        known[i - 1]
    } else if i >= WEAR_SIDE {
        known[i - WEAR_SIDE]
    } else {
        0
    }
}

/// Une nouvelle d'une trame.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum News {
    /// Entité d'eau (étendue, lac, cuve) apparue ou modifiée : JSON lisible.
    Body(Vec<u8>),
    /// Entité disparue.
    Gone(u16),
    /// Carré ; `fresh` : écrit sans rien supposer.
    Patch {
        body: u16,
        key: PatchKey,
        fresh: bool,
        data: Vec<u8>,
    },
    /// Usure d'un carreau de terrain, en entier.
    Ground {
        body: u16,
        key: WearKey,
        data: Vec<u8>,
    },
    /// Carré à ne plus montrer.
    Hide { body: u16, key: PatchKey },
}

fn put_key(out: &mut Vec<u8>, body: u16, key: PatchKey) {
    out.extend(body.to_le_bytes());
    out.push(key.level);
    out.extend(key.x.to_le_bytes());
    out.extend(key.z.to_le_bytes());
}

impl News {
    pub fn write(&self, out: &mut Vec<u8>) {
        let start = out.len();
        out.extend([0, 0]);
        match self {
            Self::Body(json) => {
                out.push(0);
                out.extend(json);
            }
            Self::Gone(body) => {
                out.push(1);
                out.extend(body.to_le_bytes());
            }
            Self::Patch {
                body,
                key,
                fresh,
                data,
            } => {
                out.push(if *fresh { 2 } else { 3 });
                put_key(out, *body, *key);
                out.extend(data);
            }
            Self::Ground { body, key, data } => {
                out.push(5);
                out.extend(body.to_le_bytes());
                key.iter().for_each(|k| out.extend(k.to_le_bytes()));
                out.extend(data);
            }
            Self::Hide { body, key } => {
                out.push(4);
                put_key(out, *body, *key);
            }
        }
        let size = u16::try_from(out.len() - start - 2).unwrap_or(u16::MAX);
        out[start..start + 2].copy_from_slice(&size.to_le_bytes());
    }

    /// Lit toutes les nouvelles d'une trame ; `None` si elle est abîmée.
    pub fn read_all(mut bytes: &[u8]) -> Option<Vec<Self>> {
        let mut out = Vec::new();
        while !bytes.is_empty() {
            let (size, rest) = bytes.split_first_chunk::<2>()?;
            let (one, rest) = rest.split_at_checked(usize::from(u16::from_le_bytes(*size)))?;
            bytes = rest;
            let (kind, content) = one.split_first()?;
            let keyed = || {
                let (head, data) = content.split_first_chunk::<7>()?;
                let [b0, b1, level, x0, x1, z0, z1] = *head;
                let key = PatchKey {
                    level,
                    x: u16::from_le_bytes([x0, x1]),
                    z: u16::from_le_bytes([z0, z1]),
                };
                (level <= 8).then_some((u16::from_le_bytes([b0, b1]), key, data.to_vec()))
            };
            out.push(match kind {
                0 => Self::Body(content.to_vec()),
                5 => {
                    let (head, data) = content.split_first_chunk::<10>()?;
                    let [b0, b1, x0, x1, x2, x3, z0, z1, z2, z3] = *head;
                    let key = [[x0, x1, x2, x3], [z0, z1, z2, z3]].map(i32::from_le_bytes);
                    // Un carreau à des milliers de kilomètres est une trame abîmée.
                    if key.iter().any(|k| k.unsigned_abs() > 1 << 20) {
                        return None;
                    }
                    Self::Ground {
                        body: u16::from_le_bytes([b0, b1]),
                        key,
                        data: data.to_vec(),
                    }
                }
                1 => Self::Gone(u16::from_le_bytes(*content.first_chunk::<2>()?)),
                2 | 3 => {
                    let (body, key, data) = keyed()?;
                    Self::Patch {
                        body,
                        key,
                        fresh: *kind == 2,
                        data,
                    }
                }
                4 => {
                    let (body, key, _) = keyed()?;
                    Self::Hide { body, key }
                }
                _ => return None,
            });
        }
        Some(out)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn wavy(t: f32) -> Rounded {
        let key = PatchKey {
            level: 0,
            x: 3,
            z: 5,
        };
        let at = |i: usize| ((i % 32) as f32, (i / 32) as f32);
        let height: Vec<f32> = (0..VALUES)
            .map(|i| 2.0 + 0.3 * (at(i).0 * 0.4 + at(i).1 * 0.1 - t).sin())
            .collect();
        Rounded::of(&Patch {
            key,
            bed: vec![-1.25; VALUES],
            flow: height.iter().map(|h| [*h - 1.0, 0.5]).collect(),
            murk: [(t * 400.0) as u8; MURK],
            wet: (0..VALUES)
                .map(|i| {
                    if at(i).0 < 20.0 + t {
                        Wet::Wet
                    } else {
                        Wet::Dry
                    }
                })
                .collect(),
            height,
        })
    }

    #[test]
    fn a_patch_survives_the_trip_and_small_changes_are_small() {
        let (a, b) = (wavy(0.0), wavy(0.2));
        let empty = Rounded::empty();
        let full = encode(&empty, &a, true);
        let got = decode(&empty, &full).unwrap();
        // Ce qui est sec ne voyage pas.
        assert_eq!(got.wet, a.wet);
        assert_eq!(got.gap(&a, 0), 0.0);
        let change = encode(&got, &b, false);
        let next = decode(&got, &change).unwrap();
        assert_eq!(next.gap(&b, 0), 0.0);
        println!("entier {} octets, différence {}", full.len(), change.len());
        assert!(full.len() < 1400 && change.len() < 700);
        assert!(decode(&empty, &full[..full.len() / 2]).is_none());
    }

    #[test]
    fn frames_are_read_back_and_damage_is_refused() {
        let key = PatchKey {
            level: 2,
            x: 300,
            z: 7,
        };
        let news = vec![
            News::Body(b"{}".to_vec()),
            News::Hide { body: 9, key },
            News::Patch {
                body: 9,
                key,
                fresh: true,
                data: vec![1, 2, 3],
            },
            News::Gone(4),
        ];
        let mut bytes = Vec::new();
        news.iter().for_each(|n| n.write(&mut bytes));
        assert_eq!(News::read_all(&bytes).unwrap(), news);
        assert!(News::read_all(&bytes[..bytes.len() - 1]).is_none());
    }
}
