// Phase 123 — décor vu par les effets (fumée, feu, particules) : distance signée exacte à
// des boîtes, sphères et capsules, et à un relief. Lit `obstacles`, déclaré par l'appelant.
//
// Par obstacle, 3 vec4 : (centre, forme : 0 boîte, 1 sphère, 2 capsule) ;
// (demi-tailles, ou rayon et demi-hauteur ; w : rebond) ; quaternion de rotation inverse.
// Relief éventuel après les obstacles : (x, z du coin, pas, points par côté) puis hauteurs.

fn obstacle_rotate(q: vec4<f32>, v: vec3<f32>) -> vec3<f32> {
    let t = 2.0 * cross(q.xyz, v);
    return v + q.w * t + cross(q.xyz, t);
}

fn obstacle_one(i: u32, p: vec3<f32>) -> f32 {
    let a = obstacles[3u * i];
    let b = obstacles[3u * i + 1u];
    let q = obstacle_rotate(obstacles[3u * i + 2u], p - a.xyz);
    if a.w < 0.5 {
        let d = abs(q) - b.xyz;
        return length(max(d, vec3<f32>(0.0))) + min(max(d.x, max(d.y, d.z)), 0.0);
    }
    if a.w < 1.5 {
        return length(q) - b.x;
    }
    return length(q - vec3<f32>(0.0, clamp(q.y, -b.y, b.y), 0.0)) - b.x;
}

fn obstacle_height(base: u32, i: u32) -> f32 {
    return obstacles[base + 1u + i / 4u][i % 4u];
}

// Relief : hauteur au-dessus du sol, corrigée de la pente.
fn obstacle_ground(base: u32, p: vec3<f32>) -> f32 {
    let g = obstacles[base];
    let n = u32(g.w);
    if n < 2u {
        return 1e6;
    }
    let q = (p.xz - g.xy) / g.z;
    if any(q < vec2<f32>(0.0)) || any(q > vec2<f32>(f32(n - 1u))) {
        return 1e6;
    }
    let c = min(vec2<u32>(q), vec2<u32>(n - 2u));
    let f = q - vec2<f32>(c);
    let k = c.x + c.y * n;
    let h00 = obstacle_height(base, k);
    let h10 = obstacle_height(base, k + 1u);
    let h01 = obstacle_height(base, k + n);
    let h11 = obstacle_height(base, k + n + 1u);
    let y = mix(mix(h00, h10, f.x), mix(h01, h11, f.x), f.y);
    let slope = vec2<f32>(mix(h10 - h00, h11 - h01, f.y), mix(h01 - h00, h11 - h10, f.x)) / g.z;
    return (p.y - y) / sqrt(1.0 + dot(slope, slope));
}

fn obstacle_distance(p: vec3<f32>, count: u32) -> f32 {
    var d = obstacle_ground(3u * count, p);
    for (var i = 0u; i < count; i++) {
        d = min(d, obstacle_one(i, p));
    }
    return d;
}
