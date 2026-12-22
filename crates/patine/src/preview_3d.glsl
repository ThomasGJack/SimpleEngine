float mm_distance(vec3 p) { return min(mm_shape(p), p.z); }

float mm_march(vec3 from, vec3 way) {
    float d = 0.0;
    for (int i = 0; i < 60; i++) {
        float s = mm_distance(from + way * d);
        d += s;
        if (abs(s) < 0.001) break;
    }
    return d;
}

vec4 mm_preview(vec2 uv) {
    vec2 at = uv - vec2(0.5);
    vec3 p = vec3(at, 2.0 - mm_march(vec3(at, 2.0), vec3(0.0, 0.0, -1.0)));
    float e = 0.001;
    float c = mm_distance(p);
    vec3 n = normalize(vec3(mm_distance(p + vec3(e, 0.0, 0.0)) - c, mm_distance(p + vec3(0.0, e, 0.0)) - c, mm_distance(p + vec3(0.0, 0.0, e)) - c) + vec3(0.0, 0.0, 1.0e-6));
    vec3 l = normalize(vec3(-0.5, -0.7, 1.0));
    float shadow = mm_march(p + n * 0.004, l) < 2.0 ? 0.35 : 1.0;
    float light = 0.25 + 0.75 * max(dot(n, l), 0.0) * shadow;
    vec3 base = p.z < 0.002 ? vec3(0.55) : vec3(0.85, 0.87, 0.95);
    return vec4(base * light, 1.0);
}
