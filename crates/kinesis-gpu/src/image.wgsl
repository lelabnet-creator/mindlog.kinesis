@group(1) @binding(0) var image: texture_2d<f32>;
@group(1) @binding(1) var filtre: sampler;

fn lire(ou: vec2<f32>) -> vec4<f32> {
    let lu = textureSampleLevel(image, filtre, ou, 0.0);
    return vec4(lu.rgb, select(lu.a, 1.0, pose.sans_alpha > 0.5));
}
