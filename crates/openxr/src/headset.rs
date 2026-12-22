//! Session OpenXR : cycle de vie, rythme du casque, yeux, envoi des images.

use std::time::Duration;

use openxr as xr;
use se_render::{EyeImage, GpuContext};
use se_xr::{EyeFov, Hand, TrackedEye, XrDevice, XrError, XrFrame, XrPose};

use crate::input::{Controllers, locate, pose};
use crate::{HeadsetInfo, XrStep, vulkan};

const VIEWS: xr::ViewConfigurationType = xr::ViewConfigurationType::PRIMARY_STEREO;
/// Hauteur des yeux supposée quand le runtime ne connaît pas le sol (m).
const ASSUMED_EYE_HEIGHT: f32 = 1.6;
/// Attente entre deux regards sur une session qui n'a pas encore commencé.
const IDLE_WAIT: Duration = Duration::from_millis(10);

/// Images d'un œil, fournies par le runtime.
struct EyeChain {
    images: Vec<EyeImage>,
    current: Option<usize>,
    chain: xr::Swapchain<xr::Vulkan>,
    size: (u32, u32),
}

/// Image commencée, pas encore envoyée.
struct Pending {
    time: xr::Time,
    views: [xr::View; 2],
}

/// Un casque réel ouvert par OpenXR.
///
/// L'ordre des champs compte : images, espaces et actions, puis session, puis GPU (le
/// périphérique Vulkan doit survivre à la session).
pub struct OpenXrHeadset {
    eyes: [EyeChain; 2],
    pending: Option<Pending>,
    controllers: Controllers,
    space: xr::Space,
    head: xr::Space,
    /// Ajouté aux hauteurs quand l'espace de jeu part de la tête.
    lift: f32,
    stream: xr::FrameStream<xr::Vulkan>,
    waiter: xr::FrameWaiter,
    session: xr::Session<xr::Vulkan>,
    instance: xr::Instance,
    blend: xr::EnvironmentBlendMode,
    running: bool,
    exit: bool,
    last: XrFrame,
    info: HeadsetInfo,
    gpu: GpuContext,
}

fn fail(what: &str, e: xr::sys::Result) -> XrError {
    XrError::Device(format!("{what} : {e}"))
}

impl OpenXrHeadset {
    /// Ouvre le casque actif de la machine pour le jeu `app`. `resolution_scale` multiplie
    /// la définition conseillée par le casque (`xr.toml`).
    ///
    /// # Errors
    /// Pas de runtime OpenXR, casque débranché ou éteint, carte graphique incompatible.
    pub fn open(app: &str, resolution_scale: f32) -> Result<Self, XrError> {
        let entry = crate::runtime::entry()?;
        let available = entry
            .enumerate_extensions()
            .map_err(|e| fail("runtime OpenXR injoignable (est-il lancé ?)", e))?;
        if !available.khr_vulkan_enable2 {
            return Err(XrError::Device(
                "ce runtime OpenXR ne gère pas Vulkan (XR_KHR_vulkan_enable2) : choisir SteamVR \
                 comme runtime OpenXR par défaut"
                    .into(),
            ));
        }
        let mut extensions = xr::ExtensionSet::default();
        extensions.khr_vulkan_enable2 = true;
        extensions.ext_local_floor = available.ext_local_floor;
        let instance = entry
            .create_instance(
                &xr::ApplicationInfo {
                    application_name: &short_name(app),
                    application_version: 1,
                    engine_name: "SimpleEngine",
                    engine_version: 1,
                    api_version: xr::Version::new(1, 0, 0),
                },
                &extensions,
                &[],
                &(),
            )
            .map_err(|e| fail("runtime OpenXR injoignable (est-il lancé ?)", e))?;
        let runtime = instance
            .properties()
            .map(|p| format!("{} {}", p.runtime_name, p.runtime_version))
            .unwrap_or_else(|_| "inconnu".into());
        let system = instance
            .system(xr::FormFactor::HEAD_MOUNTED_DISPLAY)
            .map_err(|e| {
                fail(
                    &format!("aucun casque détecté par « {runtime} » (branché et allumé ?)"),
                    e,
                )
            })?;
        let system_name = instance
            .system_properties(system)
            .map_or_else(|_| "casque inconnu".into(), |p| p.system_name);
        let blends = instance
            .enumerate_environment_blend_modes(system, VIEWS)
            .map_err(|e| fail("modes d'affichage du casque", e))?;
        let blend = blends
            .iter()
            .copied()
            .find(|b| *b == xr::EnvironmentBlendMode::OPAQUE)
            .or_else(|| blends.first().copied())
            .unwrap_or(xr::EnvironmentBlendMode::OPAQUE);
        let configs = instance
            .enumerate_view_configuration_views(system, VIEWS)
            .map_err(|e| fail("écrans du casque", e))?;
        let [left, right] = configs.as_slice() else {
            return Err(XrError::Device(format!(
                "le casque annonce {} vues, le moteur en attend 2",
                configs.len()
            )));
        };

        let (gpu, binding) = vulkan::open_gpu(&instance, system)?;
        let (session, waiter, stream) = vulkan::create_session(&instance, system, &binding)?;
        let eyes = [
            EyeChain::new(&gpu, &session, eye_size(left, resolution_scale, &gpu))?,
            EyeChain::new(&gpu, &session, eye_size(right, resolution_scale, &gpu))?,
        ];
        let (space, lift, space_name) = play_space(&session, extensions.ext_local_floor)?;
        let head = session
            .create_reference_space(xr::ReferenceSpaceType::VIEW, xr::Posef::IDENTITY)
            .map_err(|e| fail("suivi de la tête", e))?;
        let controllers = Controllers::new(&instance, &session)?;
        let info = HeadsetInfo {
            system: system_name,
            runtime,
            eye_size: eyes[0].size,
            space: space_name,
        };
        Ok(Self {
            eyes,
            pending: None,
            controllers,
            space,
            head,
            lift,
            stream,
            waiter,
            session,
            instance,
            blend,
            running: false,
            exit: false,
            last: XrFrame::default(),
            info,
            gpu,
        })
    }

    /// Nom du casque, runtime, taille des images.
    #[must_use]
    pub fn info(&self) -> &HeadsetInfo {
        &self.info
    }

    /// GPU du casque : le moteur de rendu doit utiliser celui-ci.
    #[must_use]
    pub fn gpu(&self) -> &GpuContext {
        &self.gpu
    }

    /// Attend le moment de préparer l'image suivante, puis lit la tête, les yeux et les
    /// manettes à l'instant où elle sera affichée. Une image commencée et jamais envoyée est
    /// rendue vide au casque.
    ///
    /// # Errors
    /// Session perdue (casque débranché, runtime fermé).
    pub fn begin_frame(&mut self) -> Result<XrStep, XrError> {
        self.cancel()?;
        self.poll_events()?;
        if self.exit {
            return Ok(XrStep::Exit);
        }
        if !self.running {
            std::thread::sleep(IDLE_WAIT);
            return Ok(XrStep::Hidden);
        }
        let state = self
            .waiter
            .wait()
            .map_err(|e| fail("rythme du casque", e))?;
        self.stream
            .begin()
            .map_err(|e| fail("début de l'image", e))?;
        let time = state.predicted_display_time;
        let mut frame = self.last;
        frame.controllers = self.controllers.read(&self.session, &self.space, time)?;
        for hand in &mut frame.controllers {
            hand.pose.position.y += self.lift;
        }
        let head = locate(&self.head, &self.space, time)?;
        frame.head_tracked = head.is_some();
        if let Some(head) = head {
            frame.head = self.lifted(head);
        }
        let (flags, views) = self
            .session
            .locate_views(VIEWS, time, &self.space)
            .map_err(|e| fail("position des yeux", e))?;
        let valid = flags
            .contains(xr::ViewStateFlags::POSITION_VALID | xr::ViewStateFlags::ORIENTATION_VALID);
        let views = <[xr::View; 2]>::try_from(views).ok().filter(|_| valid);
        if let Some(views) = views {
            frame.eyes = Some(views.map(|v| TrackedEye {
                pose: self.lifted(pose(v.pose)),
                fov: EyeFov {
                    left: v.fov.angle_left,
                    right: v.fov.angle_right,
                    up: v.fov.angle_up,
                    down: v.fov.angle_down,
                },
            }));
        }
        self.last = frame;
        match views.filter(|_| state.should_render) {
            Some(views) => {
                self.pending = Some(Pending { time, views });
                Ok(XrStep::Render(frame))
            }
            None => {
                self.end(time, &[])?;
                Ok(XrStep::Hidden)
            }
        }
    }

    fn lifted(&self, mut pose: XrPose) -> XrPose {
        pose.position.y += self.lift;
        pose
    }

    /// Images à dessiner pour les deux yeux (gauche, droit). À appeler après
    /// [`XrStep::Render`].
    ///
    /// # Errors
    /// Aucune image commencée, session perdue.
    pub fn acquire(&mut self) -> Result<[EyeImage; 2], XrError> {
        if self.pending.is_none() {
            return Err(XrError::Device(
                "acquire() demande une image commencée par begin_frame()".into(),
            ));
        }
        Ok([self.eyes[0].acquire()?, self.eyes[1].acquire()?])
    }

    /// Envoie les deux yeux au casque. Les dessins doivent déjà être soumis au GPU.
    ///
    /// # Errors
    /// Aucune image commencée, session perdue.
    pub fn submit(&mut self) -> Result<(), XrError> {
        if self.eyes.iter().any(|e| e.current.is_none()) {
            return Err(XrError::Device(
                "submit() demande les images données par acquire()".into(),
            ));
        }
        let Some(Pending { time, views }) = self.pending.take() else {
            return Err(XrError::Device(
                "submit() demande une image commencée par begin_frame()".into(),
            ));
        };
        self.release_images()?;
        let layer_views: [_; 2] = std::array::from_fn(|i| {
            let eye = &self.eyes[i];
            xr::CompositionLayerProjectionView::new()
                .pose(views[i].pose)
                .fov(views[i].fov)
                .sub_image(
                    xr::SwapchainSubImage::new()
                        .swapchain(&eye.chain)
                        .image_array_index(0)
                        .image_rect(xr::Rect2Di {
                            offset: xr::Offset2Di { x: 0, y: 0 },
                            extent: xr::Extent2Di {
                                width: eye.size.0 as i32,
                                height: eye.size.1 as i32,
                            },
                        }),
                )
        });
        let layer = xr::CompositionLayerProjection::new()
            .space(&self.space)
            .views(&layer_views);
        self.stream
            .end(time, self.blend, &[&layer])
            .map_err(|e| fail("envoi de l'image au casque", e))
    }

    /// Rend au runtime les images prises, dans l'état qu'il attend (cible de couleur).
    fn release_images(&mut self) -> Result<(), XrError> {
        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("se_openxr.release"),
            });
        let taken = self
            .eyes
            .iter()
            .filter_map(|e| e.current.map(|i| &e.images[i].texture));
        encoder.transition_resources(
            std::iter::empty(),
            taken.map(|texture| wgpu::TextureTransition {
                texture,
                selector: None,
                state: wgpu::TextureUses::COLOR_TARGET,
            }),
        );
        self.gpu.queue.submit([encoder.finish()]);
        for eye in &mut self.eyes {
            if eye.current.take().is_some() {
                eye.chain
                    .release_image()
                    .map_err(|e| fail("image d'un œil", e))?;
            }
        }
        Ok(())
    }

    /// Termine sans rien afficher une image commencée et jamais envoyée.
    fn cancel(&mut self) -> Result<(), XrError> {
        let Some(pending) = self.pending.take() else {
            return Ok(());
        };
        self.release_images()?;
        self.end(pending.time, &[])
    }

    fn end(
        &mut self,
        time: xr::Time,
        layers: &[&xr::CompositionLayerBase<'_, xr::Vulkan>],
    ) -> Result<(), XrError> {
        self.stream
            .end(time, self.blend, layers)
            .map_err(|e| fail("envoi de l'image au casque", e))
    }

    /// Suit l'état de la session (casque mis, retiré, fermeture demandée).
    fn poll_events(&mut self) -> Result<(), XrError> {
        let mut storage = xr::EventDataBuffer::new();
        while let Some(event) = self
            .instance
            .poll_event(&mut storage)
            .map_err(|e| fail("événements du casque", e))?
        {
            match event {
                xr::Event::SessionStateChanged(change) => match change.state() {
                    xr::SessionState::READY => {
                        self.session
                            .begin(VIEWS)
                            .map_err(|e| fail("début de la session VR", e))?;
                        self.running = true;
                    }
                    xr::SessionState::STOPPING => {
                        self.running = false;
                        self.session
                            .end()
                            .map_err(|e| fail("fin de la session VR", e))?;
                    }
                    xr::SessionState::EXITING => self.exit = true,
                    xr::SessionState::LOSS_PENDING => {
                        self.running = false;
                        return Err(XrError::Device(
                            "le casque a été perdu (débranché ou runtime arrêté)".into(),
                        ));
                    }
                    _ => {}
                },
                xr::Event::InstanceLossPending(_) => {
                    self.running = false;
                    return Err(XrError::Device("le runtime OpenXR s'arrête".into()));
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Demande la fermeture propre de la session : `begin_frame` rendra [`XrStep::Exit`]
    /// quelques images plus tard.
    pub fn request_exit(&mut self) {
        if !self.running || self.session.request_exit().is_err() {
            self.exit = true;
        }
    }
}

impl XrDevice for OpenXrHeadset {
    fn name(&self) -> String {
        format!("{} ({})", self.info.system, self.info.runtime)
    }

    /// Une image sans affichage (la dernière connue si le casque n'est pas porté).
    fn poll(&mut self) -> Result<XrFrame, XrError> {
        match self.begin_frame()? {
            XrStep::Render(frame) => Ok(frame),
            XrStep::Hidden => Ok(self.last),
            XrStep::Exit => Err(XrError::Device("session VR fermée".into())),
        }
    }

    fn haptic(&mut self, hand: Hand, strength: f32, seconds: f32) {
        self.controllers
            .vibrate(&self.session, hand, strength, seconds);
    }
}

impl Drop for OpenXrHeadset {
    fn drop(&mut self) {
        // Le runtime détruit ses images avec les chaînes : wgpu doit avoir fini de s'en
        // servir et lâché ses vues avant.
        let _ = self.cancel();
        for eye in &mut self.eyes {
            eye.images.clear();
        }
        let _ = self.gpu.wait_idle();
    }
}

impl EyeChain {
    fn new(
        gpu: &GpuContext,
        session: &xr::Session<xr::Vulkan>,
        size: (u32, u32),
    ) -> Result<Self, XrError> {
        let formats = session
            .enumerate_swapchain_formats()
            .map_err(|e| fail("formats d'image du casque", e))?;
        let format = vulkan::EYE_FORMAT_VK.as_raw() as u32;
        if !formats.contains(&format) {
            return Err(XrError::Device(format!(
                "le casque n'accepte pas les images R8G8B8A8_SRGB ; formats Vulkan acceptés : \
                 {formats:?}"
            )));
        }
        let chain = session
            .create_swapchain(&xr::SwapchainCreateInfo {
                create_flags: xr::SwapchainCreateFlags::EMPTY,
                usage_flags: xr::SwapchainUsageFlags::COLOR_ATTACHMENT
                    | xr::SwapchainUsageFlags::SAMPLED
                    | xr::SwapchainUsageFlags::TRANSFER_SRC,
                format,
                sample_count: 1,
                width: size.0,
                height: size.1,
                face_count: 1,
                array_size: 1,
                mip_count: 1,
            })
            .map_err(|e| fail("images du casque", e))?;
        let images = chain
            .enumerate_images()
            .map_err(|e| fail("images du casque", e))?
            .into_iter()
            .map(|image| vulkan::import_image(gpu, image, size).map(EyeImage::from_texture))
            .collect::<Result<_, XrError>>()?;
        Ok(Self {
            images,
            current: None,
            chain,
            size,
        })
    }

    fn acquire(&mut self) -> Result<EyeImage, XrError> {
        let index = match self.current {
            Some(index) => index,
            None => {
                let index = self
                    .chain
                    .acquire_image()
                    .map_err(|e| fail("image d'un œil", e))? as usize;
                self.chain
                    .wait_image(xr::Duration::INFINITE)
                    .map_err(|e| fail("image d'un œil", e))?;
                self.current = Some(index);
                index
            }
        };
        self.images.get(index).cloned().ok_or_else(|| {
            XrError::Device(format!(
                "le casque a donné l'image {index}, il en a annoncé {}",
                self.images.len()
            ))
        })
    }
}

/// Espace de jeu au sol. De préférence face au joueur et recentrable, sinon la pièce, sinon
/// la position de départ de la tête (hauteur supposée).
fn play_space(
    session: &xr::Session<xr::Vulkan>,
    local_floor: bool,
) -> Result<(xr::Space, f32, &'static str), XrError> {
    let supported = session
        .enumerate_reference_spaces()
        .map_err(|e| fail("espaces de jeu", e))?;
    let floor = xr::ReferenceSpaceType::LOCAL_FLOOR_EXT;
    let (kind, lift, name) = if local_floor && supported.contains(&floor) {
        (floor, 0.0, "sol, face au joueur")
    } else if supported.contains(&xr::ReferenceSpaceType::STAGE) {
        (xr::ReferenceSpaceType::STAGE, 0.0, "pièce")
    } else {
        (
            xr::ReferenceSpaceType::LOCAL,
            ASSUMED_EYE_HEIGHT,
            "position de départ de la tête",
        )
    };
    let space = session
        .create_reference_space(kind, xr::Posef::IDENTITY)
        .map_err(|e| fail("espace de jeu", e))?;
    Ok((space, lift, name))
}

/// Taille des images d'un œil : celle que conseille le casque, multipliée par `scale`.
fn eye_size(view: &xr::ViewConfigurationView, scale: f32, gpu: &GpuContext) -> (u32, u32) {
    let max = gpu.max_texture_size();
    let side = |recommended: u32, limit: u32| {
        ((recommended as f32 * scale).round() as u32).clamp(16, limit.min(max).max(16))
    };
    (
        side(view.recommended_image_rect_width, view.max_image_rect_width),
        side(
            view.recommended_image_rect_height,
            view.max_image_rect_height,
        ),
    )
}

/// Nom de l'application au format d'OpenXR (127 octets au plus, jamais vide).
fn short_name(app: &str) -> String {
    let mut name = String::new();
    for c in app.chars().filter(|c| *c != '\0') {
        if name.len() + c.len_utf8() > 127 {
            break;
        }
        name.push(c);
    }
    if name.trim().is_empty() {
        name = "Jeu SimpleEngine".into();
    }
    name
}

#[cfg(test)]
mod tests {
    use super::short_name;

    #[test]
    fn application_names_fit_openxr() {
        assert_eq!(short_name("Ma ville"), "Ma ville");
        assert_eq!(short_name("  "), "Jeu SimpleEngine");
        assert!(short_name(&"é".repeat(200)).len() <= 127);
    }
}
