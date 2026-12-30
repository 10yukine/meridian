//! Android's local notification center. Use the bundled Home announcement, never a network
//! check, and keep the notification disposition independent of Home and Settings updates.

use std::{cell::Cell, path::Path};

use super::contour_icons::{self as contour, Icon};
use super::{
    Action, ButtonId, MobileLauncher, SafeInsets, home,
    widgets::{self, Canvas, HitRect, palette, truncate_to_fit},
};
use crate::launcher_backend::{VERSION, i18n::tr};
use crate::ui_theme::{self, Face, Ui, color};

const TAP: f32 = 48.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ReleaseId(pub(super) &'static str);

impl ReleaseId {
    fn pref_key(self) -> String {
        format!("meridian.android.notice.release.{}", self.0)
    }
}

const BUNDLED: ReleaseId = ReleaseId(VERSION);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Status {
    #[default]
    Unread,
    Read,
    Removed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Menu {
    Item(ReleaseId),
    All,
    Details(ReleaseId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Command {
    Open,
    Back,
    ItemMenu(ReleaseId),
    AllMenu,
    Details(ReleaseId),
    MarkRead(ReleaseId),
    Remove(ReleaseId),
    MarkAll,
    OpenRelease(ReleaseId),
}

#[derive(Clone, Copy)]
struct Rect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Rect {
    fn hit(self, command: Command) -> HitRect {
        HitRect { id: ButtonId::PhoneUpdates(command), x: self.x, y: self.y, w: self.w, h: self.h }
    }

    fn contains(self, (x, y): (f32, f32)) -> bool {
        (self.x..self.x + self.w).contains(&x) && (self.y..self.y + self.h).contains(&y)
    }
}

pub(super) struct State {
    id: ReleaseId,
    status: Status,
    open: bool,
    menu: Option<Menu>,
    motion: super::phone_sheet_motion::State<Menu>,
    sheet_bounds: Cell<Option<Rect>>,
    swipe: Option<(Option<bool>, f32)>,
}

impl State {
    fn load(id: ReleaseId, prefs: Option<&Path>) -> Self {
        let status = match prefs.and_then(|dir| ui_theme::preference(dir, &id.pref_key())).as_deref() {
            Some("read") => Status::Read,
            Some("removed") => Status::Removed,
            _ => Status::Unread,
        };
        Self { id, status, open: false, menu: None, motion: Default::default(), sheet_bounds: Cell::new(None), swipe: None }
    }

    pub(super) fn new(prefs: Option<&Path>) -> Self {
        Self::load(BUNDLED, prefs_dir(prefs))
    }

    pub(super) fn open(&mut self) {
        self.close_menu();
        self.open = true;
    }

    pub(super) fn is_open(&self) -> bool {
        self.open
    }

    pub(super) fn close(&mut self) {
        self.close_menu();
        self.open = false;
        self.motion.clear();
    }

    pub(super) fn animating(&self, now: std::time::Instant, animate: bool) -> bool {
        self.motion.animating(now, animate)
    }

    pub(super) fn back(&mut self) -> bool {
        if !self.open {
            return false;
        }
        if self.menu.is_some() {
            self.close_menu();
        } else {
            self.close();
        }
        true
    }

    pub(super) fn closing(&self, now: std::time::Instant, animate: bool) -> bool {
        self.menu.is_none() && self.motion.closing(now, animate)
    }

    fn close_menu(&mut self) {
        self.menu = None;
        self.sheet_bounds.set(None);
        self.swipe = None;
    }

    pub(super) fn unread(&self) -> bool {
        self.status == Status::Unread
    }

    fn item_exists(&self, id: ReleaseId) -> bool {
        id == self.id && self.status != Status::Removed
    }

    fn set_status(&mut self, next: Status, prefs: Option<&Path>) {
        if next == self.status {
            return;
        }
        self.status = next;
        if let Some(dir) = prefs {
            let value = match next {
                Status::Unread => return,
                Status::Read => "read",
                Status::Removed => "removed",
            };
            ui_theme::set_preference(dir, &self.id.pref_key(), Some(value));
        }
    }

    fn command(&mut self, command: Command, prefs: Option<&Path>) -> Option<ReleaseId> {
        if !self.open {
            return None;
        }
        match command {
            Command::Back => { self.back(); }
            Command::ItemMenu(id) if self.menu.is_none() && self.item_exists(id) => {
                self.menu = Some(Menu::Item(id));
            }
            Command::AllMenu if self.menu.is_none() && self.unread() => {
                self.menu = Some(Menu::All);
            }
            Command::Details(id) if self.menu.is_none() && self.item_exists(id) => {
                self.set_status(Status::Read, prefs);
                self.menu = Some(Menu::Details(id));
            }
            Command::MarkRead(id) if self.menu == Some(Menu::Item(id)) && self.item_exists(id) && self.unread() => {
                self.set_status(Status::Read, prefs);
                self.close_menu();
            }
            Command::Remove(id) if self.menu == Some(Menu::Item(id)) && self.item_exists(id) => {
                self.set_status(Status::Removed, prefs);
                self.close_menu();
            }
            Command::MarkAll if self.menu == Some(Menu::All) && self.unread() => {
                self.set_status(Status::Read, prefs);
                self.close_menu();
            }
            Command::OpenRelease(id) if self.menu == Some(Menu::Details(id)) && self.item_exists(id) => {
                self.close_menu();
                return Some(id);
            }
            _ => {}
        }
        None
    }

    fn outside_tap(&mut self, at: (f32, f32)) {
        if self.menu.is_some() && self.sheet_bounds.get().is_none_or(|r| !r.contains(at)) {
            self.close_menu();
        }
    }

    pub(super) fn drag_from(&mut self, at: (f32, f32)) {
        self.swipe = (self.menu.is_some() && self.sheet_bounds.get().is_some_and(|r| r.contains(at)))
            .then_some((None, 0.0));
    }

    pub(super) fn drag(&mut self, dx: f32, dy: f32) {
        let Some((axis, distance)) = &mut self.swipe else { return; };
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        if *axis.get_or_insert(dy.abs() > dx.abs()) {
            *distance = (*distance + dy).max(0.0);
            if *distance >= TAP {
                self.close_menu();
            }
        }
    }
}

fn prefs_dir(dir: Option<&Path>) -> Option<&Path> {
    // The separate Android fixture and all non-Android builds do not touch notification prefs.
    if cfg!(all(target_os = "android", not(feature = "offline-qa"))) { dir } else { None }
}

enum Glyph {
    Check,
    Trash,
    External,
}

fn ellipsis(p: &mut Ui, cx: f32, cy: f32, ink: u32) {
    if contour::draw(p, Icon::MoreV, cx, cy, 24.0, ink) { return; }
    for dy in [-5.5, 0.0, 5.5] {
        p.rounded(cx - 1.5, cy + dy - 1.5, 3.0, 3.0, 1.5, ink);
    }
}

fn dot(p: &mut Ui, cx: f32, cy: f32) {
    p.rounded(cx - 3.5, cy - 3.5, 7.0, 7.0, 3.5, palette::accent());
}

impl MobileLauncher {
    pub(super) fn click_phone_updates(&mut self, id: Option<ButtonId>, at: (f32, f32)) -> Option<Action> {
        if let Some(ButtonId::PhoneUpdates(command)) = id {
            let prefs = prefs_dir(self.prefs_dir.as_deref());
            return self.phone_updates.command(command, prefs)
                .filter(|id| *id == BUNDLED)
                .map(|_| Action::OpenUrl(home::release_notes_url()));
        }
        if self.phone_updates.menu.is_some() {
            if id.is_none() {
                self.phone_updates.outside_tap(at);
            }
            return None;
        }
        // The page uses the same active launcher and regular dock. Tap one to intentionally
        // leave Updates; a blank area is inert and never touches the originating page.
        if let Some(id @ (ButtonId::GoHome | ButtonId::SearchLibrary | ButtonId::OpenMods
            | ButtonId::OpenSkins | ButtonId::OpenActiveProfile | ButtonId::OpenLog
            | ButtonId::PlaySelected | ButtonId::InstallSelected | ButtonId::ViewInstallScreen)) = id
        {
            self.phone_updates.close();
            return self.navigate(id);
        }
        None
    }

    pub(super) fn draw_phone_updates(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        (x, y, w, bottom): (f32, f32, f32, f32),
    ) {
        if w < TAP * 2.0 || bottom - y < TAP {
            return;
        }
        let id = self.phone_updates.id;
        let unread = self.phone_updates.unread();
        let has_item = self.phone_updates.item_exists(id);
        let header = Rect { x, y, w, h: TAP };
        hits.push(Rect { w: TAP, ..header }.hit(Command::Back));
        let more = Rect { x: x + w - TAP, w: TAP, ..header };
        if unread {
            hits.push(more.hit(Command::AllMenu));
        }
        if let Some(p) = ui.paint() {
            widgets::draw_icon_back_arrow(p, x + TAP * 0.5, y + TAP * 0.5, palette::text());
            let title = truncate_to_fit(p, Face::SemiBold, 17.0, tr("Your Updates"), w - TAP * 2.0 - 6.0);
            let title_w = p.measure(Face::SemiBold, 17.0, &title);
            p.text_line(Face::SemiBold, 17.0, TAP, x + (w - title_w) * 0.5, y, palette::text(), &title);
            ellipsis(p, more.x + TAP * 0.5, y + TAP * 0.5, if unread { palette::text() } else { palette::logo_gray() });
        }

        let content_y = y + TAP + 12.0;
        let rows = bottom - content_y;
        if !has_item {
            if rows >= 36.0 && let Some(p) = ui.paint() {
                let text = truncate_to_fit(p, Face::SemiBold, 21.0, tr("You're all caught up"), w - 16.0);
                let tx = x + (w - p.measure(Face::SemiBold, 21.0, &text)) * 0.5;
                p.text_line(Face::SemiBold, 21.0, 36.0, tx, content_y + (rows - 36.0) * 0.45, palette::text(), &text);
            }
            return;
        }

        let row_h = rows.clamp(0.0, 70.0);
        if row_h < TAP || w < 160.0 {
            return;
        }
        let row = Rect { x, y: content_y, w: w - TAP, h: row_h };
        let menu = Rect { x: x + w - TAP, y: content_y, w: TAP, h: row_h };
        let link = row.hit(Command::Details(id));
        let options = menu.hit(Command::ItemMenu(id));
        if let Some(p) = ui.paint() {
            if link.contains(p.cursor) {
                p.rounded(link.x, link.y, link.w, link.h, 8.0, palette::surface_hover());
            }
            let (ax, ay) = (x + 7.0, content_y + (row_h - 44.0) * 0.5);
            p.rounded(ax, ay, 44.0, 44.0, 22.0, color::hex(0x292929, 255));
            home::news_github_mark(p, ax + 10.0, ay + 10.0, 24.0, palette::text());
            let tx = x + 64.0;
            let room = row.x + row.w - tx - 14.0;
            let (title, meta) = (home::release_announcement_title(), home::release_announcement_metadata());
            let title = truncate_to_fit(p, if unread { Face::SemiBold } else { Face::Regular }, 16.0, &title, room);
            let meta = truncate_to_fit(p, Face::Regular, 13.0, &meta, room);
            let ty = content_y + (row_h - 44.0) * 0.5;
            p.text_line(if unread { Face::SemiBold } else { Face::Regular }, 16.0, 24.0, tx, ty, palette::text(), &title);
            p.text_line(Face::Regular, 13.0, 20.0, tx, ty + 24.0, palette::value(), &meta);
            if unread {
                dot(p, row.x + row.w - 5.0, content_y + row_h * 0.5);
            }
            ellipsis(p, menu.x + TAP * 0.5, content_y + row_h * 0.5, palette::body());
        }
        hits.extend([link, options]);
    }

    pub(super) fn draw_phone_updates_unread(&self, p: &mut Ui, cx: f32, cy: f32) {
        if self.phone_updates.unread() {
            dot(p, cx, cy);
        }
    }

    pub(super) fn draw_phone_updates_sheet(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, safe: SafeInsets,
    ) {
        let Some(frame) = self.phone_updates.motion.frame(self.phone_updates.menu, std::time::Instant::now(), self.motion.on.get()) else { return; };
        let menu = frame.kind;
        hits.clear();
        self.phone_updates.sheet_bounds.set(None);
        let id = self.phone_updates.id;
        let (title, first, second) = match menu {
            Menu::Item(item) if item == id && (!frame.opening || self.phone_updates.item_exists(item)) => {
                (home::release_announcement_title(),
                    (tr("Mark as read"), Glyph::Check, Command::MarkRead(id), self.phone_updates.unread()),
                    Some((tr("Remove update"), Glyph::Trash, Command::Remove(id), true)),
                )
            }
            Menu::All => (tr("Your Updates").into(),
                (tr("Mark all as read"), Glyph::Check, Command::MarkAll, self.phone_updates.unread()),
                None,
            ),
            Menu::Details(item) if item == id && self.phone_updates.item_exists(item) => {
                (home::release_announcement_title(),
                    (tr("View release notes"), Glyph::External, Command::OpenRelease(id), true),
                    None,
                )
            }
            _ => return,
        };
        let (width, height) = (ui.ro().w, ui.ro().h);
        let safe_w = (width - safe.left - safe.right).max(0.0);
        let w = safe_w.min(600.0);
        let x = safe.left + (safe_w - w) * 0.5;
        let bottom = height - safe.bottom;
        let available = (bottom - safe.top).max(0.0);
        let count = if second.is_some() { 2.0 } else { 1.0 };
        let compact = available < 56.0 + count * 52.0 + 8.0;
        let rows = if compact { TAP } else { 52.0 };
        let header_h = if compact { 18.0 } else { 56.0 };
        let h = header_h + rows * count + 8.0;
        if w < 2.0 * TAP || available < h {
            // Extremely small window: the local actions stay unavailable. Back/outside still work.
            return;
        }
        let top = bottom - h;
        let travel = height - top;
        let y = top + frame.slide(travel);
        self.phone_updates.sheet_bounds.set(frame.opening.then_some(Rect { x, y, w, h: travel }));
        if let Some(p) = ui.paint() {
            p.rounded(0.0, 0.0, width, height, 0.0, color::hex(0x000000, (154.0 * frame.scrim).round() as u8));
            let plate = color::hex(0x242424, 255);
            p.rounded(x, y, w, travel, 16.0, plate);
            p.rounded(x, y + 16.0, w, travel - 16.0, 0.0, plate);
            p.rounded(x + (w - 32.0) * 0.5, y + 8.0, 32.0, 3.0, 1.5, palette::logo_gray());
            if !compact {
                let title = truncate_to_fit(p, Face::SemiBold, 18.0, &title, w - 32.0);
                p.text_line(Face::SemiBold, 18.0, 40.0, x + 16.0, y + 16.0, palette::text(), &title);
                p.rounded(x + 16.0, y + header_h, w - 32.0, 1.0, 0.0, color::hex(0x444444, 255));
            }
        }
        for (i, (label, glyph, command, enabled)) in [Some(first), second].into_iter().flatten().enumerate() {
            let hit = Rect { x: x + 8.0, y: y + header_h + i as f32 * rows, w: w - 16.0, h: rows }.hit(command);
            if let Some(p) = ui.paint() {
                let ink = if enabled { palette::text() } else { palette::logo_gray() };
                if frame.actionable() && enabled && hit.contains(p.cursor) {
                    p.rounded(hit.x, hit.y, hit.w, hit.h, 8.0, palette::surface_hover());
                }
                let path: &[&str] = match glyph {
                    Glyph::Check => &["M5 12 L10 17 L20 7"],
                    Glyph::Trash => &["M4 7 H20 M9 7 V4 H15 V7 M6 7 L7 20 H17 L18 7 M10 10 V17 M14 10 V17"],
                    Glyph::External => &["M14 4 H20 V10 M20 4 L10 14 M10 5 H4 V20 H19 V14"],
                };
                let icon = match glyph {
                    Glyph::Check => Icon::Check,
                    Glyph::Trash => Icon::Delete,
                    Glyph::External => Icon::External,
                };
                if !contour::draw(p, icon, hit.x + 24.0, hit.y + rows * 0.5, 23.0, ink) {
                    widgets::tabler(p, hit.x + 24.0, hit.y + rows * 0.5, 23.0, path, ink);
                }
                let label = truncate_to_fit(p, Face::Regular, 16.0, label, hit.w - 58.0);
                p.text_line(Face::Regular, 16.0, rows, hit.x + 48.0, hit.y, ink, &label);
            }
            if frame.actionable() && enabled { hits.push(hit); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stale_or_unscoped_command_cannot_touch_the_current_release() {
        let old = ReleaseId("older");
        let fresh = ReleaseId("newer");
        let mut s = State::load(fresh, None);
        s.open();
        for action in [Command::ItemMenu(old), Command::Details(old), Command::MarkRead(fresh), Command::Remove(fresh), Command::MarkAll, Command::OpenRelease(fresh)] {
            assert!(s.command(action, None).is_none());
            assert_eq!(s.status, Status::Unread);
            assert_eq!(s.menu, None);
        }
        s.command(Command::ItemMenu(fresh), None);
        for action in [Command::MarkRead(old), Command::Remove(old), Command::OpenRelease(old), Command::MarkAll] {
            assert!(s.command(action, None).is_none());
            assert_eq!(s.menu, Some(Menu::Item(fresh)));
            assert_eq!(s.status, Status::Unread);
        }
        s.command(Command::Remove(fresh), None);
        assert!(!s.item_exists(fresh));
        assert!(s.command(Command::OpenRelease(fresh), None).is_none());
        assert!(!s.unread());
    }

    #[test]
    fn local_dispositions_round_trip_per_version_and_never_touch_other_preferences() {
        let profile = tempfile::tempdir().unwrap();
        let path = profile.path();
        let old = ReleaseId("older");
        let next = ReleaseId("newer");
        ui_theme::set_preference(path, "unrelated", Some("keep"));
        let mut a = State::load(old, Some(path));
        a.open();
        a.command(Command::ItemMenu(old), Some(path));
        a.command(Command::Remove(old), Some(path));
        let mut b = State::load(next, Some(path));
        assert!(b.unread());
        b.open();
        b.command(Command::AllMenu, Some(path));
        b.command(Command::MarkAll, Some(path));
        assert_eq!(State::load(next, Some(path)).status, Status::Read);
        assert_eq!(State::load(old, Some(path)).status, Status::Removed);
        assert_eq!(ui_theme::preference(path, "unrelated").as_deref(), Some("keep"));
    }
}
