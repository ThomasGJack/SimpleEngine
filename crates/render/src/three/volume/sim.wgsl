// Phase 123 — simulation d'un gaz chaud (faible nombre de Mach) sur grille décalée (MAC).
// Précédé de common.wgsl.
//
// Un pas : combustion, refroidissement, poussée d'Archimède (cs_force) → divergence et
// coefficients (cs_divergence) → pression, Gauss-Seidel rouge-noir (cs_pressure) →
// projection (cs_project) → advection (cs_advect puis cs_correct, MacCormack borné).

@group(0) @binding(0) var<uniform> P: VolumeParams;
@group(0) @binding(1) var linear_clamp: sampler;
// Pendant la pression — xyz : perméabilité (1/ρ) des faces basses, w : second membre. Libre
// ensuite : w garde la densité du gaz pendant le transport, puis xyz le tourbillon de la vitesse
// finale et w sa force, pour le pas suivant.
@group(0) @binding(2) var<storage, read_write> coef: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read_write> pressure: array<f32>;
// x : distance au décor (m, négative dedans), y : dilatation (1/s), z : chaleur dégagée
// (W/m³), w : rayonnement perdu (W/m³).
@group(0) @binding(4) var<storage, read_write> cells: array<vec4<f32>>;
@group(0) @binding(5) var<storage, read> obstacles: array<vec4<f32>>;
@group(0) @binding(6) var<storage, read_write> clusters: array<Cluster>;
@group(0) @binding(7) var<uniform> planck: array<vec4<f32>, 64>;
// Sommes avant (0 à 3) et après (4 à 7) le transport, facteurs du pas suivant (8 à 11) ; puis
// quantité de mouvement du gaz qui monte : avant (12), après (13), facteur (14).
@group(0) @binding(8) var<storage, read_write> totals: array<atomic<u32>, 16>;

@group(1) @binding(0) var vel_in: texture_3d<f32>;
@group(1) @binding(1) var scal_in: texture_3d<f32>;
@group(1) @binding(2) var scal_aux: texture_3d<f32>;
@group(1) @binding(3) var vel_out: texture_storage_3d<rgba16float, write>;
@group(1) @binding(4) var scal_out: texture_storage_3d<rgba16float, write>;
@group(1) @binding(5) var vel_aux: texture_3d<f32>;

fn cell_index(c: vec3<i32>) -> u32 {
    let d = vec3<i32>(P.dims.xyz);
    let q = clamp(c, vec3<i32>(0), d - 1);
    return u32(q.x + d.x * (q.y + d.y * q.z));
}

fn inside(c: vec3<i32>) -> bool {
    return all(c >= vec3<i32>(0)) && all(c < vec3<i32>(P.dims.xyz));
}

// Bord ouvert : dernière cellule de chaque côté (et le bas, sans sol), à la pression de l'air.
fn is_open(c: vec3<i32>) -> bool {
    let d = vec3<i32>(P.dims.xyz);
    return c.x <= 0 || c.z <= 0 || c.x >= d.x - 1 || c.z >= d.z - 1 || c.y >= d.y - 1
        || (c.y <= 0 && P.misc.w < 0.5);
}

fn is_solid(c: vec3<i32>) -> bool {
    if c.y < 0 && P.misc.w > 0.5 {
        return true;
    }
    return inside(c) && cells[cell_index(c)].x < 0.0;
}

fn scal(c: vec3<i32>) -> vec4<f32> {
    return textureLoad(scal_in, clamp(c, vec3<i32>(0), vec3<i32>(P.dims.xyz) - 1), 0);
}

fn vel(c: vec3<i32>) -> vec3<f32> {
    return textureLoad(vel_in, clamp(c, vec3<i32>(0), vec3<i32>(P.dims.xyz) - 1), 0).xyz;
}

// Vitesse au point `p` (repère de la grille, m) : chaque composante est sur sa face basse.
fn velocity_at(p: vec3<f32>) -> vec3<f32> {
    let d = vec3<f32>(P.dims.xyz);
    let q = index_of(p);
    if any(q < vec3<f32>(0.0)) || any(q > d) {
        return wind_at(p);
    }
    let x = textureSampleLevel(vel_in, linear_clamp, (q + vec3<f32>(0.5, 0.0, 0.0)) / d, 0.0).x;
    let y = textureSampleLevel(vel_in, linear_clamp, (q + vec3<f32>(0.0, 0.5, 0.0)) / d, 0.0).y;
    let z = textureSampleLevel(vel_in, linear_clamp, (q + vec3<f32>(0.0, 0.0, 0.5)) / d, 0.0).z;
    return vec3<f32>(x, y, z);
}

// Point de départ de la particule de gaz arrivée en `p` (Runge-Kutta d'ordre 2).
fn departure(p: vec3<f32>, dt: f32) -> vec3<f32> {
    let mid = p - 0.5 * dt * velocity_at(p);
    return p - dt * velocity_at(mid);
}

fn out_of_grid(p: vec3<f32>) -> bool {
    return any(p < vec3<f32>(0.0)) || any(p > grid_size());
}

// Le combustible sort par bouffées irrégulières : leur rythme suit la taille du foyer (√m/s),
// leur poussée une part de la gravité (m/s²).
const FLICKER: f32 = 2.24;
const STIR: f32 = 1.2;
// Au-delà de cet écart avec l'air (K), le gaz est dans la flamme ou juste au-dessus.
const FLAME_EXCESS: f32 = 400.0;
// Sous ces seuils, le gaz est de l'air : enthalpie (K), et suie (kg/kg, soit une visibilité de
// plusieurs centaines de mètres).
const PLAIN_ENTHALPY: f32 = 1.0;
const PLAIN_SOOT: f32 = 1e-6;
// Absorption moyenne (Planck) des gaz brûlés purs, CO₂ et H₂O (1/m).
const GAS_ABSORPTION: f32 = 0.1;
// Absorption moyenne de la suie par kelvin (m²/kg/K) : 1186 f T, suie à 1800 kg/m³.
const SOOT_ABSORPTION: f32 = 0.66;

//#obstacles

@compute @workgroup_size(4, 4, 4)
fn cs_init(@builtin(global_invocation_id) gid: vec3<u32>) {
    if any(gid >= P.dims.xyz) {
        return;
    }
    let c = vec3<i32>(gid);
    let p = place_of(vec3<f32>(gid) + 0.5);
    let world = P.mesh.origin_h.xyz + p;
    cells[cell_index(c)] = vec4<f32>(obstacle_distance(world, P.dims.w), 0.0, 0.0, 0.0);
    pressure[cell_index(c)] = 0.0;
    textureStore(vel_out, c, vec4<f32>(wind_at(p), 0.0));
    textureStore(scal_out, c, vec4<f32>(0.0));
}

// Reprend l'état d'un autre maillage : la source a bougé, ou le détail a changé. La pression
// passe par `coef`, que chaque pas récrit (voir `cs_settle`).
@compute @workgroup_size(4, 4, 4)
fn cs_inherit(@builtin(global_invocation_id) gid: vec3<u32>) {
    if any(gid >= P.dims.xyz) {
        return;
    }
    let c = vec3<i32>(gid);
    let d = vec3<f32>(textureDimensions(scal_in));
    let shift = P.mesh.origin_h.xyz - P.past.origin_h.xyz;
    let own = vec3<f32>(gid);
    let q = mesh_index(P.past, place_of(own + 0.5) + shift);
    coef[cell_index(c)] = vec4<f32>(0.0);
    if any(q < vec3<f32>(0.0)) || any(q > d) {
        textureStore(vel_out, c, vec4<f32>(wind_at(place_of(own + 0.5)), 0.0));
        textureStore(scal_out, c, vec4<f32>(0.0));
        return;
    }
    let low = mesh_index(P.past, place_of(own) + shift);
    let u = vec3<f32>(
        textureSampleLevel(vel_in, linear_clamp, (vec3<f32>(low.x, q.yz) + vec3<f32>(0.5, 0.0, 0.0)) / d, 0.0).x,
        textureSampleLevel(vel_in, linear_clamp, (vec3<f32>(q.x, low.y, q.z) + vec3<f32>(0.0, 0.5, 0.0)) / d, 0.0).y,
        textureSampleLevel(vel_in, linear_clamp, (vec3<f32>(q.xy, low.z) + vec3<f32>(0.0, 0.0, 0.5)) / d, 0.0).z,
    );
    let flame = textureSampleLevel(vel_in, linear_clamp, q / d, 0.0).w;
    textureStore(vel_out, c, vec4<f32>(u, flame));
    textureStore(scal_out, c, textureSampleLevel(scal_in, linear_clamp, q / d, 0.0));
    if P.air.w > 0.5 {
        coef[cell_index(c)].x = pressure[cell_index(vec3<i32>(floor(q)))];
    }
}

@compute @workgroup_size(4, 4, 4)
fn cs_settle(@builtin(global_invocation_id) gid: vec3<u32>) {
    if all(gid < P.dims.xyz) {
        let i = cell_index(vec3<i32>(gid));
        pressure[i] = coef[i].x;
    }
}

// Le décor a bougé : seules les distances changent.
@compute @workgroup_size(4, 4, 4)
fn cs_obstacles(@builtin(global_invocation_id) gid: vec3<u32>) {
    if any(gid >= P.dims.xyz) {
        return;
    }
    let world = P.mesh.origin_h.xyz + place_of(vec3<f32>(gid) + 0.5);
    let i = cell_index(vec3<i32>(gid));
    cells[i].x = obstacle_distance(world, P.dims.w);
}

// Vitesse au centre d'une cellule.
fn center_velocity(c: vec3<i32>) -> vec3<f32> {
    let a = vel(c);
    return 0.5 * vec3<f32>(
        a.x + vel(c + vec3<i32>(1, 0, 0)).x,
        a.y + vel(c + vec3<i32>(0, 1, 0)).y,
        a.z + vel(c + vec3<i32>(0, 0, 1)).z,
    );
}

fn curl(c: vec3<i32>) -> vec3<f32> {
    let x1 = center_velocity(c + vec3<i32>(1, 0, 0));
    let x0 = center_velocity(c - vec3<i32>(1, 0, 0));
    let y1 = center_velocity(c + vec3<i32>(0, 1, 0));
    let y0 = center_velocity(c - vec3<i32>(0, 1, 0));
    let z1 = center_velocity(c + vec3<i32>(0, 0, 1));
    let z0 = center_velocity(c - vec3<i32>(0, 0, 1));
    let w = 2.0 * widths(c);
    let dx = (x1 - x0) / w.x;
    let dy = (y1 - y0) / w.y;
    let dz = (z1 - z0) / w.z;
    return vec3<f32>(dy.z - dz.y, dz.x - dx.z, dx.y - dy.x);
}

// Côté du cube de même volume que la cellule (m).
fn mean_width(c: vec3<i32>) -> f32 {
    let w = widths(c);
    return pow(w.x * w.y * w.z, 1.0 / 3.0);
}

// Confinement des tourbillons (Steinhoff et Underhill) : rend aux petits tourbillons
// l'énergie que l'advection numérique leur retire. Tourbillons gardés par `cs_total_after`.
fn confinement(c: vec3<i32>) -> vec3<f32> {
    let w = coef[cell_index(c)].xyz;
    let g = vec3<f32>(
        coef[cell_index(c + vec3<i32>(1, 0, 0))].w - coef[cell_index(c - vec3<i32>(1, 0, 0))].w,
        coef[cell_index(c + vec3<i32>(0, 1, 0))].w - coef[cell_index(c - vec3<i32>(0, 1, 0))].w,
        coef[cell_index(c + vec3<i32>(0, 0, 1))].w - coef[cell_index(c - vec3<i32>(0, 0, 1))].w,
    );
    let l = length(g);
    if l < 1e-4 {
        return vec3<f32>(0.0);
    }
    // Un feu mélange dans sa flamme ; plus haut, le panache s'élargit tout seul.
    let flame = smoothstep(0.0, FLAME_EXCESS, temperature_excess(scal(c).x));
    return mix(P.glow.w, P.glow.z, flame) * cross(g / l, w);
}

// Mélange par les tourbillons plus petits qu'une cellule. Diffusivité tirée de l'écart de
// vitesse entre deux cellules (fonction de structure, Métais et Lesieur 1992) ; le même flux
// sort d'un côté et entre de l'autre : rien ne se perd.
fn mixed(c: vec3<i32>, s: vec4<f32>, temperature: f32) -> vec4<f32> {
    let u = vel(c);
    let w = widths(c);
    var sum = vec4<f32>(0.0);
    for (var a = 0; a < 6; a++) {
        var o = vec3<i32>(0);
        o[a / 2] = select(-1, 1, (a & 1) == 1);
        if !inside(c + o) || is_solid(c + o) {
            continue;
        }
        let other = scal(c + o);
        let spread = P.past.hi.w * length(vel(c + o) - u) * P.time.x / w[a / 2];
        // Masse de la face rapportée à celle de la cellule.
        let share = 2.0 * temperature / (temperature + T0 + temperature_excess(other.x));
        sum += (other - s) * min(spread, 0.1) * share;
    }
    return sum;
}

@compute @workgroup_size(4, 4, 4)
fn cs_force(@builtin(global_invocation_id) gid: vec3<u32>) {
    if any(gid >= P.dims.xyz) {
        return;
    }
    let c = vec3<i32>(gid);
    let h = P.mesh.origin_h.w;
    let w = widths(c);
    let dt = P.time.x;
    let i = cell_index(c);
    if is_solid(c) {
        // Prolonge le gaz voisin dans le solide : l'interpolation au ras d'un mur ne
        // mélange pas de vide.
        var sum = vec4<f32>(0.0);
        var n = 0.0;
        for (var a = 0; a < 6; a++) {
            var o = vec3<i32>(0);
            o[a / 2] = select(-1, 1, (a & 1) == 1);
            if inside(c + o) && !is_solid(c + o) {
                sum += scal(c + o);
                n += 1.0;
            }
        }
        textureStore(scal_out, c, sum / max(n, 1.0));
        textureStore(vel_out, c, vec4<f32>(0.0));
        cells[i] = vec4<f32>(cells[i].x, 0.0, 0.0, 0.0);
        return;
    }
    let found = scal(c);
    let carried = T0 + temperature_excess(found.x);
    // Les voisines voient l'état d'avant les corrections : l'échange aussi, sans quoi il créerait
    // du combustible (5 % de chaleur de trop pour un feu).
    var s = max(found + mixed(c, found, carried), vec4<f32>(0.0));
    // Les corrections portent sur des masses : l'enthalpie se corrige par la part de chaleur que
    // porte un volume, 1 − T0/T, et les autres parts suivent la densité qui en sort.
    let gain = bitcast<f32>(atomicLoad(&totals[8]));
    let before = T0 / max(1.0 - gain * (1.0 - T0 / carried), 0.12);
    s.x = max(s.x + enthalpy(before - T0) - found.x, 0.0);
    for (var k = 1u; k < 4u; k++) {
        s[k] *= bitcast<f32>(atomicLoad(&totals[8u + k])) * before / carried;
    }
    let p = place_of(vec3<f32>(gid) + 0.5);
    // Sources : foyer plat (cylindre bas) et bouffée (boule bosselée).
    let rel = p - P.source.xyz;
    let mass = RHO0 * T0 / before * w.x * w.y * w.z;
    let near = length(rel.xz) <= P.source.w && rel.y >= 0.0 && rel.y <= P.misc.z;
    var kick = vec3<f32>(0.0);
    var jolt = vec3<f32>(0.0);
    if near && (P.feed.x > 0.0 || P.feed.y > 0.0) {
        let q = vec3<f32>(p.xz / max(P.source.w, h) * 2.5, P.time.y * FLICKER / sqrt(max(P.source.w, h)) + P.time.w);
        // Ce qu'un point reçoit en plus, le point opposé le reçoit en moins : le débit est exact.
        let across = vec3<f32>((P.source.xz - rel.xz) / max(P.source.w, h) * 2.5, q.z);
        let share = 1.0 + 0.8 * (noise(q) - noise(across));
        let fuel = P.feed.x * share / mass;
        s.z += fuel;
        s.w += fuel;
        s.y += P.feed.y / mass;
        if P.feed.y > 0.0 {
            s.x = mix(s.x, max(P.misc.x, s.x), 1.0 - exp(-dt * 20.0));
        }
        kick = (vec3<f32>(noise(q + 17.3), noise(q + 41.9), noise(q + 5.7)) - 0.5)
            * vec3<f32>(1.0, 0.4, 1.0) * STIR;
    }
    if P.feed.z > 0.0 {
        let lumps = noise(p / P.feed.w * 2.6 + P.time.w) * 0.6
            + noise(p / P.feed.w * 5.7 + P.time.w) * 0.3;
        if length(rel) < P.feed.w * (0.45 + 1.15 * lumps) {
            s.z += P.feed.z / mass;
            s.w += P.feed.z / mass;
            // Souffle : tourbillons de deux tailles, plus forts au bord.
            let q = p / P.feed.w;
            let spin = vec3<f32>(noise(q * 2.3 + 3.1), noise(q * 2.3 + 19.4), noise(q * 2.3 + 47.2))
                + 0.6 * vec3<f32>(noise(q * 5.9 + 8.6), noise(q * 5.9 + 27.7), noise(q * 5.9 + 61.3))
                - 0.8;
            jolt = spin * 2.0 * P.misc.y;
        }
    }
    s.w = min(s.w, 1.0);
    s.z = clamp(s.z, 0.0, s.w);
    // Combustion : limitée par l'oxygène présent (0,232 de l'air) et par le mélange.
    let oxygen = max(0.232 * (1.0 - s.w) - P.fuel.y * (s.w - s.z), 0.0);
    let burnt = min(s.z, oxygen / P.fuel.y) * (1.0 - exp(-dt / P.fuel.w));
    s.z -= burnt;
    s.x += burnt * P.fuel.x;
    s.y += burnt * P.fuel.z;
    // Une flamme est plus fine qu'une cellule et plus chaude que sa moyenne : la part
    // qu'elle rayonne est imposée, comme dans FDS (McGrattan et coll.).
    let radiated = burnt * P.fuel.x * RADIATIVE_FRACTION;
    s.x -= radiated;
    let hot = T0 + temperature_excess(s.x);
    // Gaz déjà brûlés et suie (gaz gris) : dh/dt = −4 κ σ (T⁴ − T0⁴) / ρ. Un milieu opaque
    // garde sa chaleur : seule la part qui sort sur la taille du foyer est perdue.
    let density = RHO0 * T0 / hot;
    let kappa = GAS_ABSORPTION * (s.w - s.z) * 15.0 + SOOT_ABSORPTION * hot * s.y * density;
    let t2 = hot * hot;
    let loss = 4.0 * kappa / (1.0 + kappa * P.wind.w) * 5.670e-8
        * (t2 * t2 - T0 * T0 * T0 * T0) / (density * CP0);
    let cooled = s.x / (1.0 + dt * max(loss, 0.0) / max(s.x, 1.0));
    let lost = s.x - cooled + radiated;
    s.x = max(cooled, 0.0);
    let after = T0 + temperature_excess(s.x);
    let rho = RHO0 * T0 / before;
    cells[i] = vec4<f32>(
        cells[i].x,
        // Un gaz chauffé se dilate : ∇·u = (1/T) dT/dt.
        clamp((after / before - 1.0) / dt, -20.0, 100.0),
        burnt * P.fuel.x * CP0 * rho / dt,
        lost * CP0 * rho / dt,
    );
    textureStore(scal_out, c, s);

    // Forces sur les faces basses. Pression hydrostatique de l'air retirée :
    // a = g (ρ0 − ρ) / ρ = g (T / T0 − 1).
    var u = vel(c);
    if P.time.y > 2.5 * dt && u.y > 0.0 {
        u.y *= bitcast<f32>(atomicLoad(&totals[14]));
    }
    let below = T0 + temperature_excess(scal(c - vec3<i32>(0, 1, 0)).x);
    let lower = select(below, before, c.y == 0);
    // Densité de la face : moyenne des deux cellules, la même que pour la pression.
    let t_face = 2.0 * before * lower / (before + lower);
    u.y += dt * GRAVITY * (t_face / T0 - 1.0);
    if P.glow.z > 0.0 && P.feed.z == 0.0 && !is_open(c) {
        u += dt * confinement(c);
    }
    u += kick * dt + jolt;
    // 40 m/s au plus : au-delà, l'hypothèse de faible nombre de Mach ne tient plus.
    let speed = length(u);
    if speed > 40.0 {
        u *= 40.0 / speed;
    }
    for (var a = 0; a < 3; a++) {
        var o = vec3<i32>(0);
        o[a] = -1;
        if is_solid(c + o) {
            u[a] = 0.0;
        }
    }
    textureStore(vel_out, c, vec4<f32>(u, 0.0));
}

fn mobility(c: vec3<i32>) -> f32 {
    return (T0 + temperature_excess(scal(c).x)) / T0;
}

@compute @workgroup_size(4, 4, 4)
fn cs_divergence(@builtin(global_invocation_id) gid: vec3<u32>) {
    if any(gid >= P.dims.xyz) {
        return;
    }
    let c = vec3<i32>(gid);
    let i = cell_index(c);
    if is_solid(c) {
        coef[i] = vec4<f32>(0.0);
        return;
    }
    let own = mobility(c);
    // Équation multipliée par le volume : chaque face garde un seul coefficient pour ses deux
    // cellules, β × aire / distance des centres.
    let w = widths(c);
    let d = spans(c);
    let volume = w.x * w.y * w.z;
    var beta = vec3<f32>(0.0);
    var div = 0.0;
    let u = vel(c);
    for (var a = 0; a < 3; a++) {
        var o = vec3<i32>(0);
        o[a] = 1;
        if inside(c - o) && !is_solid(c - o) {
            // Densité moyenne sur la face : perméabilité harmonique.
            let other = mobility(c - o);
            beta[a] = 2.0 * own * other / (own + other) * volume / (w[a] * d[a]);
        }
        var high = u[a];
        if inside(c + o) {
            high = vel(c + o)[a];
        }
        div += (high - u[a]) / w[a];
    }
    coef[i] = vec4<f32>(beta, (div - cells[i].y) * volume);
}

// Somme des voisins pondérée : xyz inutiles, renvoie (Σ β p, Σ β).
fn stencil(c: vec3<i32>) -> vec2<f32> {
    var r = vec2<f32>(0.0);
    let own = coef[cell_index(c)];
    for (var a = 0; a < 3; a++) {
        var o = vec3<i32>(0);
        o[a] = 1;
        let low = own[a];
        r += vec2<f32>(low * pressure[cell_index(c - o)], low);
        if inside(c + o) {
            let j = cell_index(c + o);
            let up = coef[j][a];
            r += vec2<f32>(up * pressure[j], up);
        }
    }
    return r;
}

fn relax(gid: vec3<u32>, color: u32) {
    // Une cellule sur deux : x compressé.
    let c = vec3<i32>(vec3<u32>(gid.x * 2u + ((gid.y + gid.z + color) & 1u), gid.yz));
    if !inside(c) {
        return;
    }
    let i = cell_index(c);
    if is_open(c) || is_solid(c) {
        pressure[i] = 0.0;
        return;
    }
    let s = stencil(c);
    if s.y <= 0.0 {
        pressure[i] = 0.0;
        return;
    }
    let next = (s.x - coef[i].w) / s.y;
    pressure[i] = mix(pressure[i], next, P.time.z);
}

@compute @workgroup_size(4, 4, 4)
fn cs_pressure_red(@builtin(global_invocation_id) gid: vec3<u32>) {
    relax(gid, 0u);
}

@compute @workgroup_size(4, 4, 4)
fn cs_pressure_black(@builtin(global_invocation_id) gid: vec3<u32>) {
    relax(gid, 1u);
}

@compute @workgroup_size(4, 4, 4)
fn cs_project(@builtin(global_invocation_id) gid: vec3<u32>) {
    if any(gid >= P.dims.xyz) {
        return;
    }
    let c = vec3<i32>(gid);
    let i = cell_index(c);
    var u = vel(c);
    // De β × aire / distance à β / distance.
    let w = widths(c);
    let beta = coef[i].xyz * w / (w.x * w.y * w.z);
    for (var a = 0; a < 3; a++) {
        var o = vec3<i32>(0);
        o[a] = 1;
        if inside(c - o) {
            u[a] -= beta[a] * (pressure[i] - pressure[cell_index(c - o)]);
        }
        if is_solid(c - o) || is_solid(c) {
            u[a] = 0.0;
        }
    }
    coef[i].w = density_of(scal(c));
    // w : puissance rayonnée par la flamme (kW/m³), pour l'affichage.
    textureStore(vel_out, c, vec4<f32>(u, cells[i].z * RADIATIVE_FRACTION * 0.001));
}

// Composante `a` de la vitesse au point `p`, moyenne pondérée par la masse : un gaz léger et
// rapide qui se mélange à de l'air lourd et calme ralentit (la quantité de mouvement est
// gardée, pas la vitesse). `hat` : lit la première estimation au lieu du départ.
fn face_blend(p: vec3<f32>, a: i32, hat: bool) -> f32 {
    var shift = vec3<f32>(0.5);
    shift[a] = 0.0;
    let q = index_of(p) - shift;
    let base = vec3<i32>(floor(q));
    let f = fract(q);
    let last = vec3<i32>(P.dims.xyz) - 1;
    var step = vec3<i32>(0);
    step[a] = 1;
    var sum = 0.0;
    var total = 0.0;
    for (var k = 0; k < 8; k++) {
        let o = vec3<i32>(k & 1, (k >> 1) & 1, (k >> 2) & 1);
        let c = clamp(base + o, vec3<i32>(0), last);
        let w = select(1.0 - f, f, o == vec3<i32>(1));
        var v = 0.0;
        // Masse de part et d'autre de la face.
        var mass = w.x * w.y * w.z;
        if hat {
            let found = textureLoad(vel_aux, c, 0);
            v = found[a];
            mass *= found.w + textureLoad(vel_aux, max(c - step, vec3<i32>(0)), 0).w;
        } else {
            v = vel(c)[a];
            mass *= coef[cell_index(c)].w + coef[cell_index(c - step)].w;
        }
        sum += v * mass;
        total += mass;
    }
    return sum / max(total, 1e-6);
}

// Plus petite et plus grande valeurs de la composante `a` autour du point `p`.
fn face_bounds(p: vec3<f32>, a: i32) -> vec2<f32> {
    var shift = vec3<f32>(0.5);
    shift[a] = 0.0;
    let base = vec3<i32>(floor(index_of(p) - shift));
    var found = vec2<f32>(1e9, -1e9);
    for (var k = 0; k < 8; k++) {
        let v = vel(base + vec3<i32>(k & 1, (k >> 1) & 1, (k >> 2) & 1))[a];
        found = vec2<f32>(min(found.x, v), max(found.y, v));
    }
    return found;
}

// Air sans chaleur ni fumée. Sa densité est la même partout et il glisse sans tourbillons fins :
// l'interpolation simple de la carte graphique suffit à le transporter.
fn is_plain_air(s: vec4<f32>) -> bool {
    return s.x < PLAIN_ENTHALPY && s.y < PLAIN_SOOT;
}

// Densité relative à l'air ambiant.
fn density_of(s: vec4<f32>) -> f32 {
    return T0 / (T0 + temperature_excess(s.x));
}

fn advected_velocity(p: vec3<f32>, a: i32, dt: f32) -> f32 {
    let start = departure(p, dt);
    if out_of_grid(start) {
        return wind_at(p)[a];
    }
    if is_plain_air(scalars_at(start)) {
        return velocity_at(start)[a];
    }
    return face_blend(start, a, false);
}

// Correction de MacCormack : le trajet refait à l'envers donne l'erreur de l'interpolation,
// qui sinon use les tourbillons.
fn corrected_velocity(c: vec3<i32>, a: i32, p: vec3<f32>, dt: f32) -> f32 {
    let hat = textureLoad(vel_aux, c, 0)[a];
    let start = departure(p, dt);
    let back = departure(p, -dt);
    if out_of_grid(start) || out_of_grid(back) || is_open(c) {
        return hat;
    }
    let again = face_blend(back, a, true);
    let bounds = face_bounds(start, a);
    return clamp(hat + 0.5 * (vel(c)[a] - again), bounds.x, bounds.y);
}

// La même correction dans l'air calme : un seul trajet pour toute la cellule, et l'interpolation
// de la carte graphique.
fn corrected_plain_velocity(c: vec3<i32>, middle: vec3<f32>, start: vec3<f32>) -> vec3<f32> {
    let hat = textureLoad(vel_aux, c, 0).xyz;
    let ahead = middle - start;
    if out_of_grid(start) || out_of_grid(middle + ahead) || is_open(c) {
        return hat;
    }
    let d = vec3<f32>(P.dims.xyz);
    let low = index_of(place_of(vec3<f32>(c)) + ahead) + vec3<f32>(0.5);
    let q = index_of(middle + ahead);
    let again = vec3<f32>(
        textureSampleLevel(vel_aux, linear_clamp, vec3<f32>(low.x, q.yz) / d, 0.0).x,
        textureSampleLevel(vel_aux, linear_clamp, vec3<f32>(q.x, low.y, q.z) / d, 0.0).y,
        textureSampleLevel(vel_aux, linear_clamp, vec3<f32>(q.xy, low.z) / d, 0.0).z,
    );
    let base = vec3<i32>(floor(index_of(start) - 0.25));
    var lo = vec3<f32>(1e9);
    var hi = vec3<f32>(-1e9);
    for (var k = 0; k < 8; k++) {
        let v = vel(base + vec3<i32>(k & 1, (k >> 1) & 1, (k >> 2) & 1));
        lo = min(lo, v);
        hi = max(hi, v);
    }
    return clamp(hat + 0.5 * (vel(c) - again), lo, hi);
}

fn scalars_at(p: vec3<f32>) -> vec4<f32> {
    return textureSampleLevel(scal_in, linear_clamp, index_of(p) / vec3<f32>(P.dims.xyz), 0.0);
}

// --- Bilan de masse ---------------------------------------------------------------------
//
// Le transport par remontée des trajectoires ne conserve pas exactement la masse quand la
// densité varie d'un facteur six. Les sommes avant et après le transport donnent l'écart ;
// le pas suivant le retire. Sommes entières : le résultat ne dépend pas de l'ordre des
// cellules.

// Part d'une cellule qui sort de la grille pendant le pas : gaz soufflé vers le bord ouvert.
fn leaving(c: vec3<i32>) -> f32 {
    var out = 0.0;
    let u = vel(c);
    let w = widths(c);
    for (var a = 0; a < 3; a++) {
        var o = vec3<i32>(0);
        o[a] = 1;
        if is_open(c + o) {
            out += max(vel(c + o)[a], 0.0) / w[a];
        }
        if is_open(c - o) {
            out += max(-u[a], 0.0) / w[a];
        }
    }
    return min(out * P.time.x, 1.0);
}

fn total_of(gid: vec3<u32>, before: bool) -> vec4<f32> {
    let c = vec3<i32>(gid);
    if any(gid >= P.dims.xyz) || is_solid(c) || is_open(c) {
        return vec4<f32>(0.0);
    }
    let s = scal(c);
    let w = widths(c);
    var kept = 1.0;
    if before {
        // Masse d'avant la dilatation de ce pas : le transport pousse l'excédent à côté.
        kept = (1.0 - leaving(c)) * (1.0 + cells[cell_index(c)].y * P.time.x);
    }
    return s * (RHO0 * T0 / (T0 + temperature_excess(s.x))) * w.x * w.y * w.z * kept * P.units;
}

// Quantité de mouvement verticale (entière) du gaz qui monte : elle aussi s'use quand on remonte
// les trajectoires, et le panache ralentirait trop vite.
fn rise_of(gid: vec3<u32>, before: bool) -> f32 {
    let c = vec3<i32>(gid);
    if any(gid >= P.dims.xyz) || is_solid(c) || is_open(c) {
        return 0.0;
    }
    let up = max(vel(c).y, 0.0);
    let w = widths(c);
    let below = T0 + temperature_excess(scal(c - vec3<i32>(0, 1, 0)).x);
    let density = 0.5 * RHO0 * T0 * (1.0 / below + 1.0 / (T0 + temperature_excess(scal(c).x)));
    var kept = 1.0;
    if before {
        kept = (1.0 - leaving(c)) * (1.0 + cells[cell_index(c)].y * P.time.x);
    }
    return up * density * w.x * w.y * w.z * kept;
}

var<workgroup> w_rise: array<f32, 64>;
var<workgroup> w_total: array<vec4<f32>, 64>;

fn add_total(group: vec3<u32>, lane: u32, slot: u32) {
    let at = vec3<u32>(lane % 4u, (lane / 4u) % 4u, lane / 16u);
    w_total[lane] = total_of(group * 4u + at, slot == 0u);
    w_rise[lane] = rise_of(group * 4u + at, slot == 0u);
    let place = group * 4u + at;
    if slot != 0u && all(place < P.dims.xyz) {
        let spin = curl(vec3<i32>(place));
        coef[cell_index(vec3<i32>(place))] = vec4<f32>(spin, length(spin));
    }
    workgroupBarrier();
    if lane == 0u {
        var sum = vec4<f32>(0.0);
        var rise = 0.0;
        for (var i = 0u; i < 64u; i++) {
            sum += w_total[i];
            rise += w_rise[i];
        }
        atomicAdd(&totals[12u + slot / 4u], u32(rise * P.past.lo.w + 0.5));
        for (var k = 0u; k < 4u; k++) {
            atomicAdd(&totals[slot + k], u32(sum[k] + 0.5));
        }
    }
}

@compute @workgroup_size(64)
fn cs_total_before(@builtin(workgroup_id) group: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    add_total(group, lane, 0u);
}

@compute @workgroup_size(64)
fn cs_total_after(@builtin(workgroup_id) group: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    add_total(group, lane, 4u);
}

// Facteurs du pas suivant.
@compute @workgroup_size(1)
fn cs_total_ratio() {
    for (var k = 0u; k < 4u; k++) {
        let before = f32(atomicExchange(&totals[k], 0u));
        let after = f32(atomicExchange(&totals[4u + k], 0u));
        atomicStore(&totals[8u + k], bitcast<u32>(clamp(before / max(after, 1.0), 0.3, 1.5)));
    }
    let before = f32(atomicExchange(&totals[12], 0u));
    let after = f32(atomicExchange(&totals[13], 0u));
    atomicStore(&totals[14], bitcast<u32>(clamp(before / max(after, 1.0), 0.95, 1.05)));
}

// Mélange de gaz au point `p` : moyenne pondérée par la masse. Un gaz brûlant est six fois
// plus léger que l'air ; une moyenne simple créerait du combustible et de la chaleur.
// `hat` : lit la première estimation au lieu du départ.
fn blend_at(p: vec3<f32>, hat: bool) -> vec4<f32> {
    let q = index_of(p) - 0.5;
    let base = vec3<i32>(floor(q));
    let f = fract(q);
    let last = vec3<i32>(P.dims.xyz) - 1;
    var sum = vec4<f32>(0.0);
    var total = 0.0;
    for (var k = 0; k < 8; k++) {
        let o = vec3<i32>(k & 1, (k >> 1) & 1, (k >> 2) & 1);
        let c = clamp(base + o, vec3<i32>(0), last);
        let w = select(1.0 - f, f, o == vec3<i32>(1));
        var v = vec4<f32>(0.0);
        var mass = w.x * w.y * w.z;
        if hat {
            v = textureLoad(scal_aux, c, 0);
            mass *= textureLoad(vel_aux, c, 0).w;
        } else {
            v = scal(c);
            mass *= coef[cell_index(c)].w;
        }
        sum += v * mass;
        total += mass;
    }
    return sum / max(total, 1e-6);
}

// `s`, ramené entre les valeurs du gaz autour du point `p`.
fn bounded(s: vec4<f32>, p: vec3<f32>) -> vec4<f32> {
    let base = vec3<i32>(floor(index_of(p) - 0.5));
    var lo = vec4<f32>(1e9);
    var hi = vec4<f32>(-1e9);
    for (var k = 0; k < 8; k++) {
        let v = scal(base + vec3<i32>(k & 1, (k >> 1) & 1, (k >> 2) & 1));
        lo = min(lo, v);
        hi = max(hi, v);
    }
    return clamp(s, lo, hi);
}

// Rien que de l'air au départ, ici et à deux cellules à la ronde : le bord d'une flamme, où
// naissent ses battements, garde le calcul complet.
fn is_calm(c: vec3<i32>) -> bool {
    var most = scal(c);
    for (var a = 0; a < 6; a++) {
        var o = vec3<i32>(0);
        o[a / 2] = select(-2, 2, (a & 1) == 1);
        most = max(most, scal(c + o));
    }
    return is_plain_air(most);
}

// Vitesse transportée, et première estimation des scalaires.
@compute @workgroup_size(4, 4, 4)
fn cs_advect(@builtin(global_invocation_id) gid: vec3<u32>) {
    if any(gid >= P.dims.xyz) {
        return;
    }
    let c = vec3<i32>(gid);
    let dt = P.time.x;
    let corner = place_of(vec3<f32>(gid));
    let middle = place_of(vec3<f32>(gid) + 0.5);
    let fx = vec3<f32>(corner.x, middle.yz);
    let fy = vec3<f32>(middle.x, corner.y, middle.z);
    let fz = vec3<f32>(middle.xy, corner.z);
    let departed = departure(middle, dt);
    var s = vec4<f32>(0.0);
    var u = vec3<f32>(0.0);
    if !out_of_grid(departed) {
        s = scalars_at(departed);
    }
    if !out_of_grid(departed) && is_plain_air(s) && is_calm(c) {
        // L'air calme fait le même trajet sur toute la cellule.
        let back = departed - middle;
        u = vec3<f32>(velocity_at(fx + back).x, velocity_at(fy + back).y, velocity_at(fz + back).z);
    } else {
        u = vec3<f32>(
            advected_velocity(fx, 0, dt),
            advected_velocity(fy, 1, dt),
            advected_velocity(fz, 2, dt),
        );
        if !out_of_grid(departed) {
            s = blend_at(departed, false);
        }
    }
    if is_open(c) {
        s = vec4<f32>(0.0);
    }
    textureStore(scal_out, c, s);
    // w : densité, pour la correction qui suit.
    textureStore(vel_out, c, vec4<f32>(u, density_of(s)));
}

// Correction de MacCormack, bornée par les valeurs du point de départ.
@compute @workgroup_size(4, 4, 4)
fn cs_correct(@builtin(global_invocation_id) gid: vec3<u32>) {
    if any(gid >= P.dims.xyz) {
        return;
    }
    let c = vec3<i32>(gid);
    let dt = P.time.x;
    let hat = textureLoad(scal_aux, c, 0);
    let p = place_of(vec3<f32>(gid) + 0.5);
    let departed = departure(p, dt);
    if is_plain_air(hat) && is_calm(c) {
        textureStore(scal_out, c, hat);
        textureStore(vel_out, c, vec4<f32>(corrected_plain_velocity(c, p, departed), 0.0));
        return;
    }
    let to = departure(p, -dt);
    var s = hat;
    if !out_of_grid(departed) && !out_of_grid(to) && !is_open(c) {
        s = bounded(hat + 0.5 * (scal(c) - blend_at(to, true)), departed);
    }
    textureStore(scal_out, c, max(s, vec4<f32>(0.0)));
    let corner = place_of(vec3<f32>(gid));
    let u = vec3<f32>(
        corrected_velocity(c, 0, vec3<f32>(corner.x, p.yz), dt),
        corrected_velocity(c, 1, vec3<f32>(p.x, corner.y, p.z), dt),
        corrected_velocity(c, 2, vec3<f32>(p.xy, corner.z), dt),
    );
    textureStore(vel_out, c, vec4<f32>(u, 0.0));
}

// --- Mesures et lumière ----------------------------------------------------------------

fn emission_of(m: Medium, flame: f32) -> vec3<f32> {
    return m.extinction * (vec3<f32>(1.0) - m.albedo) * black_body(m.temperature) * P.look.w
        + flame_emission(flame);
}

fn extinction_at(p: vec3<f32>) -> f32 {
    if out_of_grid(p) {
        return 0.0;
    }
    return medium(scalars_at(p), P.look.rgb).extinction;
}

// Épaisseur optique vers `dir` sur `reach` mètres : pas qui s'allongent.
fn optical_depth(p: vec3<f32>, dir: vec3<f32>, reach: f32, steps: i32) -> f32 {
    var tau = 0.0;
    let n = f32(steps);
    var previous = 0.0;
    for (var i = 1; i <= steps; i++) {
        let f = f32(i) / n;
        let t = reach * f * f;
        tau += extinction_at(p + dir * 0.5 * (t + previous)) * (t - previous);
        previous = t;
    }
    return tau;
}

const LANES: u32 = 64u;
var<workgroup> w_center: array<vec4<f32>, 64>;
var<workgroup> w_emission: array<vec4<f32>, 64>;
var<workgroup> w_escaped: array<vec4<f32>, 64>;
var<workgroup> w_power: array<vec4<f32>, 64>;
var<workgroup> w_peak: array<vec4<f32>, 64>;

@compute @workgroup_size(64)
fn cs_reduce(
    @builtin(workgroup_id) group: vec3<u32>,
    @builtin(local_invocation_index) lane: u32,
) {
    let size = grid_size();
    let reach = max(size.x, max(size.y, size.z)) * 0.5;
    let lo = group * P.dims.xyz / CLUSTERS;
    let hi = (group + 1u) * P.dims.xyz / CLUSTERS;
    let span = hi - lo;
    let count = span.x * span.y * span.z;
    var center = vec4<f32>(0.0);
    var emission = vec4<f32>(0.0);
    var escaped = vec4<f32>(0.0);
    var power = vec4<f32>(0.0);
    var peak = vec4<f32>(0.0);
    for (var k = lane; k < count; k += LANES) {
        let c = vec3<i32>(lo + vec3<u32>(k % span.x, (k / span.x) % span.y, k / (span.x * span.y)));
        if is_solid(c) {
            continue;
        }
        let i = cell_index(c);
        let s = scal(c);
        let m = medium(s, P.look.rgb);
        let p = place_of(vec3<f32>(c) + 0.5);
        let w = widths(c);
        let volume = w.x * w.y * w.z;
        let density = RHO0 * T0 / m.temperature;
        emission.w += s.y * density * volume;
        escaped.w += s.x * CP0 * density * volume;
        power.x += cells[i].z * volume;
        power.y += cells[i].w * volume;
        if m.temperature > T0 + 600.0 {
            power.w += volume;
        }
        peak = max(peak, vec4<f32>(
            select(0.0, p.y + 0.5 * w.y - P.source.y, m.temperature > T0 + 500.0),
            vel(c).y,
            m.temperature,
            0.0,
        ));
        if !is_open(c) {
            // Ce que la projection laisse : ∇·u − dilatation attendue.
            var div = 0.0;
            let u = vel(c);
            for (var a = 0; a < 3; a++) {
                var o = vec3<i32>(0);
                o[a] = 1;
                div += (vel(c + o)[a] - u[a]) / w[a];
            }
            power.z = max(power.z, abs(div - cells[i].y));
        }
        let e = emission_of(m, textureLoad(vel_in, c, 0).w) * volume;
        let l = e.r + e.g + e.b;
        if l > 0.0 {
            emission += vec4<f32>(e, 0.0);
            center += vec4<f32>(p * l, l);
            var out = 0.0;
            for (var a = 0; a < 6; a++) {
                var d = vec3<f32>(0.0);
                d[a / 2] = select(-1.0, 1.0, (a & 1) == 1);
                out += exp(-optical_depth(p, d, reach, 5));
            }
            escaped += vec4<f32>(e * out / 6.0, 0.0);
        }
    }
    w_center[lane] = center;
    w_emission[lane] = emission;
    w_escaped[lane] = escaped;
    w_power[lane] = power;
    w_peak[lane] = peak;
    workgroupBarrier();
    if lane != 0u {
        return;
    }
    for (var k = 1u; k < LANES; k++) {
        center += w_center[k];
        emission += w_emission[k];
        escaped += w_escaped[k];
        power = vec4<f32>(power.xy + w_power[k].xy, max(power.z, w_power[k].z), power.w + w_power[k].w);
        peak = max(peak, w_peak[k]);
    }
    let from_p = place_of(vec3<f32>(lo));
    let to_p = place_of(vec3<f32>(hi));
    let middle = (from_p + to_p) * 0.5;
    var place = middle;
    if center.w > 0.0 {
        place = center.xyz / center.w;
    }
    let width = to_p - from_p;
    let index = group.x + CLUSTERS.x * (group.y + CLUSTERS.y * group.z);
    // Dispersion d'un pavé plein : un douzième du carré de sa diagonale.
    clusters[index] = Cluster(vec4<f32>(place, dot(width, width) / 12.0), emission, escaped, power, peak);
}
