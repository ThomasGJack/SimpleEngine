//! Génère une scène de test : une grille de N sprites.
//!
//! ```text
//! cargo run -p client --example generate_scene -- <sortie.sescene> [N]
//! ```
//!
//! Sert à produire `assets/scenes/sprites_1000.sescene` (validation de la phase 2).

use anyhow::{Context, Result};
use glam::Vec2;
use se_core::Engine;
use se_ecs::{Name, Sprite, Transform};

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let output = args
        .next()
        .context("usage : generate_scene <sortie.sescene> [nombre de sprites]")?;
    let count: usize = match args.next() {
        Some(n) => n
            .parse()
            .with_context(|| format!("« {n} » n'est pas un nombre de sprites"))?,
        None => 1000,
    };

    let mut engine = Engine::new(se_core::DEFAULT_TICK_RATE)?;
    // Grille à peu près 16:10, 0,5 m entre les centres.
    let columns = ((count as f32 * 1.6).sqrt().ceil() as usize).max(1);
    let rows = count.div_ceil(columns);
    let spacing = 0.5;
    let origin = Vec2::new(
        -(columns as f32 - 1.0) * spacing / 2.0,
        (rows as f32 - 1.0) * spacing / 2.0,
    );
    for i in 0..count {
        let (column, row) = (i % columns, i / columns);
        let position = origin + Vec2::new(column as f32 * spacing, -(row as f32) * spacing);
        // Teinte en dégradé : gauche → droite et haut → bas.
        let u = column as f32 / (columns.max(2) - 1) as f32;
        let v = row as f32 / (rows.max(2) - 1) as f32;
        let mut sprite = Sprite::new("test/smiley_16.png");
        sprite.size = Vec2::splat(0.4);
        sprite.color = [
            round2(1.0 - 0.5 * u),
            round2(0.6 + 0.4 * v),
            round2(0.5 + 0.5 * u),
            1.0,
        ];
        engine.world.spawn((
            Name::new(format!("sprite_{i:04}")),
            Transform::from_xy(round2(position.x), round2(position.y)),
            sprite,
        ));
    }
    engine.save_scene(&output)?;
    println!("{count} sprites ({columns} × {rows}) écrits dans « {output} »");
    Ok(())
}

/// Arrondi au centième : fichier plus lisible.
fn round2(x: f32) -> f32 {
    (x * 100.0).round() / 100.0
}
