//! The kernel's boot archive, in the cpio "newc" format.

#[derive(Default)]
pub struct Archive {
    octets: Vec<u8>,
    rang: usize,
}

impl Archive {
    /// Adds a directory entry.
    pub fn add_directory(&mut self, nom: &str) {
        self.add_entry(nom, 0o040_755, &[]);
    }

    /// Adds a regular executable file entry.
    pub fn add_file(&mut self, nom: &str, contenu: &[u8]) {
        self.add_entry(nom, 0o100_755, contenu);
    }

    /// Adds a symbolic link entry pointing at `cible`.
    pub fn add_symlink(&mut self, nom: &str, cible: &str) {
        self.add_entry(nom, 0o120_777, cible.as_bytes());
    }

    /// Appends one `newc` record with the given name, mode and content.
    fn add_entry(&mut self, nom: &str, mode: u32, contenu: &[u8]) {
        self.rang += 1;
        // inode, mode, uid, gid, link count, mtime, size, the 4 device
        // numbers, name length with its trailing zero, checksum.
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
        self.align();
        self.octets.extend_from_slice(contenu);
        self.align();
    }

    /// Pads the output with zeros up to the next 4-byte boundary.
    fn align(&mut self) {
        self.octets.resize(self.octets.len().next_multiple_of(4), 0);
    }

    /// Ends the archive with the `TRAILER!!!` entry and returns its bytes.
    pub fn finish(mut self) -> Vec<u8> {
        self.add_entry("TRAILER!!!", 0, &[]);
        self.octets
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_entry_is_aligned() {
        let mut archive = Archive::default();
        archive.add_file("ab", b"12345");
        let octets = archive.finish();
        assert_eq!(&octets[..6], b"070701");
        // 110-byte header, "ab\0" then alignment: the content is at 116.
        assert_eq!(&octets[116..121], b"12345");
        assert_eq!(&octets[124..130], b"070701");
        assert_eq!(octets.len() % 4, 0);
    }
}
