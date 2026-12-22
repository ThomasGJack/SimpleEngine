// Ciel de la scène rangé dans une table (direction → luminance), sans le disque du soleil, que
// la référence tire à part. Concaténé derrière `nature/common.wgsl`.

const SKY_WIDTH: u32 = 1024u;
const SKY_HEIGHT: u32 = 512u;

@group(0) @binding(1) var<storage, read_write> sky_out: array<vec4<f32>>;

@compute @workgroup_size(8, 8)
fn cs_sky(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= SKY_WIDTH || id.y >= SKY_HEIGHT {
        return;
    }
    let u = (f32(id.x) + 0.5) / f32(SKY_WIDTH);
    let v = (f32(id.y) + 0.5) / f32(SKY_HEIGHT) * 2.0 - 1.0;
    let elevation = sign(v) * v * v * 0.5 * PI;
    let azimuth = (u - 0.5) * 2.0 * PI;
    let dir = vec3<f32>(cos(elevation) * cos(azimuth), sin(elevation), cos(elevation) * sin(azimuth));
    let fog = clamp(1.0 - exp(-nature.params.y * 400.0), 0.0, 1.0);
    let color = mix(sky_without_sun(dir), nature.fog_color.rgb, fog);
    sky_out[id.y * SKY_WIDTH + id.x] = vec4<f32>(max(color, vec3<f32>(0.0)), 1.0);
}
