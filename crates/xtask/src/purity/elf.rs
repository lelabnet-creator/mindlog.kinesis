//! Minimal ELF64 parser for the binary-linkage rule.
//!
//! Rule: every native library a built executable links is recorded in its
//! `DT_NEEDED` dynamic entries — the ground truth of "nothing links C". The
//! parser walks the ELF header, the program headers (`PT_LOAD`,
//! `PT_DYNAMIC`) and the dynamic section in safe Rust — no external tool, no
//! unsafe code — and returns the sonames the binary needs, deduplicated and
//! sorted.

use anyhow::{Context, Result, bail};

/// ELF magic: `0x7f` followed by `ELF`.
const ELF_MAGIC: [u8; 4] = [0x7f, b'E', b'L', b'F'];
/// 64-bit object class.
const ELFCLASS64: u8 = 2;
/// Little-endian data encoding.
const ELFDATA2LSB: u8 = 1;

/// Program header type: loadable segment.
const PT_LOAD: u32 = 1;
/// Program header type: dynamic section.
const PT_DYNAMIC: u32 = 2;

/// Dynamic tag: end of the dynamic array.
const DT_NULL: u64 = 0;
/// Dynamic tag: name of a needed library (offset into the string table).
const DT_NEEDED: u64 = 1;
/// Dynamic tag: address of the string table.
const DT_STRTAB: u64 = 5;

/// Size of the fixed-width ELF64 program header, in bytes.
const PROGRAM_HEADER_SIZE: usize = 56;
/// Size of one `Elf64_Dyn` entry, in bytes.
const DYNAMIC_ENTRY_SIZE: u64 = 16;

/// One ELF64 program header, reduced to the fields this parser needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ProgramHeader {
    /// Segment type (`p_type`).
    p_type: u32,
    /// Segment file offset (`p_offset`).
    p_offset: u64,
    /// Segment virtual address (`p_vaddr`).
    p_vaddr: u64,
    /// Segment size in the file (`p_filesz`).
    p_filesz: u64,
}

/// Returns the sonames of the native libraries the given bytes (an ELF64
/// little-endian executable) record in their `DT_NEEDED` entries,
/// deduplicated and sorted.
pub fn needed_libraries(bytes: &[u8]) -> Result<Vec<String>> {
    check_ident(bytes)?;
    let headers = program_headers(bytes)?;
    let dynamic = headers
        .iter()
        .find(|header| header.p_type == PT_DYNAMIC)
        .context("no `PT_DYNAMIC` program header: the file is not a dynamically linked object")?;

    let mut entry_vaddr = dynamic.p_vaddr;
    let entries_end = dynamic.p_vaddr.saturating_add(dynamic.p_filesz);
    let mut strtab_vaddr = None;
    let mut needed_offsets = Vec::new();
    while entry_vaddr < entries_end {
        let entry_offset = to_usize(vaddr_to_offset(&headers, entry_vaddr)?)?;
        let d_tag = read_u64(bytes, entry_offset)?;
        let d_val = read_u64(
            bytes,
            entry_offset.checked_add(8).context("ELF offset overflow")?,
        )?;
        if d_tag == DT_NULL {
            break;
        }
        match d_tag {
            DT_NEEDED => needed_offsets.push(d_val),
            DT_STRTAB => strtab_vaddr = Some(d_val),
            _ => {}
        }
        entry_vaddr = entry_vaddr
            .checked_add(DYNAMIC_ENTRY_SIZE)
            .context("ELF dynamic section address overflow")?;
    }
    let strtab_vaddr = strtab_vaddr.context("the dynamic section has no `DT_STRTAB` entry")?;
    let strtab_offset = to_usize(vaddr_to_offset(&headers, strtab_vaddr)?)?;

    let mut libraries = Vec::new();
    for offset in needed_offsets {
        let start = strtab_offset
            .checked_add(to_usize(offset)?)
            .context("ELF string table offset overflow")?;
        let tail = bytes
            .get(start..)
            .context("truncated ELF file: string table entry out of bounds")?;
        let end = tail
            .iter()
            .position(|byte| *byte == 0)
            .context("unterminated library name in the ELF string table")?;
        libraries.push(String::from_utf8_lossy(&tail[..end]).into_owned());
    }
    libraries.sort();
    libraries.dedup();
    Ok(libraries)
}

/// Checks the ELF identification bytes: magic, 64-bit class, little-endian
/// data encoding.
fn check_ident(bytes: &[u8]) -> Result<()> {
    let ident = bytes
        .get(..16)
        .context("truncated ELF file: no ELF header")?;
    if ident.get(..4) != Some(&ELF_MAGIC[..]) {
        bail!("not an ELF file: bad magic");
    }
    let class = ident[4];
    if class != ELFCLASS64 {
        bail!("not a 64-bit ELF object (class {class})");
    }
    let data = ident[5];
    if data != ELFDATA2LSB {
        bail!("not a little-endian ELF object (data encoding {data})");
    }
    Ok(())
}

/// Parses every program header of the file.
fn program_headers(bytes: &[u8]) -> Result<Vec<ProgramHeader>> {
    let e_phoff = read_u64(bytes, 32)?;
    let e_phentsize = to_usize(u64::from(read_u16(bytes, 54)?))?;
    let e_phnum = to_usize(u64::from(read_u16(bytes, 56)?))?;
    if e_phentsize < PROGRAM_HEADER_SIZE {
        bail!("ELF program header entry size {e_phentsize} is smaller than the ELF64 layout");
    }
    let table_start = to_usize(e_phoff)?;
    let mut headers = Vec::new();
    for index in 0..e_phnum {
        let base = table_start
            .checked_add(
                index
                    .checked_mul(e_phentsize)
                    .context("ELF offset overflow")?,
            )
            .context("ELF offset overflow")?;
        headers.push(ProgramHeader {
            p_type: read_u32(bytes, base)?,
            p_offset: read_u64(bytes, base.checked_add(8).context("ELF offset overflow")?)?,
            p_vaddr: read_u64(bytes, base.checked_add(16).context("ELF offset overflow")?)?,
            p_filesz: read_u64(bytes, base.checked_add(32).context("ELF offset overflow")?)?,
        });
    }
    Ok(headers)
}

/// Translates a virtual address to a file offset through the `PT_LOAD`
/// segment that maps it.
fn vaddr_to_offset(headers: &[ProgramHeader], vaddr: u64) -> Result<u64> {
    headers
        .iter()
        .find(|header| {
            header.p_type == PT_LOAD
                && vaddr >= header.p_vaddr
                && vaddr < header.p_vaddr.saturating_add(header.p_filesz)
        })
        .map(|header| header.p_offset + (vaddr - header.p_vaddr))
        .with_context(|| {
            format!("virtual address {vaddr:#x} is not mapped by any `PT_LOAD` segment")
        })
}

/// Reads a little-endian `u16` at `offset`.
fn read_u16(bytes: &[u8], offset: usize) -> Result<u16> {
    let slice = slice_of(bytes, offset, 2)?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

/// Reads a little-endian `u32` at `offset`.
fn read_u32(bytes: &[u8], offset: usize) -> Result<u32> {
    let slice = slice_of(bytes, offset, 4)?;
    let mut array = [0u8; 4];
    array.copy_from_slice(slice);
    Ok(u32::from_le_bytes(array))
}

/// Reads a little-endian `u64` at `offset`.
fn read_u64(bytes: &[u8], offset: usize) -> Result<u64> {
    let slice = slice_of(bytes, offset, 8)?;
    let mut array = [0u8; 8];
    array.copy_from_slice(slice);
    Ok(u64::from_le_bytes(array))
}

/// Borrows `size` bytes at `offset`, bounds-checked.
fn slice_of(bytes: &[u8], offset: usize, size: usize) -> Result<&[u8]> {
    bytes
        .get(offset..offset.checked_add(size).context("ELF offset overflow")?)
        .context("truncated ELF file")
}

/// Converts a u64 file offset to `usize`, failing on platforms where it
/// would not fit.
fn to_usize(value: u64) -> Result<usize> {
    usize::try_from(value).context("ELF offset too large for this platform")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Base virtual address of the synthetic object.
    const BASE: u64 = 0x400_000;
    /// Size of the fixed-width ELF64 header, in bytes.
    const HEADER_SIZE: usize = 64;

    /// Writes a little-endian `u64` into `bytes` at `offset`.
    fn put_u64(bytes: &mut [u8], offset: usize, value: u64) {
        bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
    }

    /// Writes a little-endian `u32` into `bytes` at `offset`.
    fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    /// Builds a minimal ELF64 executable in memory: one `PT_LOAD` segment
    /// covering the whole file, one `PT_DYNAMIC` segment, a dynamic array of
    /// two `DT_NEEDED`, one `DT_STRTAB` and the final `DT_NULL`, and a string
    /// table.
    fn synthetic_elf() -> Vec<u8> {
        let strtab: &[u8] = b"libc.so.6\0libfoo.so.1\0";
        let phdr_off = HEADER_SIZE;
        let phdr_size = PROGRAM_HEADER_SIZE * 2;
        let dynamic_off = phdr_off + phdr_size;
        let dynamic_size = DYNAMIC_ENTRY_SIZE as usize * 4;
        let strtab_off = dynamic_off + dynamic_size;
        let strtab_vaddr = BASE + strtab_off as u64;
        let total = strtab_off + strtab.len();

        let mut bytes = vec![0u8; total];
        bytes[..4].copy_from_slice(&ELF_MAGIC);
        bytes[4] = ELFCLASS64;
        bytes[5] = ELFDATA2LSB;
        put_u64(&mut bytes, 32, phdr_off as u64); // e_phoff
        bytes[54..56].copy_from_slice(&(PROGRAM_HEADER_SIZE as u16).to_le_bytes()); // e_phentsize
        bytes[56..58].copy_from_slice(&2u16.to_le_bytes()); // e_phnum

        // Program header 0: PT_LOAD mapping the whole file.
        put_u32(&mut bytes, phdr_off, PT_LOAD);
        put_u64(&mut bytes, phdr_off + 8, 0); // p_offset
        put_u64(&mut bytes, phdr_off + 16, BASE); // p_vaddr
        put_u64(&mut bytes, phdr_off + 32, total as u64); // p_filesz
        // Program header 1: PT_DYNAMIC.
        let dynamic_header = phdr_off + PROGRAM_HEADER_SIZE;
        put_u32(&mut bytes, dynamic_header, PT_DYNAMIC);
        put_u64(&mut bytes, dynamic_header + 8, dynamic_off as u64);
        put_u64(&mut bytes, dynamic_header + 16, BASE + dynamic_off as u64);
        put_u64(&mut bytes, dynamic_header + 32, dynamic_size as u64);

        // Dynamic entries: DT_NEEDED(0), DT_NEEDED(10), DT_STRTAB, DT_NULL.
        let mut entry = dynamic_off;
        put_u64(&mut bytes, entry, DT_NEEDED);
        put_u64(&mut bytes, entry + 8, 0);
        entry += DYNAMIC_ENTRY_SIZE as usize;
        put_u64(&mut bytes, entry, DT_NEEDED);
        put_u64(&mut bytes, entry + 8, 10);
        entry += DYNAMIC_ENTRY_SIZE as usize;
        put_u64(&mut bytes, entry, DT_STRTAB);
        put_u64(&mut bytes, entry + 8, strtab_vaddr);
        entry += DYNAMIC_ENTRY_SIZE as usize;
        put_u64(&mut bytes, entry, DT_NULL);
        put_u64(&mut bytes, entry + 8, 0);

        bytes[strtab_off..].copy_from_slice(strtab);
        bytes
    }

    #[test]
    fn needed_libraries_are_parsed() {
        let bytes = synthetic_elf();
        assert_eq!(
            needed_libraries(&bytes).unwrap(),
            vec!["libc.so.6".to_owned(), "libfoo.so.1".to_owned()]
        );
    }

    #[test]
    fn entries_after_dt_null_are_ignored() {
        let mut bytes = synthetic_elf();
        // Append a second dynamic-looking array after everything; the
        // DT_NULL must have ended the walk.
        bytes.extend_from_slice(&[0xffu8; 16]);
        assert_eq!(needed_libraries(&bytes).unwrap().len(), 2);
    }

    #[test]
    fn truncated_file_is_an_error() {
        let bytes = &synthetic_elf()[..20];
        let error = needed_libraries(bytes).unwrap_err().to_string();
        assert!(error.contains("truncated"), "unexpected error: {error}");
    }

    #[test]
    fn bad_magic_is_an_error() {
        let mut bytes = synthetic_elf();
        bytes[0] = 0x00;
        let error = needed_libraries(&bytes).unwrap_err().to_string();
        assert!(error.contains("bad magic"), "unexpected error: {error}");
    }

    #[test]
    fn thirty_two_bit_object_is_an_error() {
        let mut bytes = synthetic_elf();
        bytes[4] = 1;
        let error = needed_libraries(&bytes).unwrap_err().to_string();
        assert!(
            error.contains("not a 64-bit ELF object"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn big_endian_object_is_an_error() {
        let mut bytes = synthetic_elf();
        bytes[5] = 2;
        let error = needed_libraries(&bytes).unwrap_err().to_string();
        assert!(
            error.contains("not a little-endian"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn object_without_dynamic_section_is_an_error() {
        let mut bytes = synthetic_elf();
        // e_phnum = 0: no program headers at all.
        bytes[56..58].copy_from_slice(&0u16.to_le_bytes());
        let error = needed_libraries(&bytes).unwrap_err().to_string();
        assert!(error.contains("PT_DYNAMIC"), "unexpected error: {error}");
    }
}
