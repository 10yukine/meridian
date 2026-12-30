//! Signed-in Android read-only details for the account active when this page was opened.
use super::widgets::{Canvas, HitRect, clip_list_paint, palette, truncate_to_fit};
use super::{Action, ButtonId, MobileLauncher, Route};
use crate::launcher_backend::{AccountDetails, LoginMethod, i18n::tr};
use crate::ui_theme::Face;

const TAP: f32 = 48.0;
const STEP: f32 = 66.0;
const FIRST_ROW: f32 = 66.0;
const UUID_ROW: f32 = FIRST_ROW + 2.0 * STEP;

pub(super) struct Page {
    details: Option<AccountDetails>,
}

impl Page {
    pub(super) fn new(details: Option<AccountDetails>) -> Self {
        Self { details }
    }

    // Do not silently display or copy another player's UUID if the active identity
    // changed while the page was open.
    fn current(&self, current: Option<AccountDetails>) -> Option<AccountDetails> {
        current.filter(|details| self.details.as_ref() == Some(details))
    }
}

fn provider_fields(method: Option<LoginMethod>) -> (&'static str, &'static str) {
    match method {
        Some(LoginMethod::Microsoft) => (tr("Microsoft"), tr("Minecraft UUID")),
        Some(LoginMethod::ElyBy) => (tr("Ely.by"), tr("Ely.by UUID")),
        Some(LoginMethod::Offline) => (tr("Offline"), tr("Offline UUID")),
        None => (tr("Unavailable"), tr("UUID")),
    }
}

impl MobileLauncher {
    pub(super) fn active_phone_account_details(&self) -> Option<AccountDetails> {
        if self.route != Route::Settings || !self.phone_settings.portrait.get() {
            return None;
        }
        self.phone_settings
            .account_page
            .as_ref()?
            .current(self.backend.account_details())
    }

    pub(super) fn copy_phone_account_uuid(&self) -> Option<Action> {
        let value = self.active_phone_account_details()?.uuid?;
        (!value.is_empty()).then_some(Action::CopyText(value))
    }

    pub(super) fn draw_phone_account_details(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        (x, y, w, h): (f32, f32, f32, f32),
    ) {
        if w < TAP || h <= 0.0 {
            self.settings_scroll_max.set(0.0);
            return;
        }
        let details = self.active_phone_account_details();
        let unavailable = tr("Unavailable");
        let (method, id_label) = provider_fields(details.as_ref().map(|data| data.login_method));
        let name = details
            .as_ref()
            .and_then(|data| data.player_name.as_deref())
            .unwrap_or(unavailable);
        let uuid = details
            .as_ref()
            .and_then(|data| data.uuid.as_deref())
            .filter(|uuid| !uuid.is_empty());
        // A very narrow viewport stacks the control; elsewhere the full value wraps
        // in its own text lane without ever passing under the copy glyph.
        let copy_inline = w >= 208.0 && uuid.is_some();
        let copy_w = 64.0_f32.min(w);
        let value_w = if copy_inline { w - copy_w - 8.0 } else { w };
        let mut lines = Vec::new();
        if let Some(value) = uuid {
            // Break only at existing UUID group boundaries; the canonical contents
            // remain unchanged and Copy always uses the full value.
            let mut start = 0;
            let mut previous = 0;
            for end in value
                .match_indices('-')
                .map(|(at, _)| at + 1)
                .chain(std::iter::once(value.len()))
            {
                if previous > start && ui.ro().measure(Face::Regular, 14.0, &value[start..end]) > value_w
                {
                    lines.push(&value[start..previous]);
                    start = previous;
                }
                previous = end;
            }
            lines.push(&value[start..]);
        } else {
            lines.push(unavailable);
        }
        let value_end = 34.0 + 18.0 * lines.len() as f32;
        let copy_y = if copy_inline { (value_end - TAP) * 0.5 } else { value_end + 6.0 };
        let content_end = if uuid.is_some() {
            value_end.max(copy_y + TAP)
        } else {
            value_end
        };
        let max = (UUID_ROW + content_end + 12.0 - h).max(0.0);
        self.settings_scroll_max.set(max);
        let top = y - self.settings_scroll.clamp(0.0, max);
        let row_y = top + UUID_ROW;
        let copy = HitRect {
            id: ButtonId::CopyPhoneAccountUuid,
            x: x + w - copy_w,
            y: row_y + copy_y,
            w: copy_w,
            h: TAP,
        };
        let copy = (uuid.is_some() && copy.y >= y && copy.y + copy.h <= y + h).then_some(copy);
        let first = ui.paint().map(|p| p.batch.vertices.len());
        if let Some(p) = ui.paint() {
            let heading = truncate_to_fit(p, Face::SemiBold, 21.0, tr("Account details"), w);
            p.text_line(
                Face::SemiBold,
                21.0,
                28.0,
                x,
                top + 9.0,
                palette::text(),
                &heading,
            );
            for (i, (label, value)) in [(tr("Username"), name), (tr("Login method"), method)]
                .into_iter()
                .enumerate()
            {
                let by = top + FIRST_ROW + i as f32 * STEP;
                let label = truncate_to_fit(p, Face::Regular, 17.0, label, w);
                let value = truncate_to_fit(p, Face::Regular, 14.0, value, w);
                p.text_line(Face::Regular, 17.0, 23.0, x, by, palette::text(), &label);
                p.text_line(
                    Face::Regular,
                    14.0,
                    21.0,
                    x,
                    by + 24.0,
                    palette::value(),
                    &value,
                );
            }

            let label = truncate_to_fit(p, Face::Regular, 17.0, id_label, value_w);
            p.text_line(Face::Regular, 17.0, 23.0, x, row_y, palette::text(), &label);
            for (i, value) in lines.into_iter().enumerate() {
                let fit = truncate_to_fit(p, Face::Regular, 14.0, value, value_w);
                p.text_line(
                    Face::Regular,
                    14.0,
                    20.0,
                    x,
                    row_y + 34.0 + i as f32 * 18.0,
                    palette::value(),
                    &fit,
                );
            }
            if let Some(hit) = copy {
                super::widgets::draw_icon_copy(p, hit.x + hit.w * 0.5, hit.y + hit.h * 0.5, 22.0, palette::text());
            }
        }
        hits.extend(copy);
        clip_list_paint(ui, first, x, y, w, h);
    }
}
