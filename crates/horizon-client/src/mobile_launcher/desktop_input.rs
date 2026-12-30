//! What a PC has besides a pointer: shortcuts, Tab with its ring, scroll bars to drag, and a window
//! that comes back the way it was left.
use super::desktop_menu::Command;
use super::widgets::{Canvas, HitRect, palette};
use super::{Action, ButtonId, MobileLauncher};
use crate::ui_theme::{self, Ui, color};

const PANELS_KEY: &str = "launcherPanels";
const NEWS_KEY: &str = "launcherNewsRead";
const WINDOW_KEY: &str = "launcherWindow";
const ZOOM_KEY: &str = "launcherZoom";
const ZOOMS: [f32; 6] = [0.8, 0.9, 1.0, 1.1, 1.25, 1.5];
/// Which scroll bar: the profile panel's or the page's.
pub(super) const PROFILES: usize = 0;
pub(super) const PAGE: usize = 1;
pub(super) const PANEL: usize = 2;

/// What a key asks for; the window knows which key that is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    Back,
    Forward,
    Home,
    Settings,
    NewProfile,
    Search,
    /// The open page's own search field, or else the search page.
    Find,
    LeftPanel,
    RightPanel,
    /// Most of a window further down, or up.
    Page(bool),
    /// The page's end, or its start.
    End(bool),
    /// The next control, or the one before.
    Next(bool),
    /// Everything larger (1), smaller (-1) or as Windows has it (0).
    Zoom(i8),
}

/// Where the window was, in pixels, and whether it filled the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub full: bool,
}

impl Place {
    fn read(line: &str) -> Option<Self> {
        let mut parts = line.split(' ');
        let place = Self {
            x: parts.next()?.parse().ok()?,
            y: parts.next()?.parse().ok()?,
            w: parts.next()?.parse().ok()?,
            h: parts.next()?.parse().ok()?,
            full: parts.next()? == "full",
        };
        (place.w > 0 && place.h > 0).then_some(place)
    }

    /// Whether enough of its title bar is on one of the `screens` (x, y, w, h) to take hold of.
    pub fn reachable(self, mut screens: impl Iterator<Item = (i32, i32, u32, u32)>) -> bool {
        screens.any(|(x, y, w, h)| {
            let (x, y, w, h) = (i64::from(x), i64::from(y), i64::from(w), i64::from(h));
            let (left, top) = (i64::from(self.x), i64::from(self.y));
            let shown = (left + i64::from(self.w)).min(x + w) - left.max(x);
            shown >= 120 && (y - 16..y + h - 32).contains(&top)
        })
    }
}

/// A scroll bar as it was drawn last, in dp.
#[derive(Clone, Copy)]
pub(super) struct Bar {
    pub right: f32,
    pub top: f32,
    pub viewport: f32,
    pub content: f32,
    pub scroll: f32,
}

impl Bar {
    /// Where the thumb is and how long.
    fn thumb(self) -> (f32, f32) {
        let h = (self.viewport * self.viewport / self.content).max(32.0);
        (self.top + (self.viewport - h) * (self.scroll / (self.content - self.viewport)).clamp(0.0, 1.0), h)
    }

    fn holds(self, (x, y): (f32, f32)) -> bool {
        let (top, h) = self.thumb();
        (self.right - 12.0..self.right).contains(&x) && (top..top + h).contains(&y)
    }

    /// How far the content moves for a dp of the thumb.
    fn ratio(self) -> f32 {
        (self.content - self.viewport) / (self.viewport - self.thumb().1).max(1.0)
    }
}

/// Where the list under the search field begins among the `hits`.
fn drop_down(hits: &[HitRect]) -> Option<usize> {
    hits.iter().position(|hit| hit.id == ButtonId::Desktop(Command::DropDown))
}

/// The controls Tab stops at, in the order they are drawn; the number tells those alike apart.
fn stops(hits: &[HitRect], w: f32, h: f32) -> Vec<((ButtonId, usize), HitRect)> {
    // The list under the search field is drawn last, but it follows the field.
    let (page, list) = hits.split_at(drop_down(hits).unwrap_or(hits.len()));
    let field = page.iter().position(|hit| hit.id == ButtonId::FocusModSearch).map_or(page.len(), |at| at + 1);
    let mut stops: Vec<((ButtonId, usize), HitRect)> = Vec::new();
    for hit in page[..field].iter().chain(list).chain(&page[field..]) {
        let seen = hit.w > 0.0 && hit.h > 0.0 && hit.x < w && hit.y < h && hit.x + hit.w > 0.0 && hit.y + hit.h > 0.0;
        if seen && !matches!(hit.id, ButtonId::Desktop(Command::ScrollBar | Command::DropDown)) {
            let alike = stops.iter().filter(|stop| stop.0.0 == hit.id).count();
            stops.push(((hit.id, alike), *hit));
        }
    }
    stops
}

impl MobileLauncher {
    /// A key's shortcut. One that stands for a button only works while that button can be pressed.
    pub fn shortcut(&mut self, key: Shortcut, ui: &Ui) -> Option<Action> {
        let hits = self.layout(&mut Canvas::Hit(ui));
        let here = |id: ButtonId| hits.iter().any(|hit| hit.id == id).then_some(id);
        let id = match key {
            Shortcut::Back => here(ButtonId::DesktopHistory(false)),
            Shortcut::Forward => here(ButtonId::DesktopHistory(true)),
            Shortcut::Home => here(ButtonId::GoHome),
            Shortcut::Settings => here(ButtonId::OpenSettings),
            Shortcut::NewProfile => {
                here(ButtonId::Desktop(Command::Create)).map(|_| ButtonId::Desktop(Command::NewProfile))
            }
            Shortcut::LeftPanel => here(ButtonId::ToggleLibrary),
            Shortcut::RightPanel => here(ButtonId::ToggleWardrobe),
            Shortcut::Find => {
                let own = hits.iter().map(|hit| hit.id).filter(|id| {
                    matches!(
                        id,
                        ButtonId::FocusInstalledSearch | ButtonId::SearchInstalled
                            | ButtonId::FocusSettingsFilter | ButtonId::FocusLogSearch | ButtonId::ToggleLogSearch
                    )
                });
                let own = own.max_by_key(|id| id.is_text_input());
                if own.is_none() {
                    self.search_shortcut();
                }
                own
            }
            Shortcut::Search => {
                self.search_shortcut();
                None
            }
            Shortcut::Page(down) => {
                (self.panel_drag, self.skin_drag) = (false, false);
                self.scroll(0.0, ui.h * if down { -0.7 } else { 0.7 });
                None
            }
            Shortcut::End(end) => {
                (self.panel_drag, self.skin_drag) = (false, false);
                self.scroll(0.0, if end { -1.0e6 } else { 1.0e6 });
                None
            }
            Shortcut::Next(forward) => return self.focus_next(ui, forward),
            Shortcut::Zoom(by) => {
                let middle = 2;
                let step = if by == 0 { middle } else { self.zoom_step() as i8 + by };
                self.library.zoom = (step.clamp(0, ZOOMS.len() as i8 - 1)) - middle;
                if let Some(dir) = &self.prefs_dir {
                    ui_theme::set_preference(dir, ZOOM_KEY, Some(&self.library.zoom.to_string()));
                }
                None
            }
        };
        id.filter(|id| !self.game_holds(*id)).and_then(|id| self.navigate(id))
    }

    fn zoom_step(&self) -> usize {
        (i32::from(self.library.zoom) + 2).clamp(0, ZOOMS.len() as i32 - 1) as usize
    }

    /// How much larger than Windows' own size the player wants everything.
    pub fn zoom(&self) -> f32 {
        ZOOMS[self.zoom_step()]
    }

    fn focus_next(&mut self, ui: &Ui, forward: bool) -> Option<Action> {
        let hits = self.layout(&mut Canvas::Hit(ui));
        let stops = stops(&hits, ui.w, ui.h);
        let at = self.library.focus.and_then(|focus| stops.iter().position(|stop| stop.0 == focus));
        let next = match at {
            Some(at) if forward => at + 1,
            Some(at) => at + stops.len() - 1,
            None if forward => 0,
            None => stops.len().checked_sub(1)?,
        };
        let focus = stops.get(next % stops.len().max(1))?.0;
        // The search's list closes once Tab leaves it.
        if !drop_down(&hits).is_some_and(|at| hits[at..].iter().any(|hit| hit.id == focus.0)) {
            self.stop_typing();
        }
        let action = if focus.0.is_text_input() && !self.game_holds(focus.0) { self.navigate(focus.0) } else { None };
        self.library.focus = Some(focus);
        action
    }

    /// Takes the caret out of a page's field; a dialog's stays.
    pub(super) fn stop_typing(&mut self) {
        self.library.search_focused = false;
        if let Some(sheet) = &mut self.library.add {
            sheet.focused = false;
        }
        self.installed_search_focused = false;
        self.mod_search_focused = false;
        self.settings_filter_focused = false;
        self.log_search_focused = false;
        if self.game_args_focused {
            self.save_game_args();
        }
    }

    pub(super) fn focused(&self, hits: &[HitRect], ui: &Ui) -> Option<HitRect> {
        let focus = self.library.focus.filter(|_| self.desktop)?;
        stops(hits, ui.w, ui.h).into_iter().find(|stop| stop.0 == focus).map(|stop| stop.1)
    }

    pub(super) fn draw_focus(&self, p: &mut Ui, hits: &[HitRect]) {
        let Some(at) = self.focused(hits, p) else { return };
        // Buttons and the two search fields are pills; rows, cards and menu entries are wider.
        let field = matches!(at.id, ButtonId::FocusModSearch | ButtonId::SearchLibrary | ButtonId::DetailAdd(_));
        let round = at.h <= 56.0 && (at.w <= 200.0 || field);
        let radius = if round { at.h * 0.5 } else { 6.0 };
        for out in [2.0, 3.0] {
            p.border(at.x - out, at.y - out, at.w + 2.0 * out, at.h + 2.0 * out, radius + out, palette::text());
        }
    }

    /// Where Enter and Space press: a point of the control Tab chose that nothing else covers. The click
    /// that follows leaves the ring where it is.
    pub fn focused_point(&mut self, ui: &Ui) -> Option<(f32, f32)> {
        let hits = self.layout(&mut Canvas::Hit(ui));
        let at = self.focused(&hits, ui).filter(|at| !at.id.is_text_input())?;
        let point = [(0.5, 0.5), (0.02, 0.5), (0.98, 0.5), (0.5, 0.05), (0.5, 0.95)]
            .map(|(u, v)| (at.x + at.w * u, at.y + at.h * v))
            .into_iter()
            .find(|&point| hits.iter().rev().find(|hit| hit.contains(point)).is_some_and(|hit| hit.id == at.id));
        self.library.keyed = point.is_some();
        point
    }

    /// Whether a mouse drags what is at `at` (a panel's edge, a scroll bar, the skin, the capes): a page
    /// scrolls with the wheel.
    pub fn draggable(&self, at: (f32, f32)) -> bool {
        let inside = |(x, y, w, h): (f32, f32, f32, f32)| (x..x + w).contains(&at.0) && (y..y + h).contains(&at.1);
        self.library.layout.get().is_some_and(|layout| layout.divider(at).is_some())
            || self.library.bars.iter().any(|bar| bar.get().is_some_and(|bar| bar.holds(at)))
            || self.over_preview(at)
            || self.showing_skins()
                && (self.skin_drag_bounds.get().is_some_and(inside)
                    || self.cape_grid_bounds.get().is_some_and(|(at, _)| inside(at))
                    || self.cape_strip_bounds.get().is_some_and(|(at, _)| inside(at)))
    }

    /// Whether the mouse is still on what it went down on, at `down`: let go elsewhere, it presses nothing.
    pub fn same_target(&self, ui: &Ui, down: (f32, f32)) -> bool {
        let hits = self.layout(&mut Canvas::Hit(ui));
        let target = |at: (f32, f32)| hits.iter().rposition(|hit| hit.contains(at));
        target(down) == target(ui.cursor)
    }

    /// The scroll bar of a panel, there while the mouse is over the panel or drags the bar.
    pub(super) fn scroll_bar(&self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, which: usize, over: bool, bar: Bar) {
        let held = self.library.thumb == Some(which);
        if !(over || held) || bar.content <= bar.viewport || bar.viewport < 48.0 {
            return;
        }
        self.library.bars[which].set(Some(bar));
        let (y, h) = bar.thumb();
        let thumb = HitRect { id: ButtonId::Desktop(Command::ScrollBar), x: bar.right - 12.0, y, w: 12.0, h };
        if let Some(p) = ui.paint() {
            let ink = if held { 179 } else if thumb.contains(p.cursor) { 128 } else { 77 };
            p.rounded(bar.right - 8.0, y, 8.0, h, 4.0, color::hex(0xffffff, ink));
        }
        hits.push(thumb);
    }

    /// A drag that begins on a scroll bar holds it.
    pub(super) fn hold_scroll_bar(&mut self, at: (f32, f32)) -> bool {
        self.library.thumb = self.library.bars.iter().position(|bar| bar.get().is_some_and(|bar| bar.holds(at)));
        self.library.thumb.is_some()
    }

    /// Moves what the held scroll bar belongs to, `delta_y` being the bar's own way.
    pub(super) fn drag_scroll_bar(&mut self, which: usize, delta_y: f32) {
        let Some(bar) = self.library.bars[which].get() else { return };
        let by = delta_y * bar.ratio();
        if which == PROFILES {
            let limit = bar.content - bar.viewport;
            self.library.scroll.set((self.library.scroll.get().min(limit) + by).clamp(0.0, limit));
        } else if which == PANEL {
            self.scroll_add_panel(by);
        } else {
            self.library.thumb = None;
            self.scroll(0.0, -by);
            self.library.thumb = Some(which);
        }
    }

    /// The announcement makes room on Home until the next version has one.
    pub(super) fn close_news(&mut self) {
        self.library.news_read = true;
        if let Some(dir) = &self.prefs_dir {
            ui_theme::set_preference(dir, NEWS_KEY, Some(crate::launcher_backend::VERSION));
        }
    }

    /// The side panels and the size, as the player left them.
    pub(super) fn load_window(&mut self) {
        let Some(dir) = self.prefs_dir.clone() else { return };
        self.desktop_feed = true; // the program opens on Home
        self.library.news_read = ui_theme::preference(&dir, NEWS_KEY).as_deref() == Some(crate::launcher_backend::VERSION);
        self.library.zoom = ui_theme::preference(&dir, ZOOM_KEY).and_then(|step| step.parse().ok()).unwrap_or(0);
        let Some(line) = ui_theme::preference(&dir, PANELS_KEY) else { return };
        let parts: Vec<&str> = line.split(' ').collect();
        if let [left, left_state, right, right_state] = parts[..] {
            self.library.widths = [left, right].map(|width| width.parse().ok().filter(|width: &f32| width.is_finite()));
            self.library.collapsed = left_state == "closed";
            self.library.hidden = right_state == "closed";
        }
    }

    /// Where the window was the last time.
    pub fn window_place(&self) -> Option<Place> {
        ui_theme::preference(self.prefs_dir.as_deref()?, WINDOW_KEY).and_then(|line| Place::read(&line))
    }

    /// Keeps the window's place and the side panels for the next start.
    pub fn keep_window(&self, place: Option<Place>) {
        let Some(dir) = &self.prefs_dir else { return };
        let width = |edge: usize| self.library.widths[edge].map_or("-".to_owned(), |width| format!("{width:.0}"));
        let state = |closed: bool| if closed { "closed" } else { "open" };
        let line = format!(
            "{} {} {} {}",
            width(0), state(self.library.collapsed), width(1), state(self.library.hidden)
        );
        ui_theme::set_preference(dir, PANELS_KEY, Some(&line));
        if let Some(Place { x, y, w, h, full }) = place {
            let line = format!("{x} {y} {w} {h} {}", if full { "full" } else { "window" });
            ui_theme::set_preference(dir, WINDOW_KEY, Some(&line));
        }
    }
}
