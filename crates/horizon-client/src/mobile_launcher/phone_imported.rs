//! Android portrait Imported management. Receipts are not inferred from installed files.
use std::{cell::Cell, collections::BTreeSet};
use super::contour_icons::{self as contour, Icon};
use super::{Action, ButtonId, Canvas, MobileLauncher, Route, VANILLA};
use super::phone_page_header::HEIGHT as PAGE_HEADER_HEIGHT;
use super::widgets::{HitRect, Tone, draw_button, draw_icon_check, palette, truncate_to_fit};
use crate::{launcher_backend::i18n::tr, ui_theme::Face};

const TAP: f32 = 48.0;
const ROW: f32 = 64.0;
const SHIFT: f32 = 34.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ReceiptKind { Pack, Shader, Mod }

#[derive(Clone)]
pub(super) struct ReceiptRow {
    pub key: String, // Opaque receipt identity within State.owner; never a path.
    pub label: String,
    pub kind: ReceiptKind,
    pub removable: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Command {
    Open, Back, Import, Select, Cancel, Toggle(usize), Options(usize), SelectOne(usize),
    AskRemove, ConfirmRemove,
}

#[derive(PartialEq, Eq)]
enum Mode { Browse, Options(usize), Select, Confirm(Vec<String>) }

pub(super) struct State {
    owner: String,
    rows: Vec<ReceiptRow>,
    selected: BTreeSet<String>,
    mode: Mode,
    scroll: Cell<f32>,
    max_scroll: Cell<f32>,
}

impl State {
    fn new(owner: String, rows: Vec<ReceiptRow>) -> Self {
        // Duplicate receipt keys cannot safely identify two rows; omit both.
        let mut seen = BTreeSet::new();
        let duplicates: BTreeSet<_> = rows.iter().filter_map(|r| {
            (!seen.insert(r.key.clone())).then(|| r.key.clone())
        }).collect();
        let rows = rows.into_iter().filter(|r| !r.key.is_empty() && !duplicates.contains(&r.key)).collect();
        Self { owner, rows, selected: BTreeSet::new(), mode: Mode::Browse,
            scroll: Cell::new(0.0), max_scroll: Cell::new(0.0) }
    }

    fn back(&mut self) -> bool {
        match self.mode {
            Mode::Browse => return false,
            Mode::Confirm(_) => self.mode = Mode::Select,
            _ => { self.mode = Mode::Browse; self.selected.clear(); }
        }
        true
    }

    fn select(&mut self, command: Command) {
        match command {
            Command::Select if self.mode == Mode::Browse
                && self.rows.iter().any(|r| r.removable) => self.mode = Mode::Select,
            Command::Options(i) if self.mode == Mode::Browse && i < self.rows.len() => self.mode = Mode::Options(i),
            Command::SelectOne(i) if self.mode == Mode::Options(i)
                && self.rows.get(i).is_some_and(|r| r.removable) => {
                self.mode = Mode::Select;
                self.selected.insert(self.rows[i].key.clone());
            }
            Command::Toggle(i) if self.mode == Mode::Select => {
                if let Some(row) = self.rows.get(i).filter(|r| r.removable)
                    && !self.selected.remove(&row.key)
                {
                    self.selected.insert(row.key.clone());
                }
            }
            Command::AskRemove if self.mode == Mode::Select && !self.selected.is_empty() => {
                self.mode = Mode::Confirm(self.selected.iter().cloned().collect());
            }
            Command::Cancel => { self.back(); }
            // The removal itself is `click_phone_imported`'s, which has the backend.
            Command::ConfirmRemove if matches!(self.mode, Mode::Confirm(_)) => {
                self.back();
            }
            _ => {}
        }
    }

    pub(super) fn scroll(&self, dy: f32) {
        if matches!(self.mode, Mode::Browse | Mode::Select) {
            self.scroll.set((self.scroll.get() - dy).clamp(0.0, self.max_scroll.get()));
        }
    }

    fn row(&self, i: usize, x: f32, y: f32, w: f32) -> (f32, Option<HitRect>) {
        let picking = self.mode == Mode::Select;
        let hit = if picking {
            self.rows.get(i).filter(|r| r.removable).map(|_| rect(Command::Toggle(i), x, y, TAP, ROW))
        } else if self.mode == Mode::Browse {
            Some(rect(Command::Options(i), x + w - TAP, y, TAP, ROW))
        } else { None };
        (x + if picking { SHIFT } else { 0.0 }, hit)
    }
}

fn rect(c: Command, x: f32, y: f32, w: f32, h: f32) -> HitRect {
    HitRect { id: ButtonId::PhoneImported(c), x, y, w, h }
}

impl MobileLauncher {
    // Integration seam: a future owner-scoped receipt inventory can replace this
    // empty answer. Do not use ProfileMod.local or directory names as provenance.
    /// The mods imported from a file. Packs and shaders aren't listed: nothing records their import.
    fn imported_receipts(&self, owner: &str) -> Vec<ReceiptRow> {
        self.backend.mods(owner).into_iter()
            .filter(|m| m.local && !m.builtin)
            .map(|m| ReceiptRow { key: m.info.id, label: m.info.name, kind: ReceiptKind::Mod, removable: true })
            .collect()
    }

    pub(super) fn can_show_phone_imported(&self, w: f32, h: f32) -> bool {
        self.android_add_sheet_enabled() && w < h && self.route == Route::Home
            && self.profile_detail && self.running_since.is_none()
    }

    fn imported_owner_is_current(&self, state: &State) -> bool {
        state.owner != VANILLA && self.backend.selected_profile() == state.owner
            && self.backend.profiles().iter().any(|p| p.id == state.owner)
    }

    /// After a file transfer: the open page may have just imported a mod.
    pub(super) fn refresh_imported(&mut self) {
        if let Some(owner) = self.phone_imported.as_ref().map(|s| s.owner.clone()) {
            self.phone_imported = Some(State::new(owner.clone(), self.imported_receipts(&owner)));
        }
    }

    pub(super) fn phone_imported_back(&mut self) -> bool {
        let Some(state) = &mut self.phone_imported else { return false };
        if std::mem::take(&mut self.installed_import_open) { return true; }
        if !state.back() { self.phone_imported = None; }
        true
    }

    pub(super) fn click_phone_imported(
        &mut self, id: Option<ButtonId>, width: f32, height: f32,
    ) -> Option<Action> {
        if !self.can_show_phone_imported(width, height)
            || self.phone_imported.as_ref().is_some_and(|s| !self.imported_owner_is_current(s))
        {
            self.phone_imported = None;
            self.installed_import_open = false;
            return None;
        }
        if matches!(id, Some(ButtonId::PhoneImported(Command::Open))) && self.phone_imported.is_none() {
            let owner = self.backend.selected_profile();
            if owner != VANILLA && self.backend.profiles().iter().any(|p| p.id == owner) {
                self.installed_import_open = false;
                self.phone_imported = Some(State::new(owner.clone(), self.imported_receipts(&owner)));
            }
            return None;
        }
        if self.phone_imported.is_none() { return None; }
        if self.installed_import_open {
            return match id {
                Some(id @ (ButtonId::ImportFile(_) | ButtonId::CloseInstalledImport)) => self.handle_button(id),
                _ => None,
            };
        }
        match id {
            Some(ButtonId::PhoneImported(Command::Back)) => { self.phone_imported_back(); }
            Some(ButtonId::PhoneImported(Command::Import))
                if self.phone_imported.as_ref().is_some_and(|s| s.mode == Mode::Browse) && !self.file_busy =>
            {
                return self.handle_button(ButtonId::OpenInstalledImport);
            }
            Some(ButtonId::PhoneImported(Command::ConfirmRemove)) if !self.file_busy => {
                let Some(State { owner, mode: Mode::Confirm(keys), .. }) = &self.phone_imported else { return None };
                let (owner, keys) = (owner.clone(), keys.clone());
                for key in &keys {
                    if let Err(error) = self.backend.remove_mod(&owner, key) {
                        self.mods_error = Some(error);
                    }
                }
                self.phone_imported = Some(State::new(owner.clone(), self.imported_receipts(&owner)));
            }
            Some(ButtonId::PhoneImported(command)) => self.phone_imported.as_mut()?.select(command),
            Some(ButtonId::DismissNote) => self.status_note = None,
            _ => {}
        }
        None
    }

    pub(super) fn draw_phone_imported(&self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>) {
        let Some(state) = &self.phone_imported else { return };
        if !self.imported_owner_is_current(state) { return; }
        let (w, h) = (ui.ro().w, ui.ro().h);
        let x = self.safe.left + 16.0;
        let y = self.portrait_static_top();
        let safe_w = w - self.safe.left - self.safe.right;
        let width = safe_w - 32.0;
        let bottom = h - self.safe.bottom;
        if width < 160.0 || bottom - y < PAGE_HEADER_HEIGHT { return; }
        let header = super::settings::phone_settings_header(self.safe.left, y, safe_w, PAGE_HEADER_HEIGHT);
        if let Some(p) = ui.paint() {
            p.rounded(0.0, 0.0, w, h, 0.0, palette::page());
            header.paint(p, w, tr("Imported"));
        }
        hits.push(header.back(ButtonId::PhoneImported(Command::Back)));
        let body = header.bottom() + 12.0;
        if bottom - body < TAP { return; }
        let bw = (width - 10.0) * 0.5;
        let footer = bottom - TAP - 10.0;
        let c = ButtonId::PhoneImported;
        if let Mode::Confirm(keys) = &state.mode {
            let title = format!("{} ({})", tr("Remove selected items?"), keys.len());
            if let Some(p) = ui.paint() {
                let title = truncate_to_fit(p, Face::SemiBold, 18.0, &title, width);
                p.text_line(Face::SemiBold, 18.0, 42.0, x, body, palette::text(), &title);
            }
            draw_button(ui, hits, c(Command::Cancel), x, footer, bw, TAP, Tone::Plain, tr("Cancel"));
            draw_button(ui, hits, c(Command::ConfirmRemove), x + bw + 10.0, footer, bw, TAP, Tone::Delete, tr("Remove"));
            return;
        }
        if let Mode::Options(i) = &state.mode {
            let Some(row) = state.rows.get(*i) else { return };
            if let Some(p) = ui.paint() {
                let title = truncate_to_fit(p, Face::SemiBold, 18.0, &row.label, width);
                p.text_line(Face::SemiBold, 18.0, 42.0, x, body, palette::text(), &title);
            }
            if row.removable {
                draw_button(ui, hits, c(Command::SelectOne(*i)), x + bw + 10.0, footer, bw, TAP, Tone::Secondary, tr("Select"));
            }
            draw_button(ui, hits, c(Command::Cancel), x, footer, bw, TAP, Tone::Secondary, tr("Done"));
            return;
        }

        let list_y = if state.mode == Mode::Browse { body + 58.0 } else { body };
        if state.mode == Mode::Browse {
            if !self.file_busy {
                draw_button(ui, hits, c(Command::Import), x, body, width, TAP, Tone::Secondary, tr("Import files"));
            }
        }
        if state.rows.is_empty() {
            if let Some(p) = ui.paint() {
                if list_y + 26.0 <= bottom {
                    let title = truncate_to_fit(p, Face::SemiBold, 16.0, tr("No tracked imports"), width);
                    p.text_line(Face::SemiBold, 16.0, 26.0, x, list_y, palette::text(), &title);
                }
                if list_y + 50.0 <= bottom {
                    let hint = tr("Installed files: Packs, Shaders, and Mods.");
                    let text = truncate_to_fit(p, Face::Regular, 14.0, hint, width);
                    p.text_line(Face::Regular, 14.0, 24.0, x, list_y + 26.0, palette::value(), &text);
                }
            }
        } else {
            let limit = footer - 32.0;
            let visible = (limit - list_y).max(0.0);
            state.max_scroll.set((state.rows.len() as f32 * ROW - visible).max(0.0));
            let scroll = state.scroll.get().min(state.max_scroll.get());
            for (i, row) in state.rows.iter().enumerate() {
                let y = list_y + i as f32 * ROW - scroll;
                if y < list_y - 0.01 || y + ROW > limit + 0.01 { continue; }
                let (text_x, hit) = state.row(i, x, y, width);
                if let Some(p) = ui.paint() {
                    let label = truncate_to_fit(p, Face::Regular, 16.0, &row.label, width - TAP - SHIFT);
                    p.text_line(Face::Regular, 16.0, 26.0, text_x, y + 8.0, palette::text(), &label);
                    let kind = match row.kind { ReceiptKind::Pack => tr("Pack"), ReceiptKind::Shader => tr("Shader"), ReceiptKind::Mod => tr("Mod") };
                    p.text_line(Face::Regular, 13.0, 20.0, text_x, y + 34.0, palette::value(), kind);
                    if state.mode == Mode::Select && row.removable {
                        p.border(x + 3.0, y + 21.0, 22.0, 22.0, 4.0, palette::value());
                        if state.selected.contains(&row.key) {
                            draw_icon_check(p, x + 14.0, y + 32.0, 16.0, palette::accent());
                        }
                    } else if state.mode == Mode::Browse {
                        if !contour::draw(p, Icon::MoreV, x + width - 24.0, y + 32.0, 22.0, palette::value()) {
                            for d in [-5.0, 0.0, 5.0] {
                                p.rounded(x + width - 25.5, y + 30.5 + d, 3.0, 3.0, 1.5, palette::value());
                            }
                        }
                    }
                }
                hits.extend(hit);
            }
        }
        if state.mode == Mode::Select {
            if let Some(p) = ui.paint() {
                let caption = format!("{}: {}", tr("Selected"), state.selected.len());
                p.text_line(Face::Regular, 13.0, 22.0, x, footer - 26.0, palette::value(), &caption);
            }
            draw_button(ui, hits, c(Command::Cancel), x, footer, bw, TAP, Tone::Secondary, tr("Cancel"));
            if state.selected.is_empty() {
                let mut inert = Vec::new();
                draw_button(ui, &mut inert, c(Command::AskRemove), x + bw + 10.0, footer, bw, TAP, Tone::Ghost, tr("Remove"));
            } else {
                draw_button(ui, hits, c(Command::AskRemove), x + bw + 10.0, footer, bw, TAP, Tone::Danger, tr("Remove"));
            }
        } else if state.rows.iter().any(|row| row.removable) {
            draw_button(ui, hits, c(Command::Select), x, footer, width, TAP, Tone::Secondary, tr("Select"));
        }
        if self.installed_import_open {
            hits.clear();
            self.draw_installed_import(ui, hits);
        } else if state.mode == Mode::Browse && let Some(note) = &self.status_note {
            // How an import from this page ended.
            let floor = if state.rows.iter().any(|row| row.removable) { footer } else { bottom };
            self.draw_phone_note(ui, hits, self.safe.left + 8.0, floor - 8.0, safe_w - 16.0, note);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imported_receipt_selection_offsets_hits_and_never_removes() {
        let mut s = State::new("qa-owner".into(), vec![
            ReceiptRow { key: "receipt1".into(), label: "QA pack".into(), kind: ReceiptKind::Pack, removable: true },
            ReceiptRow { key: "receipt2".into(), label: "QA mod".into(), kind: ReceiptKind::Mod, removable: false },
        ]);
        let (x0, hit0) = s.row(0, 18.0, 100.0, 379.0);
        assert_eq!(hit0.unwrap().id, ButtonId::PhoneImported(Command::Options(0)));
        s.select(Command::Select);
        s.select(Command::AskRemove); // Disabled before any actual selection.
        assert!(s.mode == Mode::Select);
        let (x1, hit1) = s.row(0, 18.0, 100.0, 379.0);
        let hit1 = hit1.unwrap();
        assert_eq!(x1 - x0, SHIFT);
        assert_eq!((hit1.x, hit1.w, hit1.h), (18.0, TAP, ROW));
        assert!(s.row(1, 18.0, 164.0, 379.0).1.is_none());
        s.select(Command::Toggle(1));
        assert!(s.selected.is_empty());
        s.select(Command::Toggle(0));
        s.select(Command::AskRemove);
        assert!(matches!(&s.mode, Mode::Confirm(keys) if keys == &["receipt1".to_owned()]));
        s.select(Command::Cancel);
        assert!(s.mode == Mode::Select && s.selected.contains("receipt1"));
        s.select(Command::AskRemove);
        s.select(Command::ConfirmRemove);
        assert_eq!(s.rows.len(), 2);
        assert_eq!(s.owner, "qa-owner");
        assert!(s.back() && !s.back());
    }
}
