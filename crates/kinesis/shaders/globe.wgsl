// Le globe : le jumeau de globe.frag. Le même calcul mène la souris
// (globe.rs) : l'un ne change pas sans les autres.
const DEMI_PI = 1.5707963267948966;
const MER = vec3(0.045, 0.06, 0.09);
const HALO = vec3(0.45, 0.93, 0.76);

@fragment
fn point(s: Sommet) -> @location(0) vec4<f32> {
    let d = (s.v_coords - 0.5) * n.ecran / n.rayon;
    let r = length(d);
    let bord = 1.5 / n.rayon;
    let dedans = 1.0 - smoothstep(1.0 - bord, 1.0 + bord, r);

    var courbee = DEMI_PI + r - 1.0;
    if (r < 1.0) {
        courbee = asin(r);
    }
    let angle = mix(r, courbee, n.poids);
    var sens = vec2(0.0);
    if (r > 0.0) {
        sens = d / r;
    }
    var uv = (n.regard + sens * angle / n.courbe) / n.etendue;
    uv = mix(uv, fract(uv), n.boucle);
    let garde = step(vec2(0.0), uv) * step(uv, vec2(1.0));
    let image = lire(clamp(uv, vec2(0.0), vec2(1.0))) * garde.x * garde.y;

    // Sous les écrans, la mer ; et l'ombre qui dit que c'est rond.
    let pleine = image + vec4(MER, 1.0) * 0.92 * (1.0 - image.a);
    let face = sqrt(max(0.0, 1.0 - r * r));
    let eclairee = pleine.rgb * (0.35 + 0.65 * face) + HALO * 0.22 * pow(1.0 - face, 4.0) * pleine.a;
    let boule = vec4(eclairee, pleine.a) * dedans;
    return mix(image, boule, n.poids) * pose.alpha;
}
