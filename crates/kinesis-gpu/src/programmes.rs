//! The shaders, in WGSL, and the numbers they take. A program is described
//! with the names and the kinds of its numbers, the same ones as for its
//! GLES twin: the structure they make in WGSL is written from there, and no
//! number can land at the wrong place.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use smithay::backend::renderer::gles::{Uniform, UniformName, UniformType, UniformValue};

use crate::Erreur;

const PRELUDE: &str = include_str!("prelude.wgsl");
const IMAGE: &str = include_str!("image.wgsl");
const SECONDE: &str = "
@group(2) @binding(0) var seconde: texture_2d<f32>;
@group(2) @binding(1) var filtre_seconde: sampler;
";

/// The most a program may take, in bytes.
pub(crate) const NOMBRES_AU_PLUS: u64 = 512;

/// A shader of ours.
#[derive(Debug, Clone)]
pub struct Programme(pub(crate) Arc<Interne>);

#[derive(Debug)]
pub(crate) struct Interne {
    pub rang: usize,
    pub module: wgpu::ShaderModule,
    /// How many textures it reads.
    pub textures: usize,
    champs: HashMap<String, Champ>,
    taille: usize,
    /// The name GLES gives to its second texture, which is no number here.
    seconde: Option<String>,
}

#[derive(Debug, Clone, Copy)]
struct Champ {
    debut: usize,
    genre: UniformType,
}

impl Programme {
    /// Compiles a program. `textures`: none, one, or two, the second one
    /// under the name `seconde` has in GLES.
    pub(crate) fn new(
        appareil: &wgpu::Device,
        source: &str,
        noms: &[UniformName<'_>],
        textures: usize,
        seconde: Option<&str>,
    ) -> Result<Self, Erreur> {
        static RANG: AtomicUsize = AtomicUsize::new(0);
        let (structure, champs, taille) = layout(noms.iter().filter(|nom| {
            let nom: &str = &nom.name;
            Some(nom) != seconde
        }))?;
        let mut code = String::from(PRELUDE);
        if textures > 0 {
            code.push_str(IMAGE);
        }
        if textures > 1 {
            code.push_str(SECONDE);
        }
        code.push_str(&structure);
        code.push_str(source);
        let erreurs = appareil.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = appareil.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(code.into()),
        });
        if let Ok(Some(erreur)) = crate::carte::at_once(erreurs.pop()) {
            return Err(Erreur::Programme(erreur.to_string()));
        }
        Ok(Self(Arc::new(Interne {
            rang: RANG.fetch_add(1, Ordering::Relaxed),
            module,
            textures,
            champs,
            taille,
            seconde: seconde.map(str::to_owned),
        })))
    }

    /// These numbers, as the card reads them.
    pub(crate) fn pack(&self, nombres: &[Uniform<'_>], vers: &mut Vec<u8>) -> Result<(), Erreur> {
        let debut = vers.len();
        vers.resize(debut + self.0.taille, 0);
        for nombre in nombres {
            let nom: &str = &nombre.name;
            if self.0.seconde.as_deref() == Some(nom) {
                continue;
            }
            let inconnu = || Erreur::Nombre(nom.to_owned());
            let champ = self.0.champs.get(nom).ok_or_else(inconnu)?;
            let (genre, octets) = bytes_of(&nombre.value).ok_or_else(inconnu)?;
            if genre != champ.genre {
                return Err(inconnu());
            }
            vers[debut + champ.debut..][..octets.len()].copy_from_slice(&octets);
        }
        Ok(())
    }
}

/// The structure these names make, and where each one is in it, by the rules
/// of WGSL. `nom[3]` is the fourth of a list.
fn layout<'a>(
    noms: impl Iterator<Item = &'a UniformName<'a>>,
) -> Result<(String, HashMap<String, Champ>, usize), Erreur> {
    let mut suite: Vec<(&str, UniformType, Option<usize>)> = Vec::new();
    for nom in noms {
        let (base, rang) = match nom.name.split_once('[') {
            Some((base, reste)) => (base, reste.trim_end_matches(']').parse::<usize>().ok()),
            None => (&*nom.name, None),
        };
        match suite.iter_mut().find(|(lui, ..)| *lui == base) {
            Some((_, _, combien)) => *combien = (*combien).max(rang.map(|rang| rang + 1)),
            None => suite.push((base, nom.type_, rang.map(|rang| rang + 1))),
        }
    }
    if suite.is_empty() {
        return Ok((String::new(), HashMap::new(), 0));
    }
    let mut champs = HashMap::new();
    let mut texte = String::from("\nstruct Nombres {\n");
    let mut ici = 0_usize;
    for (nom, genre, combien) in suite {
        let (mot, taille, pas) = match genre {
            UniformType::_1f => ("f32", 4, 4),
            UniformType::_1i => ("i32", 4, 4),
            UniformType::_2f => ("vec2<f32>", 8, 8),
            UniformType::_3f => ("vec3<f32>", 12, 16),
            UniformType::_4f => ("vec4<f32>", 16, 16),
            _ => return Err(Erreur::Nombre(nom.to_owned())),
        };
        ici = ici.next_multiple_of(pas);
        let champ = |debut| Champ { debut, genre };
        if let Some(combien) = combien {
            // A list only holds what fills its step: the others would need
            // padding that GLES does not have.
            if taille != 16 {
                return Err(Erreur::Nombre(nom.to_owned()));
            }
            for rang in 0..combien {
                champs.insert(format!("{nom}[{rang}]"), champ(ici + rang * 16));
            }
            texte.push_str(&format!("    {nom}: array<{mot}, {combien}>,\n"));
            ici += combien * 16;
        } else {
            champs.insert(nom.to_owned(), champ(ici));
            texte.push_str(&format!("    {nom}: {mot},\n"));
            ici += taille;
        }
    }
    let taille = ici.next_multiple_of(16);
    if taille as u64 > NOMBRES_AU_PLUS {
        return Err(Erreur::Nombre("trop de nombres".to_owned()));
    }
    texte.push_str("}\n@group(0) @binding(1) var<uniform> n: Nombres;\n\n");
    Ok((texte, champs, taille))
}

fn bytes_of(valeur: &UniformValue) -> Option<(UniformType, Vec<u8>)> {
    let flottants = |liste: &[f32]| liste.iter().flat_map(|un| un.to_ne_bytes()).collect();
    Some(match *valeur {
        UniformValue::_1f(a) => (UniformType::_1f, flottants(&[a])),
        UniformValue::_2f(a, b) => (UniformType::_2f, flottants(&[a, b])),
        UniformValue::_3f(a, b, c) => (UniformType::_3f, flottants(&[a, b, c])),
        UniformValue::_4f(a, b, c, d) => (UniformType::_4f, flottants(&[a, b, c, d])),
        UniformValue::_1i(a) => (UniformType::_1i, a.to_ne_bytes().to_vec()),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_fall_where_wgsl_reads_them() {
        let noms = [
            UniformName::new("taille", UniformType::_2f),
            UniformName::new("rayon", UniformType::_1f),
            UniformName::new("couleur", UniformType::_3f),
            UniformName::new("part", UniformType::_1f),
            UniformName::new("liste[0]", UniformType::_4f),
            UniformName::new("autre[0]", UniformType::_4f),
            UniformName::new("liste[1]", UniformType::_4f),
            UniformName::new("autre[1]", UniformType::_4f),
            UniformName::new("fin", UniformType::_2f),
        ];
        let (texte, champs, taille) = layout(noms.iter()).unwrap();
        let ou = |nom: &str| champs[nom].debut;
        assert_eq!((ou("taille"), ou("rayon"), ou("couleur")), (0, 8, 16));
        // A lone number slips behind three others.
        assert_eq!((ou("part"), ou("liste[0]"), ou("liste[1]")), (28, 32, 48));
        assert_eq!((ou("autre[0]"), ou("autre[1]"), ou("fin")), (64, 80, 96));
        assert_eq!(taille, 112);
        assert!(texte.contains("liste: array<vec4<f32>, 2>"), "{texte}");
    }
}
