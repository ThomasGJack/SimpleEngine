//! Pose d'une bête : corps porté par ses appuis, dos, cou, oreilles et queue vivants, pattes
//! posées sur leurs sabots.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use glam::{DVec3, Mat4, Quat, Vec3};

use super::bones::bone;
use super::{BeastState, LegBones};

/// Part de sa longueur qu'une patte tendue peut atteindre.
const STRETCH: f32 = 0.999;
/// Étirement le plus grand d'un cou qui broute.
const NECK_STRETCH: f32 = 1.3;

/// Hasard lisse entre −1 et 1, propre à chaque bête.
fn drift(t: f32) -> f32 {
    ((t * 0.73).sin() + (t * 1.91 + 1.3).sin() + (t * 0.31 + 4.0).sin()) / 3.0
}

/// Petite secousse de temps en temps (0 le plus souvent) : une oreille qui chasse une mouche.
fn flick(t: f32, every: f32) -> f32 {
    let turn = (t / every).floor();
    let start = (turn * 12.9898).sin().abs() * 0.8 * every;
    let x = (t - turn * every - start) / 0.28;
    if (0.0..1.0).contains(&x) {
        (x * TAU).sin()
    } else {
        0.0
    }
}

fn mix(a: f32, b: f32, w: f32) -> f32 {
    a + (b - a) * w
}

impl BeastState {
    /// Matrices des os dans le monde, vues de `origin`.
    #[must_use]
    pub fn pose(&self, origin: DVec3) -> Vec<Mat4> {
        let bones = &self.bones;
        let shape = &bones.shape;
        let (s, hip) = (self.now.scale, self.hip());
        let wave = self.phase * TAU;
        let (gallop, trot) = (self.gallop, self.trot);
        // Balancement : deux fois par foulée au pas et au trot, une fois au galop. Il ne fait
        // que baisser le corps : les appuis restent à portée.
        let bob = hip
            * (0.018 * trot * ((2.0 * wave + 0.6).cos() - 1.0)
                + 0.030 * gallop * ((wave - 2.4).cos() - 1.0));
        let rock = 0.075 * gallop * (wave + 0.9).sin();
        let yaw = Quat::from_rotation_y(self.now.yaw);
        let lean = (0.06 * self.turn_lean()).clamp(-0.25, 0.25);
        let body = yaw
            * Quat::from_rotation_x(self.pitch * (1.0 - self.leap) + rock + self.leap_pitch())
            * Quat::from_rotation_z(lean);
        let breath = 0.004 * hip * (self.clock * 1.7).sin();
        let feet = (self.now.at - origin).as_vec3();
        let centre = feet + Vec3::Y * (shape.back() * s + self.rise + bob + breath);

        let mut out = vec![Mat4::IDENTITY; bones.at.len()];
        let mut set = |i: usize, at: Vec3, turn: Quat| {
            out[i] = Mat4::from_scale_rotation_translation(Vec3::splat(s), turn, at);
        };
        // Dos : rassemblé quand les arrières se posent, étendu à la poussée.
        let flex = shape.spine * (gallop * (wave - 0.5).cos() - 0.7 * self.leap);
        let graze = self.graze;
        let place = |from: usize, to: usize, at: Vec3, turn: Quat| {
            at + turn * (bones.at[to] - bones.at[from]) * s
        };
        let chest_turn = body * Quat::from_rotation_x(-flex - 0.05 * graze);
        let sway = 0.05 * (1.0 - gallop) * (wave + 0.4).sin() * f32::from(self.speed() > 0.05);
        let pelvis_turn = body * Quat::from_rotation_x(flex) * Quat::from_rotation_z(sway);
        let hip_of = |leg: &LegBones, centre: Vec3| {
            let (at, turn) = match leg.holder {
                bone::CHEST => (place(bone::BODY, bone::CHEST, centre, body), chest_turn),
                bone::PELVIS => (place(bone::BODY, bone::PELVIS, centre, body), pelvis_turn),
                _ => (centre, body),
            };
            at + turn * (leg.joints[0] - bones.at[leg.holder]) * s
        };
        // Le corps descend de ce qu'il faut pour qu'aucun appui ne soit hors de portée : c'est
        // ce qui garde les sabots à leur place.
        let mut drop = 0.0f32;
        for (i, leg) in bones.legs.iter().enumerate() {
            let long = STRETCH * leg.length() * s;
            let need = |foot: DVec3| {
                let gap = hip_of(leg, centre) - (foot - origin).as_vec3();
                let away = gap.with_y(0.0).length_squared();
                (gap.y - (long * long - away).max(0.0).sqrt()).max(0.0)
            };
            let (held, parts) = self.supports(i);
            let soft: f32 = parts.into_iter().map(|(at, part)| part * need(at)).sum();
            drop = drop.max(soft).max(held.map_or(0.0, need));
        }
        let centre = centre - Vec3::Y * drop;
        set(bone::BODY, centre, body);
        let chest = place(bone::BODY, bone::CHEST, centre, body);
        set(bone::CHEST, chest, chest_turn);
        let pelvis = place(bone::BODY, bone::PELVIS, centre, body);
        set(bone::PELVIS, pelvis, pelvis_turn);

        self.head(&mut set, (chest, chest_turn), (feet, yaw), wave);
        self.tail(&mut set, (pelvis, pelvis_turn), wave);

        for (i, leg) in bones.legs.iter().enumerate() {
            let from = hip_of(leg, centre);
            let tip = (self.feet[i].at - origin).as_vec3();
            let places = self.leg(leg, (from, tip), yaw, self.swing(i));
            for (k, (at, turn)) in places.into_iter().enumerate() {
                set(leg.first + k, at, turn);
            }
        }
        out
    }

    fn turn_lean(&self) -> f32 {
        // Penché vers l'intérieur du virage, comme un cycliste.
        self.speed() * self.turn_rate() / 9.81 * 8.0
    }

    /// Nez levé à l'appel d'un saut, baissé à la réception.
    fn leap_pitch(&self) -> f32 {
        self.leap * (0.12 * self.climb()).clamp(-0.35, 0.35)
    }

    fn head(
        &self,
        set: &mut impl FnMut(usize, Vec3, Quat),
        (chest, chest_turn): (Vec3, Quat),
        (feet, yaw): (Vec3, Quat),
        wave: f32,
    ) {
        let bones = &self.bones;
        let shape = &bones.shape;
        let s = self.now.scale;
        let base = chest + chest_turn * (bones.at[bone::NECK] - bones.at[bone::CHEST]) * s;
        let long = shape.neck.0 * s;
        let rest = shape.neck.1 * FRAC_PI_2;
        let walk = (1.0 - self.gallop) * (self.speed() / self.hip().sqrt()).min(1.0);
        // Au pas, la tête hoche à chaque poser d'avant ; au galop, l'encolure s'allonge.
        let nod = 0.05 * walk * (2.0 * wave + 1.0).sin() + 0.10 * self.gallop * (wave + 0.6).sin();
        let up = rest + 0.22 * self.alert * (1.0 - self.gallop)
            - 0.42 * self.gallop * rest.min(1.0)
            - 0.10 * walk
            + nod
            + 0.04 * drift(self.clock * 0.6);
        // Broutant, la nuque descend jusqu'à ce que le museau touche l'herbe.
        let drop = (base.y - feet.y - shape.head * s * 0.78).max(0.0);
        let stretch = (drop / long * 1.02).clamp(1.0, NECK_STRETCH);
        let reach = long * stretch;
        let ahead = (reach * reach - drop * drop)
            .max(0.02 * reach * reach)
            .sqrt();
        let low = -(drop / ahead).atan();
        let w = self.graze;
        let ease = w * w * (3.0 - 2.0 * w);
        let slope = mix(up, low, ease);
        let stretch = mix(1.0, stretch, ease);
        let look = (1.0 - ease)
            * (mix(0.35, 0.8, self.alert) * drift(self.clock * mix(0.35, 0.8, self.alert)))
            * (1.0 - 0.8 * self.gallop.max(self.run))
            + ease * 0.25 * drift(self.clock * 0.5);
        // L'inclinaison du corps ne passe qu'à moitié dans le cou.
        let facing = yaw * Quat::from_rotation_y(look * 0.45);
        let arch = 0.16 * (1.0 - self.gallop);
        let mut at = base;
        for (i, bend) in [(bone::NECK, -arch), (bone::HIGH_NECK, arch)] {
            let turn = facing * Quat::from_rotation_x(slope + bend - rest);
            set(i, at, turn);
            at += turn * shape.neck_line().1 * long * 0.5 * stretch;
        }
        // La tête garde son port, puis pend au sol en broutant ; elle mâche doucement.
        let chew = 0.05 * ease * (self.clock * 7.0).sin().max(0.0);
        let port = 0.10 * self.alert + 0.30 * self.gallop - 0.4 * nod;
        let tilt = mix(port, -0.80, ease) + chew + 0.05 * drift(self.clock * 0.9 + 3.0);
        let turn = facing * Quat::from_rotation_y(look * 0.55) * Quat::from_rotation_x(tilt);
        set(bone::HEAD, at, turn);
        for (k, side) in [(0, -1.0f32), (1, 1.0)] {
            let ear = bones.at[bone::EARS + k] - bones.at[bone::HEAD];
            let t = self.clock + k as f32 * 2.7;
            // Couchées en fuyant, tournées vers le bruit en écoutant.
            let back = 0.7 * self.run - 0.18 * self.alert;
            let swivel = side * (0.35 * drift(t * 1.7) * (1.0 - self.run) + 0.6 * flick(t, 5.0));
            let bent = turn * Quat::from_rotation_y(swivel) * Quat::from_rotation_x(back);
            set(bone::EARS + k, at + turn * ear * s, bent);
        }
    }

    fn tail(
        &self,
        set: &mut impl FnMut(usize, Vec3, Quat),
        (pelvis, turn): (Vec3, Quat),
        wave: f32,
    ) {
        let bones = &self.bones;
        let s = self.now.scale;
        // Un pendule de cette longueur, balancé par la marche et par les mouches.
        let period = (9.81 / (bones.shape.tail * s).max(0.03)).sqrt().min(9.0);
        let swish = 0.20 * drift(self.clock * period * 0.45)
            + 0.5 * flick(self.clock + 1.0, 6.5)
            + 0.10 * wave.sin() * (1.0 - self.gallop);
        let raise = 1.0 * self.gallop.max(self.leap) + 0.5 * self.run + 0.15 * self.trot;
        let mut at = pelvis + turn * (bones.at[bone::TAIL] - bones.at[bone::PELVIS]) * s;
        for k in 0..3 {
            let lag = 1.0 + 0.45 * k as f32;
            let bend = turn
                * Quat::from_rotation_z(swish * lag)
                * Quat::from_rotation_x(-raise * (1.0 - 0.15 * k as f32));
            set(bone::TAIL + k, at, bend);
            if k < 2 {
                let i = bone::TAIL + k;
                at += bend * (bones.at[i + 1] - bones.at[i]) * s;
            }
        }
    }

    /// Place et rotation de la cuisse, de la jambe et du canon, pour que le sabot soit à `tip`.
    fn leg(
        &self,
        leg: &LegBones,
        (hip, tip): (Vec3, Vec3),
        yaw: Quat,
        swing: f32,
    ) -> [(Vec3, Quat); 3] {
        let s = self.now.scale;
        let [j0, j1, j2, j3] = leg.joints;
        let (a, b, c) = (
            j0.distance(j1) * s,
            j1.distance(j2) * s,
            j2.distance(j3) * s,
        );
        let ahead = yaw * Vec3::NEG_Z;
        // Le sabot ne traîne jamais plus loin que la patte tendue.
        let most = STRETCH * (a + b + c);
        let span = tip - hip;
        let tip = if span.length() > most {
            hip + span * (most / span.length())
        } else {
            tip
        };
        // Le canon bascule autour du sabot quand le pied est derrière, et se replie en l'air.
        let behind = -(tip - hip).dot(ahead) / (a + b + c);
        let fold = if leg.hind > 0.5 { 0.75 } else { 1.15 };
        let rest = -((j2 - j3).z / (j2 - j3).length()).asin();
        let tilt = rest + 0.75 * behind + fold * (PI * swing).sin().max(0.8 * self.leap);
        let mut up = Vec3::Y * tilt.cos() + ahead * tilt.sin();
        let straight = (hip - tip).normalize_or(Vec3::Y);
        let far = 0.998 * (a + b);
        for _ in 0..6 {
            if (tip + up * c).distance(hip) <= far {
                break;
            }
            up = up.lerp(straight, 0.45).normalize_or(straight);
        }
        let hock = tip + up * c;
        // Coude vers l'arrière devant, grasset vers l'avant derrière.
        let line = hock - hip;
        let d = line.length().clamp((a - b).abs() + 1e-4, a + b);
        let along = line.normalize_or(Vec3::NEG_Y);
        let pole = if leg.hind > 0.5 { ahead } else { -ahead };
        let side = (pole - along * pole.dot(along)).normalize_or(pole);
        let x = (a * a - b * b + d * d) / (2.0 * d);
        let knee = hip + along * x + side * (a * a - x * x).max(0.0).sqrt();
        let bone = |from: Vec3, to: Vec3, was: Vec3| {
            let arc = Quat::from_rotation_arc(
                (yaw * was).normalize_or(Vec3::NEG_Y),
                (to - from).normalize_or(Vec3::NEG_Y),
            );
            (from, arc * yaw)
        };
        [
            bone(hip, knee, j1 - j0),
            bone(knee, hock, j2 - j1),
            bone(hock, tip, j3 - j2),
        ]
    }
}
