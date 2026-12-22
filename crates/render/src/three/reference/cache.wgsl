// Phase 151 — cache de lumière : fin de l'image. Ajoute à chaque case d'une tranche de la table la
// lumière que les chemins y ont déposée depuis son dernier tour (`trace.wgsl`, `CACHE_*`), et
// libère les cases abandonnées.

struct Info {
    // Part de l'ancienne moyenne gardée à chaque tour ; tours sans dépôt avant d'oublier.
    keep: f32,
    max_age: u32,
    // Première case de la tranche rangée à cette image.
    first: u32,
    pad: u32,
};

@group(0) @binding(0) var<uniform> info: Info;
@group(0) @binding(1) var<storage, read_write> cache: array<u32>;

const CACHE_WORDS: u32 = 10u;
const CACHE_SCALE: f32 = 4096.0;

@compute @workgroup_size(64)
fn cs_resolve(@builtin(global_invocation_id) id: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let at = (info.first + id.x + id.y * groups.x * 64u) * CACHE_WORDS;
    if at >= arrayLength(&cache) || cache[at] == 0u {
        return;
    }
    let added = cache[at + 4u];
    if added == 0u {
        cache[at + 9u] += 1u;
        if cache[at + 9u] > info.max_age {
            for (var k = 0u; k < CACHE_WORDS; k++) {
                cache[at + k] = 0u;
            }
        }
        return;
    }
    let sum = vec3<f32>(f32(cache[at + 1u]), f32(cache[at + 2u]), f32(cache[at + 3u])) / CACHE_SCALE;
    let old = vec3<f32>(bitcast<f32>(cache[at + 5u]), bitcast<f32>(cache[at + 6u]), bitcast<f32>(cache[at + 7u]));
    let kept = bitcast<f32>(cache[at + 8u]) * info.keep;
    let total = kept + f32(added);
    let mean = (old * kept + sum) / total;
    cache[at + 1u] = 0u;
    cache[at + 2u] = 0u;
    cache[at + 3u] = 0u;
    cache[at + 4u] = 0u;
    cache[at + 5u] = bitcast<u32>(mean.x);
    cache[at + 6u] = bitcast<u32>(mean.y);
    cache[at + 7u] = bitcast<u32>(mean.z);
    cache[at + 8u] = bitcast<u32>(total);
    cache[at + 9u] = 0u;
}
