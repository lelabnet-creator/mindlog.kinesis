// The finish of the blur (REN-1): the same as Hyprland
// (src/render/shaders/glsl/blurFinish.glsl) — a grain of noise, and the
// brightness under one (the one above one already went at the prepare).
//_DEFINES_

precision highp float;

varying vec2 v_coords;
uniform sampler2D tex;
uniform float alpha;
uniform float bruit;
uniform float luminosite;

float hash(vec2 p) {
    vec3 p3 = fract(vec3(p.xyx) * 1689.1984);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

void main() {
    vec4 couleur = texture2D(tex, v_coords);
    float multiplicateur = min(1.0, luminosite);
    couleur.rgb += (hash(v_coords) - 0.5) * bruit * couleur.a;
    couleur.rgb *= multiplicateur;
    gl_FragColor = couleur * alpha;
}
