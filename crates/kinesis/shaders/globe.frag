//_DEFINES_

#if defined(EXTERNAL)
#extension GL_OES_EGL_image_external : require
#endif

precision highp float;
#if defined(EXTERNAL)
uniform samplerExternalOES tex;
#else
uniform sampler2D tex;
#endif

uniform float alpha;
varying vec2 v_coords;

#if defined(DEBUG_FLAGS)
uniform float tint;
#endif

// Le globe : l'image à plat de tous les écrans d'un moniteur, enroulée sur
// une boule. Le même calcul, à l'envers et à l'endroit, mène la souris
// (globe.rs) : l'un ne change pas sans l'autre.
uniform vec2 ecran;    // la vue, en pixels
uniform float rayon;   // celui de la boule, en pixels
uniform float poids;   // 0, le plan ; 1, la boule
uniform float courbe;  // radians par pixel du plan
uniform vec2 regard;   // le milieu de la vue, depuis le coin de l'image à plat
uniform vec2 etendue;  // la taille de l'image à plat, en pixels du plan
uniform vec2 boucle;   // 1 si l'image se répète dans ce sens

const float DEMI_PI = 1.5707963267948966;
const vec3 MER = vec3(0.045, 0.06, 0.09);
const vec3 HALO = vec3(0.45, 0.93, 0.76);

void main() {
    vec2 d = (v_coords - 0.5) * ecran / rayon;
    float r = length(d);
    float bord = 1.5 / rayon;
    float dedans = 1.0 - smoothstep(1.0 - bord, 1.0 + bord, r);

    float angle = mix(r, r < 1.0 ? asin(r) : DEMI_PI + r - 1.0, poids);
    vec2 lieu = regard + (r > 0.0 ? d / r : vec2(0.0)) * angle / courbe;
    vec2 uv = lieu / etendue;
    uv = mix(uv, fract(uv), boucle);
    vec2 garde = step(vec2(0.0), uv) * step(uv, vec2(1.0));
    vec4 image = texture2D(tex, clamp(uv, 0.0, 1.0)) * garde.x * garde.y;

    // Sous les écrans, la mer ; et l'ombre qui dit que c'est rond.
    vec4 boule = image + vec4(MER, 1.0) * 0.92 * (1.0 - image.a);
    float face = sqrt(max(0.0, 1.0 - r * r));
    boule.rgb *= 0.35 + 0.65 * face;
    boule.rgb += HALO * 0.22 * pow(1.0 - face, 4.0) * boule.a;
    boule *= dedans;

    vec4 couleur = mix(image, boule, poids) * alpha;

#if defined(DEBUG_FLAGS)
    if (tint == 1.0)
        couleur = vec4(0.0, 0.2, 0.0, 0.2) + couleur * 0.8;
#endif

    gl_FragColor = couleur;
}
