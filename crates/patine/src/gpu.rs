//! Calcul des cartes sur la carte graphique.
//!
//! Chaque image est dessinée par carreaux de 512 pixels, envoyés séparément : un graphe lourd ne
//! bloque jamais la carte assez longtemps pour que le système la redémarre.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use image::RgbaImage;
use sha2::{Digest, Sha256};
use wgpu::util::DeviceExt;

use crate::PatineError;
use crate::program::{Buffer, FIRST_TEXTURE, Map, Pass, Program, Step};
use crate::shader::Uniform;

/// Côté d'un carreau, en pixels.
const TILE: u32 = 512;
/// Shaders gardés en mémoire.
const KEPT: usize = 256;

type Module = (naga::Module, naga::valid::ModuleInfo);

/// Lit et vérifie un shader, sans carte graphique.
///
/// # Errors
/// [`PatineError::Shader`] avec la ligne fautive.
pub fn check(pass: &Pass) -> Result<Module, PatineError> {
    let options = naga::front::glsl::Options::from(naga::ShaderStage::Fragment);
    let module = naga::front::glsl::Frontend::default()
        .parse(&options, &pass.glsl)
        .map_err(|e| PatineError::Shader(e.emit_to_string(&pass.glsl)))?;
    let info = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::default(),
    )
    .validate(&module)
    .map_err(|e| PatineError::Shader(e.emit_to_string(&pass.glsl)))?;
    Ok((module, info))
}

struct Pipeline {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
}

#[derive(Clone)]
struct Target {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
}

/// Calcule des matières ; garde les shaders compilés d'un calcul à l'autre.
pub struct Baker {
    device: wgpu::Device,
    queue: wgpu::Queue,
    full_screen: wgpu::ShaderModule,
    smooth: wgpu::Sampler,
    sharp: wgpu::Sampler,
    black: Target,
    pipelines: HashMap<[u8; 32], Arc<Pipeline>>,
    reducers: HashMap<wgpu::TextureFormat, Arc<Pipeline>>,
}

impl Baker {
    /// Prépare le calcul sur ce périphérique.
    #[must_use]
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let sampler = |filter, mipmap_filter| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("se_patine.sampler"),
                address_mode_u: wgpu::AddressMode::Repeat,
                address_mode_v: wgpu::AddressMode::Repeat,
                mag_filter: filter,
                min_filter: filter,
                mipmap_filter,
                ..wgpu::SamplerDescriptor::default()
            })
        };
        Self {
            full_screen: device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("se_patine.fullscreen"),
                source: wgpu::ShaderSource::Wgsl(include_str!("fullscreen.wgsl").into()),
            }),
            smooth: sampler(wgpu::FilterMode::Linear, wgpu::MipmapFilterMode::Linear),
            sharp: sampler(wgpu::FilterMode::Nearest, wgpu::MipmapFilterMode::Nearest),
            black: target(device, 1, 1, wgpu::TextureFormat::Rgba16Float, 1),
            device: device.clone(),
            queue: queue.clone(),
            pipelines: HashMap::new(),
            reducers: HashMap::new(),
        }
    }

    /// Calcule toutes les cartes d'un programme en `size` × `size` pixels.
    ///
    /// `load` lit une image du projet citée par le graphe.
    ///
    /// # Errors
    /// Shader refusé, ou erreur de la carte graphique.
    pub fn run(
        &mut self,
        program: &Program,
        size: u32,
        load: &dyn Fn(&str) -> Option<RgbaImage>,
    ) -> Result<BTreeMap<Map, RgbaImage>, PatineError> {
        let scopes = [
            self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory),
            self.device.push_error_scope(wgpu::ErrorFilter::Validation),
        ];
        let result = self.draw(program, size.clamp(1, 8192), load);
        let mut problem = None;
        for scope in scopes.into_iter().rev() {
            let waiting = std::pin::pin!(scope.pop());
            let mut context = std::task::Context::from_waker(std::task::Waker::noop());
            // Hors navigateur, la réponse est immédiate.
            if let std::task::Poll::Ready(Some(error)) = waiting.poll(&mut context) {
                problem = Some(PatineError::Gpu(error.to_string()));
            }
        }
        match problem {
            Some(problem) => Err(problem),
            None => result,
        }
    }

    fn draw(
        &mut self,
        program: &Program,
        size: u32,
        load: &dyn Fn(&str) -> Option<RgbaImage>,
    ) -> Result<BTreeMap<Map, RgbaImage>, PatineError> {
        let mut state = State::default();
        for (texture, path) in &program.images {
            let Some(picture) = load(path) else { continue };
            let (w, h) = picture.dimensions();
            #[allow(clippy::cast_precision_loss)]
            state
                .fixed
                .insert(format!("{texture}_ratio"), (h as f32 / w as f32).to_bits());
            let format = wgpu::TextureFormat::Rgba8Unorm;
            let place = target(&self.device, w, h, format, 1);
            self.queue.write_texture(
                place.texture.as_image_copy(),
                &picture,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * w),
                    rows_per_image: None,
                },
                place.texture.size(),
            );
            state.textures.insert(texture.clone(), place);
        }
        self.steps(&program.steps, &mut state)?;
        let mut waiting = Vec::new();
        for (map, pass) in &program.maps {
            let place = target(&self.device, size, size, wgpu::TextureFormat::Rgba8Unorm, 1);
            self.fill(pass, &place, &state)?;
            waiting.push((*map, self.read_back(&place.texture)));
        }
        let mut out = BTreeMap::new();
        for (map, buffer) in waiting {
            out.insert(map, self.finish(&buffer, size)?);
        }
        Ok(out)
    }

    fn steps(&mut self, steps: &[Step], state: &mut State) -> Result<(), PatineError> {
        for step in steps {
            match step {
                Step::Fill { texture, buffer } => {
                    let place = self.buffer(buffer, buffer.size, state)?;
                    state.textures.insert(texture.clone(), place);
                }
                Step::Loop {
                    texture,
                    previous,
                    counter,
                    start,
                    inner,
                    turn,
                    turns,
                    shrink,
                } => {
                    state.fixed.insert(counter.clone(), 0);
                    let mut last = self.buffer(start, start.size, state)?;
                    for i in 1..=*turns {
                        state.textures.insert(previous.clone(), last);
                        state.fixed.insert(counter.clone(), i);
                        self.steps(inner, state)?;
                        let side = if *shrink {
                            (turn.size >> i.min(31)).max(4)
                        } else {
                            turn.size
                        };
                        last = self.buffer(turn, side, state)?;
                    }
                    state.textures.insert(previous.clone(), last.clone());
                    state.textures.insert(texture.clone(), last);
                }
            }
        }
        Ok(())
    }

    fn buffer(&mut self, buffer: &Buffer, size: u32, state: &State) -> Result<Target, PatineError> {
        let format = if buffer.precise {
            wgpu::TextureFormat::Rgba32Float
        } else {
            wgpu::TextureFormat::Rgba16Float
        };
        let levels = if buffer.mips { size.ilog2() + 1 } else { 1 };
        let place = target(&self.device, size, size, format, levels);
        self.fill(&buffer.pass, &place, state)?;
        if levels > 1 {
            self.reduce(&place.texture, format);
        }
        Ok(place)
    }

    fn pipeline(
        &mut self,
        pass: &Pass,
        format: wgpu::TextureFormat,
    ) -> Result<Arc<Pipeline>, PatineError> {
        let mut hash = Sha256::new();
        hash.update(format!("{format:?}"));
        hash.update(&pass.glsl);
        let key: [u8; 32] = hash.finalize().into();
        if let Some(known) = self.pipelines.get(&key) {
            return Ok(Arc::clone(known));
        }
        let limit = self.device.limits().max_sampled_textures_per_shader_stage as usize;
        if pass.textures.len() > limit {
            return Err(PatineError::Gpu(format!(
                "une carte lit {} images intermédiaires, cette carte graphique en permet {limit} ; retirer des nœuds buffer",
                pass.textures.len()
            )));
        }
        let (module, _) = check(pass)?;
        let module = self
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("se_patine.nodes"),
                source: wgpu::ShaderSource::Naga(Cow::Owned(module)),
            });
        let entry = |binding: usize, ty| wgpu::BindGroupLayoutEntry {
            #[allow(clippy::cast_possible_truncation)]
            binding: binding as u32,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let mut entries = vec![
            entry(
                0,
                wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
            ),
            entry(
                1,
                wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            ),
            entry(
                2,
                wgpu::BindingType::Sampler(wgpu::SamplerBindingType::NonFiltering),
            ),
        ];
        for (i, _) in pass.textures.iter().enumerate() {
            let sharp = pass
                .glsl
                .contains(&format!("sampler2D({}_image, mm_sharp)", pass.textures[i]));
            entries.push(entry(
                i + FIRST_TEXTURE,
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: !sharp },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
            ));
        }
        let built = Arc::new(self.build(&entries, &module, "main", format));
        if self.pipelines.len() >= KEPT {
            self.pipelines.clear();
        }
        self.pipelines.insert(key, Arc::clone(&built));
        Ok(built)
    }

    fn build(
        &self,
        entries: &[wgpu::BindGroupLayoutEntry],
        module: &wgpu::ShaderModule,
        entry: &str,
        format: wgpu::TextureFormat,
    ) -> Pipeline {
        let layout = self
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("se_patine.layout"),
                entries,
            });
        let pipeline_layout = self
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("se_patine.pipeline_layout"),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            });
        let pipeline = self
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("se_patine.pipeline"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &self.full_screen,
                    entry_point: Some("corner"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module,
                    entry_point: Some(entry),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(format.into())],
                }),
                multiview_mask: None,
                cache: None,
            });
        Pipeline { layout, pipeline }
    }

    /// Dessine une passe dans le premier niveau de `place`.
    fn fill(&mut self, pass: &Pass, place: &Target, state: &State) -> Result<(), PatineError> {
        let size = place.texture.width();
        let pipeline = self.pipeline(pass, place.texture.format())?;
        #[allow(clippy::cast_precision_loss)]
        let bytes = pack(&pass.uniforms, |name| {
            if name == "mm_size" {
                Some((size as f32).to_bits())
            } else {
                state.fixed.get(name).copied()
            }
        });
        let params = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("se_patine.params"),
                contents: &bytes,
                usage: wgpu::BufferUsages::STORAGE,
            });
        let mut entries = vec![
            wgpu::BindGroupEntry {
                binding: 0,
                resource: params.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(&self.smooth),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(&self.sharp),
            },
        ];
        for (i, name) in pass.textures.iter().enumerate() {
            let source = state.textures.get(name).unwrap_or(&self.black);
            entries.push(wgpu::BindGroupEntry {
                #[allow(clippy::cast_possible_truncation)]
                binding: (i + FIRST_TEXTURE) as u32,
                resource: wgpu::BindingResource::TextureView(&source.view),
            });
        }
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_patine.group"),
            layout: &pipeline.layout,
            entries: &entries,
        });
        let target = first_level(&place.texture, 0);
        for y in (0..size).step_by(TILE as usize) {
            for x in (0..size).step_by(TILE as usize) {
                let tile = (x, y, TILE.min(size - x), TILE.min(size - y));
                self.draw_tile(&pipeline.pipeline, &group, &target, tile);
            }
        }
        Ok(())
    }

    fn draw_tile(
        &self,
        pipeline: &wgpu::RenderPipeline,
        group: &wgpu::BindGroup,
        view: &wgpu::TextureView,
        (x, y, w, h): (u32, u32, u32, u32),
    ) {
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("se_patine.tile"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("se_patine.tile"),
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
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, group, &[]);
            pass.set_scissor_rect(x, y, w, h);
            pass.draw(0..3, 0..1);
        }
        self.queue.submit([encoder.finish()]);
    }

    /// Remplit les niveaux réduits d'une texture.
    fn reduce(&mut self, texture: &wgpu::Texture, format: wgpu::TextureFormat) {
        let known = self.reducers.get(&format).map(Arc::clone);
        let pipeline = known.unwrap_or_else(|| {
            let entry = wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            };
            let built = Arc::new(self.build(&[entry], &self.full_screen, "reduce", format));
            self.reducers.insert(format, Arc::clone(&built));
            built
        });
        for level in 1..texture.mip_level_count() {
            let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("se_patine.reduce"),
                layout: &pipeline.layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&first_level(texture, level - 1)),
                }],
            });
            let side = (texture.width() >> level).max(1);
            let view = first_level(texture, level);
            self.draw_tile(&pipeline.pipeline, &group, &view, (0, 0, side, side));
        }
    }

    fn read_back(&self, texture: &wgpu::Texture) -> wgpu::Buffer {
        let row = padded_row(texture.width());
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_patine.read"),
            size: u64::from(row) * u64::from(texture.height()),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("se_patine.read"),
            });
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: None,
                },
            },
            texture.size(),
        );
        self.queue.submit([encoder.finish()]);
        buffer
    }

    fn finish(&self, buffer: &wgpu::Buffer, size: u32) -> Result<RgbaImage, PatineError> {
        let gpu = |e: &dyn std::fmt::Display| PatineError::Gpu(e.to_string());
        let (sender, receiver) = std::sync::mpsc::channel();
        buffer.map_async(wgpu::MapMode::Read, .., move |result| {
            // Le calcul a pu être abandonné entre-temps.
            let _ = sender.send(result);
        });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| gpu(&e))?;
        receiver.recv().map_err(|e| gpu(&e))?.map_err(|e| gpu(&e))?;
        let mapped = buffer.get_mapped_range(..).map_err(|e| gpu(&e))?;
        let mut pixels = Vec::with_capacity((size * size * 4) as usize);
        for row in mapped.chunks(padded_row(size) as usize) {
            pixels.extend_from_slice(&row[..(size * 4) as usize]);
        }
        drop(mapped);
        RgbaImage::from_raw(size, size, pixels)
            .ok_or_else(|| PatineError::Gpu("image incomplète".to_owned()))
    }
}

/// Textures déjà calculées et réglages imposés par le calcul (tour de boucle, proportions).
#[derive(Default)]
struct State {
    textures: HashMap<String, Target>,
    fixed: HashMap<String, u32>,
}

fn padded_row(width: u32) -> u32 {
    (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
}

fn first_level(texture: &wgpu::Texture, level: u32) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor {
        label: Some("se_patine.level"),
        base_mip_level: level,
        mip_level_count: Some(1),
        ..wgpu::TextureViewDescriptor::default()
    })
}

fn target(
    device: &wgpu::Device,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
    levels: u32,
) -> Target {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("se_patine.target"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    Target { texture, view }
}

/// Range les réglages dans le tampon : ils sont triés du plus gros au plus petit, donc sans trou.
fn pack(uniforms: &[Uniform], fixed: impl Fn(&str) -> Option<u32>) -> Vec<u8> {
    let mut words: Vec<u32> = Vec::new();
    for uniform in uniforms {
        match fixed(&uniform.name) {
            Some(value) => words.push(value),
            None => words.extend_from_slice(&uniform.data),
        }
    }
    while !words.len().is_multiple_of(4) {
        words.push(0);
    }
    bytemuck::cast_slice(&words).to_vec()
}
