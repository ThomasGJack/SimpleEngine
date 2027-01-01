//! Phase 95 — Tamis : ombres en cache.
//!
//! Chaque carte d'ombre (cascade du soleil, face de lumière ponctuelle) garde la
//! signature de ce qu'elle contient : sa matrice et les objets dessinés (modèle et
//! position). Tant que rien ne change, la carte de l'image précédente est réutilisée au
//! lieu d'être redessinée. Les cascades lointaines peuvent attendre quelques images avant
//! d'être redessinées, et les faces des lumières ponctuelles sont redessinées par
//! priorité, dans un budget par image.
//!
//! Ce module ne touche pas au GPU : il décide, le moteur de rendu dessine.

use std::collections::HashMap;

use glam::{Mat4, Vec3};

use super::lighting::MAX_CASCADES;
use super::shadow_pages::PageMap;

/// Ce qu'une carte d'ombre demande à cette image.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ShadowRequest {
    /// Emplacement de la vue d'ombre (identifie la couche de texture).
    pub slot: u32,
    /// Cascade du soleil ou face de lumière ponctuelle.
    pub kind: ShadowKind,
    /// Matrice voulue cette image.
    pub view_proj: Mat4,
    /// Signature du contenu (objets et positions), `None` si un objet est animé (os,
    /// blend shapes, foule) : la carte est alors à redessiner.
    pub signature: Option<u64>,
}

/// Type de carte d'ombre.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum ShadowKind {
    /// Cascade du soleil : rang (0 = la plus proche), centre et demi-côté de la carte.
    Cascade {
        index: usize,
        center: Vec3,
        radius: f32,
    },
    /// Face de lumière ponctuelle : importance de la lumière (0 à 1, plus grand = plus
    /// urgent : redessinée jusqu'à deux fois plus souvent), position et portée.
    PointFace {
        priority: f32,
        position: Vec3,
        range: f32,
        /// La caméra peut voir ce qu'éclaire cette face. Sinon, une carte déjà dessinée
        /// attend d'être vue pour être refaite.
        visible: bool,
    },
}

/// Décision pour une carte.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum ShadowDecision {
    /// Redessiner avec la matrice voulue.
    Render,
    /// Garder la carte de l'image précédente : la matrice à utiliser pour la lire est
    /// celle avec laquelle elle a été dessinée.
    Reuse(Mat4),
}

/// Réglages du cache (tirés de `PostSettings::shadows`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CachePolicy {
    /// Cache actif.
    pub enabled: bool,
    /// Première cascade « lointaine ».
    pub far_from: usize,
    /// Une cascade lointaine qui change n'est redessinée qu'une image sur `far_interval`
    /// (1 = à chaque image).
    pub far_interval: u32,
    /// Faces de lumières ponctuelles redessinées au plus par image (0 = sans limite).
    /// Une face jamais dessinée l'est toujours.
    pub point_faces_per_frame: u32,
}

#[derive(Debug, Clone, Copy)]
struct Entry {
    signature: Option<u64>,
    view_proj: Mat4,
    /// Position (cascade : centre ; lumière : position) et taille de la carte dessinée.
    anchor: Vec3,
    size: f32,
    rendered: u64,
}

/// Bilan de la dernière décision (profil).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct CacheCounts {
    /// Cartes redessinées.
    pub rendered: u32,
    /// Cartes réutilisées, inchangées.
    pub reused: u32,
    /// Cartes qui ont changé mais attendent une image suivante (cascade lointaine,
    /// budget des lumières ponctuelles).
    pub deferred: u32,
}

/// Cache des cartes d'ombre, par emplacement.
#[derive(Debug, Default)]
pub(crate) struct ShadowCache {
    entries: HashMap<u32, Entry>,
    frame: u64,
    /// Cascades du soleil, gardées carré par carré.
    pub sun: [Option<PageMap>; MAX_CASCADES],
    /// Bilan de la dernière image.
    pub counts: CacheCounts,
}

/// Une carte dont le contenu attendu a bougé de plus que cette part de sa taille est
/// redessinée tout de suite (téléportation de la caméra ou de la lumière).
const JUMP: f32 = 0.1;

impl ShadowCache {
    /// Oublie toutes les cartes (textures recréées, réglages changés, image hors jeu).
    pub fn clear(&mut self) {
        self.entries.clear();
        self.sun = Default::default();
    }

    /// Numéro de l'image en cours.
    pub fn frame(&self) -> u64 {
        self.frame
    }

    /// Décide, pour chaque demande, s'il faut redessiner la carte ou garder l'ancienne.
    /// `continuous` est faux pour une image isolée (capture) : tout est redessiné.
    pub fn decide(
        &mut self,
        requests: &[ShadowRequest],
        policy: CachePolicy,
        continuous: bool,
    ) -> Vec<ShadowDecision> {
        self.frame += 1;
        let frame = self.frame;
        let mut out = vec![ShadowDecision::Render; requests.len()];
        let mut counts = CacheCounts::default();
        if !policy.enabled || !continuous {
            self.entries.clear();
            for r in requests {
                self.store(r, frame);
            }
            counts.rendered = requests.len() as u32;
            self.counts = counts;
            return out;
        }
        // Faces ponctuelles à redessiner, départagées ensuite par priorité.
        let mut dirty_points: Vec<(usize, f32)> = Vec::new();
        for (k, r) in requests.iter().enumerate() {
            let Some(e) = self.entries.get(&r.slot).copied() else {
                continue; // jamais dessinée : Render
            };
            let (anchor, size) = r.kind.anchor();
            let same_view = e.view_proj == r.view_proj;
            if same_view && r.signature.is_some() && r.signature == e.signature {
                out[k] = ShadowDecision::Reuse(e.view_proj);
                counts.reused += 1;
                continue;
            }
            // Contenu ou matrice changés. Un grand saut se redessine tout de suite.
            let jumped = e.anchor.distance(anchor) > JUMP * size.max(e.size)
                || (size - e.size).abs() > JUMP * e.size;
            if jumped {
                continue;
            }
            match r.kind {
                ShadowKind::Cascade { index, .. } => {
                    let age = frame.saturating_sub(e.rendered);
                    if index >= policy.far_from && age < u64::from(policy.far_interval.max(1)) {
                        out[k] = ShadowDecision::Reuse(e.view_proj);
                        counts.deferred += 1;
                    }
                }
                ShadowKind::PointFace { visible: false, .. } => {
                    out[k] = ShadowDecision::Reuse(e.view_proj);
                    counts.deferred += 1;
                }
                ShadowKind::PointFace { priority, .. } => {
                    // Plus elle attend, plus elle devient urgente : aucune n'est oubliée.
                    let age = frame.saturating_sub(e.rendered) as f32;
                    dirty_points.push((k, age * (1.0 + priority.clamp(0.0, 1.0))));
                }
            }
        }
        if policy.point_faces_per_frame > 0 {
            // Les faces jamais dessinées ou qui ont sauté comptent dans le budget.
            let forced = requests
                .iter()
                .enumerate()
                .filter(|(k, r)| {
                    matches!(r.kind, ShadowKind::PointFace { .. })
                        && out[*k] == ShadowDecision::Render
                        && !dirty_points.iter().any(|(d, _)| d == k)
                })
                .count();
            let budget = (policy.point_faces_per_frame as usize).saturating_sub(forced);
            dirty_points.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
            for &(k, _) in dirty_points.iter().skip(budget) {
                if let Some(e) = self.entries.get(&requests[k].slot) {
                    out[k] = ShadowDecision::Reuse(e.view_proj);
                    counts.deferred += 1;
                }
            }
        }
        for (r, d) in requests.iter().zip(&out) {
            if *d == ShadowDecision::Render {
                self.store(r, frame);
                counts.rendered += 1;
            }
        }
        self.counts = counts;
        out
    }

    fn store(&mut self, r: &ShadowRequest, frame: u64) {
        let (anchor, size) = r.kind.anchor();
        self.entries.insert(
            r.slot,
            Entry {
                signature: r.signature,
                view_proj: r.view_proj,
                anchor,
                size,
                rendered: frame,
            },
        );
    }
}

impl ShadowKind {
    fn anchor(&self) -> (Vec3, f32) {
        match *self {
            Self::Cascade { center, radius, .. } => (center, radius),
            Self::PointFace {
                position, range, ..
            } => (position, range),
        }
    }
}

/// Signature d'une suite de mots de 32 bits (rapide, non cryptographique).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Signature(u64);

impl Default for Signature {
    fn default() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
}

impl Signature {
    /// Ajoute un mot.
    #[inline]
    pub fn add(&mut self, word: u32) {
        self.0 = (self.0.rotate_left(5) ^ u64::from(word)).wrapping_mul(0x517c_c1b7_2722_0a95);
    }

    /// Ajoute une matrice (bits exacts des flottants).
    #[inline]
    pub fn add_matrix(&mut self, m: &[[f32; 4]; 4]) {
        for c in m {
            for v in c {
                self.add(v.to_bits());
            }
        }
    }

    /// Valeur finale.
    #[must_use]
    pub fn finish(self) -> u64 {
        self.0 ^ (self.0 >> 29)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const POLICY: CachePolicy = CachePolicy {
        enabled: true,
        far_from: 2,
        far_interval: 2,
        point_faces_per_frame: 0,
    };

    fn cascade(index: usize, x: f32, sig: Option<u64>) -> ShadowRequest {
        ShadowRequest {
            slot: index as u32,
            kind: ShadowKind::Cascade {
                index,
                center: Vec3::new(x, 0.0, 0.0),
                radius: 10.0,
            },
            view_proj: Mat4::from_translation(Vec3::new(x, 0.0, 0.0)),
            signature: sig,
        }
    }

    fn face(slot: u32, priority: f32, sig: Option<u64>) -> ShadowRequest {
        ShadowRequest {
            slot,
            kind: ShadowKind::PointFace {
                priority,
                position: Vec3::ZERO,
                range: 10.0,
                visible: true,
            },
            view_proj: Mat4::IDENTITY,
            signature: sig,
        }
    }

    #[test]
    fn unchanged_maps_are_reused_and_changes_redrawn() {
        let mut cache = ShadowCache::default();
        let reqs = [cascade(0, 0.0, Some(1)), cascade(1, 0.0, Some(2))];
        let first = cache.decide(&reqs, POLICY, true);
        assert!(first.iter().all(|d| *d == ShadowDecision::Render));
        let second = cache.decide(&reqs, POLICY, true);
        assert!(second.iter().all(|d| matches!(d, ShadowDecision::Reuse(_))));
        assert_eq!(cache.counts.reused, 2);
        // Un objet bouge dans la cascade 1.
        let moved = [cascade(0, 0.0, Some(1)), cascade(1, 0.0, Some(3))];
        let third = cache.decide(&moved, POLICY, true);
        assert!(matches!(third[0], ShadowDecision::Reuse(_)));
        assert_eq!(third[1], ShadowDecision::Render);
    }

    #[test]
    fn animated_content_is_always_redrawn_near() {
        let mut cache = ShadowCache::default();
        let reqs = [cascade(0, 0.0, None)];
        cache.decide(&reqs, POLICY, true);
        assert_eq!(cache.decide(&reqs, POLICY, true)[0], ShadowDecision::Render);
    }

    #[test]
    fn far_cascades_wait_and_keep_their_old_matrix() {
        let mut cache = ShadowCache::default();
        cache.decide(&[cascade(2, 0.0, Some(1))], POLICY, true);
        // Petit déplacement : la cascade lointaine attend une image avec l'ancienne matrice.
        let d = cache.decide(&[cascade(2, 0.5, Some(1))], POLICY, true);
        assert_eq!(
            d[0],
            ShadowDecision::Reuse(Mat4::from_translation(Vec3::ZERO))
        );
        assert_eq!(cache.counts.deferred, 1);
        // L'image suivante la redessine.
        let d = cache.decide(&[cascade(2, 0.5, Some(1))], POLICY, true);
        assert_eq!(d[0], ShadowDecision::Render);
    }

    #[test]
    fn big_jumps_and_captures_redraw_everything() {
        let mut cache = ShadowCache::default();
        cache.decide(&[cascade(2, 0.0, Some(1))], POLICY, true);
        // Saut de 5 m pour une carte de 10 m : tout de suite.
        let d = cache.decide(&[cascade(2, 5.0, Some(1))], POLICY, true);
        assert_eq!(d[0], ShadowDecision::Render);
        // Image isolée : rien n'est réutilisé.
        let d = cache.decide(&[cascade(2, 5.0, Some(1))], POLICY, false);
        assert_eq!(d[0], ShadowDecision::Render);
        // Cache coupé.
        let off = CachePolicy {
            enabled: false,
            ..POLICY
        };
        let d = cache.decide(&[cascade(2, 5.0, Some(1))], off, true);
        assert_eq!(d[0], ShadowDecision::Render);
    }

    #[test]
    fn point_faces_follow_budget_and_priority() {
        let policy = CachePolicy {
            point_faces_per_frame: 2,
            ..POLICY
        };
        let mut cache = ShadowCache::default();
        let reqs: Vec<ShadowRequest> = (0..4).map(|s| face(s, s as f32 / 3.0, None)).collect();
        // Première image : toutes dessinées malgré le budget (jamais dessinées).
        assert!(
            cache
                .decide(&reqs, policy, true)
                .iter()
                .all(|d| *d == ShadowDecision::Render)
        );
        // Ensuite : deux par image, les plus importantes d'abord.
        let d = cache.decide(&reqs, policy, true);
        let rendered: Vec<u32> = reqs
            .iter()
            .zip(&d)
            .filter(|(_, d)| **d == ShadowDecision::Render)
            .map(|(r, _)| r.slot)
            .collect();
        assert_eq!(rendered, vec![2, 3]);
        // Les deux autres ont attendu : elles passent devant.
        let d = cache.decide(&reqs, policy, true);
        let rendered: Vec<u32> = reqs
            .iter()
            .zip(&d)
            .filter(|(_, d)| **d == ShadowDecision::Render)
            .map(|(r, _)| r.slot)
            .collect();
        assert_eq!(rendered, vec![0, 1]);
    }

    #[test]
    fn signature_depends_on_order_and_bits() {
        let mut a = Signature::default();
        a.add(1);
        a.add(2);
        let mut b = Signature::default();
        b.add(2);
        b.add(1);
        assert_ne!(a.finish(), b.finish());
        let mut c = Signature::default();
        c.add(1);
        c.add(2);
        assert_eq!(a.finish(), c.finish());
    }

    #[test]
    fn a_face_out_of_sight_waits_to_be_seen() {
        let hidden = |sig| {
            let mut r = face(9, 1.0, sig);
            if let ShadowKind::PointFace { visible, .. } = &mut r.kind {
                *visible = false;
            }
            r
        };
        let mut cache = ShadowCache::default();
        // Jamais dessinée : dessinée une fois.
        assert_eq!(
            cache.decide(&[hidden(Some(1))], POLICY, true),
            [ShadowDecision::Render]
        );
        // Son contenu change sans arrêt : elle attend, jusqu'à être vue.
        for _ in 0..3 {
            assert_ne!(
                cache.decide(&[hidden(None)], POLICY, true),
                [ShadowDecision::Render]
            );
        }
        assert_eq!(
            cache.decide(&[face(9, 1.0, None)], POLICY, true),
            [ShadowDecision::Render]
        );
    }
}
