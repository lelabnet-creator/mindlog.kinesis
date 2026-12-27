//! The name a screen gives itself: the little we read of its EDID.

/// The maker, the model and the serial number, empty when they are not said.
#[must_use]
pub fn read(edid: &[u8]) -> (String, String, String) {
    let mut fiche = (String::new(), String::new(), String::new());
    if edid.len() < 128 || edid[..8] != [0, 255, 255, 255, 255, 255, 255, 0] {
        return fiche;
    }
    // Three letters of five bits each.
    let code = u16::from_be_bytes([edid[8], edid[9]]);
    let lettres = [10, 5, 0].map(|decalage| (code >> decalage & 31) as u8);
    if lettres.iter().all(|lettre| (1..=26).contains(lettre)) {
        fiche.0 = lettres
            .map(|lettre| char::from(b'@' + lettre))
            .iter()
            .collect();
    }
    for bloc in edid[54..126].as_chunks::<18>().0 {
        if bloc[..3] != [0; 3] {
            continue;
        }
        let texte = String::from_utf8_lossy(&bloc[5..]);
        let texte = texte
            .split('\n')
            .next()
            .unwrap_or_default()
            .trim()
            .to_owned();
        match bloc[3] {
            0xfc => fiche.1 = texte,
            0xff => fiche.2 = texte,
            _ => {}
        }
    }
    fiche
}

#[cfg(test)]
mod tests {
    use super::read;

    #[test]
    fn a_screen_says_its_name() {
        let mut edid = [0_u8; 128];
        edid[1..7].fill(255);
        // "DEL"
        edid[8..10].copy_from_slice(&[0x10, 0xac]);
        edid[54..72].copy_from_slice(b"\0\0\0\xfc\0U2719D\n      ");
        edid[72..77].copy_from_slice(b"\0\0\0\xff\0");
        edid[77..90].copy_from_slice(b"7XJ2Y\n       ");
        let lu = read(&edid);
        assert_eq!(lu, ("DEL".into(), "U2719D".into(), "7XJ2Y".into()));
        assert_eq!(read(&edid[..100]), Default::default());
        assert_eq!(read(&[0; 128]), Default::default());
    }
}
