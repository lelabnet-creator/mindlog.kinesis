// La descente du flou : le jumeau de flou_descende.frag.
@fragment
fn point(s: Sommet) -> @location(0) vec4<f32> {
    let uv = s.v_coords / 2.0;
    let p = n.demi_pixel * n.rayon;
    var somme = lire(uv + vec2(-p.x * 2.0, 0.0));
    somme += lire(uv + vec2(-p.x, p.y)) * 2.0;
    somme += lire(uv + vec2(0.0, p.y * 2.0));
    somme += lire(uv + p) * 2.0;
    somme += lire(uv + vec2(p.x * 2.0, 0.0));
    somme += lire(uv + vec2(p.x, -p.y)) * 2.0;
    somme += lire(uv + vec2(0.0, -p.y * 2.0));
    somme += lire(uv - p) * 2.0;
    return somme / 12.0 * pose.alpha;
}
