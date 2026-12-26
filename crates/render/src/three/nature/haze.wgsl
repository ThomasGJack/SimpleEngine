// Air et brume entre l'œil et le décor : l'image (post.wgsl) et ce qu'un lac reflète (liquid.wgsl).

// L'air entre l'œil et le décor : la lumière qu'il ajoute (rgb) et la part du décor qu'il cache.
struct Air {
    light: vec3<f32>,
    hidden: f32,
};

// Longueur d'air traversée, ramenée à la densité du sol : la densité baisse de 1/e tous les
// `scale` mètres. `high` : hauteur de l'œil ; `rise` : montée jusqu'au point, à `reach` mètres.
fn dense_length(high: f32, rise: f32, reach: f32, scale: f32) -> f32 {
    let at_eye = exp(-max(high, 0.0) / scale);
    if abs(rise) < 0.01 * scale {
        return reach * at_eye;
    }
    // Vers le bas, la différence et la montée sont toutes deux négatives.
    return reach * max((at_eye - exp(-max(high + rise, 0.0) / scale)) * scale / rise, 0.0);
}

// Deux airs mêlés, comme dans le ciel (`atmosphere`) : les molécules, qui bleuissent les
// montagnes à quelques kilomètres, et la brume, blanche et près du sol. Chacun rend la lumière
// du ciel de tous les côtés et celle du soleil selon sa fonction de phase. L'intégrale le long
// du regard est exacte : ni pas, ni grain.
fn air_between(high: f32, rise: f32, reach: f32, rd: vec3<f32>) -> Air {
    let here = 1.0 - nature.origin.w;
    // `params.y` vaut 0,0004 par temps clair : on y voit alors à 40 km (3,9 / 0,0001), comme
    // en montagne ; une vraie brume ou une averse garde toute sa densité.
    let thick = nature.params.y * mix(0.25, 1.0, smoothstep(0.0006, 0.003, nature.params.y));
    let air_tau = BETA_R * here * dense_length(high, rise, reach, H_R);
    let mist_scale = mix(H_M, nature.fog_color.w, smoothstep(0.0006, 0.003, nature.params.y));
    let mist_tau = thick * dense_length(high, rise, reach, mist_scale);
    let tau = air_tau + vec3<f32>(mist_tau);
    let mu = dot(rd, nature.sun.xyz);
    let sun = nature.sun_color.rgb * nature.sun_color.w;
    // Lumière du ciel : la force de l'horizon, la couleur de la voûte entière. L'horizon seul,
    // vu à travers des centaines de kilomètres d'air, jaunirait un décor à deux kilomètres.
    let weights = vec3<f32>(0.2126, 0.7152, 0.0722);
    let dome = max(nature.ambient.rgb, vec3<f32>(1e-5));
    let sky = dome * dot(nature.fog_color.rgb, weights) / dot(dome, weights);
    let from_air = sky + sun * (3.0 / (16.0 * PI) * (1.0 + mu * mu));
    let g = 0.6;
    let phase = 3.0 / (8.0 * PI) * (1.0 - g * g) * (1.0 + mu * mu)
        / ((2.0 + g * g) * pow(1.0 + g * g - 2.0 * g * mu, 1.5));
    let from_mist = sky * 0.8 + sun * phase;
    let source = (from_air * air_tau + from_mist * mist_tau) / max(tau, vec3<f32>(1e-9));
    let seen = exp(-tau);
    return Air(source * (1.0 - seen), clamp(1.0 - dot(seen, vec3<f32>(1.0 / 3.0)), 0.0, 1.0));
}
