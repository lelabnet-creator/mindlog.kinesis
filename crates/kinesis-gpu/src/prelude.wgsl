// What every program of Kinesis receives: where the quad goes, which part of
// its texture it shows, and how much of it. The programs are the twins of
// the GLES ones (`.frag`), and keep their names.
struct Pose {
    // Two rows: from a place in the quad to the target.
    vers_x: vec4<f32>,
    vers_y: vec4<f32>,
    // And to the texture.
    lue_x: vec4<f32>,
    lue_y: vec4<f32>,
    couleur: vec4<f32>,
    size: vec2<f32>,
    alpha: f32,
    // 1: the fourth channel of the texture holds nothing.
    sans_alpha: f32,
}

@group(0) @binding(0) var<uniform> pose: Pose;

struct Sommet {
    @builtin(position) place: vec4<f32>,
    @location(0) v_coords: vec2<f32>,
}

@vertex
fn sommet(@builtin(vertex_index) rang: u32, @location(0) morceau: vec4<f32>) -> Sommet {
    let coin = vec2(f32(rang & 1u), f32(rang >> 1u));
    let ou = vec4(coin * morceau.zw + morceau.xy, 1.0, 0.0);
    return Sommet(
        vec4(dot(pose.vers_x, ou), dot(pose.vers_y, ou), 0.0, 1.0),
        vec2(dot(pose.lue_x, ou), dot(pose.lue_y, ou)),
    );
}
