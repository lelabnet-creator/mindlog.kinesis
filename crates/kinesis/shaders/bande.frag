// La bande de titre d'une fenêtre (REN-2) : un rectangle plein dont les
// coins du haut suivent l'arrondi de la fenêtre, au ras de son trait. Les
// coins du bas se courbent aussi quand le carré posé est un bouton.
precision highp float;

varying vec2 v_coords;
uniform float alpha;
uniform vec2 taille;       // taille du carré posé, en pixels
uniform float rayon;       // l'arrondi des coins, en pixels
uniform float puissance;   // la courbure des coins
uniform float coins_bas;   // 1 : les quatre coins ; 0 : ceux du haut seuls
uniform vec3 couleur;

const float PI = 3.1415926535897932384626433832795;
// La même constante de douceur que Hyprland (rounding.glsl).
const float ADOUCCI = PI / 5.34665792551;

void main() {
    vec2 pixel = v_coords * taille;
    // La distance au carré d'arc de ce coin : positive quand le pixel est
    // au-delà du centre de l'arc, sur chaque axe.
    vec2 coin = abs(pixel - taille * 0.5) - (taille * 0.5 - vec2(rayon));
    // Les coins du haut suivent toujours ; ceux du bas seulement quand le
    // carré est un bouton, jamais au milieu d'une fenêtre. L'arc peut
    // descendre plus bas que la bande : le client le continue.
    if (coins_bas < 0.5)
        coin.y = rayon - pixel.y;
    bool courbe = coin.x > 0.0 && coin.y > 0.0;

    float a = alpha;
    if (courbe) {
        float dist = pow(pow(coin.x, puissance) + pow(coin.y, puissance), 1.0 / puissance);
        if (dist > rayon + ADOUCCI) {
            discard;
        }
        a *= 1.0 - smoothstep(0.0, 1.0, (dist - rayon + ADOUCCI) / (ADOUCCI * 2.0));
    }

    gl_FragColor = vec4(couleur * a, a);
}
