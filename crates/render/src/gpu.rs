//! Contexte GPU partagé : instance, adaptateur, périphérique et file de commandes wgpu.

use crate::RenderError;

/// Regroupe les objets wgpu nécessaires à tout rendu (fenêtre ou hors écran).
pub struct GpuContext {
    /// Instance wgpu (point d'entrée de l'API).
    pub instance: wgpu::Instance,
    /// Adaptateur choisi (carte graphique physique ou logicielle).
    pub adapter: wgpu::Adapter,
    /// Périphérique logique : création des ressources GPU.
    pub device: wgpu::Device,
    /// File de soumission des commandes.
    pub queue: wgpu::Queue,
}

impl GpuContext {
    /// Crée une instance wgpu avec les backends par défaut ([`Self::default_backends`]).
    /// La variable `WGPU_BACKEND` (ex. `vulkan`, `dx12`, `gl`) l'emporte si elle est définie.
    #[must_use]
    pub fn create_instance() -> wgpu::Instance {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = Self::default_backends();
        wgpu::Instance::new(desc.with_env())
    }

    /// Backends ouverts par défaut.
    ///
    /// Sous Windows : Vulkan et DX12 seulement. Ouvrir aussi OpenGL charge le pilote GL
    /// du constructeur même s'il n'est pas utilisé, et celui d'AMD (`atio6axx.dll`) fait
    /// planter le processus à la fermeture (`STATUS_STACK_BUFFER_OVERRUN`, constaté en phase 1).
    /// Ailleurs : tous les backends (OpenGL sert de secours sous Linux sans Vulkan).
    #[must_use]
    pub fn default_backends() -> wgpu::Backends {
        if cfg!(windows) {
            wgpu::Backends::VULKAN | wgpu::Backends::DX12
        } else {
            wgpu::Backends::all()
        }
    }

    /// Crée un contexte sans fenêtre (tests, serveur, captures).
    ///
    /// # Errors
    /// [`RenderError::NoAdapter`] si aucun GPU (même logiciel) n'est disponible.
    pub fn new_headless() -> Result<Self, RenderError> {
        pollster::block_on(Self::from_instance(Self::create_instance(), None))
    }

    /// Choisit un adaptateur (compatible avec `surface` si fournie) et crée le périphérique.
    ///
    /// # Errors
    /// [`RenderError::NoAdapter`] ou [`RenderError::RequestDevice`].
    pub async fn from_instance(
        instance: wgpu::Instance,
        surface: Option<&wgpu::Surface<'_>>,
    ) -> Result<Self, RenderError> {
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                force_fallback_adapter: false,
                compatible_surface: surface,
                apply_limit_buckets: false,
            })
            .await
            .map_err(|e| RenderError::NoAdapter(e.to_string()))?;

        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("se_render.device"),
                // Phase 60 : textures BC7 (KTX2) lues directement par le GPU quand il le peut.
                required_features: adapter.features() & wgpu::Features::TEXTURE_COMPRESSION_BC,
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .map_err(|e| RenderError::RequestDevice(e.to_string()))?;

        Ok(Self {
            instance,
            adapter,
            device,
            queue,
        })
    }

    /// Description courte de l'adaptateur (nom + backend), pour les logs.
    #[must_use]
    pub fn adapter_summary(&self) -> String {
        let info = self.adapter.get_info();
        format!("{} ({:?}, {:?})", info.name, info.backend, info.device_type)
    }

    /// Attend que le GPU ait fini tout le travail soumis (mesure du temps GPU, `--bench`).
    ///
    /// # Errors
    /// [`RenderError::Readback`] si le périphérique est perdu.
    pub fn wait_idle(&self) -> Result<(), RenderError> {
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map(|_| ())
            .map_err(|e| RenderError::Readback(format!("attente du GPU impossible : {e}")))
    }

    /// Taille maximale d'un côté de texture 2D sur ce périphérique.
    #[must_use]
    pub fn max_texture_size(&self) -> u32 {
        self.device.limits().max_texture_dimension_2d
    }
}
