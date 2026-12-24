//! Filme le parcours complet de l'installeur et de l'accueil, sans fenêtre ni réseau : premier
//! lancement, installation, accueil, mise à jour, ouverture. Écrit des images RGBA brutes sur la
//! sortie standard, à la vraie taille et au vrai rythme ; affiche le temps de dessin.
//!
//! ```text
//! cargo run --release -p installer --example film -- 2 60 | ffmpeg -f rawvideo -pix_fmt rgba \
//!     -s 1760x1120 -r 60 -i - -pix_fmt yuv420p installeur.mp4
//! ```
#![allow(clippy::unwrap_used)]

use std::io::Write;
use std::time::Instant;

use installer::ui::demo;
use installer::ui::fx::Fx;
use installer::ui::model::{Fetch, Model, RowState, Screen};
use installer::ui::paint::Fonts;
use installer::ui::screens::{Pointer, Slides, animate};

/// Trajet de la souris : (seconde, x, y).
const MOUSE: [(f32, f32, f32); 15] = [
    (0.0, 760.0, 520.0),
    (2.6, 760.0, 520.0),
    (3.5, 470.0, 352.0),
    (4.3, 470.0, 352.0),
    (5.5, 700.0, 500.0),
    (12.0, 700.0, 500.0),
    (14.0, 700.0, 190.0),
    (14.8, 700.0, 255.0),
    (15.6, 230.0, 322.0),
    (17.4, 230.0, 322.0),
    (18.6, 150.0, 398.0),
    (19.6, 150.0, 398.0),
    (21.0, 600.0, 480.0),
    (26.6, 600.0, 480.0),
    (28.0, 690.0, 190.0),
];
const CLICKS: [f32; 3] = [4.2, 19.5, 28.6];
const END: f32 = 31.5;

fn mouse(t: f32) -> (f32, f32) {
    let next = MOUSE.iter().position(|p| p.0 > t).unwrap_or(MOUSE.len());
    if next == 0 || next == MOUSE.len() {
        let p = MOUSE[next.saturating_sub(1)];
        return (p.1, p.2);
    }
    let (a, b) = (MOUSE[next - 1], MOUSE[next]);
    let k = (t - a.0) / (b.0 - a.0);
    let k = k * k * (3.0 - 2.0 * k);
    (a.1 + (b.1 - a.1) * k, a.2 + (b.2 - a.2) * k)
}

/// Installation qui avance de `k` (0 à 1).
fn advance(m: &mut Model, k: f32) {
    let w = &mut m.work;
    w.done = (w.total as f64 * f64::from(k)) as u64;
    w.elapsed = 1.0 + 40.0 * k;
    let n = w.rows.len() as f32;
    for (i, r) in w.rows.iter_mut().enumerate() {
        let part = (k * n - i as f32).clamp(0.0, 1.0);
        r.done = (r.total as f32 * part) as u64;
        r.state = match part {
            0.0 => RowState::Waiting,
            1.0 => RowState::Verified,
            _ => RowState::Running,
        };
    }
}

/// L'écran à la seconde `t`.
fn scene(t: f32) -> Model {
    let mut m = demo::model(match t {
        _ if t < 4.3 => "braise",
        _ if t < 11.6 => "atelier",
        _ if t < 16.6 => "accueil",
        _ if t < 19.6 => "nouvelle-version",
        _ if t < 25.4 => "mise-a-jour",
        _ if t < 28.7 => "accueil",
        _ => "ouverture",
    })
    .unwrap();
    m.time = t;
    match t {
        _ if (4.3..11.6).contains(&t) => advance(&mut m, (t - 4.3) / 7.0),
        _ if (11.6..15.0).contains(&t) => {
            m.notice = Some("SimpleEngine 0.1.0 est installé".into());
        }
        _ if (15.0..16.6).contains(&t) => m.releases = Fetch::Loading,
        _ if (19.6..25.4).contains(&t) => {
            let total = 281 * 1024 * 1024;
            let k = ((t - 19.6) / 5.5).min(1.0);
            m.work.downloaded((total as f32 * k) as u64, total);
            m.work.elapsed = 1.0 + 20.0 * k;
        }
        _ if (25.4..28.7).contains(&t) => {
            if let Some(s) = &mut m.state {
                s.current = Some("0.2.0".into());
                s.versions[0].version = "0.2.0".into();
            }
            m.releases = Fetch::Ready(demo::releases());
            m.notice = Some("Version 0.2.0 installée et utilisée".into());
        }
        _ => {}
    }
    m
}

fn main() {
    let mut args = std::env::args().skip(1).map(|a| a.parse::<f32>().unwrap());
    let (scale, fps) = (args.next().unwrap_or(2.0), args.next().unwrap_or(60.0));
    let fonts = Fonts::load().unwrap();
    let slides = Slides::load().unwrap();
    let mut fx = Fx::moving();
    let mut out = std::io::stdout().lock();
    let mut times = Vec::new();
    let mut shown = Screen::Braise;
    for i in 0..(END * fps) as usize {
        let t = i as f32 / fps;
        let m = scene(t);
        if shown == Screen::Atelier && m.screen == Screen::Home {
            fx.strike();
        }
        shown = m.screen;
        let pos = mouse(t);
        let near = |c: &f32| (t - c).abs() < 0.5 / fps;
        fx.down = CLICKS.iter().any(|c| (c - 0.12..*c).contains(&t));
        let pointer = Pointer {
            pos: Some(pos),
            clicked: CLICKS.iter().any(near),
        };
        let start = Instant::now();
        animate(&mut fx, &m, &fonts, &slides, scale, pointer).unwrap();
        times.push((start.elapsed().as_secs_f32() * 1000.0, m.screen, t));
        let mut image = fx.shown().unwrap().clone();
        cursor(&mut image, pos, scale);
        out.write_all(image.data()).unwrap();
    }
    for screen in [Screen::Braise, Screen::Atelier, Screen::Home] {
        let mut ms: Vec<f32> = times
            .iter()
            .filter(|x| x.1 == screen)
            .map(|x| x.0)
            .collect();
        ms.sort_by(f32::total_cmp);
        eprintln!(
            "{screen:?} : médiane {:.1} ms, 95 % sous {:.1} ms, pire {:.1} ms",
            ms[ms.len() / 2],
            ms[ms.len() * 95 / 100],
            ms[ms.len() - 1]
        );
    }
}

/// Dessine le curseur du film.
fn cursor(image: &mut tiny_skia::Pixmap, (x, y): (f32, f32), scale: f32) {
    let mut pb = tiny_skia::PathBuilder::new();
    let points = [
        (0.0, 0.0),
        (0.0, 16.0),
        (4.0, 12.5),
        (6.6, 18.4),
        (9.0, 17.3),
        (6.4, 11.6),
        (11.6, 11.4),
    ];
    for (i, (px, py)) in points.into_iter().enumerate() {
        if i == 0 {
            pb.move_to(px, py);
        } else {
            pb.line_to(px, py);
        }
    }
    pb.close();
    let path = pb.finish().unwrap();
    let tf = tiny_skia::Transform::from_row(scale, 0.0, 0.0, scale, x * scale, y * scale);
    let mut paint = tiny_skia::Paint {
        anti_alias: true,
        ..Default::default()
    };
    paint.set_color_rgba8(20, 20, 22, 255);
    let stroke = tiny_skia::Stroke {
        width: 2.0,
        ..Default::default()
    };
    image.stroke_path(&path, &paint, &stroke, tf, None);
    paint.set_color_rgba8(255, 255, 255, 255);
    image.fill_path(&path, &paint, tiny_skia::FillRule::Winding, tf, None);
}
