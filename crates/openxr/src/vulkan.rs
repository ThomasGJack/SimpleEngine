//! Interop Vulkan entre OpenXR et wgpu : le runtime du casque crée l'instance et le
//! périphérique (`XR_KHR_vulkan_enable2`), avec les extensions que wgpu demande, puis wgpu
//! les adopte. Le moteur de rendu tourne alors tel quel, et dessine directement dans les
//! images du casque, sans copie.
#![allow(unsafe_code)]

use std::ffi::CStr;

use ash::vk::{self, Handle};
use openxr as xr;
use se_render::GpuContext;
use se_xr::XrError;
use wgpu::hal::vulkan as hal;

/// Famille de files utilisée par wgpu sous Vulkan (graphique, calcul et copie).
const QUEUE_FAMILY: u32 = 0;

/// Format des images des yeux : celui du rendu hors écran du moteur (sRGB).
const EYE_FORMAT: wgpu::TextureFormat = se_render::EyeImage::FORMAT;
/// Le même, côté Vulkan.
pub const EYE_FORMAT_VK: vk::Format = vk::Format::R8G8B8A8_SRGB;

fn fail(what: &str, e: impl std::fmt::Display) -> XrError {
    XrError::Device(format!("{what} : {e}"))
}

/// Ouvre le GPU imposé par le casque et le donne au moteur.
pub fn open_gpu(
    instance: &xr::Instance,
    system: xr::SystemId,
) -> Result<(GpuContext, xr::vulkan::SessionCreateInfo), XrError> {
    // Appel obligatoire avant la création de l'instance Vulkan (spécification).
    let needs = instance
        .graphics_requirements::<xr::Vulkan>(system)
        .map_err(|e| fail("exigences Vulkan du casque", e))?;
    // SAFETY : charge la bibliothèque Vulkan du système, comme le fait wgpu.
    let entry = unsafe { ash::Entry::load() }.map_err(|e| fail("Vulkan introuvable", e))?;
    // SAFETY : `entry` vient d'être chargé.
    let available = unsafe { entry.try_enumerate_instance_version() }
        .map_err(|e| fail("version de Vulkan", e))?
        .unwrap_or(vk::API_VERSION_1_0);
    let version = api_version(available, &needs)?;
    let flags = wgpu::InstanceFlags::empty();
    let extensions = hal::Instance::desired_extensions(&entry, version, flags)
        .map_err(|e| fail("extensions Vulkan", e))?;
    // SAFETY : `entry` est valide.
    let optimus = unsafe { entry.enumerate_instance_layer_properties() }
        .unwrap_or_default()
        .iter()
        .any(|l| l.layer_name_as_c_str() == Ok(c"VK_LAYER_NV_optimus"));

    let app = vk::ApplicationInfo::default()
        .application_name(c"SimpleEngine")
        .engine_name(c"SimpleEngine")
        .api_version(version);
    let names: Vec<_> = extensions.iter().map(|e| e.as_ptr()).collect();
    let create = vk::InstanceCreateInfo::default()
        .application_info(&app)
        .enabled_extension_names(&names);
    // SAFETY : `vkGetInstanceProcAddr` a la même signature C dans ash et openxr, seuls les
    // types Rust des poignées diffèrent.
    let get_proc = unsafe {
        std::mem::transmute::<vk::PFN_vkGetInstanceProcAddr, xr::sys::platform::VkGetInstanceProcAddr>(
            entry.static_fn().get_instance_proc_addr,
        )
    };
    // SAFETY : `create` et ce qu'il désigne vivent jusqu'à la fin de l'appel ; les exigences
    // graphiques ont été lues juste avant.
    let raw =
        unsafe { instance.create_vulkan_instance(system, get_proc, (&raw const create).cast()) }
            .map_err(|e| fail("instance Vulkan refusée par le casque", e))?
            .map_err(|e| fail("instance Vulkan", vk::Result::from_raw(e)))?;
    // SAFETY : poignée renvoyée par le runtime pour cet `entry`.
    let vk_instance =
        unsafe { ash::Instance::load(entry.static_fn(), vk::Instance::from_raw(raw as u64)) };
    // SAFETY : l'instance vient d'être créée par `create_vulkan_instance`.
    let physical = unsafe { instance.vulkan_graphics_device(system, raw) }
        .map_err(|e| fail("carte graphique du casque", e))?;
    let physical_vk = vk::PhysicalDevice::from_raw(physical as u64);

    // SAFETY : l'instance a été créée depuis `entry`, avec cette version, ces extensions
    // (celles que wgpu demande) et ces options ; wgpu en devient propriétaire.
    let hal_instance = unsafe {
        hal::Instance::from_raw(
            entry,
            vk_instance.clone(),
            version,
            0,
            None,
            extensions,
            flags,
            wgpu::MemoryBudgetThresholds::default(),
            optimus,
            None,
        )
    }
    .map_err(|e| fail("instance wgpu", e))?;
    let exposed = hal_instance.expose_adapter(physical_vk).ok_or_else(|| {
        XrError::Device("la carte graphique du casque n'a pas ce qu'il faut pour le moteur".into())
    })?;
    // SAFETY : `hal_instance` est valide et l'adaptateur en vient.
    let (wgpu_instance, adapter) = unsafe {
        let wgpu_instance = wgpu::Instance::from_hal::<wgpu::hal::api::Vulkan>(hal_instance);
        let adapter = wgpu_instance.create_adapter_from_hal(exposed);
        (wgpu_instance, adapter)
    };

    let desc = GpuContext::device_descriptor(&adapter);
    let open = open_device(
        instance,
        system,
        get_proc,
        physical,
        &vk_instance,
        &adapter,
        &desc,
    )?;
    let device = open.device.raw_device().handle();
    // SAFETY : `open` vient de cet adaptateur, avec les fonctionnalités et limites de `desc`.
    let (wgpu_device, queue) =
        unsafe { adapter.create_device_from_hal::<wgpu::hal::api::Vulkan>(open, &desc) }
            .map_err(|e| fail("périphérique wgpu", e))?;
    let session = xr::vulkan::SessionCreateInfo {
        instance: raw,
        physical_device: physical,
        device: device.as_raw() as _,
        queue_family_index: QUEUE_FAMILY,
        queue_index: 0,
    };
    let gpu = GpuContext::from_parts(wgpu_instance, adapter, wgpu_device, queue);
    Ok((gpu, session))
}

/// Version de Vulkan demandée : la plus récente que connaissent wgpu (1.3), le pilote et le
/// casque, 1.1 au moins.
fn api_version(available: u32, needs: &xr::vulkan::Requirements) -> Result<u32, XrError> {
    let raw =
        |v: xr::Version| vk::make_api_version(0, u32::from(v.major()), u32::from(v.minor()), 0);
    let (min, max) = (
        raw(needs.min_api_version_supported),
        raw(needs.max_api_version_supported),
    );
    let strip =
        |v: u32| vk::make_api_version(0, vk::api_version_major(v), vk::api_version_minor(v), 0);
    let version = strip(available)
        .min(vk::API_VERSION_1_3)
        .min(max.max(vk::API_VERSION_1_1));
    if version < min.max(vk::API_VERSION_1_1) {
        return Err(XrError::Device(format!(
            "le casque demande Vulkan {}.{}, le pilote de la carte graphique s'arrête à {}.{} : \
             le mettre à jour",
            vk::api_version_major(min),
            vk::api_version_minor(min),
            vk::api_version_major(available),
            vk::api_version_minor(available)
        )));
    }
    Ok(version)
}

/// Fait créer le périphérique par le runtime, avec ce que wgpu demande.
fn open_device(
    instance: &xr::Instance,
    system: xr::SystemId,
    get_proc: xr::sys::platform::VkGetInstanceProcAddr,
    physical: xr::sys::platform::VkPhysicalDevice,
    vk_instance: &ash::Instance,
    adapter: &wgpu::Adapter,
    desc: &wgpu::DeviceDescriptor<'_>,
) -> Result<wgpu::hal::OpenDevice<wgpu::hal::api::Vulkan>, XrError> {
    // SAFETY : l'adaptateur n'est ni détruit ni modifié pendant l'emprunt.
    let hal_adapter = unsafe { adapter.as_hal::<wgpu::hal::api::Vulkan>() }
        .ok_or_else(|| XrError::Device("l'adaptateur n'est pas en Vulkan".into()))?;
    let extensions: Vec<&'static CStr> =
        hal_adapter.required_device_extensions(desc.required_features);
    let mut features = hal_adapter.physical_device_features(&extensions, desc.required_features);
    let names: Vec<_> = extensions.iter().map(|e| e.as_ptr()).collect();
    let queues = [vk::DeviceQueueCreateInfo::default()
        .queue_family_index(QUEUE_FAMILY)
        .queue_priorities(&[1.0])];
    let create = features.add_to_device_create(
        vk::DeviceCreateInfo::default()
            .queue_create_infos(&queues)
            .enabled_extension_names(&names),
    );
    // SAFETY : `create` et sa chaîne vivent jusqu'à la fin de l'appel ; `physical` est la
    // carte désignée par le runtime pour cette instance.
    let raw = unsafe {
        instance.create_vulkan_device(system, get_proc, physical, (&raw const create).cast())
    }
    .map_err(|e| fail("périphérique Vulkan refusé par le casque", e))?
    .map_err(|e| fail("périphérique Vulkan", vk::Result::from_raw(e)))?;
    // SAFETY : poignée renvoyée par le runtime pour cette instance.
    let device =
        unsafe { ash::Device::load(vk_instance.fp_v1_0(), vk::Device::from_raw(raw as u64)) };
    // SAFETY : périphérique créé sur cet adaptateur avec exactement ces extensions, ces
    // fonctionnalités et cette famille de files ; wgpu en devient propriétaire.
    unsafe {
        hal_adapter.device_from_raw(
            device,
            None,
            &extensions,
            desc.required_features,
            &desc.required_limits,
            &desc.memory_hints,
            QUEUE_FAMILY,
            0,
        )
    }
    .map_err(|e| fail("périphérique wgpu", e))
}

/// Présente une image du casque comme une texture wgpu, sans copie. L'image reste au
/// runtime : elle doit vivre plus longtemps que la texture (voir `Drop` de `OpenXrHeadset`).
pub fn import_image(
    gpu: &GpuContext,
    image: xr::sys::platform::VkImage,
    size: (u32, u32),
) -> Result<wgpu::Texture, XrError> {
    let extent = wgpu::Extent3d {
        width: size.0,
        height: size.1,
        depth_or_array_layers: 1,
    };
    // SAFETY : le périphérique n'est pas détruit pendant l'emprunt.
    let device = unsafe { gpu.device.as_hal::<wgpu::hal::api::Vulkan>() }
        .ok_or_else(|| XrError::Device("le périphérique n'est pas en Vulkan".into()))?;
    // SAFETY : l'image a été créée par le runtime avec cette taille, ce format et ces
    // usages ; le rappel vide dit à wgpu qu'elle ne lui appartient pas.
    let texture = unsafe {
        device.texture_from_raw(
            vk::Image::from_raw(image),
            &wgpu::hal::TextureDescriptor {
                label: Some("se_openxr.eye"),
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: EYE_FORMAT,
                usage: wgpu::TextureUses::COLOR_TARGET
                    | wgpu::TextureUses::RESOURCE
                    | wgpu::TextureUses::COPY_SRC,
                memory_flags: wgpu::hal::MemoryFlags::empty(),
                view_formats: Vec::new(),
            },
            Some(Box::new(|| {})),
            hal::TextureMemory::External,
        )
    };
    drop(device);
    // SAFETY : même description ; OpenXR rend les images de couleur dans l'état « cible de
    // couleur » (COLOR_ATTACHMENT_OPTIMAL).
    Ok(unsafe {
        gpu.device
            .create_texture_from_hal::<wgpu::hal::api::Vulkan>(
                texture,
                &wgpu::TextureDescriptor {
                    label: Some("se_openxr.eye"),
                    size: extent,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: EYE_FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING
                        | wgpu::TextureUsages::COPY_SRC,
                    view_formats: &[],
                },
                wgpu::TextureUses::COLOR_TARGET,
            )
    })
}

/// Ouvre la session du casque sur le périphérique de [`open_gpu`].
#[allow(clippy::type_complexity)]
pub fn create_session(
    instance: &xr::Instance,
    system: xr::SystemId,
    binding: &xr::vulkan::SessionCreateInfo,
) -> Result<
    (
        xr::Session<xr::Vulkan>,
        xr::FrameWaiter,
        xr::FrameStream<xr::Vulkan>,
    ),
    XrError,
> {
    // SAFETY : instance, carte et périphérique Vulkan viennent de `open_gpu` (créés par ce
    // runtime) et `OpenXrHeadset` les garde plus longtemps que la session.
    unsafe { instance.create_session::<xr::Vulkan>(system, binding) }
        .map_err(|e| fail("session VR", e))
}
