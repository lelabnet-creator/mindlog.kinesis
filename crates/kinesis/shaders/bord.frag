// La bordure d'une fenêtre aux coins arrondis (REN-1) : un anneau entre deux
// rectangles arrondis, le même que Hyprland (src/render/shaders/glsl/
// border.glsl). Le dehors suit le rayon extérieur, le dedans suit celui de
// la fenêtre.
precision highp float;

varying vec2 v_coords;
uniform float alpha;
uniform vec2 taille;            // taille du carré de la bordure, en pixels
uniform float epaisseur;        // la bordure elle-même, en pixels
uniform float rayon_interieur;  // l'arrondi de la fenêtre, bordure comprise
uniform float rayon_exterieur;  // l'arrondi du dehors de la bordure
uniform float puissance_arrondis;
uniform vec3 couleur;

const float PI = 3.1415926535897932384626433832795;
// La même constante de douceur que Hyprland (rounding.glsl).
const float ADOUCCI = PI / 5.34665792551;

void main() {
    vec2 pixel = v_coords * taille;
    pixel -= taille * 0.5;
    pixel *= vec2(lessThan(pixel, vec2(0.0))) * -2.0 + 1.0;
    vec2 pixel_dehors = pixel;
    pixel -= taille * 0.5 - rayon_interieur;
    pixel_dehors -= taille * 0.5 - rayon_exterieur;
    // Center the pixels, the way Hyprland does.
    pixel += vec2(1.0) / taille;
    pixel_dehors += vec2(1.0) / taille;

    float supplement = 1.0;
    bool coin_fait = false;
    if (min(pixel.x, pixel.y) > 0.0) {
        float dist = pow(pow(pixel.x, puissance_arrondis) + pow(pixel.y, puissance_arrondis), 1.0 / puissance_arrondis);
        float dist_dehors = pow(pow(pixel_dehors.x, puissance_arrondis) + pow(pixel_dehors.y, puissance_arrondis), 1.0 / puissance_arrondis);
        float demi = epaisseur / 2.0;
        if (dist < rayon_interieur - demi) {
            // Dedans : au-delà de la fenêtre, la bordure s'efface.
            supplement *= smoothstep(0.0, 1.0, (dist - rayon_interieur + epaisseur + ADOUCCI) / (ADOUCCI * 2.0));
            coin_fait = true;
        } else if (min(pixel_dehors.x, pixel_dehors.y) > 0.0) {
            // Dehors : la bordure tombe au bout de son rayon.
            supplement *= 1.0 - smoothstep(0.0, 1.0, (dist_dehors - rayon_exterieur + ADOUCCI) / (ADOUCCI * 2.0));
            coin_fait = true;
        } else if (dist_dehors < rayon_exterieur - demi) {
            supplement = 1.0;
            coin_fait = true;
        }
    }

    if (!coin_fait) {
        // Les bords droits : rien au-delà de l'épaisseur.
        vec2 pixel_origine = v_coords * taille;
        float distance_h = pixel_origine.y;
        float distance_b = taille.y - pixel_origine.y;
        float distance_g = pixel_origine.x;
        float distance_d = taille.x - pixel_origine.x;
        float la_plus_petite = min(min(distance_h, distance_b), min(distance_g, distance_d));
        if (la_plus_petite > epaisseur) {
            discard;
        }
    }

    if (supplement <= 0.0) {
        discard;
    }
    float a = alpha * supplement;
    gl_FragColor = vec4(couleur * a, a);
}
