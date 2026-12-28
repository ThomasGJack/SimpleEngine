// Phase 123 — volume versé dans Vitrail (verre ou particules dans la même image) : huit
// tranches le long du rayon, chacune à sa profondeur. Suit draw.wgsl et vitrail/oit.wgsl.

const SLICES: u32 = 8u;

@fragment
fn fs_volume_oit(in: VolumeOut) -> OitOut {
    let opaque = textureLoad(oit_depth, vec2<i32>(in.clip.xy), 0).r;
    let span = ray_span(in.clip.xy, in.size, opaque);
    var out: OitOut;
    if span.far <= span.near {
        return out;
    }
    let ds = (span.far - span.near) / f32(SLICES);
    let steps = steps_over(ds, max(u32(V.eye.w) / SLICES, 2u));
    var transmit = 1.0;
    for (var k = 0u; k < SLICES; k++) {
        let a = span.near + f32(k) * ds;
        let c = march(in.clip.xy, span, a, a + ds, steps);
        if c.a < 0.002 {
            continue;
        }
        let q = V.view_proj * vec4<f32>(V.eye.xyz + span.dir * (a + 0.5 * ds), 1.0);
        let left = oit_push(in.clip.xy, c.rgb / c.a, c.a, q.z / q.w, a);
        out.accum += left.accum;
        out.reveal = vec4<f32>(1.0) - (vec4<f32>(1.0) - out.reveal) * (vec4<f32>(1.0) - left.reveal);
        transmit *= 1.0 - c.a;
        if transmit < 0.004 {
            break;
        }
    }
    return out;
}
