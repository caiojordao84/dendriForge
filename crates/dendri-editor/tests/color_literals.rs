//! Color literals stay inside the theme adapter.

use std::fs;
use std::path::Path;

#[test]
fn source_outside_the_adapter_has_no_color_literals() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    walk(&root, &mut files);
    files.sort();
    assert!(!files.is_empty());
    for path in files {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("unknown.rs");
        let src = fs::read_to_string(&path).unwrap_or_default();
        let offense = dendri_editor::color_literal_offense(name, &src);
        assert!(offense.is_none(), "{path:?} contains {offense:?}");
    }
}

fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk(&path, out);
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}
