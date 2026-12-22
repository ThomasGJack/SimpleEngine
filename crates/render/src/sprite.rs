//! Rendu de sprites 2D : pipeline wgpu, textures chargées, regroupement des appels de dessin.

use std::path::Path;

use bytemuck::{Pod, Zeroable};
use glam::Vec2;
use wgpu::util::DeviceExt;

use crate::error::format_ids;
use crate::texture::GpuTexture;
use crate::{Camera2d, GpuContext, ImageData, RenderError, TextureFilter, TextureId};

/// Un sprite à dessiner pour cette image.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sprite {
    /// Texture à afficher.
    pub texture: TextureId,
    /// Centre du sprite dans le monde, en mètres.
    pub position: Vec2,
    /// Taille affichée, en mètres (une valeur négative retourne l'image).
    pub size: Vec2,
    /// Rotation autour du centre, en radians, sens anti-horaire.
    pub rotation: f32,
    /// Teinte multipliée à la texture (RGBA linéaire, 1.0 = inchangé).
    pub color: [f32; 4],
    /// Filtrage propre à ce sprite ; `None` = filtrage par défaut du projet.
    pub filter: Option<TextureFilter>,
    /// Partie de la texture affichée : `[u0, v0, u1, v1]` dans `[0, 1]`, `v = 0` en haut
    /// (frame d'une spritesheet). [`Sprite::FULL_UV`] = toute l'image.
    pub uv: [f32; 4],
    /// Rotation de l'image dans son cadre, autour du centre de `uv` (radians, sens
    /// anti-horaire) : le cadre ne bouge pas (minimap qui tourne avec le joueur, phase 144).
    pub uv_rotation: f32,
    /// Rayon des coins arrondis, en mètres (0 = aucun ; la moitié du côté = disque).
    pub radius: f32,
    /// Arc de cercle au lieu d'un rectangle (cadran) : inscrit dans `size`, d'une couleur unie,
    /// net à toutes les tailles. `uv` et `radius` ne servent alors pas.
    pub arc: Option<SpriteArc>,
}

/// Arc de cercle dessiné par un sprite.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpriteArc {
    /// Départ, en radians depuis le haut, sens horaire.
    pub start: f32,
    /// Ouverture, en radians (sens horaire).
    pub sweep: f32,
    /// Épaisseur, en mètres, vers l'intérieur.
    pub width: f32,
}

impl Sprite {
    /// Sprite sans teinte, avec le filtrage par défaut.
    #[must_use]
    pub fn new(texture: TextureId, position: Vec2, size: Vec2) -> Self {
        Self {
            texture,
            position,
            size,
            rotation: 0.0,
            color: [1.0; 4],
            filter: None,
            uv: Self::FULL_UV,
            uv_rotation: 0.0,
            radius: 0.0,
            arc: None,
        }
    }

    /// Toute la texture.
    pub const FULL_UV: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

    /// Coordonnées UV d'un rectangle de pixels `[x, y, largeur, hauteur]` (origine en haut à
    /// gauche) dans une texture de `texture_size` pixels.
    #[must_use]
    pub fn uv_from_pixels(rect: [u32; 4], texture_size: (u32, u32)) -> [f32; 4] {
        let (w, h) = (texture_size.0.max(1) as f32, texture_size.1.max(1) as f32);
        let [x, y, rw, rh] = rect.map(|v| v as f32);
        [x / w, y / h, (x + rw) / w, (y + rh) / h]
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct SpriteInstance {
    position: [f32; 2],
    size: [f32; 2],
    color: [f32; 4],
    /// (cos, sin) de la rotation, calculés une fois par sprite côté CPU.
    rotation: [f32; 2],
    /// Rectangle UV affiché `[u0, v0, u1, v1]`.
    uv: [f32; 4],
    /// (cos, sin) de la rotation de l'image dans son cadre, rayon des coins, épaisseur d'un arc
    /// (`uv` porte alors son départ et son ouverture).
    shape: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct CameraUniform {
    view_proj: [[f32; 4]; 4],
    /// Matrice de couleur (accessibilité), colonnes complétées à 4 (alignement WGSL `mat3x3`).
    color_matrix: [[f32; 4]; 3],
}

/// Matrice 3×3 (lignes) → colonnes WGSL alignées sur 16 octets.
fn matrix_columns(m: &[[f32; 3]; 3]) -> [[f32; 4]; 3] {
    let col = |c: usize| [m[0][c], m[1][c], m[2][c], 0.0];
    [col(0), col(1), col(2)]
}

/// Suite de sprites consécutifs partageant texture et filtrage : un seul appel de dessin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Batch {
    texture: TextureId,
    filter: TextureFilter,
    start: u32,
    end: u32,
}

/// Regroupe les sprites consécutifs de même texture et même filtrage (l'ordre est conservé).
fn build_batches<'a>(
    sprites: impl Iterator<Item = &'a Sprite>,
    default_filter: TextureFilter,
) -> Vec<Batch> {
    let mut batches: Vec<Batch> = Vec::new();
    for (i, sprite) in (0u32..).zip(sprites) {
        let filter = sprite.filter.unwrap_or(default_filter);
        match batches.last_mut() {
            Some(last) if last.texture == sprite.texture && last.filter == filter => {
                last.end = i + 1;
            }
            _ => batches.push(Batch {
                texture: sprite.texture,
                filter,
                start: i,
                end: i + 1,
            }),
        }
    }
    batches
}

/// Le sprite touche peut-être la vue. Jamais `false` pour un sprite dont un pixel se verrait : le
/// cercle qui l'entoure est pris large, avec une marge pour les arrondis du GPU loin du centre.
fn may_show(sprite: &Sprite, center: Vec2, half_view: Vec2) -> bool {
    let size = sprite.size.abs();
    let reach = (size.x + size.y) * 0.5;
    let away = (sprite.position - center).abs();
    let margin = (half_view + sprite.position.abs() + center.abs()) * 1e-3;
    // Écrit ainsi, une valeur illisible (NaN) garde le sprite.
    let outside =
        away.x > half_view.x + reach + margin.x || away.y > half_view.y + reach + margin.y;
    !outside
}

/// (cos, sin) ; la plupart des sprites sont droits et n'ont rien à calculer.
fn cos_sin(angle: f32) -> [f32; 2] {
    if angle == 0.0 {
        [1.0, angle]
    } else {
        [angle.cos(), angle.sin()]
    }
}

const IDENTITY_MATRIX: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

fn apply_matrix_f64(m: &[[f32; 3]; 3], c: [f64; 3]) -> [f64; 3] {
    let row = |r: &[f32; 3]| {
        (f64::from(r[0]) * c[0] + f64::from(r[1]) * c[1] + f64::from(r[2]) * c[2]).clamp(0.0, 1.0)
    };
    [row(&m[0]), row(&m[1]), row(&m[2])]
}

const QUAD_CORNERS: [[f32; 2]; 4] = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
const QUAD_INDICES: [u16; 6] = [0, 1, 2, 0, 2, 3];

/// Dessine des sprites dans une cible de rendu d'un format donné.
///
/// Garde les textures chargées ; un [`TextureId`] n'est valable que pour le
/// `SpriteRenderer` qui l'a créé.
pub struct SpriteRenderer {
    pipeline: wgpu::RenderPipeline,
    texture_layout: wgpu::BindGroupLayout,
    samplers: [wgpu::Sampler; 2],
    camera_buffer: wgpu::Buffer,
    camera_group: wgpu::BindGroup,
    quad_vertices: wgpu::Buffer,
    quad_indices: wgpu::Buffer,
    instances: wgpu::Buffer,
    instance_capacity: usize,
    /// Instances de l'image, gardées pour ne pas rendre puis redemander des mégaoctets au système.
    prepared: Vec<SpriteInstance>,
    textures: Vec<GpuTexture>,
    default_filter: TextureFilter,
    /// Couleur de fond (RGBA linéaire).
    pub clear_color: [f64; 4],
    /// Matrice de couleur appliquée à toute l'image (lignes, RGB linéaire) : filtres
    /// daltonisme, niveaux de gris… Identité par défaut. Voir [`crate::ColorFilter`].
    pub color_matrix: [[f32; 3]; 3],
}

impl SpriteRenderer {
    /// Crée le pipeline pour une cible au format `target_format`.
    #[must_use]
    pub fn new(gpu: &GpuContext, target_format: wgpu::TextureFormat) -> Self {
        let device = &gpu.device;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.sprite_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("sprite.wgsl").into()),
        });

        let camera_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.camera_layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.texture_layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.sprite_pipeline_layout"),
            bind_group_layouts: &[Some(&camera_layout), Some(&texture_layout)],
            immediate_size: 0,
        });

        let vertex_layouts = [
            Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<[f32; 2]>() as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![0 => Float32x2],
            }),
            Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<SpriteInstance>() as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![1 => Float32x2, 2 => Float32x2, 3 => Float32x4, 4 => Float32x2, 5 => Float32x4, 6 => Float32x4],
            }),
        ];

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("se_render.sprite_pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &vertex_layouts,
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        let make_sampler = |filter: TextureFilter| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some(match filter {
                    TextureFilter::Nearest => "se_render.sampler_nearest",
                    TextureFilter::Linear => "se_render.sampler_linear",
                }),
                address_mode_u: wgpu::AddressMode::ClampToEdge,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                mag_filter: filter.to_wgpu(),
                min_filter: filter.to_wgpu(),
                ..Default::default()
            })
        };
        let samplers = [
            make_sampler(TextureFilter::Nearest),
            make_sampler(TextureFilter::Linear),
        ];

        let camera_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("se_render.camera_buffer"),
            contents: bytemuck::bytes_of(&CameraUniform {
                view_proj: glam::Mat4::IDENTITY.to_cols_array_2d(),
                color_matrix: matrix_columns(&IDENTITY_MATRIX),
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let camera_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.camera_group"),
            layout: &camera_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera_buffer.as_entire_binding(),
            }],
        });
        let quad_vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("se_render.quad_vertices"),
            contents: bytemuck::cast_slice(&QUAD_CORNERS),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let quad_indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("se_render.quad_indices"),
            contents: bytemuck::cast_slice(&QUAD_INDICES),
            usage: wgpu::BufferUsages::INDEX,
        });
        let instance_capacity = 64;
        let instances = Self::create_instance_buffer(device, instance_capacity);

        Self {
            pipeline,
            texture_layout,
            samplers,
            camera_buffer,
            camera_group,
            quad_vertices,
            quad_indices,
            instances,
            instance_capacity,
            prepared: Vec::new(),
            textures: Vec::new(),
            default_filter: TextureFilter::default(),
            clear_color: [0.05, 0.05, 0.08, 1.0],
            color_matrix: IDENTITY_MATRIX,
        }
    }

    fn create_instance_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.sprite_instances"),
            size: (capacity * std::mem::size_of::<SpriteInstance>()) as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    /// Envoie une image au GPU et renvoie son identifiant.
    ///
    /// # Errors
    /// [`RenderError::InvalidImageSize`] si l'image dépasse la taille maximale du GPU.
    pub fn load_texture(
        &mut self,
        gpu: &GpuContext,
        image: &ImageData,
    ) -> Result<TextureId, RenderError> {
        let texture = GpuTexture::upload(
            &gpu.device,
            &gpu.queue,
            &self.texture_layout,
            &self.samplers,
            image,
        )?;
        let id = TextureId(u32::try_from(self.textures.len()).unwrap_or(u32::MAX));
        self.textures.push(texture);
        Ok(id)
    }

    /// Remplace le contenu de la texture `id` par `image` (rechargement à chaud d'un asset) :
    /// l'identifiant reste valable, l'ancienne texture GPU est libérée.
    ///
    /// # Errors
    /// [`RenderError::UnknownTexture`] si `id` n'existe pas,
    /// [`RenderError::InvalidImageSize`] si l'image dépasse la taille maximale du GPU.
    pub fn replace_texture(
        &mut self,
        gpu: &GpuContext,
        id: TextureId,
        image: &ImageData,
    ) -> Result<(), RenderError> {
        let count = self.textures.len();
        if id.0 as usize >= count {
            return Err(RenderError::UnknownTexture {
                requested: id.0,
                existing: format_ids(0..u32::try_from(count).unwrap_or(u32::MAX)),
            });
        }
        let texture = GpuTexture::upload(
            &gpu.device,
            &gpu.queue,
            &self.texture_layout,
            &self.samplers,
            image,
        )?;
        if let Some(slot) = self.textures.get_mut(id.0 as usize) {
            *slot = texture;
        }
        Ok(())
    }

    /// Lit un fichier PNG et l'envoie au GPU.
    ///
    /// # Errors
    /// Erreurs de lecture, de décodage ou de taille (voir [`ImageData::from_png_file`]).
    pub fn load_png_file(
        &mut self,
        gpu: &GpuContext,
        path: impl AsRef<Path>,
    ) -> Result<TextureId, RenderError> {
        let image = ImageData::from_png_file(path)?;
        self.load_texture(gpu, &image)
    }

    /// Taille en pixels d'une texture chargée.
    #[must_use]
    pub fn texture_size(&self, id: TextureId) -> Option<(u32, u32)> {
        self.textures
            .get(id.0 as usize)
            .map(|t| (t.width, t.height))
    }

    /// Sprites envoyés au GPU au dernier dessin : ceux qui touchent la vue de la caméra.
    #[must_use]
    pub fn drawn(&self) -> usize {
        self.prepared.len()
    }

    /// Filtrage appliqué aux sprites qui n'en précisent pas.
    #[must_use]
    pub fn default_filter(&self) -> TextureFilter {
        self.default_filter
    }

    /// Change le filtrage par défaut (effet immédiat à la prochaine image).
    pub fn set_default_filter(&mut self, filter: TextureFilter) {
        self.default_filter = filter;
    }

    fn check_textures(&self, sprites: &[Sprite]) -> Result<(), RenderError> {
        let count = self.textures.len();
        match sprites.iter().find(|s| s.texture.0 as usize >= count) {
            None => Ok(()),
            Some(bad) => Err(RenderError::UnknownTexture {
                requested: bad.texture.0,
                existing: format_ids(0..u32::try_from(count).unwrap_or(u32::MAX)),
            }),
        }
    }

    /// Enregistre dans `encoder` le dessin de `sprites` (dans l'ordre) vers `target`.
    ///
    /// `target_size` est la taille de la cible en pixels (sert au rapport largeur/hauteur).
    ///
    /// # Errors
    /// [`RenderError::UnknownTexture`] si un sprite référence une texture non chargée.
    pub fn draw(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        target_size: (u32, u32),
        camera: &Camera2d,
        sprites: &[Sprite],
    ) -> Result<(), RenderError> {
        let [r, g, b, a] = self.clear_color;
        // Le fond passe par la même matrice que les sprites (mélange alpha linéaire :
        // filtrer chaque sprite revient à filtrer l'image finale).
        let [r, g, b] = apply_matrix_f64(&self.color_matrix, [r, g, b]);
        let load = wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a });
        self.draw_with(gpu, encoder, target, target_size, camera, sprites, load)
    }

    /// Dessine `sprites` par-dessus l'image déjà présente dans `target` (interface au-dessus
    /// d'une scène 3D, phase 65).
    ///
    /// # Errors
    /// [`RenderError::UnknownTexture`] si un sprite référence une texture non chargée.
    pub fn draw_over(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        target_size: (u32, u32),
        camera: &Camera2d,
        sprites: &[Sprite],
    ) -> Result<(), RenderError> {
        let load = wgpu::LoadOp::Load;
        self.draw_with(gpu, encoder, target, target_size, camera, sprites, load)
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_with(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        target_size: (u32, u32),
        camera: &Camera2d,
        sprites: &[Sprite],
        load: wgpu::LoadOp<wgpu::Color>,
    ) -> Result<(), RenderError> {
        self.check_textures(sprites)?;

        let aspect = target_size.0.max(1) as f32 / target_size.1.max(1) as f32;
        let uniform = CameraUniform {
            view_proj: camera.view_projection(aspect).to_cols_array_2d(),
            color_matrix: matrix_columns(&self.color_matrix),
        };
        gpu.queue
            .write_buffer(&self.camera_buffer, 0, bytemuck::bytes_of(&uniform));

        // Un grand niveau ne coûte que ce que la caméra en voit.
        let half_view = camera.visible_size(aspect) * 0.5;
        let shown = || {
            sprites
                .iter()
                .filter(|s| may_show(s, camera.position, half_view))
        };
        self.prepared.clear();
        self.prepared.extend(shown().map(|s| {
            let [cos, sin] = cos_sin(s.uv_rotation);
            SpriteInstance {
                position: s.position.to_array(),
                size: s.size.to_array(),
                color: s.color,
                rotation: cos_sin(s.rotation),
                uv: s.arc.map_or(s.uv, |a| [a.start, a.sweep, 0.0, 0.0]),
                shape: [cos, sin, s.radius, s.arc.map_or(0.0, |a| a.width.max(0.0))],
            }
        }));
        if self.prepared.len() > self.instance_capacity {
            self.instance_capacity = self.prepared.len().next_power_of_two();
            self.instances = Self::create_instance_buffer(&gpu.device, self.instance_capacity);
        }
        if !self.prepared.is_empty() {
            gpu.queue
                .write_buffer(&self.instances, 0, bytemuck::cast_slice(&self.prepared));
        }

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("se_render.sprite_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if self.prepared.is_empty() {
            return Ok(());
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.camera_group, &[]);
        pass.set_vertex_buffer(0, self.quad_vertices.slice(..));
        pass.set_vertex_buffer(1, self.instances.slice(..));
        pass.set_index_buffer(self.quad_indices.slice(..), wgpu::IndexFormat::Uint16);
        for batch in build_batches(shown(), self.default_filter) {
            // Textures vérifiées par `check_textures` ci-dessus.
            if let Some(texture) = self.textures.get(batch.texture.0 as usize) {
                pass.set_bind_group(1, &texture.bind_groups[batch.filter.index()], &[]);
                pass.draw_indexed(0..QUAD_INDICES.len() as u32, 0, batch.start..batch.end);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sprite(texture: u32, filter: Option<TextureFilter>) -> Sprite {
        Sprite {
            filter,
            ..Sprite::new(TextureId(texture), Vec2::ZERO, Vec2::ONE)
        }
    }

    #[test]
    fn consecutive_sprites_are_batched() {
        let sprites = [
            sprite(0, None),
            sprite(0, None),
            sprite(1, None),
            sprite(0, Some(TextureFilter::Linear)),
            sprite(0, Some(TextureFilter::Linear)),
        ];
        let batches = build_batches(sprites.iter(), TextureFilter::Nearest);
        let ranges: Vec<_> = batches
            .iter()
            .map(|b| (b.texture.0, b.filter, b.start, b.end))
            .collect();
        assert_eq!(
            ranges,
            vec![
                (0, TextureFilter::Nearest, 0, 2),
                (1, TextureFilter::Nearest, 2, 3),
                (0, TextureFilter::Linear, 3, 5),
            ]
        );
    }

    #[test]
    fn explicit_filter_equal_to_default_shares_batch() {
        let sprites = [sprite(0, None), sprite(0, Some(TextureFilter::Linear))];
        assert_eq!(
            build_batches(sprites.iter(), TextureFilter::Linear).len(),
            1
        );
        assert!(build_batches([].iter(), TextureFilter::Linear).is_empty());
    }

    /// Aucun sprite dont un coin est dans la vue n'est écarté, quels que soient sa taille (même
    /// négative), son angle et la distance au centre du monde.
    #[test]
    fn a_visible_sprite_is_never_skipped() {
        let mut seed = 1u32;
        let mut random = |low: f32, high: f32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            low + (high - low) * (seed >> 8) as f32 / 16_777_216.0
        };
        let (mut seen, mut skipped) = (0, 0);
        for i in 0..50_000 {
            let center = if i % 2 == 0 {
                Vec2::ZERO
            } else {
                Vec2::new(90_000.0, -40_000.0)
            };
            let half_view = Vec2::new(random(1.0, 30.0), random(1.0, 30.0));
            let sprite = Sprite {
                rotation: random(-7.0, 7.0),
                ..Sprite::new(
                    TextureId(0),
                    center + Vec2::new(random(-80.0, 80.0), random(-80.0, 80.0)),
                    Vec2::new(random(-40.0, 40.0), random(-40.0, 40.0)),
                )
            };
            let corner_shows = QUAD_CORNERS.iter().any(|c| {
                let local = (Vec2::from_array(*c) - 0.5) * sprite.size;
                let at = sprite.position + Vec2::from_angle(sprite.rotation).rotate(local) - center;
                at.x.abs() <= half_view.x && at.y.abs() <= half_view.y
            });
            let kept = may_show(&sprite, center, half_view);
            assert!(kept || !corner_shows, "{sprite:?} écarté de {half_view}");
            seen += u32::from(corner_shows);
            skipped += u32::from(!kept);
        }
        assert!(
            seen > 4_000 && skipped > 1_000,
            "{seen} vus, {skipped} écartés"
        );
        let lost = Sprite::new(TextureId(0), Vec2::splat(f32::NAN), Vec2::ONE);
        assert!(may_show(&lost, Vec2::ZERO, Vec2::ONE));
    }

    #[test]
    fn instance_layout_matches_shader() {
        // 2 + 2 + 4 + 2 + 4 + 4 flottants, sans rembourrage.
        assert_eq!(std::mem::size_of::<SpriteInstance>(), 72);
        // mat4x4 (64) + mat3x3 WGSL (3 colonnes de 16 octets).
        assert_eq!(std::mem::size_of::<CameraUniform>(), 112);
    }
}
