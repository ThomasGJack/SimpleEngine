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

/// Ce que voit SigLIP de l'objet détouré, sur fond blanc, avec un peu de marge.
///
/// # Errors
/// [`PhotoError`] si un poids manque ou si la carte graphique lâche.
pub fn look_at<C: Compute>(
    c: &C,
    net: &Looker<'_>,
    p: &Picture,
    mask: &[u8],
) -> Result<Vec<f32>, PhotoError> {
    let (w, h) = (p.size[0] as usize, p.size[1] as usize);
    let (mut lo, mut hi) = ([w, h], [0, 0]);
    for (i, _) in mask.iter().enumerate().filter(|(_, m)| **m > 127) {
        let q = [i % w, i / w];
        for k in 0..2 {
            lo[k] = lo[k].min(q[k]);
            hi[k] = hi[k].max(q[k] + 1);
        }
    }
    if hi[0] <= lo[0] {
        return look(c, net, p, [0.0; 2], [w as f32, h as f32]);
    }
    let mut data = p.data.clone();
    for (px, m) in data.as_chunks_mut::<3>().0.iter_mut().zip(mask) {
        let a = f32::from(*m) / 255.0;
        *px = px.map(|v| (f32::from(v) * a + 255.0 * (1.0 - a)) as u8);
    }
    let alone = Picture {
        size: p.size,
        data,
        focal: None,
    };
    let span = (hi[0] - lo[0]).max(hi[1] - lo[1]) as f32 * 1.15;
    let at = [0, 1].map(|k| (lo[k] + hi[k]) as f32 * 0.5 - span * 0.5);
    // Le carré peut dépasser de la photo : le bord, blanc, se répète.
    look(c, net, &alone, at, [span; 2])
}
