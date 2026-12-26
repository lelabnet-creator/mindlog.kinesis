//_DEFINES_

#if defined(EXTERNAL)
#extension GL_OES_EGL_image_external : require
#endif

precision highp float;
#if defined(EXTERNAL)
uniform samplerExternalOES tex;
#else
uniform sampler2D tex;
#endif

uniform float alpha;
varying vec2 v_coords;

#if defined(DEBUG_FLAGS)
uniform float tint;
#endif

// Les coins arrondis d'une fenêtre (REN-1) : le contenu est rendu à part
// dans une texture, et ce programme en retranche ce qui déborde des coins,
// comme Hyprland retranche le sien au trait (src/render/shaders/glsl/
// rounding.glsl).
uniform vec2 taille;      // taille du contenu, en pixels
uniform vec2 texture_taille; // taille de la texture lue, en pixels
uniform vec2 origine;     // où le contenu y commence
uniform float rayon;      // l'arrondi, en pixels
uniform float puissance;  // la courbure des coins

const float PI = 3.1415926535897932384626433832795;
// La même constante de douceur que Hyprland (rounding.glsl).
const float ADOUCCI = PI / 5.34665792551;

void main() {
    vec4 couleur = texture2D(tex, v_coords);

#if defined(NO_ALPHA)
    couleur = vec4(couleur.rgb, 1.0);
#endif

    vec2 pixel = v_coords * texture_taille - origine;
    pixel -= taille * 0.5;
    pixel *= vec2(lessThan(pixel, vec2(0.0))) * -2.0 + 1.0;
    pixel -= taille * 0.5 - rayon;
    pixel += vec2(1.0) / taille;

    if (pixel.x + pixel.y > rayon) {
        float dist = pow(pow(pixel.x, puissance) + pow(pixel.y, puissance), 1.0 / puissance);
        if (dist > rayon + ADOUCCI) {
            discard;
        }
        float normalise = 1.0 - smoothstep(0.0, 1.0, (dist - rayon + ADOUCCI) / (ADOUCCI * 2.0));
        couleur *= normalise;
    }

    couleur *= alpha;

#if defined(DEBUG_FLAGS)
    if (tint == 1.0)
        couleur = vec4(0.0, 0.2, 0.0, 0.2) + couleur * 0.8;
#endif

    gl_FragColor = couleur;
}
