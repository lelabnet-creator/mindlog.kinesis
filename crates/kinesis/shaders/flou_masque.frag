// Le flou sous une couche (QUO-20) ne reste qu'où elle est assez opaque : le
// `ignore_alpha` de sa règle, que Hyprland tient par son pochoir
// (src/render/OpenGL.cpp, renderTextureWithBlurInternal).
//_DEFINES_

precision highp float;

varying vec2 v_coords;
uniform sampler2D tex;
uniform sampler2D couche;
uniform float alpha;
uniform float seuil;

void main() {
    if (texture2D(couche, v_coords).a <= seuil)
        gl_FragColor = vec4(0.0);
    else
        gl_FragColor = texture2D(tex, v_coords) * alpha;
}
