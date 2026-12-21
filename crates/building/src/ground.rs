//! Creuser : les modifications du sol sont des objets [`GroundEdit`] persistés et
//! rejouables, appliqués à un terrain par le trait [`GroundEditor`]. [`HeightGrid`] est
//! une grille de hauteurs simple (tests, serveur sans terrain) ; le terrain de la phase 26
//! (`se_terrain`) implémentera le même trait.

use bevy_ecs::world::World;

use crate::components::{GroundEdit, WorldObject};

/// Terrain modifiable par les joueurs.
pub trait GroundEditor {
    /// Applique une modification (creuser si `depth > 0`, remblayer sinon).
    fn apply_ground_edit(&mut self, edit: &GroundEdit);

    /// Hauteur du sol en `(x, z)` (m).
    fn ground_height(&self, x: f32, z: f32) -> f32;
}

/// Profil d'un trou : 1 au centre, 0 au bord (cloche lisse, sans marche).
#[must_use]
pub fn dig_falloff(distance: f32, radius: f32) -> f32 {
    if radius <= 0.0 || distance >= radius {
        return 0.0;
    }
    let t = distance / radius;
    let s = 1.0 - t * t;
    s * s
}

/// Grille de hauteurs régulière (m), indexée `[iz * width + ix]`.
#[derive(Debug, Clone, PartialEq)]
pub struct HeightGrid {
    /// Coin `(x, z)` du point `(0, 0)` (m).
    pub origin: [f32; 2],
    /// Écart entre deux points (m).
    pub spacing: f32,
    /// Points en X.
    pub width: usize,
    /// Points en Z.
    pub depth: usize,
    heights: Vec<f32>,
}

impl HeightGrid {
    /// Grille plate à la hauteur `h`.
    #[must_use]
    pub fn flat(origin: [f32; 2], spacing: f32, width: usize, depth: usize, h: f32) -> Self {
        Self {
            origin,
            spacing: spacing.max(1e-3),
            width: width.max(2),
            depth: depth.max(2),
            heights: vec![h; width.max(2) * depth.max(2)],
        }
    }

    /// Hauteur du point `(ix, iz)`.
    #[must_use]
    pub fn get(&self, ix: usize, iz: usize) -> Option<f32> {
        (ix < self.width && iz < self.depth).then(|| self.heights[iz * self.width + ix])
    }

    /// Toutes les hauteurs.
    #[must_use]
    pub fn heights(&self) -> &[f32] {
        &self.heights
    }

    /// Point le plus bas `(x, z, h)`.
    #[must_use]
    pub fn lowest(&self) -> (f32, f32, f32) {
        let mut best = (0, f32::INFINITY);
        for (i, h) in self.heights.iter().enumerate() {
            if *h < best.1 {
                best = (i, *h);
            }
        }
        let (ix, iz) = (best.0 % self.width, best.0 / self.width);
        (
            self.origin[0] + ix as f32 * self.spacing,
            self.origin[1] + iz as f32 * self.spacing,
            best.1,
        )
    }
}

impl GroundEditor for HeightGrid {
    fn apply_ground_edit(&mut self, edit: &GroundEdit) {
        let r = edit.radius;
        let lo_x = ((edit.x - r - self.origin[0]) / self.spacing)
            .floor()
            .max(0.0) as usize;
        let lo_z = ((edit.z - r - self.origin[1]) / self.spacing)
            .floor()
            .max(0.0) as usize;
        let hi_x = (((edit.x + r - self.origin[0]) / self.spacing)
            .ceil()
            .max(0.0) as usize)
            .min(self.width - 1);
        let hi_z = (((edit.z + r - self.origin[1]) / self.spacing)
            .ceil()
            .max(0.0) as usize)
            .min(self.depth - 1);
        for iz in lo_z..=hi_z {
            for ix in lo_x..=hi_x {
                let px = self.origin[0] + ix as f32 * self.spacing;
                let pz = self.origin[1] + iz as f32 * self.spacing;
                let d = ((px - edit.x).powi(2) + (pz - edit.z).powi(2)).sqrt();
                let f = dig_falloff(d, r);
                if f > 0.0 {
                    self.heights[iz * self.width + ix] -= edit.depth * f;
                }
            }
        }
    }

    fn ground_height(&self, x: f32, z: f32) -> f32 {
        let fx = ((x - self.origin[0]) / self.spacing).clamp(0.0, (self.width - 1) as f32);
        let fz = ((z - self.origin[1]) / self.spacing).clamp(0.0, (self.depth - 1) as f32);
        let (ix, iz) = (fx.floor() as usize, fz.floor() as usize);
        let (ix1, iz1) = ((ix + 1).min(self.width - 1), (iz + 1).min(self.depth - 1));
        let (tx, tz) = (fx - ix as f32, fz - iz as f32);
        let h = |x: usize, z: usize| self.heights[z * self.width + x];
        let a = h(ix, iz) * (1.0 - tx) + h(ix1, iz) * tx;
        let b = h(ix, iz1) * (1.0 - tx) + h(ix1, iz1) * tx;
        a * (1.0 - tz) + b * tz
    }
}

/// Modifications du sol du monde, dans l'ordre de création (uid croissant) : l'ordre de
/// rejeu est stable.
#[must_use]
pub fn ground_edits(world: &mut World) -> Vec<(u64, GroundEdit)> {
    let mut query = world.query::<(&WorldObject, &GroundEdit)>();
    let mut edits: Vec<(u64, GroundEdit)> = query.iter(world).map(|(w, g)| (w.uid, *g)).collect();
    edits.sort_by_key(|(uid, _)| *uid);
    edits
}

/// Rejoue toutes les modifications du sol sur `editor` (démarrage du serveur, client qui
/// arrive). Renvoie leur nombre.
pub fn replay_ground_edits(world: &mut World, editor: &mut impl GroundEditor) -> usize {
    let edits = ground_edits(world);
    for (_, edit) in &edits {
        editor.apply_ground_edit(edit);
    }
    edits.len()
}

/// Le terrain de la phase 26 est directement modifiable par les joueurs : creuser
/// abaisse le sol (et peint la terre), remblayer le relève avec le même profil lisse.
/// Les morceaux à recuire se retrouvent avec [`se_terrain::Terrain::chunks_in_radius`].
impl GroundEditor for se_terrain::Terrain {
    fn apply_ground_edit(&mut self, edit: &GroundEdit) {
        if !(edit.depth.is_finite() && edit.radius.is_finite()) || edit.depth == 0.0 {
            return;
        }
        if edit.depth > 0.0 {
            // Taille de morceau sans importance ici : seule la liste renvoyée en dépend.
            let _ = self.apply_dig(edit.x, edit.z, edit.radius, edit.depth, 64.0);
        } else {
            let brush = se_terrain::Brush {
                kind: se_terrain::BrushKind::Raise,
                radius: edit.radius,
                strength: -edit.depth,
                falloff: se_terrain::Falloff::Smooth,
            };
            let _ = self.sculpt(&brush, edit.x, edit.z);
        }
    }

    fn ground_height(&self, x: f32, z: f32) -> f32 {
        self.height_at(x, z)
    }
}

/// Le relief volumique de la phase 83 : creuser retire une boule de roche sous le sol le
/// plus haut (cuvette lisse de `depth` mètres au centre), remblayer en ajoute une.
impl GroundEditor for se_terrain::Relief {
    fn apply_ground_edit(&mut self, edit: &GroundEdit) {
        if !(edit.depth.is_finite() && edit.radius.is_finite())
            || edit.depth == 0.0
            || edit.radius <= 0.0
        {
            return;
        }
        let top = self.ground_height(edit.x, edit.z);
        let r = edit.radius;
        let (mode, y) = if edit.depth > 0.0 {
            (se_terrain::SculptMode::Subtract, top + r - edit.depth)
        } else {
            (se_terrain::SculptMode::Add, top - r - edit.depth)
        };
        let _ = self.sculpt(se_terrain::SculptOp {
            mode,
            shape: se_terrain::Shape::Sphere {
                center: [edit.x, y, edit.z],
                radius: r,
            },
            smooth: r * 0.25,
        });
    }

    fn ground_height(&self, x: f32, z: f32) -> f32 {
        self.top_height(x, z).unwrap_or(self.min[1])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relief_can_be_dug_and_filled() {
        let mut r = se_terrain::Relief::flat(
            "chantier",
            glam::Vec3::new(-16.0, -16.0, -16.0),
            glam::Vec3::new(16.0, 16.0, 16.0),
            0.5,
            16,
            0.0,
        )
        .expect("relief");
        r.apply_ground_edit(&GroundEdit {
            x: 0.0,
            z: 0.0,
            radius: 3.0,
            depth: 1.0,
        });
        let h = r.ground_height(0.0, 0.0);
        assert!((h + 1.0).abs() < 0.2, "trou de 1 m : {h}");
        assert!(r.ground_height(8.0, 0.0).abs() < 0.05);
        r.apply_ground_edit(&GroundEdit {
            x: 8.0,
            z: 0.0,
            radius: 3.0,
            depth: -1.0,
        });
        assert!((r.ground_height(8.0, 0.0) - 1.0).abs() < 0.2);
    }

    #[test]
    fn digging_lowers_the_center_smoothly() {
        let mut grid = HeightGrid::flat([-10.0, -10.0], 0.5, 41, 41, 0.0);
        grid.apply_ground_edit(&GroundEdit {
            x: 0.0,
            z: 0.0,
            radius: 2.0,
            depth: 1.0,
        });
        assert!((grid.ground_height(0.0, 0.0) + 1.0).abs() < 1e-5);
        let mid = grid.ground_height(1.0, 0.0);
        assert!(mid < 0.0 && mid > -1.0, "{mid}");
        assert!(grid.ground_height(3.0, 0.0).abs() < 1e-6);
        // Remblai : revient à plat.
        grid.apply_ground_edit(&GroundEdit {
            x: 0.0,
            z: 0.0,
            radius: 2.0,
            depth: -1.0,
        });
        assert!(grid.heights().iter().all(|h| h.abs() < 1e-5));
    }

    #[test]
    fn terrain_dig_and_fill() {
        let mut t =
            se_terrain::Terrain::flat("t", glam::Vec2::splat(64.0), 1.0, 5.0).expect("terrain");
        let mut edit = GroundEdit {
            x: 0.0,
            z: 0.0,
            radius: 4.0,
            depth: 2.0,
        };
        t.apply_ground_edit(&edit);
        let dug = t.ground_height(0.0, 0.0);
        assert!(dug < 4.0, "creusé : {dug}");
        assert!((t.ground_height(20.0, 20.0) - 5.0).abs() < 1e-4);
        edit.depth = -2.0;
        t.apply_ground_edit(&edit);
        assert!((t.ground_height(0.0, 0.0) - 5.0).abs() < 0.2);
    }
}
