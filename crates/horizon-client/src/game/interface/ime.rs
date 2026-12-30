//! Input method (IME) text: committed composition goes to the focused text
//! field through the same sinks the keyboard and `horizon-ctl type` use.
//! The window only asks the OS for an input method while such a field has
//! focus, so movement keys keep arriving as plain key events.
use super::{Game, Screen, books::BookScreen, editor_overlay::EditorOverlay};
use horizon_client::{
    hud::HudBatch,
    preedit::{self, PreeditEvent},
};

impl Game<'_> {
    /// Whether a text box has focus right now (the fields `ime_commit` can fill).
    pub(super) fn text_field_focused(&mut self) -> bool {
        #[cfg(any(target_os = "android", target_os = "ios"))]
        if self.pad.touch.editor_typing() {
            return true;
        }
        if self.dialog_open() {
            return self.dialog_has_text_field();
        }
        // Meridian: a world starting from the title takes no typing, so the phone's keyboard
        // doesn't cover its loading screen (the name or search field keeps its focus till then).
        if self.title_input_active() && self.integrated_starting.is_some() {
            return false;
        }
        if self.title_input_active()
            && let Some(title) = self.title.as_mut()
        {
            // A caret field, an append-only one (`focused_field`), or a game
            // rule's box (`has_caret_field` asks the rules screen itself, and
            // `title_edit` types into it).
            return title.has_caret_field() || title.focused_field().is_some();
        }
        if let Some(editor) = self.active_editor_overlay() {
            return editor == EditorOverlay::Sign
                || matches!(self.book, Some(BookScreen::Edit { .. }));
        }
        match self.screen {
            Screen::Chat | Screen::CommandBlock | Screen::Social => true,
            Screen::DebugOptions => self
                .debug_options
                .as_ref()
                .is_some_and(|s| s.search_focused()),
            // The language list's search, the settings search and the pack
            // screen's search (OptionsUi::typing).
            Screen::Options => self.ui.options.typing() || self.options_waiting_for_key(),
            Screen::WorldOptions => self.world_options_typing(),
            Screen::Creative => self.mod_browser_typing() || self.creative_screen.tab().search,
            Screen::BlockEditor => self.block_editor.as_ref().is_some_and(|s| s.text_focused()),
            Screen::Inventory => {
                self.mod_browser_typing() || self.recipe_search_focused() || self.station_typing()
            }
            _ => false,
        }
    }

    /// Allow the input method only while a text box has focus.
    pub(super) fn sync_ime(&mut self) {
        // On phones focus alone doesn't open the keyboard (screens focus their search or name
        // field as they open): a tap does (`window_handler`'s touch). Losing focus still closes it.
        let want = self.text_field_focused()
            && (self.ime_allowed || !cfg!(any(target_os = "android", target_os = "ios")));
        if want != self.ime_allowed
            && let Some(window) = &self.window
        {
            window.set_ime_allowed(want);
            self.ime_allowed = want;
            // The field lost the focus (or a new one took it): the composition
            // and the candidate window's place belong to the old one.
            self.ime_area = None;
            if !want {
                preedit::reset();
            }
        }
    }

    /// `WindowEvent::Ime(Preedit)`: `KeyboardHandler.textEditing`. The text
    /// still being composed is shown under the focused field's caret.
    pub(super) fn ime_preedit(&mut self, text: &str, cursor: Option<(usize, usize)>) {
        // A letter still being composed is the key a waiting binding takes.
        if self.screen == Screen::Options && self.options_waiting_for_key() {
            self.options_type(text);
            return;
        }
        let taken = self.text_field_focused();
        let event = PreeditEvent::from_winit(text, cursor);
        // ScreenEvent.Preedit.Pre, then the screen's handler (the focused
        // field takes it), then Preedit.Post when no field did.
        let empty = PreeditEvent::default();
        let shown = event.as_ref().unwrap_or(&empty);
        if self.dispatch_preedit_pre_hook(shown) {
            return;
        }
        if taken {
            preedit::set_preedit(event);
        } else {
            preedit::set_preedit(None);
            self.dispatch_preedit_post_hook(shown);
        }
    }

    /// `native_screen_preedit_pre` for the open screen: whether it cancelled.
    /// An empty `event` is a composition that ended. Nothing fires with no
    /// mod listening or no screen open.
    fn dispatch_preedit_pre_hook(&self, event: &PreeditEvent) -> bool {
        let mut canceled = false;
        if mod_api::__private::listened(mod_api::HookId::ScreenPreeditPre)
            && let Some(view) = self.observed_screen_view()
        {
            self.native_screen_preedit_pre(
                &view,
                &event.full_text,
                event.caret_position,
                &event.blocks,
                event.focused_block,
                &mut canceled,
            );
        }
        canceled
    }

    /// `native_screen_preedit_post` for the open screen, as the Pre.
    fn dispatch_preedit_post_hook(&self, event: &PreeditEvent) {
        if mod_api::__private::listened(mod_api::HookId::ScreenPreeditPost)
            && let Some(view) = self.observed_screen_view()
        {
            self.native_screen_preedit_post(
                &view,
                &event.full_text,
                event.caret_position,
                &event.blocks,
                event.focused_block,
            );
        }
    }

    /// With the frame's GUI built: draw the composition over it and move the
    /// input method's candidate window to the caret
    /// (`TextInputManager.setTextInputArea`, in window pixels).
    pub(super) fn flush_ime(&mut self, hud: &mut HudBatch) {
        preedit::draw_overlay(hud, &self.gui.atlas);
        let Some([x0, y0, x1, y1]) = preedit::take_text_input_area() else {
            #[cfg(any(target_os = "android", target_os = "ios"))]
            {
                self.caret_row = None;
                self.touch_tap = None;
            }
            return;
        };
        let scale = hud.scale;
        let x = (x0 * scale).round() as i32;
        let y = (y0 * scale).round() as i32;
        let width = (((x1 - x0) * scale).round() as i32).max(1);
        let height = (((y1 - y0) * scale).round() as i32).max(1);
        #[cfg(any(target_os = "android", target_os = "ios"))]
        {
            self.caret_row = Some([f64::from(y), f64::from(y + height)]);
            self.keyboard_after_tap(f64::from(scale));
        }
        let area = [x, y, width, height];
        if self.ime_area == Some(area) {
            return;
        }
        if let Some(window) = &self.window
            && self.ime_allowed
        {
            window.set_ime_cursor_area(
                winit::dpi::PhysicalPosition::new(x, y),
                winit::dpi::PhysicalSize::new(width as u32, height as u32),
            );
            self.ime_area = Some(area);
        }
    }

    /// Meridian: what the last tap means for the phone's keyboard, judged with the caret this
    /// frame drew (the tap may have moved the focus): on the focused field (`tap_on_field`) the
    /// keyboard opens; anywhere else it goes away. Chat and command blocks keep it: a tap there
    /// picks a suggestion or a link, and Back closes the screen.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    fn keyboard_after_tap(&mut self, scale: f64) {
        let (Some((y, screen)), Some([top, bottom])) = (self.touch_tap.take(), self.caret_row)
        else {
            return;
        };
        let page = matches!(self.book, Some(BookScreen::Edit { signing: false, .. }));
        if screen == self.key_screen() && tap_on_field(y, [top, bottom], page.then_some(scale)) {
            self.show_keyboard();
        } else if self.ime_allowed
            && !matches!(self.screen, Screen::Chat | Screen::CommandBlock)
            && let Some(window) = &self.window
        {
            window.set_ime_allowed(false);
            self.ime_allowed = false;
            self.ime_area = None;
            preedit::reset();
        }
    }

    /// Text the input method committed (`WindowEvent::Ime(Commit)`).
    pub(super) fn ime_commit(&mut self, text: &str) {
        preedit::mark_committed();
        if text.is_empty() {
            return;
        }
        // Dialogs have their own fields; the other topmost prompts take no text.
        if self.prompt_open() && !self.dialog_open() {
            return;
        }
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        // ScreenEvent.CharacterTyped.Pre: the input method's committed text
        // reaches a text box by characters, as a key's own text does, so the
        // open screen hears of each of them first and a cancelled one never
        // reaches the box.
        self.screen_text_each(&text, |game, c| game.ime_type(c));
    }

    /// A committed character into the focused text box.
    fn ime_type(&mut self, text: &str) {
        #[cfg(any(target_os = "android", target_os = "ios"))]
        if self.pad.touch.editor_typing() {
            self.pad.touch.editor_text(text);
            return;
        }
        if !self.text_field_focused() {
            return;
        }
        if self.dialog_type(text) {
            return;
        }
        if self.title_input_active() {
            self.title_edit(Some(text), false);
        } else if let Some(editor) = self.active_editor_overlay() {
            self.editor_input(editor, None, Some(text));
        } else {
            match self.screen {
                Screen::Chat => self.chat_type(text),
                Screen::CommandBlock => self.command_block_type(text),
                Screen::Social => self.social_type(text),
                Screen::DebugOptions => self.debug_options_type(text),
                Screen::Options => self.options_type(text),
                Screen::WorldOptions => self.world_options_text(Some(text)),
                Screen::BlockEditor => self.block_editor_type(text),
                Screen::Inventory | Screen::Creative if self.mod_browser_typing() => {
                    self.mod_browser_text(Some(text), false)
                }
                Screen::Creative => self.creative_search_edit(Some(text)),
                Screen::Inventory if self.recipe_search_focused() => {
                    self.recipe_text(Some(text), false)
                }
                Screen::Inventory => self.station_text(Some(text), false),
                _ => {}
            }
        }
    }
}

/// Whether a tap at height `y` is on the focused field: within a line's height of its caret line
/// `top..bottom`, or anywhere on a book's page (`book`: the GUI scale), which is one field however
/// little is written on it.
#[cfg(any(target_os = "android", target_os = "ios", test))]
fn tap_on_field(y: f64, [top, bottom]: [f64; 2], book: Option<f64>) -> bool {
    let slack = bottom - top;
    book.is_some_and(|scale| (32.0 * scale..158.0 * scale).contains(&y))
        || (top - slack..=bottom + slack).contains(&y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tap_in_the_middle_of_an_empty_book_page_is_on_the_field() {
        // The caret of an empty page sits on its first line (GUI y 31 to 41, scale 2).
        let first_line = [62.0, 82.0];
        assert!(tap_on_field(190.0, first_line, Some(2.0)));
        assert!(!tap_on_field(190.0, first_line, None));
        assert!(tap_on_field(95.0, first_line, None));
        assert!(!tap_on_field(330.0, first_line, Some(2.0)));
    }
}
