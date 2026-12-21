//! Partie navigateur (wasm32) : transport, rendu WebGPU, clavier, boucle d'images.
//!
//! La page passe le serveur dans son adresse :
//! `index.html?wt=https://IP:PORT&wt_socket=N&cert=HEX&ws=ws://IP:PORT&ws_socket=M&name=Léa`
//! (le serveur l'affiche au démarrage, voir `NetServer::web_access`). WebTransport est pris
//! s'il est disponible, sinon WebSocket. L'état est publié dans `window.__toile` (JSON) pour
//! les tests et la console. `&backend=webgl` force WebGL2 (sinon WebGPU d'abord).

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

use renet2_netcode::{
    ClientAuthentication, NetcodeClientTransport, ServerCertHash, WebServerDestination,
    WebSocketClient, WebSocketClientConfig, WebTransportClient, WebTransportClientConfig,
    webtransport_is_available,
};
use se_net::{MoveInput, NETCODE_PROTOCOL_ID};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

use crate::session::{ViewEntity, WebSession};

/// Pixels par mètre à l'écran (avant le zoom de l'appareil).
const PIXELS_PER_METER: f32 = 32.0;
/// Côté d'un joueur dessiné (m).
const MARKER_SIZE: f32 = 0.9;

/// Couleur sRGB → linéaire (la cible sRGB la réencode ; WebGL2 donne une cible sRGB).
fn to_target(color: [f32; 4], srgb_target: bool) -> [f32; 4] {
    if !srgb_target {
        return color;
    }
    let lin = |c: f32| {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    [lin(color[0]), lin(color[1]), lin(color[2]), color[3]]
}

fn now() -> Duration {
    Duration::from_secs_f64(js_sys::Date::now() / 1000.0)
}

fn log(text: &str) {
    web_sys::console::log_1(&JsValue::from_str(text));
}

/// Point d'entrée appelé par `se_web.js` au chargement de la page.
#[wasm_bindgen(start)]
pub fn start() {
    wasm_bindgen_futures::spawn_local(async {
        if let Err(e) = run().await {
            let text = e.as_string().unwrap_or_else(|| format!("{e:?}"));
            log(&format!("Toile : {text}"));
            set_hud(&format!("Erreur : {text}"));
            publish(&serde_json::json!({ "state": "error", "reason": text }).to_string());
        }
    });
}

fn param(params: &web_sys::UrlSearchParams, name: &str) -> Option<String> {
    params.get(name).filter(|v| !v.is_empty())
}

fn set_hud(text: &str) {
    if let Some(el) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id("hud"))
    {
        el.set_text_content(Some(text));
    }
}

fn publish(json: &str) {
    if let Some(window) = web_sys::window() {
        let _ = js_sys::Reflect::set(&window, &"__toile".into(), &JsValue::from_str(json));
    }
}

fn hex_hash(hex: &str) -> Option<ServerCertHash> {
    let bytes: Option<Vec<u8>> = (0..hex.len())
        .step_by(2)
        .map(|i| {
            hex.get(i..i + 2)
                .and_then(|b| u8::from_str_radix(b, 16).ok())
        })
        .collect();
    ServerCertHash::try_from(bytes?).ok()
}

/// Ouvre WebTransport si possible, sinon WebSocket, et le transport `netcode` par-dessus.
/// Renvoie le transport, l'adresse `netcode` du serveur et le nom du transport.
fn open_transport(
    params: &web_sys::UrlSearchParams,
) -> Result<(NetcodeClientTransport, std::net::SocketAddr, &'static str), JsValue> {
    let socket_of =
        |key: &str| -> u8 { param(params, key).and_then(|v| v.parse().ok()).unwrap_or(0) };
    let auth = |socket_id: u8, server_addr: std::net::SocketAddr| ClientAuthentication::Unsecure {
        socket_id,
        server_addr,
        client_id: (js_sys::Math::random() * 9.0e15) as u64 + 1,
        user_data: None,
        protocol_id: NETCODE_PROTOCOL_ID,
    };
    let fail = |e: renet2_netcode::NetcodeError| JsValue::from_str(&format!("transport : {e:?}"));
    if let Some(url) = param(params, "wt")
        && webtransport_is_available()
    {
        let url =
            url::Url::parse(&url).map_err(|e| format!("adresse WebTransport « {url} » : {e}"))?;
        let destination = WebServerDestination::from(url);
        let hashes: Vec<ServerCertHash> = param(params, "cert")
            .and_then(|h| hex_hash(&h))
            .into_iter()
            .collect();
        let config = WebTransportClientConfig::new_with_certs(destination, hashes);
        let client = WebTransportClient::new(config);
        let addr = client.server_address();
        let transport =
            NetcodeClientTransport::new(now(), auth(socket_of("wt_socket"), addr), client)
                .map_err(fail)?;
        return Ok((transport, addr, "WebTransport"));
    }
    if let Some(url) = param(params, "ws") {
        let server_url =
            url::Url::parse(&url).map_err(|e| format!("adresse WebSocket « {url} » : {e}"))?;
        let client = WebSocketClient::new(WebSocketClientConfig { server_url })
            .map_err(|e| format!("WebSocket : {e}"))?;
        let addr = client.server_address();
        let transport =
            NetcodeClientTransport::new(now(), auth(socket_of("ws_socket"), addr), client)
                .map_err(fail)?;
        return Ok((transport, addr, "WebSocket"));
    }
    Err("aucun serveur dans l'adresse de la page : ajouter ?ws=ws://IP:PORT (ou wt=…&cert=…), affiché par le serveur au démarrage".into())
}

/// Rappel `requestAnimationFrame`.
type FrameCallback = Closure<dyn FnMut(f64)>;

struct App {
    session: WebSession,
    transport: NetcodeClientTransport,
    renderer: Renderer,
    keys: Rc<RefCell<HashSet<String>>>,
    last: f64,
    via: &'static str,
    frames: u32,
}

impl App {
    fn input(&self) -> MoveInput {
        let keys = self.keys.borrow();
        let held = |codes: &[&str]| codes.iter().any(|c| keys.contains(*c));
        let x = i8::from(held(&["ArrowRight", "KeyD"])) - i8::from(held(&["ArrowLeft", "KeyA"]));
        let y = i8::from(held(&["ArrowUp", "KeyW"])) - i8::from(held(&["ArrowDown", "KeyS"]));
        MoveInput { x, y, buttons: 0 }
    }

    fn frame(&mut self, time: f64) {
        let dt = Duration::from_secs_f64(((time - self.last) / 1000.0).clamp(0.0, 0.25));
        self.last = time;
        if let Err(e) = self.transport.update(dt, &mut self.session.client) {
            self.session.lost(format!("{e:?}"));
        }
        let input = self.input();
        self.session.update(dt, input);
        if self.transport.is_disconnected() {
            let reason = self
                .transport
                .disconnect_reason()
                .map_or_else(|| "connexion fermée".to_owned(), |r| format!("{r:?}"));
            self.session.lost(reason);
        }
        if let Err(e) = self.transport.send_packets(&mut self.session.client) {
            self.session.lost(format!("{e:?}"));
        }
        let view = self.session.view();
        self.renderer.draw(&view);
        self.frames += 1;
        if self.frames % 10 == 1 {
            let status = self.session.status();
            let mut json = serde_json::to_value(&status).unwrap_or_default();
            json["transport"] = self.via.into();
            json["backend"] = self.renderer.backend.clone().into();
            publish(&json.to_string());
            let state = match self.session.state() {
                crate::SessionState::Connecting => "connexion…".to_owned(),
                crate::SessionState::Connected => format!("{} joueur(s) visibles", view.len()),
                crate::SessionState::Rejected(r) => format!("refusé : {r}"),
                crate::SessionState::Disconnected(r) => format!("déconnecté : {r}"),
            };
            set_hud(&format!(
                "SimpleEngine · Toile · {} · {} · {state} · flèches / ZQSD pour bouger",
                self.via, self.renderer.backend
            ));
        }
    }
}

async fn run() -> Result<(), JsValue> {
    let window = web_sys::window().ok_or("pas de fenêtre")?;
    let document = window.document().ok_or("pas de document")?;
    let params = web_sys::UrlSearchParams::new_with_str(&window.location().search()?)?;
    let canvas: web_sys::HtmlCanvasElement = document
        .get_element_by_id("toile")
        .ok_or("élément <canvas id=\"toile\"> introuvable")?
        .dyn_into()?;
    let webgl = param(&params, "backend").is_some_and(|b| b == "webgl");
    let renderer = Renderer::new(canvas, webgl).await?;
    let (transport, server_addr, via) = open_transport(&params)?;
    let name = param(&params, "name").unwrap_or_else(|| "Navigateur".to_owned());
    log(&format!(
        "Toile : {via} vers {server_addr}, rendu {}",
        renderer.backend
    ));

    let keys = Rc::new(RefCell::new(HashSet::new()));
    for (event, down) in [("keydown", true), ("keyup", false)] {
        let keys = keys.clone();
        let closure =
            Closure::<dyn FnMut(web_sys::KeyboardEvent)>::new(move |e: web_sys::KeyboardEvent| {
                let code = e.code();
                if code.starts_with("Arrow") {
                    e.prevent_default();
                }
                if down {
                    keys.borrow_mut().insert(code);
                } else {
                    keys.borrow_mut().remove(&code);
                }
            });
        window.add_event_listener_with_callback(event, closure.as_ref().unchecked_ref())?;
        closure.forget();
    }

    let app = Rc::new(RefCell::new(App {
        session: WebSession::new(name, via == "WebSocket"),
        transport,
        renderer,
        keys,
        last: window.performance().map_or(0.0, |p| p.now()),
        via,
        frames: 0,
    }));
    // Boucle `requestAnimationFrame` : la fermeture se replanifie elle-même.
    let tick: Rc<RefCell<Option<FrameCallback>>> = Rc::new(RefCell::new(None));
    let again = tick.clone();
    *tick.borrow_mut() = Some(Closure::new(move |time: f64| {
        app.borrow_mut().frame(time);
        if let (Some(w), Some(cb)) = (web_sys::window(), again.borrow().as_ref()) {
            let _ = w.request_animation_frame(cb.as_ref().unchecked_ref());
        }
    }));
    if let Some(cb) = tick.borrow().as_ref() {
        window.request_animation_frame(cb.as_ref().unchecked_ref())?;
    }
    Ok(())
}

/// Un carré à dessiner (instance).
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Quad {
    center: [f32; 2],
    half: f32,
    _pad: f32,
    color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Camera {
    center: [f32; 2],
    /// Demi-taille visible (m).
    half_extent: [f32; 2],
}

const SHADER: &str = r"
struct Camera { center: vec2<f32>, half_extent: vec2<f32> };
@group(0) @binding(0) var<uniform> camera: Camera;

struct Out {
    @builtin(position) pos: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) local: vec2<f32>,
};

@vertex
fn vs_main(
    @builtin(vertex_index) v: u32,
    @location(0) center: vec2<f32>,
    @location(1) half: f32,
    @location(2) color: vec4<f32>,
) -> Out {
    var corners = array<vec2<f32>, 6>(
        vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(1.0, 1.0),
        vec2(-1.0, -1.0), vec2(1.0, 1.0), vec2(-1.0, 1.0),
    );
    let c = corners[v];
    let world = center + c * half;
    var out: Out;
    out.pos = vec4((world - camera.center) / camera.half_extent, 0.0, 1.0);
    out.color = color;
    out.local = c;
    return out;
}

@fragment
fn fs_main(in: Out) -> @location(0) vec4<f32> {
    // Carré aux coins arrondis.
    let d = length(max(abs(in.local) - vec2(0.6), vec2(0.0)));
    if (d > 0.4) { discard; }
    return in.color;
}
";

struct Renderer {
    /// Gardée en vie : en WebGPU, la surface et le périphérique en dépendent.
    _instance: wgpu::Instance,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    pipeline: wgpu::RenderPipeline,
    camera: wgpu::Buffer,
    camera_group: wgpu::BindGroup,
    instances: wgpu::Buffer,
    capacity: usize,
    canvas: web_sys::HtmlCanvasElement,
    backend: String,
    /// Centre de la vue (suit le joueur local en douceur).
    view_center: [f32; 2],
}

impl Renderer {
    /// `webgl` : WebGL2 seulement (`?backend=webgl`), sinon WebGPU d'abord.
    async fn new(canvas: web_sys::HtmlCanvasElement, webgl: bool) -> Result<Self, JsValue> {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = if webgl {
            wgpu::Backends::GL
        } else {
            wgpu::Backends::BROWSER_WEBGPU | wgpu::Backends::GL
        };
        let instance = wgpu::Instance::new(desc);
        let surface = instance
            .create_surface(wgpu::SurfaceTarget::Canvas(canvas.clone()))
            .map_err(|e| format!("surface WebGPU : {e}"))?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                force_fallback_adapter: false,
                compatible_surface: Some(&surface),
                apply_limit_buckets: false,
            })
            .await
            .map_err(|e| format!("aucun GPU (WebGPU ni WebGL2) : {e}"))?;
        let backend = match adapter.get_info().backend {
            wgpu::Backend::BrowserWebGpu => "WebGPU".to_owned(),
            wgpu::Backend::Gl => "WebGL2".to_owned(),
            other => format!("{other:?}"),
        };
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("toile.device"),
                required_limits: wgpu::Limits::downlevel_webgl2_defaults()
                    .using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .map_err(|e| format!("périphérique GPU : {e}"))?;
        let (width, height) = (canvas.width().max(1), canvas.height().max(1));
        let config = surface
            .get_default_config(&adapter, width, height)
            .ok_or("surface non prise en charge")?;
        surface.configure(&device, &config);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("toile.shader"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("toile.camera_layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("toile.camera"),
            size: std::mem::size_of::<Camera>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let camera_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("toile.camera_group"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera.as_entire_binding(),
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("toile.pipeline_layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let attributes = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32, 2 => Float32x4];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("toile.pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Quad>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &[
                        attributes[0],
                        attributes[1],
                        wgpu::VertexAttribute {
                            offset: 16,
                            ..attributes[2]
                        },
                    ],
                })],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: config.format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let capacity = 256;
        let instances = Self::instance_buffer(&device, capacity);
        Ok(Self {
            _instance: instance,
            surface,
            device,
            queue,
            config,
            pipeline,
            camera,
            camera_group,
            instances,
            capacity,
            canvas,
            backend,
            view_center: [0.0, 0.0],
        })
    }

    fn instance_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("toile.instances"),
            size: (capacity * std::mem::size_of::<Quad>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn draw(&mut self, view: &[ViewEntity]) {
        // Taille du canvas = taille affichée × densité de pixels.
        let ratio = web_sys::window().map_or(1.0, |w| w.device_pixel_ratio());
        let w = (f64::from(self.canvas.client_width()) * ratio)
            .round()
            .max(1.0) as u32;
        let h = (f64::from(self.canvas.client_height()) * ratio)
            .round()
            .max(1.0) as u32;
        if (w, h) != (self.config.width, self.config.height) {
            self.canvas.set_width(w);
            self.canvas.set_height(h);
            self.config.width = w;
            self.config.height = h;
            self.surface.configure(&self.device, &self.config);
        }
        if let Some(own) = view.iter().find(|e| e.own) {
            for i in 0..2 {
                self.view_center[i] += (own.position[i] - self.view_center[i]) * 0.15;
            }
        }
        let scale = PIXELS_PER_METER * ratio as f32;
        let camera = Camera {
            center: self.view_center,
            half_extent: [w as f32 / scale / 2.0, h as f32 / scale / 2.0],
        };
        self.queue
            .write_buffer(&self.camera, 0, bytemuck::bytes_of(&camera));
        let srgb = self.config.format.is_srgb();
        // Repères au sol (grille de points tous les 2 m), puis les entités.
        let mut quads = Vec::with_capacity(view.len() + 400);
        let [cx, cy] = self.view_center;
        let (gx, gy) = ((cx / 2.0).round() as i32, (cy / 2.0).round() as i32);
        for i in -10..=10 {
            for j in -8..=8 {
                quads.push(Quad {
                    center: [(gx + i) as f32 * 2.0, (gy + j) as f32 * 2.0],
                    half: 0.05,
                    _pad: 0.0,
                    color: to_target([0.3, 0.31, 0.35, 1.0], srgb),
                });
            }
        }
        for e in view {
            let color = if e.own {
                [0.94, 0.54, 0.17, 1.0]
            } else {
                se_net::player_color(u64::from(e.net_id))
            };
            quads.push(Quad {
                center: e.position,
                half: MARKER_SIZE / 2.0,
                _pad: 0.0,
                color: to_target(color, srgb),
            });
        }
        if quads.len() > self.capacity {
            self.capacity = quads.len().next_power_of_two();
            self.instances = Self::instance_buffer(&self.device, self.capacity);
        }
        self.queue
            .write_buffer(&self.instances, 0, bytemuck::cast_slice(&quads));
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            _ => {
                self.surface.configure(&self.device, &self.config);
                return;
            }
        };
        let target = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("toile.frame"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("toile.pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear({
                            let [r, g, b, a] = to_target([0.094, 0.098, 0.11, 1.0], srgb);
                            wgpu::Color {
                                r: f64::from(r),
                                g: f64::from(g),
                                b: f64::from(b),
                                a: f64::from(a),
                            }
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.camera_group, &[]);
            pass.set_vertex_buffer(0, self.instances.slice(..));
            pass.draw(0..6, 0..quads.len() as u32);
        }
        self.queue.submit([encoder.finish()]);
        self.queue.present(frame);
    }
}
