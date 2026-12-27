// Un repère autour d'une fenêtre (VIV-2) : un trait à quelque distance de son
// bord, entier (l'onde) ou réduit à ses quatre coins (les crochets), ou une
// lueur qui tombe en s'éloignant. Rien ne se dessine sur la fenêtre.
precision highp float;

varying vec2 v_coords;
uniform float alpha;
uniform vec2 taille;       // le carré du repère, en pixels
uniform vec2 demi;         // la moitié de la fenêtre, bordure comprise
uniform float rayon;       // l'arrondi de ce bord
uniform float ecart;       // du bord au milieu du trait
uniform float epaisseur;   // zéro : une lueur
uniform float longueur;    // des bras d'un crochet ; zéro : le tour entier
uniform float portee;      // jusqu'où va la lueur
uniform vec3 couleur;

void main() {
    vec2 loin = abs((v_coords - 0.5) * taille);
    vec2 coin = loin - demi + rayon;
    float distance = length(max(coin, 0.0)) + min(max(coin.x, coin.y), 0.0) - rayon;

    float a = alpha * clamp(distance + 0.5, 0.0, 1.0);
    if (epaisseur > 0.0) {
        a *= clamp(epaisseur * 0.5 + 0.5 - abs(distance - ecart), 0.0, 1.0);
        if (longueur > 0.0) {
            vec2 bras = clamp(loin - (demi + ecart - longueur) + 0.5, 0.0, 1.0);
            a *= bras.x * bras.y;
        }
    } else {
        float reste = clamp(1.0 - distance / portee, 0.0, 1.0);
        a *= reste * reste;
    }
    if (a <= 0.0) {
        discard;
    }
    gl_FragColor = vec4(couleur * a, a);
}
