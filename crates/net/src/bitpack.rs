//! Écriture / lecture **bit à bit** (phase 35) : les instantanés compacts n'utilisent que
//! les bits nécessaires (identifiants en codes gamma d'Elias, coordonnées sur la largeur
//! minimale de l'instantané, rotation omise quand elle est nulle).
//!
//! Contient aussi la quantification des rotations 3D en « smallest three » : un
//! quaternion unitaire tient en `2 + 3 × bits` bits (32 bits avec 10 bits par composante,
//! erreur < 0,1°), au lieu de 128 bits en `f32`.
//!
//! Les bits sont rangés du poids faible au poids fort dans chaque octet (petit-boutiste).

use glam::Quat;

use crate::NetError;

/// Écrivain de bits.
#[derive(Debug, Default, Clone)]
pub struct BitWriter {
    bytes: Vec<u8>,
    acc: u64,
    filled: u32,
}

impl BitWriter {
    /// Écrivain vide.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Écrivain qui reprend des octets déjà écrits (en-tête aligné).
    #[must_use]
    pub fn with_prefix(prefix: Vec<u8>) -> Self {
        Self {
            bytes: prefix,
            acc: 0,
            filled: 0,
        }
    }

    /// Écrit les `count` bits de poids faible de `value` (`count` ≤ 32).
    pub fn bits(&mut self, value: u32, count: u32) {
        debug_assert!(count <= 32);
        if count == 0 {
            return;
        }
        let masked = u64::from(value) & ((1u64 << count) - 1);
        self.acc |= masked << self.filled;
        self.filled += count;
        while self.filled >= 8 {
            self.bytes.push(self.acc as u8);
            self.acc >>= 8;
            self.filled -= 8;
        }
    }

    /// Écrit un booléen (1 bit).
    pub fn bool(&mut self, value: bool) {
        self.bits(u32::from(value), 1);
    }

    /// Écrit un `f32` tel quel (32 bits).
    pub fn f32(&mut self, value: f32) {
        self.bits(value.to_bits(), 32);
    }

    /// Code gamma d'Elias de `value` (≥ 1) : `2 × ⌊log2 v⌋ + 1` bits. Petites valeurs
    /// très courtes (1 → 1 bit, 2-3 → 3 bits, 4-7 → 5 bits…). `0` est écrit comme `1`.
    pub fn gamma(&mut self, value: u32) {
        let value = value.max(1);
        let len = 32 - value.leading_zeros(); // nombre de bits significatifs
        self.bits(0, len - 1); // préfixe de zéros
        // Bits de `value` du poids fort au poids faible (le premier vaut toujours 1).
        for i in (0..len).rev() {
            self.bits((value >> i) & 1, 1);
        }
    }

    /// Bits écrits jusqu'ici.
    #[must_use]
    pub fn bit_len(&self) -> usize {
        self.bytes.len() * 8 + self.filled as usize
    }

    /// Termine (dernier octet complété par des zéros).
    #[must_use]
    pub fn finish(mut self) -> Vec<u8> {
        if self.filled > 0 {
            self.bytes.push(self.acc as u8);
        }
        self.bytes
    }
}

/// Lecteur de bits, avec erreurs « message tronqué ».
#[derive(Debug, Clone)]
pub struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    what: &'static str,
}

impl<'a> BitReader<'a> {
    /// Lit `data` à partir de l'octet `start`.
    #[must_use]
    pub fn new(data: &'a [u8], start: usize, what: &'static str) -> Self {
        Self {
            data,
            pos: start * 8,
            what,
        }
    }

    fn truncated(&self) -> NetError {
        NetError::Decode {
            what: self.what,
            reason: format!(
                "message tronqué : bit {} demandé, {} bits disponibles",
                self.pos + 1,
                self.data.len() * 8
            ),
        }
    }

    /// Lit `count` bits (≤ 32).
    ///
    /// # Errors
    /// [`NetError::Decode`] si le message est trop court.
    pub fn bits(&mut self, count: u32) -> Result<u32, NetError> {
        debug_assert!(count <= 32);
        if self.pos + count as usize > self.data.len() * 8 {
            return Err(self.truncated());
        }
        let mut value = 0u64;
        let mut got = 0u32;
        while got < count {
            let byte = self.data[self.pos / 8];
            let offset = (self.pos % 8) as u32;
            let take = (8 - offset).min(count - got);
            let chunk = (u64::from(byte) >> offset) & ((1u64 << take) - 1);
            value |= chunk << got;
            got += take;
            self.pos += take as usize;
        }
        Ok(value as u32)
    }

    /// Lit un booléen.
    ///
    /// # Errors
    /// Message trop court.
    pub fn bool(&mut self) -> Result<bool, NetError> {
        Ok(self.bits(1)? == 1)
    }

    /// Lit un `f32`.
    ///
    /// # Errors
    /// Message trop court.
    pub fn f32(&mut self) -> Result<f32, NetError> {
        Ok(f32::from_bits(self.bits(32)?))
    }

    /// Lit un code gamma d'Elias.
    ///
    /// # Errors
    /// Message trop court ou code de plus de 32 bits.
    pub fn gamma(&mut self) -> Result<u32, NetError> {
        let mut zeros = 0u32;
        while !self.bool()? {
            zeros += 1;
            if zeros >= 32 {
                return Err(NetError::Decode {
                    what: self.what,
                    reason: "code gamma de plus de 32 bits".into(),
                });
            }
        }
        let mut value = 1u32;
        for _ in 0..zeros {
            value = (value << 1) | self.bits(1)?;
        }
        Ok(value)
    }
}

/// Entier signé → non signé, les petites valeurs absolues restant petites
/// (0, -1, 1, -2… → 0, 1, 2, 3…).
#[must_use]
pub fn zigzag(v: i32) -> u32 {
    ((v << 1) ^ (v >> 31)) as u32
}

/// Inverse de [`zigzag`].
#[must_use]
pub fn unzigzag(v: u32) -> i32 {
    ((v >> 1) as i32) ^ -((v & 1) as i32)
}

/// Bits nécessaires pour écrire `v` (0 → 0).
#[must_use]
pub fn bits_needed(v: u32) -> u32 {
    32 - v.leading_zeros()
}

/// Longueur en bits du code gamma de `v` (≥ 1).
#[must_use]
pub fn gamma_len(v: u32) -> u32 {
    2 * bits_needed(v.max(1)) - 1
}

/// Bits par composante de la rotation 3D par défaut (32 bits au total, erreur < 0,1°).
pub const QUAT_COMPONENT_BITS: u32 = 10;

const QUAT_RANGE: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// Écrit un quaternion unitaire en « smallest three » : indice de la plus grande
/// composante (2 bits) puis les trois autres sur `bits` bits chacune, dans
/// [-1/√2, 1/√2]. Le signe est choisi pour que la composante omise soit positive
/// (q et -q sont la même rotation).
pub fn write_quat(w: &mut BitWriter, q: Quat, bits: u32) {
    let q = q.normalize();
    let c = q.to_array();
    let mut largest = 0;
    for i in 1..4 {
        if c[i].abs() > c[largest].abs() {
            largest = i;
        }
    }
    let sign = if c[largest] < 0.0 { -1.0 } else { 1.0 };
    let max = ((1u32 << bits) - 1) as f32;
    w.bits(largest as u32, 2);
    for (i, v) in c.iter().enumerate() {
        if i == largest {
            continue;
        }
        let unit = ((v * sign + QUAT_RANGE) / (2.0 * QUAT_RANGE)).clamp(0.0, 1.0);
        w.bits((unit * max).round() as u32, bits);
    }
}

/// Lit un quaternion écrit par [`write_quat`].
///
/// # Errors
/// Message trop court.
pub fn read_quat(r: &mut BitReader<'_>, bits: u32) -> Result<Quat, NetError> {
    let largest = r.bits(2)? as usize;
    let max = ((1u32 << bits) - 1) as f32;
    let mut c = [0.0f32; 4];
    let mut sum = 0.0;
    for (i, slot) in c.iter_mut().enumerate() {
        if i == largest {
            continue;
        }
        let v = r.bits(bits)? as f32 / max * 2.0 * QUAT_RANGE - QUAT_RANGE;
        *slot = v;
        sum += v * v;
    }
    c[largest] = (1.0 - sum).max(0.0).sqrt();
    Ok(Quat::from_array(c).normalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bits_round_trip() {
        let mut w = BitWriter::with_prefix(vec![0xAB]);
        w.bits(5, 3);
        w.bool(true);
        w.bits(0xDEAD_BEEF, 32);
        w.f32(-1.25);
        for v in [1, 2, 3, 7, 8, 1000, u32::MAX] {
            w.gamma(v);
        }
        w.bits(zigzag(-300), 10);
        let bits = w.bit_len();
        let bytes = w.finish();
        assert_eq!(bytes.len(), bits.div_ceil(8));
        assert_eq!(bytes[0], 0xAB);
        let mut r = BitReader::new(&bytes, 1, "test");
        assert_eq!(r.bits(3).unwrap(), 5);
        assert!(r.bool().unwrap());
        assert_eq!(r.bits(32).unwrap(), 0xDEAD_BEEF);
        assert_eq!(r.f32().unwrap(), -1.25);
        for v in [1, 2, 3, 7, 8, 1000, u32::MAX] {
            assert_eq!(r.gamma().unwrap(), v);
        }
        assert_eq!(unzigzag(r.bits(10).unwrap()), -300);
        let err = r.bits(32).unwrap_err().to_string();
        assert!(err.contains("tronqué"), "{err}");
    }

    #[test]
    fn gamma_is_short_for_small_values() {
        assert_eq!(gamma_len(1), 1);
        assert_eq!(gamma_len(3), 3);
        assert_eq!(gamma_len(16), 9);
        for v in [0, 1, -1, 5, -5, i16::MAX as i32, i16::MIN as i32] {
            assert_eq!(unzigzag(zigzag(v)), v);
        }
        assert_eq!(bits_needed(zigzag(-1)), 1);
    }

    #[test]
    fn smallest_three_is_accurate() {
        let rotations = [
            Quat::IDENTITY,
            Quat::from_rotation_y(1.0),
            Quat::from_euler(glam::EulerRot::YXZ, 2.5, -0.7, 0.3),
            Quat::from_xyzw(-0.5, -0.5, -0.5, -0.5),
        ];
        for q in rotations {
            let mut w = BitWriter::new();
            write_quat(&mut w, q, QUAT_COMPONENT_BITS);
            assert_eq!(w.bit_len(), 32);
            let bytes = w.finish();
            let back = read_quat(&mut BitReader::new(&bytes, 0, "q"), QUAT_COMPONENT_BITS).unwrap();
            let angle = q.angle_between(back).to_degrees();
            assert!(angle < 0.2, "{q:?} → {back:?} : {angle}°");
        }
    }
}
