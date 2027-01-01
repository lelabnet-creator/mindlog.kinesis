// Les coins arrondis d'une fenêtre : le jumeau de fenetre.frag.
const ADOUCCI = 3.1415926535897932 / 5.34665792551;

@fragment
fn point(s: Sommet) -> @location(0) vec4<f32> {
    var couleur = lire(s.v_coords);
    var pixel = s.v_coords * n.texture_taille - n.origine;
    pixel = abs(pixel - n.taille * 0.5);
    pixel -= n.taille * 0.5 - n.rayon;
    pixel += 1.0 / n.taille;
    if (pixel.x + pixel.y > n.rayon) {
        let dist = pow(pow(pixel.x, n.puissance) + pow(pixel.y, n.puissance), 1.0 / n.puissance);
        if (dist > n.rayon + ADOUCCI) {
            discard;
        }
        couleur *= 1.0 - smoothstep(0.0, 1.0, (dist - n.rayon + ADOUCCI) / (ADOUCCI * 2.0));
    }
    return couleur * pose.alpha;
}
