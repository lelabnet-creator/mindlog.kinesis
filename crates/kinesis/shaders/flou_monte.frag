// The way up of the blur (REN-1): the first half of the dual Kawase of
// Hyprland (src/render/shaders/glsl/blur1.glsl). Each pass reads twice as
// large a zone — the downscaling lives in the texture coordinates, the
// buffers keep the size of the view — with five samples, and the vibrancy
// boosts the colors of the blurred background.
//_DEFINES_

precision highp float;

varying vec2 v_coords;
uniform sampler2D tex;
uniform float alpha;
uniform float rayon;          // the size of the blur, in pixels
uniform vec2 demi_pixel;      // half a pixel of the view, in texture steps
uniform int passes;           // how many times the chain goes down and up
uniform float vibrance;
uniform float vibrance_sombre;

// See http://alienryderflex.com/hsp.html
const float Pr = 0.299;
const float Pg = 0.587;
const float Pb = 0.114;

// Y is "v" (brightness). X is "s" (saturation).
// See https://www.desmos.com/3d/a88652b9a4
const float a = 0.93;
const float b = 0.11;
const float c = 0.66; // the smoothness of the transition to boosted colors

// http://www.flong.com/archive/texts/code/shapers_circ/
float doubleCircleSigmoid(float x, float a) {
    a = clamp(a, 0.0, 1.0);
    float y = 0.0;
    if (x <= a) {
        y = a - sqrt(a * a - x * x);
    } else {
        y = a + sqrt(pow(1.0 - a, 2.0) - pow(x - 1.0, 2.0));
    }
    return y;
}

vec3 rgb2hsl(vec3 col) {
    float minc = min(col.r, min(col.g, col.b));
    float maxc = max(col.r, max(col.g, col.b));
    float delta = maxc - minc;
    float lum = (minc + maxc) * 0.5;
    float sat = 0.0;
    float hue = 0.0;
    if (lum > 0.0 && lum < 1.0) {
        float mul = (lum < 0.5) ? lum : (1.0 - lum);
        sat = delta / (mul * 2.0);
    }
    if (delta > 0.0) {
        float ajout = 0.0;
        if (maxc == col.r) {
            ajout = (col.g - col.b) / delta;
        } else if (maxc == col.g) {
            ajout = 2.0 + (col.b - col.r) / delta;
        } else {
            ajout = 4.0 + (col.r - col.g) / delta;
        }
        hue = ajout / 6.0;
        if (hue < 0.0) {
            hue += 1.0;
        }
    }
    return vec3(hue, sat, lum);
}

vec3 hsl2rgb(vec3 col) {
    const float onethird = 1.0 / 3.0;
    const float twothird = 2.0 / 3.0;
    const float rcpsixth = 6.0;
    float hue = col.x;
    float sat = col.y;
    float lum = col.z;
    vec3 xt = vec3(0.0);
    if (hue < onethird) {
        xt.r = rcpsixth * (onethird - hue);
        xt.g = rcpsixth * hue;
        xt.b = 0.0;
    } else if (hue < twothird) {
        xt.r = 0.0;
        xt.g = rcpsixth * (twothird - hue);
        xt.b = rcpsixth * (hue - onethird);
    } else {
        xt = vec3(rcpsixth * (hue - twothird), 0.0, rcpsixth * (1.0 - hue));
    }
    xt = min(xt, 1.0);
    float sat2 = 2.0 * sat;
    float satinv = 1.0 - sat;
    float luminv = 1.0 - lum;
    float lum2m1 = (2.0 * lum) - 1.0;
    vec3 ct = (sat2 * xt) + satinv;
    vec3 rgb;
    if (lum >= 0.5) {
        rgb = (luminv * ct) + lum2m1;
    } else {
        rgb = lum * ct;
    }
    return rgb;
}

void main() {
    vec2 uv = v_coords * 2.0;
    vec4 somme = texture2D(tex, uv) * 4.0;
    somme += texture2D(tex, uv - demi_pixel * rayon);
    somme += texture2D(tex, uv + demi_pixel * rayon);
    somme += texture2D(tex, uv + vec2(demi_pixel.x, -demi_pixel.y) * rayon);
    somme += texture2D(tex, uv - vec2(demi_pixel.x, -demi_pixel.y) * rayon);
    vec4 couleur = somme / 8.0;

    if (vibrance == 0.0 || couleur.a <= 0.0) {
        gl_FragColor = couleur * alpha;
        return;
    }

    vec3 claire = couleur.rgb / couleur.a;
    float vibrance_sombre1 = 1.0 - vibrance_sombre;
    vec3 hsl = rgb2hsl(claire);
    float luminance = sqrt(claire.r * claire.r * Pr + claire.g * claire.g * Pg + claire.b * claire.b * Pb);
    float luminance_percue = doubleCircleSigmoid(luminance, 0.8 * vibrance_sombre1);
    float b1 = b * vibrance_sombre1;
    float base = hsl.y > 0.0
        ? smoothstep(b1 - c * 0.5, b1 + c * 0.5, 1.0 - (pow(1.0 - hsl.y * cos(a), 2.0) + pow(1.0 - luminance_percue * sin(a), 2.0)))
        : 0.0;
    float saturation = clamp(hsl.y + (base * vibrance) / float(passes), 0.0, 1.0);
    vec3 nouvelle = hsl2rgb(vec3(hsl.x, saturation, hsl.z));
    gl_FragColor = vec4(nouvelle * couleur.a, couleur.a) * alpha;
}
