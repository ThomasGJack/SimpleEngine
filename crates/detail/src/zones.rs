//! Zones d'un système : ce que chacune demande et le niveau que le partage lui donne.

use glam::{DVec3, Vec3};

use crate::law::{Law, exp2, log2};

/// Durée (s) du passage d'un niveau à l'autre à l'image.
pub const FADE: f32 = 0.25;
/// Une zone ne redevient grossière que si l'erreur y tiendrait avec cette marge (log2 : 0,6 fois
/// la tolérance). Sinon elle changerait de niveau à chaque image, juste au seuil.
const HOLD: f32 = 0.75;

/// Place d'une zone dans son système. Reste valable jusqu'à [`Zones::remove`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ZoneId(pub u32);

/// Ce qu'une zone demande pour l'image ou le tick qui vient.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Need {
    /// Erreur au niveau le plus grossier, en multiples de l'erreur tolérée : pixels
    /// ([`crate::Eye::pixels`]) ou part du seuil physique ([`crate::touch_error`]), la plus
    /// grande des deux. `0` : rien ne bouge ni ne se voit.
    pub error: f32,
    /// Travail au niveau le plus grossier, dans l'unité du système (cellules, points…).
    pub work: f32,
}

/// Zones d'un système.
#[derive(Debug, Clone, Default)]
pub struct Zones {
    /// Logarithme de l'erreur demandée ; `-INFINITY` pour une place libre.
    pub(crate) error: Vec<f32>,
    pub(crate) work: Vec<f32>,
    level: Vec<u8>,
    before: Vec<u8>,
    fade: Vec<f32>,
    fresh: Vec<bool>,
    free: Vec<u32>,
    links: Vec<(u32, u32)>,
    /// Boîte de chaque zone dans le monde (milieu, demi-taille) ; vide tant que le système n'en
    /// donne pas.
    places: Vec<Option<(DVec3, Vec3)>>,
    fading: bool,
}

const FREE: f32 = f32::NEG_INFINITY;

impl Zones {
    /// Ajoute une zone, au calcul complet jusqu'au prochain partage.
    pub fn add(&mut self) -> ZoneId {
        if let Some(i) = self.free.pop() {
            let k = i as usize;
            (self.error[k], self.work[k]) = (-126.0, 0.0);
            (self.level[k], self.before[k], self.fade[k]) = (u8::MAX, u8::MAX, 1.0);
            self.fresh[k] = true;
            return ZoneId(i);
        }
        self.error.push(-126.0);
        self.work.push(0.0);
        self.level.push(u8::MAX);
        self.before.push(u8::MAX);
        self.fade.push(1.0);
        self.fresh.push(true);
        ZoneId(self.error.len() as u32 - 1)
    }

    /// Retire une zone et ses liens.
    pub fn remove(&mut self, zone: ZoneId) {
        let k = zone.0 as usize;
        if self.error.get(k).is_some_and(|e| *e != FREE) {
            (self.error[k], self.work[k]) = (FREE, 0.0);
            self.free.push(zone.0);
            if let Some(place) = self.places.get_mut(k) {
                *place = None;
            }
            self.links.retain(|(a, b)| *a != zone.0 && *b != zone.0);
        }
    }

    /// Retire toutes les zones.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Relie deux zones voisines : elles n'auront jamais plus d'un niveau d'écart, et une zone
    /// qui s'affine réveille donc ses voisines.
    pub fn link(&mut self, a: ZoneId, b: ZoneId) {
        self.links.push((a.0, b.0));
    }

    /// Nombre de zones.
    #[must_use]
    pub fn len(&self) -> usize {
        self.error.len() - self.free.len()
    }

    /// `true` s'il n'y en a aucune.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Ce que la zone demande maintenant.
    #[inline]
    pub fn set(&mut self, zone: ZoneId, need: Need) {
        let k = zone.0 as usize;
        if self.error.get(k).is_some_and(|e| *e != FREE) {
            self.error[k] = log2(need.error);
            self.work[k] = if need.work.is_finite() {
                need.work.max(0.0)
            } else {
                0.0
            };
        }
    }

    /// Dit où est la zone, pour la vue en couleurs : milieu de sa boîte dans le monde et
    /// demi-taille (m). Facultatif.
    pub fn place(&mut self, zone: ZoneId, middle: DVec3, half: Vec3) {
        let k = zone.0 as usize;
        if self.error.get(k).is_none_or(|e| *e == FREE) {
            return;
        }
        if self.places.len() <= k {
            self.places.resize(self.error.len(), None);
        }
        self.places[k] = Some((middle, half));
    }

    /// Boîte donnée à [`Self::place`].
    #[must_use]
    pub fn placed(&self, zone: ZoneId) -> Option<(DVec3, Vec3)> {
        self.places.get(zone.0 as usize).copied().flatten()
    }

    /// Relève la demande de la zone sans jamais la baisser (contact, coup, réveil).
    pub fn raise(&mut self, zone: ZoneId, error: f32) {
        if let Some(e) = self.error.get_mut(zone.0 as usize).filter(|e| **e != FREE) {
            *e = e.max(log2(error));
        }
    }

    /// Niveau à calculer, 0 pour le plus grossier.
    ///
    /// Une zone jamais partagée rend `u8::MAX` : le système la borne à son niveau le plus fin.
    #[must_use]
    pub fn level(&self, zone: ZoneId) -> u8 {
        self.level.get(zone.0 as usize).copied().unwrap_or(0)
    }

    /// Passage en cours : niveau quitté et part déjà faite, de 0 à 1. L'image mélange les deux.
    #[must_use]
    pub fn fade(&self, zone: ZoneId) -> (u8, f32) {
        let k = zone.0 as usize;
        match (self.before.get(k), self.fade.get(k)) {
            (Some(b), Some(f)) => (*b, *f),
            _ => (0, 1.0),
        }
    }

    /// Zones présentes, dans l'ordre de leurs places.
    pub fn ids(&self) -> impl Iterator<Item = ZoneId> + '_ {
        (0..self.error.len() as u32)
            .filter(|i| self.error[*i as usize] != FREE)
            .map(ZoneId)
    }

    /// Erreur restante de la zone à son niveau, en multiples de l'erreur tolérée.
    #[must_use]
    pub fn error(&self, zone: ZoneId, law: &Law) -> f32 {
        let k = zone.0 as usize;
        match self.error.get(k) {
            Some(e) if *e != FREE => exp2(*e) * law.error(self.level[k]),
            _ => 0.0,
        }
    }

    /// Donne à chaque zone le niveau que permet `tolerance` (en logarithme). `full` : tout au plus
    /// fin. `strict` : la place manque, une zone devenue inutilement fine cède tout de suite.
    pub(crate) fn assign(&mut self, law: &Law, tolerance: f32, full: bool, strict: bool, dt: f32) {
        let hold = if strict { 0.0 } else { HOLD };
        let step = dt / FADE;
        let finest = law.finest();
        if self.fading {
            self.fading = false;
            for f in &mut self.fade {
                if *f < 1.0 {
                    *f = (*f + step).min(1.0);
                    self.fading |= *f < 1.0;
                }
            }
        }
        for k in 0..self.error.len() {
            let error = self.error[k];
            if error == FREE {
                continue;
            }
            let now = self.level[k];
            let mut next = if full {
                finest
            } else {
                law.needed(error, tolerance)
            };
            if next < now && !self.fresh[k] && !full {
                next = law.needed(error, tolerance - hold).min(now);
            }
            if next != now {
                self.change(k, next);
            }
        }
        // Un niveau d'écart au plus entre voisines ; le détail gagne de proche en proche.
        for _ in 0..finest {
            let mut moved = false;
            for i in 0..self.links.len() {
                let (a, b) = (self.links[i].0 as usize, self.links[i].1 as usize);
                let (la, lb) = (self.level[a], self.level[b]);
                if la > lb + 1 {
                    self.change(b, la - 1);
                    moved = true;
                } else if lb > la + 1 {
                    self.change(a, lb - 1);
                    moved = true;
                }
            }
            if !moved {
                break;
            }
        }
    }

    fn change(&mut self, k: usize, next: u8) {
        if self.fresh[k] {
            // Première fois : rien à quitter.
            self.before[k] = next;
            self.fresh[k] = false;
        } else {
            self.before[k] = self.level[k];
            self.fade[k] = 0.0;
            self.fading = true;
        }
        self.level[k] = next;
    }
}
