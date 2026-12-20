//! Capture de la phase 34 : carte des 3 zones d'un cluster, 3000 bots voyageurs colorés
//! selon le shard qui les possède, frontières (trait plein), hystérésis (pointillés),
//! fantômes (anneaux) et trajectoires de quelques bots qui changent de couleur à chaque
//! transfert.
//!
//! ```text
//! cargo run --release -p server --example shard_map -- [sortie.png] [ticks]
//! ```

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;

use glam::Vec2;
use image::{Rgb, RgbImage};
use se_net::ServerConfig;
use se_shard::{ClusterMap, Ghost};
use server::cluster::LockstepCluster;

const SCALE: f32 = 0.5; // px par mètre
const COLORS: [[u8; 3]; 3] = [[230, 90, 60], [70, 170, 90], [70, 120, 230]];
const BACK: [[u8; 3]; 3] = [[60, 34, 30], [28, 52, 34], [28, 38, 64]];

struct Canvas {
    img: RgbImage,
    origin: Vec2,
}

impl Canvas {
    fn px(&self, p: Vec2) -> (i64, i64) {
        let x = (p.x - self.origin.x) * SCALE;
        let y = (p.y - self.origin.y) * SCALE;
        (x as i64, i64::from(self.img.height()) - 1 - y as i64)
    }

    fn put(&mut self, x: i64, y: i64, c: [u8; 3]) {
        if x >= 0 && y >= 0 && x < i64::from(self.img.width()) && y < i64::from(self.img.height()) {
            self.img.put_pixel(x as u32, y as u32, Rgb(c));
        }
    }

    fn dot(&mut self, p: Vec2, r: i64, c: [u8; 3]) {
        let (cx, cy) = self.px(p);
        for dy in -r..=r {
            for dx in -r..=r {
                if dx * dx + dy * dy <= r * r {
                    self.put(cx + dx, cy + dy, c);
                }
            }
        }
    }

    fn ring(&mut self, p: Vec2, r: i64, c: [u8; 3]) {
        let (cx, cy) = self.px(p);
        for dy in -r..=r {
            for dx in -r..=r {
                let d = dx * dx + dy * dy;
                if d <= r * r && d >= (r - 1) * (r - 1) {
                    self.put(cx + dx, cy + dy, c);
                }
            }
        }
    }

    fn vline(&mut self, x: f32, dashed: bool, c: [u8; 3]) {
        let (px, _) = self.px(Vec2::new(x, 0.0));
        for y in 0..i64::from(self.img.height()) {
            if !dashed || (y / 6) % 2 == 0 {
                self.put(px, y, c);
            }
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = args
        .first()
        .cloned()
        .unwrap_or_else(|| "/mnt/project-files/phase34/shard_map.png".to_owned());
    let ticks: usize = args.get(1).and_then(|t| t.parse().ok()).unwrap_or(900);
    let mut map = ClusterMap::strips(3, 600.0, 1500.0).expect("carte");
    map.ghost_margin = 20.0;
    let base = ServerConfig {
        player_speed: 10.0,
        ..ServerConfig::default()
    };
    let mut cluster = LockstepCluster::new(map, &base).expect("cluster");
    cluster.spawn_travelers(1000, 7);
    // Trajectoires suivies : quelques bots de chaque zone.
    let followed: Vec<u32> = cluster
        .owned()
        .iter()
        .filter(|(_, v)| v.net_id % 97 == 0)
        .map(|(_, v)| v.net_id)
        .take(24)
        .collect();
    let mut trails: HashMap<u32, Vec<(usize, Vec2)>> = HashMap::new();
    let mut worst = 0.0f64;
    for _ in 0..ticks {
        let work = cluster.step();
        worst = worst.max(
            work.iter()
                .map(|w| w.as_secs_f64() * 1000.0)
                .fold(0.0, f64::max),
        );
        for (zone, v) in cluster.owned() {
            if followed.contains(&v.net_id) {
                trails.entry(v.net_id).or_default().push((zone, v.position));
            }
        }
    }

    let bounds = cluster.host.map.bounds();
    let size = (bounds.max - bounds.min) * SCALE;
    let mut canvas = Canvas {
        img: RgbImage::new(size.x as u32, size.y as u32),
        origin: bounds.min,
    };
    // Fonds des zones.
    for (i, zone) in cluster.host.map.zones.iter().enumerate() {
        let (x0, y1) = canvas.px(zone.min);
        let (x1, y0) = canvas.px(zone.max);
        for y in y0..=y1 {
            for x in x0..x1 {
                canvas.put(x, y, BACK[i]);
            }
        }
    }
    let margin = cluster.host.map.handoff_margin;
    let ghost_margin = cluster.host.map.ghost_margin;
    for zone in cluster.host.map.zones.iter().skip(1) {
        let x = zone.min.x;
        canvas.vline(x - ghost_margin, true, [90, 90, 90]);
        canvas.vline(x + ghost_margin, true, [90, 90, 90]);
        canvas.vline(x - margin, true, [200, 200, 200]);
        canvas.vline(x + margin, true, [200, 200, 200]);
        canvas.vline(x, false, [255, 255, 255]);
    }
    // Fantômes : anneau de la couleur du shard qui en garde la copie.
    for (i, game) in cluster.zones.iter_mut().enumerate() {
        let world = &mut game.engine.world;
        let mut q = world.query::<(&se_ecs::Transform, &Ghost)>();
        let ghosts: Vec<Vec2> = q.iter(world).map(|(t, _)| t.translation).collect();
        for p in ghosts {
            canvas.ring(p, 4, COLORS[i]);
        }
    }
    // Bots, colorés par shard propriétaire.
    for (zone, v) in cluster.owned() {
        canvas.dot(v.position, 1, COLORS[zone]);
    }
    // Trajectoires : la couleur change au transfert, sans trou ni saut.
    for trail in trails.values() {
        for (zone, p) in trail {
            let c = COLORS[*zone];
            canvas.dot(*p, 1, [c[0] / 2 + 127, c[1] / 2 + 127, c[2] / 2 + 127]);
        }
        if let Some((zone, p)) = trail.last() {
            canvas.dot(*p, 4, COLORS[*zone]);
        }
    }
    if let Some(dir) = std::path::Path::new(&out).parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    canvas.img.save(&out).expect("écriture de l'image");
    let transfers: u64 = cluster
        .zones
        .iter()
        .map(|g| g.shard.as_ref().map_or(0, |s| s.stats().transfers_out))
        .sum();
    println!(
        "{out} : {} bots, {ticks} ticks, {transfers} transferts, tick max {worst:.1} ms",
        cluster.owned().len()
    );
}
