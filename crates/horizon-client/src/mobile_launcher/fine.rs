//! The PC's own icons and pictures, made for exactly the pixels they take ([`Ui::fine`]): the page
//! they go through is sampled without filtering, so nothing made at another size looks smooth.
use super::ButtonId;
use super::contour_icons::Icon;
use super::desktop_menu::Command;
use super::phone_mod_actions::Command as ModAction;
use super::widgets::{outline, skin_quads};
use crate::launcher_backend::{CapeArt, Head, ImportKind};
use crate::ui_theme::{Shape, Ui, hashed, round_corners};

/// An icon's grid (its ink reaches the grid's edges), the lines on it and the areas full of its ink.
type Drawing = (f32, &'static str, &'static str);

const HOUSE: &str = "M3 10.4 L12 3 L21 10.4 V20 A1 1 0 0 1 20 21 H15 V14 H9 V21 H4 A1 1 0 0 1 3 20 Z";
const PLAY: &str = "M7 4.5 L20 12 L7 19.5 Z";
const STOP: &str = "M3 3 H13 V13 H3 Z";
const TACK: &str = "M10.1 1.1 L14.9 5.9 L13.8 7 L12.7 6.7 L9.8 9.6 L9.6 12.7 L8.7 13.5 L2.5 7.3 L3.3 6.4 L6.4 6.2 L9.3 3.3 L9 2.2 Z";

fn drawing(icon: Icon, size: f32) -> Option<Drawing> {
    let small = size <= 18.0;
    Some(match icon {
        Icon::Home => (24.0, HOUSE, ""),
        Icon::HomeActive => (24.0, HOUSE, HOUSE),
        Icon::Search | Icon::SearchActive if small => (16.0, "M0.75 6.75 A6 6 0 1 0 12.75 6.75 A6 6 0 1 0 0.75 6.75 M11.1 11.1 L15.2 15.2", ""),
        Icon::Search | Icon::SearchActive => (24.0, "M2.25 10.5 A8.25 8.25 0 1 0 18.75 10.5 A8.25 8.25 0 1 0 2.25 10.5 M16.4 16.4 L21.3 21.3", ""),
        Icon::ChevronLeft if small => (16.0, "M10.75 2 L4.75 8 L10.75 14", ""),
        Icon::ChevronLeft => (24.0, "M15.5 3 L6.5 12 L15.5 21", ""),
        Icon::ChevronRight if small => (16.0, "M5.25 2 L11.25 8 L5.25 14", ""),
        Icon::ChevronRight => (24.0, "M8.5 3 L17.5 12 L8.5 21", ""),
        Icon::ChevronDown => (16.0, "M2.5 5.25 L8 10.75 L13.5 5.25", ""),
        Icon::ChevronUp => (16.0, "M2.5 10.75 L8 5.25 L13.5 10.75", ""),
        Icon::Back => (16.0, "M8 1.75 L1.75 8 L8 14.25 M2 8 H14.75", ""),
        Icon::Forward => (16.0, "M8 1.75 L14.25 8 L8 14.25 M14 8 H1.25", ""),
        Icon::Close => (16.0, "M2.75 2.75 L13.25 13.25 M13.25 2.75 L2.75 13.25", ""),
        Icon::Add => (16.0, "M8 1.75 V14.25 M1.75 8 H14.25", ""),
        Icon::AddRing => (16.0, "M0.75 8 A7.25 7.25 0 1 0 15.25 8 A7.25 7.25 0 1 0 0.75 8 M8 4.5 V11.5 M4.5 8 H11.5", ""),
        Icon::DownloadRing => (16.0, "M0.75 8 A7.25 7.25 0 1 0 15.25 8 A7.25 7.25 0 1 0 0.75 8 M8 4.5 V11.5 M4.75 8.25 L8 11.5 L11.25 8.25", ""),
        Icon::RemoveRing => (16.0, "M0.75 8 A7.25 7.25 0 1 0 15.25 8 A7.25 7.25 0 1 0 0.75 8 M4.5 8 H11.5", ""),
        Icon::Check => (16.0, "M2 8.75 L6 12.75 L14 3.75", ""),
        Icon::Checked | Icon::StepCheck | Icon::StepReady => (16.0, "M0.75 8 A7.25 7.25 0 1 0 15.25 8 A7.25 7.25 0 1 0 0.75 8 M4.75 8.25 L7 10.5 L11.25 5.75", ""),
        Icon::Ban => (16.0, "M0.75 8 A7.25 7.25 0 1 0 15.25 8 A7.25 7.25 0 1 0 0.75 8 M3 3 L13 13", ""),
        Icon::Info => (16.0, "M0.75 8 A7.25 7.25 0 1 0 15.25 8 A7.25 7.25 0 1 0 0.75 8 M8 7.5 V11.5", "M7 4.75 A1 1 0 1 0 9 4.75 A1 1 0 1 0 7 4.75 Z"),
        Icon::Notifications | Icon::Updates => (16.0, "M8 0.75 A5 5 0 0 0 3 5.75 V8.9 L1.4 11.6 A0.7 0.7 0 0 0 2 12.65 H14 A0.7 0.7 0 0 0 14.6 11.6 L13 8.9 V5.75 A5 5 0 0 0 8 0.75 Z M5.8 14.9 A2.6 1.4 0 0 0 10.2 14.9", ""),
        Icon::Map | Icon::Language => (16.0, "M0.75 8 A7.25 7.25 0 1 0 15.25 8 A7.25 7.25 0 1 0 0.75 8 M8 0.75 C5.9 2.9 4.9 5.4 4.9 8 C4.9 10.6 5.9 13.1 8 15.25 C10.1 13.1 11.1 10.6 11.1 8 C11.1 5.4 10.1 2.9 8 0.75 M1.3 5.5 H14.7 M1.3 10.5 H14.7", ""),
        Icon::Sort => (16.0, "M1.75 3.25 H14.25 M1.75 8 H10.75 M1.75 12.75 H7.25", ""),
        // The Android Skins & Capes group-switch glyph, on its original 24-grid.
        Icon::Switch => (24.0, "M4 8 H20 M16 4 L20 8 L16 12 M20 16 H4 M8 12 L4 16 L8 20", ""),
        // The three linked nodes use the Android contour's exact 24-grid geometry.
        Icon::Share => (24.0, "M15.05 5.2 A2.65 2.65 0 1 0 20.35 5.2 A2.65 2.65 0 1 0 15.05 5.2 M3 12.05 A2.65 2.65 0 1 0 8.3 12.05 A2.65 2.65 0 1 0 3 12.05 M15.05 18.8 A2.65 2.65 0 1 0 20.35 18.8 A2.65 2.65 0 1 0 15.05 18.8 M8 10.7 L15.35 6.5 M8 13.4 L15.35 17.5", ""),
        Icon::Edit => (16.0, "M10.9 2 A1.6 1.6 0 0 1 13.2 2 L14 2.8 A1.6 1.6 0 0 1 14 5.1 L5.3 13.8 L1.3 14.7 L2.2 10.7 Z M9.2 3.7 L12.3 6.8", ""),
        Icon::Delete => (16.0, "M1.25 3.75 H14.75 M5.5 3.5 V1.75 A1 1 0 0 1 6.5 0.75 H9.5 A1 1 0 0 1 10.5 1.75 V3.5 M2.9 4 L3.6 14 A1.3 1.3 0 0 0 4.9 15.25 H11.1 A1.3 1.3 0 0 0 12.4 14 L13.1 4 M6.4 7 V11.75 M9.6 7 V11.75", ""),
        Icon::Copy => (16.0, "M6.75 5.75 H14.25 A1 1 0 0 1 15.25 6.75 V14.25 A1 1 0 0 1 14.25 15.25 H6.75 A1 1 0 0 1 5.75 14.25 V6.75 A1 1 0 0 1 6.75 5.75 Z M3.25 10.25 H1.75 A1 1 0 0 1 0.75 9.25 V1.75 A1 1 0 0 1 1.75 0.75 H9.25 A1 1 0 0 1 10.25 1.75 V3.25", ""),
        Icon::Terminal => (16.0, "M2.25 1.75 H13.75 A1.5 1.5 0 0 1 15.25 3.25 V12.75 A1.5 1.5 0 0 1 13.75 14.25 H2.25 A1.5 1.5 0 0 1 0.75 12.75 V3.25 A1.5 1.5 0 0 1 2.25 1.75 Z M4 5.5 L6.5 8 L4 10.5 M8.5 10.75 H12", ""),
        Icon::TerminalBare => (16.0, "M2 3.5 L6.5 8 L2 12.5 M8 13 H14.5", ""),
        Icon::Person => (16.0, "M4.75 4.25 A3.25 3.25 0 1 0 11.25 4.25 A3.25 3.25 0 1 0 4.75 4.25 M1.5 15.25 V14.5 A4.25 4.25 0 0 1 5.75 10.25 H10.25 A4.25 4.25 0 0 1 14.5 14.5 V15.25", ""),
        Icon::Accounts => (16.0, "M2.9 4.75 A2.75 2.75 0 1 0 8.4 4.75 A2.75 2.75 0 1 0 2.9 4.75 M0.75 14.25 V13.5 A3.5 3.5 0 0 1 4.25 10 H7 A3.5 3.5 0 0 1 10.5 13.5 V14.25 M10.5 2.2 A2.75 2.75 0 0 1 10.5 7.3 M12.25 10.1 A3.5 3.5 0 0 1 15.25 13.5 V14.25", ""),
        Icon::Logout => (16.0, "M6 15.25 H2.25 A1.5 1.5 0 0 1 0.75 13.75 V2.25 A1.5 1.5 0 0 1 2.25 0.75 H6 M5.75 8 H15 M11.25 4.25 L15 8 L11.25 11.75", ""),
        Icon::Message | Icon::Discord => (16.0, "M2.25 1.75 H13.75 A1.5 1.5 0 0 1 15.25 3.25 V10.25 A1.5 1.5 0 0 1 13.75 11.75 H7.75 L4 15 V11.75 H2.25 A1.5 1.5 0 0 1 0.75 10.25 V3.25 A1.5 1.5 0 0 1 2.25 1.75 Z", ""),
        Icon::External => (16.0, "M9.5 0.75 H15.25 V6.5 M15 1 L7.5 8.5 M6 2.75 H2.25 A1.5 1.5 0 0 0 0.75 4.25 V13.75 A1.5 1.5 0 0 0 2.25 15.25 H11.75 A1.5 1.5 0 0 0 13.25 13.75 V10", ""),
        Icon::Download | Icon::Import => (16.0, "M8 0.75 V10.25 M3.75 6.25 L8 10.5 L12.25 6.25 M1.25 14.75 H14.75", ""),
        Icon::Pack | Icon::Image => (16.0, "M2.25 0.75 H13.75 A1.5 1.5 0 0 1 15.25 2.25 V13.75 A1.5 1.5 0 0 1 13.75 15.25 H2.25 A1.5 1.5 0 0 1 0.75 13.75 V2.25 A1.5 1.5 0 0 1 2.25 0.75 Z M1 12 L5.25 7.75 L12.5 15 M9.25 11.75 L11.75 9.25 L15 12.5", "M9.4 4.9 A1.25 1.25 0 1 0 11.9 4.9 A1.25 1.25 0 1 0 9.4 4.9 Z"),
        Icon::Shader => (16.0, "M4.75 8 A3.25 3.25 0 1 0 11.25 8 A3.25 3.25 0 1 0 4.75 8 M8 0.75 V1.75 M8 14.25 V15.25 M0.75 8 H1.75 M14.25 8 H15.25 M2.9 2.9 L3.6 3.6 M12.4 12.4 L13.1 13.1 M13.1 2.9 L12.4 3.6 M3.6 12.4 L2.9 13.1", ""),
        Icon::Mod => (16.0, "M8 0.9 L14.5 4.5 V11.5 L8 15.1 L1.5 11.5 V4.5 Z M1.75 4.6 L8 8 L14.25 4.6 M8 8 V15", ""),
        Icon::Health => (16.0, "M0.75 8 H4 L6.25 2 L9.75 14 L12 8 H15.25", ""),
        Icon::Skins | Icon::SkinsActive => (16.0, "M10.4 1.5 L15.1 3.2 V7.2 H12.6 V13.7 A0.9 0.9 0 0 1 11.7 14.6 H4.3 A0.9 0.9 0 0 1 3.4 13.7 V7.2 H0.9 V3.2 L5.6 1.5 A2.4 2.4 0 0 0 10.4 1.5 Z", ""),
        // Tabler's `settings`, its lines out to the grid's edge (`THIRD_PARTY_NOTICES.md`).
        Icon::Settings | Icon::LauncherSettings => (16.0, "M6.651 1.811 c0.343 -1.415 2.355 -1.415 2.699 0 a1.389 1.389 0 0 0 2.073 0.859 c1.243 -0.757 2.666 0.665 1.909 1.909 a1.389 1.389 0 0 0 0.858 2.072 c1.415 0.343 1.415 2.355 0 2.699 a1.389 1.389 0 0 0 -0.859 2.073 c0.757 1.243 -0.665 2.666 -1.909 1.909 a1.389 1.389 0 0 0 -2.072 0.858 c-0.343 1.415 -2.355 1.415 -2.699 0 a1.389 1.389 0 0 0 -2.073 -0.859 c-1.243 0.757 -2.666 -0.665 -1.909 -1.909 a1.389 1.389 0 0 0 -0.858 -2.072 c-1.415 -0.343 -1.415 -2.355 0 -2.699 a1.389 1.389 0 0 0 0.859 -2.073 c-0.757 -1.243 0.665 -2.666 1.909 -1.909 c0.806 0.49 1.85 0.056 2.072 -0.858 Z M5.75 8 A2.25 2.25 0 1 0 10.25 8 A2.25 2.25 0 1 0 5.75 8", ""),
        Icon::Screen => (16.0, "M0.75 5.25 V0.75 H5.25 M10.75 0.75 H15.25 V5.25 M15.25 10.75 V15.25 H10.75 M5.25 15.25 H0.75 V10.75", ""),
        Icon::MoreH => (24.0, "", "M0 12 A2 2 0 1 0 4 12 A2 2 0 1 0 0 12 Z M10 12 A2 2 0 1 0 14 12 A2 2 0 1 0 10 12 Z M20 12 A2 2 0 1 0 24 12 A2 2 0 1 0 20 12 Z"),
        Icon::Play => (24.0, PLAY, PLAY),
        Icon::Stop => (16.0, STOP, STOP),
        Icon::Previous => (16.0, "M12.75 3.4 L5.9 8 L12.75 12.6 Z M3 2.75 V13.25", "M12.75 3.4 L5.9 8 L12.75 12.6 Z"),
        Icon::Next => (16.0, "M3.25 3.4 L10.1 8 L3.25 12.6 Z M13 2.75 V13.25", "M3.25 3.4 L10.1 8 L3.25 12.6 Z"),
        Icon::Pin => (16.0, "M10.1 1.1 L14.9 5.9 L13.8 7 L12.7 6.7 L9.8 9.6 L9.6 12.7 L8.7 13.5 L2.5 7.3 L3.3 6.4 L6.4 6.2 L9.3 3.3 L9 2.2 Z M5.6 10.4 L1.1 14.9", TACK),
        _ => return None,
    })
}

/// `size` dp across, centred on (`cx`, `cy`). False for an icon the PC has no drawing of its own for.
pub(super) fn draw(p: &mut Ui, icon: Icon, cx: f32, cy: f32, size: f32, ink: u32) -> bool {
    drawing(icon, size).is_some_and(|drawing| {
        paint(p, cx, cy, size, drawing, ink);
        true
    })
}

/// What a button shows.
pub(super) fn button(p: &mut Ui, id: ButtonId, cx: f32, cy: f32, size: f32, ink: u32) {
    let icon = match id {
        // A window with the panel on its side.
        ButtonId::ToggleLibrary => return paint(p, cx, cy, size, (16.0, "M2.25 1.75 H13.75 A1.5 1.5 0 0 1 15.25 3.25 V12.75 A1.5 1.5 0 0 1 13.75 14.25 H2.25 A1.5 1.5 0 0 1 0.75 12.75 V3.25 A1.5 1.5 0 0 1 2.25 1.75 Z M5.75 2 V14", ""), ink),
        ButtonId::ToggleWardrobe => return paint(p, cx, cy, size, (16.0, "M2.25 1.75 H13.75 A1.5 1.5 0 0 1 15.25 3.25 V12.75 A1.5 1.5 0 0 1 13.75 14.25 H2.25 A1.5 1.5 0 0 1 0.75 12.75 V3.25 A1.5 1.5 0 0 1 2.25 1.75 Z M10.25 2 V14", ""), ink),
        // A shelf: two upright and a leaning one.
        ButtonId::OpenMods => return paint(p, cx, cy, size, (24.0, "M3 3 V21 M9.5 3 V21 M15.5 3.4 L21.3 20.6", ""), ink),
        ButtonId::Desktop(Command::ExpandWardrobe) => return paint(p, cx, cy, size, (16.0, "M2 14 L6.5 9.5 M2 9.5 V14 H6.5 M14 2 L9.5 6.5 M9.5 2 H14 V6.5", ""), ink),
        ButtonId::Desktop(Command::CloseStudio) | ButtonId::CloseInstallModal =>
            return paint(p, cx, cy, size, (16.0, "M2 14 L6.5 9.5 M3 9.5 H6.5 V13 M14 2 L9.5 6.5 M9.5 3 V6.5 H13", ""), ink),
        ButtonId::Desktop(Command::Dismiss) | ButtonId::CloseWardrobe | ButtonId::CancelAddAccount => Icon::Close,
        ButtonId::Desktop(Command::Profile) => Icon::Person,
        ButtonId::Desktop(Command::StepProfile(false)) => Icon::Previous,
        ButtonId::Desktop(Command::StepProfile(true)) => Icon::Next,
        ButtonId::Desktop(Command::SwitchSkinProfiles) => Icon::Switch,
        ButtonId::OpenAccountSwitcher => Icon::Accounts,
        ButtonId::OpenHealthModal => Icon::Health,
        ButtonId::Desktop(Command::SignOut) | ButtonId::RemoveAccount(_) => Icon::Logout,
        ButtonId::Desktop(Command::Discord) => Icon::Discord,
        ButtonId::Desktop(Command::NewProfile) | ButtonId::OpenNewProfile | ButtonId::Discover(_) | ButtonId::OpenInstalledImport => Icon::Add,
        ButtonId::PhoneModAction(ModAction::SetEnabled(true)) => Icon::Checked,
        ButtonId::PhoneModAction(ModAction::SetEnabled(false)) => Icon::RemoveRing,
        ButtonId::PhoneModAction(ModAction::Details) => Icon::Info,
        ButtonId::Desktop(Command::EditProfile) => Icon::Edit,
        ButtonId::Desktop(Command::ShareProfile) => Icon::Share,
        ButtonId::DeleteTabProfile | ButtonId::AskRemoveInstalledPack | ButtonId::PhoneModAction(ModAction::AskRemove) => Icon::Delete,
        ButtonId::ToggleProfileSearch | ButtonId::SearchLibrary | ButtonId::SearchInstalled => Icon::Search,
        ButtonId::CycleSkin(false) | ButtonId::CancelOffline | ButtonId::CancelEly | ButtonId::CancelSignIn
        | ButtonId::SettingsBack | ButtonId::DesktopHistory(false) => Icon::ChevronLeft,
        ButtonId::CycleSkin(true) | ButtonId::DesktopHistory(true) => Icon::ChevronRight,
        ButtonId::GoHome => Icon::Home,
        ButtonId::OpenLog => Icon::Terminal,
        ButtonId::LibrarySort | ButtonId::SortContents => Icon::Sort,
        ButtonId::PinProfile(_) => Icon::Pin,
        ButtonId::Desktop(Command::News) | ButtonId::OpenUpdates => Icon::Notifications,
        ButtonId::ImportFile(ImportKind::Mod) => Icon::Mod,
        ButtonId::ImportFile(ImportKind::ResourcePack) => Icon::Pack,
        ButtonId::ImportFile(ImportKind::ShaderPack) => Icon::Shader,
        ButtonId::Desktop(Command::Website) | ButtonId::ImportFile(ImportKind::World) => Icon::Language,
        ButtonId::OpenSourceCode | ButtonId::ReleaseNotes => Icon::External,
        ButtonId::OpenSettings => Icon::Settings,
        ButtonId::OpenSkins => Icon::Skins,
        _ => Icon::MoreH,
    };
    draw(p, icon, cx, cy, size, ink);
}

fn paint(p: &mut Ui, cx: f32, cy: f32, size: f32, (grid, lines, areas): Drawing, ink: u32) {
    let (d, k) = (p.density, size / grid);
    // The grid starts on a whole pixel, or its straight lines blur.
    let [x, y] = [cx, cy].map(|v| ((v - size * 0.5) * d).round() / d);
    let line = if grid == 24.0 { 2.0 } else { 1.5 } * k;
    let shapes: Vec<Shape> = [(lines, line), (areas, 0.0)]
        .into_iter()
        .flat_map(|(path, width)| outline(path, 3).into_iter().map(move |(points, closed)| (points, closed, width)))
        .map(|(points, closed, width)| Shape {
            points: points.iter().map(|at| [x + at[0] * k, y + at[1] * k]).collect(),
            closed,
            width,
        })
        .collect();
    p.mask(&shapes, ink);
}

/// Quads painted one over the other, `w` by `h` pixels, each the mean of `n` by `n` samples.
pub(super) fn raster(w: usize, h: usize, n: usize, quads: impl IntoIterator<Item = ([[f32; 2]; 4], u32)>) -> Vec<u8> {
    let (columns, rows) = (w * n, h * n);
    let mut samples = vec![[0.0f32; 4]; columns * rows];
    let sample = |v: f32, limit: usize| ((v - 0.5).ceil().max(0.0) as usize).min(limit);
    for (corners, ink) in quads {
        let [r, g, b, a] = ink.to_le_bytes().map(|v| f32::from(v) / 255.0);
        let colour = [r * a, g * a, b * a, a];
        let q = corners.map(|at| at.map(|v| v * n as f32));
        let (top, bottom) = q.iter().fold((f32::MAX, f32::MIN), |(lo, hi), at| (lo.min(at[1]), hi.max(at[1])));
        for row in sample(top, rows)..sample(bottom, rows) {
            let y = row as f32 + 0.5;
            let (mut cuts, mut count) = ([0.0f32; 4], 0);
            for i in 0..4 {
                let (from, to) = (q[i], q[(i + 1) % 4]);
                if (from[1] > y) != (to[1] > y) {
                    cuts[count] = from[0] + (y - from[1]) * (to[0] - from[0]) / (to[1] - from[1]);
                    count += 1;
                }
            }
            cuts[..count].sort_by(f32::total_cmp);
            for pair in cuts[..count].chunks_exact(2) {
                let (from, to) = (sample(pair[0], columns), sample(pair[1], columns));
                for s in &mut samples[row * columns + from..row * columns + to.max(from)] {
                    *s = std::array::from_fn(|c| colour[c] + s[c] * (1.0 - a));
                }
            }
        }
    }
    let mut out = Vec::with_capacity(w * h * 4);
    for i in 0..w * h {
        let mut sum = [0.0f32; 4];
        for row in 0..n {
            let at = (i / w * n + row) * columns + i % w * n;
            for s in &samples[at..at + n] {
                sum.iter_mut().zip(s).for_each(|(sum, v)| *sum += v);
            }
        }
        let a = sum[3].max(1e-6);
        out.extend([sum[0] / a, sum[1] / a, sum[2] / a, sum[3] / (n * n) as f32].map(|v| (v * 255.0).round() as u8));
    }
    out
}

/// The skin on the player model ([`skin_quads`]), its middle at (`cx`, `cy`), `texel` dp to a skin pixel.
#[allow(clippy::too_many_arguments)]
pub(super) fn figure(p: &mut Ui, cx: f32, cy: f32, texel: f32, skin: &[u8], slim: bool, yaw: f32, pitch: f32, cape: Option<&CapeArt>) {
    let texel = texel * p.density;
    // However it is turned, it stays inside.
    let [w, h] = [21.0, 39.0].map(|v| (v * texel).ceil());
    let [x, y] = [(cx, w), (cy, h)].map(|(mid, side)| (mid * p.density - side * 0.5).round());
    let place = hashed((skin, slim, cape.map(|cape| &cape.rgba), w as u32));
    p.bitmap(place, hashed((yaw.to_bits(), pitch.to_bits())), x, y, w as u32, h as u32, u32::MAX, || {
        let quads = skin_quads(skin, slim, yaw, pitch, cape);
        // A large one is made again with every move of the mouse: fewer samples show less on it.
        raster(w as usize, h as usize, if h > 420.0 { 2 } else { 3 }, quads.into_iter().map(|(corners, _, ink)| {
            (corners.map(|[x, y]| [w * 0.5 + x * texel, h * 0.5 + y * texel]), ink)
        }))
    });
}

/// A drawing in a unit square, `size` dp across.
pub(super) fn quads(p: &mut Ui, x: f32, y: f32, size: f32, quads: Vec<([[f32; 2]; 4], u32)>) {
    let side = (size * p.density).round().max(1.0);
    let [x, y] = [x, y].map(|v| (v * p.density).round());
    let inks: Vec<u32> = quads.iter().map(|(_, ink)| *ink).collect();
    p.bitmap(0, hashed((inks, side as u32)), x, y, side as u32, side as u32, u32::MAX, || {
        raster(side as usize, side as usize, 5, quads.into_iter().map(|(corners, ink)| (corners.map(|at| at.map(|v| v * side)), ink)))
    });
}

/// A skin's 8 by 8 face, `n` pixels across.
pub(super) fn face(head: &Head, n: usize) -> Vec<u8> {
    let step = n as f32 / 8.0;
    raster(n, n, 4, head.chunks_exact(4).enumerate().map(|(i, texel)| {
        let (x, y) = ((i % 8) as f32 * step, (i / 8) as f32 * step);
        ([[x, y], [x + step, y], [x + step, y + step], [x, y + step]], u32::from_le_bytes([texel[0], texel[1], texel[2], texel[3]]))
    }))
}

/// [`face`] at (`x`, `y`), `size` dp across, its corners `radius` round.
pub(super) fn head(p: &mut Ui, x: f32, y: f32, size: f32, head: &Head, radius: f32) {
    let (side, r) = ((size * p.density).round().max(1.0), radius * p.density);
    let [x, y] = [x, y].map(|v| (v * p.density).round());
    p.bitmap(0, hashed((head, side as u32, r.to_bits())), x, y, side as u32, side as u32, u32::MAX, || {
        let mut rgba = face(head, side as usize);
        round_corners(&mut rgba, side as usize, r);
        rgba
    });
}

/// Light that is gone `radius` dp around (`cx`, `cy`).
pub(super) fn glow(p: &mut Ui, cx: f32, cy: f32, radius: f32, ink: u32) {
    let n = (radius * p.density).round().max(1.0);
    let (side, s) = (n as u32, p.batch.scale);
    let [x, y] = [cx, cy].map(|v| (v * p.density).round());
    let quarter = p.made(0, hashed(("glow", side)), (side, side), || {
        (0..side * side)
            .flat_map(|i| {
                let far = (n - 0.5 - (i % side) as f32).hypot(n - 0.5 - (i / side) as f32) / n;
                [255, 255, 255, ((1.0 - far).max(0.0).powi(2) * 255.0).round() as u8]
            })
            .collect()
    });
    let Some(q) = quarter else { return };
    // The other three are its mirror images.
    for (x, u0, u1) in [(x - n, q.u0, q.u1), (x, q.u1, q.u0)] {
        for (y, v0, v1) in [(y - n, q.v0, q.v1), (y, q.v1, q.v0)] {
            p.batch.rect_uv(x / s, y / s, n / s, n / s, crate::hud::Rect { u0, u1, v0, v1, ..q }, ink);
        }
    }
}

/// `picture` (given its width in pixels, `most` or fewer) `size` dp wide, turned clockwise by `angle`
/// with its middle at `mid` from the corner of the box `within` (x, y, width, height, corner radius),
/// which cuts it off.
#[allow(clippy::too_many_arguments)]
pub(super) fn tilted(p: &mut Ui, what: u64, within: [f32; 5], mid: [f32; 2], size: f32, angle: f32, most: usize, picture: impl FnOnce(usize) -> Vec<u8>) {
    let d = p.density;
    let [left, top] = [within[0], within[1]].map(|v| (v * d).round());
    let [w, h] = [((within[0] + within[2]) * d).round() - left, ((within[1] + within[3]) * d).round() - top];
    let ([mx, my], half, (sin, cos)) = (mid.map(|v| v * d), size * d * 0.5, angle.sin_cos());
    let reach = half * (sin.abs() + cos.abs());
    let (x0, y0) = ((mx - reach).floor().max(0.0), (my - reach).floor().max(0.0));
    let (x1, y1) = ((mx + reach).ceil().min(w), (my + reach).ceil().min(h));
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let (columns, rows) = ((x1 - x0) as usize, (y1 - y0) as usize);
    p.bitmap(0, hashed((what, columns, rows, half.to_bits())), left + x0, top + y0, columns as u32, rows as u32, u32::MAX, || {
        // Twice as fine as it shows, its own corners round.
        let n = ((half * 4.0).ceil() as usize).min(most);
        let mut source = picture(n);
        let scale = n as f32 / (2.0 * half);
        round_corners(&mut source, n, 4.0 * d * scale);
        let radius = within[4] * d;
        let mut out = Vec::with_capacity(columns * rows * 4);
        for i in 0..columns * rows {
            let (x, y) = (x0 + (i % columns) as f32, y0 + (i / columns) as f32);
            let mut sum = [0.0f32; 4];
            for s in 0..16 {
                let (dx, dy) = (x + ((s % 4) as f32 + 0.5) / 4.0 - mx, y + ((s / 4) as f32 + 0.5) / 4.0 - my);
                let (u, v) = ((dx * cos + dy * sin + half) * scale, (dy * cos - dx * sin + half) * scale);
                if u >= 0.0 && v >= 0.0 && u < n as f32 && v < n as f32 {
                    let at = &source[(v as usize * n + u as usize) * 4..][..4];
                    let a = f32::from(at[3]);
                    (0..3).for_each(|c| sum[c] += f32::from(at[c]) * a);
                    sum[3] += a;
                }
            }
            let past = |v: f32, side: f32| ((v + 0.5 - side * 0.5).abs() - (side * 0.5 - radius)).max(0.0);
            let cover = (radius + 0.5 - past(x, w).hypot(past(y, h))).clamp(0.0, 1.0);
            let a = sum[3].max(1e-3);
            out.extend([sum[0] / a, sum[1] / a, sum[2] / a, sum[3] / 16.0 * cover].map(|v| v.round() as u8));
        }
        out
    });
}

#[test]
fn desktop_download_ring_has_real_outline_geometry() {
    let (size, path, fill) = drawing(Icon::DownloadRing, 25.0).expect("a painted import glyph");
    assert_eq!(size, 16.0);
    assert!(path.contains("A7.25") && path.contains("L8 11.5") && fill.is_empty());
}

#[test]
fn a_quad_covers_exactly_its_pixels() {
    let red = u32::from_le_bytes([255, 0, 0, 255]);
    // The left half of the middle pixel row, half a pixel past the middle.
    let rgba = raster(4, 3, 4, [([[0.0, 1.0], [2.5, 1.0], [2.5, 2.0], [0.0, 2.0]], red)]);
    let alpha: Vec<u8> = rgba.chunks_exact(4).map(|pixel| pixel[3]).collect();
    assert_eq!(alpha, [0, 0, 0, 0, 255, 255, 128, 0, 0, 0, 0, 0]);
    assert_eq!(&rgba[4 * 6..][..3], [255, 0, 0]);
}
