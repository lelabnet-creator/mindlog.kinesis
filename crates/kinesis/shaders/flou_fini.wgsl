// La fin du flou, son grain et sa luminosité : le jumeau de flou_fini.frag.
fn hash(p: vec2<f32>) -> f32 {
    var p3 = fract(p.xyx * 1689.1984);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

@fragment
fn point(s: Sommet) -> @location(0) vec4<f32> {
    let couleur = lire(s.v_coords);
    let grain = (hash(s.v_coords) - 0.5) * n.bruit * couleur.a;
    return vec4((couleur.rgb + grain) * min(1.0, n.luminosite), couleur.a) * pose.alpha;
}
