//! Phase 124 : sortie HDR dans une fenêtre.
//!
//! Sur un écran HDR, la surface passe en scRGB : 16 bits flottants, linéaire, primaires sRGB,
//! valeurs au-delà de 1. Tout le rendu garde 1 = blanc d'un écran ordinaire (interface,
//! sprites, textes restent donc à la même luminosité) ; seules les hautes lumières de la scène
//! 3D vont plus haut, jusqu'à la marge de l'écran. Une dernière passe met ce blanc à la bonne
//! luminance : sous Windows, 1 en scRGB vaut 80 cd/m².

/// Format de la surface HDR.
pub(crate) const HDR_SURFACE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Luminance de 1 en scRGB (cd/m²).
const SCRGB_WHITE_NITS: f32 = 80.0;
/// Blanc de l'interface si le système ne donne pas le sien (cd/m², recommandation BT.2408).
const DEFAULT_PAPER_WHITE: f32 = 203.0;
/// Pointe supposée d'un écran HDR qui ne donne pas la sienne (cd/m²).
const DEFAULT_PEAK: f32 = 800.0;

/// Quand sortir en HDR.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HdrChoice {
    /// Jamais.
    #[default]
    Off,
    /// Si le système dit que l'écran est en mode HDR.
    Auto,
    /// Aussi quand le système ne dit rien de l'écran.
    On,
}

/// Sortie HDR demandée.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct HdrRequest {
    /// Quand sortir en HDR.
    pub choice: HdrChoice,
    /// Luminance du blanc de l'interface (cd/m²) ; `None` = réglage du système.
    pub paper_white: Option<f32>,
    /// Luminance la plus forte (cd/m²) ; `None` = celle de l'écran.
    pub peak: Option<f32>,
}

/// État de la sortie HDR.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct HdrStatus {
    /// La fenêtre affiche en HDR.
    pub active: bool,
    /// Pourquoi, en clair.
    pub reason: String,
    /// Marge des hautes lumières : multiple du blanc de l'interface (1 = aucune).
    pub headroom: f32,
    /// Blanc de l'interface (cd/m²).
    pub paper_white_nits: f32,
    /// Luminance la plus forte utilisée (cd/m²).
    pub peak_nits: f32,
    /// Pointe annoncée par l'écran (cd/m²), si le système la donne.
    pub display_peak_nits: Option<f32>,
    /// Facteur de la dernière passe (blanc de l'interface en scRGB).
    #[serde(skip)]
    pub(crate) scale: f32,
}

impl Default for HdrStatus {
    fn default() -> Self {
        Self::off("coupé (réglage « off »)".to_owned())
    }
}

impl HdrStatus {
    fn off(reason: String) -> Self {
        Self {
            active: false,
            reason,
            headroom: 1.0,
            paper_white_nits: DEFAULT_PAPER_WHITE,
            peak_nits: DEFAULT_PAPER_WHITE,
            display_peak_nits: None,
            scale: 1.0,
        }
    }
}

/// `true` si la surface accepte la sortie HDR.
pub(crate) fn supported(caps: &wgpu::SurfaceCapabilities) -> bool {
    caps.color_spaces(HDR_SURFACE_FORMAT)
        .contains(wgpu::SurfaceColorSpaces::EXTENDED_SRGB_LINEAR)
}

/// Décide de la sortie d'après la demande, la surface et ce que le système dit de l'écran.
pub(crate) fn plan(
    request: &HdrRequest,
    supported: bool,
    display: &wgpu::DisplayHdrInfo,
) -> HdrStatus {
    if request.choice == HdrChoice::Off {
        return HdrStatus::default();
    }
    if !supported {
        return HdrStatus::off(
            "impossible : la fenêtre n'accepte pas l'espace scRGB (pilote ou système sans HDR)"
                .to_owned(),
        );
    }
    let positive = |v: Option<f32>| v.filter(|n| n.is_finite() && *n > 0.0);
    let luminance = display.luminance;
    let known = display.tone_map_headroom();
    match known {
        Some(h) if h <= 1.0 => {
            return HdrStatus::off(
                "l'écran est en mode standard : activer le HDR dans les réglages d'affichage du système"
                    .to_owned(),
            );
        }
        None if request.choice == HdrChoice::Auto => {
            return HdrStatus::off(
                "le système ne dit pas si l'écran est en HDR ; mode « on » pour forcer".to_owned(),
            );
        }
        _ => {}
    }
    let paper = positive(request.paper_white)
        .or(positive(luminance.and_then(|l| l.sdr_white_nits)))
        .unwrap_or(DEFAULT_PAPER_WHITE)
        .clamp(80.0, 1000.0);
    let display_peak = positive(luminance.and_then(|l| l.max_nits));
    // Sans luminance (macOS), 1 vaut déjà le blanc du système et la marge vient de lui.
    let relative = luminance.is_none();
    let peak = positive(request.peak)
        .or(display_peak)
        .unwrap_or_else(|| {
            known
                .filter(|_| relative)
                .map_or(DEFAULT_PEAK, |h| h * paper)
        })
        .clamp(paper, 10_000.0);
    HdrStatus {
        active: true,
        reason: if known.is_some() {
            "actif : l'écran est en mode HDR".to_owned()
        } else {
            "actif : forcé, le système ne dit rien de l'écran".to_owned()
        },
        headroom: peak / paper,
        paper_white_nits: paper,
        peak_nits: peak,
        display_peak_nits: display_peak,
        scale: if relative {
            1.0
        } else {
            paper / SCRGB_WHITE_NITS
        },
    }
}

/// Dernière passe : multiplie l'image par la luminance du blanc. Un simple mélange matériel
/// (destination × constante), sans texture intermédiaire.
pub(crate) struct WhiteScale(wgpu::RenderPipeline);

impl WhiteScale {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.hdr_white"),
            source: wgpu::ShaderSource::Wgsl(
                "@vertex
                fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
                    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
                    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
                }
                @fragment
                fn fs() -> @location(0) vec4<f32> { return vec4<f32>(0.0); }"
                    .into(),
            ),
        });
        let scale = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Zero,
            dst_factor: wgpu::BlendFactor::Constant,
            operation: wgpu::BlendOperation::Add,
        };
        let keep = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Zero,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        Self(
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("se_render.hdr_white"),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: HDR_SURFACE_FORMAT,
                        blend: Some(wgpu::BlendState {
                            color: scale,
                            alpha: keep,
                        }),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            }),
        )
    }

    pub(crate) fn draw(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        scale: f32,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("se_render.hdr_white"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let scale = f64::from(scale);
        pass.set_pipeline(&self.0);
        pass.set_blend_constant(wgpu::Color {
            r: scale,
            g: scale,
            b: scale,
            a: 1.0,
        });
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn windows(max: f32, white: f32, hdr: bool) -> wgpu::DisplayHdrInfo {
        wgpu::DisplayHdrInfo {
            luminance: Some(wgpu::DisplayLuminance {
                max_nits: Some(max),
                sdr_white_nits: Some(white),
                ..Default::default()
            }),
            coarse: Some(wgpu::DisplayCoarseRange {
                high_dynamic_range: Some(hdr),
                gamut: None,
            }),
            ..Default::default()
        }
    }

    const AUTO: HdrRequest = HdrRequest {
        choice: HdrChoice::Auto,
        paper_white: None,
        peak: None,
    };

    #[test]
    fn follows_the_windows_display() {
        let s = plan(&AUTO, true, &windows(1000.0, 200.0, true));
        assert!(s.active, "{s:?}");
        assert_eq!((s.headroom, s.scale), (5.0, 2.5));
        // Réglages du joueur.
        let request = HdrRequest {
            paper_white: Some(160.0),
            peak: Some(640.0),
            ..AUTO
        };
        let s = plan(&request, true, &windows(1000.0, 200.0, true));
        assert_eq!((s.headroom, s.scale), (4.0, 2.0));
    }

    #[test]
    fn stays_standard_with_a_reason() {
        let s = plan(&AUTO, true, &windows(300.0, 80.0, false));
        assert!(!s.active && s.reason.contains("mode standard"), "{s:?}");
        assert_eq!((s.headroom, s.scale), (1.0, 1.0));
        let s = plan(&AUTO, false, &windows(1000.0, 200.0, true));
        assert!(!s.active && s.reason.contains("scRGB"), "{s:?}");
        let s = plan(&AUTO, true, &wgpu::DisplayHdrInfo::default());
        assert!(!s.active && s.reason.contains("« on »"), "{s:?}");
        assert!(!plan(&HdrRequest::default(), true, &windows(1000.0, 200.0, true)).active);
    }

    #[test]
    fn unknown_or_relative_displays() {
        let on = HdrRequest {
            choice: HdrChoice::On,
            ..AUTO
        };
        let s = plan(&on, true, &wgpu::DisplayHdrInfo::default());
        assert!(s.active && s.headroom > 3.0 && s.scale == 1.0, "{s:?}");
        // macOS : marge donnée directement.
        let mac = wgpu::DisplayHdrInfo {
            headroom: Some(wgpu::DisplayHeadroom {
                current: Some(2.0),
                ..Default::default()
            }),
            ..Default::default()
        };
        let s = plan(&AUTO, true, &mac);
        assert!((s.headroom - 2.0).abs() < 1e-5 && s.scale == 1.0, "{s:?}");
    }

    const SIDE: u32 = 128;

    /// Flottant 16 bits → 32 bits (valeurs positives normales ou nulles).
    fn half(bits: u16) -> f32 {
        let exponent = i32::from(bits >> 10 & 31);
        let mantissa = f32::from(bits & 1023) / 1024.0;
        match exponent {
            0 => mantissa * 2f32.powi(-14),
            _ => (1.0 + mantissa) * 2f32.powi(exponent - 15),
        }
    }

    /// Rend une scène dans une cible flottante et relit les pixels (rouge, vert, bleu).
    fn render(
        gpu: &crate::GpuContext,
        three: &mut crate::Renderer3d,
        frame: &crate::Frame3d<'_>,
        white: Option<(&WhiteScale, f32)>,
    ) -> Vec<[f32; 3]> {
        let size = wgpu::Extent3d {
            width: SIDE,
            height: SIDE,
            depth_or_array_layers: 1,
        };
        let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_SURFACE_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = target.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        three
            .draw(gpu, &mut encoder, &view, (SIDE, SIDE), frame)
            .unwrap();
        if let Some((pass, scale)) = white {
            pass.draw(&mut encoder, &view, scale);
        }
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(SIDE * SIDE * 8),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(SIDE * 8),
                    rows_per_image: None,
                },
            },
            size,
        );
        gpu.queue.submit([encoder.finish()]);
        buffer.map_async(wgpu::MapMode::Read, .., |r| r.unwrap());
        gpu.wait_idle().unwrap();
        let data = buffer.get_mapped_range(..).unwrap().to_vec();
        data.as_chunks::<8>()
            .0
            .iter()
            .map(|p| [0, 2, 4].map(|i| half(u16::from_le_bytes([p[i], p[i + 1]]))))
            .collect()
    }

    #[test]
    fn highlights_go_above_white_and_the_rest_stays() {
        let gpu = match crate::GpuContext::new_headless() {
            Ok(gpu) => gpu,
            Err(e) if std::env::var_os("SE_REQUIRE_GPU").is_none() => {
                eprintln!("pas de GPU, test ignoré : {e}");
                return;
            }
            Err(e) => panic!("{e}"),
        };
        let mut three = crate::Renderer3d::new(&gpu, HDR_SURFACE_FORMAT).unwrap();
        let cube = three
            .load_model(&gpu, &crate::ModelData::builtin("@cube").unwrap())
            .unwrap();
        // Une rangée de cubes du presque noir au très lumineux.
        let row: Vec<_> = (0..7)
            .map(|i| {
                let v = 0.02 * 4f32.powi(i);
                crate::ModelInstance {
                    tint: [v, v, v, 1.0],
                    ..crate::ModelInstance::new(
                        cube,
                        glam::Mat4::from_translation(glam::Vec3::new(i as f32 - 3.0, 0.0, 0.0)),
                    )
                }
            })
            .collect();
        let camera = crate::Camera3d::look_at(glam::Vec3::new(0.0, 0.5, 9.0), glam::Vec3::ZERO);
        let frame = crate::Frame3d {
            post: crate::PostSettings::off(),
            ..crate::Frame3d::new(camera, &row)
        };
        three.set_hdr_headroom(1.0);
        let standard = render(&gpu, &mut three, &frame, None);
        three.set_hdr_headroom(5.0);
        let hdr = render(&gpu, &mut three, &frame, None);
        let white = WhiteScale::new(&gpu.device);
        let scaled = render(&gpu, &mut three, &frame, Some((&white, 2.5)));

        let peak = |image: &[[f32; 3]]| image.iter().flatten().copied().fold(0.0, f32::max);
        assert!(peak(&standard) <= 1.001, "{}", peak(&standard));
        let top = peak(&hdr);
        assert!((1.5..=5.01).contains(&top), "pointe {top}");
        let mut dark = 0;
        for ((s, h), w) in standard.iter().zip(&hdr).zip(&scaled) {
            for c in 0..3 {
                assert!(h[c] >= s[c] - 0.01, "jamais plus sombre : {s:?} {h:?}");
                assert!(
                    (w[c] - h[c] * 2.5).abs() < 0.02 * (1.0 + w[c]),
                    "{h:?} {w:?}"
                );
            }
            // Tons sombres et moyens (jusqu'à 35 % en sRGB) : la même image.
            if s.iter().all(|v| *v < 0.1) {
                dark += 1;
                assert!(
                    s.iter().zip(h).all(|(a, b)| (a - b).abs() < 0.004),
                    "{s:?} {h:?}"
                );
            }
        }
        assert!(dark > 200, "{dark} pixels sombres");
    }
}
