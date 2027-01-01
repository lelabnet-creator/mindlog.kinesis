// Un repère autour d'une fenêtre : le jumeau de repere.frag.
@fragment
fn point(s: Sommet) -> @location(0) vec4<f32> {
    let loin = abs((s.v_coords - 0.5) * n.taille);
    let coin = loin - n.demi + n.rayon;
    let ecart = length(max(coin, vec2(0.0))) + min(max(coin.x, coin.y), 0.0) - n.rayon;

    var a = pose.alpha * clamp(ecart + 0.5, 0.0, 1.0);
    if (n.epaisseur > 0.0) {
        a *= clamp(n.epaisseur * 0.5 + 0.5 - abs(ecart - n.ecart), 0.0, 1.0);
        if (n.longueur > 0.0) {
            let bras = clamp(loin - (n.demi + n.ecart - n.longueur) + 0.5, vec2(0.0), vec2(1.0));
            a *= bras.x * bras.y;
        }
    } else {
        let reste = clamp(1.0 - ecart / n.portee, 0.0, 1.0);
        a *= reste * reste;
    }
    if (a <= 0.0) {
        discard;
    }
    return vec4(n.couleur * a, a);
}
