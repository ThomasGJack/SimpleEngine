//! Détourer l'objet d'une photo, et regarder ce que c'est.

use crate::nets::{Cutout, Looker, SIGLIP_SIZE};
use crate::nn::Compute;
use crate::{PhotoError, Picture};

const SIDE: u32 = 1024;

/// Présence de l'objet (0 à 255) en chaque pixel d'une photo.
///
/// # Errors
/// [`PhotoError`] si un poids manque ou si la carte graphique lâche.
pub fn trim<C: Compute>(c: &C, net: &Cutout<'_>, p: &Picture) -> Result<Vec<u8>, PhotoError> {
    let [w, h] = p.size;
    let small = p.crop([0.0; 2], [w as f32, h as f32], [SIDE; 2]);
    let mask = net.mask(c, &Picture::planes(&small))?;
    let mask = Picture {
        size: [SIDE; 2],
        data: mask
            .iter()
            .flat_map(|v| [(v * 255.0).round() as u8; 3])
            .collect(),
        focal: None,
    };
    let big = mask.crop([0.0; 2], [SIDE as f32; 2], p.size);
    Ok(big.iter().step_by(3).copied().collect())
}

/// Ce que voit SigLIP dans le rectangle `[at, at + span]` d'une photo : 768 nombres, longueur 1.
///
/// # Errors
/// [`PhotoError`] si un poids manque ou si la carte graphique lâche.
pub fn look<C: Compute>(
    c: &C,
    net: &Looker<'_>,
    p: &Picture,
    at: [f32; 2],
    span: [f32; 2],
) -> Result<Vec<f32>, PhotoError> {
    let small = p.crop(at, span, [SIGLIP_SIZE as u32; 2]);
    net.look(c, &Picture::planes(&small))
}
