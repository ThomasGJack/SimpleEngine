//! Rendu vue de dessus de la rue (images brutes envoyées à `ffmpeg`).

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use glam::Vec2;
use se_brain::Network;

use crate::env::{CAR_LEN, CAR_WIDTH, DT, Street, StreetSim};

const W: u32 = 1280;
/// Secondes de vidéo.
const SECONDS: f32 = 75.0;
/// Piétons en même temps.
const CROWD: usize = 14;

type Rgb = [u8; 3];

struct Canvas {
    w: u32,
    h: u32,
    px: Vec<u8>,
    origin: Vec2,
    scale: f32,
}

impl Canvas {
    fn to_px(&self, p: Vec2) -> (f32, f32) {
        (
            (p.x - self.origin.x) * self.scale,
            (p.y - self.origin.y) * self.scale,
        )
    }

    fn put(&mut self, x: i32, y: i32, c: Rgb, a: f32) {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            return;
        }
        let i = ((y as u32 * self.w + x as u32) * 3) as usize;
        for (dst, src) in self.px[i..i + 3].iter_mut().zip(c) {
            let old = f32::from(*dst);
            *dst = (old + (f32::from(src) - old) * a).round() as u8;
        }
    }

    fn rect(&mut self, min: Vec2, max: Vec2, c: Rgb) {
        let (x0, y0) = self.to_px(min);
        let (x1, y1) = self.to_px(max);
        for y in y0.floor() as i32..y1.ceil() as i32 {
            for x in x0.floor() as i32..x1.ceil() as i32 {
                self.put(x, y, c, 1.0);
            }
        }
    }

    fn circle(&mut self, center: Vec2, radius: f32, c: Rgb, outline: Option<Rgb>) {
        let (cx, cy) = self.to_px(center);
        let r = radius * self.scale;
        let ri = r.ceil() as i32 + 2;
        for y in -ri..=ri {
            for x in -ri..=ri {
                let px = cx.floor() as i32 + x;
                let py = cy.floor() as i32 + y;
                let d = ((px as f32 + 0.5 - cx).powi(2) + (py as f32 + 0.5 - cy).powi(2)).sqrt();
                if let Some(o) = outline {
                    let a = (r + 1.5 - d).clamp(0.0, 1.0);
                    if a > 0.0 {
                        self.put(px, py, o, a);
                    }
                }
                let a = (r - d).clamp(0.0, 1.0);
                if a > 0.0 {
                    self.put(px, py, c, a);
                }
            }
        }
    }
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    [0, 1, 2].map(|k| (f32::from(a[k]) + (f32::from(b[k]) - f32::from(a[k])) * t) as u8)
}

/// Couleur d'une personnalité : bleu = prudent, rouge = casse-cou.
fn risk_color(prudence: f32, impatience: f32) -> Rgb {
    let risk = ((1.0 - prudence) + impatience) * 0.5;
    if risk < 0.5 {
        mix([60, 140, 255], [250, 220, 70], risk * 2.0)
    } else {
        mix([250, 220, 70], [240, 60, 50], (risk - 0.5) * 2.0)
    }
}

const CAR_COLORS: [Rgb; 6] = [
    [230, 230, 235],
    [40, 44, 52],
    [190, 40, 40],
    [40, 90, 170],
    [120, 130, 140],
    [210, 160, 40],
];

fn background(s: &Street) -> Canvas {
    let margin_z = s.half_road + s.sidewalk + 7.0;
    let half_x = ((s.x_max - s.x_min) * 0.5 + 4.0).min(34.0);
    let origin = Vec2::new(s.crossing_x - half_x, s.center_z - margin_z);
    let span = Vec2::new(half_x * 2.0, margin_z * 2.0);
    let scale = W as f32 / span.x;
    let h = ((span.y * scale) as u32) & !1;
    let mut c = Canvas {
        w: W,
        h,
        px: vec![0; (W * h * 3) as usize],
        origin,
        scale,
    };
    c.rect(origin, origin + span, [70, 100, 64]);
    for (a, b) in &s.blocks {
        c.rect(*a, *b, [168, 168, 160]);
    }
    for (a, b) in &s.buildings {
        c.rect(*a, *b, [196, 160, 120]);
        c.rect(
            *a + Vec2::splat(0.6),
            *b - Vec2::splat(0.6),
            [214, 182, 140],
        );
    }
    for (a, b) in &s.roads {
        c.rect(*a, *b, [58, 60, 64]);
    }
    // Ligne centrale pointillée.
    let mut x = s.x_min - 30.0;
    while x < s.x_max + 30.0 {
        c.rect(
            Vec2::new(x, s.center_z - 0.08),
            Vec2::new(x + 2.0, s.center_z + 0.08),
            [235, 235, 220],
        );
        x += 4.5;
    }
    // Cadre de la légende (le texte est ajouté par ffmpeg).
    let (lx, ly) = (12, 12);
    for y in ly..ly + 118 {
        for x in lx..lx + 520 {
            c.put(x, y, [16, 17, 20], 0.72);
        }
    }
    for (k, col) in [[60, 140, 255], [250, 220, 70], [240, 60, 50]]
        .into_iter()
        .enumerate()
    {
        let p = c.origin + Vec2::new(32.0, 64.0 + 24.0 * k as f32) / c.scale;
        c.circle(p, 7.0 / c.scale, col, Some([20, 20, 20]));
    }
    // Passage piéton (bandes parallèles aux voitures).
    let mut z = s.center_z - s.half_road + 0.25;
    while z < s.center_z + s.half_road - 0.3 {
        c.rect(
            Vec2::new(s.crossing_x - s.crossing_half, z),
            Vec2::new(s.crossing_x + s.crossing_half, z + 0.5),
            [245, 245, 245],
        );
        z += 1.0;
    }
    c
}

fn draw(c: &mut Canvas, sim: &StreetSim, flashes: &[(Vec2, u32)]) {
    let s = &sim.street;
    for car in &sim.cars {
        let z = s.lane_z(car.lane);
        let half = Vec2::new(CAR_LEN * 0.5, CAR_WIDTH * 0.5);
        let center = Vec2::new(car.x, z);
        c.rect(
            center - half + Vec2::splat(0.15),
            center + half + Vec2::splat(0.15),
            [30, 30, 30],
        );
        c.rect(
            center - half,
            center + half,
            CAR_COLORS[car.color as usize % 6],
        );
        let front = if car.lane == 0 { 1.0 } else { -1.0 };
        let wind = center + Vec2::new(front * CAR_LEN * 0.18, 0.0);
        c.rect(
            wind - Vec2::new(0.35, CAR_WIDTH * 0.4),
            wind + Vec2::new(0.35, CAR_WIDTH * 0.4),
            [90, 120, 150],
        );
        if car.speed < car.max_speed - 1.0 {
            // Feux stop.
            let back = center - Vec2::new(front * CAR_LEN * 0.5, 0.0);
            for side in [-0.6, 0.6] {
                c.circle(back + Vec2::new(0.0, side), 0.18, [255, 40, 40], None);
            }
        }
    }
    for p in sim.peds.iter().filter(|p| !p.done) {
        c.circle(
            p.pos,
            0.45,
            risk_color(p.prudence, p.impatience),
            Some([20, 20, 20]),
        );
    }
    for (pos, age) in flashes {
        let a = 1.0 - *age as f32 / 40.0;
        let r = 0.6 + *age as f32 * 0.03;
        c.circle(*pos, r, mix([58, 60, 64], [255, 50, 40], a), None);
        c.circle(*pos, r - 0.18, [58, 60, 64], None);
    }
}

/// Personnalités de la foule, en boucle : du très prudent au casse-cou.
const PROFILES: [(f32, f32); 7] = [
    (0.95, 0.1),
    (0.8, 0.3),
    (0.6, 0.5),
    (0.45, 0.6),
    (0.3, 0.75),
    (0.15, 0.9),
    (0.02, 1.0),
];

/// Texte de la légende (filtre `drawtext` de ffmpeg, textes lus dans des fichiers pour
/// éviter tout échappement).
fn overlay(dir: &Path) -> Result<String, String> {
    let font = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../assets/fonts/Manrope.ttf"
    );
    let lines = [
        (
            26,
            20,
            20,
            "white",
            "Piétons IA : un seul cerveau entraîné, rien n’est scripté",
        ),
        (
            48,
            54,
            16,
            "0xc8dcff",
            "prudent : passage piéton, attend que la voiture s’arrête",
        ),
        (48, 78, 16, "0xfae6a0", "entre les deux"),
        (
            48,
            102,
            16,
            "0xffb4aa",
            "casse-cou : traverse n’importe où, coupe devant",
        ),
    ];
    let mut filters = Vec::new();
    for (k, (x, y, size, color, text)) in lines.iter().enumerate() {
        let file = dir.join(format!("legende_{k}.txt"));
        std::fs::write(&file, text).map_err(|e| e.to_string())?;
        filters.push(format!(
            "drawtext=fontfile={font}:textfile={}:x={x}:y={y}:fontsize={size}:fontcolor={color}",
            file.display()
        ));
    }
    Ok(filters.join(","))
}

/// Rend la vidéo `pietons.mp4` (et trois images) dans `out`.
///
/// # Errors
/// `ffmpeg` absent ou en échec.
pub fn video(street: &Street, net: &Network, out: &Path) -> Result<(), String> {
    let base = background(street);
    let (w, h) = (base.w, base.h);
    let filters = overlay(out)?;
    let mut ff = Command::new("ffmpeg")
        .args([
            "-y",
            "-loglevel",
            "error",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "-s",
            &format!("{w}x{h}"),
            "-r",
            "20",
            "-i",
            "-",
            "-c:v",
            "libx264",
            "-preset",
            "medium",
            "-crf",
            "20",
            "-pix_fmt",
            "yuv420p",
            "-vf",
            &filters,
        ])
        .arg(out.join("pietons.mp4"))
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| format!("ffmpeg introuvable : {e}"))?;
    let mut stdin = ff.stdin.take().ok_or("ffmpeg sans entrée")?;
    let mut sim = StreetSim::new(street.clone(), 42);
    let mut next = 0usize;
    for _ in 0..CROWD {
        let (p, i) = PROFILES[next % PROFILES.len()];
        sim.spawn_pedestrian(p, i);
        next += 1;
    }
    let mut flashes: Vec<(Vec2, u32)> = Vec::new();
    let frames = (SECONDS / DT) as u32;
    let (mut hits, mut arrived) = (0, 0);
    for f in 0..frames {
        sim.step(net);
        for p in &sim.peds {
            if p.hit {
                flashes.push((p.pos, 0));
                hits += 1;
            } else if p.done {
                arrived += 1;
            }
        }
        // Remplacer les piétons arrivés (ou renversés) par de nouveaux.
        let before = sim.peds.len();
        sim.peds.retain(|p| !p.done);
        for _ in sim.peds.len()..before {
            let (p, i) = PROFILES[next % PROFILES.len()];
            sim.spawn_pedestrian(p, i);
            next += 1;
        }
        flashes.iter_mut().for_each(|f| f.1 += 1);
        flashes.retain(|f| f.1 < 40);
        let mut c = Canvas {
            w,
            h,
            px: base.px.clone(),
            origin: base.origin,
            scale: base.scale,
        };
        draw(&mut c, &sim, &flashes);
        stdin.write_all(&c.px).map_err(|e| e.to_string())?;
        if [200, 600, 1000].contains(&f) {
            image::save_buffer(
                out.join(format!("pietons_{f}.png")),
                &c.px,
                w,
                h,
                image::ExtendedColorType::Rgb8,
            )
            .map_err(|e| e.to_string())?;
        }
    }
    drop(stdin);
    let status = ff.wait().map_err(|e| e.to_string())?;
    if !status.success() {
        return Err(format!("ffmpeg a échoué : {status}"));
    }
    println!(
        "vidéo : {} s, {arrived} traversées réussies, {hits} accidents",
        SECONDS
    );
    Ok(())
}
