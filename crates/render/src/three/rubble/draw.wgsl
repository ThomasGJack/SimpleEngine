// Phase 174 : gravats dessinés comme des boîtes ou des éclats, avec la matière et la lumière de la
// scène. `Seen` et `piece_vertex` servent aussi aux ombres : tout ce qui touche à la lumière est
// dans `light.wgsl`.

struct SeenPiece {
    at: vec4<f32>,
    turn: vec4<f32>,
    velocity: vec4<f32>,
    spin: vec4<f32>,
    half: vec4<f32>,
    ease: vec4<f32>,
    warm: array<vec4<f32>, 2>,
}

struct PieceLook {
    // Coin de la zone dans l'image ; mètres par image de la matière.
    corner: vec4<f32>,
    // Part des coins cassés, de 0 (boîte) à 1 (éclat).
    broken: vec4<f32>,
}

struct PieceVertex {
    place: vec3<f32>,
    normal: vec3<f32>,
    // Dans le repère du morceau.
    own: vec3<f32>,
    face: u32,
    luck: f32,
}

fn piece_turn(q: vec4<f32>, v: vec3<f32>) -> vec3<f32> {
    return v + 2.0 * cross(q.xyz, cross(q.xyz, v) + q.w * v);
}

// Coin `c` (un bit par axe), rentré au hasard vers le centre.
fn piece_corner(c: u32, half: vec3<f32>, seed: f32, broken: f32) -> vec3<f32> {
    let side = vec3<f32>(f32(c & 1u), f32((c >> 1u) & 1u), f32(c >> 2u)) * 2.0 - 1.0;
    let s = vec3<f32>(seed * 91.7 + f32(c) * 1.37, seed * 57.3 + f32(c) * 2.11, seed * 23.9 + f32(c) * 3.53);
    let luck = fract(sin(s * 12.9898) * 43758.5453);
    return side * half * (1.0 - 0.38 * broken * luck);
}

fn piece_vertex(piece: SeenPiece, look: PieceLook, vertex: u32) -> PieceVertex {
    let face = vertex / 6u;
    let axis = face / 2u;
    let up = face & 1u;
    let u = (axis + 1u) % 3u;
    let v = (axis + 2u) % 3u;
    // Deux triangles par face, tournés vers l'extérieur.
    var steps = array<vec2<u32>, 6>(
        vec2<u32>(0u, 0u), vec2<u32>(1u, 0u), vec2<u32>(1u, 1u),
        vec2<u32>(0u, 0u), vec2<u32>(1u, 1u), vec2<u32>(0u, 1u),
    );
    let first = vertex - vertex % 3u;
    var p: array<vec3<f32>, 3>;
    for (var i = 0u; i < 3u; i++) {
        let s = steps[(first + i) % 6u];
        let a = select(s.y, s.x, up == 1u);
        let b = select(s.x, s.y, up == 1u);
        let c = (up << axis) | (a << u) | (b << v);
        p[i] = piece_corner(c, piece.half.xyz, piece.half.w, look.broken.x);
    }
    var out: PieceVertex;
    out.own = p[vertex % 3u];
    out.normal = piece_turn(piece.turn, normalize(cross(p[1] - p[0], p[2] - p[0])));
    out.place = look.corner.xyz + piece.at.xyz + piece_turn(piece.turn, out.own);
    out.face = axis;
    out.luck = piece.half.w;
    return out;
}
