//! Trames des morceaux et des corps mous : écriture, lecture et trajectoire prévue. Le serveur
//! et les clients calculent la même prévision, donc le serveur sait à tout moment ce que
//! chaque client affiche et n'envoie que ce qui s'en écarte.

use glam::{Quat, Vec3};

/// Sorte des trames de ce module (voir `NetServer::send_frame`).
pub const FRAME_KIND: u8 = 119;

const SHARDS: u8 = 1;
const SOFT: u8 = 2;
/// Pas des positions (m) : ±128 m autour de l'objet.
const PLACE_STEP: f32 = 1.0 / 256.0;
/// Pas des vitesses (m/s).
const SPEED_STEP: f32 = 1.0 / 256.0;
/// Pas des rotations (rad/s).
const SPIN_STEP: f32 = 0.25;
/// Octets de l'en-tête d'une trame de morceaux.
pub const HEAD: usize = 27;
/// Octets d'un morceau au repos.
pub const RESTING: usize = 12;
/// Octets d'un morceau en mouvement.
pub const FLYING: usize = 23;
/// Octets d'un morceau retiré ou remis en place.
pub const MARK: usize = 3;
/// Frottement prévu d'un morceau qui glisse : celui des maçonneries sur un sol dur.
const SLIDING: f32 = 0.6;
/// Points d'un corps mou au plus.
const MAX_POINTS: usize = 4096;

/// Trajectoire d'un morceau depuis son dernier envoi.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Flight {
    /// Départ (m).
    pub place: Vec3,
    /// Orientation au départ.
    pub turn: Quat,
    /// Vitesse (m/s).
    pub velocity: Vec3,
    /// Rotation (rad/s).
    pub spin: Vec3,
    /// Hauteur où il se pose (m).
    pub floor: f32,
    /// Il glisse, roule ou flotte : pas de chute.
    pub coasting: bool,
    /// Freinage de l'air (1/m, voir `Shard::drag`). Il ne voyage pas : chacun le tire de la
    /// découpe.
    pub drag: f32,
}

impl Flight {
    /// Place et orientation au bout de `t` secondes : chute libre, puis glissade freinée par le
    /// frottement une fois au sol.
    #[must_use]
    pub fn at(&self, t: f32, gravity: f32) -> (Vec3, Quat) {
        let g = if self.coasting { 0.0 } else { gravity };
        let t = t.max(0.0);
        let mut air = t;
        // Hauteur qui reste avant l'appui : la chute s'arrête là.
        let drop = (self.place.y - self.floor).max(0.0);
        let vy = self.velocity.y;
        if self.place.y + vy * t - 0.5 * g * t * t < self.floor {
            let fall = if g > 0.0 {
                (vy + (vy * vy + 2.0 * g * drop).sqrt()) / g
            } else if vy < 0.0 {
                drop / -vy
            } else {
                0.0
            };
            air = t.min(fall.max(0.0));
        }
        let along = Vec3::new(self.velocity.x, 0.0, self.velocity.z);
        let free = if self.coasting { 0.0 } else { air };
        let brake = SLIDING * gravity;
        let start = along.length();
        // Dans l'air, `dv/dt = −k v²` : le chemin est `ln(1 + k v t) / k`.
        let slowed = 1.0 + self.drag * start * free;
        let flown = if slowed > 1.0 + 1e-4 {
            slowed.ln() / (self.drag * start)
        } else {
            free
        };
        let speed = start / slowed;
        let slide = (t - free).min(speed / brake.max(f32::MIN_POSITIVE));
        let slid = speed * slide - 0.5 * brake * slide * slide;
        let run = flown + slid / start.max(f32::MIN_POSITIVE);
        let place = self.place + along * run + Vec3::Y * (vy * air - 0.5 * g * air * air);
        (
            place,
            (Quat::from_scaled_axis(self.spin * air) * self.turn).normalize(),
        )
    }
}

/// Ce qu'une trame dit d'un morceau.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ShardNews {
    /// Remis en place (annulation, réparation).
    Held,
    /// Retiré par le budget.
    Gone,
    /// Immobile.
    Resting(Vec3, Quat),
    /// En mouvement.
    Flying(Flight),
}

/// Trame de morceaux.
#[derive(Debug, Clone, PartialEq)]
pub struct ShardFrame {
    /// Objet brisé.
    pub net_id: u32,
    /// Tick du serveur.
    pub tick: u32,
    /// Cassure visée : une trame d'une cassure passée est ignorée.
    pub epoch: u16,
    /// Pesanteur (m/s², vers le bas).
    pub gravity: f32,
    /// Centre des positions.
    pub center: Vec3,
    /// Morceaux.
    pub news: Vec<(u16, ShardNews)>,
}

/// Trame d'un corps mou : tous les points de sa peau.
#[derive(Debug, Clone, PartialEq)]
pub struct SoftFrame {
    /// Corps mou.
    pub net_id: u32,
    /// Tick du serveur.
    pub tick: u32,
    /// Pesanteur subie par la prévision (0 : posé, au repos ou dans l'eau).
    pub gravity: f32,
    /// Vitesse d'ensemble (m/s).
    pub velocity: Vec3,
    /// Points de la peau (monde).
    pub points: Vec<Vec3>,
}

/// Trame lue.
#[derive(Debug, Clone, PartialEq)]
pub enum Frame {
    /// Morceaux.
    Shards(ShardFrame),
    /// Corps mou.
    Soft(SoftFrame),
}

fn cut(v: f32, step: f32) -> i16 {
    (v / step).round().clamp(-32_767.0, 32_767.0) as i16
}

/// Valeurs telles que le client les lira.
#[must_use]
pub fn rounded(news: ShardNews, center: Vec3) -> ShardNews {
    let mut bytes = Vec::with_capacity(FLYING);
    write_news(&mut bytes, 0, &news, center);
    Reader(&bytes)
        .news(center)
        .map_or(ShardNews::Gone, |(_, n)| n)
}

fn write_vec(out: &mut Vec<u8>, v: Vec3, step: f32) {
    for c in v.to_array() {
        out.extend(cut(c, step).to_le_bytes());
    }
}

/// Quaternion en 32 bits : la plus grande composante se déduit des trois autres.
fn write_quat(out: &mut Vec<u8>, q: Quat) {
    let c = q.to_array();
    let big = (0..4).fold(0, |b, i| if c[i].abs() > c[b].abs() { i } else { b });
    let sign = if c[big] < 0.0 { -1.0 } else { 1.0 };
    let mut bits = big as u32;
    for (i, v) in c.iter().enumerate() {
        if i != big {
            let unit = v * sign * std::f32::consts::SQRT_2;
            bits = (bits << 10) | ((unit.clamp(-1.0, 1.0) * 511.0).round() as i32 + 511) as u32;
        }
    }
    out.extend(bits.to_le_bytes());
}

fn write_news(out: &mut Vec<u8>, shard: u16, news: &ShardNews, center: Vec3) {
    let kind: u16 = match news {
        ShardNews::Resting(..) => 0,
        ShardNews::Flying(f) if f.coasting => 2,
        ShardNews::Flying(_) => 1,
        ShardNews::Gone | ShardNews::Held => 3,
    };
    out.extend((shard | (kind << 14)).to_le_bytes());
    match news {
        ShardNews::Gone => out.push(0),
        ShardNews::Held => out.push(1),
        ShardNews::Resting(p, q) => {
            write_vec(out, *p - center, PLACE_STEP);
            write_quat(out, *q);
        }
        ShardNews::Flying(f) => {
            write_vec(out, f.place - center, PLACE_STEP);
            write_quat(out, f.turn);
            write_vec(out, f.velocity, SPEED_STEP);
            for c in f.spin.to_array() {
                out.push((c / SPIN_STEP).round().clamp(-127.0, 127.0) as i8 as u8);
            }
            out.extend(cut(f.floor - center.y, PLACE_STEP).to_le_bytes());
        }
    }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (head, rest) = self.0.split_first_chunk::<N>()?;
        self.0 = rest;
        Some(*head)
    }

    fn float(&mut self) -> Option<f32> {
        let v = f32::from_le_bytes(self.take()?);
        v.is_finite().then_some(v)
    }

    fn floats(&mut self) -> Option<Vec3> {
        Some(Vec3::new(self.float()?, self.float()?, self.float()?))
    }

    fn vec(&mut self, step: f32) -> Option<Vec3> {
        let mut c = || Some(f32::from(i16::from_le_bytes(self.take()?)) * step);
        Some(Vec3::new(c()?, c()?, c()?))
    }

    fn quat(&mut self) -> Option<Quat> {
        let bits = u32::from_le_bytes(self.take()?);
        let big = (bits >> 30) as usize;
        let mut c = [0.0_f32; 4];
        let mut shift = 20;
        let mut rest = 1.0;
        for (i, v) in c.iter_mut().enumerate() {
            if i != big {
                let unit = ((bits >> shift) & 1023) as f32 - 511.0;
                *v = unit / 511.0 / std::f32::consts::SQRT_2;
                rest -= *v * *v;
                shift -= 10;
            }
        }
        c[big] = rest.max(0.0).sqrt();
        Some(Quat::from_array(c).normalize())
    }

    fn news(&mut self, center: Vec3) -> Option<(u16, ShardNews)> {
        let head = u16::from_le_bytes(self.take()?);
        let news = match head >> 14 {
            0 => ShardNews::Resting(center + self.vec(PLACE_STEP)?, self.quat()?),
            3 => match self.take::<1>()? {
                [0] => ShardNews::Gone,
                _ => ShardNews::Held,
            },
            kind => ShardNews::Flying(Flight {
                place: center + self.vec(PLACE_STEP)?,
                turn: self.quat()?,
                velocity: self.vec(SPEED_STEP)?,
                spin: Vec3::from_array(self.take::<3>()?.map(|b| f32::from(b as i8) * SPIN_STEP)),
                floor: center.y + f32::from(i16::from_le_bytes(self.take()?)) * PLACE_STEP,
                coasting: kind == 2,
                drag: 0.0,
            }),
        };
        Some((head & 0x3fff, news))
    }
}

impl ShardFrame {
    /// Octets de la trame.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(HEAD + self.news.len() * FLYING);
        out.push(SHARDS);
        out.extend(self.net_id.to_le_bytes());
        out.extend(self.tick.to_le_bytes());
        out.extend(self.epoch.to_le_bytes());
        out.extend(self.gravity.to_le_bytes());
        for c in self.center.to_array() {
            out.extend(c.to_le_bytes());
        }
        for (shard, news) in &self.news {
            write_news(&mut out, *shard, news, self.center);
        }
        out
    }
}

impl SoftFrame {
    /// Taille d'une trame de `points` points.
    #[must_use]
    pub fn size(points: usize) -> usize {
        35 + 4 * points
    }

    /// Octets de la trame.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let (lo, hi) = self
            .points
            .iter()
            .fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
        let center = (lo + hi) * 0.5;
        let reach = ((hi - lo) * 0.5).max_element().max(1e-4);
        let mut out = Vec::with_capacity(Self::size(self.points.len()));
        out.push(SOFT);
        out.extend(self.net_id.to_le_bytes());
        out.extend(self.tick.to_le_bytes());
        out.extend(self.gravity.to_le_bytes());
        for c in center.to_array() {
            out.extend(c.to_le_bytes());
        }
        out.extend(reach.to_le_bytes());
        write_vec(&mut out, self.velocity, SPEED_STEP);
        for p in &self.points {
            let u = (*p - center) / reach;
            let cut = |v: f32, max: f32| ((v.clamp(-1.0, 1.0) * max).round() + max) as u32;
            let bits = cut(u.x, 1023.0) << 21 | cut(u.y, 511.0) << 11 | cut(u.z, 1023.0);
            out.extend(bits.to_le_bytes());
        }
        out
    }
}

impl Frame {
    /// Lit une trame ; `None` si elle est abîmée.
    #[must_use]
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let mut r = Reader(bytes);
        let [kind] = r.take()?;
        let net_id = u32::from_le_bytes(r.take()?);
        let tick = u32::from_le_bytes(r.take()?);
        match kind {
            SHARDS => {
                let epoch = u16::from_le_bytes(r.take()?);
                let gravity = r.float()?;
                let center = r.floats()?;
                let mut news = Vec::new();
                while !r.0.is_empty() {
                    news.push(r.news(center)?);
                }
                Some(Self::Shards(ShardFrame {
                    net_id,
                    tick,
                    epoch,
                    gravity,
                    center,
                    news,
                }))
            }
            SOFT => {
                let gravity = r.float()?;
                let center = r.floats()?;
                let reach = r.float()?;
                let velocity = r.vec(SPEED_STEP)?;
                if r.0.len() % 4 != 0 || r.0.len() / 4 > MAX_POINTS {
                    return None;
                }
                let mut points = Vec::with_capacity(r.0.len() / 4);
                while !r.0.is_empty() {
                    let bits = u32::from_le_bytes(r.take()?);
                    let part = |shift: u32, max: u32| {
                        ((bits >> shift) & (2 * max + 1)) as f32 / max as f32 - 1.0
                    };
                    let u = Vec3::new(part(21, 1023), part(11, 511), part(0, 1023));
                    points.push(center + u * reach);
                }
                Some(Self::Soft(SoftFrame {
                    net_id,
                    tick,
                    gravity,
                    velocity,
                    points,
                }))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_survive_the_trip() {
        let flight = Flight {
            place: Vec3::new(3.2, 1.7, -8.4),
            turn: Quat::from_euler(glam::EulerRot::YXZ, 0.4, -1.2, 2.8),
            velocity: Vec3::new(-4.0, 6.5, 0.3),
            spin: Vec3::new(2.0, -7.0, 0.5),
            floor: 0.02,
            coasting: false,
            drag: 0.0,
        };
        let frame = ShardFrame {
            net_id: 77,
            tick: 1234,
            epoch: 9,
            gravity: 9.81,
            center: Vec3::new(100.0, 1.0, -50.0),
            news: vec![
                (0, ShardNews::Gone),
                (3, ShardNews::Held),
                (
                    199,
                    ShardNews::Resting(flight.place + Vec3::X * 100.0, flight.turn),
                ),
                (
                    999,
                    ShardNews::Flying(Flight {
                        place: flight.place + Vec3::X * 100.0,
                        ..flight
                    }),
                ),
            ],
        };
        let bytes = frame.encode();
        assert_eq!(bytes.len(), HEAD + 2 * MARK + RESTING + FLYING);
        let Some(Frame::Shards(back)) = Frame::decode(&bytes) else {
            panic!("illisible");
        };
        assert_eq!((back.net_id, back.tick, back.epoch), (77, 1234, 9));
        assert_eq!(back.news[..2], frame.news[..2]);
        for ((i, a), (j, b)) in frame.news.iter().zip(&back.news).skip(2) {
            assert_eq!(i, j);
            let pose = |n: &ShardNews| match n {
                ShardNews::Resting(p, q) => (*p, *q),
                ShardNews::Flying(f) => (f.place, f.turn),
                _ => panic!("sorte perdue"),
            };
            let ((p, q), (r, s)) = (pose(a), pose(b));
            assert!(p.distance(r) < 0.004, "{p} contre {r}");
            assert!(q.dot(s).abs() > 0.99999, "{q} contre {s}");
        }
        // Une trame coupée n'importe où est refusée ou lue sans panique.
        for n in 0..bytes.len() {
            let _ = Frame::decode(&bytes[..n]);
        }

        let soft = SoftFrame {
            net_id: 5,
            tick: 6,
            gravity: 9.81,
            velocity: Vec3::new(1.0, -2.0, 0.5),
            points: (0..98)
                .map(|i| Vec3::new(i as f32 * 0.01, (i % 7) as f32 * 0.1, 12.0))
                .collect(),
        };
        let bytes = soft.encode();
        assert_eq!(bytes.len(), SoftFrame::size(98));
        let Some(Frame::Soft(back)) = Frame::decode(&bytes) else {
            panic!("illisible");
        };
        for (a, b) in soft.points.iter().zip(&back.points) {
            assert!(a.distance(*b) < 0.002, "{a} contre {b}");
        }
    }

    #[test]
    fn a_predicted_shard_falls_then_stays_on_the_ground() {
        let f = Flight {
            place: Vec3::new(0.0, 5.0, 0.0),
            turn: Quat::IDENTITY,
            velocity: Vec3::new(2.0, 0.0, 0.0),
            spin: Vec3::ZERO,
            floor: 0.1,
            coasting: false,
            drag: 0.0,
        };
        let land = (2.0_f32 * 4.9 / 9.81).sqrt();
        let (p, _) = f.at(0.5, 9.81);
        assert!((p.y - (5.0 - 0.5 * 9.81 * 0.25)).abs() < 1e-4);
        // Au sol, il glisse encore v² / (2·µ·g), puis ne bouge plus.
        let slide = 2.0_f32.powi(2) / (2.0 * SLIDING * 9.81);
        for t in [land + 0.4, 10.0] {
            let (p, _) = f.at(t, 9.81);
            assert!(
                (p.y - 0.1).abs() < 1e-3 && (p.x - 2.0 * land - slide).abs() < 1e-3,
                "{p}"
            );
        }
        let (p, _) = f.at(land + 0.05, 9.81);
        assert!(p.x > 2.0 * land && p.x < 2.0 * land + slide);
        // Sans élan de côté, sous son appui dès le départ : il ne bouge pas.
        let low = Flight {
            place: Vec3::ZERO,
            velocity: Vec3::ZERO,
            ..f
        };
        assert!(low.at(1.0, 9.81).0.length() < 1e-3);
    }
}
