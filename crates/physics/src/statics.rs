//! Décor fixe du monde physique (phase 114) : terrain, relief, grottes, bâtiments générés.
//!
//! Ces formes sont trop grosses pour un composant : elles se déduisent d'une entité
//! propriétaire (un `Terrain`, une ville…) dont le fichier ou les réglages font foi. Le
//! monde physique n'en garde qu'un cache, retiré avec l'entité.

use glam::{DVec3, Quat, Vec3};
use rapier3d::parry::shape::{HeightField, HeightFieldCellStatus, HeightFieldFlags, TriMeshFlags};
use rapier3d::prelude as rp;
use se_ecs::entity::Entity;
use se_ecs::world::World;

use crate::PhysicsError;
use crate::layers::{CollisionLayer, CollisionMask};
use crate::physics3d::{Physics3d, from_exact, from_q, from_v, pose_at, v};

/// Forme d'un morceau de décor.
#[derive(Debug, Clone, PartialEq)]
pub enum StaticShape3d {
    /// Boîte de demi-tailles données.
    Box {
        /// Demi-tailles (m).
        half_extents: Vec3,
    },
    /// Cylindre vertical (poteau, tronc).
    Cylinder {
        /// Demi-hauteur (m).
        half_height: f32,
        /// Rayon (m).
        radius: f32,
    },
    /// Grille de hauteurs centrée sur la position, `columns` points en X × `rows` en Z,
    /// rangée par rangée. Coupée suivant la même diagonale que le maillage affiché.
    Heightfield {
        /// Hauteurs (m).
        heights: Vec<f32>,
        /// Points en X.
        columns: usize,
        /// Points en Z.
        rows: usize,
        /// Taille en X et Z (m).
        size: [f32; 2],
        /// Cases percées (entrées de grottes), `(columns − 1) × (rows − 1)`, ou vide.
        holes: Vec<bool>,
    },
    /// Enveloppe convexe de points (morceau d'un mur cassé).
    Convex {
        /// Points (m).
        points: Vec<Vec3>,
    },
    /// Triangles quelconques (grottes, relief volumique).
    TriMesh {
        /// Sommets (m).
        vertices: Vec<[f32; 3]>,
        /// Triangles.
        triangles: Vec<[u32; 3]>,
    },
}

/// Morceau de décor fixe.
#[derive(Debug, Clone, PartialEq)]
pub struct StaticCollider3d {
    /// Forme.
    pub shape: StaticShape3d,
    /// Position (m), exacte loin du centre du monde.
    pub position: DVec3,
    /// Orientation.
    pub rotation: Quat,
    /// Couche.
    pub layer: CollisionLayer,
    /// Frottement.
    pub friction: f32,
    /// Rebond.
    pub restitution: f32,
}

impl StaticCollider3d {
    /// Décor de `layer` à `position`, frottement 0,8, sans rebond.
    #[must_use]
    pub fn new(shape: StaticShape3d, position: impl Into<DVec3>, layer: CollisionLayer) -> Self {
        Self {
            shape,
            position: position.into(),
            rotation: Quat::IDENTITY,
            layer,
            friction: 0.8,
            restitution: 0.0,
        }
    }

    fn build(&self) -> Result<rp::ColliderBuilder, String> {
        let bad = |what: &str| Err(format!("décor fixe : {what}"));
        Ok(match &self.shape {
            StaticShape3d::Box { half_extents: h } => {
                if !(h.is_finite() && h.min_element() > 0.0) {
                    return bad(&format!("demi-tailles {h} (attendu : > 0)"));
                }
                rp::ColliderBuilder::cuboid(h.x.into(), h.y.into(), h.z.into())
            }
            StaticShape3d::Cylinder {
                half_height,
                radius,
            } => {
                if !(*half_height > 0.0 && *radius > 0.0) {
                    return bad(&format!(
                        "cylindre de demi-hauteur {half_height} et de rayon {radius} (attendu : > 0)"
                    ));
                }
                rp::ColliderBuilder::cylinder((*half_height).into(), (*radius).into())
            }
            StaticShape3d::Heightfield {
                heights,
                columns,
                rows,
                size,
                holes,
            } => {
                let (c, r) = (*columns, *rows);
                if c < 2 || r < 2 || heights.len() != c * r {
                    return bad(&format!(
                        "grille de {c} × {r} points avec {} hauteurs",
                        heights.len()
                    ));
                }
                if heights.iter().any(|h| !h.is_finite()) {
                    return bad("hauteur non finie (NaN ou infini)");
                }
                let grid = rp::Array2::from_fn(r, c, |i, j| heights[i * c + j].into());
                let mut field = HeightField::with_flags(
                    grid,
                    rp::Vector::new(size[0].into(), 1.0, size[1].into()),
                    HeightFieldFlags::FIX_INTERNAL_EDGES,
                );
                if holes.len() == (c - 1) * (r - 1) {
                    for (k, _) in holes.iter().enumerate().filter(|(_, hole)| **hole) {
                        field.set_cell_status(
                            k / (c - 1),
                            k % (c - 1),
                            HeightFieldCellStatus::CELL_REMOVED,
                        );
                    }
                }
                rp::ColliderBuilder::new(rp::SharedShape::new(field))
            }
            StaticShape3d::Convex { points } => {
                let points: Vec<rp::Vector> = points.iter().copied().map(v).collect();
                rp::ColliderBuilder::convex_hull(&points)
                    .ok_or_else(|| format!("décor fixe : {} points sans volume", points.len()))?
            }
            StaticShape3d::TriMesh {
                vertices,
                triangles,
            } => {
                let points = vertices
                    .iter()
                    .map(|p| rp::Vector::new(p[0].into(), p[1].into(), p[2].into()))
                    .collect();
                rp::ColliderBuilder::trimesh_with_flags(
                    points,
                    triangles.clone(),
                    TriMeshFlags::FIX_INTERNAL_EDGES,
                )
                .map_err(|e| format!("décor fixe : maillage refusé ({e})"))?
            }
        })
    }
}

/// `user_data` du morceau `part` de `owner` : l'entité dans les 64 bits du bas.
fn part_data(owner: Entity, part: u64) -> u128 {
    u128::from(owner.to_bits()) | (u128::from(part) << 64)
}

impl Physics3d {
    /// Ajoute un corps qui appartient à `owner` sans être une entité (débris). Retiré avec
    /// [`Physics3d::remove_part`] : la simulation ne le fait pas toute seule.
    pub fn insert_part(
        &mut self,
        owner: Entity,
        part: u64,
        body: rp::RigidBodyBuilder,
        collider: rp::ColliderBuilder,
    ) -> rp::RigidBodyHandle {
        let data = part_data(owner, part);
        let (handle, _) = self
            .rapier_mut()
            .insert(body.user_data(data), collider.user_data(data));
        self.body_added(handle);
        self.newborn += 1;
        self.statics_changed = true;
        handle
    }

    /// Retire un corps posé par [`Physics3d::insert_part`].
    pub fn remove_part(&mut self, handle: rp::RigidBodyHandle) {
        self.rapier_mut().remove_body(handle);
        self.statics_changed = true;
    }

    /// Ajoute un corps mou qui appartient à `owner`. Retiré avec [`Physics3d::remove_soft`].
    pub fn insert_soft(
        &mut self,
        owner: Entity,
        body: rp::SoftBodyBuilder,
        surface: rp::ColliderBuilder,
    ) -> rp::SoftBodyHandle {
        let data = part_data(owner, 0);
        let handle = self.rapier_mut().insert_soft_body(
            body.surface_collider(surface.user_data(data))
                .user_data(data),
        );
        if let Some(root) = self.rapier().soft_bodies.get(handle).map(|b| b.root_body()) {
            self.body_added(root);
        }
        self.statics_changed = true;
        handle
    }

    /// Retire un corps posé par [`Physics3d::insert_soft`].
    pub fn remove_soft(&mut self, handle: rp::SoftBodyHandle) {
        let _ = self.rapier_mut().remove_soft_body(handle);
        self.statics_changed = true;
    }

    /// Entité et numéro de morceau d'un collider (0 pour un objet entier).
    #[must_use]
    pub fn part_of_collider(&self, handle: rp::ColliderHandle) -> Option<(Entity, u64)> {
        let data = self.rapier().colliders.get(handle)?.user_data;
        Some((Entity::from_bits(data as u64), (data >> 64) as u64))
    }

    /// Pose (ou remplace) le morceau `key` du décor de `owner`. Visible par les requêtes au
    /// prochain pas, ou après [`Physics3d::refresh_queries`].
    ///
    /// # Errors
    /// Forme invalide ; l'ancien morceau est gardé.
    pub fn insert_static(
        &mut self,
        owner: Entity,
        key: u64,
        collider: &StaticCollider3d,
    ) -> Result<(), PhysicsError> {
        let built = collider
            .build()
            .map_err(|reason| PhysicsError::EntitySkipped {
                entity: owner.to_string(),
                reason,
            })?
            .position(pose_at(collider.position, collider.rotation))
            .friction(collider.friction.into())
            .restitution(collider.restitution.into())
            .collision_groups(CollisionMask::ALL.groups(collider.layer));
        self.insert_built_static(owner, key, built);
        Ok(())
    }

    /// Remplace un morceau dont le relief vient de changer un peu (ornière, empreinte) : le décor
    /// reste le même, [`Physics3d::scenery_revision`] ne change pas et rien n'est relu ailleurs.
    /// Un morceau nouveau est inséré comme d'habitude.
    ///
    /// # Errors
    /// Voir [`Physics3d::insert_static`].
    pub fn reshape_static(
        &mut self,
        owner: Entity,
        key: u64,
        collider: &StaticCollider3d,
    ) -> Result<(), PhysicsError> {
        let known = (self.statics.get(&owner)).is_some_and(|parts| parts.contains_key(&key));
        let before = self.scenery_revision;
        self.insert_static(owner, key, collider)?;
        if known {
            self.scenery_revision = before;
        }
        Ok(())
    }

    /// Comme [`Physics3d::insert_static`], la forme, la place et la couche étant déjà prêtes.
    pub fn insert_built_static(&mut self, owner: Entity, key: u64, collider: rp::ColliderBuilder) {
        self.remove_static(owner, key);
        let built = collider.user_data(part_data(owner, key));
        let handle = self.rapier_mut().insert_collider(built, None);
        self.statics_changed = true;
        self.scenery_revision += 1;
        self.statics.entry(owner).or_default().insert(key, handle);
    }

    /// Retire un morceau ; `false` s'il n'existait pas.
    pub fn remove_static(&mut self, owner: Entity, key: u64) -> bool {
        let Some(parts) = self.statics.get_mut(&owner) else {
            return false;
        };
        let Some(handle) = parts.remove(&key) else {
            return false;
        };
        if parts.is_empty() {
            self.statics.remove(&owner);
        }
        self.rapier_mut().remove_collider(handle);
        self.statics_changed = true;
        self.scenery_revision += 1;
        true
    }

    /// Retire tout le décor de `owner`. Renvoie le nombre de morceaux.
    pub fn remove_statics(&mut self, owner: Entity) -> usize {
        let Some(parts) = self.statics.remove(&owner) else {
            return 0;
        };
        for handle in parts.values() {
            self.rapier_mut().remove_collider(*handle);
        }
        self.statics_changed = true;
        self.scenery_revision += 1;
        parts.len()
    }

    /// `true` si le morceau `key` de `owner` est posé.
    #[must_use]
    pub fn has_static(&self, owner: Entity, key: u64) -> bool {
        self.statics
            .get(&owner)
            .is_some_and(|parts| parts.contains_key(&key))
    }

    /// Nombre de morceaux de décor.
    #[must_use]
    pub fn static_count(&self) -> usize {
        self.statics.values().map(|p| p.len()).sum()
    }

    /// Boîtes du décor fixe : propriétaire, centre, demi-tailles et orientation (murs du son,
    /// phase 129).
    pub fn static_boxes(&self) -> impl Iterator<Item = (Entity, DVec3, Vec3, Quat)> + '_ {
        self.statics.iter().flat_map(move |(owner, parts)| {
            parts.values().filter_map(move |handle| {
                let collider = self.rapier().colliders.get(*handle)?;
                let half = collider.shape().as_cuboid()?.half_extents;
                let pose = collider.position();
                Some((
                    *owner,
                    from_exact(pose.translation),
                    from_v(half),
                    from_q(pose.rotation),
                ))
            })
        })
    }

    /// Monde neuf avec le même décor fixe : une partie rejouée repart de l'ECS, et le décor
    /// n'y est pas.
    pub(crate) fn restarted(self) -> Self {
        let mut fresh = Self::default();
        for (owner, parts) in &self.statics {
            for (key, handle) in parts {
                if let Some(collider) = self.rapier().colliders.get(*handle) {
                    let handle = fresh.rapier_mut().insert_collider(collider.clone(), None);
                    fresh
                        .statics
                        .entry(*owner)
                        .or_default()
                        .insert(*key, handle);
                    fresh.statics_changed = true;
                }
            }
        }
        fresh
    }

    /// Retire le décor des entités disparues.
    pub(crate) fn drop_orphan_statics(&mut self, world: &World) {
        while let Some(owner) = self
            .statics
            .keys()
            .find(|e| world.get_entity(**e).is_err())
            .copied()
        {
            self.remove_statics(owner);
        }
    }
}
