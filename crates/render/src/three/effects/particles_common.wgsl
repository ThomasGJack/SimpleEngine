// Particules GPU (phase 23) : simulation en compute, dessin en billboards.

struct Emitter {
    transform: mat4x4<f32>,
    // xyz : direction (repère de l'émetteur) ; w : cos(demi-ouverture du cône).
    dir_spread: vec4<f32>,
    // xyz : accélération (monde) ; w : freinage.
    gravity_drag: vec4<f32>,
    // durée de vie min, max ; vitesse min, max.
    life_speed: vec4<f32>,
    // forme (0 point, 1 boule, 2 disque), rayon, turbulence, intensité.
    shape: vec4<f32>,
    // taille début, fin ; 1 si additif.
    size: vec4<f32>,
    color_start: vec4<f32>,
    color_end: vec4<f32>,
    // premier emplacement à remplir, nombre à émettre, capacité, graine.
    spawn: vec4<u32>,
    // dt, temps.
    time: vec4<f32>,
    // xyz : vent (m/s) ; w : hauteur de l'émetteur.
    wind: vec4<f32>,
    // xyz : vent 8 m plus haut.
    wind_above: vec4<f32>,
};

struct Particle {
    // xyz : position (monde) ; w : âge.
    pos_age: vec4<f32>,
    // xyz : vitesse ; w : durée de vie (≤ 0 = morte).
    vel_life: vec4<f32>,
};

struct Camera {
    view_proj: mat4x4<f32>,
    right: vec4<f32>,
    up: vec4<f32>,
};

