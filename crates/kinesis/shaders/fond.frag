// Le fond de l'espace : une grille à deux profondeurs, attachée au plan.
// Elle glisse avec la caméra, la couche lointaine moins vite que la proche.
precision highp float;

varying vec2 v_coords;
uniform vec2 size;
uniform float alpha;
uniform vec2 camera;    // coin haut gauche de la vue, en pixels logiques
uniform float echelle;  // pixels physiques par pixel logique
uniform vec2 pas;       // d'une case à la suivante
uniform vec2 cadre;     // taille d'une case
uniform vec3 haut;
uniform vec3 bas;
uniform vec3 lointains;
uniform vec3 proches;
uniform vec3 contour_couleur;
uniform float contour_force;
uniform float parallaxe;

// Intensité d'un semis de points espacés de `maille`.
float points(vec2 p, float maille, float rayon) {
    vec2 d = abs(fract(p / maille + 0.5) - 0.5) * maille;
    return 1.0 - smoothstep(rayon - 0.7, rayon + 0.7, length(d));
}

// Le contour de chaque case du plan : c'est lui qui donne les lieux.
float contour(vec2 p) {
    vec2 q = p - pas * floor((p + (pas - cadre) * 0.5) / pas) - cadre * 0.5;
    vec2 d = abs(q) - cadre * 0.5;
    float bord = length(max(d, 0.0)) + min(max(d.x, d.y), 0.0);
    // De loin (ZOO-1), le trait garde l'épaisseur d'un pixel.
    float trait = max(1.0, 1.0 / echelle);
    return 1.0 - smoothstep(0.5 * trait, 1.5 * trait, abs(bord + 6.0));
}

void main() {
    vec2 ecran = v_coords * size / echelle;
    float loin = points(ecran + camera * parallaxe, 64.0, 1.0);
    float pres = points(ecran + camera, 40.0, 1.2);

    // De loin, les points se serrent : ils s'effacent avant de scintiller.
    float semis = smoothstep(0.2, 0.6, echelle);
    loin *= semis;
    pres *= semis;

    vec3 couleur = mix(haut, bas, v_coords.y) + lointains * loin + proches * pres;
    couleur = mix(couleur, contour_couleur, contour(ecran + camera) * contour_force);
    gl_FragColor = vec4(couleur, 1.0) * alpha;
}
