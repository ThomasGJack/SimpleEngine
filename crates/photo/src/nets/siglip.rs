//! SigLIP 2 base (Google, 2025, licence Apache 2.0) : dit à quel point une image ressemble à
//! une phrase. Seule la moitié « image » tourne ici ; les phrases du moteur (matières, objets,
//! mises en garde) sont calculées une fois pour toutes par `tools/photo/phrases.py`.

use crate::PhotoError;
use crate::nets::triposr::patches;
use crate::nn::{Act, Compute, Heads, Weights};

/// Côté de l'image lue par le réseau.
pub const SIGLIP_SIZE: usize = 224;
const PATCH: usize = 16;
const DIM: usize = 768;

/// Regarde une image et en tire 768 nombres, comparables à ceux d'une phrase.
#[derive(Debug)]
pub struct Looker<'w> {
    weights: &'w Weights,
}

impl<'w> Looker<'w> {
    /// Prépare le réseau.
    ///
    /// # Errors
    /// [`PhotoError::Weights`] si le fichier est celui d'un autre réseau.
    pub fn new(weights: &'w Weights) -> Result<Self, PhotoError> {
        weights.read("vision_model.head.probe")?;
        Ok(Self { weights })
    }

    fn linear<C: Compute>(&self, c: &C, x: &C::T, name: &str) -> Result<C::T, PhotoError> {
        let w = c.weight(self.weights, &format!("vision_model.{name}.weight"))?;
        let b = c.weight(self.weights, &format!("vision_model.{name}.bias"))?;
        Ok(c.linear(x, &w, Some(&b)))
    }

    fn norm<C: Compute>(&self, c: &C, x: &C::T, name: &str) -> Result<C::T, PhotoError> {
        let s = c.weight(self.weights, &format!("vision_model.{name}.weight"))?;
        let b = c.weight(self.weights, &format!("vision_model.{name}.bias"))?;
        Ok(c.layer_norm(x, &s, &b, 1e-6))
    }

    /// Image `[3, 224, 224]` sRGB entre 0 et 1 → vecteur de longueur 1.
    ///
    /// # Errors
    /// [`PhotoError`] si un poids manque ou si la carte graphique lâche.
    pub fn look<C: Compute>(&self, c: &C, image: &[f32]) -> Result<Vec<f32>, PhotoError> {
        if image.len() != 3 * SIGLIP_SIZE * SIGLIP_SIZE {
            return Err(PhotoError::Request(format!(
                "image de {} nombres reçue, {} attendus",
                image.len(),
                3 * SIGLIP_SIZE * SIGLIP_SIZE
            )));
        }
        let image: Vec<f32> = image.iter().map(|v| v * 2.0 - 1.0).collect();
        let grid = SIGLIP_SIZE / PATCH;
        let cells = c.upload(
            &[grid * grid, 3 * PATCH * PATCH],
            patches(&image, SIGLIP_SIZE, PATCH),
        )?;
        let w = c.weight(
            self.weights,
            "vision_model.embeddings.patch_embedding.weight",
        )?;
        let w = c.reshape(w, &[DIM, 3 * PATCH * PATCH]);
        let b = c.weight(self.weights, "vision_model.embeddings.patch_embedding.bias")?;
        let pos = c.weight(
            self.weights,
            "vision_model.embeddings.position_embedding.weight",
        )?;
        let mut h = c.add(&c.linear(&cells, &w, Some(&b)), &pos);
        let heads = Heads {
            heads: 12,
            batch: 1,
            bias: None,
        };
        for i in 0..12 {
            let at = format!("encoder.layers.{i}");
            let y = self.norm(c, &h, &format!("{at}.layer_norm1"))?;
            let q = self.linear(c, &y, &format!("{at}.self_attn.q_proj"))?;
            let k = self.linear(c, &y, &format!("{at}.self_attn.k_proj"))?;
            let v = self.linear(c, &y, &format!("{at}.self_attn.v_proj"))?;
            let y = c.attention(&q, &k, &v, heads);
            h = c.add(
                &h,
                &self.linear(c, &y, &format!("{at}.self_attn.out_proj"))?,
            );
            let y = self.norm(c, &h, &format!("{at}.layer_norm2"))?;
            let y = c.act(
                &self.linear(c, &y, &format!("{at}.mlp.fc1"))?,
                Act::GeluTanh,
            );
            h = c.add(&h, &self.linear(c, &y, &format!("{at}.mlp.fc2"))?);
        }
        let h = self.norm(c, &h, "post_layernorm")?;
        // Résumé de l'image par une seule question apprise.
        let (_, probe) = self.weights.read("vision_model.head.probe")?;
        let probe = c.upload(&[1, DIM], probe)?;
        let (_, w) = self
            .weights
            .read("vision_model.head.attention.in_proj_weight")?;
        let (_, b) = self
            .weights
            .read("vision_model.head.attention.in_proj_bias")?;
        let part = |x: &C::T, p: usize| -> Result<C::T, PhotoError> {
            let w = c.upload(&[DIM, DIM], w[p * DIM * DIM..(p + 1) * DIM * DIM].to_vec())?;
            let b = c.upload(&[DIM], b[p * DIM..(p + 1) * DIM].to_vec())?;
            Ok(c.linear(x, &w, Some(&b)))
        };
        let y = c.attention(&part(&probe, 0)?, &part(&h, 1)?, &part(&h, 2)?, heads);
        let h = self.linear(c, &y, "head.attention.out_proj")?;
        let y = self.norm(c, &h, "head.layernorm")?;
        let y = c.act(&self.linear(c, &y, "head.mlp.fc1")?, Act::GeluTanh);
        let h = c.add(&h, &self.linear(c, &y, "head.mlp.fc2")?);
        let mut out = c.download(&h)?;
        c.check()?;
        let len = out.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-12);
        for v in &mut out {
            *v /= len;
        }
        Ok(out)
    }
}
