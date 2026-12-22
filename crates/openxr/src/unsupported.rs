//! Plateformes sans OpenXR sur Vulkan (macOS…) : même API, ouverture refusée clairement.

use std::convert::Infallible;

use se_render::{EyeImage, GpuContext};
use se_xr::{Hand, XrDevice, XrError, XrFrame};

use crate::{HeadsetInfo, XrStep};

/// Casque réel : impossible à ouvrir sur cette plateforme.
pub struct OpenXrHeadset(Infallible);

impl OpenXrHeadset {
    /// Refuse l'ouverture.
    ///
    /// # Errors
    /// Toujours : OpenXR demande Windows ou Linux.
    pub fn open(_app: &str, _resolution_scale: f32) -> Result<Self, XrError> {
        Err(XrError::Device(
            "OpenXR n'est disponible que sous Windows et Linux ; essayer --vr-simulated".into(),
        ))
    }

    /// Jamais appelé.
    #[must_use]
    pub fn info(&self) -> &HeadsetInfo {
        match self.0 {}
    }

    /// Jamais appelé.
    #[must_use]
    pub fn gpu(&self) -> &GpuContext {
        match self.0 {}
    }

    /// Jamais appelé.
    ///
    /// # Errors
    /// Jamais.
    pub fn begin_frame(&mut self) -> Result<XrStep, XrError> {
        match self.0 {}
    }

    /// Jamais appelé.
    ///
    /// # Errors
    /// Jamais.
    pub fn acquire(&mut self) -> Result<[EyeImage; 2], XrError> {
        match self.0 {}
    }

    /// Jamais appelé.
    ///
    /// # Errors
    /// Jamais.
    pub fn submit(&mut self) -> Result<(), XrError> {
        match self.0 {}
    }

    /// Jamais appelé.
    pub fn request_exit(&mut self) {
        match self.0 {}
    }
}

impl XrDevice for OpenXrHeadset {
    fn name(&self) -> String {
        match self.0 {}
    }

    fn poll(&mut self) -> Result<XrFrame, XrError> {
        match self.0 {}
    }

    fn haptic(&mut self, _hand: Hand, _strength: f32, _seconds: f32) {
        match self.0 {}
    }
}
