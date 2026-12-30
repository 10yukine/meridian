//! The PC's dialogs for the accounts, the game log and files to bring in.
use super::desktop::{chips, field_text, icon};
use super::desktop_menu::{Command, DIALOG, big_row, popover};
use super::widgets::{
    Canvas, HitRect, Tone, account_provider_tag, account_short, draw_avatar, draw_button, palette, truncate_to_fit,
};
use super::{ButtonId, MobileLauncher, Page};
use crate::launcher_backend::i18n::tr;
use crate::ui_theme::{Face, color};

const PAD: f32 = 24.0;

/// A dialog's plate in the middle of the window, its title and its cross. Returns where it is.
fn dialog(ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, (w, h): (f32, f32), title: &str, close: ButtonId) -> (f32, f32, f32, f32) {
    let (w, h) = (w.min(ui.ro().w - 32.0), h.min(ui.ro().h - 32.0));
    let (x, y) = (((ui.ro().w - w) * 0.5).round(), ((ui.ro().h - h) * 0.5).round());
    let cross = HitRect { id: close, x: x + w - 52.0, y: y + 18.0, w: 40.0, h: 40.0 };
    if let Some(p) = ui.paint() {
        popover(p, x, y, w, h, color::hex(DIALOG, 255));
        p.text_line(Face::SemiBold, 24.0, 40.0, x + PAD, y + 18.0, palette::text(), title);
        let ink = if cross.contains(p.cursor) { palette::text() } else { palette::value() };
        icon(p, ButtonId::Desktop(Command::Dismiss), cross.x + 20.0, cross.y + 20.0, 16.0, ink);
    }
    hits.push(cross);
    (x, y, w, h)
}

impl MobileLauncher {
    /// What kind of file to bring in; the file picker comes next.
    pub(super) fn draw_desktop_import(&self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>) {
        use crate::launcher_backend::ImportKind::{Mod, ResourcePack, ShaderPack, World};
        let mut rows = vec![
            (World, tr("Import World"), ".zip"),
            (Mod, tr("Import Mod"), ".hmod"),
            (ResourcePack, tr("Import Resource Pack"), ".zip"),
            (ShaderPack, tr("Import Shader Pack"), ".zip, .hshader"),
        ];
        rows.retain(|(kind, ..)| !self.blocked_named_vanilla_import(*kind, &self.import_profile(*kind)));
        if let Some(p) = ui.paint() {
            p.batch.blur_at = p.batch.vertices.len() as u32;
            p.rounded(0.0, 0.0, p.w, p.h, 0.0, color::hex(0x000000, 151));
        }
        let size = (420.0, 88.0 + 64.0 * rows.len() as f32);
        let (x, y, w, _) = dialog(ui, hits, size, tr("Import files"), ButtonId::CloseInstalledImport);
        for (i, (kind, title, about)) in rows.into_iter().enumerate() {
            let id = ButtonId::ImportFile(kind);
            let row = HitRect { id, x: x + PAD - 6.0, y: y + 72.0 + 64.0 * i as f32, w: w - 2.0 * PAD + 12.0, h: 64.0 };
            big_row(ui, hits, row, id, title, about);
        }
    }

    pub(super) fn draw_desktop_accounts(&self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, page: &Page<'_>) {
        const ROW: f32 = 64.0;
        const REST: f32 = 164.0;
        hits.clear();
        self.panel_model.set(None);
        let (sw, sh) = (ui.ro().w, ui.ro().h);
        let fits = (((sh - 32.0 - REST) / ROW) as usize).max(1);
        let pages = page.accounts.len().div_ceil(fits).max(1);
        self.account_pages.set(pages);
        let at = self.account_page.min(pages - 1);
        let rows = page.accounts.len().clamp(1, fits);
        if let Some(p) = ui.paint() {
            p.batch.blur_at = p.batch.vertices.len() as u32;
            p.rounded(0.0, 0.0, sw, sh, 0.0, color::hex(0x000000, 151));
        }
        let size = (460.0, REST + rows as f32 * ROW);
        let (x, y, w, h) = dialog(ui, hits, size, tr("Accounts"), ButtonId::SettingsBack);
        self.library.menu_bounds.set(Some((x, y, w, h)));
        let list = y + 76.0;
        self.account_list_top.set(Some(list));
        for (n, (i, account)) in page.accounts.iter().enumerate().skip(at * fits).take(fits).enumerate() {
            let active = page.active == Some(i);
            // The whole row changes to its account; Sign out lies on it.
            let row = HitRect { id: ButtonId::SwitchAccount(i), x: x + 12.0, y: list + n as f32 * ROW, w: w - 24.0, h: ROW };
            let out_w = ui.ro().measure(Face::SemiBold, 14.0, tr("Sign out")) + 24.0;
            let state = if active { tr("Active") } else { tr("Use") };
            let state_x = row.x + row.w - out_w - 16.0 - ui.ro().measure(Face::Medium, 14.0, state);
            if let Some(p) = ui.paint() {
                let hover = !active && row.contains(p.cursor);
                if hover {
                    p.rounded(row.x, row.y, row.w, row.h, 4.0, color::hex(0xffffff, 20));
                }
                let head = self.backend.player_head(account);
                let name = account_short(account);
                draw_avatar(p, x + PAD, row.y + 12.0, 40.0, head.as_ref(), name);
                let tx = x + PAD + 52.0;
                let room = state_x - 12.0 - tx;
                let name = truncate_to_fit(p, Face::Medium, 16.0, name, room);
                let ink = if active { palette::accent() } else { palette::text() };
                p.text_line(Face::Medium, 16.0, 22.0, tx, row.y + 11.0, ink, &name);
                let provider = truncate_to_fit(p, Face::Regular, 14.0, account_provider_tag(account), room);
                p.text_line(Face::Regular, 14.0, 20.0, tx, row.y + 33.0, palette::muted(), &provider);
                let ink = if active { palette::accent() } else if hover { palette::text() } else { palette::muted() };
                p.text_line(Face::Medium, 14.0, ROW, state_x, row.y, ink, state);
            }
            let (out_x, out_y) = (row.x + row.w - out_w, row.y + 12.0);
            if !active {
                hits.push(row);
            }
            draw_button(ui, hits, ButtonId::RemoveAccount(i), out_x, out_y, out_w, 40.0, Tone::Plain, tr("Sign out"));
        }
        let label = tr("+ Add account").trim_start_matches('+').trim_start();
        let add_w = ui.ro().measure(Face::SemiBold, 15.0, label) + 56.0;
        let bottom = y + h - PAD;
        draw_button(ui, hits, ButtonId::AddAccount, x + w - PAD - add_w, bottom - 48.0, add_w, 48.0, Tone::Primary, label);
        super::mods::draw_page_dots(
            ui, hits, Some(ButtonId::AccountsPrev), ButtonId::AccountsNext,
            x + PAD, bottom - 48.0, bottom, w - add_w - 3.0 * PAD, at, self.dots_at(2, at), pages,
        );
    }

    /// The game log: levels, a search and Copy over the lines, as large as the window allows.
    pub(super) fn draw_desktop_log(&self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, danger: u32) {
        let (x, y, w, h) = dialog(ui, hits, (1040.0, 656.0), tr("Game log"), ButtonId::CloseLog);
        let id = self.log_profile();
        let lines = self.backend.game_log(&id);
        let shown = self.filtered_game_log(&lines);
        let row = y + 72.0;
        // The levels may take what the search leaves them: some languages have long words for these.
        let levels = (w - 2.0 * PAD - 56.0 - 296.0).max(220.0);
        chips(ui, hits, x + PAD, row, levels, &[
            (ButtonId::LogLevel(0), tr("All"), self.log_level == 0),
            (ButtonId::LogLevel(1), tr("Warn"), self.log_level == 1),
            (ButtonId::LogLevel(2), tr("Error"), self.log_level >= 2),
        ]);
        let copy = x + w - PAD - 32.0;
        self.draw_log_copy_icon(ui, hits, copy, row, 32.0, 32.0, !shown.is_empty());
        let field_w = (w - 2.0 * PAD - levels - 56.0).min(280.0);
        let field = HitRect { id: ButtonId::FocusLogSearch, x: copy - 8.0 - field_w, y: row, w: field_w, h: 32.0 };
        let list = (x + PAD, row + 48.0, w - 2.0 * PAD, y + h - PAD - row - 48.0);
        if let Some(p) = ui.paint() {
            let title = p.measure(Face::SemiBold, 24.0, tr("Game log"));
            let mut count = format!("{}/{}", shown.len(), lines.len());
            if !lines.is_empty() && let Some(profile) = self.backend.profiles().into_iter().find(|p| p.id == id) {
                count = format!("{} · {count}", profile.name);
            }
            p.text_line(Face::Regular, 14.0, 40.0, x + PAD + title + 12.0, y + 20.0, palette::muted(), &count);
            p.rounded(field.x, field.y, field.w, 32.0, 4.0, color::hex(0xffffff, 26));
            icon(p, ButtonId::SearchInstalled, field.x + 16.0, row + 16.0, 16.0, palette::muted());
            let empty = self.log_query.is_empty();
            let (text, ink) = if empty { (tr("Filter log…"), palette::muted()) } else { (self.log_query.as_str(), palette::text()) };
            field_text(p, field.x + 32.0, row, field.w - 40.0, 32.0, 14.0, text, ink, self.log_search_focused.then_some(!empty));
            p.rounded(list.0, list.1, list.2, list.3, 4.0, palette::page());
        }
        hits.push(field);
        let inner = (list.0 + 12.0, list.1 + 8.0, list.2 - 20.0, list.3 - 16.0);
        self.draw_log_lines(ui, inner, &shown, lines.is_empty(), danger, true);
    }
}
