// La bande de titre d'une fenêtre et ses boutons : le jumeau de bande.frag.
const ADOUCCI = 3.1415926535897932 / 5.34665792551;

@fragment
fn point(s: Sommet) -> @location(0) vec4<f32> {
    let pixel = s.v_coords * n.taille;
    var coin = abs(pixel - n.taille * 0.5) - (n.taille * 0.5 - n.rayon);
    // Ceux du bas ne se courbent que pour un bouton.
    if (n.coins_bas < 0.5) {
        coin.y = n.rayon - pixel.y;
    }
    var a = pose.alpha;
    if (coin.x > 0.0 && coin.y > 0.0) {
        let dist = pow(pow(coin.x, n.puissance) + pow(coin.y, n.puissance), 1.0 / n.puissance);
        if (dist > n.rayon + ADOUCCI) {
            discard;
        }
        a *= 1.0 - smoothstep(0.0, 1.0, (dist - n.rayon + ADOUCCI) / (ADOUCCI * 2.0));
    }
    return vec4(n.couleur * a, a);
}
