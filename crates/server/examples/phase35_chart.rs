//! Capture de validation de la phase 35 : dessine en PNG les mesures écrites par les tests
//! `bandwidth` et `combat` (variable `SE_PHASE35_OUT`).
//!
//! ```text
//! SE_PHASE35_OUT=/tmp/p35 cargo test --release -p server --test bandwidth --test combat -- --nocapture
//! cargo run -p server --example phase35_chart -- /tmp/p35 phase35.png
//! ```
//!
//! À gauche : bande passante par joueur dans la foule de 1000, avant (phase 9) / après
//! (phase 35), avec le budget et le critère de 10 Ko/s. À droite : tirs d'un joueur à
//! 150 ms de RTT sur une cible qui court — point visé, position rembobinée par le serveur
//! (touche) et position réelle au moment de la réception (raté sans compensation).

use anyhow::{Context, Result};
use image::{Rgb, RgbImage};
use serde_json::Value;

const W: u32 = 1400;
const H: u32 = 700;
const BG: Rgb<u8> = Rgb([22, 24, 30]);
const FG: Rgb<u8> = Rgb([230, 230, 235]);
const DIM: Rgb<u8> = Rgb([110, 115, 130]);
const OLD: Rgb<u8> = Rgb([200, 90, 80]);
const NEW: Rgb<u8> = Rgb([80, 190, 120]);
const AIM: Rgb<u8> = Rgb([240, 200, 70]);

/// Police 5 × 7 : une ligne de 5 bits par rangée (bit 4 = colonne de gauche).
fn glyph(c: char) -> [u8; 7] {
    match c.to_ascii_uppercase() {
        '0' => [14, 17, 19, 21, 25, 17, 14],
        '1' => [4, 12, 4, 4, 4, 4, 14],
        '2' => [14, 17, 1, 2, 4, 8, 31],
        '3' => [31, 2, 4, 2, 1, 17, 14],
        '4' => [2, 6, 10, 18, 31, 2, 2],
        '5' => [31, 16, 30, 1, 1, 17, 14],
        '6' => [6, 8, 16, 30, 17, 17, 14],
        '7' => [31, 1, 2, 4, 8, 8, 8],
        '8' => [14, 17, 17, 14, 17, 17, 14],
        '9' => [14, 17, 17, 15, 1, 2, 12],
        'A' => [14, 17, 17, 31, 17, 17, 17],
        'B' => [30, 17, 17, 30, 17, 17, 30],
        'C' => [14, 17, 16, 16, 16, 17, 14],
        'D' => [28, 18, 17, 17, 17, 18, 28],
        'E' => [31, 16, 16, 30, 16, 16, 31],
        'F' => [31, 16, 16, 30, 16, 16, 16],
        'G' => [14, 17, 16, 23, 17, 17, 15],
        'H' => [17, 17, 17, 31, 17, 17, 17],
        'I' => [14, 4, 4, 4, 4, 4, 14],
        'J' => [7, 2, 2, 2, 2, 18, 12],
        'K' => [17, 18, 20, 24, 20, 18, 17],
        'L' => [16, 16, 16, 16, 16, 16, 31],
        'M' => [17, 27, 21, 21, 17, 17, 17],
        'N' => [17, 17, 25, 21, 19, 17, 17],
        'O' => [14, 17, 17, 17, 17, 17, 14],
        'P' => [30, 17, 17, 30, 16, 16, 16],
        'Q' => [14, 17, 17, 17, 21, 18, 13],
        'R' => [30, 17, 17, 30, 20, 18, 17],
        'S' => [15, 16, 16, 14, 1, 1, 30],
        'T' => [31, 4, 4, 4, 4, 4, 4],
        'U' => [17, 17, 17, 17, 17, 17, 14],
        'V' => [17, 17, 17, 17, 17, 10, 4],
        'W' => [17, 17, 17, 21, 21, 21, 10],
        'X' => [17, 17, 10, 4, 10, 17, 17],
        'Y' => [17, 17, 10, 4, 4, 4, 4],
        'Z' => [31, 1, 2, 4, 8, 16, 31],
        '.' | ',' => [0, 0, 0, 0, 0, 12, 12],
        ':' => [0, 12, 12, 0, 12, 12, 0],
        '-' => [0, 0, 0, 31, 0, 0, 0],
        '/' => [1, 1, 2, 4, 8, 16, 16],
        '%' => [24, 25, 2, 4, 8, 19, 3],
        '(' => [2, 4, 8, 8, 8, 4, 2],
        ')' => [8, 4, 2, 2, 2, 4, 8],
        '<' => [2, 4, 8, 16, 8, 4, 2],
        '>' => [8, 4, 2, 1, 2, 4, 8],
        '=' => [0, 0, 31, 0, 31, 0, 0],
        '+' => [0, 4, 4, 31, 4, 4, 0],
        _ => [0; 7],
    }
}

fn text(img: &mut RgbImage, x: i32, y: i32, s: &str, scale: i32, color: Rgb<u8>) {
    for (i, c) in s.chars().enumerate() {
        let g = glyph(c);
        for (row, bits) in g.iter().enumerate() {
            for col in 0..5 {
                if bits & (1 << (4 - col)) != 0 {
                    let px = x + (i as i32 * 6 + col) * scale;
                    let py = y + row as i32 * scale;
                    rect(img, px, py, scale, scale, color);
                }
            }
        }
    }
}

fn rect(img: &mut RgbImage, x: i32, y: i32, w: i32, h: i32, color: Rgb<u8>) {
    for py in y.max(0)..(y + h).min(H as i32) {
        for px in x.max(0)..(x + w).min(W as i32) {
            img.put_pixel(px as u32, py as u32, color);
        }
    }
}

fn hline(img: &mut RgbImage, x0: i32, x1: i32, y: i32, color: Rgb<u8>, dashed: bool) {
    for x in x0..x1 {
        if !dashed || (x / 6) % 2 == 0 {
            rect(img, x, y, 1, 2, color);
        }
    }
}

fn num(v: &Value, k: &str) -> f64 {
    v[k].as_f64().unwrap_or(0.0)
}

fn bandwidth_panel(img: &mut RgbImage, bw: &Value) {
    let (x0, y0, w, h) = (90, 130, 560, 440);
    let (before, after) = (&bw["before"], &bw["after"]);
    text(img, 40, 30, "BANDE PASSANTE PAR JOUEUR", 3, FG);
    let bots = bw["bots"].as_u64().unwrap_or(0);
    text(
        img,
        40,
        64,
        &format!("FOULE DE {bots} BOTS + 4 VRAIS CLIENTS UDP"),
        2,
        DIM,
    );
    let max = 20.0;
    let y_of = |kb: f64| y0 + h - (kb / max * f64::from(h)) as i32;
    for kb in [0.0, 5.0, 10.0, 15.0, 20.0] {
        text(img, x0 - 50, y_of(kb) - 7, &format!("{kb:>2.0}"), 2, DIM);
        hline(img, x0, x0 + w, y_of(kb), Rgb([40, 43, 52]), false);
    }
    text(img, x0 - 60, y0 - 30, "KO/S", 2, DIM);
    let bars = [
        (
            "PHASE 9",
            num(before, "kb_per_client_avg"),
            num(before, "bytes_per_entity_avg"),
            OLD,
        ),
        (
            "PHASE 35",
            num(after, "kb_per_client_avg"),
            num(after, "bytes_per_entity_avg"),
            NEW,
        ),
    ];
    for (i, (label, kb, per_entity, color)) in bars.iter().enumerate() {
        let bx = x0 + 40 + i as i32 * 200;
        let top = y_of(*kb);
        rect(img, bx, top, 130, y0 + h - top, *color);
        text(img, bx + 10, top - 30, &format!("{kb:.2}"), 3, FG);
        text(img, bx + 10, y0 + h + 15, label, 2, FG);
        text(
            img,
            bx - 10,
            y0 + h + 40,
            &format!("{per_entity:.2} O/ENTITE"),
            2,
            DIM,
        );
    }
    hline(img, x0, x0 + w, y_of(10.0), AIM, true);
    text(img, x0 + w - 170, y_of(10.0) - 22, "CRITERE < 10", 2, AIM);
    hline(img, x0, x0 + w, y_of(8.0), NEW, true);
    text(img, x0 + w - 170, y_of(8.0) + 8, "BUDGET 8 KO/S", 2, NEW);
}

fn combat_panel(img: &mut RgbImage, combat: &Value) {
    let (x0, y0, w, h) = (760, 110, 600, 460);
    text(img, 730, 30, "TIR A 150 MS DE RTT", 3, FG);
    let (hits, shots) = (num(combat, "hits"), num(combat, "shots"));
    text(
        img,
        730,
        64,
        &format!(
            "{hits:.0}/{shots:.0} TOUCHES ({:.0}%), REMBOBINAGE {:.0} MS",
            num(combat, "rate"),
            num(combat, "rewind_avg_ms")
        ),
        2,
        DIM,
    );
    let shots_list: Vec<&Value> = combat["honest"]
        .as_array()
        .map(|a| a.iter().filter(|s| s["verdict"] == "hit").collect())
        .unwrap_or_default();
    let ys = |s: &Value, k: &str| s[k].as_array().and_then(|a| a.get(1)?.as_f64());
    let (mut lo, mut hi) = (f64::MAX, f64::MIN);
    for s in &shots_list {
        for k in ["aim", "target_rewound", "target_now"] {
            if let Some(y) = ys(s, k) {
                lo = lo.min(y);
                hi = hi.max(y);
            }
        }
    }
    if shots_list.is_empty() || hi <= lo {
        return;
    }
    rect(img, x0, y0, w, h, Rgb([30, 33, 41]));
    let y_of = |y: f64| y0 + h - 15 - ((y - lo) / (hi - lo) * f64::from(h - 30)) as i32;
    let step = f64::from(w - 20) / shots_list.len() as f64;
    for (i, s) in shots_list.iter().enumerate() {
        let x = x0 + 10 + (i as f64 * step) as i32;
        if let (Some(now), Some(rew)) = (ys(s, "target_now"), ys(s, "target_rewound")) {
            let (a, b) = (y_of(now).min(y_of(rew)), y_of(now).max(y_of(rew)));
            rect(img, x + 3, a, 1, b - a, DIM);
            rect(img, x, y_of(now) - 4, 8, 8, OLD);
            rect(img, x, y_of(rew) - 4, 8, 8, NEW);
        }
        if let Some(aim) = ys(s, "aim") {
            rect(img, x - 2, y_of(aim) - 1, 12, 3, AIM);
        }
    }
    text(
        img,
        x0,
        y0 + h + 15,
        "TIRS SUCCESSIFS - AXE VERTICAL : Y DE LA CIBLE (M)",
        2,
        DIM,
    );
    rect(img, x0, y0 + h + 45, 12, 3, AIM);
    text(img, x0 + 20, y0 + h + 40, "VISE PAR LE CLIENT", 2, FG);
    rect(img, x0 + 260, y0 + h + 40, 8, 8, NEW);
    text(img, x0 + 275, y0 + h + 40, "REMBOBINEE (TOUCHE)", 2, FG);
    rect(img, x0, y0 + h + 70, 8, 8, OLD);
    text(
        img,
        x0 + 15,
        y0 + h + 70,
        &format!(
            "REELLE A LA RECEPTION : {:.0}/{shots:.0} SANS REMBOBINAGE",
            num(combat, "without_compensation")
        ),
        2,
        FG,
    );
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let dir = args.next().unwrap_or_else(|| "/tmp/p35".into());
    let out = args.next().unwrap_or_else(|| "phase35.png".into());
    let read = |name: &str| -> Result<Value> {
        let path = format!("{dir}/{name}");
        let text = std::fs::read_to_string(&path).with_context(|| {
            format!("{path} introuvable : lancer d'abord les tests avec SE_PHASE35_OUT={dir}")
        })?;
        Ok(serde_json::from_str(&text)?)
    };
    let (bw, combat) = (read("bandwidth.json")?, read("combat.json")?);
    let mut img = RgbImage::from_pixel(W, H, BG);
    bandwidth_panel(&mut img, &bw);
    rect(&mut img, 700, 30, 2, H as i32 - 60, Rgb([50, 53, 62]));
    combat_panel(&mut img, &combat);
    img.save(&out)
        .with_context(|| format!("écriture de {out}"))?;
    println!("capture écrite : {out}");
    Ok(())
}
