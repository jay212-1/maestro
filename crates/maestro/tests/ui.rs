//! UI tests. `MAESTRO_SHOTS=<folder>` saves pictures.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use maestro::{App, Mode};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;

/// All tests share one settings folder (never the real one).
fn config() {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap().keep();
        std::env::set_var("MAESTRO_CONFIG_DIR", &dir);
        dir
    });
}

fn harness() -> Harness<'static, App> {
    config();
    let mut app = App::new(&egui::Context::default(), None, false);
    app.dialogs = false;
    let mut b = Harness::builder().with_size(egui::vec2(1280.0, 800.0));
    if std::env::var_os("MAESTRO_SHOTS").is_some() {
        b = b.wgpu();
    }
    let mut h = b.build_ui_state(
        |ui, app: &mut App| {
            maestro::theme::apply(ui.ctx());
            app.logic(ui.ctx());
            app.ui_root(ui);
        },
        app,
    );
    settle(&mut h);
    h
}

fn settle(h: &mut Harness<'static, App>) {
    for _ in 0..4 {
        h.step();
    }
}

fn shot(h: &mut Harness<'static, App>, name: &str) {
    if let Some(dir) = std::env::var_os("MAESTRO_SHOTS").map(PathBuf::from) {
        let _ = std::fs::create_dir_all(&dir);
        h.render()
            .unwrap()
            .save(dir.join(format!("{name}.png")))
            .unwrap();
    }
}

#[test]
fn start_page() {
    let mut h = harness();
    h.get_by_label("New show");
    h.get_by_label("Open show");
    shot(&mut h, "start");
}

#[test]
fn edits_are_saved_and_show_mode_locks() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness();
    h.state_mut().create(&dir.path().join("Tour 1.5"));
    settle(&mut h);
    let path = dir.path().join("Tour 1.5.maestro");
    assert!(path.is_file());

    h.state_mut().doc.as_mut().unwrap().dirty = false;
    let notes = h.get_by_role_and_label(egui::accesskit::Role::MultilineTextInput, "Notes");
    notes.click();
    notes.type_text("Doors at seven");
    settle(&mut h);
    std::thread::sleep(Duration::from_millis(900));
    settle(&mut h);
    assert_eq!(mae_core::file::load(&path).unwrap().notes, "Doors at seven");
    shot(&mut h, "edit");

    h.get_by_label("SHOW").click();
    settle(&mut h);
    assert_eq!(h.state().mode, Mode::Show);
    h.get_by_role_and_label(egui::accesskit::Role::MultilineTextInput, "Notes")
        .type_text("oops");
    settle(&mut h);
    assert_eq!(h.state().doc.as_ref().unwrap().show.notes, "Doors at seven");

    // Leaving asks first.
    h.get_by_label("EDIT").click();
    settle(&mut h);
    assert_eq!(h.state().mode, Mode::Show);
    shot(&mut h, "leave-show");
    h.get_by_label("Stay in show mode").click();
    settle(&mut h);
    assert_eq!(h.state().mode, Mode::Show);
    h.get_by_label("EDIT").click();
    settle(&mut h);
    h.get_by_label("Leave show mode").click();
    settle(&mut h);
    assert_eq!(h.state().mode, Mode::Edit);
}

#[test]
fn a_show_that_cannot_be_saved_stays_open() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness();
    h.state_mut().create(&dir.path().join("A.maestro"));
    let doc = h.state_mut().doc.as_mut().unwrap();
    doc.dirty = true;
    // A file where the folder should be.
    std::fs::write(dir.path().join("x"), "").unwrap();
    doc.path = dir.path().join("x/A.maestro");
    let other = dir.path().join("B.maestro");
    mae_core::file::save(&mae_core::Show::default(), &other).unwrap();
    h.state_mut().open(&other);
    let doc = h.state().doc.as_ref().unwrap();
    assert!(doc.dirty && doc.path.ends_with("x/A.maestro"));
}
