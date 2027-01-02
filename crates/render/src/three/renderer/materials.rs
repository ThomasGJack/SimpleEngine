//! Pipelines des matières : passe PBR, transparence, contours et shaders d'un jeu.

use super::*;
use crate::three::pipelines::Job;
use crate::three::pipelines::RenderPipeline;

/// Pipelines PBR d'un shader (celui du moteur ou un shader de matériau personnalisé).
pub(super) struct PbrSet {
    opaque: Later<RenderPipeline>,
    /// Comme `opaque`, pour un maillage dont la profondeur est déjà dessinée (`depth_prepass`). Il ne
    /// l'écrit plus : un shader qui découpe ses pixels empêche sinon la carte graphique d'écarter,
    /// avant de les éclairer, ceux que cachent d'autres feuilles.
    laid: Option<Later<RenderPipeline>>,
    skinned: Later<RenderPipeline>,
    glass: Later<RenderPipeline>,
    glass_skinned: Later<RenderPipeline>,
    /// Voiles (`ShadingModel::Veil`), créés au premier qui se montre.
    veil: Later<RenderPipeline>,
    veil_skinned: Later<RenderPipeline>,
    /// Maillages à blend shapes (phase 32), opaques seulement.
    morph: Later<RenderPipeline>,
    morph_skinned: Later<RenderPipeline>,
}

impl PbrSet {
    /// Pipeline d'un maillage ; le verre ignore les blend shapes.
    pub(super) fn get(&self, transparent: bool, skinned: bool, morph: bool) -> &RenderPipeline {
        self.slot(transparent, skinned, morph).get()
    }

    /// Pipeline d'un maillage immobile de forme dont la profondeur est déjà dessinée.
    pub(super) fn laid(&self) -> Option<&Later<RenderPipeline>> {
        self.laid.as_ref()
    }

    /// Pipeline d'un voile.
    pub(super) fn veil(&self, skinned: bool) -> &RenderPipeline {
        if skinned {
            &self.veil_skinned
        } else {
            &self.veil
        }
        .get()
    }

    pub(super) fn slot(
        &self,
        transparent: bool,
        skinned: bool,
        morph: bool,
    ) -> &Later<RenderPipeline> {
        match (transparent, skinned, morph) {
            (false, false, false) => &self.opaque,
            (false, true, false) => &self.skinned,
            (false, false, true) => &self.morph,
            (false, true, true) => &self.morph_skinned,
            (true, false, _) => &self.glass,
            (true, true, _) => &self.glass_skinned,
        }
    }

    /// Ajoute à `jobs` les pipelines pas encore créés, les plus courants d'abord.
    pub(super) fn plan(&self, jobs: &mut Vec<Job>) {
        for slot in [
            &self.opaque,
            &self.skinned,
            &self.glass,
            &self.glass_skinned,
            &self.morph,
            &self.morph_skinned,
        ] {
            slot.plan(jobs);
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
    /// Peau, yeux et cheveux (phase 193) ; demande `detail`.
    pub(super) living: bool,
    /// Relief creusé par une carte de hauteur ; seulement avec `detail`.
    pub(super) relief: bool,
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
) -> RenderPipeline {
    let sides = (wgpu::FrontFace::Ccw, cull_mode);
    make_sided_pipeline(
        device,
        label,
        layout,
        (shader, vs_entry),
        (skinned, samples),
        fragment,
        (bias, depth_write, sides),
    )
}

/// Comme [`make_pipeline`], en disant dans quel sens tournent les triangles vus de face. Les faces
/// d'un cube sont des images en miroir : ils y tournent à l'envers.
pub(super) fn make_sided_pipeline(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::PipelineLayout,
    (shader, vs_entry): (&wgpu::ShaderModule, &str),
    (skinned, samples): (bool, u32),
    fragment: Option<wgpu::FragmentState<'_>>,
    (bias, depth_write, (front_face, cull_mode)): (
        wgpu::DepthBiasState,
        bool,
        (wgpu::FrontFace, Option<wgpu::Face>),
    ),
) -> RenderPipeline {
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
                front_face,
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
/// faces arrière comprises si `cull_mode` ne les écarte pas.
pub(super) fn make_oit_pipeline(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::PipelineLayout,
    (shader, vs_entry): (&wgpu::ShaderModule, &str),
    skinned: bool,
    fragment: Option<wgpu::FragmentState<'_>>,
    cull_mode: Option<wgpu::Face>,
) -> RenderPipeline {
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
                cull_mode,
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
    let composed = composed.replacen("//#baked", crate::three::baked::BAKED_WGSL, 1);
    let composed = composed.replacen("//#relief", include_str!("../hollow.wgsl"), 1);
    let sky = [
        data_source(0, CLOUD_BINDINGS),
        cover::source(0, COVER_BINDINGS),
    ];
    let composed = composed.replacen("//#clouds", &sky.join("\n"), 1);
    if ray_traced {
        format!(
            "enable wgpu_ray_query;\n{}",
            composed.replacen(
                "//#raytrace",
                &include_str!("../raytrace/shadow_rt.wgsl")
                    .replacen("//#shade", crate::three::caustics::SHADE_WGSL, 1)
                    .replacen("//#panes", crate::three::panes::PANES_WGSL, 1)
                    .replacen("//#memory", crate::three::raytrace::SHADOW_MEMORY_WGSL, 1)
                    .replacen(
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
            "fn rt_shadow(p: vec3<f32>, n: vec3<f32>, n_dot_l: f32, pixel: vec2<f32>, footprint: mat2x3<f32>) -> vec3<f32> {\n    return vec3<f32>(-1.0);\n}\nfn rt_lamp_shadow(shape: u32, center: vec3<f32>, p: vec3<f32>, n: vec3<f32>, salt: u32) -> vec3<f32> {\n    return vec3<f32>(-1.0);\n}\nfn traced_glass(p: vec2<i32>) -> vec4<f32> {\n    return vec4<f32>(0.0);\n}\nfn rt_misses_animated() -> bool {\n    return true;\n}\nfn rays_shade_sun() -> bool {\n    return false;\n}\nfn pane_light(p: vec3<f32>, n: vec3<f32>, pixel: vec2<f32>, footprint: mat2x3<f32>) -> PaneLight {\n    return PaneLight(vec3<f32>(0.0), vec3<f32>(0.0));\n}",
            1,
        )
    }
}

/// Shader PBR à ombres par rayons, avec les entrées qui tiennent la mémoire des ombres si la
/// carte graphique sait tester la profondeur avant elles (`noted`).
pub(crate) fn noted_source(noted: bool) -> String {
    let mut source = pbr_source(None, true);
    if noted {
        source.push_str(crate::three::raytrace::SHADOW_ENTRIES_WGSL);
    }
    source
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

/// Dispositions des pipelines PBR : ordinaire, blend shapes, verre.
pub(super) type PbrLayouts<'a> = (
    &'a wgpu::PipelineLayout,
    &'a wgpu::PipelineLayout,
    &'a wgpu::PipelineLayout,
);

/// Début du nom des pipelines des voiles.
const VEIL: &str = "se_render.veil";
const LAID: &str = "se_render.pbr_laid";

/// Ajoute à `sets` les pipelines PBR (opaque / verre, avec ou sans squelette, blend shapes)
/// d'un shader pour une variante, vers les cibles HDR + normales. Sans effet s'ils y sont.
/// `panes` : avec le soleil renvoyé par les vitres plates. `noted` : les objets opaques immobiles de
/// forme tiennent la mémoire des ombres ; un shader qui jette un pixel sans que la profondeur d'abord
/// dessinée le sache (couches, vivant) ne le peut pas.
pub(super) fn add_pbr_set(
    sets: &mut PbrSets,
    device: &wgpu::Device,
    (layout, morph_layout, glass_layout): PbrLayouts<'_>,
    (shader, panes, noted): (&wgpu::ShaderModule, bool, bool),
    variant: PbrVariant,
) {
    if for_variant(sets, variant).is_some() {
        return;
    }
    let PbrVariant {
        samples,
        layers_and_style,
        detail,
        living,
        relief,
    } = variant;
    let make = |label: &'static str, vs: &'static str, skinned: bool, transparent: bool| {
        let veil = label.starts_with(VEIL);
        let writes_depth = label != LAID;
        let vs = match vs {
            _ if !detail || veil => vs,
            "vs_main" => "vs_detail",
            "vs_skinned" => "vs_detail_skinned",
            "vs_morph" => "vs_detail_morph",
            _ => "vs_detail_morph_skinned",
        };
        let noted = noted
            && matches!(vs, "vs_main" | "vs_detail")
            && !(transparent || living || (detail && layers_and_style));
        let entry_point = Some(match (transparent, detail) {
            (false, false) if noted => "fs_main_noted",
            (false, true) if noted => "fs_detail_noted",
            _ if veil => "fs_veil",
            (true, false) => "fs_oit",
            (true, true) => "fs_oit_detail",
            (false, false) => "fs_main",
            (false, true) => "fs_detail",
        });
        let layout = if transparent {
            glass_layout
        } else if vs.contains("morph") {
            morph_layout
        } else {
            layout
        };
        let (device, layout, shader) = (device.clone(), layout.clone(), shader.clone());
        Later::new(move || {
            let constants = [
                ("LAYERS_AND_STYLE", f64::from(u8::from(layers_and_style))),
                ("DETAIL", f64::from(u8::from(detail))),
                ("LIVING", f64::from(u8::from(living))),
                ("RELIEF", f64::from(u8::from(relief))),
                ("PANES", f64::from(u8::from(panes))),
                ("REMEMBER", f64::from(u8::from(noted))),
            ];
            // Les autres shaders ne connaissent pas la dernière.
            let constants = &constants[..if noted { 6 } else { 5 }];
            let compilation_options = wgpu::PipelineCompilationOptions {
                constants,
                ..Default::default()
            };
            if transparent {
                // Phase 75 (Vitrail) : les transparents vont dans les cibles de la
                // transparence sans tri (un seul échantillon, profondeur opaque relue par le
                // shader).
                let fragment = Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point,
                    compilation_options,
                    targets: &crate::three::vitrail::oit_targets(),
                });
                // La face avant d'un voile vaut pour les deux : voir `fs_veil`.
                let cull = veil.then_some(wgpu::Face::Back);
                make_oit_pipeline(
                    &device,
                    label,
                    &layout,
                    (&shader, vs),
                    skinned,
                    fragment,
                    cull,
                )
            } else {
                // Un métal écrit un alpha juste au-dessus de 1 (`pbr.wgsl`) : mélangé, il retirerait
                // un centième de ce qui est derrière lui, soleil compris. Un objet `laid` est plein.
                let blend = writes_depth.then_some(wgpu::BlendState::ALPHA_BLENDING);
                let targets = scene_targets(blend, SceneWrite::Surface);
                let fragment = Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point,
                    compilation_options,
                    targets: &targets,
                });
                make_pipeline(
                    &device,
                    label,
                    &layout,
                    (&shader, vs),
                    (skinned, samples),
                    fragment,
                    (wgpu::DepthBiasState::default(), writes_depth, None),
                )
            }
        })
    };
    // Le verre ne dépend pas du nombre d'échantillons : il sert à toutes les variantes.
    let (glass, glass_skinned, veil, veil_skinned) = sets
        .iter()
        .find(|(v, _)| (v.layers_and_style, v.detail) == (layers_and_style, detail))
        .map_or_else(
            || {
                (
                    make("se_render.pbr_glass", "vs_main", false, true),
                    make("se_render.pbr_glass_skinned", "vs_skinned", true, true),
                    make(VEIL, "vs_main", false, true),
                    make("se_render.veil_skinned", "vs_skinned", true, true),
                )
            },
            |(_, set)| {
                (
                    set.glass.clone(),
                    set.glass_skinned.clone(),
                    set.veil.clone(),
                    set.veil_skinned.clone(),
                )
            },
        );
    let set = PbrSet {
        opaque: make("se_render.pbr", "vs_main", false, false),
        // Dans une page, chaque pipeline de plus se compile au chargement. Sur un téléphone, il se
        // compile pendant les premières images : Arène en restait à une image par seconde, et
        // Android la déclarait bloquée.
        laid: (!(living || cfg!(any(target_arch = "wasm32", target_os = "android"))))
            .then(|| make(LAID, "vs_main", false, false)),
        skinned: make("se_render.pbr_skinned", "vs_skinned", true, false),
        glass,
        glass_skinned,
        veil,
        veil_skinned,
        morph: make("se_render.pbr_morph", "vs_morph", false, false),
        morph_skinned: make(
            "se_render.pbr_morph_skinned",
            "vs_morph_skinned",
            true,
            false,
        ),
    };
    sets.push((variant, set));
}

/// Coques de contour (statique, avec squelette) pour `samples` échantillons.
pub(super) fn outline_set(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    samples: u32,
) -> [RenderPipeline; 2] {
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
        let mut pipelines = PbrSets::new();
        for (variant, _) in &self.base {
            let layouts = (
                &self.pbr_layout,
                &self.pbr_morph_layout,
                &self.pbr_glass_layout,
            );
            add_pbr_set(
                &mut pipelines,
                &gpu.device,
                layouts,
                (&module, false, false),
                *variant,
            );
        }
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

    pub(super) fn check_shaders<T: Borrow<ModelInstance> + Sync>(
        &self,
        instances: &[T],
    ) -> Result<(), RenderError> {
        let used = par_chunks(instances, |part, _| {
            let mut ids: Vec<ShaderId> = part
                .iter()
                .filter_map(|i| i.borrow().material.as_ref()?.shader)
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
