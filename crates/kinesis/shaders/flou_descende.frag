// The way down of the blur (REN-1): the second half of the dual Kawase of
// Hyprland (src/render/shaders/glsl/blur2.glsl). Each pass reads half as
// large a zone with twelve samples, and brings back what the passes of the
// way up had shrunk.
//_DEFINES_

precision highp float;

varying vec2 v_coords;
uniform sampler2D tex;
uniform float alpha;
uniform float rayon;      // the size of the blur, in pixels
uniform vec2 demi_pixel;  // half a pixel of the view, in texture steps

void main() {
    vec2 uv = v_coords / 2.0;
    vec4 somme = texture2D(tex, uv + vec2(-demi_pixel.x * 2.0, 0.0) * rayon);
    somme += texture2D(tex, uv + vec2(-demi_pixel.x, demi_pixel.y) * rayon) * 2.0;
    somme += texture2D(tex, uv + vec2(0.0, demi_pixel.y * 2.0) * rayon);
    somme += texture2D(tex, uv + vec2(demi_pixel.x, demi_pixel.y) * rayon) * 2.0;
    somme += texture2D(tex, uv + vec2(demi_pixel.x * 2.0, 0.0) * rayon);
    somme += texture2D(tex, uv + vec2(demi_pixel.x, -demi_pixel.y) * rayon) * 2.0;
    somme += texture2D(tex, uv + vec2(0.0, -demi_pixel.y * 2.0) * rayon);
    somme += texture2D(tex, uv + vec2(-demi_pixel.x, -demi_pixel.y) * rayon) * 2.0;
    gl_FragColor = somme / 12.0 * alpha;
}
