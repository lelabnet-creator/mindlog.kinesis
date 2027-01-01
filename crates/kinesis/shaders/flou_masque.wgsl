// Le flou sous une couche, là où elle est assez opaque : le jumeau de
// flou_masque.frag. La seconde texture est la couche.
@fragment
fn point(s: Sommet) -> @location(0) vec4<f32> {
    if (textureSampleLevel(seconde, filtre_seconde, s.v_coords, 0.0).a <= n.seuil) {
        return vec4(0.0);
    }
    return lire(s.v_coords) * pose.alpha;
}
