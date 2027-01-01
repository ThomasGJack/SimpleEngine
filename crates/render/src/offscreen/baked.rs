//! Calcul de la lumière d'un décor fixe ([`Baker`]) avec le tracé de chemins de la référence.

use super::{MeterSettings, OffscreenRenderer};
use crate::{BakeProgress, BakedLight, Baker, Frame3d, LightProbe, RenderError};

impl OffscreenRenderer {
    /// Mène `baker` jusqu'au bout pour la scène de `frame`, qui ne doit montrer que le décor fixe.
    /// `tell` reçoit l'avancement et répond faux pour arrêter : le résultat est alors `None`.
    ///
    /// # Errors
    /// [`RenderError::RayTracingUnavailable`] sans lancer de rayons, [`RenderError::Reference`] si
    /// la scène est vide.
    pub fn bake_light(
        &mut self,
        frame: &Frame3d<'_>,
        mut baker: Baker,
        tell: &mut dyn FnMut(BakeProgress) -> bool,
    ) -> Result<Option<BakedLight>, RenderError> {
        let mut frame = frame.clone();
        // La scène se mesure sans son ancien calcul, et sans préparer d'effets inutiles.
        frame.baked = None;
        self.hold_scene(&frame)?;
        while self.bake_some(&mut baker, frame.origin)? {
            if !tell(baker.progress()) {
                return Ok(None);
            }
        }
        Ok(Some(baker.finish(frame.light_key())))
    }

    /// Une série de mesures ; faux quand tout est mesuré.
    fn bake_some(&mut self, baker: &mut Baker, origin: glam::DVec3) -> Result<bool, RenderError> {
        let Some(request) = baker.next() else {
            return Ok(false);
        };
        let shift = (baker.origin() - origin).as_vec3();
        let probes: Vec<LightProbe> = request.probes.iter().map(|p| p.moved(shift)).collect();
        let wanted = baker.settings();
        let settings = MeterSettings {
            bounces: &[],
            precision: wanted.precision,
            max_samples: if request.rough { 1 } else { 1 << 15 },
        };
        // Beaucoup de points ont une lumière calme : mille tirages leur suffisent souvent.
        let batch = if request.rough { 1 } else { 2 };
        let lights = self.measure_some(&probes, wanted.bounces, &settings, batch)?;
        baker.accept(&lights);
        Ok(true)
    }
}
