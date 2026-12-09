//! File › Import from Blueprint: pick the exchange file, the setlist, and
//! what to do with entries the setlist does not have.

use crate::app::App;
use crate::theme;
use egui::RichText;
use mae_core::blueprint::{import, read, Exchange, Import};
use std::path::Path;

pub struct Importing {
    x: Exchange,
    /// Chosen, with what it would do.
    plan: Option<Import>,
}

impl App {
    pub(crate) fn ask_import(&mut self) {
        if !self.dialogs {
            return;
        }
        let d = rfd::FileDialog::new().add_filter("Showtime exchange file", &["json"]);
        if let Some(p) = d.pick_file() {
            self.import_file(&p);
        }
    }

    /// Read `path`; with one setlist it goes on at once.
    pub fn import_file(&mut self, path: &Path) {
        let read = std::fs::read_to_string(path)
            .map_err(|e| format!("{}: {e}", path.display()))
            .and_then(|t| read(&t));
        match read {
            Err(e) => self.say(e, theme::ERROR),
            Ok(x) => {
                let one = x.setlists.len() == 1;
                self.importing = Some(Importing { x, plan: None });
                if one {
                    self.import_setlist(0);
                }
            }
        }
    }

    fn import_setlist(&mut self, n: usize) {
        let (Some(doc), Some(i)) = (&self.doc, &mut self.importing) else {
            return;
        };
        let plan = import(&doc.show, &i.x, n);
        if plan.missing.is_empty() {
            self.importing = None;
            self.take_import(plan.finish(true));
        } else {
            i.plan = Some(plan);
        }
    }

    fn take_import(&mut self, show: mae_core::Show) {
        let Some(doc) = &mut self.doc else { return };
        let before = std::mem::replace(&mut doc.show, show);
        let n = doc.show.songs.len();
        self.edited(before);
        self.say(format!("Imported from Blueprint: {n} entries"), theme::OK);
    }

    pub(crate) fn import_window(&mut self, ctx: &egui::Context) {
        let Some(i) = &self.importing else { return };
        let mut pick = None;
        let mut keep = None;
        let mut cancel = false;
        let r = egui::Modal::new(egui::Id::unique("import")).show(ctx, |ui| {
            ui.set_width(420.0);
            match &i.plan {
                None => {
                    ui.heading("Which setlist?");
                    ui.add_space(6.0);
                    for (n, s) in i.x.setlists.iter().enumerate() {
                        let name = if s.name.trim().is_empty() {
                            "Setlist"
                        } else {
                            s.name.trim()
                        };
                        let songs = s.entries.iter().filter(|e| e.kind == "song").count();
                        if ui.button(format!("{name} ({songs} songs)")).clicked() {
                            pick = Some(n);
                        }
                    }
                }
                Some(p) => {
                    ui.heading("Not in the Blueprint setlist");
                    ui.label("These entries of the show are not in the setlist:");
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical()
                        .max_height(220.0)
                        .show(ui, |ui| {
                            for id in &p.missing {
                                if let Some(s) = p.show.song(*id) {
                                    let t = if s.is_text() {
                                        s.text.lines().next().unwrap_or("Text")
                                    } else {
                                        &s.title
                                    };
                                    ui.label(RichText::new(format!("• {t}")).strong());
                                }
                            }
                        });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("Keep them at the end").clicked() {
                            keep = Some(true);
                        }
                        if ui
                            .button(RichText::new("Remove them").color(theme::ERROR))
                            .clicked()
                        {
                            keep = Some(false);
                        }
                    });
                    ui.label(
                        RichText::new("Undo brings everything back.")
                            .small()
                            .color(theme::MUTED),
                    );
                }
            }
            ui.add_space(6.0);
            if ui.button("Cancel").clicked() {
                cancel = true;
            }
        });
        if cancel || r.should_close() {
            self.importing = None;
        } else if let Some(n) = pick {
            self.import_setlist(n);
        } else if let Some(k) = keep {
            if let Some(p) = self.importing.take().and_then(|i| i.plan) {
                self.take_import(p.finish(k));
            }
        }
    }
}
