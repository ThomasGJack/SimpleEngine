// Motifs procéduraux (phase 23), en coordonnées du modèle. Modifie `s` en place.
fn apply_pattern(s: ptr<function, Surface>, o: Override, p: vec3<f32>) {
    let kind = u32(o.info.x + 0.5);
    let q = p * o.info.y;
    let amount = clamp(o.pattern.w, 0.0, 1.0);
    let color = o.pattern.rgb;
    switch kind {
        // Rouille : taches orangées, mates et non métalliques, piqûres sombres.
        case 1u: {
            let n = se_fbm(q);
            let fine = se_noise(q * 7.0);
            let edge = 1.0 - amount;
            let m = smoothstep(edge - 0.12, edge + 0.12, n + 0.25 * (fine - 0.5));
            let rust = mix(color * 0.6, color * 1.9, fine) * (0.75 + 0.5 * se_noise(q * 23.0));
            (*s).base_color = vec4<f32>(mix((*s).base_color.rgb, rust, m), (*s).base_color.a);
            (*s).metallic = mix((*s).metallic, 0.05, m);
            (*s).roughness = mix((*s).roughness, 0.92, m);
        }
        // Bruit doux.
        case 2u: {
            let n = se_fbm(q);
            (*s).base_color = vec4<f32>((*s).base_color.rgb * mix(1.0, 0.55 + 0.9 * n, amount), (*s).base_color.a);
        }
        // Rayures fines : bruit étiré, plus claires et plus rugueuses.
        case 3u: {
            let n = se_noise(vec3<f32>(q.x * 0.6, q.y * 40.0, q.z * 0.6));
            let m = smoothstep(0.82, 0.9, n) * amount;
            (*s).base_color = vec4<f32>(mix((*s).base_color.rgb, color, m), (*s).base_color.a);
            (*s).roughness = mix((*s).roughness, 0.8, m);
        }
        // Bandes.
        case 4u: {
            let m = step(0.5, fract(q.x + q.z * 0.0)) * amount;
            (*s).base_color = vec4<f32>(mix((*s).base_color.rgb, color, m), (*s).base_color.a);
        }
        // Damier.
        case 5u: {
            let c = floor(q.x) + floor(q.y) + floor(q.z);
            let m = step(0.5, fract(c * 0.5)) * amount;
            (*s).base_color = vec4<f32>(mix((*s).base_color.rgb, color, m), (*s).base_color.a);
        }
        // Bois : cernes autour de l'axe Y, déformés par du bruit.
        case 6u: {
            let r = length(q.xz) * 4.0 + se_fbm(q * 0.7) * 2.5;
            let ring = smoothstep(0.2, 0.8, abs(fract(r) * 2.0 - 1.0));
            (*s).base_color = vec4<f32>(mix((*s).base_color.rgb, color, ring * amount), (*s).base_color.a);
        }
        // Marbre : veines sinueuses.
        case 7u: {
            let v = abs(sin(q.x * 2.0 + se_fbm(q) * 7.0));
            let m = (1.0 - smoothstep(0.0, 0.18, v)) * amount;
            (*s).base_color = vec4<f32>(mix((*s).base_color.rgb, color, m), (*s).base_color.a);
        }
        default: {}
    }
}
