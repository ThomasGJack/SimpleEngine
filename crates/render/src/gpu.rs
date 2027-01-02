//! Contexte GPU partagé : instance, adaptateur, périphérique et file de commandes wgpu.

use crate::RenderError;
use crate::gpu_health::GpuHealth;

/// Regroupe les objets wgpu nécessaires à tout rendu (fenêtre ou hors écran).
#[derive(Clone)]
pub struct GpuContext {
    /// Instance wgpu (point d'entrée de l'API).
    pub instance: wgpu::Instance,
    /// Adaptateur choisi (carte graphique physique ou logicielle).
    pub adapter: wgpu::Adapter,
    /// Périphérique logique : création des ressources GPU.
    pub device: wgpu::Device,
    /// File de soumission des commandes.
    pub queue: wgpu::Queue,
    /// Erreurs wgpu et perte du périphérique, notées sans planter (voir [`GpuHealth`]).
    pub health: GpuHealth,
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
    /// [`RenderError::NoAdapter`], [`RenderError::RequestDevice`], ou
    /// [`RenderError::NoShaderCompiler`] pour une fenêtre.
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
        if adapter.get_info().backend == wgpu::Backend::Dx12 && !dxc_is_there() {
            if surface.is_some() {
                return Err(RenderError::NoShaderCompiler);
            }
            eprintln!("[gpu] {}", RenderError::NoShaderCompiler);
        }

        // Phase 24 : ray tracing matériel demandé seulement si l'adaptateur le gère ; si le
        // pilote refuse quand même, on recrée le périphérique sans (le RT se coupe proprement).
        let rt = ray_tracing_request(&adapter);
        let attempt = |rt: Option<&(wgpu::Features, wgpu::ExperimentalFeatures)>| {
            let mut desc = Self::device_descriptor(&adapter);
            if let Some((features, experimental)) = rt {
                desc.required_features |= *features;
                desc.required_limits = desc
                    .required_limits
                    .using_acceleration_structure_values(adapter.limits());
                // Phase 121 : le verre lit aussi ses reflets tracés.
                desc.required_limits.max_sampled_textures_per_shader_stage = adapter
                    .limits()
                    .max_sampled_textures_per_shader_stage
                    .min(desc.required_limits.max_sampled_textures_per_shader_stage + 1);
                desc.experimental_features = *experimental;
            }
            adapter.request_device(&desc)
        };
        let (device, queue) = match &rt {
            Some(request) => match attempt(Some(request)).await {
                Ok(pair) => pair,
                Err(e) => {
                    eprintln!(
                        "[rendu] ray tracing matériel refusé par le pilote ({e}) : désactivé"
                    );
                    attempt(None)
                        .await
                        .map_err(|e| RenderError::RequestDevice(e.to_string()))?
                }
            },
            None => attempt(None)
                .await
                .map_err(|e| RenderError::RequestDevice(e.to_string()))?,
        };

        Ok(Self::from_parts(instance, adapter, device, queue))
    }

    /// Fonctionnalités et limites que le moteur demande à `adapter` (sans le ray tracing,
    /// demandé à part). Sert aussi à créer le périphérique imposé par un casque VR
    /// (phase 84, `se_openxr`).
    #[must_use]
    pub fn device_descriptor(adapter: &wgpu::Adapter) -> wgpu::DeviceDescriptor<'static> {
        // Phase 91 : horodatages entre les passes (profil GPU) quand l'adaptateur les donne.
        let timestamps =
            wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
        let timestamps = if adapter.features().contains(timestamps) {
            timestamps
        } else {
            wgpu::Features::empty()
        };
        let base_features = (adapter.features() & crate::texture::COMPRESSED_FORMATS) | timestamps;
        let mut base_limits = wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits());
        // Phase 72 : Maille lie jusqu'à 9 tampons de stockage par étape quand le GPU le permet.
        base_limits.max_storage_buffers_per_shader_stage = adapter
            .limits()
            .max_storage_buffers_per_shader_stage
            .clamp(base_limits.max_storage_buffers_per_shader_stage, 10);
        // Phase 189 : un groupe de calcul garde une pièce de tissu entière dans sa mémoire ;
        // phase 176 : une fenêtre de grains en occupe 16 Ko.
        base_limits.max_compute_workgroup_storage_size = adapter
            .limits()
            .max_compute_workgroup_storage_size
            .clamp(base_limits.max_compute_workgroup_storage_size, 1 << 16);
        // Phase 193 : la peau proche écrit sa surface et sa lumière intérieure ensemble (six cibles).
        base_limits.max_color_attachments = adapter
            .limits()
            .max_color_attachments
            .clamp(base_limits.max_color_attachments, 8);
        base_limits.max_color_attachment_bytes_per_sample = adapter
            .limits()
            .max_color_attachment_bytes_per_sample
            .clamp(base_limits.max_color_attachment_bytes_per_sample, 64);
        // Navigateur sans WebGPU : assez pour la 2D.
        if cfg!(target_arch = "wasm32") && adapter.get_info().backend == wgpu::Backend::Gl {
            base_limits =
                wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits());
        }
        wgpu::DeviceDescriptor {
            label: Some("se_render.device"),
            // Phase 60 : textures BC7 (KTX2) lues directement par le GPU quand il le peut.
            // Phase 63 : horodatages GPU (profileur) quand l'adaptateur les gère.
            // Phase 147 : shaders gardés d'un lancement à l'autre sur téléphone.
            required_features: base_features
                | (adapter.features() & wgpu::Features::PIPELINE_CACHE)
                | (adapter.features() & wgpu::Features::TIMESTAMP_QUERY),
            required_limits: base_limits,
            ..Default::default()
        }
    }

    /// Contexte à partir d'objets wgpu déjà créés (périphérique ouvert par un runtime VR).
    #[must_use]
    pub fn from_parts(
        instance: wgpu::Instance,
        adapter: wgpu::Adapter,
        device: wgpu::Device,
        queue: wgpu::Queue,
    ) -> Self {
        // Erreurs et perte du GPU : notées et remontées au lieu de faire planter le moteur.
        let health = GpuHealth::install(&device);
        Self {
            instance,
            adapter,
            device,
            queue,
            health,
        }
    }

    /// Description courte de l'adaptateur (nom + backend), pour les logs.
    #[must_use]
    pub fn adapter_summary(&self) -> String {
        let info = self.adapter.get_info();
        format!("{} ({:?}, {:?})", info.name, info.backend, info.device_type)
    }

    /// Nom de la carte ou de la puce graphique.
    #[must_use]
    pub fn adapter_name(&self) -> String {
        self.adapter.get_info().name
    }

    /// `true` si la mémoire vidéo est prise sur la mémoire vive : puce intégrée au processeur, ou
    /// processeur qui dessine.
    #[must_use]
    pub fn shares_memory(&self) -> bool {
        let kind = self.adapter.get_info().device_type;
        matches!(
            kind,
            wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::Cpu
        )
    }

    /// `true` si le processeur dessine à la place d'une carte graphique.
    #[must_use]
    pub fn is_software(&self) -> bool {
        self.adapter.get_info().device_type == wgpu::DeviceType::Cpu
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

    /// Comme [`Self::wait_idle`], pour le travail soumis jusqu'ici, sans arrêter la fenêtre :
    /// `wgpu` garde pendant son attente un verrou dont une autre image a besoin pour se montrer.
    ///
    /// # Errors
    /// [`RenderError::Readback`] si le périphérique est perdu.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn wait_beside_window(&self) -> Result<(), RenderError> {
        use std::sync::atomic::{AtomicBool, Ordering};
        let done = std::sync::Arc::new(AtomicBool::new(false));
        let sign = std::sync::Arc::clone(&done);
        self.queue
            .on_submitted_work_done(move || sign.store(true, Ordering::Release));
        loop {
            self.device
                .poll(wgpu::PollType::Poll)
                .map_err(|e| RenderError::Readback(format!("attente du GPU impossible : {e}")))?;
            if done.load(Ordering::Acquire) {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    /// Dans un navigateur, rien n'attend : voir [`Self::wait_idle`].
    ///
    /// # Errors
    /// Voir [`Self::wait_idle`].
    #[cfg(target_arch = "wasm32")]
    pub fn wait_beside_window(&self) -> Result<(), RenderError> {
        self.wait_idle()
    }

    /// Phase 24 : ray tracing matériel disponible sur ce périphérique.
    #[must_use]
    pub fn ray_tracing(&self) -> RayTracingSupport {
        let features = self.device.features();
        let ray_query = features.contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY);
        let reason = if ray_query {
            "ray tracing matériel actif".to_owned()
        } else if ray_tracing_disabled_by_env() {
            "désactivé par SE_RAYTRACING=off".to_owned()
        } else if self
            .adapter
            .features()
            .contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY)
        {
            "le pilote a refusé le ray tracing matériel".to_owned()
        } else {
            format!(
                "le GPU « {} » n'a pas de ray tracing matériel (requête de rayons) avec ce pilote",
                self.adapter.get_info().name
            )
        };
        RayTracingSupport {
            ray_query,
            vertex_return: ray_query
                && features.contains(wgpu::Features::EXPERIMENTAL_RAY_HIT_VERTEX_RETURN),
            reason,
        }
    }

    /// Taille maximale d'un côté de texture 2D sur ce périphérique.
    #[must_use]
    pub fn max_texture_size(&self) -> u32 {
        self.device.limits().max_texture_dimension_2d
    }
}

/// Phase 24 : ce que le GPU offre en ray tracing matériel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RayTracingSupport {
    /// Requêtes de rayons dans les shaders (ombres RT).
    pub ray_query: bool,
    /// Sommets du triangle touché lisibles (path tracing des captures).
    pub vertex_return: bool,
    /// Explication lisible (actif, ou pourquoi pas).
    pub reason: String,
}

fn ray_tracing_disabled_by_env() -> bool {
    std::env::var("SE_RAYTRACING").is_ok_and(|v| matches!(v.as_str(), "off" | "0" | "false"))
}

/// DirectX 12 a son compilateur de shaders : celui livré avec le moteur (`scripts/dxc.ps1`), un
/// autre du `PATH`, ou un choix fait par `WGPU_DX12_COMPILER`. Sinon `wgpu` prend celui de
/// Windows, qui refuse nos shaders : image noire, ou programme fermé.
fn dxc_is_there() -> bool {
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(std::path::Path::to_path_buf));
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::var_os("WGPU_DX12_COMPILER").is_some()
        || beside
            .into_iter()
            .chain(std::env::split_paths(&path))
            .any(|dir| dir.join("dxcompiler.dll").is_file())
}

/// Fonctionnalités de ray tracing à demander, si l'adaptateur les gère et que
/// `SE_RAYTRACING=off` n'est pas défini.
fn ray_tracing_request(
    adapter: &wgpu::Adapter,
) -> Option<(wgpu::Features, wgpu::ExperimentalFeatures)> {
    let wanted =
        wgpu::Features::EXPERIMENTAL_RAY_QUERY | wgpu::Features::EXPERIMENTAL_RAY_HIT_VERTEX_RETURN;
    let available = adapter.features() & wanted;
    if ray_tracing_disabled_by_env() || !available.contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY)
    {
        return None;
    }
    // Mémoire des ombres : le shader des surfaces écrit, après le test de profondeur.
    let early = adapter.features() & wgpu::Features::SHADER_EARLY_DEPTH_TEST;
    Some((available | early, experimental_features()))
}

/// Seul bloc `unsafe` de `se_render` (accord de Thomas du 2026-12-20, phase 24).
///
/// wgpu 30 n'ouvre le ray tracing matériel (`EXPERIMENTAL_RAY_QUERY`) qu'après un jeton
/// « fonctionnalités expérimentales » créé par une fonction `unsafe`.
#[allow(unsafe_code)]
fn experimental_features() -> wgpu::ExperimentalFeatures {
    // SAFETY : le jeton accepte que les API expérimentales de wgpu puissent contenir des
    // bogues. Il n'est demandé que si l'adaptateur annonce le ray tracing, n'est utilisé que
    // par le module `three::raytrace` (structures d'accélération + requêtes de rayons
    // validées par wgpu), et `SE_RAYTRACING=off` permet de s'en passer complètement.
    unsafe { wgpu::ExperimentalFeatures::enabled() }
}
