// L'ombre portée d'une fenêtre : le jumeau de ombre.frag.
fn distance_courbee(coords: vec2<f32>, puissance: f32) -> f32 {
    return pow(pow(coords.x, puissance) + pow(coords.y, puissance), 1.0 / puissance);
}

// Plein à `rayon - portee` du centre de l'arc, nul à `rayon`.
fn fondu_coin(ecart: vec2<f32>, rayon: f32) -> f32 {
    // Les deux écarts peuvent être négatifs, et pow d'un négatif ne dit rien.
    let loin = distance_courbee(abs(ecart), n.puissance_arrondis);
    if (loin > rayon) {
        return 0.0;
    }
    if (loin > rayon - n.portee) {
        return pow((n.portee - (loin - rayon + n.portee)) / n.portee, n.puissance);
    }
    return 1.0;
}

// Rien dans la fenêtre, tout dehors, et l'arc du coin entre les deux.
fn hors_fenetre(pixel: vec2<f32>) -> f32 {
    let demi = n.fenetre_taille * 0.5;
    var ecart = abs(pixel - n.fenetre_coin - demi) - demi;
    if (max(ecart.x, ecart.y) > 0.0) {
        return 1.0;
    }
    ecart += n.rayon_creux;
    if (min(ecart.x, ecart.y) <= 0.0) {
        return 0.0;
    }
    return clamp(distance_courbee(ecart, n.puissance_arrondis) - n.rayon_creux + 1.2, 0.0, 1.0);
}

fn depuis_srgb(c: vec3<f32>) -> vec3<f32> {
    return mix(c / 12.92, pow((c + 0.055) / 1.055, vec3(2.4)), step(vec3(0.04045), c));
}

fn vers_srgb(c: vec3<f32>) -> vec3<f32> {
    return mix(c * 12.92, 1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055, step(vec3(0.0031308), c));
}

@fragment
fn point(s: Sommet) -> @location(0) vec4<f32> {
    let pixel = s.v_coords * n.taille;
    let rayon = n.portee + n.rayon;
    var a = pose.alpha * hors_fenetre(pixel);

    let gauche = pixel.x < n.haut_gauche.x;
    let droite = pixel.x > n.bas_droite.x;
    let haut = pixel.y < n.haut_gauche.y;
    let bas = pixel.y > n.bas_droite.y;
    if ((gauche || droite) && (haut || bas)) {
        let arc = vec2(
            select(n.bas_droite.x, n.haut_gauche.x, gauche),
            select(n.bas_droite.y, n.haut_gauche.y, haut),
        );
        a *= fondu_coin(pixel - arc, rayon);
    } else {
        // Les bords droits : la distance au plus proche.
        let reste = n.taille - pixel;
        let proche = min(min(pixel.y, reste.y), min(pixel.x, reste.x));
        if (proche < n.portee) {
            a *= pow(proche / n.portee, n.puissance);
        }
    }
    if (a <= 0.0) {
        discard;
    }
    // Prémultipliée en lumière linéaire, comme Hyprland.
    return vec4(vers_srgb(depuis_srgb(n.couleur) * a), a);
}
