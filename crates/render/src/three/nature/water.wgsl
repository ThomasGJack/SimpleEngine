// Eau (phase 22) : océan à vagues de Gerstner ou rivière à courant, reflet du ciel (même
// atmosphère que le ciel), Fresnel, reflet du soleil, écume sur les crêtes.

struct Surface {
    // xyz : centre ; w : 1 pour une rivière.
    center: vec4<f32>,
    // xy : taille ; z : hauteur des vagues ; w : nombre de sommets par côté.
    size: vec4<f32>,
    // xy : courant (m/s) ; zw : inutilisés.
    flow: vec4<f32>,
    // rgb : couleur de l'eau profonde.
    color: vec4<f32>,
};

@group(1) @binding(0) var<uniform> surface: Surface;

struct WaterOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) crest: f32,
};

// Somme de 4 vagues de Gerstner orientées autour du vent ; renvoie le déplacement (xyz) et
// remplit la normale.
fn gerstner(p: vec2<f32>, time: f32, normal: ptr<function, vec3<f32>>) -> vec3<f32> {
    var wind = nature.wind.xy;
    if dot(wind, wind) < 0.01 {
        wind = vec2<f32>(1.0, 0.0);
    }
    let base = atan2(wind.y, wind.x);
    let strength = clamp(length(nature.wind.xy) / 6.0, 0.3, 2.0);
    var offset = vec3<f32>(0.0);
    var n = vec3<f32>(0.0, 1.0, 0.0);
    let angles = array<f32, 4>(0.0, 0.6, -0.45, 1.2);
    let lengths = array<f32, 4>(38.0, 21.0, 13.0, 7.0);
    for (var i = 0; i < 4; i++) {
        let a = base + angles[i];
        let d = vec2<f32>(cos(a), sin(a));
        let wavelength = lengths[i];
        let k = 2.0 * PI / wavelength;
        let speed = sqrt(9.81 / k);
        let amp = surface.size.z * strength * wavelength / 38.0 * 0.5;
        let steep = 0.55 / (k * amp * 4.0 + 0.001);
        let phase = k * (dot(d, p) - speed * time);
        let c = cos(phase);
        let s = sin(phase);
        let q = min(steep, 1.0) * amp;
        offset += vec3<f32>(d.x * q * c, amp * s, d.y * q * c);
        n -= vec3<f32>(d.x * k * amp * c, -min(steep, 1.0) * k * amp * s * 0.0, d.y * k * amp * c);
    }
    *normal = normalize(n);
    return offset;
}

@vertex
fn vs_water(@builtin(vertex_index) vi: u32) -> WaterOut {
    let n = u32(surface.size.w);
    let quad = vi / 6u;
    let corner = array<vec2<u32>, 6>(
        vec2<u32>(0u, 0u), vec2<u32>(0u, 1u), vec2<u32>(1u, 0u),
        vec2<u32>(1u, 0u), vec2<u32>(0u, 1u), vec2<u32>(1u, 1u),
    )[vi % 6u];
    let cell = vec2<u32>(quad % n, quad / n) + corner;
    let uv = vec2<f32>(cell) / f32(n);
    let local = (uv - 0.5) * surface.size.xy;
    var p = vec3<f32>(surface.center.x + local.x, surface.center.y, surface.center.z + local.y);
    var normal = vec3<f32>(0.0, 1.0, 0.0);
    var crest = 0.0;
    if surface.center.w < 0.5 {
        let off = gerstner(p.xz, nature.camera.w, &normal);
        p += off;
        crest = off.y / max(surface.size.z, 0.01);
    }
    var out: WaterOut;
    out.clip = nature.view_proj * vec4<f32>(p, 1.0);
    out.world = p;
    out.normal = normal;
    out.crest = crest;
    return out;
}

// Surface sans occlusion ni reflet ajoutés après coup : les cibles 2 et 3 restent à 0.
struct FlatOut {
    @location(0) color: vec4<f32>,
    @location(2) indirect: vec4<f32>,
    @location(3) specular: vec4<f32>,
};

fn flat_out(color: vec4<f32>) -> FlatOut {
    return FlatOut(color, vec4<f32>(0.0), vec4<f32>(0.0));
}

@fragment
fn fs_water(in: WaterOut) -> FlatOut {
    var n = normalize(in.normal);
    let time = nature.camera.w;
    // Petites rides (et courant pour une rivière) : normale perturbée par du bruit qui défile.
    let flow = surface.flow.xy * time;
    let q = vec3<f32>(in.world.x - flow.x, time * 0.6, in.world.z - flow.y) * 0.9;
    let e = 0.15;
    let h0 = fbm(q);
    let hx = fbm(q + vec3<f32>(e, 0.0, 0.0));
    let hz = fbm(q + vec3<f32>(0.0, 0.0, e));
    let ripple = 0.35 + 0.25 * clamp(length(nature.wind.xy) / 8.0, 0.0, 1.0);
    n = normalize(n + vec3<f32>(h0 - hx, 0.0, h0 - hz) * ripple * 1.3);
    let v = normalize(nature.camera.xyz - in.world);
    if dot(n, v) < 0.0 {
        n = normalize(n + v * (0.01 - dot(n, v)));
    }
    let fresnel = 0.02 + 0.98 * pow(1.0 - max(dot(n, v), 0.0), 5.0);
    var r = reflect(-v, n);
    r.y = abs(r.y);
    let sky = sky_radiance(r);
    let sun = nature.sun.xyz;
    let deep = surface.color.rgb * (nature.ambient.rgb * 3.0 + nature.sun_color.rgb * nature.sun_color.w * max(sun.y, 0.0) * 0.4);
    let spec = pow(max(dot(r, sun), 0.0), 900.0) * nature.sun_color.rgb * nature.sun_color.w * 40.0;
    var color = mix(deep, sky, fresnel) + spec;
    let foam = smoothstep(0.55, 0.95, in.crest) * 0.7;
    color = mix(color, nature.ambient.rgb * 6.0 + nature.sun_color.rgb * nature.sun_color.w * 0.5, foam);
    // Neige au sol : l'eau gèle un peu sur les bords (simple éclaircissement).
    color = mix(color, vec3<f32>(0.8), nature.params.w * 0.15);
    var alpha = 0.92;
    if surface.center.w > 0.5 {
        alpha = 0.82;
    }
    return flat_out(vec4<f32>(tonemap(color), alpha));
}
