//! Pipelines des matières : passe PBR, transparence, contours et shaders d'un jeu.

use super::*;
use crate::three::pipelines::both;

/// Pipelines PBR d'un shader (celui du moteur ou un shader de matériau personnalisé).
pub(super) struct PbrSet {
    pub(super) opaque: wgpu::RenderPipeline,
    pub(super) skinned: wgpu::RenderPipeline,
    pub(super) glass: wgpu::RenderPipeline,
    pub(super) glass_skinned: wgpu::RenderPipeline,
    /// Maillages à blend shapes (phase 32), opaques seulement.
    pub(super) morph: wgpu::RenderPipeline,
    pub(super) morph_skinned: wgpu::RenderPipeline,
}

impl PbrSet {
    pub(super) fn get(&self, transparent: bool, skinned: bool) -> &wgpu::RenderPipeline {
        match (transparent, skinned) {
            (false, false) => &self.opaque,
            (false, true) => &self.skinned,
            (true, false) => &self.glass,
            (true, true) => &self.glass_skinned,
        }
    }
}

/// Shader de matériau personnalisé chargé.
pub(super) struct CustomShader {
    pub(super) name: String,
    pub(super) module: wgpu::ShaderModule,
    pub(super) pipelines: PbrSets,
}

/// Pipelines PBR d'un shader, par nombre d'échantillons MSAA et par variante.
pub(super) type PbrSets = Vec<(PbrVariant, PbrSet)>;

/// Variante des pipelines PBR : la version complète porte le code des couches et des styles
/// (phases 74 et 76) ; les objets ordinaires s'en passent, car ce code coûte du temps GPU
/// même quand aucun pixel ne l'exécute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PbrVariant {
    pub(super) samples: u32,
    pub(super) layers_and_style: bool,
    /// Matières à cartes et couleurs de sommets des modèles glTF.
    pub(super) detail: bool,
}

/// Tampons de sommets d'un pipeline : os et cartes seulement s'il les lit.
pub(super) fn vertex_buffers(
    skinned: bool,
    detail: bool,
) -> Vec<Option<wgpu::VertexBufferLayout<'static>>> {
    let [vertex, instance, skin, extra] = vertex_layouts();
    let mut buffers = vec![vertex, instance];
    if skinned || detail {
        buffers.push(skin.filter(|_| skinned));
    }
    if detail {
        buffers.push(extra);
    }
    buffers
}

/// Pipelines PBR d'une variante dans une liste.
pub(super) fn for_variant(list: &[(PbrVariant, PbrSet)], variant: PbrVariant) -> Option<&PbrSet> {
    list.iter().find(|(v, _)| *v == variant).map(|(_, p)| p)
}

/// Pipelines d'un nombre d'échantillons dans une liste `(échantillons, pipelines)`.
pub(super) fn for_samples<T>(list: &[(u32, T)], samples: u32) -> Option<&T> {
    list.iter().find(|(n, _)| *n == samples).map(|(_, p)| p)
}

/// Image intermédiaire quand un style est appliqué.
pub(super) struct StyleTarget {
    pub(super) size: (u32, u32),
    pub(super) view: wgpu::TextureView,
}

/// Pipeline PBR ou d'ombre, statique ou « skinned » (os).
pub(super) fn make_pipeline(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::PipelineLayout,
    (shader, vs_entry): (&wgpu::ShaderModule, &str),
    (skinned, samples): (bool, u32),
    fragment: Option<wgpu::FragmentState<'_>>,
    (bias, depth_write, cull_mode): (wgpu::DepthBiasState, bool, Option<wgpu::Face>),
) -> wgpu::RenderPipeline {
    let detail = vs_entry.starts_with("vs_detail") || vs_entry.starts_with("vs_shadow_cut");
    let buffers = &vertex_buffers(skinned, detail);
    crate::three::pipelines::render(
        device,
        &wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some(vs_entry),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers,
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                // Pas d'élimination par défaut : les plans à une face exportés de Blender restent
                // visibles des deux côtés (le shader retourne la normale des faces arrière). Les
                // coques de contour éliminent les faces avant.
                cull_mode,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(depth_write),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias,
            }),
            multisample: wgpu::MultisampleState {
                count: samples,
                ..Default::default()
            },
            fragment,
            multiview_mask: None,
            cache: None,
        },
    )
}

/// Pipeline transparent de Vitrail (phase 75) : un échantillon, sans profondeur attachée,
/// faces arrière comprises.
pub(super) fn make_oit_pipeline(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::PipelineLayout,
    (shader, vs_entry): (&wgpu::ShaderModule, &str),
    skinned: bool,
    fragment: Option<wgpu::FragmentState<'_>>,
) -> wgpu::RenderPipeline {
    let detail = vs_entry.starts_with("vs_detail") || vs_entry.starts_with("vs_shadow_cut");
    let buffers = &vertex_buffers(skinned, detail);
    crate::three::pipelines::render(
        device,
        &wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some(vs_entry),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers,
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment,
            multiview_mask: None,
            cache: None,
        },
    )
}

/// Source WGSL du PBR : fonction `surface` donnée (ou celle par défaut), et ombres par
/// requête de rayon si `ray_traced` (phase 24).
pub(crate) fn pbr_source(surface: Option<&str>, ray_traced: bool) -> String {
    let composed = se_shader::compose(&crate::three::brdf::material_source(), surface).replacen(
        "//#lueur",
        &lueur::pbr_block(),
        1,
    );
    let composed = composed.replacen("//#clouds", &data_source(0, CLOUD_BINDINGS), 1);
    if ray_traced {
        format!(
            "enable wgpu_ray_query;\n{}",
            composed.replacen(
                "//#raytrace",
                &include_str!("../raytrace/shadow_rt.wgsl").replacen(
                    "//#transmission",
                    crate::three::raytrace::TRANSMISSION_WGSL,
                    1
                ),
                1
            )
        )
    } else {
        composed.replacen(
            "//#raytrace",
            "fn rt_shadow(p: vec3<f32>, n_dot_l: f32, pixel: vec2<f32>) -> vec3<f32> {\n    return vec3<f32>(-1.0);\n}\nfn rt_lamp_shadow(shape: u32, center: vec3<f32>, p: vec3<f32>, n: vec3<f32>, salt: u32) -> vec3<f32> {\n    return vec3<f32>(-1.0);\n}\nfn rt_misses_animated() -> bool {\n    return true;\n}",
            1,
        )
    }
}

/// Shader PBR du moteur avec la fonction `surface` donnée (ou celle par défaut).
pub(super) fn pbr_module(
    device: &wgpu::Device,
    label: &str,
    surface: Option<&str>,
) -> wgpu::ShaderModule {
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(pbr_source(surface, false).into()),
    })
}

/// Les pipelines PBR (opaque / verre, avec ou sans squelette, blend shapes) d'un shader,
/// pour une variante, vers les cibles HDR + normales.
pub(super) fn pbr_set(
    device: &wgpu::Device,
    (layout, morph_layout, glass_layout): (
        &wgpu::PipelineLayout,
        &wgpu::PipelineLayout,
        &wgpu::PipelineLayout,
    ),
    shader: &wgpu::ShaderModule,
    PbrVariant {
        samples,
        layers_and_style,
        detail,
    }: PbrVariant,
) -> PbrSet {
    let constants = [
        ("LAYERS_AND_STYLE", f64::from(u8::from(layers_and_style))),
        ("DETAIL", f64::from(u8::from(detail))),
    ];
    let opaque_targets = scene_targets(Some(wgpu::BlendState::ALPHA_BLENDING), SceneWrite::Surface);
    // Phase 75 (Vitrail) : les transparents vont dans les cibles de la transparence sans
    // tri (un seul échantillon, profondeur opaque relue par le shader).
    let glass_targets = crate::three::vitrail::oit_targets();
    let make = |label: &str, vs: &str, skinned: bool, transparent: bool| {
        let vs = match vs {
            _ if !detail => vs,
            "vs_main" => "vs_detail",
            "vs_skinned" => "vs_detail_skinned",
            "vs_morph" => "vs_detail_morph",
            _ => "vs_detail_morph_skinned",
        };
        let layout = if transparent {
            glass_layout
        } else if vs.contains("morph") {
            morph_layout
        } else {
            layout
        };
        let fragment = Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(match (transparent, detail) {
                (true, false) => "fs_oit",
                (true, true) => "fs_oit_detail",
                (false, false) => "fs_main",
                (false, true) => "fs_detail",
            }),
            compilation_options: wgpu::PipelineCompilationOptions {
                constants: &constants,
                ..Default::default()
            },
            targets: if transparent {
                &glass_targets
            } else {
                &opaque_targets
            },
        });
        if transparent {
            make_oit_pipeline(device, label, layout, (shader, vs), skinned, fragment)
        } else {
            make_pipeline(
                device,
                label,
                layout,
                (shader, vs),
                (skinned, samples),
                fragment,
                (wgpu::DepthBiasState::default(), true, None),
            )
        }
    };
    let ((opaque, skinned), ((glass, glass_skinned), (morph, morph_skinned))) = both(
        || {
            both(
                || make("se_render.pbr", "vs_main", false, false),
                || make("se_render.pbr_skinned", "vs_skinned", true, false),
            )
        },
        || {
            both(
                || {
                    both(
                        || make("se_render.pbr_glass", "vs_main", false, true),
                        || make("se_render.pbr_glass_skinned", "vs_skinned", true, true),
                    )
                },
                || {
                    both(
                        || make("se_render.pbr_morph", "vs_morph", false, false),
                        || {
                            make(
                                "se_render.pbr_morph_skinned",
                                "vs_morph_skinned",
                                true,
                                false,
                            )
                        },
                    )
                },
            )
        },
    );
    PbrSet {
        opaque,
        skinned,
        glass,
        glass_skinned,
        morph,
        morph_skinned,
    }
}

/// Coques de contour (statique, avec squelette) pour `samples` échantillons.
pub(super) fn outline_set(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    samples: u32,
) -> [wgpu::RenderPipeline; 2] {
    let targets = scene_targets(None, SceneWrite::Flat);
    let outline = |label: &str, vs: &str, skinned: bool| {
        make_pipeline(
            device,
            label,
            layout,
            (shader, vs),
            (skinned, samples),
            Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some("fs_outline"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &targets,
            }),
            (
                wgpu::DepthBiasState::default(),
                true,
                Some(wgpu::Face::Front),
            ),
        )
    };
    [
        outline("se_render.outline", "vs_outline", false),
        outline("se_render.outline_skinned", "vs_outline_skinned", true),
    ]
}

impl Renderer3d {
    /// Charge (ou recharge à chaud) un shader de matériau : `source` définit
    /// `fn surface(s: Surface) -> Surface`. Un même `name` garde le même identifiant.
    ///
    /// # Errors
    /// [`RenderError::Shader`] : WGSL invalide (ligne et colonne dans le fichier). L'ancienne
    /// version du shader reste alors en service.
    pub fn set_material_shader(
        &mut self,
        gpu: &GpuContext,
        name: &str,
        source: &str,
    ) -> Result<ShaderId, RenderError> {
        se_shader::check(source).map_err(|e| RenderError::Shader {
            name: name.to_owned(),
            message: e.to_string(),
        })?;
        let module = pbr_module(
            &gpu.device,
            &format!("se_render.material:{name}"),
            Some(source),
        );
        // Un jeu de pipelines pour chaque variante déjà utilisée.
        let pipelines = self
            .base
            .iter()
            .map(|(variant, _)| {
                let set = pbr_set(
                    &gpu.device,
                    (
                        &self.pbr_layout,
                        &self.pbr_morph_layout,
                        &self.pbr_glass_layout,
                    ),
                    &module,
                    *variant,
                );
                (*variant, set)
            })
            .collect();
        let id = self
            .custom
            .iter()
            .find(|(_, c)| c.name == name)
            .map_or(ShaderId(self.custom.len() as u32 + 1), |(id, _)| *id);
        self.custom.insert(
            id,
            CustomShader {
                name: name.to_owned(),
                module,
                pipelines,
            },
        );
        Ok(id)
    }

    /// Identifiant d'un shader de matériau déjà chargé.
    #[must_use]
    pub fn material_shader(&self, name: &str) -> Option<ShaderId> {
        self.custom
            .iter()
            .find(|(_, c)| c.name == name)
            .map(|(id, _)| *id)
    }

    pub(super) fn check_shaders(&self, instances: &[ModelInstance]) -> Result<(), RenderError> {
        let used = par_chunks(instances, |part, _| {
            let mut ids: Vec<ShaderId> = part
                .iter()
                .filter_map(|i| i.material.as_ref()?.shader)
                .collect();
            ids.sort_unstable();
            ids.dedup();
            ids
        });
        for id in used.into_iter().flatten() {
            if !self.custom.contains_key(&id) {
                let mut names: Vec<&str> = self.custom.values().map(|c| c.name.as_str()).collect();
                names.sort_unstable();
                return Err(RenderError::Shader {
                    name: format!("#{}", id.0),
                    message: format!(
                        "shader non chargé ; shaders chargés : {}",
                        if names.is_empty() {
                            "aucun".to_owned()
                        } else {
                            names.join(", ")
                        }
                    ),
                });
            }
        }
        Ok(())
    }
}
