// La bordure d'une fenêtre : le jumeau de bord.frag.
const ADOUCCI = 3.1415926535897932 / 5.34665792551;

// Où tombe ce point le long du dégradé, de 0 à 1.
fn avancee(ici: vec2<f32>, angle: f32) -> f32 {
    var ou = ici;
    var reste = angle;
    if (angle > 4.71) {
        ou.y = 1.0 - ou.y;
        reste = 6.28 - angle;
    } else if (angle > 3.14) {
        ou = 1.0 - ou;
        reste = angle - 3.14;
    } else if (angle > 1.57) {
        ou.x = 1.0 - ou.x;
        reste = 3.14 - angle;
    }
    let sinus = sin(reste);
    return ou.y * sinus + ou.x * (1.0 - sinus);
}

// La couleur d'une liste entre ses deux rangs voisins de cet endroit.
fn rangs(nombre: f32, ou: f32) -> vec3<f32> {
    let rang = clamp(ou, 0.0, 1.0) * (nombre - 1.0);
    let avant = clamp(ceil(rang) - 1.0, 0.0, max(nombre - 2.0, 0.0));
    return vec3(avant, min(avant + 1.0, nombre - 1.0), min(rang - avant, 1.0));
}

fn couleur_neuve(ou: f32) -> vec4<f32> {
    let r = rangs(n.nombres.x, ou);
    return mix(n.couleurs[u32(r.x)], n.couleurs[u32(r.y)], r.z);
}

fn couleur_ancienne(ou: f32) -> vec4<f32> {
    let r = rangs(n.nombres.y, ou);
    return mix(n.anciennes[u32(r.x)], n.anciennes[u32(r.y)], r.z);
}

// D'OkLab à l'écran.
fn vers_srgb(lab: vec3<f32>) -> vec3<f32> {
    var l = lab.x + lab.y * 0.3963377774 + lab.z * 0.2158037573;
    var m = lab.x - lab.y * 0.1055613458 - lab.z * 0.0638541728;
    var s = lab.x - lab.y * 0.0894841775 - lab.z * 1.2914855480;
    l = l * l * l;
    m = m * m * m;
    s = s * s * s;
    let lineaire = clamp(vec3(
        l * 4.0767416621 - m * 3.3077115913 + s * 0.2309699292,
        -l * 1.2684380046 + m * 2.6097574011 - s * 0.3413193965,
        -l * 0.0041960863 - m * 0.7034186147 + s * 1.7076147010), vec3(0.0), vec3(1.0));
    let haut = 1.055 * pow(lineaire, vec3(1.0 / 2.4)) - 0.055;
    return mix(lineaire * 12.92, haut, step(vec3(0.0031308), lineaire));
}

fn distance_courbee(ecart: vec2<f32>) -> f32 {
    let p = n.puissance_arrondis;
    return pow(pow(ecart.x, p) + pow(ecart.y, p), 1.0 / p);
}

@fragment
fn point(s: Sommet) -> @location(0) vec4<f32> {
    let plie = abs(s.v_coords * n.taille - n.taille * 0.5) + 1.0 / n.taille;
    let dedans = plie - n.taille * 0.5 + n.rayon_interieur;
    let dehors = plie - n.taille * 0.5 + n.rayon_exterieur;

    var part = 1.0;
    var coin_fait = false;
    if (min(dedans.x, dedans.y) > 0.0) {
        let dist = distance_courbee(dedans);
        // Un écart négatif ne donne pas de distance : hors de l'arc.
        let arc = min(dehors.x, dehors.y) > 0.0;
        let demi = n.epaisseur / 2.0;
        if (dist < n.rayon_interieur - demi) {
            // Au-delà de la fenêtre, la bordure s'efface.
            part = smoothstep(0.0, 1.0, (dist - n.rayon_interieur + n.epaisseur + ADOUCCI) / (ADOUCCI * 2.0));
            coin_fait = true;
        } else if (arc) {
            // Elle tombe au bout de son rayon.
            part = 1.0 - smoothstep(0.0, 1.0, (distance_courbee(dehors) - n.rayon_exterieur + ADOUCCI) / (ADOUCCI * 2.0));
            coin_fait = true;
        }
    }
    if (!coin_fait) {
        // Les bords droits : rien au-delà de l'épaisseur.
        let ici = s.v_coords * n.taille;
        let reste = n.taille - ici;
        if (min(min(ici.y, reste.y), min(ici.x, reste.x)) > n.epaisseur) {
            discard;
        }
    }
    if (part <= 0.0) {
        discard;
    }
    var couleur = couleur_neuve(avancee(s.v_coords, n.angles.x));
    if (n.part < 1.0) {
        couleur = mix(couleur_ancienne(avancee(s.v_coords, n.angles.y)), couleur, n.part);
    }
    let a = pose.alpha * part * couleur.a;
    return vec4(vers_srgb(couleur.rgb) * a, a);
}
