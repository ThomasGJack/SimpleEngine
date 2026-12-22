// Phase 123 — lumière des corps noirs et des flammes. Lit `P` et `planck`, déclarés par
// l'appelant.

fn black_body(t: f32) -> vec3<f32> {
    if t <= PLANCK_MIN {
        return vec3<f32>(0.0);
    }
    let x = clamp((t - PLANCK_MIN) / PLANCK_STEP, 0.0, PLANCK_LAST);
    let i = u32(x);
    return mix(planck[i].rgb, planck[i + 1u].rgb, fract(x));
}

// Lumière émise par une flamme (luminance par mètre) qui rayonne `power` kW/m³. Une flamme
// est plus fine qu'une cellule : sa suie n'est pas à la température moyenne de la cellule,
// mais à celle mesurée dans les vraies flammes, d'autant plus basse qu'elle fume (1 800 K
// pour une bougie, 1 400 K pour un feu de pétrole). La puissance, elle, vient de la
// combustion calculée : L = q / 4π · B(T) / (σ T⁴ / π).
fn flame_emission(power: f32) -> vec3<f32> {
    if power <= 0.0 {
        return vec3<f32>(0.0);
    }
    let t = mix(1800.0, 1400.0, saturate(P.fuel.z / 0.1));
    let t2 = t * t;
    return black_body(t) * power * 1000.0 / (4.0 * 5.670e-8 * t2 * t2) * P.look.w;
}
