// Le fond de l'espace : le jumeau de fond.frag.
fn points(p: vec2<f32>, maille: f32, rayon: f32) -> f32 {
    let d = abs(fract(p / maille + 0.5) - 0.5) * maille;
    return 1.0 - smoothstep(rayon - 0.7, rayon + 0.7, length(d));
}

// Le contour de chaque case du plan.
fn contour(p: vec2<f32>) -> f32 {
    let q = p - n.pas * floor((p + (n.pas - n.cadre) * 0.5) / n.pas) - n.cadre * 0.5;
    let d = abs(q) - n.cadre * 0.5;
    let bord = length(max(d, vec2(0.0))) + min(max(d.x, d.y), 0.0);
    // De loin, le trait garde l'épaisseur d'un pixel.
    let trait_ = max(1.0, 1.0 / n.echelle);
    return 1.0 - smoothstep(0.5 * trait_, 1.5 * trait_, abs(bord + 6.0));
}

@fragment
fn point(s: Sommet) -> @location(0) vec4<f32> {
    let ecran = s.v_coords * pose.size / n.echelle;
    // De loin, les points se serrent : ils s'effacent avant de scintiller.
    let semis = smoothstep(0.2, 0.6, n.echelle);
    let loin = points(ecran + n.camera * n.parallaxe, 64.0, 1.0) * semis;
    let pres = points(ecran + n.camera, 40.0, 1.2) * semis;
    var couleur = mix(n.haut, n.bas, s.v_coords.y) + n.lointains * loin + n.proches * pres;
    couleur = mix(couleur, n.contour_couleur, contour(ecran + n.camera) * n.contour_force);
    return vec4(couleur, 1.0) * pose.alpha;
}
