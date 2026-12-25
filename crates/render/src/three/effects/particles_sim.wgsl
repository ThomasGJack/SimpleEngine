// Simulation des particules (compute). Précédé de particles_common.wgsl.

@group(0) @binding(0) var<uniform> emitter: Emitter;
@group(0) @binding(1) var<storage, read_write> particles: array<Particle>;

@group(0) @binding(2) var<storage, read> obstacles: array<vec4<f32>>;

//#obstacles

fn pcg(v: u32) -> u32 {
    let state = v * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

fn rand(seed: ptr<function, u32>) -> f32 {
    *seed = pcg(*seed);
    return f32(*seed) / 4294967295.0;
}

fn hash3(p: vec3<f32>) -> f32 {
    let q = fract(p * 0.3183099 + vec3<f32>(0.1, 0.2, 0.3)) * 17.0;
    return fract(q.x * q.y * q.z * (q.x + q.y + q.z));
}

fn noise3(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = mix(hash3(i), hash3(i + vec3<f32>(1.0, 0.0, 0.0)), u.x);
    let b = mix(hash3(i + vec3<f32>(0.0, 1.0, 0.0)), hash3(i + vec3<f32>(1.0, 1.0, 0.0)), u.x);
    let c = mix(hash3(i + vec3<f32>(0.0, 0.0, 1.0)), hash3(i + vec3<f32>(1.0, 0.0, 1.0)), u.x);
    let d = mix(hash3(i + vec3<f32>(0.0, 1.0, 1.0)), hash3(i + vec3<f32>(1.0, 1.0, 1.0)), u.x);
    return mix(mix(a, b, u.y), mix(c, d, u.y), u.z);
}

// Base orthonormée autour de `d`.
fn basis(d: vec3<f32>) -> mat3x3<f32> {
    var up = vec3<f32>(0.0, 1.0, 0.0);
    if abs(d.y) > 0.99 {
        up = vec3<f32>(1.0, 0.0, 0.0);
    }
    let x = normalize(cross(up, d));
    let y = cross(d, x);
    return mat3x3<f32>(x, y, d);
}

fn contact_normal(p: vec3<f32>, count: u32) -> vec3<f32> {
    let e = vec2<f32>(1.0, -1.0) * 0.002;
    return normalize(e.xyy * obstacle_distance(p + e.xyy, count)
        + e.yyx * obstacle_distance(p + e.yyx, count)
        + e.yxy * obstacle_distance(p + e.yxy, count)
        + e.xxx * obstacle_distance(p + e.xxx, count)
        + vec3<f32>(0.0, 1e-9, 0.0));
}

// Déplacement balayé : la particule avance jusqu'au décor (distance signée : jamais plus loin
// que la surface la plus proche), rebondit (restitution, frottement de Coulomb) et continue
// avec le temps qui reste. Une étincelle rapide ne traverse donc pas un mur fin.
fn slide(start: vec3<f32>, velocity: ptr<function, vec3<f32>>, radius: f32, dt: f32) -> vec3<f32> {
    let count = u32(emitter.contact.z);
    var p = start;
    var left = dt;
    var d = obstacle_distance(p, count) - radius;
    if d < 0.0 {
        // Née dans le décor : ramenée à la surface.
        p -= contact_normal(p, count) * d;
        d = 0.0;
    }
    if d > length(*velocity) * dt {
        return p + *velocity * dt;
    }
    for (var bounce = 0; bounce < 4; bounce++) {
        let speed = length(*velocity);
        if speed < 1e-4 || left <= 0.0 {
            return p;
        }
        let dir = *velocity / speed;
        let reach = speed * left;
        var t = 0.0;
        var hit = false;
        for (var i = 0; i < 24; i++) {
            let q = p + dir * t;
            d = obstacle_distance(q, count) - radius;
            if d < 0.001 && dot(contact_normal(q, count), dir) < 0.0 {
                hit = true;
                break;
            }
            t += max(d, 0.001);
            if t >= reach {
                break;
            }
        }
        if !hit {
            return p + dir * min(t, reach);
        }
        t = min(t, reach);
        p += dir * t;
        left -= t / speed;
        let n = contact_normal(p, count);
        let into = -dot(*velocity, n);
        let along = *velocity + n * into;
        // Trop lente pour décoller : elle se pose.
        let slow = 2.0 * length(emitter.gravity_drag.xyz) * dt;
        let rebound = select(emitter.contact.x, 0.0, into < slow);
        let grip = emitter.contact.y * (1.0 + rebound) * into;
        let slip = length(along);
        *velocity = along * max(1.0 - grip / max(slip, 1e-6), 0.0) + n * rebound * into;
    }
    return p;
}

@compute @workgroup_size(64)
fn cs_simulate(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    let capacity = emitter.spawn.z;
    if i >= capacity {
        return;
    }
    let dt = emitter.time.x;
    var p = particles[i];
    let rel = (i + capacity - emitter.spawn.x) % capacity;
    if rel < emitter.spawn.y {
        // Nouvelle particule.
        var seed = pcg(i * 9781u + emitter.spawn.w * 6271u + bitcast<u32>(emitter.time.y));
        var local = vec3<f32>(0.0);
        let shape = u32(emitter.shape.x + 0.5);
        let radius = emitter.shape.y;
        if shape == 1u {
            let u = rand(&seed) * 2.0 - 1.0;
            let a = rand(&seed) * 6.2831853;
            let r = pow(rand(&seed), 0.3333) * radius;
            let s = sqrt(1.0 - u * u);
            local = vec3<f32>(s * cos(a), u, s * sin(a)) * r;
        } else if shape == 2u {
            let a = rand(&seed) * 6.2831853;
            let r = sqrt(rand(&seed)) * radius;
            local = vec3<f32>(cos(a) * r, 0.0, sin(a) * r);
        }
        let cos_max = emitter.dir_spread.w;
        let z = mix(cos_max, 1.0, rand(&seed));
        let a = rand(&seed) * 6.2831853;
        let s = sqrt(max(1.0 - z * z, 0.0));
        let dir_local = basis(normalize(emitter.dir_spread.xyz)) * vec3<f32>(s * cos(a), s * sin(a), z);
        let m = mat3x3<f32>(emitter.transform[0].xyz, emitter.transform[1].xyz, emitter.transform[2].xyz);
        let world = emitter.transform * vec4<f32>(local, 1.0);
        let speed = mix(emitter.life_speed.z, emitter.life_speed.w, rand(&seed));
        let life = mix(emitter.life_speed.x, emitter.life_speed.y, rand(&seed));
        var birth = world.xyz;
        if any(emitter.trail.xyz != vec3<f32>(0.0)) {
            birth += emitter.trail.xyz * rand(&seed);
        }
        p.pos_age = vec4<f32>(birth, 0.0);
        p.vel_life = vec4<f32>(normalize(m * dir_local) * speed, life);
        particles[i] = p;
        return;
    }
    if p.vel_life.w <= 0.0 {
        return;
    }
    // L'origine de l'image s'est déplacée (phase 113).
    p.pos_age -= vec4<f32>(emitter.size.w, 0.0, emitter.look.w, 0.0);
    let age = p.pos_age.w + dt;
    if age >= p.vel_life.w {
        p.vel_life.w = 0.0;
        particles[i] = p;
        return;
    }
    var vel = p.vel_life.xyz;
    let turbulence = emitter.shape.z;
    if turbulence > 0.0 {
        let q = p.pos_age.xyz * 1.7 + vec3<f32>(0.0, emitter.time.y * 1.3, 0.0);
        let t = vec3<f32>(noise3(q), noise3(q + vec3<f32>(31.4, 7.1, 2.9)), noise3(q + vec3<f32>(5.3, 19.7, 43.1)));
        vel += (t * 2.0 - 1.0) * turbulence * dt;
    }
    vel += emitter.gravity_drag.xyz * dt;
    vel = vel / (1.0 + emitter.gravity_drag.w * dt);
    // Vent (phase 158) : la traînée tire vers la vitesse de l'air, jamais au-delà. Sans vent,
    // rien ne change.
    let above = clamp((p.pos_age.y - emitter.wind.w) / 8.0, 0.0, 1.0);
    let wind = mix(emitter.wind.xyz, vec3<f32>(emitter.time.z, 0.0, emitter.time.w), above);
    let speed = length(wind);
    if speed > 1e-3 {
        let along = wind / speed;
        let missing = max(speed - dot(vel, along), 0.0);
        let grip = max(emitter.gravity_drag.w, 1.5) * (1.0 + speed / 10.0);
        vel += along * missing * (1.0 - exp(-grip * dt));
    }
    var position = p.pos_age.xyz;
    if emitter.contact.w > 0.5 {
        // Vitesse moyenne du pas : hauteur de rebond juste quel que soit le pas de temps.
        let mean = vel - emitter.gravity_drag.xyz * dt * 0.5;
        var after = mean;
        let radius = mix(emitter.size.x, emitter.size.y, age / p.vel_life.w) * 0.25;
        position = slide(position, &after, radius, dt);
        if any(after != mean) {
            vel = after;
        }
    } else {
        position += vel * dt;
    }
    p.pos_age = vec4<f32>(position, age);
    p.vel_life = vec4<f32>(vel, p.vel_life.w);
    particles[i] = p;
}

