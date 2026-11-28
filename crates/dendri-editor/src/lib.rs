//! Workstation shell. Colors are converted only in [`theme`].

mod app;
mod keymap;
mod prefs;
mod session;
mod theme;

pub use app::DendriEditorApp;

pub fn set_assets_dir(path: std::path::PathBuf) {
    DendriEditorApp::set_assets_dir(path);
}
pub use theme::color_literal_offense;
