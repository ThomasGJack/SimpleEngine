//! Liste d'objets qui retient ce qu'on y change (« Rémanence »).
//!
//! D'une image à l'autre, presque tous les objets d'une scène sont les mêmes. Le moteur de rendu
//! ne peut pas le savoir sans tout relire, ce qui coûtait plus que dessiner. Cette liste le lui
//! dit : toute écriture passe par elle, et elle note la place de l'objet touché. Deux listes de même
//! [`InstanceList::base`] ont les mêmes objets, sauf aux places notées par l'une ou par l'autre.

use std::ops::{Deref, Index, IndexMut};
use std::slice::SliceIndex;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::ModelInstance;

/// Numéro jamais donné deux fois. 0 : contenu inconnu.
fn fresh_base() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Objets à dessiner, avec les places changées depuis un contenu de référence. Se lit comme une
/// tranche ; une copie garde la même référence.
#[derive(Debug, Clone)]
pub struct InstanceList {
    items: Vec<ModelInstance>,
    base: u64,
    /// Places changées depuis la référence, une seule fois chacune.
    touched: Vec<u32>,
    /// Un bit par place notée dans `touched`.
    noted: Vec<u64>,
    /// Référence d'avant [`Self::settle`], et ce qui en différait alors.
    before: Option<(u64, Arc<[u32]>)>,
}

impl Default for InstanceList {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            base: fresh_base(),
            touched: Vec::new(),
            noted: Vec::new(),
            before: None,
        }
    }
}

impl InstanceList {
    fn note(&mut self, place: usize) {
        let word = place / 64;
        if self.noted.len() <= word {
            self.noted.resize(word + 1, 0);
        }
        let bit = 1 << (place % 64);
        if self.noted[word] & bit == 0 {
            self.noted[word] |= bit;
            self.touched.push(place as u32);
        }
    }

    /// Le contenu actuel des `len` premières places devient la référence. Qui connaissait celle
    /// d'avant sait encore ce qui en diffère.
    pub fn settle(&mut self, len: usize) {
        let touched = self.touched.as_slice().into();
        self.before = Some((std::mem::replace(&mut self.base, fresh_base()), touched));
        self.touched.clear();
        self.noted.clear();
        for place in len..self.items.len() {
            self.note(place);
        }
    }

    /// Numéro du contenu de référence.
    #[must_use]
    pub fn base(&self) -> u64 {
        self.base
    }

    /// Places qui peuvent différer de la référence, sans ordre ; certaines peuvent dépasser la
    /// fin d'une liste raccourcie.
    #[must_use]
    pub fn touched(&self) -> &[u32] {
        &self.touched
    }

    /// Devient une copie de `other`. Quand les deux ont la même référence, seules les places
    /// changées sont recopiées.
    pub fn follow(&mut self, other: &Self) {
        let Some(places) = Unchanged::from(other).since(self.base) else {
            self.clone_from(other);
            return;
        };
        self.items.truncate(other.items.len());
        let (shared, more) = other.items.split_at(self.items.len());
        for &k in self.touched.iter().chain(places.into_iter().flatten()) {
            let k = k as usize;
            if let (Some(to), Some(from)) = (self.items.get_mut(k), shared.get(k)) {
                *to = *from;
            }
        }
        self.items.extend_from_slice(more);
        self.base = other.base;
        self.touched.clone_from(&other.touched);
        self.noted.clone_from(&other.noted);
        self.before.clone_from(&other.before);
    }

    /// Places communes aux deux listes où elles peuvent différer, triées ; `None` : aucune
    /// référence commune, tout est à comparer.
    #[must_use]
    pub fn may_differ(&self, other: &Self) -> Option<Vec<u32>> {
        let (mine, theirs) = (Unchanged::from(self), Unchanged::from(other));
        let (places, rest) = match theirs.since(self.base) {
            Some(places) => (places, mine.touched),
            None => (mine.since(other.base)?, theirs.touched),
        };
        let shared = self.len().min(other.len());
        let mut places: Vec<u32> = (places.into_iter().flatten().chain(rest))
            .copied()
            .filter(|k| (*k as usize) < shared)
            .collect();
        places.sort_unstable();
        places.dedup();
        Some(places)
    }

    /// Ajoute un objet à la fin.
    pub fn push(&mut self, instance: ModelInstance) {
        self.note(self.items.len());
        self.items.push(instance);
    }

    /// Objet de la place `place`, pour le changer.
    pub fn get_mut(&mut self, place: usize) -> Option<&mut ModelInstance> {
        if place < self.items.len() {
            self.note(place);
        }
        self.items.get_mut(place)
    }

    /// Met `instance` à `place` et décale d'un rang les objets de `place` jusqu'à `hole`, dont
    /// l'objet est perdu. `hole` : après `place`, au plus la fin de la liste.
    pub fn shift_in(&mut self, place: usize, hole: usize, instance: ModelInstance) {
        if hole >= self.items.len() {
            self.items.push(instance);
        }
        for k in place..=hole {
            self.note(k);
        }
        if let Some(moved) = self.items.get_mut(place..=hole) {
            moved.rotate_right(1);
            moved[0] = instance;
        }
    }

    /// Échange deux objets.
    pub fn swap(&mut self, a: usize, b: usize) {
        if a != b {
            self.note(a);
            self.note(b);
            self.items.swap(a, b);
        }
    }

    /// Ne garde que les `len` premiers objets.
    pub fn truncate(&mut self, len: usize) {
        self.items.truncate(len);
    }

    /// Vide la liste en gardant sa mémoire.
    pub fn clear(&mut self) {
        *self = Self {
            items: std::mem::take(&mut self.items),
            ..Self::default()
        };
        self.items.clear();
    }

    /// Prévoit la place de `more` objets de plus.
    pub fn reserve(&mut self, more: usize) {
        self.items.reserve(more);
    }
}

impl Deref for InstanceList {
    type Target = [ModelInstance];

    fn deref(&self) -> &[ModelInstance] {
        &self.items
    }
}

impl<I: SliceIndex<[ModelInstance]>> Index<I> for InstanceList {
    type Output = I::Output;

    fn index(&self, index: I) -> &I::Output {
        &self.items[index]
    }
}

impl IndexMut<usize> for InstanceList {
    fn index_mut(&mut self, place: usize) -> &mut ModelInstance {
        self.note(place);
        &mut self.items[place]
    }
}

impl Extend<ModelInstance> for InstanceList {
    fn extend<T: IntoIterator<Item = ModelInstance>>(&mut self, more: T) {
        for instance in more {
            self.push(instance);
        }
    }
}

impl FromIterator<ModelInstance> for InstanceList {
    fn from_iter<T: IntoIterator<Item = ModelInstance>>(items: T) -> Self {
        Vec::from_iter(items).into()
    }
}

impl From<Vec<ModelInstance>> for InstanceList {
    fn from(items: Vec<ModelInstance>) -> Self {
        Self {
            items,
            ..Self::default()
        }
    }
}

impl<'a> IntoIterator for &'a InstanceList {
    type Item = &'a ModelInstance;
    type IntoIter = std::slice::Iter<'a, ModelInstance>;

    fn into_iter(self) -> Self::IntoIter {
        self.items.iter()
    }
}

impl IntoIterator for InstanceList {
    type Item = ModelInstance;
    type IntoIter = std::vec::IntoIter<ModelInstance>;

    fn into_iter(self) -> Self::IntoIter {
        self.items.into_iter()
    }
}

impl PartialEq for InstanceList {
    fn eq(&self, other: &Self) -> bool {
        self.items == other.items
    }
}

/// Ce que [`super::Frame3d`] sait des objets restés en place. Ne vaut que pour la tranche dont il
/// vient : une image copiée avec d'autres objets le garde sans danger.
#[derive(Debug, Clone, Copy)]
pub struct Unchanged<'a> {
    of: &'a [ModelInstance],
    base: u64,
    touched: &'a [u32],
    before: Option<(u64, &'a [u32])>,
}

impl<'a> From<&'a InstanceList> for Unchanged<'a> {
    fn from(list: &'a InstanceList) -> Self {
        Self {
            of: list,
            base: list.base,
            touched: &list.touched,
            before: list
                .before
                .as_ref()
                .map(|(base, touched)| (*base, &**touched)),
        }
    }
}

impl<'a> Unchanged<'a> {
    /// `instances` est bien la liste décrite.
    pub(super) fn describes(&self, instances: &[ModelInstance]) -> bool {
        std::ptr::eq(self.of, instances)
    }

    /// Référence et places qui en diffèrent.
    pub(super) fn state(&self) -> (u64, &'a [u32]) {
        (self.base, self.touched)
    }

    /// Places qui peuvent différer de la référence `known`, si elle est encore connue.
    pub(super) fn since(&self, known: u64) -> Option<[&'a [u32]; 2]> {
        match self.before {
            _ if known == self.base => Some([self.touched, &[]]),
            Some((base, earlier)) if known == base => Some([self.touched, earlier]),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use glam::{Mat4, Vec3};

    use super::*;
    use crate::ModelId;

    fn object(x: f32) -> ModelInstance {
        ModelInstance::new(ModelId(0), Mat4::from_translation(Vec3::X * x))
    }

    /// Deux listes de même référence ne diffèrent qu'aux places notées, quoi qu'on leur fasse.
    #[test]
    fn same_base_means_same_objects_elsewhere() {
        let mut a: InstanceList = (0..200).map(|i| object(i as f32)).collect();
        let mut seed = 7_u32;
        let mut draw = |n: usize| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as usize % n
        };
        let mut b = a.clone();
        for step in 0..2000 {
            let (len, x) = (a.len(), 1000.0 + step as f32);
            match draw(10) {
                0 => a.push(object(x)),
                1 => a.truncate(len - draw(3)),
                2 => a.swap(draw(len), draw(len)),
                3 => a[draw(len)] = object(x),
                4 => a.extend([object(x), object(x + 0.5)]),
                5 if draw(20) == 0 => a.settle(len - draw(5)),
                6 => b = a.clone(),
                7 => {
                    let (x, y) = (draw(len), draw(len + 1));
                    a.shift_in(x.min(y), x.max(y), object(x as f32 + 0.25));
                }
                _ => {
                    if let Some(o) = a.get_mut(draw(len + 2)) {
                        *o = object(x);
                    }
                }
            }
            let mut copy = b.clone();
            copy.follow(&a);
            assert_eq!(copy, a, "étape {step}");
            assert_eq!(copy.touched(), a.touched());
            for places in [a.may_differ(&b), b.may_differ(&a)].into_iter().flatten() {
                for (i, (p, q)) in a.iter().zip(&b).enumerate() {
                    let noted = places.contains(&(i as u32));
                    assert!(p == q || noted, "étape {step}, place {i}");
                }
            }
        }
    }
}
