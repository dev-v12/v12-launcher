//! Which build in `latest.json` fits this computer.
//!
//! Builds are keyed `<os>-<arch>`: `macos-aarch64`, `macos-x86_64`, `macos-universal`,
//! `windows-x86_64`, `windows-aarch64`, `linux-x86_64`, `linux-aarch64`.

/// The build keys this computer can run, best first (native before emulated).
pub fn build_keys() -> Vec<&'static str> {
    keys_for(std::env::consts::OS, std::env::consts::ARCH)
}

pub fn keys_for(os: &str, arch: &str) -> Vec<&'static str> {
    match (os, arch) {
        ("macos", "aarch64") => vec!["macos-aarch64", "macos-universal", "macos-x86_64"],
        ("macos", "x86_64") => vec!["macos-x86_64", "macos-universal"],
        ("windows", "x86_64") => vec!["windows-x86_64"],
        // Windows 11 on Arm runs x64 programs too.
        ("windows", "aarch64") => vec!["windows-aarch64", "windows-x86_64"],
        ("linux", "x86_64") => vec!["linux-x86_64"],
        ("linux", "aarch64") => vec!["linux-aarch64"],
        _ => Vec::new(),
    }
}

/// Every key the release tool accepts.
pub const ALL_KEYS: &[&str] = &[
    "macos-aarch64",
    "macos-x86_64",
    "macos-universal",
    "windows-x86_64",
    "windows-aarch64",
    "linux-x86_64",
    "linux-aarch64",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apple_silicon_prefers_native_then_universal_then_rosetta() {
        assert_eq!(
            keys_for("macos", "aarch64"),
            ["macos-aarch64", "macos-universal", "macos-x86_64"]
        );
        assert!(
            keys_for("macos", "x86_64")
                .iter()
                .all(|k| *k != "macos-aarch64")
        );
    }
}
