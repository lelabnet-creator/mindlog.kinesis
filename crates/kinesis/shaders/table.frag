// La table de couleurs d'un écran dont la carte n'en a pas (QUO-27) : chaque
// canal de l'image finie passe par la sienne, comme dans une carte.
//_DEFINES_

precision highp float;

varying vec2 v_coords;
uniform sampler2D tex;
uniform sampler2D table;   // une ligne : un niveau par colonne
uniform float niveaux;     // combien de colonnes
uniform float alpha;

void main() {
    vec3 couleur = clamp(texture2D(tex, v_coords).rgb, 0.0, 1.0);
    // Le centre de la première colonne est le noir, celui de la dernière le
    // blanc ; entre deux colonnes, la carte mêle les deux.
    vec3 ou = (couleur * (niveaux - 1.0) + 0.5) / niveaux;
    gl_FragColor = vec4(
        texture2D(table, vec2(ou.r, 0.5)).r,
        texture2D(table, vec2(ou.g, 0.5)).g,
        texture2D(table, vec2(ou.b, 0.5)).b,
        1.0) * alpha;
}
