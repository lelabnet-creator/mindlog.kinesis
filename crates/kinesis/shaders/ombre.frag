// L'ombre portée d'une fenêtre (REN-1) : le même fondu que Hyprland
// (src/render/shaders/glsl/shadow.glsl), transcrit pour un carré posé sur la
// vue. L'alpha tombe de 1 au bord de la fenêtre à 0 à `portee` de distance,
// et les coins suivent l'arrondi de la fenêtre.
precision highp float;

varying vec2 v_coords;
uniform float alpha;
uniform vec2 taille;          // taille du carré de l'ombre, en pixels
uniform vec2 fenetre_coin;    // où se trouve la fenêtre dans le carré
uniform vec2 fenetre_taille;
uniform vec2 haut_gauche;     // les centres des arcs de l'ombre
uniform vec2 bas_droite;
uniform float rayon;          // arrondi de la fenêtre et de sa bordure, en pixels
uniform float rayon_creux;    // arrondi de la fenêtre seule
uniform float puissance_arrondis;
uniform float portee;
uniform float puissance;
uniform vec3 couleur;

// La distance qui courbe les coins comme Hyprland (rounding.glsl).
float distance_courbee(vec2 coords, float puissance) {
    return pow(pow(coords.x, puissance) + pow(coords.y, puissance), 1.0 / puissance);
}

// Le fondu dans un coin : plein à `rayon - portee` du centre de l'arc, nul à
// `rayon`.
float fondu_coin(float distance_coin, float rayon, float portee, float puissance) {
    if (distance_coin > rayon) {
        return 0.0;
    }
    if (distance_coin > rayon - portee) {
        return pow((portee - (distance_coin - rayon + portee)) / portee, puissance);
    }
    return 1.0;
}

// La part de l'ombre que la fenêtre ne couvre pas : rien dedans, tout dehors,
// et l'arc du coin entre les deux, un pixel sous le lissage de la bordure.
float hors_fenetre(vec2 pixel) {
    vec2 demi = fenetre_taille * 0.5;
    vec2 ecart = abs(pixel - fenetre_coin - demi) - demi;
    if (max(ecart.x, ecart.y) > 0.0) {
        return 1.0;
    }
    ecart += rayon_creux;
    if (min(ecart.x, ecart.y) <= 0.0) {
        return 0.0;
    }
    return clamp(distance_courbee(ecart, puissance_arrondis) - rayon_creux + 1.2, 0.0, 1.0);
}

vec3 depuis_srgb(vec3 c) {
    return mix(c / 12.92, pow((c + 0.055) / 1.055, vec3(2.4)), step(0.04045, c));
}

vec3 vers_srgb(vec3 c) {
    return mix(c * 12.92, 1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055, step(0.0031308, c));
}

void main() {
    vec2 pixel = v_coords * taille;
    float radius = portee + rayon;
    float a = alpha * hors_fenetre(pixel);

    bool coin_fait = false;
    if (pixel.x < haut_gauche.x) {
        if (pixel.y < haut_gauche.y) {
            // La distance depuis le coin de la fenêtre : les deux écarts sont
            // négatifs ici, et pow d'un négatif ne dit rien — on plie au
            // positif.
            a *= fondu_coin(distance_courbee(abs(pixel - haut_gauche), puissance_arrondis), radius, portee, puissance);
            coin_fait = true;
        } else if (pixel.y > bas_droite.y) {
            a *= fondu_coin(distance_courbee(abs(pixel - vec2(haut_gauche.x, bas_droite.y)), puissance_arrondis), radius, portee, puissance);
            coin_fait = true;
        }
    } else if (pixel.x > bas_droite.x) {
        if (pixel.y < haut_gauche.y) {
            a *= fondu_coin(distance_courbee(abs(pixel - vec2(bas_droite.x, haut_gauche.y)), puissance_arrondis), radius, portee, puissance);
            coin_fait = true;
        } else if (pixel.y > bas_droite.y) {
            a *= fondu_coin(distance_courbee(abs(pixel - bas_droite), puissance_arrondis), radius, portee, puissance);
            coin_fait = true;
        }
    }

    if (!coin_fait) {
        // Les bords droits : la distance au plus proche.
        float distance_h = pixel.y;
        float distance_b = taille.y - pixel.y;
        float distance_g = pixel.x;
        float distance_d = taille.x - pixel.x;
        float la_plus_petite = min(min(distance_h, distance_b), min(distance_g, distance_d));
        if (la_plus_petite < portee) {
            a *= pow(la_plus_petite / portee, puissance);
        }
    }

    if (a <= 0.0) {
        discard;
    }
    // Hyprland prémultiplie sa couleur en lumière linéaire : une ombre
    // colorée porte plus loin que son alpha.
    gl_FragColor = vec4(vers_srgb(depuis_srgb(couleur) * a), a);
}
