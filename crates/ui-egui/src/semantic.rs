//! Optional native service. Exact search keeps its own list, selection and keyboard navigation.
use crate::*;

#[derive(Clone, Copy)]
pub enum SemanticAction {
    Poll,
    Enable,
    Download,
    Disable,
    Clear,
}

#[derive(Clone)]
pub struct SemanticHit {
    pub key: MessageKey,
    pub sender: String,
    pub subject: String,
    pub snippet: String,
}

#[derive(Clone, Default)]
pub struct SemanticView {
    pub enabled: bool,
    pub needs_model: bool,
    pub download: Option<(u64, u64)>,
    pub running: bool,
    pub failed: bool,
    pub memory_only: bool,
    pub limited: bool,
    pub processed: usize,
    pub total: usize,
    pub hits: std::sync::Arc<[SemanticHit]>,
}

impl MailApp {
    pub(crate) fn semantic_menu(&mut self, ui: &mut Ui) {
        let Some(state) = self.services.semantic(&self.session, SemanticAction::Poll) else { return };
        ui.separator();
        if ui.selectable_label(state.enabled, tl!("Semantic search")).clicked() {
            self.services.semantic(&self.session, if state.enabled { SemanticAction::Disable } else { SemanticAction::Enable });
            ui.close();
        }
        ui.weak(tl!("Local only · Current mailbox"));
        if ui.button(tl!("Clear semantic index")).clicked() {
            self.services.semantic(&self.session, SemanticAction::Clear);
            ui.close();
        }
    }

    pub(crate) fn semantic_panel(&mut self, ui: &mut Ui, acts: &mut Vec<Action>) {
        self.ui.semantic_visible = false;
        let Some(state) = self.services.semantic(&self.session, SemanticAction::Poll) else { return };
        if state.running {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
        if state.enabled && state.needs_model && self.session.module == Module::Mail {
            egui::Panel::top("semantic-download").show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(tl!("Semantic search"));
                    ui.label("Multilingual E5 Small · GitHub · 488 MB");
                    if state.failed {
                        ui.colored_label(self.ui.tokens.danger, tl!("Failed"));
                    }
                    if let Some((done, total)) = state.download {
                        ui.spinner();
                        ui.label(format!("{} / {} MB", done / 1_000_000, total / 1_000_000));
                    } else if ui.button(tl!("Download")).clicked() {
                        self.services.semantic(&self.session, SemanticAction::Download);
                    }
                    if ui.button(tl!("Cancel")).clicked() {
                        self.services.semantic(&self.session, SemanticAction::Disable);
                    }
                });
            });
            return;
        }
        if !state.enabled
            || self.session.module != Module::Mail
            || self.session.search.as_ref().is_none_or(|(q, _)| q != &self.ui.search_text)
            || (!state.running && !state.failed && state.hits.is_empty() && state.total == 0)
        {
            return;
        }
        self.ui.semantic_visible = !state.hits.is_empty() || state.running;
        let t = self.ui.tokens;
        egui::Panel::top("semantic-results").frame(egui::Frame::new().fill(t.surface).inner_margin(egui::Margin::symmetric(12, 4))).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(tl!("Semantic search")).font(theme::semibold(crate::sizes::BODY)).color(t.accent));
                if state.failed {
                    ui.colored_label(t.danger, tl!("Failed"));
                } else if state.running {
                    ui.spinner();
                    ui.weak(tl!("Searching…"));
                }
                if state.total > 0 {
                    ui.weak(format!("{} / {}{}", state.processed, state.total, if state.limited { "+" } else { "" }));
                }
                if state.memory_only {
                    ui.weak(tl!("Memory only"));
                }
                if ui.small_button(if state.running { tl!("Stop") } else { tl!("Off") }).clicked() {
                    self.services.semantic(&self.session, SemanticAction::Disable);
                }
            });
            let height = (ui.ctx().content_rect().height() * 0.16).min(132.);
            egui::ScrollArea::vertical().id_salt("semantic-hits").max_height(height).show(ui, |ui| {
                for hit in state.hits.iter() {
                    let r = ui.push_id(&hit.key, |ui| hit_row(ui, hit, &t)).inner;
                    if r.on_hover_text(format!("{}\n{}", hit.key.folder, hit.snippet)).clicked() {
                        acts.push(Action::Run("message.reveal", json!({"key":hit.key.to_id()})));
                    }
                }
            });
        });
    }
}

/// Keep names and subjects aligned while the body excerpt takes the remaining space.
fn hit_row(ui: &mut Ui, hit: &SemanticHit, t: &theme::Tokens) -> egui::Response {
    let width = ui.available_width();
    let (row, response) = ui.allocate_exact_size(vec2(width, crate::sizes::PANE_CONTROL_H), Sense::click());
    widgets::named(ui, &response, &format!("{} · {} — {}", hit.sender, hit.subject, hit.snippet), true, None);
    if ui.is_rect_visible(row) {
        let p = ui.painter();
        let mirror = bidi::Mirror::new(row);
        if response.hovered() || response.has_focus() {
            p.rect_filled(row, crate::sizes::CONTROL_RADIUS, t.accent_soft);
        }
        let icon = egui::Rect::from_center_size(egui::pos2(row.left() + 12., row.center().y), vec2(16., 16.));
        icons::paint(p, mirror.rect(icon), Icon::Unread, t.accent);
        let column = |text: &str, x: f32, w: f32, font, color| {
            if w < 8. {
                return;
            }
            let galley = widgets::one_line(ui, text, font, color, w);
            let pos = egui::pos2(mirror.start(row.left() + x, galley.size().x), row.center().y - galley.size().y / 2.);
            p.galley(pos, galley, color);
        };
        let sender = (width * 0.21).min(200.);
        let subject = if width > 620. { (width * 0.34).min(440.) } else { width - sender - 32. };
        column(&hit.sender, 30., sender - 10., theme::regular(crate::sizes::BODY), t.text);
        column(&hit.subject, 30. + sender, subject - 10., theme::semibold(crate::sizes::BODY), t.text);
        let preview = 30. + sender + subject;
        column(&hit.snippet, preview, width - preview - 8., theme::regular(crate::sizes::CAPTION), t.dim);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{app, click_named, frame, named};
    use std::path::{Path, PathBuf};

    struct Local(SemanticView);
    impl crate::Services for Local {
        fn clock(&self) -> (i64, i32) {
            (1_791_979_200, 0)
        }
        fn pick_files(&mut self) -> Vec<PathBuf> {
            Vec::new()
        }
        fn save_path(&mut self, _: &str) -> Option<PathBuf> {
            None
        }
        fn open_path(&mut self, _: &Path) -> Result<(), String> {
            Err("no external files".into())
        }
        fn semantic(&mut self, _: &Session, action: SemanticAction) -> Option<SemanticView> {
            match action {
                SemanticAction::Download => self.0.download = Some((0, 488_000_000)),
                SemanticAction::Enable => self.0.enabled = true,
                SemanticAction::Clear | SemanticAction::Disable => self.0.enabled = false,
                _ => {}
            }
            Some(self.0.clone())
        }
    }

    #[test]
    fn a_missing_model_needs_a_separate_download_click() {
        let (mut a, _) = app("model-choice");
        a.services = Box::new(Local(SemanticView { needs_model: true, ..Default::default() }));
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        frame(&ctx, &mut a, vec![]);
        click_named(&ctx, &mut a, "Semantic search");
        frame(&ctx, &mut a, vec![]);
        assert!(a.services.semantic(&a.session, SemanticAction::Poll).unwrap().download.is_none());
        click_named(&ctx, &mut a, "Download");
        assert!(a.services.semantic(&a.session, SemanticAction::Poll).unwrap().download.is_some());
        click_named(&ctx, &mut a, "Cancel");
        assert!(!a.services.semantic(&a.session, SemanticAction::Poll).unwrap().enabled);
    }

    #[test]
    fn optional_results_reveal_the_message_from_an_empty_keyword_list() {
        let (mut a, _) = app("local-meaning");
        let key = a.session.list[0].key.clone();
        a.services = Box::new(Local(SemanticView {
            hits: vec![SemanticHit { key: key.clone(), sender: "Print Shop".into(), subject: "Proof".into(), snippet: "Review".into() }].into(),
            processed: 1,
            total: 1,
            ..Default::default()
        }));
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let size = egui::vec2(1280., 800.);
        a.run("search.run", json!({"query":"paraphrase","scope":"current"}));
        for _ in 0..4 {
            frame(&ctx, &mut a, vec![]);
        }
        assert!(a.session.list.is_empty());
        let button = |a: &mut MailApp| {
            named(&ctx, a, size).into_iter().find(|n| n.label.as_deref().is_some_and(|l| l.contains("Print Shop") && l.contains("Proof")))
        };
        assert!(button(&mut a).is_none());
        click_named(&ctx, &mut a, "Semantic search");
        frame(&ctx, &mut a, vec![]);
        assert!(a.ui.search_focused);
        assert_eq!(a.ui.search_text, "paraphrase");
        assert!(button(&mut a).is_some());
        click_named(&ctx, &mut a, "Semantic search");
        assert!(button(&mut a).is_none());
        assert_eq!(a.ui.search_text, "paraphrase");
        click_named(&ctx, &mut a, "Semantic search");
        for _ in 0..2 {
            frame(&ctx, &mut a, vec![]);
        }
        let label = button(&mut a).and_then(|n| n.label).expect("accessible semantic result");
        click_named(&ctx, &mut a, &label);
        frame(&ctx, &mut a, vec![]);
        assert_eq!(&a.session.reading.as_ref().expect("message opened").key, &key);
    }
}
