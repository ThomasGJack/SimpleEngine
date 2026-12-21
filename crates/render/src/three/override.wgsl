// Matériau d'instance (phase 23, composant Material3d). Indice 0 = aucun.
struct Override {
    base_color: vec4<f32>,
    // rgb : émission ; w : modèle d'éclairage (0 standard, 1 subsurface, 2 tissu,
    // 3 cheveux, 4 verre, 5 sans éclairage).
    emissive: vec4<f32>,
    // metallic, roughness, opacité, ior.
    params: vec4<f32>,
    // rgb : couleur diffusée / du reflet ; w : force.
    sss: vec4<f32>,
    // rgb : couleur du motif ; w : part du motif.
    pattern: vec4<f32>,
    // x : motif ; y : répétitions par mètre ; z : 1 si toon ; w : contour (m).
    info: vec4<f32>,
    // rgb : couleur du contour.
    outline: vec4<f32>,
};
