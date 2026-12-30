//! Android launcher-only glyphs. The atlas is pre-baked from original SVGs, not screenshot pixels.
use crate::{hud::Rect, ui_theme::Ui};

const COLS: u32 = 32;
const CELL: u32 = 64;
const COUNT: u32 = 123;

/// Source order: the ordered symbols in horizon-client-render's launcher-art/contour.svg.
#[derive(Clone, Copy)]
#[repr(u8)]
#[allow(dead_code)] // The family includes roles adopted by the launcher in batches.
pub(super) enum Icon {
    AccountCircle = 0,
    Accounts = 1,
    ActivityBars = 2,
    Add = 3,
    AddRing = 4,
    Appearance = 5,
    Archive = 6,
    Arms = 7,
    Back = 8,
    Ban = 9,
    Book = 10,
    BoxSelected = 11,
    BoxUnselected = 12,
    Bug = 13,
    Cape = 14,
    Check = 15,
    Checked = 16,
    ChevronDown = 17,
    ChevronLeft = 18,
    ChevronRight = 19,
    ChevronUp = 20,
    Clock = 21,
    Close = 22,
    Copy = 23,
    Delete = 24,
    Download = 25,
    DownloadRing = 26,
    Drag = 27,
    Edit = 28,
    External = 29,
    Eye = 30,
    EyeOff = 31,
    Favorite = 32,
    File = 33,
    Filter = 34,
    Flag = 35,
    Folder = 36,
    FolderOpen = 37,
    FontSize = 38,
    Forward = 39,
    Gamepad = 40,
    Grid = 41,
    Health = 42,
    Heart = 43,
    History = 44,
    Home = 45,
    HomeActive = 46,
    Image = 47,
    Import = 48,
    Info = 49,
    Inventory = 50,
    Language = 51,
    LauncherSettings = 52,
    Layers = 53,
    Lightbulb = 54,
    Lights = 55,
    Link = 56,
    Lock = 57,
    Logout = 58,
    Map = 59,
    Message = 60,
    Mod = 61,
    ModList = 62,
    MoreH = 63,
    MoreV = 64,
    Motion = 65,
    Next = 66,
    Notes = 67,
    Notifications = 68,
    Offline = 69,
    Pack = 70,
    Pause = 71,
    Person = 72,
    PersonAdd = 73,
    Pin = 74,
    PixelFont = 75,
    Play = 76,
    Previous = 77,
    Profiles = 78,
    ProfilesActive = 79,
    Queue = 80,
    RadioSelected = 81,
    RadioUnselected = 82,
    Recents = 83,
    Refresh = 84,
    Remove = 85,
    RemoveRing = 86,
    Reorder = 87,
    Repeat = 88,
    Save = 89,
    Screen = 90,
    Search = 91,
    SearchActive = 92,
    Settings = 93,
    Shader = 94,
    Share = 95,
    Shield = 96,
    Shuffle = 97,
    Skins = 98,
    SkinsActive = 99,
    Sliders = 100,
    Sort = 101,
    Sparkles = 102,
    StepCheck = 103,
    StepPrepare = 104,
    StepReady = 105,
    StepTransfer = 106,
    StepVerify = 107,
    Stop = 108,
    Storage = 109,
    Switch = 110,
    Terminal = 111,
    TerminalBare = 112,
    Tool = 113,
    Undo = 114,
    Unpin = 115,
    Updates = 116,
    Upload = 117,
    Volume = 118,
    Warning = 119,
    // Brand marks (trademarks of their owners), appended so the cells above keep their places.
    Discord = 120,
    Messenger = 121,
    GitHub = 122,
}

fn tile(index: u32, base: Rect) -> Option<Rect> {
    let x = index % COLS * CELL;
    let y = index / COLS * CELL;
    if index >= COUNT || x + CELL > base.w || y + CELL > base.h {
        return None;
    }
    let du = (base.u1 - base.u0) / base.w as f32;
    let dv = (base.v1 - base.v0) / base.h as f32;
    Some(Rect {
        u0: base.u0 + x as f32 * du,
        v0: base.v0 + y as f32 * dv,
        u1: base.u0 + (x + CELL) as f32 * du,
        v1: base.v0 + (y + CELL) as f32 * dv,
        w: CELL,
        h: CELL,
    })
}

/// True only when drawn. Absent on PC/game atlases; keep the existing glyph as fallback.
pub(super) fn draw(p: &mut Ui, icon: Icon, cx: f32, cy: f32, size: f32, ink: u32) -> bool {
    if p.fine.get() {
        return super::fine::draw(p, icon, cx, cy, size, ink);
    }
    let Some(rect) = p
        .atlas
        .sprites
        .get("horizon/launcher-contour")
        .and_then(|base| tile(icon as u32, *base))
    else {
        return false;
    };
    let k = p.density / p.batch.scale;
    let half = size * 0.5;
    p.batch.rect_uv(
        (cx - half) * k,
        (cy - half) * k,
        size * k,
        size * k,
        rect,
        ink,
    );
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_candidates_fit_one_padded_atlas_region() {
        let base = Rect {
            u0: 0.0,
            v0: 0.8,
            u1: 1.0,
            v1: 1.0,
            w: 2048,
            h: 256,
        };
        let first = tile(0, base).unwrap();
        let next = tile(1, base).unwrap();
        assert!((first.u1 - next.u0).abs() < 1e-6);
        let row = tile(32, base).unwrap();
        assert!((first.v1 - row.v0).abs() < 1e-6);
        for i in 0..COUNT {
            let rect = tile(i, base).unwrap();
            assert!(rect.u0 >= base.u0 && rect.v0 >= base.v0);
            assert!(rect.u1 <= base.u1 + 1e-6 && rect.v1 <= base.v1 + 1e-6);
        }
        assert!(tile(COUNT, base).is_none());
        assert!(tile(0, Rect { w: 0, ..base }).is_none());
        assert!(tile(32, Rect { h: 64, ..base }).is_none());
    }
}
