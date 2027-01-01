// La table de couleurs d'un écran : le jumeau de table.frag. La seconde
// texture est la table, une ligne, un niveau par colonne.
fn canal(ou: f32) -> vec4<f32> {
    return textureSampleLevel(seconde, filtre_seconde, vec2(ou, 0.5), 0.0);
}

@fragment
fn point(s: Sommet) -> @location(0) vec4<f32> {
    let couleur = clamp(lire(s.v_coords).rgb, vec3(0.0), vec3(1.0));
    // Le centre de la première colonne est le noir, celui de la dernière le
    // blanc.
    let ou = (couleur * (n.niveaux - 1.0) + 0.5) / n.niveaux;
    return vec4(canal(ou.r).r, canal(ou.g).g, canal(ou.b).b, 1.0) * pose.alpha;
}
