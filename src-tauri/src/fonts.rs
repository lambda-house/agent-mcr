//! The monospaced font families installed on this computer, offered for the
//! terminal font in Settings → Terminal.

/// The families of the monospaced faces, each once (the first spelling wins),
/// sorted without regard to case. A name that starts with a dot is one of
/// macOS's hidden system fonts, which a page cannot ask for by name.
fn monospace_families<'a>(faces: impl IntoIterator<Item = (&'a str, bool)>) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for (family, monospaced) in faces {
        let family = family.trim();
        if !monospaced || family.is_empty() || family.starts_with('.') {
            continue;
        }
        if !names.iter().any(|known| known.eq_ignore_ascii_case(family)) {
            names.push(family.to_string());
        }
    }
    names.sort_by_key(|name| name.to_lowercase());
    names
}

/// Whether a face's digits, letters and space all advance the same: what a
/// terminal needs. The font's fixed-pitch flag decides nothing: Monaco sets
/// none, and GB18030 Bitmap sets it with no Latin letters to draw.
fn even_advances(data: &[u8], index: u32) -> bool {
    let Ok(face) = ttf_parser::Face::parse(data, index) else { return false };
    let mut first = None;
    for c in ['0', 'i', 'l', 'm', 'M', 'W', ' '] {
        let Some(advance) = face.glyph_index(c).and_then(|glyph| face.glyph_hor_advance(glyph)) else { return false };
        if advance == 0 || first.is_some_and(|width| width != advance) {
            return false;
        }
        first = Some(advance);
    }
    true
}

/// Reads the system's font folders, and the user's: on Linux the ones
/// fontconfig names. Each face's English family name, monospaced when its
/// glyphs are.
pub fn installed_monospace() -> Vec<String> {
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    monospace_families(db.faces().filter_map(|face| {
        let (name, _) = face.families.first()?;
        Some((name.as_str(), db.with_face_data(face.id, even_advances).unwrap_or(false)))
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_monospaced_families_once_sorted_without_hidden_ones() {
        let faces = [
            ("Menlo", true),
            ("Helvetica", false),
            ("Fira Code", true),
            ("Fira Code", true),
            ("fira code", true),
            (".SF NS Mono", true),
            ("  ", true),
            ("andale Mono", true),
            ("Times", false),
        ];
        assert_eq!(monospace_families(faces), ["andale Mono", "Fira Code", "Menlo"]);
    }

    #[test]
    fn reads_no_advances_from_what_is_not_a_font() {
        assert!(!even_advances(b"", 0));
        assert!(!even_advances(b"not a font at all", 0));
    }

    // Fonts every Mac has: the glyphs decide, not the fixed-pitch flag
    #[cfg(target_os = "macos")]
    #[test]
    fn tells_monospaced_faces_by_their_glyphs() {
        let advances = |path: &str| even_advances(&std::fs::read(path).expect(path), 0);
        assert!(advances("/System/Library/Fonts/Monaco.ttf"), "Monaco sets no fixed-pitch flag but is monospaced");
        assert!(advances("/System/Library/Fonts/Menlo.ttc"));
        assert!(!advances("/System/Library/Fonts/Helvetica.ttc"));
        assert!(!advances("/System/Library/Fonts/Supplemental/NISC18030.ttf"), "GB18030 Bitmap sets the flag but has no Latin letters");
        let names = installed_monospace();
        for (name, listed) in [("Monaco", true), ("Menlo", true), ("Helvetica", false), ("GB18030 Bitmap", false)] {
            assert_eq!(names.iter().any(|n| n == name), listed, "{name} in {names:?}");
        }
    }

    #[test]
    fn scans_the_system_without_failing() {
        // What is installed differs from one computer to another: only the shape is checked
        let names = installed_monospace();
        assert!(names.iter().all(|name| !name.is_empty() && !name.starts_with('.')));
        let mut sorted = names.clone();
        sorted.sort_by_key(|name| name.to_lowercase());
        assert_eq!(names, sorted);
    }
}
