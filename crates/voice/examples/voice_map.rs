//! Capture de validation de la phase 36 : 100 bots parlent en même temps.
//!
//! - À gauche : carte 120 × 120 m, les 100 bots (points blancs) répartis en trois groupes ;
//!   chaque case de 3 m est un auditeur, colorée selon le niveau RMS qu'il entend après
//!   routage serveur (proximité, limite de 4 voix) et mixage client.
//! - À droite : niveau mixé en fonction de la distance à une foule de 100 bots, toutes les
//!   voix (orange) et limite par défaut de 4 voix (bleu), gain théorique (gris) ; zéro
//!   au-delà du rayon.
//!
//! `cargo run --release -p se_voice --example voice_map -- sortie.png`

use std::path::PathBuf;

use ab_glyph::{Font, FontVec, PxScale, ScaleFont, point};
use anyhow::{Context, Result};
use std::cell::RefCell;

use glam::Vec2;
use image::{Rgb, RgbImage};
use se_voice::{BotVoices, UpFrame, VoiceConfig, VoiceMixer, VoiceRouter, rms};

const W: u32 = 1400;
const H: u32 = 720;
const TICKS: u64 = 12;

thread_local! {
    static BOTS: RefCell<BotVoices> = RefCell::default();
}

fn frames_for(tick: u64, speakers: &[u32]) -> Vec<(u32, UpFrame)> {
    let mut out = Vec::new();
    for seq in tick * 5 / 2..(tick + 1) * 5 / 2 {
        for id in speakers {
            let Ok(audio) = BOTS.with_borrow_mut(|b| b.frame(*id, seq)) else {
                continue;
            };
            out.push((
                *id,
                UpFrame {
                    seq: seq as u16,
                    flags: 0,
                    audio,
                },
            ));
        }
    }
    out
}

/// Niveau RMS moyen entendu par chaque auditeur (IDs ≥ 10 000).
fn levels(config: VoiceConfig, positions: &[(u32, Vec2)], speakers: &[u32]) -> Vec<f32> {
    let listeners: Vec<u32> = positions
        .iter()
        .map(|(id, _)| *id)
        .filter(|id| *id >= 10_000)
        .collect();
    let mut mixers: Vec<VoiceMixer> = listeners.iter().map(|_| VoiceMixer::new()).collect();
    let mut sums = vec![0.0f32; listeners.len()];
    let mut router = VoiceRouter::new(config, 20);
    for tick in 0..TICKS {
        for (listener, frame) in router.route(&frames_for(tick, speakers), positions) {
            if listener >= 10_000 {
                let _ = mixers[(listener - 10_000) as usize].push(&frame);
            }
        }
        for (i, m) in mixers.iter_mut().enumerate() {
            let n = m.buffered();
            sums[i] += rms(&m.mix(n));
        }
    }
    sums.iter().map(|s| s / TICKS as f32).collect()
}

fn fill(img: &mut RgbImage, x0: i32, y0: i32, w: i32, h: i32, c: Rgb<u8>) {
    for y in y0.max(0)..(y0 + h).min(H as i32) {
        for x in x0.max(0)..(x0 + w).min(W as i32) {
            img.put_pixel(x as u32, y as u32, c);
        }
    }
}

fn line(img: &mut RgbImage, a: (f32, f32), b: (f32, f32), c: Rgb<u8>, thick: i32) {
    let steps = ((b.0 - a.0).abs().max((b.1 - a.1).abs()) as i32).max(1);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let x = a.0 + (b.0 - a.0) * t;
        let y = a.1 + (b.1 - a.1) * t;
        fill(
            img,
            x as i32 - thick / 2,
            y as i32 - thick / 2,
            thick,
            thick,
            c,
        );
    }
}

fn text(img: &mut RgbImage, font: &FontVec, x: f32, y: f32, size: f32, s: &str, c: Rgb<u8>) {
    let scaled = font.as_scaled(PxScale::from(size));
    let mut caret = x;
    for ch in s.chars() {
        let id = scaled.glyph_id(ch);
        let glyph = id.with_scale_and_position(size, point(caret, y + scaled.ascent()));
        caret += scaled.h_advance(id);
        if let Some(outline) = font.outline_glyph(glyph) {
            let bounds = outline.px_bounds();
            outline.draw(|gx, gy, cov| {
                let px = bounds.min.x as i32 + gx as i32;
                let py = bounds.min.y as i32 + gy as i32;
                if px >= 0 && py >= 0 && (px as u32) < W && (py as u32) < H {
                    let bg = *img.get_pixel(px as u32, py as u32);
                    let mix =
                        |a: u8, b: u8| (f32::from(a) * (1.0 - cov) + f32::from(b) * cov) as u8;
                    img.put_pixel(
                        px as u32,
                        py as u32,
                        Rgb([mix(bg[0], c[0]), mix(bg[1], c[1]), mix(bg[2], c[2])]),
                    );
                }
            });
        }
    }
}

/// Palette séquentielle sombre → orange → jaune pâle.
fn heat(v: f32) -> Rgb<u8> {
    if v <= 0.0 {
        return Rgb([24, 24, 30]);
    }
    let t = v.clamp(0.0, 1.0).powf(0.5);
    let stops = [
        (40.0, 30.0, 70.0),
        (200.0, 70.0, 40.0),
        (245.0, 150.0, 50.0),
        (255.0, 240.0, 190.0),
    ];
    let f = t * (stops.len() - 1) as f32;
    let i = (f as usize).min(stops.len() - 2);
    let k = f - i as f32;
    let (a, b) = (stops[i], stops[i + 1]);
    Rgb([
        (a.0 + (b.0 - a.0) * k) as u8,
        (a.1 + (b.1 - a.1) * k) as u8,
        (a.2 + (b.2 - a.2) * k) as u8,
    ])
}

fn main() -> Result<()> {
    let out = std::env::args()
        .nth(1)
        .map_or_else(|| PathBuf::from("phase36_voix.png"), PathBuf::from);
    let font_path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts/Manrope.ttf");
    let font = FontVec::try_from_vec(
        std::fs::read(&font_path).with_context(|| format!("police « {} »", font_path.display()))?,
    )
    .context("police illisible")?;
    let mut img = RgbImage::from_pixel(W, H, Rgb([18, 18, 22]));
    let white = Rgb([235, 235, 240]);
    let grey = Rgb([140, 140, 150]);

    // --- Carte : 100 bots en trois groupes, auditeurs sur une grille de 3 m ---
    let config = VoiceConfig::default();
    let centres = [
        Vec2::new(-30.0, 25.0),
        Vec2::new(25.0, 10.0),
        Vec2::new(-5.0, -35.0),
    ];
    let mut positions = Vec::new();
    let speakers: Vec<u32> = (1..=100).collect();
    for id in &speakers {
        let c = centres[(*id as usize) % 3];
        let a = *id as f32 * 2.399_963;
        let r = (*id as f32 / 100.0).sqrt() * 8.0;
        positions.push((*id, c + Vec2::new(a.cos(), a.sin()) * r));
    }
    let cells = 40u32;
    let cell_m = 3.0f32;
    for gy in 0..cells {
        for gx in 0..cells {
            let p = Vec2::new(
                (gx as f32 + 0.5) * cell_m - 60.0,
                60.0 - (gy as f32 + 0.5) * cell_m,
            );
            positions.push((10_000 + gy * cells + gx, p));
        }
    }
    let grid = levels(config.clone(), &positions, &speakers);
    let max = grid.iter().copied().fold(0.0f32, f32::max).max(1e-6);
    let (mx, my, px) = (40i32, 90i32, 15i32);
    for gy in 0..cells {
        for gx in 0..cells {
            let v = grid[(gy * cells + gx) as usize] / max;
            fill(
                &mut img,
                mx + gx as i32 * px,
                my + gy as i32 * px,
                px,
                px,
                heat(v),
            );
        }
    }
    let to_px = |p: Vec2| {
        (
            mx as f32 + (p.x + 60.0) / cell_m * px as f32,
            my as f32 + (60.0 - p.y) / cell_m * px as f32,
        )
    };
    for (_, p) in positions.iter().take(100) {
        let (x, y) = to_px(*p);
        fill(&mut img, x as i32 - 2, y as i32 - 2, 4, 4, white);
    }
    // Cercle du rayon autour de chaque groupe.
    for c in centres {
        for k in 0..360 {
            let a = (k as f32).to_radians();
            let (x, y) = to_px(c + Vec2::new(a.cos(), a.sin()) * (config.proximity_radius + 8.0));
            fill(&mut img, x as i32, y as i32, 2, 2, grey);
        }
    }
    text(
        &mut img,
        &font,
        40.0,
        20.0,
        30.0,
        "Phase 36 — 100 bots parlent en même temps",
        white,
    );
    text(
        &mut img,
        &font,
        40.0,
        58.0,
        18.0,
        &format!(
            "Carte 120 × 120 m : niveau entendu par un auditeur dans chaque case de 3 m (rayon {} m + 8 m de groupe, 4 voix max)",
            config.proximity_radius
        ),
        grey,
    );

    // --- Courbe niveau / distance ---
    let distances: Vec<f32> = (0..=32).map(|i| i as f32).collect();
    let mut crowd = Vec::new();
    for id in &speakers {
        let a = *id as f32 * 2.399_963;
        let r = (*id as f32 / 100.0).sqrt();
        crowd.push((*id, Vec2::new(a.cos(), a.sin()) * r));
    }
    for (i, d) in distances.iter().enumerate() {
        crowd.push((10_000 + i as u32, Vec2::new(*d, 0.0)));
    }
    let all = levels(
        VoiceConfig {
            max_streams_per_listener: 100,
            ..config.clone()
        },
        &crowd,
        &speakers,
    );
    let capped = levels(config.clone(), &crowd, &speakers);
    let (gx0, gy0, gw, gh) = (720.0f32, 110.0f32, 640.0f32, 520.0f32);
    line(&mut img, (gx0, gy0 + gh), (gx0 + gw, gy0 + gh), grey, 2);
    line(&mut img, (gx0, gy0), (gx0, gy0 + gh), grey, 2);
    let top = all.iter().copied().fold(0.0f32, f32::max).max(1e-6) * 1.05;
    let xp = |d: f32| gx0 + d / 32.0 * gw;
    let yp = |v: f32| gy0 + gh - v / top * gh;
    for d in (0..=30).step_by(5) {
        let x = xp(d as f32);
        line(&mut img, (x, gy0 + gh), (x, gy0 + gh + 6.0), grey, 2);
        text(
            &mut img,
            &font,
            x - 8.0,
            gy0 + gh + 10.0,
            16.0,
            &format!("{d}"),
            grey,
        );
    }
    let rx = xp(config.proximity_radius);
    for y in (gy0 as i32..(gy0 + gh) as i32).step_by(8) {
        fill(&mut img, rx as i32, y, 2, 4, grey);
    }
    text(&mut img, &font, rx + 6.0, gy0 + 4.0, 16.0, "rayon", grey);
    let theory: Vec<f32> = distances
        .iter()
        .map(|d| config.gain_at(*d) * all[0])
        .collect();
    for (series, color) in [
        (&theory, Rgb([120, 120, 130])),
        (&all, Rgb([245, 140, 50])),
        (&capped, Rgb([80, 160, 240])),
    ] {
        for i in 1..distances.len() {
            line(
                &mut img,
                (xp(distances[i - 1]), yp(series[i - 1])),
                (xp(distances[i]), yp(series[i])),
                color,
                3,
            );
        }
    }
    text(
        &mut img,
        &font,
        gx0,
        80.0,
        20.0,
        "Niveau RMS mixé selon la distance à la foule (m)",
        white,
    );
    text(
        &mut img,
        &font,
        gx0 + 300.0,
        gy0 + 20.0,
        17.0,
        "— 100 voix transmises",
        Rgb([245, 140, 50]),
    );
    text(
        &mut img,
        &font,
        gx0 + 300.0,
        gy0 + 44.0,
        17.0,
        "— limite par défaut : 4 voix",
        Rgb([80, 160, 240]),
    );
    text(
        &mut img,
        &font,
        gx0 + 300.0,
        gy0 + 68.0,
        17.0,
        "— gain théorique × niveau à 0 m",
        Rgb([150, 150, 160]),
    );
    let beyond = all
        .iter()
        .zip(&distances)
        .filter(|(_, d)| **d >= config.proximity_radius)
        .all(|(v, _)| *v == 0.0);
    text(
        &mut img,
        &font,
        gx0,
        gy0 + gh + 40.0,
        17.0,
        &format!(
            "0 m : {:.3}   10 m : {:.3}   20 m : {:.3}   ≥ {} m : {}",
            all[0],
            all[10],
            all[20],
            config.proximity_radius,
            if beyond { "silence (0)" } else { "ERREUR" }
        ),
        white,
    );
    img.save(&out)
        .with_context(|| format!("écriture de « {} »", out.display()))?;
    println!("capture : {}", out.display());
    Ok(())
}
