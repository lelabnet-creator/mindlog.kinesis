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
// Les couleurs, en OkLab, l'alpha à la fin ; et celles d'où la bordure vient
// quand elle change. `nombres` les compte, `part` dit où en est le passage.
uniform vec4 couleurs[10];
uniform vec4 anciennes[10];
uniform vec2 nombres;
uniform vec2 angles;
uniform float part;

const float PI = 3.1415926535897932384626433832795;
// La même constante de douceur que Hyprland (rounding.glsl).
const float ADOUCCI = PI / 5.34665792551;

// Où tombe ce point le long du dégradé, de 0 à 1 (gradient.glsl).
float avancee(vec2 point, float angle) {
    float reste;
    if (angle > 4.71) {
        point.y = 1.0 - point.y;
        reste = 6.28 - angle;
    } else if (angle > 3.14) {
        point = 1.0 - point;
        reste = angle - 3.14;
    } else if (angle > 1.57) {
        point.x = 1.0 - point.x;
        reste = 3.14 - angle;
    } else {
        reste = angle;
    }
    float sinus = sin(reste);
    return point.y * sinus + point.x * (1.0 - sinus);
}

// La couleur de l'une des deux listes à cet endroit. Un tableau d'uniformes
// ne se lit ici qu'à un rang connu d'avance : la boucle les passe tous.
vec4 couleur_en(vec4 liste[10], float nombre, float ou) {
    float rang = clamp(ou, 0.0, 1.0) * (nombre - 1.0);
    vec4 couleur = liste[0];
    for (int i = 1; i < 10; i++) {
        float la = float(i);
        if (la < nombre && rang > la - 1.0) {
            couleur = mix(liste[i - 1], liste[i], min(rang - la + 1.0, 1.0));
        }
    }
    return couleur;
}

vec3 vers_srgb(vec3 lab) {
    float l = lab.x + lab.y * 0.3963377774 + lab.z * 0.2158037573;
    float m = lab.x - lab.y * 0.1055613458 - lab.z * 0.0638541728;
    float s = lab.x - lab.y * 0.0894841775 - lab.z * 1.2914855480;
    l = l * l * l;
    m = m * m * m;
    s = s * s * s;
    vec3 lineaire = clamp(vec3(
        l * 4.0767416621 - m * 3.3077115913 + s * 0.2309699292,
        -l * 1.2684380046 + m * 2.6097574011 - s * 0.3413193965,
        -l * 0.0041960863 - m * 0.7034186147 + s * 1.7076147010), 0.0, 1.0);
    vec3 bas = lineaire * 12.92;
    vec3 haut = 1.055 * pow(lineaire, vec3(1.0 / 2.4)) - 0.055;
    return mix(bas, haut, step(vec3(0.0031308), lineaire));
}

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
    vec4 couleur = couleur_en(couleurs, nombres.x, avancee(v_coords, angles.x));
    if (part < 1.0) {
        vec4 avant = couleur_en(anciennes, nombres.y, avancee(v_coords, angles.y));
        couleur = mix(avant, couleur, part);
    }
    float a = alpha * supplement * couleur.a;
    gl_FragColor = vec4(vers_srgb(couleur.rgb) * a, a);
}
