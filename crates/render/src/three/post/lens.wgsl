// Phase 210 : flou d'un objectif réel, en demi-résolution.
//
// Chaque point hors de la distance nette s'étale sur un disque de la forme du diaphragme, dont le
// rayon suit la loi des lentilles minces. Le fond et le premier plan sont rassemblés à part : le
// fond ne bave pas sur ce qui est net, le premier plan flou déborde sur tout et laisse voir ce
// qu'il cache à moitié.

const GOLDEN: f32 = 2.39996323;
// Rayon rangé pour un point à peine flou (`fs_lens_setup`), sous celui de tout vrai flou.
const SLIGHT: f32 = 0.3;

// Ce qui ne dépend pas du point, à lire une seule fois par pixel : inverse de la distance nette (x),
// rayon de flou (pixels de l'image) par écart à cet inverse (y).
fn blur_law() -> vec2<f32> {
    let focal = post.camera0.z;
    let pupil = focal * exp2(-camera_settings().x);
    let scale = 0.5 * pupil * focal * camera_extension() / post.camera0.y * post.size.x;
    return vec2<f32>(camera_focus(), scale);
}

// Rayon de flou (pixels de l'image) : positif derrière la distance nette, négatif devant.
fn blur_radius(law: vec2<f32>, uv: vec2<f32>) -> f32 {
    let depth = depth_at(uv);
    var inverse = 0.0;
    if depth < 1.0 {
        inverse = 1.0 / max(-view_z(uv, depth), 0.01);
    }
    return clamp(law.y * (law.x - inverse), -post.camera3.z, post.camera3.z);
}

@fragment
fn fs_lens_setup(in: FsIn) -> @location(0) vec4<f32> {
    var colors: array<vec3<f32>, 4>;
    var radii: array<f32, 4>;
    var front = 1e9;
    let law = blur_law();
    for (var i = 0; i < 4; i++) {
        let uv = in.uv + (vec2<f32>(f32(i % 2), f32(i / 2)) - 0.5) * post.size.zw;
        colors[i] = textureSampleLevel(src_tex, point_sampler, uv, 0.0).rgb;
        radii[i] = blur_radius(law, uv) * 0.5;
        front = min(front, radii[i]);
    }
    // Seulement les points de même profondeur que le plus proche : pas de liseré. Dans le fond, où
    // tout est flou, les quatre comptent : une petite lumière garde sa puissance.
    let same = select(max(0.5, 0.25 * abs(front)), 1e9, front > 1.0);
    var sum = vec3<f32>(0.0);
    var weight = 0.0;
    for (var i = 0; i < 4; i++) {
        let w = select(0.0, 1.0, radii[i] - front <= same);
        sum += colors[i] * w;
        weight += w;
    }
    // La demi-résolution et le filtre final (`soft`) étalent déjà un peu chaque point : cette part
    // est retirée du rayon, sinon les petits flous seraient trop grands.
    let radius = sign(front) * sqrt(max(front * front - 3.0, 0.0));
    // Trop peu flou pour s'étaler : on garde en réserve (0 à SLIGHT) la part de flou, pour que ce
    // point donne sa propre couleur au résultat, et non celle du fond qui l'entoure.
    let slight = SLIGHT * smoothstep(0.25, 1.0, abs(front));
    return vec4<f32>(sum / weight, select(radius, slight, abs(radius) < slight));
}

// Plus grand rayon du premier plan (x) et du fond (y) dans chaque carré.
@fragment
fn fs_lens_tiles(in: FsIn) -> @location(0) vec4<f32> {
    let dims = vec2<f32>(textureDimensions(src_tex));
    let tile = vec2<f32>(dpdx(in.uv.x), dpdy(in.uv.y));
    let corner = in.uv - 0.5 * tile;
    var most = vec2<f32>(0.0);
    for (var y = 0; y < 32; y++) {
        for (var x = 0; x < 32; x++) {
            let uv = corner + tile * (vec2<f32>(f32(x), f32(y)) + 0.5) / 32.0;
            let r = textureLoad(src_tex, vec2<i32>(clamp(uv * dims, vec2<f32>(0.0), dims - 1.0)), 0).a;
            most = max(most, vec2<f32>(-r, r));
        }
    }
    return vec4<f32>(most, 0.0, 0.0);
}

// Premier plan des carrés voisins capable d'atteindre celui-ci.
@fragment
fn fs_lens_reach(in: FsIn) -> @location(0) vec4<f32> {
    let tiles = vec2<i32>(textureDimensions(src_tex));
    let here = vec2<i32>(in.pos.xy);
    let side = post.size.x * 0.5 / f32(tiles.x);
    var most = textureLoad(src_tex, here, 0).xy;
    for (var y = -2; y <= 2; y++) {
        for (var x = -2; x <= 2; x++) {
            let at = here + vec2<i32>(x, y);
            if any(at < vec2<i32>(0)) || any(at >= tiles) {
                continue;
            }
            let r = textureLoad(src_tex, at, 0).x;
            let gap = length(vec2<f32>(max(vec2<i32>(0), abs(vec2<i32>(x, y)) - 1))) * side;
            if r > gap {
                most.x = max(most.x, r);
            }
        }
    }
    return vec4<f32>(most, 0.0, 0.0);
}

struct Layers {
    // Fond (rgb × a) ; a : 0 là où l'image nette suffit.
    @location(0) far: vec4<f32>,
    // Premier plan flou (rgb × a) ; a : part de la vue qu'il couvre.
    @location(1) near: vec4<f32>,
};

// Tap `i` sur `count` : décalage dans le diaphragme de rayon 1 (xy), rayon dans le diaphragme (z),
// poids (w, 0 si le fût de l'objectif le cache).
fn iris(i: i32, count: i32, turn: f32, field: vec2<f32>) -> vec4<f32> {
    let r = sqrt((f32(i) + 0.5) / f32(count));
    let angle = f32(i) * GOLDEN + turn;
    var p = vec2<f32>(cos(angle), sin(angle)) * r;
    var w = 1.0;
    let blades = post.camera4.x;
    if blades > 2.5 {
        let half_side = PI / blades;
        let apothem = sqrt(half_side / tan(half_side));
        let turned = angle + 0.2;
        let within = turned - 2.0 * half_side * floor(turned / (2.0 * half_side)) - half_side;
        let edge = apothem / cos(within);
        p *= edge;
        w = edge * edge;
    }
    // Œil de chat : le bord du fût coupe le disque, du côté du centre de l'image.
    if post.camera4.z > 0.0 && length(p + field * post.camera4.z) > 1.0 {
        w = 0.0;
    }
    p.x *= post.camera4.y;
    return vec4<f32>(p, r, w);
}

// Lecture au plus proche : un rayon de flou moyenné entre un objet et ce qui est derrière lui ne
// serait celui d'aucun des deux.
@fragment
fn fs_lens_gather(in: FsIn) -> Layers {
    var out: Layers;
    let own = textureSampleLevel(src_tex, point_sampler, in.uv, 0.0);
    let texel = 1.0 / vec2<f32>(textureDimensions(src_tex));
    let tiles = vec2<i32>(textureDimensions(aux1_tex));
    let reach = textureLoad(aux1_tex, clamp(vec2<i32>(in.uv * vec2<f32>(tiles)), vec2<i32>(0), tiles - 1), 0).x;
    let count = i32(post.camera4.w);
    let turn = ign(in.pos.xy) * 6.2831853;
    let field = (in.uv - 0.5) * 2.0;
    out.far = vec4<f32>(own.rgb, 1.0) * clamp(own.a / SLIGHT, 0.001, 1.0);
    out.near = vec4<f32>(0.0);
    let near_here = own.a < -0.5;
    if own.a > 0.35 || near_here {
        let radius = select(own.a, reach, near_here);
        var sum = select(own.rgb * 0.1, vec3<f32>(0.0), near_here);
        // Le point lui-même pèse peu : il sert quand aucun tap ne convient.
        var weight = select(0.1, 0.0, near_here);
        for (var i = 0; i < count; i++) {
            let tap = iris(i, count, turn, field);
            let s = textureSampleLevel(src_tex, point_sampler, in.uv - tap.xy * radius * texel, 0.0);
            var w = tap.w;
            if near_here {
                w *= clamp(s.a + 1.5, 0.0, 1.0);
            } else {
                let far = select(0.0, s.a, s.a > SLIGHT);
                let r = min(far, radius);
                let spread = radius / max(r, 0.5);
                w *= clamp(r - tap.z * radius + 0.5, 0.0, 1.0) * clamp(far * 2.0, 0.0, 1.0)
                    * min(spread * spread, 8.0);
            }
            sum += s.rgb * w;
            weight += w;
        }
        if weight > 0.01 {
            out.far = vec4<f32>(sum / weight, 1.0);
        }
    }
    if reach > 0.5 {
        var sum = vec4<f32>(0.0);
        var valid = 0.0;
        for (var i = 0; i < count; i++) {
            let tap = iris(i, count, turn + 1.0, -field);
            valid += tap.w;
            let s = textureSampleLevel(src_tex, point_sampler, in.uv + tap.xy * reach * texel, 0.0);
            let r = -s.a;
            if r > 0.5 {
                let spread = reach / max(r, 1.0);
                let w = tap.w * clamp(r - tap.z * reach + 0.5, 0.0, 1.0) * spread * spread;
                sum += vec4<f32>(s.rgb, 1.0) * w;
            }
        }
        let cover = sum.a / max(valid, 1.0);
        if cover > 0.002 {
            out.near = vec4<f32>(sum.rgb / sum.a, 1.0) * min(cover, 1.0);
        }
    }
    return out;
}

// Filtre en tente de 3 × 3 points de la demi-résolution : efface le grain de la rotation des taps.
fn soft(t: texture_2d<f32>, uv: vec2<f32>) -> vec4<f32> {
    let texel = 1.0 / vec2<f32>(textureDimensions(t));
    var sum = vec4<f32>(0.0);
    for (var i = 0; i < 4; i++) {
        let o = vec2<f32>(f32(i % 2), f32(i / 2)) - 0.5;
        sum += textureSampleLevel(t, lin_sampler, uv + o * texel, 0.0);
    }
    return sum / 4.0;
}

@fragment
fn fs_lens(in: FsIn) -> @location(0) vec4<f32> {
    let center = textureSampleLevel(src_tex, point_sampler, in.uv, 0.0);
    // Part floue moyennée sur les points voisins : la profondeur n'est pas lissée, l'image l'est.
    // Sans cela, un bord net devant un fond flou reprendrait ses marches d'escalier, et une mèche
    // de cheveux des petits carrés.
    let law = blur_law();
    var blurred = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let at = in.uv + vec2<f32>(f32(x), f32(y)) * post.size.zw;
            let w = f32((2 - abs(x)) * (2 - abs(y))) / 16.0;
            blurred += w * smoothstep(0.5, 2.0, abs(blur_radius(law, at)));
        }
    }
    let near = soft(aux2_tex, in.uv);
    var color = center.rgb;
    if blurred > 0.0 {
        let far = soft(aux1_tex, in.uv);
        color = mix(color, far.rgb / max(far.a, 1e-5), blurred);
    }
    if near.a > 0.002 {
        color = mix(color, near.rgb / near.a, clamp(near.a, 0.0, 1.0));
    }
    return vec4<f32>(color, center.a);
}
