// La montée du flou, et la vivacité des couleurs : le jumeau de
// flou_monte.frag.

// Voir http://alienryderflex.com/hsp.html
const PART = vec3(0.299, 0.587, 0.114);
// Voir https://www.desmos.com/3d/a88652b9a4
const A = 0.93;
const B = 0.11;
const C = 0.66;

fn double_cercle(x: f32, milieu: f32) -> f32 {
    let m = clamp(milieu, 0.0, 1.0);
    if (x <= m) {
        return m - sqrt(m * m - x * x);
    }
    return m + sqrt((1.0 - m) * (1.0 - m) - (x - 1.0) * (x - 1.0));
}

fn rgb2hsl(col: vec3<f32>) -> vec3<f32> {
    let bas = min(col.r, min(col.g, col.b));
    let haut = max(col.r, max(col.g, col.b));
    let delta = haut - bas;
    let lum = (bas + haut) * 0.5;
    var sat = 0.0;
    var teinte = 0.0;
    if (lum > 0.0 && lum < 1.0) {
        sat = delta / (select(1.0 - lum, lum, lum < 0.5) * 2.0);
    }
    if (delta > 0.0) {
        var ajout = 4.0 + (col.r - col.g) / delta;
        if (haut == col.r) {
            ajout = (col.g - col.b) / delta;
        } else if (haut == col.g) {
            ajout = 2.0 + (col.b - col.r) / delta;
        }
        teinte = ajout / 6.0;
        if (teinte < 0.0) {
            teinte += 1.0;
        }
    }
    return vec3(teinte, sat, lum);
}

fn hsl2rgb(col: vec3<f32>) -> vec3<f32> {
    let teinte = col.x;
    let lum = col.z;
    var xt = vec3(6.0 * (teinte - 2.0 / 3.0), 0.0, 6.0 * (1.0 - teinte));
    if (teinte < 1.0 / 3.0) {
        xt = vec3(6.0 * (1.0 / 3.0 - teinte), 6.0 * teinte, 0.0);
    } else if (teinte < 2.0 / 3.0) {
        xt = vec3(0.0, 6.0 * (2.0 / 3.0 - teinte), 6.0 * (teinte - 1.0 / 3.0));
    }
    let ct = 2.0 * col.y * min(xt, vec3(1.0)) + 1.0 - col.y;
    if (lum >= 0.5) {
        return (1.0 - lum) * ct + 2.0 * lum - 1.0;
    }
    return lum * ct;
}

@fragment
fn point(s: Sommet) -> @location(0) vec4<f32> {
    let uv = s.v_coords * 2.0;
    let p = n.demi_pixel * n.rayon;
    let q = vec2(p.x, -p.y);
    let somme = lire(uv) * 4.0 + lire(uv - p) + lire(uv + p) + lire(uv + q) + lire(uv - q);
    let couleur = somme / 8.0;
    if (n.vibrance == 0.0 || couleur.a <= 0.0) {
        return couleur * pose.alpha;
    }

    let claire = couleur.rgb / couleur.a;
    let sombre = 1.0 - n.vibrance_sombre;
    let hsl = rgb2hsl(claire);
    let percue = double_cercle(sqrt(dot(claire * claire, PART)), 0.8 * sombre);
    let b1 = B * sombre;
    var base = 0.0;
    if (hsl.y > 0.0) {
        let x = 1.0 - hsl.y * cos(A);
        let y = 1.0 - percue * sin(A);
        base = smoothstep(b1 - C * 0.5, b1 + C * 0.5, 1.0 - (x * x + y * y));
    }
    let saturation = clamp(hsl.y + base * n.vibrance / f32(n.passes), 0.0, 1.0);
    let nouvelle = hsl2rgb(vec3(hsl.x, saturation, hsl.z));
    return vec4(nouvelle * couleur.a, couleur.a) * pose.alpha;
}
