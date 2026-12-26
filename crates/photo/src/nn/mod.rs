//! Petit moteur de réseaux de neurones : mêmes opérations sur le processeur ([`Cpu`], la
//! référence) et sur la carte graphique ([`Gpu`], le chemin rapide). Les réseaux de
//! [`crate::nets`] sont écrits une seule fois, par-dessus [`Compute`].

pub(crate) mod cpu;
mod gpu;
pub(crate) mod weights;

pub use cpu::{Array, Cpu};
pub use gpu::Gpu;
pub use weights::Weights;

use crate::PhotoError;

/// Fonction appliquée à chaque nombre.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    /// `max(x, 0)`.
    Relu,
    /// GELU exacte (fonction d'erreur).
    Gelu,
    /// GELU approchée par `tanh` (SigLIP).
    GeluTanh,
    /// `x · sigmoïde(x)`.
    Silu,
    /// Sigmoïde.
    Sigmoid,
}

/// Réglages d'une attention par paquets.
#[derive(Debug)]
pub struct Heads<'a, T> {
    /// Nombre de têtes.
    pub heads: usize,
    /// Nombre de paquets indépendants (fenêtres).
    pub batch: usize,
    /// Biais ajouté aux scores : `[sortes, têtes, n, m]`, et la sorte de chaque paquet.
    pub bias: Option<(&'a T, &'a [u32])>,
}

impl<T> Clone for Heads<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Heads<'_, T> {}

/// Opérations des réseaux. Les jetons sont rangés `[n, canaux]`, les images
/// `[canaux, hauteur, largeur]`.
pub trait Compute {
    /// Tableau de nombres, là où le calcul se fait.
    type T: Clone;

    /// Envoie des nombres.
    ///
    /// # Errors
    /// [`PhotoError::Gpu`] si la mémoire manque.
    fn upload(&self, shape: &[usize], data: Vec<f32>) -> Result<Self::T, PhotoError>;
    /// Rapatrie des nombres.
    ///
    /// # Errors
    /// [`PhotoError::Gpu`] si la carte graphique a cessé de répondre.
    fn download(&self, x: &Self::T) -> Result<Vec<f32>, PhotoError>;
    /// Dimensions.
    fn shape<'a>(&self, x: &'a Self::T) -> &'a [usize];
    /// Mêmes nombres, autres dimensions (même total).
    #[must_use]
    fn reshape(&self, x: Self::T, shape: &[usize]) -> Self::T;

    /// `x · wᵀ + b` : `x [n, c]`, `w [o, c]`, `b [o]`.
    fn linear(&self, x: &Self::T, w: &Self::T, b: Option<&Self::T>) -> Self::T;
    /// Normalisation de chaque ligne, puis échelle et décalage par canal.
    fn layer_norm(&self, x: &Self::T, scale: &Self::T, bias: &Self::T, eps: f32) -> Self::T;
    /// Attention : `q [paquets·n, c]`, `k` et `v` `[paquets·m, c]`.
    fn attention(&self, q: &Self::T, k: &Self::T, v: &Self::T, h: Heads<'_, Self::T>) -> Self::T;
    /// Applique `act` partout.
    fn act(&self, x: &Self::T, act: Act) -> Self::T;
    /// GEGLU : première moitié des canaux × GELU de la seconde.
    fn geglu(&self, x: &Self::T) -> Self::T;
    /// Somme, terme à terme.
    fn add(&self, a: &Self::T, b: &Self::T) -> Self::T;
    /// `x [c, h, w]` × une image `[1, h, w]`.
    fn mask(&self, x: &Self::T, m: &Self::T) -> Self::T;
    /// `x [c, …] · scale[c] + bias[c]`.
    fn affine(&self, x: &Self::T, scale: &Self::T, bias: &Self::T) -> Self::T;
    /// Lignes et colonnes échangées.
    fn transpose(&self, x: &Self::T) -> Self::T;
    /// Lignes choisies de `x [n, c]` (`u32::MAX` : ligne de zéros).
    fn rows(&self, x: &Self::T, index: &[u32]) -> Self::T;
    /// Met bout à bout des tableaux `[c, …]` selon la première dimension.
    fn concat(&self, parts: &[&Self::T]) -> Self::T;
    /// Convolution à pas 1 : `w [o, c, k, k]`, bords à zéro de `pad`.
    fn conv(&self, x: &Self::T, w: &Self::T, b: Option<&Self::T>, pad: usize) -> Self::T;
    /// Convolution déformable modulée : décalages `[2·k², h, w]` (dy, dx) et poids
    /// `[k², h, w]` par pixel.
    fn deform_conv(
        &self,
        x: &Self::T,
        offsets: &Self::T,
        weights: &Self::T,
        w: &Self::T,
        pad: usize,
    ) -> Self::T;
    /// Agrandit ou réduit une image, coins alignés.
    fn resize(&self, x: &Self::T, h: usize, w: usize) -> Self::T;

    /// Vérifie que le calcul s'est bien passé (carte graphique perdue, mémoire pleine).
    ///
    /// # Errors
    /// [`PhotoError::Gpu`].
    fn check(&self) -> Result<(), PhotoError>;

    /// Lit un tenseur de poids et l'envoie.
    ///
    /// # Errors
    /// [`PhotoError::Weights`] s'il est absent.
    fn weight(&self, w: &Weights, name: &str) -> Result<Self::T, PhotoError> {
        let (shape, data) = w.read(name)?;
        self.upload(&shape, data)
    }
}
