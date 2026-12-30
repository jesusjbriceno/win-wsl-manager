//! The Linux guest program is built from `engine/Cargo.toml` and embedded in the Windows
//! executable, ready for the native executor. These tests inspect the embedded bytes without
//! ever running the guest. On non-Windows hosts the package integration check validates the
//! actual cross-built ELF and packaged executable instead.
#![cfg(windows)]

use std::path::PathBuf;

use win_wsl_manager::embedded_guest::GUEST;

fn program_headers(elf: &[u8]) -> Vec<(u32, u32, u64)> {
    assert!(elf.len() >= 64, "the ELF header is truncated");
    let offset = u64::from_le_bytes(elf[32..40].try_into().unwrap()) as usize;
    let entry_size = u16::from_le_bytes(elf[54..56].try_into().unwrap()) as usize;
    let count = u16::from_le_bytes(elf[56..58].try_into().unwrap()) as usize;
    assert_eq!(entry_size, 56, "ELF64 program header size");
    assert!(offset + count * entry_size <= elf.len(), "program headers are cut");
    (0..count)
        .map(|index| {
            let start = offset + index * entry_size;
            let kind = u32::from_le_bytes(elf[start..start + 4].try_into().unwrap());
            let flags = u32::from_le_bytes(elf[start + 4..start + 8].try_into().unwrap());
            let offset = u64::from_le_bytes(elf[start + 8..start + 16].try_into().unwrap());
            (kind, flags, offset)
        })
        .collect()
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|window| window == needle)
}

#[test]
fn the_embedded_guest_is_a_static_x86_64_linux_program() {
    assert!(GUEST.len() > 64 * 1024, "the guest looks empty or truncated: {}", GUEST.len());
    assert_eq!(&GUEST[..4], b"\x7fELF");
    assert_eq!(GUEST[4], 2, "ELF64");
    assert_eq!(GUEST[5], 1, "little endian");
    assert_eq!(u16::from_le_bytes([GUEST[18], GUEST[19]]), 62, "x86_64 machine");
    // A static program has no interpreter to load: musl links everything into it.
    let headers = program_headers(GUEST);
    const PT_INTERP: u32 = 3;
    assert!(
        headers.iter().all(|(kind, _, _)| *kind != PT_INTERP),
        "the guest asks the kernel for a dynamic interpreter"
    );
    assert!(
        headers.iter().any(|(kind, flags, _)| *kind == 1 && flags & 1 != 0),
        "the guest has no executable load segment"
    );
    assert!(
        contains(GUEST, b"wwm-guest 0.1.0") && contains(GUEST, b"WSL_DISTRO_NAME"),
        "the embedded bytes are not the wwm-guest program"
    );
}

#[test]
fn the_embedded_guest_contains_no_folders_of_this_computer() {
    let mut folders: Vec<PathBuf> = Vec::new();
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    folders.push(manifest.clone());
    if let Some(project) = manifest.parent() {
        folders.push(project.to_path_buf());
    }
    if let Some(home) = std::env::var_os("HOME").filter(|value| !value.is_empty()) {
        folders.push(PathBuf::from(home));
    }
    if let Some(cargo_home) = std::env::var_os("CARGO_HOME").filter(|value| !value.is_empty()) {
        folders.push(PathBuf::from(cargo_home));
    }
    let lowered = GUEST.iter().map(u8::to_ascii_lowercase).collect::<Vec<u8>>();
    for folder in folders {
        let text = folder.to_string_lossy().to_lowercase();
        assert!(!text.is_empty());
        assert!(!contains(&lowered, text.as_bytes()), "the guest contains {text}");
        if let Ok(resolved) = folder.canonicalize() {
            let text = resolved.to_string_lossy().to_lowercase();
            assert!(!contains(&lowered, text.as_bytes()), "the guest contains {text}");
        }
    }
}
