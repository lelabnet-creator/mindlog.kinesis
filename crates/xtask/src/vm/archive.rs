//! L'archive de démarrage du noyau, au format cpio « newc ».

#[derive(Default)]
pub struct Archive {
    octets: Vec<u8>,
    rang: usize,
}

impl Archive {
    pub fn dossier(&mut self, nom: &str) {
        self.ajouter(nom, 0o040_755, &[]);
    }

    pub fn fichier(&mut self, nom: &str, contenu: &[u8]) {
        self.ajouter(nom, 0o100_755, contenu);
    }

    pub fn lien(&mut self, nom: &str, cible: &str) {
        self.ajouter(nom, 0o120_777, cible.as_bytes());
    }

    fn ajouter(&mut self, nom: &str, mode: u32, contenu: &[u8]) {
        self.rang += 1;
        // inode, mode, uid, gid, liens, date, taille, 4 numéros de
        // périphérique, longueur du nom avec son zéro final, somme.
        let (rang, taille, nom_taille) = (self.rang, contenu.len(), nom.len() + 1);
        self.octets.extend_from_slice(b"070701");
        for champ in [
            rang,
            mode as usize,
            0,
            0,
            1,
            0,
            taille,
            0,
            0,
            0,
            0,
            nom_taille,
            0,
        ] {
            self.octets
                .extend_from_slice(format!("{champ:08x}").as_bytes());
        }
        self.octets.extend_from_slice(nom.as_bytes());
        self.octets.push(0);
        self.aligner();
        self.octets.extend_from_slice(contenu);
        self.aligner();
    }

    fn aligner(&mut self) {
        self.octets.resize(self.octets.len().next_multiple_of(4), 0);
    }

    pub fn finir(mut self) -> Vec<u8> {
        self.ajouter("TRAILER!!!", 0, &[]);
        self.octets
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chaque_entree_est_alignee() {
        let mut archive = Archive::default();
        archive.fichier("ab", b"12345");
        let octets = archive.finir();
        assert_eq!(&octets[..6], b"070701");
        // En-tête de 110 octets, « ab\0 » puis alignement : le contenu est à 116.
        assert_eq!(&octets[116..121], b"12345");
        assert_eq!(&octets[124..130], b"070701");
        assert_eq!(octets.len() % 4, 0);
    }
}
