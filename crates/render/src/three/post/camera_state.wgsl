// Phase 210 : ce que l'appareil photo réel a réglé pour cette image, lu par les flous et la
// composition. Écrit par `camera.wgsl`, deux texels :
//   0 : lumière mesurée (EV, en deux parts : la demi-précision seule arrondit à 1/64 d'EV),
//       inverse de la distance nette (en deux parts) ;
//   1 : log2 de l'ouverture, -log2 de la pose, log2(ISO / 100), filtre gris (crans).
@group(0) @binding(11) var camera_tex: texture_2d<f32>;

fn camera_on() -> bool {
    return post.camera0.x > 0.5;
}

// Ouverture, pose et sensibilité toutes fixées : mode manuel.
fn camera_manual() -> bool {
    return post.camera1.x > 0.0 && post.camera1.y > 0.0 && post.camera1.z > 0.0;
}

// Les réglages imposés ne passent pas par la texture : ils restent exacts.
fn camera_settings() -> vec4<f32> {
    var s = textureLoad(camera_tex, vec2<i32>(1, 0), 0);
    if post.camera1.x > 0.0 { s.x = log2(post.camera1.x); }
    if post.camera1.y > 0.0 { s.y = -log2(post.camera1.y); }
    if post.camera1.z > 0.0 { s.z = log2(post.camera1.z / 100.0); }
    if camera_manual() { s.w = 0.0; }
    return s;
}

// Inverse de la distance nette (1/m).
fn camera_focus() -> f32 {
    if post.camera2.x > 0.0 {
        return 1.0 / post.camera2.x;
    }
    let s = textureLoad(camera_tex, vec2<i32>(0, 0), 0);
    return s.z + s.w;
}

// Distance de l'image derrière l'objectif rapportée à la focale : 1 à l'infini.
fn camera_extension() -> f32 {
    let near = min(camera_focus() * post.camera0.z, 0.95);
    return 1.0 / (1.0 - near);
}
