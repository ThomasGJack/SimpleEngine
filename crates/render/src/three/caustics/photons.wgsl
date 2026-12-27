// Phase 212 — caustiques : photons lancés depuis le soleil et les lampes vers les seules surfaces qui
// concentrent la lumière (verre fermé, eau, métal poli courbe). Chacun suit Snell et Fresnel de face
// en face, avec sa longueur d'onde, puis dépose son énergie sur la première surface mate. La même passe
// sert l'image de référence (photons rangés dans le monde, grille déplacée et resserrée à chaque
// lancer : l'erreur tend vers 0) et le temps réel (rangés par pixel de l'écran).

@group(1) @binding(1) var<storage, read_write> photons: array<atomic<u32>>;

// Le lancer ne relit pas ce qu'il dépose.
fn photon_light(p: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(0.0);
}
fn grid_is_bound() -> bool {
    return true;
}

const PHOTON_STEPS: u32 = 24u;
// Photons qui partent du même point, un par bande de couleurs : leur somme est blanche tant que rien
// ne les sépare.
const BANDS: u32 = 4u;
// Longueur d'onde (µm) des indices donnés pour une lumière blanche.
const WHITE_WAVE: f32 = 0.5876;

fn round_random(x: vec3<f32>) -> vec3<i32> {
    return vec3<i32>(floor(x + vec3<f32>(rand(), rand(), rand())));
}

fn photon_add(at: u32, light: vec3<f32>) {
    let v = bitcast<vec3<u32>>(round_random(clamp(light * caustics.grid.y, vec3<f32>(-1e8), vec3<f32>(1e8))));
    atomicAdd(&photons[at], v.x);
    atomicAdd(&photons[at + 1u], v.y);
    atomicAdd(&photons[at + 2u], v.z);
}

fn deposit_world(p: vec3<f32>, n: vec3<f32>, flux: vec3<f32>) {
    let spot = spot_of(p, n);
    let key = spot_key(spot.cell, spot.face);
    for (var i = 0u; i < CELL_TRIES; i++) {
        let at = ((key.x + i) & caustics.counts.w) * CELL_WORDS;
        let old = atomicCompareExchangeWeak(&photons[at], 0u, key.y);
        // L'échange peut échouer sans raison : la case est alors encore vide.
        if old.exchanged || old.old_value == key.y {
            photon_add(at + 1u, flux / (caustics.grid.x * caustics.grid.x));
            return;
        }
        if old.old_value == 0u {
            i -= 1u;
        }
    }
}

// `light` : ce que la surface renvoie vers l'œil, par unité d'aire.
fn deposit_screen(p: vec3<f32>, n: vec3<f32>, light: vec3<f32>) {
    let clip = caustics.view_proj * vec4<f32>(p, 1.0);
    if clip.w <= 0.0 {
        return;
    }
    let ndc = clip.xy / clip.w;
    if any(abs(ndc) >= vec2<f32>(1.0)) {
        return;
    }
    let size = vec2<f32>(caustics.screen.xy);
    let pixel = vec2<u32>((ndc * vec2<f32>(0.5, -0.5) + 0.5) * size);
    let depth = textureLoad(seen_depth, vec2<i32>(pixel), 0).r;
    let away = p - caustics.camera.xyz;
    let dist = length(away);
    let toward = -away / dist;
    let facing = dot(n, toward);
    if depth >= 1.0 || facing <= 0.02 {
        return;
    }
    // Même surface que celle du pixel, à la pente près.
    let uv = (vec2<f32>(pixel) + 0.5) / size;
    let far = caustics.inv_view_proj * vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, depth, 1.0);
    let gap = abs(dot(far.xyz / far.w - p, n));
    let width = dist * caustics.grid.w * 2.0;
    if gap > 2.0 * width + 0.002 * dist + 0.002 {
        return;
    }
    // Aire de la surface vue par ce pixel : son angle solide, au carré de la distance, selon la pente.
    // Au bord de l'image, un pixel plat couvre un angle plus petit (cos³).
    let forward = caustics.view_proj[0].w * away.x + caustics.view_proj[1].w * away.y + caustics.view_proj[2].w * away.z;
    let ahead = clamp(forward / dist, 0.05, 1.0);
    let area = width * width * ahead * ahead * ahead / facing;
    photon_add((pixel.y * caustics.screen.x + pixel.x) * 3u, light / area);
}

// Suite R2 (Roberts 2018) : des photons bien répartis, décalés à chaque lancer.
fn spaced(i: u32, salt: u32) -> vec2<f32> {
    let start = vec2<f32>(vec2<u32>(hash_u(salt), hash_u(salt + 77u)) >> vec2<u32>(8u)) / 16777216.0;
    // En entiers : un grand numéro perdrait sa partie décimale.
    let step = vec2<u32>(i * 3242174889u, i * 2447445414u);
    return fract(start + vec2<f32>(step >> vec2<u32>(8u)) / 16777216.0);
}

fn job_of(photon: u32) -> u32 {
    var low = 0u;
    var high = caustics.counts.x;
    while low + 1u < high {
        let middle = (low + high) / 2u;
        if caustics.jobs[middle].first <= photon {
            low = middle;
        } else {
            high = middle;
        }
    }
    return low;
}


// Direction et force de la lumière `light` en `p` : éclairement d'une surface tournée vers elle. `at` :
// place sur la source.
struct Lit {
    dir: vec3<f32>,
    dist: f32,
    power: vec3<f32>,
};

fn sun_direction() -> vec3<f32> {
    let cos_t = 1.0 - rand() * (1.0 - params.sun_dir.w);
    let sin_t = sqrt(max(1.0 - cos_t * cos_t, 0.0));
    let phi = 2.0 * PI * rand();
    return normalize(basis(params.sun_dir.xyz) * vec3<f32>(sin_t * cos(phi), sin_t * sin(phi), cos_t));
}

fn lamp_point(k: u32, toward: vec3<f32>) -> vec3<f32> {
    let center = lights[k * 2u].xyz;
    let shape = u32(lights[k * 2u + 1u].w + 0.5);
    if shape == 0u {
        return center;
    }
    let lamp = lamp_shape(shape);
    if lamp.kind < LAMP_PANEL {
        return center;
    }
    return lamp_surface_point(lamp, center, toward - center, vec2<f32>(rand(), rand()));
}

// Intensité de la lampe `k` dans la direction `dir`.
fn lamp_power(k: u32, dir: vec3<f32>) -> vec3<f32> {
    let shape = u32(lights[k * 2u + 1u].w + 0.5);
    if shape == 0u {
        return lights[k * 2u + 1u].rgb;
    }
    return lights[k * 2u + 1u].rgb * lamp_beam(lamp_shape(shape), dir);
}

fn light_at(light: u32, p: vec3<f32>) -> Lit {
    if light == 0u {
        return Lit(sun_direction(), FAR, params.sun_color.rgb);
    }
    let from_lamp = p - lamp_point(light - 1u, p);
    let dist = max(length(from_lamp), 1e-3);
    let dir = from_lamp / dist;
    return Lit(dir, dist, lamp_power(light - 1u, dir) / (dist * dist));
}

// Départ d'une surface, au plus près : le bord d'une loupe est plus mince que le recul de `leave`, un
// photon y sauterait la face de sortie.
fn leave_near(p: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let size = max(abs(p.x), max(abs(p.y), abs(p.z)));
    return p + n * (1e-5 + size * 1e-6);
}

@compute @workgroup_size(64)
fn cs_photons(@builtin(global_invocation_id) id: vec3<u32>) {
    let index = id.x;
    if index >= caustics.counts.z || caustics.counts.x == 0u {
        return;
    }
    let job = caustics.jobs[job_of(index)];
    let rank = index - job.first;
    let launch = hash_u(caustics.screen.z + hash_u(job.aim ^ (job.light * 0x9e3779b9u)));
    // L'eau sépare les couleurs de moins d'un centimètre au fond d'une piscine, moins que le lissage à
    // l'écran : chaque photon y part alors seul et blanc, et le fond en reçoit quatre fois plus.
    let white = job.aim >= JOB_WATER && caustics.grid.z > 0.5;
    let bands = select(BANDS, 1u, white);
    // Les photons d'un même point partagent tout, sauf leur couleur.
    seed = hash_u(rank / bands + launch);
    let u = spaced(rank / bands, launch);
    let part = 1.0 / f32(max(job.count, 1u));
    let wave = select(wave_of((f32(rank % BANDS) + rand()) / f32(BANDS)), WHITE_WAVE, white);
    photon_bit = select(512u, 256u, job.light == 0u);

    var origin: vec3<f32>;
    var dir: vec3<f32>;
    var flux: vec3<f32>;
    var bounces = 0u;
    if job.aim >= JOB_WATER {
        let w = caustics.waters[job.aim - JOB_WATER];
        let half = w.size.xz * 0.5;
        let lo = max(w.center.xz - half, caustics.window.xy - caustics.window.z);
        let hi = min(w.center.xz + half, caustics.window.xy + caustics.window.z);
        let at = mix(lo, hi, u);
        let face = water_face(w, at);
        let p = vec3<f32>(at.x, face.height, at.y);
        let lit = light_at(job.light, p);
        let under = lit.dir.y > 0.0;
        let n = select(face.normal, -face.normal, under);
        let falls = -dot(lit.dir, n);
        if falls <= 0.0 || any(hi <= lo) {
            return;
        }
        // Flux d'un morceau de surface penchée, d'aire 1 / n.y vu du dessus.
        flux = lit.power * (falls / max(abs(n.y), 0.1) * (hi.x - lo.x) * (hi.y - lo.y) * part * water_share(w, at));
        flux *= source_reaches(p + n * 2e-3, -lit.dir, lit.dist);
        if under {
            flux *= exp(-w.sigma.rgb * lit.dist);
        }
        let ior = ior_at(w.center.w, WATER_ABBE, wave);
        let eta = select(ior, 1.0 / ior, under);
        let f = fresnel_dielectric(min(falls, 1.0), eta);
        // Un photon sur huit au moins repart : reflets dansants sur les murs et les ponts.
        let back = clamp(f, 0.125, 1.0);
        if rand() < back {
            flux *= f / back;
            dir = reflect(lit.dir, n);
            origin = p + n * 2e-3;
        } else {
            flux *= (1.0 - f) / (1.0 - back);
            dir = refract(lit.dir, n, 1.0 / eta);
            origin = p - n * 2e-3;
        }
        bounces = 1u;
    } else {
        // Disque qui cache l'objet, vu de la lumière. Seul compte un photon qui touche d'abord sa cible.
        let r = sqrt(u.x) * job.radius;
        let phi = 2.0 * PI * u.y;
        var reach = FAR;
        if job.light == 0u {
            dir = sun_direction();
            let m = basis(dir);
            origin = job.center + (m[0] * cos(phi) + m[1] * sin(phi)) * r - dir * job.radius * 1.01;
            flux = params.sun_color.rgb * (PI * job.radius * job.radius * part);
        } else {
            let from_lamp = lamp_point(job.light - 1u, job.center);
            let to = job.center - from_lamp;
            let dist2 = dot(to, to);
            let sin2 = min(job.radius * job.radius / dist2, 1.0);
            // Cône qui contient l'objet, tiré selon l'angle solide.
            let whole = sin2 / (1.0 + sqrt(1.0 - sin2));
            let down = u.x * whole;
            let side = sqrt(down * (2.0 - down));
            dir = normalize(basis(to / sqrt(dist2)) * vec3<f32>(side * cos(phi), side * sin(phi), 1.0 - down));
            flux = lamp_power(job.light - 1u, dir) * (2.0 * PI * whole * part);
            reach = max(sqrt(dist2) - job.radius * 1.01, 0.0);
            origin = from_lamp + dir * reach;
        }
        let first = trace_ray(origin, dir, 2.1 * job.radius, MASK_ALL);
        if !first.found || first.instance != job.aim
            || water_meet(origin, dir, first.t).found || max(flux.r, max(flux.g, flux.b)) <= 0.0 {
            return;
        }
        let hit = origin + dir * first.t;
        flux *= source_reaches(hit - dir * 1e-3, -dir, reach + first.t);
    }
    if !white {
        flux *= wave_color(wave);
    }

    for (var step = 0u; step < PHOTON_STEPS; step++) {
        let strongest = max(abs(flux.r), max(abs(flux.g), abs(flux.b)));
        if strongest <= 0.0 {
            return;
        }
        let hit = trace_ray(origin, dir, FAR, MASK_ALL);
        let reach = select(FAR, hit.t, hit.found);
        let meet = water_meet(origin, dir, reach);
        flux *= water_kept(origin + dir * min(1e-3, meet.t * 0.5), min(meet.t, 1000.0));
        if meet.found {
            let w = caustics.waters[meet.water];
            let ior = ior_at(w.center.w, WATER_ABBE, wave);
            let eta = select(ior, 1.0 / ior, meet.inside);
            let falls = clamp(-dot(dir, meet.normal), 0.0, 1.0);
            let p = origin + dir * meet.t;
            bounces += 1u;
            if rand() < fresnel_dielectric(falls, eta) {
                dir = reflect(dir, meet.normal);
                origin = p + meet.normal * 2e-3;
            } else {
                dir = normalize(refract(dir, meet.normal, 1.0 / eta));
                origin = p - meet.normal * 2e-3;
            }
            continue;
        }
        if !hit.found {
            return;
        }
        let s = surface_point(hit.instance, hit.triangle, hit.barycentrics, dir);
        if s.shading == 5u {
            return;
        }
        if s.alpha < 1.0 && rand() >= s.alpha {
            origin = leave_near(s.position, -s.geometric);
            continue;
        }
        let v = -dir;
        var n = s.normal;
        let facing = dot(n, v);
        if facing < 1e-3 {
            n = normalize(n + v * (1e-3 - facing));
        }
        // Le plancher de rugosité sert aux reflets dessinés. Ici il étalerait la lumière de plusieurs
        // millimètres par mètre : une surface qui y est vaut parfaitement lisse.
        let alpha = select(s.roughness * s.roughness, 0.0, s.roughness <= BRDF_MIN_ROUGHNESS * 1.001);
        if is_glass(s) && rand() >= s.opacity {
            let ior = glass_ior(s.ior, wave);
            let eta = select(1.0 / ior, ior, s.front);
            let h = visible_normal(n, v, alpha, vec2<f32>(rand(), rand()));
            bounces += 1u;
            if rand() < fresnel_dielectric(clamp(dot(v, h), 0.0, 1.0), eta) {
                dir = reflect(dir, h);
                if dot(dir, s.geometric) <= 0.0 {
                    return;
                }
                origin = leave_near(s.position, s.geometric);
                continue;
            }
            var through = refract(dir, h, 1.0 / eta);
            if s.thin {
                through = refract(through, n, eta);
            }
            if dot(through, s.geometric) >= 0.0 {
                return;
            }
            dir = normalize(through);
            flux *= sqrt(s.base);
            origin = leave_near(s.position, -s.geometric);
            continue;
        }
        if is_mirror(hit.instance, s) {
            let m = brdf_view(s.base, s.metallic, s.roughness, dot(n, v));
            dir = reflect(dir, visible_normal(n, v, alpha, vec2<f32>(rand(), rand())));
            if dot(dir, s.geometric) <= 0.0 {
                return;
            }
            flux *= m.specular_albedo;
            origin = leave_near(s.position, s.geometric);
            bounces += 1u;
            continue;
        }
        if bounces == 0u {
            return;
        }
        // Un modèle Maille est dessiné sans ces rayons d'ombre : il a déjà cette lumière.
        if caustics.grid.z > 0.5 && (instances[hit.instance].mesh.w & 6u) == 4u {
            return;
        }
        if caustics.grid.z > 0.5 {
            // `liquid.wgsl` assombrit déjà le fond selon sa profondeur : elle ne compte pas deux fois.
            let around = water_around(s.position + s.geometric * 5e-3);
            if around < MOST_WATERS {
                let w = caustics.waters[around];
                if w.size.w < 0.5 {
                    if caustics.grid.z > 1.5 {
                        // « Ultra » : l'eau n'assombrit plus que le chemin jusqu'à l'œil.
                        flux /= w.center.w * w.center.w;
                    } else {
                        flux *= min(exp(w.sigma.rgb * max(w.center.y - s.position.y, 0.0)), vec3<f32>(1e3));
                    }
                }
            }
            let m = brdf_view(s.base, s.metallic, s.roughness, max(dot(n, normalize(caustics.camera.xyz - s.position)), 1e-3));
            deposit_screen(s.position, s.geometric, flux * photon_albedo(m) / PI);
        } else {
            deposit_world(s.position, s.geometric, flux);
        }
        return;
    }
}

// Part de la source qui arrive en `p`, à travers les vitres plates.
fn source_reaches(p: vec3<f32>, dir: vec3<f32>, dist: f32) -> vec3<f32> {
    if photon_bit == 256u {
        return transmittance(p, dir, FAR);
    }
    return lamp_transmittance(p, dir, dist);
}
