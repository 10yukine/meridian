use super::*;
use crate::mobile_launcher::phone_mod_actions::Command;
use crate::mobile_launcher::widgets::HitRect;

const PRIMARY: &str = "orchard";
const OTHER: &str = "pasture";
const SIZE: [u32; 2] = [411, 914];

#[derive(Debug, Clone, PartialEq, Eq)]
enum Mutation {
    Enable(String, String, bool),
    Remove(String, String),
}

struct Store {
    selected: String,
    mods: BTreeMap<String, Vec<ProfileMod>>,
    changes: Vec<Mutation>,
    vanilla: bool,
}

struct Scoped(Arc<Mutex<Store>>);

impl Backend for Scoped {
    fn account(&self) -> Option<Account> {
        Some(Account::Offline { name: "Fixture".to_owned() })
    }
    fn sign_in_microsoft(&mut self) { panic!("unexpected network intent") }
    fn sign_in(&self) -> SignIn { SignIn::Idle }
    fn sign_in_offline(&mut self, _: &str) -> Result<Account, String> { panic!("unexpected sign in") }
    fn sign_out(&mut self) { panic!("unexpected sign out") }
    fn dismiss_sign_in(&mut self) {}
    fn setup(&self) -> Setup { Setup::Ready }
    fn start_setup(&mut self) { panic!("unexpected setup") }
    fn cancel_setup(&mut self) { panic!("unexpected setup cancellation") }
    fn profiles(&self) -> Vec<Profile> {
        let item = |id: &str, name: &str| Profile {
            game: crate::launcher_backend::engines::MAIN.into(),
            id: id.into(), name: name.into(), description: String::new(),
            worlds: 0, mods: 0, size: 0, state: ProfileState::Installed,
        };
        vec![item(VANILLA, "Vanilla"), item(PRIMARY, "Cherry Grove"), item(OTHER, "Pasture")]
    }
    fn profile_kind(&self, id: &str) -> crate::launcher_backend::ProfileKind {
        if id == VANILLA || id == PRIMARY && self.0.lock().unwrap().vanilla {
            crate::launcher_backend::ProfileKind::Vanilla
        } else {
            crate::launcher_backend::ProfileKind::Modded
        }
    }
    fn selected_profile(&self) -> String { self.0.lock().unwrap().selected.clone() }
    fn select_profile(&mut self, id: &str) -> Result<(), String> {
        self.0.lock().unwrap().selected = id.into();
        Ok(())
    }
    fn mods(&self, owner: &str) -> Vec<ProfileMod> {
        self.0.lock().unwrap().mods.get(owner).cloned().unwrap_or_default()
    }
    fn set_mod_enabled(&mut self, owner: &str, id: &str, enabled: bool) -> Result<(), String> {
        let mut data = self.0.lock().unwrap();
        data.mods.get_mut(owner).unwrap().iter_mut().find(|m| m.info.id == id).unwrap().enabled = enabled;
        data.changes.push(Mutation::Enable(owner.into(), id.into(), enabled));
        Ok(())
    }
    fn remove_mod(&mut self, owner: &str, id: &str) -> Result<(), String> {
        let mut data = self.0.lock().unwrap();
        data.mods.get_mut(owner).unwrap().retain(|m| m.info.id != id);
        data.changes.push(Mutation::Remove(owner.into(), id.into()));
        Ok(())
    }
}

fn item(id: &str, name: &str, enabled: bool, local: bool, builtin: bool) -> ProfileMod {
    ProfileMod {
        info: ModInfo {
            id: id.into(), name: name.into(), description: format!("The local fixture description for {name}."),
            version: "1.2.0".into(), size: if local || builtin { 0 } else { 2_400_000 },
        },
        enabled, local, builtin,
    }
}

fn fixture_with_mods(size: [u32; 2]) -> (MobileLauncher, Arc<Mutex<Store>>) {
    let mut data = Store {
        selected: PRIMARY.into(), mods: BTreeMap::new(), changes: Vec::new(), vanilla: false,
    };
    data.mods.insert(PRIMARY.into(), vec![
        item("zoom", "Logical Zoom", true, false, false),
        item("hud", "Bedrock HUD", false, true, true),
        item("local", "Local Sky Colors", false, true, false),
    ]);
    data.mods.insert(OTHER.into(), vec![item("zoom", "Somebody Else's Zoom", true, false, false)]);
    let data = Arc::new(Mutex::new(data));
    let mut l = MobileLauncher::new(Box::new(Scoped(data.clone())));
    l.test_android_add_sheet = true;
    l.motion.on.set(false);
    let [w, h] = size;
    l.set_safe_insets(SafeInsets::minimum(w as f32, h as f32));
    l.open_player_detail();
    click_button(&mut l, size, ButtonId::SelectProfileContent(ProfileContent::Mods));
    let _ = shown(&l, size);
    l.feed_scroll.set(l.feed_limit.get());
    (l, data)
}

fn action(s: Command) -> ButtonId { ButtonId::PhoneModAction(s) }

fn activate(l: &mut MobileLauncher, size: [u32; 2], cmd: Command) {
    assert_eq!(click_button(l, size, action(cmd)), None);
}

fn dots(l: &MobileLauncher, size: [u32; 2]) -> Vec<HitRect> {
    with_ui(size, (0.0, 0.0), |ui| l.layout(&mut Canvas::Hit(ui)))
        .into_iter().filter(|h| matches!(h.id, ButtonId::PhoneModAction(Command::Open(_)))).collect()
}

fn menu_options(l: &MobileLauncher, size: [u32; 2]) -> Vec<ButtonId> {
    assert!(l.phone_installed_actions_open());
    shown(l, size)
}

#[test]
fn row_and_sheet_hit_geometry_in_portrait_and_on_the_pc() {
    for size in [[320, 680], [411, 914], [540, 900]] {
        let (mut l, store) = fixture_with_mods(size);
        let buttons = dots(&l, size);
        assert!(!buttons.is_empty(), "{size:?}");
        let frame = shown(&l, size);
        assert!(!frame.iter().any(|id| matches!(id, ButtonId::ToggleProfileMod(_))));
        for button in &buttons {
            assert!(button.w >= 48.0 && button.h >= 48.0);
            assert!(button.x + button.w + l.safe.right <= size[0] as f32);
        }
        let index = match buttons[0].id { ButtonId::PhoneModAction(Command::Open(i)) => i, _ => unreachable!() };
        let old = (l.route, l.profile_content, l.feed_scroll.get(), l.mods_list_page, l.installed_order);
        activate(&mut l, size, Command::Open(index));
        let controls = with_ui(size, (0.0, 0.0), |ui| l.layout(&mut Canvas::Hit(ui)));
        assert!(!controls.is_empty() && controls.iter().all(|h| {
            matches!(h.id, ButtonId::PhoneModAction(_)) &&
                h.w >= 48.0 && h.h >= 48.0 && h.y + h.h <= size[1] as f32 - l.safe.bottom
        }), "{size:?}");
        assert!(l.escape());
        assert_eq!((l.route, l.profile_content, l.feed_scroll.get(), l.mods_list_page, l.installed_order), old);
        assert!(store.lock().unwrap().changes.is_empty());
    }

    let (mut l, _) = fixture_with_mods(SIZE);
    assert!(!dots(&l, SIZE).is_empty());
    activate(&mut l, SIZE, Command::Open(0));
    assert!(dots(&l, [914, 411]).is_empty());
    assert!(with_ui([914, 411], (0.0, 0.0), |ui| l.click(ui)).is_none());
    assert!(!l.phone_installed_actions_open());
    assert!(shown(&l, [914, 411]).iter().any(|h| matches!(h, ButtonId::ToggleProfileMod(_))));
    l.test_android_add_sheet = false;
    assert!(dots(&l, SIZE).is_empty());
    assert!(shown(&l, SIZE).iter().any(|h| matches!(h, ButtonId::ToggleProfileMod(_))));
    l.set_desktop(true);
    assert!(!dots(&l, [1440, 900]).is_empty(), "the PC has room for both");
    assert!(shown(&l, [1440, 900]).iter().any(|h| matches!(h, ButtonId::ToggleProfileMod(_))));
}

#[test]
fn menu_open_and_dismiss_preserve_native_paint_and_block_underlay_inputs() {
    let (mut l, state) = fixture_with_mods(SIZE);
    l.installed_search = Some("zoom".to_owned());
    l.installed_search_focused = true;
    l.installed_order = InstalledOrder::Name;
    assert!(!dots(&l, SIZE).is_empty());
    let original = account_route_vertices(&l, SIZE);
    let retained = (l.feed_scroll.get(), l.mods_list_page);
    let outside = with_ui(SIZE, (0.0, 0.0), |ui| {
        l.layout(&mut Canvas::Hit(ui)).into_iter().find(|h|
            matches!(h.id, ButtonId::DetailAdd(_)) && h.y < 550.0)
            .map_or((18.0, 48.0), |h| (h.x + h.w * 0.5, h.y + h.h * 0.5))
    });
    activate(&mut l, SIZE, Command::Open(0));
    let after = account_route_vertices(&l, SIZE);
    assert_eq!(&after[..original.len()], &original[..], "the entire native album vertex prefix must stay identical");
    assert!(after.len() > original.len());
    assert!(!l.wants_text());
    l.typed("bad\n");
    l.backspace();
    l.wheel(outside, -90.0);
    l.drag_from(outside);
    l.scroll(5.0, -125.0);
    assert_eq!(l.installed_search.as_deref(), Some("zoom"));
    assert_eq!((l.feed_scroll.get(), l.mods_list_page), retained);
    assert_eq!(with_ui(SIZE, outside, |ui| l.click(ui)), None);
    assert!(!l.phone_installed_actions_open() && l.detail_add.is_none() && l.profile_detail);
    assert_eq!(account_route_vertices(&l, SIZE), original);

    activate(&mut l, SIZE, Command::Open(0));
    let options = with_ui(SIZE, (0.0, 0.0), |ui| l.layout(&mut Canvas::Hit(ui)));
    let grip_y = options[0].y - 92.0; // 105 dp ordinary header; 13 dp down the handle.
    l.drag_from((205.0, grip_y));
    l.scroll(0.0, 56.0);
    assert!(!l.phone_installed_actions_open());
    assert_eq!(account_route_vertices(&l, SIZE), original);
    assert!(state.lock().unwrap().changes.is_empty());
}

#[test]
fn scoped_enable_disable_details_and_remove_are_real_and_explicit() {
    let (mut l, state) = fixture_with_mods(SIZE);
    activate(&mut l, SIZE, Command::Open(0));
    assert_eq!(menu_options(&l, SIZE), [
        action(Command::SetEnabled(false)), action(Command::Details), action(Command::AskRemove),
    ]);
    activate(&mut l, SIZE, Command::Details);
    assert!(matches!(&l.mod_details, Some(info) if info.id == "zoom"));
    click_button(&mut l, SIZE, ButtonId::CloseModDetails);
    assert!(l.mod_details.is_none() && l.profile_detail && l.player_origin.is_some());
    assert!(state.lock().unwrap().changes.is_empty());

    activate(&mut l, SIZE, Command::Open(0));
    // Reorder after opening. Zoom moved from index 0 while both profiles have that id.
    state.lock().unwrap().mods.get_mut(PRIMARY).unwrap().swap(0, 1);
    activate(&mut l, SIZE, Command::SetEnabled(false));
    {
        let s = state.lock().unwrap();
        assert_eq!(s.changes, [Mutation::Enable(PRIMARY.into(), "zoom".into(), false)]);
        assert!(s.mods[OTHER][0].enabled && !s.mods[PRIMARY][1].enabled);
    }
    activate(&mut l, SIZE, Command::Open(1));
    assert!(menu_options(&l, SIZE).contains(&action(Command::SetEnabled(true))));
    activate(&mut l, SIZE, Command::SetEnabled(true));
    activate(&mut l, SIZE, Command::Open(1));
    activate(&mut l, SIZE, Command::AskRemove);
    assert_eq!(menu_options(&l, SIZE), [action(Command::CancelRemove), action(Command::ConfirmRemove)]);
    assert_eq!(state.lock().unwrap().changes.len(), 2, "Choosing Remove is not confirmation");
    activate(&mut l, SIZE, Command::CancelRemove);
    assert_eq!(state.lock().unwrap().changes.len(), 2);
    assert!(menu_options(&l, SIZE).contains(&action(Command::AskRemove)));
    activate(&mut l, SIZE, Command::AskRemove);
    activate(&mut l, SIZE, Command::ConfirmRemove);
    let s = state.lock().unwrap();
    assert_eq!(s.changes, [
        Mutation::Enable(PRIMARY.into(), "zoom".into(), false),
        Mutation::Enable(PRIMARY.into(), "zoom".into(), true),
        Mutation::Remove(PRIMARY.into(), "zoom".into()),
    ]);
    assert!(s.mods[OTHER][0].enabled && s.mods[PRIMARY].iter().all(|m| m.info.id != "zoom"));
    assert!(!l.phone_installed_actions_open() && l.profile_detail && l.route == Route::Home);
}

#[test]
fn immutable_missing_busy_and_foreign_mod_actions_never_reach_backend() {
    let (mut l, state) = fixture_with_mods(SIZE);
    // An imported mod can be removed; a built-in one only switched.
    l.installed_search = Some("local".into());
    activate(&mut l, SIZE, Command::Open(0));
    assert!(menu_options(&l, SIZE).contains(&action(Command::AskRemove)));
    assert!(l.escape());
    for query in ["hud"] {
        l.installed_search = Some(query.into());
        activate(&mut l, SIZE, Command::Open(0));
        assert_eq!(menu_options(&l, SIZE), [action(Command::SetEnabled(true)), action(Command::Details)], "{query}");
        for cmd in [Command::AskRemove, Command::ConfirmRemove] {
            l.click_phone_mod_action(Some(action(cmd)), (0.0, 0.0), (411.0, 914.0));
        }
        assert!(l.escape());
    }
    l.installed_search = None;
    activate(&mut l, SIZE, Command::Open(0));
    activate(&mut l, SIZE, Command::AskRemove);
    state.lock().unwrap().selected = OTHER.into();
    l.click_phone_mod_action(Some(action(Command::ConfirmRemove)), (0.0, 0.0), (411.0, 914.0));
    assert!(!l.phone_installed_actions_open() && state.lock().unwrap().changes.is_empty());

    state.lock().unwrap().selected = PRIMARY.into();
    activate(&mut l, SIZE, Command::Open(0));
    l.file_busy = true;
    assert_eq!(menu_options(&l, SIZE), [action(Command::Details)]);
    l.click_phone_mod_action(Some(action(Command::SetEnabled(false))), (0.0, 0.0), (411.0, 914.0));
    assert!(l.escape());
    l.file_busy = false;
    activate(&mut l, SIZE, Command::Open(0));
    activate(&mut l, SIZE, Command::AskRemove);
    state.lock().unwrap().mods.get_mut(PRIMARY).unwrap().remove(0);
    l.click_phone_mod_action(Some(action(Command::ConfirmRemove)), (0.0, 0.0), (411.0, 914.0));
    assert!(!l.phone_installed_actions_open() && state.lock().unwrap().changes.is_empty());

    state.lock().unwrap().vanilla = true;
    assert!(dots(&l, SIZE).is_empty());
    state.lock().unwrap().selected = VANILLA.into();
    assert!(dots(&l, SIZE).is_empty());
}

#[test]
fn android_profile_mod_enabled_badge_stays_green_in_every_theme() {
    use crate::{mobile_launcher::widgets::palette, ui_theme::color};
    let (mut l, store) = fixture_with_mods(SIZE);
    for theme in 0..palette::THEMES.len() {
        l.theme = theme;
        with_ui(SIZE, (0.0, 0.0), |ui| {
            let hits = l.layout(&mut Canvas::Draw(ui));
            let k = ui.density / ui.batch.scale;
            let checked = hits.iter().filter(|h| matches!(h.id, ButtonId::PhoneModAction(Command::Open(_))))
                .filter(|h| {
                    let cx = h.x + h.w * 0.5 - 52.0;
                    let cy = h.y + h.h * 0.5;
                    ui.batch.vertices.iter().any(|v| {
                        let [x, y] = v.pos.map(|pos| pos / k);
                        (x - cx).abs() <= 12.1 && (y - cy).abs() <= 12.1
                            && v.color == color::hex(0x1ed760, 255)
                    })
                }).count();
            assert_eq!(checked, 1, "only the enabled row paints green in theme {theme}");
        });
    }
    assert!(store.lock().unwrap().changes.is_empty());
}

#[test]
fn android_mod_details_is_a_scrollable_read_only_bottom_sheet() {
    use crate::mobile_launcher::phone_settings_sheet::Kind;
    let (mut l, state) = fixture_with_mods(SIZE);
    state.lock().unwrap().mods.get_mut(PRIMARY).unwrap()[0].info.description =
        "A long local description that wraps and must remain readable. ".repeat(45);
    let baseline = account_route_vertices(&l, SIZE);

    let open = |l: &mut MobileLauncher| {
        activate(l, SIZE, Command::Open(0));
        activate(l, SIZE, Command::Details);
        with_ui(SIZE, (0.0, 0.0), |ui| {
            let hits = l.layout(&mut Canvas::Hit(ui));
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].id, ButtonId::CloseModDetails);
            assert!(hits[0].h >= 48.0);
        });
        let frame = l.phone_settings_sheet.frame().expect("Android details sheet");
        assert_eq!(frame.kind, Kind::ModDetails);
        assert!(frame.actionable());
        assert_eq!(frame.layout.footer.bottom(), frame.layout.window.1 - l.safe.bottom);
        frame
    };
    let frame = open(&mut l);
    let limit = l.phone_settings_sheet_scroll_limit(frame);
    assert!(limit > 0.0);
    let body = frame.layout.body;
    let inside = (body.x + 20.0, body.y + 12.0);
    l.wheel(inside, -65.0);
    assert_eq!(l.phone_settings_sheet.offset(limit), 65.0);
    assert_eq!(with_ui(SIZE, inside, |ui| l.click(ui)), None);
    assert!(l.mod_details.is_some(), "a body tap does not dismiss details");
    assert!(l.escape());
    assert_eq!(account_route_vertices(&l, SIZE), baseline);

    let frame = open(&mut l);
    let scrim = (200.0, frame.layout.top() - 10.0);
    assert_eq!(with_ui(SIZE, scrim, |ui| l.click(ui)), None);
    assert!(l.mod_details.is_none());
    assert_eq!(account_route_vertices(&l, SIZE), baseline);

    let frame = open(&mut l);
    l.drag_from((200.0, frame.layout.top() + 12.0));
    l.scroll(0.0, 55.0);
    assert!(l.mod_details.is_none());
    assert_eq!(account_route_vertices(&l, SIZE), baseline);
    assert!(state.lock().unwrap().changes.is_empty());
}

#[test]
fn imported_mod_warning_is_paint_only_and_matches_share_eligibility() {
    use crate::mobile_launcher::phone_mod_actions::PHONE_MOD_ENABLED_RGB;
    use crate::mobile_launcher::phone_share::IMPORTED_WARNING_RGB;
    use crate::ui_theme::color;

    let (l, _) = fixture_with_mods(SIZE);
    for size in [[320, 680], SIZE] {
        let sample = |enabled, local, builtin| {
            let m = item("fixture", "Fixture", enabled, local, builtin);
            with_ui(size, (0.0, 0.0), |ui| {
                let mut hits = Vec::new();
                l.draw_phone_profile_mod_row(
                    &mut Canvas::Draw(ui),
                    &mut hits,
                    16.0,
                    144.0,
                    size[0] as f32 - 32.0,
                    super::super::phone_mod_actions::ROW,
                    PRIMARY,
                    &m,
                );
                let painted = |rgb| {
                    ui.batch
                        .vertices
                        .iter()
                        .any(|v| v.color == color::hex(rgb, 255))
                };
                (
                    hits.into_iter()
                        .map(|h| (h.x, h.y, h.w, h.h))
                        .collect::<Vec<_>>(),
                    painted(IMPORTED_WARNING_RGB),
                    painted(PHONE_MOD_ENABLED_RGB),
                )
            })
        };
        let (hits, note, check) = sample(true, true, false);
        assert!(note && check);
        for (active, local, builtin) in [
            (true, false, false),
            (true, true, true),
            (false, true, false),
        ] {
            let (same, note, check) = sample(active, local, builtin);
            assert_eq!(hits, same, "only the pixels of the subtitle may change");
            assert!(!note, "not a local dependency in this profile");
            assert_eq!(check, active);
        }
    }
}
