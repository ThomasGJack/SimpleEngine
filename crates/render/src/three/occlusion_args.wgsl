// Phase 93 — Tamis 3 : arguments des dessins indirects (un par maillage de chaque groupe)
// à partir du nombre d'instances visibles de leur groupe.

struct Entry {
    group_index: u32,
    index_count: u32,
};

struct ArgsParams {
    entries: u32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
};

@group(0) @binding(0) var<uniform> params: ArgsParams;
@group(0) @binding(1) var<storage, read> entries: array<Entry>;
@group(0) @binding(2) var<storage, read> visible: array<u32>;
// 5 mots par entrée : index_count, instance_count, first_index, base_vertex, first_instance.
@group(0) @binding(3) var<storage, read_write> args: array<u32>;

@compute @workgroup_size(64)
fn write_args(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if (i >= params.entries) {
        return;
    }
    let e = entries[i];
    args[i * 5u] = e.index_count;
    args[i * 5u + 1u] = visible[e.group_index];
    args[i * 5u + 2u] = 0u;
    args[i * 5u + 3u] = 0u;
    args[i * 5u + 4u] = 0u;
}
