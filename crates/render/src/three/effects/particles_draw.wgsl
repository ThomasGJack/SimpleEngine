// Dessin des particules (billboards). Précédé de particles_common.wgsl.
// Phase 123 : éclairées et ombrées par la scène, traînées de vitesse, fondu près du décor,
// dessin du plus loin au plus près.

@group(0) @binding(0) var<uniform> draw_emitter: Emitter;
@group(0) @binding(1) var<storage, read> draw_particles: array<Particle>;
// (clé de tri, indice) par particule, voir particles_sort.wgsl.
@group(0) @binding(2) var<storage, read> draw_order: array<vec2<u32>>;
@group(1) @binding(0) var<uniform> camera: Camera;
@group(1) @binding(1) var<uniform> lights: Lights;
@group(1) @binding(2) var shadow_map: texture_depth_2d_array;
@group(1) @binding(3) var point_shadow_map: texture_depth_2d_array;
@group(1) @binding(4) var shadow_sampler: sampler_comparison;
@group(1) @binding(5) var scene_depth: texture_2d<f32>;

//#lights

struct ParticleOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    // Lumière reçue : somme de toutes les directions, puis direction dominante.
    @location(2) received: vec3<f32>,
    @location(3) toward: vec3<f32>,
    // Distance à l'œil le long du regard (fondu près du décor).
    @location(4) world: vec3<f32>,
};

// Lumière au centre de la particule : soleil et lampes, chacun avec son ombre. Une bouffée
// diffuse dans toutes les directions : L = albédo · E · (1 + n·l) / 4π.
fn particle_light(p: vec3<f32>, received: ptr<function, vec3<f32>>) -> vec3<f32> {
    let luma = vec3<f32>(0.2126, 0.7152, 0.0722);
    var flux = vec3<f32>(0.0);
    let sun = lights.sun_color.rgb;
    if dot(sun, luma) > 0.0 {
        let e = sun * medium_sun(p);
        *received += e;
        flux -= normalize(lights.sun_dir.xyz) * dot(e, luma);
    }
    let count = i32(lights.shadow.z);
    for (var i = 0; i < count; i++) {
        let e = medium_point(i, p);
        *received += e;
        flux += normalize(lights.points[i].pos_range.xyz - p + vec3<f32>(0.0, 1e-5, 0.0))
            * dot(e, luma);
    }
    return flux / max(dot(*received, luma), 1e-9);
}

@vertex
fn vs_particle(@builtin(vertex_index) vi: u32) -> ParticleOut {
    var out: ParticleOut;
    let p = draw_particles[draw_order[vi / 6u].y];
    if p.vel_life.w <= 0.0 {
        out.clip = vec4<f32>(0.0, 0.0, -2.0, 1.0);
        return out;
    }
    let corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0),
    );
    let c = corners[vi % 6u];
    let t = clamp(p.pos_age.w / p.vel_life.w, 0.0, 1.0);
    let size = mix(draw_emitter.size.x, draw_emitter.size.y, t) * 0.5;
    var right = camera.right.xyz * size;
    var up = camera.up.xyz * size;
    var dim = 1.0;
    if draw_emitter.look.y > 0.0 {
        // Traînée : la lumière émise pendant la pose s'étale sur le chemin parcouru.
        let back = cross(camera.right.xyz, camera.up.xyz);
        let seen = p.vel_life.xyz - back * dot(p.vel_life.xyz, back);
        let speed = length(seen);
        let stretch = speed * draw_emitter.look.y * 0.5;
        if stretch > size * 0.05 {
            let axis = seen / speed;
            up = axis * (size + stretch);
            right = cross(axis, back) * size;
            dim = size / (size + stretch);
        }
    }
    let world = p.pos_age.xyz + right * c.x + up * c.y;
    out.clip = camera.view_proj * vec4<f32>(world, 1.0);
    out.uv = c;
    out.world = world;
    // Apparition douce sur les premiers 10 % de la vie.
    let fade_in = smoothstep(0.0, 0.1, t);
    let color = mix(draw_emitter.color_start, draw_emitter.color_end, t);
    // Une bouffée qui enveloppe l'œil n'est plus un disque devant lui : elle s'efface à mesure
    // qu'il y entre, au lieu de remplir l'image puis de disparaître d'un coup.
    var entered = 1.0;
    if draw_emitter.look.z > 0.0 {
        let ahead = -dot(p.pos_age.xyz - camera.eye.xyz, cross(camera.right.xyz, camera.up.xyz));
        entered = smoothstep(0.0, 1.0, ahead / max(size, 1e-4));
    }
    out.color = vec4<f32>(color.rgb * draw_emitter.shape.w, color.a * fade_in * dim * entered);
    if draw_emitter.look.x > 0.5 {
        var received = vec3<f32>(0.0);
        out.toward = particle_light(p.pos_age.xyz, &received);
        out.received = received;
    }
    return out;
}

// Couleur (non prémultipliée) et opacité d'un pixel de particule ; `opaque` : profondeur du
// décor derrière.
fn particle_shade(in: ParticleOut, opaque: f32) -> vec4<f32> {
    let d = length(in.uv);
    var a = (1.0 - smoothstep(0.2, 1.0, d)) * in.color.a;
    if draw_emitter.look.z > 0.0 && opaque < 1.0 {
        let ndc = vec2<f32>(
            in.clip.x * camera.target_size.z * 2.0 - 1.0,
            1.0 - in.clip.y * camera.target_size.w * 2.0,
        );
        let q = camera.inv_view_proj * vec4<f32>(ndc, opaque, 1.0);
        let behind = distance(q.xyz / q.w, camera.eye.xyz) - distance(in.world, camera.eye.xyz);
        a *= clamp(behind / draw_emitter.look.z, 0.0, 1.0);
    }
    var rgb = in.color.rgb;
    if draw_emitter.look.x > 0.5 {
        // Bouffée vue comme une boule.
        let z = sqrt(max(1.0 - d * d, 0.0));
        let n = camera.right.xyz * in.uv.x + camera.up.xyz * in.uv.y
            + cross(camera.right.xyz, camera.up.xyz) * z;
        rgb *= in.received * (1.0 + dot(n, in.toward)) / (4.0 * 3.14159265) + lights.ambient.rgb;
    }
    return vec4<f32>(rgb, a);
}

@fragment
fn fs_particle(in: ParticleOut) -> @location(0) vec4<f32> {
    var opaque = 1.0;
    if draw_emitter.look.z > 0.0 {
        opaque = textureLoad(scene_depth, vec2<i32>(in.clip.xy), 0).r;
    }
    let c = particle_shade(in, opaque);
    if c.a <= 0.001 {
        discard;
    }
    if draw_emitter.size.z > 0.5 {
        return vec4<f32>(c.rgb * c.a, 0.0);
    }
    return c;
}
