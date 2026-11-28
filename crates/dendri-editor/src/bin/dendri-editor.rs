//! Native dendriForge workstation. Preferences live in the platform config directory.

fn main() -> eframe::Result<()> {
    if let Some(path) = assets_dir() {
        dendri_editor::set_assets_dir(path);
    }
    let options = eframe::NativeOptions {
        persist_window: false,
        viewport: egui::ViewportBuilder::default()
            .with_title("dendriForge")
            .with_inner_size(egui::vec2(1280.0, 800.0))
            .with_min_inner_size(egui::vec2(640.0, 480.0)),
        ..Default::default()
    };
    eframe::run_native(
        "dendriForge",
        options,
        Box::new(|cc| Ok(Box::new(dendri_editor::DendriEditorApp::try_new(cc)))),
    )
}

fn assets_dir() -> Option<std::path::PathBuf> {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if let Some(path) = arg.strip_prefix("--assets-dir=") {
            return Some(std::path::PathBuf::from(path));
        }
        if arg == "--assets-dir" {
            return args.next().map(std::path::PathBuf::from);
        }
    }
    if std::env::var_os("DENDRIFORGE_ASSETS").is_some() {
        return None;
    }
    if let Some(path) = exe_assets() {
        return Some(path);
    }
    let mut current = std::env::current_dir().ok()?;
    for _ in 0..6 {
        let candidate = current.join("assets");
        if candidate.join("fonts").is_dir() || candidate.join("templates").is_dir() {
            return Some(candidate);
        }
        if !current.pop() {
            break;
        }
    }
    None
}

fn exe_assets() -> Option<std::path::PathBuf> {
    let parent = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let sibling = parent.join("assets");
    if sibling.is_dir() {
        return Some(sibling);
    }
    let nearby = parent.join("../assets");
    if nearby.is_dir() {
        return Some(nearby);
    }
    let repo = parent.join("../../assets");
    if repo.is_dir() {
        return Some(repo);
    }
    None
}
