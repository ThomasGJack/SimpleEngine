//! Groupes de liaison de la passe principale et textures de remplacement.

use super::*;

/// Liaison de la TLAS dans le groupe 0 des pipelines à ombres RT (après celles de la scène).
pub(super) const RT_TLAS_BINDING: u32 = 12;
/// TLAS des objets qui bougent, au même groupe.
pub(super) const RT_TLAS_MOVING_BINDING: u32 = 31;
/// Matériaux des objets touchés par les rayons (teinte du verre).
pub(super) const RT_MATERIALS_BINDING: u32 = 32;
/// Carte de teinte du soleil derrière les objets transparents.
pub(super) const SUN_TINT_BINDING: u32 = 33;
/// Phase 104 : réglages des ombres RT douces (cône du soleil, rayons, image).
pub(super) const RT_SHADOW_PARAMS_BINDING: u32 = 30;

pub(super) fn vertex_layouts() -> [Option<wgpu::VertexBufferLayout<'static>>; 4] {
    const VERTEX: [wgpu::VertexAttribute; 3] =
        wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2];
    const INSTANCE: [wgpu::VertexAttribute; 9] = wgpu::vertex_attr_array![
        3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4,
        7 => Float32x4, 8 => Float32x4, 9 => Float32x4, 10 => Float32x4, 11 => Uint32x4
    ];
    const SKIN: [wgpu::VertexAttribute; 2] =
        wgpu::vertex_attr_array![12 => Uint32x4, 13 => Float32x4];
    const DETAIL: [wgpu::VertexAttribute; 1] = wgpu::vertex_attr_array![14 => Uint32x4];
    [
        Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex3d>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &VERTEX,
        }),
        Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<InstanceRaw>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &INSTANCE,
        }),
        // Seulement pour les pipelines « skinned ».
        Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<SkinVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &SKIN,
        }),
        // Seulement pour les pipelines des matières à cartes.
        Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<DetailVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &DETAIL,
        }),
    ]
}

/// Phase 159 : état des nuages, leur ombre et son échantillonneur dans le groupe de la scène.
pub(crate) const CLOUD_BINDINGS: [u32; 3] = [24, 25, 26];

/// Abri de la pluie : carte vue de dessus et sa place dans le groupe de la scène.
pub(crate) const COVER_BINDINGS: [u32; 2] = [34, 35];

/// Entrée de texture de profondeur.
pub(super) fn depth(
    binding: u32,
    view_dimension: wgpu::TextureViewDimension,
) -> wgpu::BindGroupLayoutEntry {
    texture_entry(binding, wgpu::TextureSampleType::Depth, view_dimension)
}

/// Liaisons du groupe 0 de la passe PBR (la variante RT ajoute la TLAS en liaison 12).
pub(super) fn scene_entries() -> Vec<wgpu::BindGroupLayoutEntry> {
    let mut entries = vec![
        dynamic_entry(
            0,
            wgpu::ShaderStages::VERTEX_FRAGMENT,
            std::mem::size_of::<SceneUniform>() as u64,
        ),
        depth(1, wgpu::TextureViewDimension::D2),
        sampler_entry(2, wgpu::SamplerBindingType::Comparison),
        storage_entry(3),
        storage_entry(4),
        storage_entry_for(5, wgpu::ShaderStages::VERTEX_FRAGMENT),
        // Phase 20 : lumières, cascades, ombres ponctuelles, sondes, reflets.
        uniform_entry(6, wgpu::ShaderStages::FRAGMENT),
        depth(7, wgpu::TextureViewDimension::D2Array),
        depth(8, wgpu::TextureViewDimension::D2Array),
        texture_entry(
            9,
            wgpu::TextureSampleType::Float { filterable: false },
            wgpu::TextureViewDimension::D2,
        ),
        texture_entry(
            10,
            wgpu::TextureSampleType::Float { filterable: true },
            wgpu::TextureViewDimension::Cube,
        ),
        sampler_entry(11, wgpu::SamplerBindingType::Filtering),
        texture_entry(
            SUN_TINT_BINDING,
            wgpu::TextureSampleType::Float { filterable: true },
            wgpu::TextureViewDimension::D2Array,
        ),
    ];
    // Phase 70 : Lueur.
    entries.extend(lueur::pbr_layout_entries(wgpu::ShaderStages::FRAGMENT));
    // Phase 71 : Myriade.
    entries.extend(myriade::layout_entries());
    // Phase 159 : ombre des nuages.
    let [data, shadow, edge] = CLOUD_BINDINGS;
    entries.extend([
        uniform_entry(data, wgpu::ShaderStages::FRAGMENT),
        texture_entry(
            shadow,
            wgpu::TextureSampleType::Float { filterable: true },
            wgpu::TextureViewDimension::D2,
        ),
        sampler_entry(edge, wgpu::SamplerBindingType::Filtering),
        depth(COVER_BINDINGS[0], wgpu::TextureViewDimension::D2),
        uniform_entry(COVER_BINDINGS[1], wgpu::ShaderStages::FRAGMENT),
    ]);
    entries
}

pub(super) fn storage_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    storage_entry_for(binding, wgpu::ShaderStages::VERTEX)
}

pub(super) fn storage_entry_for(
    binding: u32,
    visibility: wgpu::ShaderStages,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

pub(super) fn uniform_entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

/// Uniforme à décalage dynamique (un emplacement de `size` octets par passe).
pub(super) fn dynamic_entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
    size: u64,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: true,
            min_binding_size: NonZeroU64::new(size),
        },
        count: None,
    }
}

pub(super) fn texture_entry(
    binding: u32,
    sample_type: wgpu::TextureSampleType,
    view_dimension: wgpu::TextureViewDimension,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type,
            view_dimension,
            multisampled: false,
        },
        count: None,
    }
}

pub(super) fn sampler_entry(
    binding: u32,
    ty: wgpu::SamplerBindingType,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(ty),
        count: None,
    }
}

/// Liaison d'un emplacement de `size` octets d'un tampon à décalage dynamique.
pub(super) fn slot_binding(buffer: &wgpu::Buffer, size: u64) -> wgpu::BindingResource<'_> {
    wgpu::BindingResource::Buffer(wgpu::BufferBinding {
        buffer,
        offset: 0,
        size: NonZeroU64::new(size),
    })
}

/// Décalage dynamique de l'emplacement `slot`.
pub(super) fn slot_offset(slot: u32) -> u32 {
    slot * SLOT_STRIDE as u32
}

/// Groupes de liaison de la passe PBR, des captures de sondes et des passes d'ombre.
pub(super) struct Groups {
    pub(super) scene: wgpu::BindGroup,
    /// Comme `scene`, mais avec une cubemap vide (on ne lit pas la sonde qu'on dessine).
    pub(super) capture: wgpu::BindGroup,
    pub(super) shadow: wgpu::BindGroup,
}

/// Ce que les groupes de liaison référencent.
pub(super) struct GroupInputs<'a> {
    pub(super) scene_layout: &'a wgpu::BindGroupLayout,
    pub(super) shadow_layout: &'a wgpu::BindGroupLayout,
    pub(super) view_buffer: &'a wgpu::Buffer,
    pub(super) lights_buffer: &'a wgpu::Buffer,
    pub(super) shadow_buffer: &'a wgpu::Buffer,
    pub(super) joints: &'a wgpu::Buffer,
    pub(super) morph_weights: &'a wgpu::Buffer,
    pub(super) overrides: &'a wgpu::Buffer,
    pub(super) sun_shadows: &'a DepthArray,
    pub(super) sun_tint: &'a wgpu::TextureView,
    /// Cascades du soleil (les couches suivantes ne servent qu'aux ombres par rayons).
    pub(super) sun_cascades: u32,
    pub(super) point_shadows: &'a wgpu::TextureView,
    pub(super) shadow_sampler: &'a wgpu::Sampler,
    pub(super) sh: &'a wgpu::TextureView,
    pub(super) env: &'a wgpu::TextureView,
    pub(super) dummy_cube: &'a wgpu::TextureView,
    pub(super) env_sampler: &'a wgpu::Sampler,
    /// Phase 70 : Lueur (liaisons 13 à 19).
    pub(super) lueur: LueurBindings<'a>,
    /// Phase 71 : Myriade (liaisons 20 à 22).
    pub(super) myriade: &'a MyriadeGpu,
    /// Phase 159 : ombre des nuages (liaisons 24 à 26).
    pub(super) clouds: (&'a wgpu::Buffer, &'a wgpu::TextureView, &'a wgpu::Sampler),
    /// Abri de la pluie (liaisons 34 et 35).
    pub(super) cover: (&'a wgpu::TextureView, &'a wgpu::Buffer),
}

/// Liaisons du groupe 0 de la passe PBR (`env` : cubemap de la sonde de réflexion).
pub(super) fn scene_group_entries<'a>(
    i: &GroupInputs<'a>,
    env: &'a wgpu::TextureView,
) -> Vec<wgpu::BindGroupEntry<'a>> {
    // Liaison 1 : dernière cascade seule (ombre simple des modèles Maille).
    let last_cascade = i
        .sun_shadows
        .layer_views
        .get(i.sun_cascades.saturating_sub(1) as usize)
        .unwrap_or(&i.sun_shadows.view);
    let texture = wgpu::BindingResource::TextureView;
    let mut entries = vec![
        wgpu::BindGroupEntry {
            binding: 0,
            resource: slot_binding(i.view_buffer, std::mem::size_of::<SceneUniform>() as u64),
        },
        wgpu::BindGroupEntry {
            binding: 1,
            resource: texture(last_cascade),
        },
        wgpu::BindGroupEntry {
            binding: 2,
            resource: wgpu::BindingResource::Sampler(i.shadow_sampler),
        },
        wgpu::BindGroupEntry {
            binding: 3,
            resource: i.joints.as_entire_binding(),
        },
        wgpu::BindGroupEntry {
            binding: 4,
            resource: i.morph_weights.as_entire_binding(),
        },
        wgpu::BindGroupEntry {
            binding: 5,
            resource: i.overrides.as_entire_binding(),
        },
        wgpu::BindGroupEntry {
            binding: 6,
            resource: i.lights_buffer.as_entire_binding(),
        },
        wgpu::BindGroupEntry {
            binding: 7,
            resource: texture(&i.sun_shadows.view),
        },
        wgpu::BindGroupEntry {
            binding: 8,
            resource: texture(i.point_shadows),
        },
        wgpu::BindGroupEntry {
            binding: 9,
            resource: texture(i.sh),
        },
        wgpu::BindGroupEntry {
            binding: 10,
            resource: texture(env),
        },
        wgpu::BindGroupEntry {
            binding: 11,
            resource: wgpu::BindingResource::Sampler(i.env_sampler),
        },
        wgpu::BindGroupEntry {
            binding: SUN_TINT_BINDING,
            resource: texture(i.sun_tint),
        },
    ];
    entries.extend(i.lueur.entries());
    entries.extend(i.myriade.bind_entries());
    let [data, shadow, edge] = CLOUD_BINDINGS;
    entries.extend([
        wgpu::BindGroupEntry {
            binding: data,
            resource: i.clouds.0.as_entire_binding(),
        },
        wgpu::BindGroupEntry {
            binding: shadow,
            resource: texture(i.clouds.1),
        },
        wgpu::BindGroupEntry {
            binding: edge,
            resource: wgpu::BindingResource::Sampler(i.clouds.2),
        },
        wgpu::BindGroupEntry {
            binding: COVER_BINDINGS[0],
            resource: texture(i.cover.0),
        },
        wgpu::BindGroupEntry {
            binding: COVER_BINDINGS[1],
            resource: i.cover.1.as_entire_binding(),
        },
    ]);
    entries
}

/// Groupes de liaison de la scène (passe PBR), des captures et des passes d'ombre.
pub(super) fn make_groups(device: &wgpu::Device, i: &GroupInputs<'_>) -> Groups {
    let scene_group = |label: &str, env| {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout: i.scene_layout,
            entries: &scene_group_entries(i, env),
        })
    };
    let shadow = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("se_render.shadow_group"),
        layout: i.shadow_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: slot_binding(i.shadow_buffer, 64),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: i.joints.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: i.overrides.as_entire_binding(),
            },
        ],
    });
    Groups {
        scene: scene_group("se_render.scene3d_group", i.env),
        capture: scene_group("se_render.capture3d_group", i.dummy_cube),
        shadow,
    }
}

/// Texture cube 1×1 noire (liaison quand la sonde de réflexion est éteinte).
pub(super) fn dummy_cube(device: &wgpu::Device) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("se_render.dummy_cube"),
        size: wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 6,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: HDR_FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::Cube),
        ..Default::default()
    });
    (texture, view)
}

/// Texture des harmoniques sphériques des sondes (colonne = sonde ; lignes R, G, B, puis
/// profondeur libre vers +X +Y +Z et vers −X −Y −Z).
pub(super) fn sh_texture(device: &wgpu::Device) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("se_render.gi_sh"),
        size: wgpu::Extent3d {
            width: MAX_GI_PROBES,
            height: 5,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: SH_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    (texture, view)
}
