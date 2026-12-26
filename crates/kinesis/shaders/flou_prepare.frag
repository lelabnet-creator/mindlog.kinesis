// The preparation of the blur (REN-1): the same gain as Hyprland
// (src/render/shaders/glsl/blurprepare.glsl) — the contrast bends the
// colors around their middle, and the brightness above one applies here,
// the one below waits for the finish.
//_DEFINES_

precision highp float;

varying vec2 v_coords;
uniform sampler2D tex;
uniform float alpha;
uniform float contraste;
uniform float luminosite;

// The gain of Hyprland (gain.glsl).
vec3 gain(vec3 src, float k) {
    vec3 x = clamp(src, 0.0, 1.0);
    vec3 t = step(0.5, x);
    vec3 y = mix(x, 1.0 - x, t);
    vec3 a = 0.5 * pow(2.0 * y, vec3(k));
    return mix(a, 1.0 - a, t);
}

void main() {
    vec4 couleur = texture2D(tex, v_coords);
    if (couleur.a <= 0.0) {
        gl_FragColor = vec4(0.0);
        return;
    }
    if (contraste != 1.0) {
        couleur.rgb = gain(couleur.rgb / couleur.a, contraste) * couleur.a;
    }
    couleur.rgb *= max(1.0, luminosite);
    gl_FragColor = couleur * alpha;
}
