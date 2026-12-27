//! Keys that work in the window. Which key does what lives in [`crate::shortcuts`].

use eframe::egui;

use crate::App;

impl App {
    /// Keys that work in the window, unless something is being typed (Save and the command
    /// palette still do).
    pub(crate) fn keys(&mut self, ui: &egui::Ui) {
        // Enter repeats a tool started by a click as much as one started by its key.
        if let Some(id) = self.model.repeat_asked.take() {
            self.last_repeat = Some(id);
        }
        self.menu_keys(ui.ctx());
        self.follow_panel(ui.ctx());
        // A modal dialog takes the keyboard: its own Enter and Escape are all that work.
        // Dialogs are drawn before this, so the key that closed one is still here in that
        // frame: Enter in the New dialog must not also repeat the last command (#649).
        let open = self.dialog_open();
        if std::mem::replace(&mut self.dialog_was_open, open) || open {
            return;
        }
        self.plane_key(ui);
        crate::shortcuts::keys(self, ui);
    }

    /// While a 3D sketch tool is drawing, Tab turns the drawing plane and does nothing else.
    /// This runs before anything is laid out, so that the focus does not move as well (#709).
    fn plane_key(&mut self, ui: &egui::Ui) {
        let focused = ui.ctx().memory(|memory| memory.focused()).is_some();
        if focused || self.palette.is_open() {
            return;
        }
        if let Some(editor) = &mut self.model.sketch.space
            && editor.tool.is_some()
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Tab))
        {
            editor.plane = editor.plane.next();
            ui.ctx()
                .memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
        }
    }

    /// A feature panel opened from the keyboard takes it, so that Tab goes into the panel
    /// and not round the whole window first. A click leaves nothing focused, and no outline.
    fn follow_panel(&mut self, ctx: &egui::Context) {
        let editing = self.model.editing.is_some();
        if editing && !self.was_editing && self.had_focus {
            self.panel_keys.go(crate::Pane::Features);
        }
        self.was_editing = editing;
        self.had_focus = ctx.memory(|memory| memory.focused()).is_some();
    }

    /// Closes the menu after an entry of it was chosen with the keyboard, as a click does.
    /// egui closes it only for the pointer. An entry that opens a submenu keeps it.
    fn menu_keys(&mut self, ctx: &egui::Context) {
        if let Some((entry, waited)) = self.chosen_entry.take() {
            if waited < 1 {
                self.chosen_entry = Some((entry, waited + 1));
                ctx.request_repaint();
            } else {
                let submenu = egui::containers::menu::SubMenu::id_from_widget_id(entry);
                let layer = egui::LayerId::new(egui::Order::Foreground, submenu);
                if !ctx.memory(|memory| memory.areas().visible_last_frame(&layer)) {
                    egui::Popup::close_all(ctx);
                }
            }
        }
        if !egui::Popup::is_any_open(ctx) {
            return;
        }
        let pressed = ctx.input(|input| {
            input.key_pressed(egui::Key::Enter) || input.key_pressed(egui::Key::Space)
        });
        let entry = ctx
            .memory(|memory| memory.focused())
            .and_then(|id| ctx.read_response(id))
            .filter(|widget| widget.layer_id.order == egui::Order::Foreground);
        if pressed && let Some(entry) = entry {
            self.chosen_entry = Some((entry.id, 0));
        }
    }
}

/// A widget's right-click menu, which Shift+F10 also opens while the keyboard is on the
/// widget (the Windows key for it).
pub(crate) fn context_menu(response: &egui::Response, content: impl FnOnce(&mut egui::Ui)) {
    let ctx = response.ctx.clone();
    let id = egui::Popup::default_response_id(response);
    let flag = id.with("by key");
    let asked = response.has_focus()
        && ctx.input_mut(|input| input.consume_key(egui::Modifiers::SHIFT, egui::Key::F10));
    if asked {
        ctx.data_mut(|data| data.insert_temp(flag, true));
    }
    let open = egui::Popup::is_id_open(&ctx, id);
    let pointer = response.secondary_clicked();
    let by_key = !pointer && ctx.data(|data| data.get_temp::<bool>(flag)) == Some(true);
    let mut popup = egui::Popup::context_menu(response);
    if by_key && (asked || open) {
        // Beside the widget, as there may be no pointer to open it at.
        popup = popup
            .open_memory(asked.then_some(egui::SetOpenCommand::Bool(true)))
            .at_position(response.rect.left_bottom());
    } else {
        ctx.data_mut(|data| data.remove::<bool>(flag));
    }
    popup.show(content);
}
