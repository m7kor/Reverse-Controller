//! Notices travel inside the standalone executable and are installed beside it.
use std::path::Path;

pub const FILES: &[(&str, &str)] = &[
    ("LICENSE.txt", include_str!("../LICENSE")),
    ("NOTICE.txt", include_str!("../NOTICE")),
    (
        "THIRD-PARTY-NOTICES.txt",
        include_str!("../assets/THIRD-PARTY-NOTICES.txt"),
    ),
];

pub fn write_to(directory: &Path) -> std::io::Result<()> {
    for (name, text) in FILES {
        crate::storage::write_atomic(&directory.join(name), text.as_bytes())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn standalone_notices_can_be_written_without_an_installer() {
        let dir = std::env::temp_dir().join(format!("cc-notices-{}", std::process::id()));
        write_to(&dir).unwrap();
        assert!(std::fs::read_to_string(dir.join("LICENSE.txt"))
            .unwrap()
            .contains("PolyForm"));
        assert!(std::fs::read_to_string(dir.join("THIRD-PARTY-NOTICES.txt"))
            .unwrap()
            .contains("License expression:"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
