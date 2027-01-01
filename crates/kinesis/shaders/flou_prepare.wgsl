// La préparation du flou, contraste et luminosité : le jumeau de
// flou_prepare.frag.
fn gain(src: vec3<f32>, k: f32) -> vec3<f32> {
    let x = clamp(src, vec3(0.0), vec3(1.0));
    let t = step(vec3(0.5), x);
    let y = mix(x, 1.0 - x, t);
    let a = 0.5 * pow(2.0 * y, vec3(k));
    return mix(a, 1.0 - a, t);
}

@fragment
fn point(s: Sommet) -> @location(0) vec4<f32> {
    let couleur = lire(s.v_coords);
    if (couleur.a <= 0.0) {
        return vec4(0.0);
    }
    var rgb = couleur.rgb;
    if (n.contraste != 1.0) {
        rgb = gain(rgb / couleur.a, n.contraste) * couleur.a;
    }
    return vec4(rgb * max(1.0, n.luminosite), couleur.a) * pose.alpha;
}
