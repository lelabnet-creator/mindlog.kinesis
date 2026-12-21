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
    return 1.0 - smoothstep(0.5, 1.5, abs(bord + 6.0));
}

void main() {
    vec2 ecran = v_coords * size / echelle;
    vec3 graphite = mix(vec3(0.062, 0.070, 0.078), vec3(0.040, 0.046, 0.054), v_coords.y);
    vec3 menthe = vec3(0.45, 0.93, 0.76);

    float loin = points(ecran + camera * 0.45, 64.0, 1.0);
    float pres = points(ecran + camera, 40.0, 1.2);
    float cases = contour(ecran + camera);

    vec3 couleur = graphite;
    couleur += vec3(0.055, 0.070, 0.080) * loin;
    couleur += vec3(0.095, 0.110, 0.120) * pres;
    couleur = mix(couleur, menthe, cases * 0.30);
    gl_FragColor = vec4(couleur, 1.0) * alpha;
}
