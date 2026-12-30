//! Drive the real shell hit map with an offline, in-memory backend only.
use super::super::desktop_menu::{LibraryOrder, Menu};
use super::*;

fn fixture() -> MobileLauncher {
    let mut backend = StubBackend {
        accounts: vec![Account::Offline {
            name: "Player".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        ..StubBackend::default()
    };
    for (name, mods) in [("Zebra", 9), ("Alpine", 3), ("Azure", 4)] {
        let mut p = backend.profiles[0].clone();
        p.name = name.to_owned();
        p.id = name.to_lowercase();
        p.mods = mods;
        backend.profiles.push(p);
    }
    let mut l = MobileLauncher::new(Box::new(backend));
    l.set_desktop(true);
    l
}

fn point(l: &MobileLauncher, size: [u32; 2], id: ButtonId) -> (f32, f32) {
    with_ui(size, (0.0, 0.0), |ui| {
        let hits = l.layout(&mut Canvas::Hit(ui));
        let h = hits
            .iter()
            .find(|h| h.id == id)
            .unwrap_or_else(|| panic!("missing {id:?}"));
        (h.x + h.w * 0.5, h.y + h.h * 0.5)
    })
}

fn rows(l: &MobileLauncher, size: [u32; 2]) -> Vec<usize> {
    shown(l, size)
        .into_iter()
        .filter_map(|id| match id {
            ButtonId::SelectProfile(i) => Some(i),
            _ => None,
        })
        .collect()
}

#[test]
fn installed_popovers_swallow_background_hits_and_picker_cancel_returns_in_place() {
    for size in [[1024, 576], [1366, 800], [1440, 900], [1920, 1080]] {
        let mut l = fixture();
        click_button(&mut l, size, ButtonId::SelectProfile(1));
        let selected = l.backend.selected_profile();
        let search = point(&l, size, ButtonId::SearchInstalled);
        click_button(&mut l, size, ButtonId::SortContents);
        assert_hits_fit_without_overlap(&l, size, "installed sort menu");
        assert!(l.panel_model.get().is_none() && l.library.layout.get().is_none());
        l.search_shortcut();
        assert!(l.installed_sort_open && !l.browsing);
        assert!(with_ui(size, search, |ui| l.click(ui)).is_none());
        assert!(!l.installed_sort_open && l.installed_search.is_none());
        assert_eq!(l.route, Route::Home);
        assert_eq!(l.backend.selected_profile(), selected);
        click_button(&mut l, size, ButtonId::SortContents);
        click_button(
            &mut l,
            size,
            ButtonId::SetInstalledOrder(InstalledOrder::Name),
        );
        assert_eq!(l.installed_order, InstalledOrder::Name);
        assert!(!l.installed_sort_open);

        click_button(
            &mut l,
            size,
            ButtonId::SelectProfileContent(ProfileContent::Imported),
        );
        let account = point(&l, size, ButtonId::Desktop(DesktopCommand::Account));
        click_button(&mut l, size, ButtonId::OpenInstalledImport);
        assert_hits_fit_without_overlap(&l, size, "import file chooser");
        assert!(l.panel_model.get().is_none() && l.library.layout.get().is_none());
        l.search_shortcut();
        assert!(l.installed_import_open && !l.browsing);
        assert!(with_ui(size, account, |ui| l.click(ui)).is_none());
        assert!(!l.installed_import_open && l.library.menu.is_none());
        assert_eq!(l.route, Route::Home);
        assert_eq!(l.backend.selected_profile(), selected);
        click_button(&mut l, size, ButtonId::OpenInstalledImport);
        assert!(matches!(
            click_button(&mut l, size, ButtonId::ImportFile(ImportKind::Mod)),
            Some(Action::ImportFile(ImportKind::Mod))
        ));
        assert!(l.file_busy && !l.installed_import_open);
        l.file_transfer_finished(None);
        assert!(!l.file_busy && l.installed_import_open);
        assert_eq!(l.profile_content, ProfileContent::Imported);
        assert_eq!(l.backend.selected_profile(), selected);
        click_button(&mut l, size, ButtonId::CloseInstalledImport);
        assert!(!l.installed_import_open && !l.desktop_feed);
        assert_eq!(l.route, Route::Home);
    }
}

#[test]
fn log_search_and_wheel_are_modal_from_settings_and_escape_closes_one_layer() {
    let size = [1366, 800];
    let mut l = MobileLauncher::new(Box::new(StubBackend {
        accounts: vec![Account::Offline {
            name: "Player".into(),
        }],
        active: Some(0),
        setup: Setup::Ready,
        log: (0..100)
            .map(|i| format!("[{i}] [main/INFO]: line {i}"))
            .collect(),
        ..StubBackend::default()
    }));
    l.set_desktop(true);
    click_button(&mut l, size, ButtonId::OpenSettings);
    click_button(&mut l, size, ButtonId::OpenLog);
    assert_hits_fit_without_overlap(&l, size, "settings game log");
    let before = l.settings_scroll;
    l.wheel((670.0, 440.0), 35.0);
    assert!(l.log_scroll > 0.0);
    assert_eq!(l.settings_scroll, before);
    click_button(&mut l, size, ButtonId::ToggleLogSearch);
    assert!(l.wants_text());
    l.typed("line 9\n");
    assert_eq!(l.log_query, "line 9");
    assert!(!l.wants_text());
    assert!(l.escape());
    assert!(l.log_open && !l.log_search_open && l.log_query.is_empty());
    assert!(l.escape());
    assert_eq!(l.route, Route::Settings);
    assert!(!l.log_open);
}

#[test]
fn header_sign_out_cancel_returns_to_accounts_then_restores_the_origin() {
    let mut l = fixture();
    let size = [1366, 800];
    click_button(&mut l, size, ButtonId::OpenSettings);
    click_button(&mut l, size, ButtonId::Desktop(DesktopCommand::Account));
    click_button(&mut l, size, ButtonId::Desktop(DesktopCommand::SignOut));
    assert_hits_fit_without_overlap(&l, size, "sign out from header");
    click_button(&mut l, size, ButtonId::Desktop(DesktopCommand::Dismiss));
    assert_eq!(l.route, Route::AccountSwitcher);
    assert_eq!(l.backend.accounts().len(), 1);
    l.search_shortcut();
    assert_eq!(l.route, Route::AccountSwitcher);
    assert!(!l.browsing);
    click_button(&mut l, size, ButtonId::SettingsBack);
    assert_eq!(l.route, Route::Settings);
}

#[test]
fn account_menu_consumes_outside_clicks_keeps_routes_and_requires_confirmation() {
    use DesktopCommand::*;
    for size in [[1024, 576], [1366, 800], [1440, 900], [1920, 1080]] {
        let mut l = fixture();
        click_button(&mut l, size, ButtonId::Desktop(Account));
        let ids = shown(&l, size);
        for id in [
            ButtonId::Desktop(Profile),
            ButtonId::OpenAccountSwitcher,
            ButtonId::OpenHealthModal,
            ButtonId::OpenLog,
            ButtonId::OpenSettings,
            ButtonId::Desktop(Discord),
            ButtonId::OpenSourceCode,
            ButtonId::Desktop(SignOut),
        ] {
            assert!(ids.contains(&id), "{id:?} missing at {size:?}");
        }
        assert!(!ids.contains(&ButtonId::PlaySelected));
        assert_hits_fit_without_overlap(&l, size, "desktop account menu");
        assert!(with_ui(size, (2.0, 2.0), |ui| l.click(ui)).is_none());
        assert!(l.library.menu.is_none());
        assert_eq!(l.route, Route::Home);
        click_button(&mut l, size, ButtonId::Desktop(Account));
        click_button(&mut l, size, ButtonId::Desktop(Profile));
        assert!(l.library.profile_overview);
        assert_hits_fit_without_overlap(&l, size, "desktop profile");
        click_button(&mut l, size, ButtonId::EditSkin);
        assert!(l.wardrobe_open && l.library.profile_overview);
        assert!(l.escape());
        assert!(l.library.profile_overview && !l.wardrobe_open);
        click_button(&mut l, size, ButtonId::OpenAccountSwitcher);
        assert_hits_fit_without_overlap(&l, size, "accounts modal");
        click_button(&mut l, size, ButtonId::RemoveAccount(0));
        assert_eq!(l.backend.accounts().len(), 1);
        assert_hits_fit_without_overlap(&l, size, "sign out confirmation");
        assert!(l.escape());
        assert_eq!(l.route, Route::AccountSwitcher);
        click_button(&mut l, size, ButtonId::SettingsBack);
        assert_eq!(l.route, Route::Skins);
        click_button(&mut l, size, ButtonId::Desktop(Account));
        click_button(&mut l, size, ButtonId::Desktop(SignOut));
        assert_eq!(l.backend.accounts().len(), 1);
        click_button(&mut l, size, ButtonId::Desktop(ConfirmSignOut));
        assert!(l.backend.accounts().is_empty());
    }
}

#[test]
fn profile_search_never_navigates_and_all_three_orders_keep_pins_first() {
    let size = [1440, 900];
    let mut l = fixture();
    click_button(&mut l, size, ButtonId::ToggleProfileSearch);
    assert!(l.wants_text());
    l.typed("aZ");
    assert_eq!(rows(&l, size), vec![3]);
    assert!(!l.browsing && l.route == Route::Home);
    l.backspace();
    assert_eq!(rows(&l, size), vec![0, 1, 2, 3]);
    l.typed("lp");
    assert_eq!(rows(&l, size), vec![2]);
    click_button(&mut l, size, ButtonId::SelectProfile(2));
    assert!(!l.wants_text() && l.library.query.is_empty());
    click_button(&mut l, size, ButtonId::PinProfile(0));
    for (order, expected) in [
        (LibraryOrder::Name, vec![0, 2, 3, 1]),
        (LibraryOrder::ModCount, vec![0, 1, 3, 2]),
        (LibraryOrder::Recents, vec![0, 1, 2, 3]),
    ] {
        click_button(&mut l, size, ButtonId::LibrarySort);
        assert_hits_fit_without_overlap(&l, size, "profile sort");
        click_button(&mut l, size, ButtonId::ChooseLibrarySort(order));
        assert_eq!(rows(&l, size), expected);
    }
    l.set_game_running(Some(std::time::Instant::now()));
    l.set_game_running(None);
    click_button(&mut l, size, ButtonId::Desktop(DesktopCommand::Detail));
    assert_eq!(rows(&l, size), vec![0, 2, 1, 3]);
}

#[test]
fn menu_create_cancel_edit_and_delete_target_only_the_chosen_profile() {
    let size = [1366, 800];
    let mut l = fixture();
    let button = |cmd| ButtonId::Desktop(cmd);
    click_button(&mut l, size, button(DesktopCommand::NewProfile));
    l.typed("Unsaved");
    assert_hits_fit_without_overlap(&l, size, "new profile");
    assert_eq!(l.backend.profiles().len(), 4);
    assert!(l.escape());
    assert_eq!(l.backend.profiles().len(), 4);
    click_button(&mut l, size, button(DesktopCommand::NewProfile));
    l.typed("New pack\n");
    assert_eq!(l.backend.profiles().len(), 5);
    assert!(l.library.menu.is_none());
    assert_eq!(l.route, Route::Home);
    shown(&l, size);
    let model = l.panel_model.get().unwrap();
    assert!(!with_ui(size, (model.0 + 5.0, model.1 + 5.0), |ui| l
        .desktop_profile_context(ui)));
    let zebra = point(&l, size, ButtonId::SelectProfile(1));
    assert!(with_ui(size, zebra, |ui| l.desktop_profile_context(ui)));
    assert_eq!(l.backend.selected_profile(), "zebra");
    assert_hits_fit_without_overlap(&l, size, "modded profile menu");
    click_button(&mut l, size, button(DesktopCommand::EditProfile));
    l.typed(" II\n");
    assert_eq!(l.backend.profiles()[1].name, "Zebra II");
    click_button(&mut l, size, button(DesktopCommand::ProfileOptions));
    click_button(&mut l, size, ButtonId::DeleteTabProfile);
    assert_eq!(l.confirm_remove_profile.as_ref().unwrap().0, "zebra");
    assert_eq!(l.backend.profiles().len(), 5);
    click_button(&mut l, size, ButtonId::CancelRemoveProfile);
    assert_eq!(l.backend.profiles().len(), 5);
}

#[test]
fn first_run_preview_rotates_but_never_becomes_a_skin_slot() {
    use super::super::{desktop::preview_mannequin, widgets::skin_quads};
    let model = preview_mannequin();
    assert!(std::ptr::eq(model, preview_mannequin()));
    let front = skin_quads(model, false, 0.0, 0.0, None);
    let back = skin_quads(model, false, std::f32::consts::PI, 0.0, None);
    assert!(!front.is_empty() && !back.is_empty());
    let color = |q: &([[f32; 2]; 4], f32, u32)| q.2;
    let mut front_colors = front.iter().map(color).collect::<Vec<_>>();
    let mut back_colors = back.iter().map(color).collect::<Vec<_>>();
    front_colors.sort_unstable();
    back_colors.sort_unstable();
    assert_ne!(
        front_colors, back_colors,
        "front and back need visible orientation cues"
    );
    for size in [[1024, 576], [1366, 800], [1440, 900], [1920, 1080]] {
        let mut l = fixture();
        let account = l.backend.account().unwrap();
        assert!(l.backend.player_skin(&account).is_none());
        let ids = shown(&l, size);
        assert!(!ids.iter().any(|id| matches!(id, ButtonId::CycleSkin(_))));
        let (x, y, w, h) = l.panel_model.get().unwrap();
        let original = l.skin_yaw;
        l.drag_from((x + w * 0.5, y + h * 0.5));
        l.scroll(75.0, 43.0);
        assert_ne!(l.skin_yaw, original);
        click_button(&mut l, size, ButtonId::EditSkin);
        let ids = shown(&l, size);
        assert!(ids.contains(&ButtonId::PickSkin));
        assert!(!ids.contains(&ButtonId::UseSkin));
        assert!(!ids.iter().any(|id| matches!(id, ButtonId::CycleSkin(_))));
        assert_hits_fit_without_overlap(&l, size, "first-run preview");
        click_button(&mut l, size, ButtonId::SkinArms(true));
        assert!(!shown(&l, size).contains(&ButtonId::UseSkin));
        click_button(&mut l, size, ButtonId::ResetSkinView);
        assert_eq!((l.skin_yaw, l.skin_pitch), (-0.44, 0.15));
        click_button(&mut l, size, ButtonId::CloseWardrobe);
        assert!(l.backend.skin_slots(&account).iter().all(Option::is_none));
        assert!(l.skin_pick.is_none() && !l.skin_uploading);
        assert_eq!(l.route, Route::Home);
    }
}

#[test]
fn model_keyboard_requires_focus_and_expand_preserves_the_current_page() {
    let mut l = fixture();
    let size = [1024, 576];
    assert!(!l.rotate_focused_preview(true));
    shown(&l, size);
    let (x, y, w, h) = l.panel_model.get().unwrap();
    l.drag_from((x + w * 0.5, y + h * 0.5));
    l.scroll(75.0, 43.0);
    assert!((l.skin_yaw - 0.91).abs() < 0.0001 && (l.skin_pitch - 0.58).abs() < 0.0001);
    assert!(l.rotate_focused_preview(false));
    assert!((l.skin_yaw - 0.66).abs() < 0.0001);
    click_button(&mut l, size, ButtonId::ToggleProfileSearch);
    assert!(!l.rotate_focused_preview(true));
    l.typed("V");
    assert_eq!(l.library.query, "V");
    assert!(l.escape());
    click_button(
        &mut l,
        size,
        ButtonId::Desktop(DesktopCommand::ExpandWardrobe),
    );
    assert!(l.wardrobe_open && l.route == Route::Home);
    assert!(l.escape());
    assert!(!l.wardrobe_open && !l.desktop_feed);
    click_button(&mut l, size, ButtonId::Desktop(DesktopCommand::Website));
    assert!(matches!(l.library.menu, Some(Menu::Website)));
    assert!(l.escape());
    click_button(&mut l, size, ButtonId::Desktop(DesktopCommand::News));
    assert_hits_fit_without_overlap(&l, size, "news menu");
    click_button(&mut l, size, ButtonId::Desktop(DesktopCommand::Release));
    assert!(matches!(l.library.menu, Some(Menu::Release)));
    assert!(l.escape());
}

#[test]
fn phone_active_profile_menu_keeps_selection_and_rename_survives_the_keyboard() {
    for full in [[390, 844], [844, 390], [856, 384]] {
        let mut l = fixture();
        l.set_desktop(false);
        l.handle_button(ButtonId::SelectProfile(1));
        let old = l.backend.selected_profile();
        let start = (l.route, l.profile_content, l.profile_detail);
        l.library.menu_anchor = (full[0] as f32 - 24.0, 60.0);
        l.handle_button(ButtonId::ProfileOptions);
        assert_hits_fit_without_overlap(&l, full, "phone selected profile menu");
        assert_eq!(l.backend.selected_profile(), old);
        click_button(&mut l, full, ButtonId::Desktop(DesktopCommand::EditProfile));
        assert!(l.wants_text());
        for keyboard in [[390, 304], [844, 190], [856, 142], [856, 98]] {
            assert_hits_fit_without_overlap(&l, keyboard, "phone selected profile edit");
        }
        l.typed(" 2\n");
        assert_eq!(l.backend.profiles()[1].name, "Zebra 2");
        assert_eq!(l.backend.selected_profile(), old);
        assert_eq!((l.route, l.profile_content, l.profile_detail), start);
        l.handle_button(ButtonId::ProfileOptions);
        click_button(&mut l, full, ButtonId::DeleteTabProfile);
        assert_eq!(l.confirm_remove_profile.as_ref().unwrap().0, old);
        click_button(&mut l, full, ButtonId::CancelRemoveProfile);
        assert_eq!(l.backend.profiles().len(), 4);
    }
}

/// Opt-in only. `MERIDIAN_DESKTOP_PROOF` must name a fresh directory. This is the real renderer
/// and hit map with a fake backend, NOT a running Windows host or a production asset screenshot.
#[test]
#[ignore = "manual desktop UI proof; optionally requires a software Vulkan adapter"]
fn desktop_native_route_proof() {
    use serde_json::json;
    use std::{fs, path::PathBuf};

    let dir =
        PathBuf::from(std::env::var_os("MERIDIAN_DESKTOP_PROOF").expect("set fresh proof dir"));
    fs::create_dir(&dir).expect("never overwrite earlier captures");
    let mut render = std::env::var_os("MERIDIAN_SOFTWARE_VULKAN").is_some();
    let root = horizon_assets::resource_source::ResourceSource::directory(PathBuf::from(
        "/nonexistent/horizon-test-assets",
    ));
    let atlas = HudAtlas::build(&root).unwrap();
    for size in [[1024, 576], [1366, 800], [1440, 900], [1920, 1080]] {
        let mut backend = StubBackend {
            accounts: vec![Account::Offline {
                name: "Player".into(),
            }],
            active: Some(0),
            setup: Setup::Ready,
            profiles: fixture().backend.profiles(),
            ..StubBackend::default()
        };
        // Directional test texture: turns cannot be hidden by a uniform-colour or transparent skin.
        for (slot, slim) in [(3, true), (0, false)] {
            backend.save_skin_slot(slot, vec![slot as u8], slim);
            let mut pixels = Vec::with_capacity(64 * 64 * 4);
            for y in 0..64_u8 {
                for x in 0..64_u8 {
                    pixels.extend_from_slice(&[
                        if slim { 210 } else { 80 },
                        45 + x * 3,
                        45 + y * 3,
                        255,
                    ]);
                }
            }
            let mut skins = backend.skins.lock().unwrap();
            skins.slots.values_mut().next().unwrap()[slot]
                .as_mut()
                .unwrap()
                .skin = pixels.into();
        }
        let mut l = MobileLauncher::new(Box::new(backend));
        l.set_desktop(true);
        l.motion.on.set(false);
        let mut trace = Vec::new();
        let viewport = format!("{}x{}", size[0], size[1]);
        let mut capture = |l: &MobileLauncher, state: &str, action: &str| {
            assert_hits_fit_without_overlap(l, size, state);
            if render {
                crate::ui_theme::reset_atlas();
            }
            let mut batch = HudBatch::scratch(size);
            let mut ui = Ui::new(&atlas, &mut batch, (-1.0, -1.0));
            l.draw(&mut ui);
            let hits = l
                .layout(&mut Canvas::Hit(&ui))
                .iter()
                .map(|r| json!({"id": format!("{:?}",r.id), "rect":[r.x,r.y,r.w,r.h]}))
                .collect::<Vec<_>>();
            let dims = (ui.w, ui.h);
            ui.finish();
            let mut screenshot = None;
            if render {
                match horizon_client_render::gfx::entity_pixel_test::render_hud(
                    &batch, &atlas, size,
                ) {
                    Ok(rgba) => {
                        let path = format!("{state}-{viewport}.png");
                        let mut enc = png::Encoder::new(
                            fs::File::create_new(dir.join(&path)).unwrap(),
                            size[0],
                            size[1],
                        );
                        enc.set_color(png::ColorType::Rgba);
                        enc.set_depth(png::BitDepth::Eight);
                        enc.write_header().unwrap().write_image_data(&rgba).unwrap();
                        screenshot = Some(path);
                    }
                    Err(e) => {
                        fs::write(dir.join("renderer-unavailable.txt"), e).unwrap();
                        render = false;
                    }
                }
            }
            trace.push(json!({
                "state":state,"action":action,"target_px":size,"viewport_dp":dims,
                "route":format!("{:?}",l.route),"feed":l.desktop_feed,"wardrobe":l.wardrobe_open,
                "profile_overview":l.route==Route::Skins && l.library.profile_overview,
                "profile":l.backend.selected_profile(), "yaw":l.skin_yaw,"pitch":l.skin_pitch,
                "slot":l.skin_slot,"model_bounds":l.panel_model.get(),"menu_bounds":l.library.menu_bounds.get(),
                "filter":l.library.filter,"query":l.library.query,"sort":format!("{:?}",l.library.order),
                "screenshot":screenshot,"hits":hits,"vertices":batch.vertices.len(),
            }));
            fs::write(
                dir.join(format!("routes-{viewport}.json")),
                serde_json::to_vec_pretty(&trace).unwrap(),
            )
            .unwrap();
        };
        capture(&l, "detail", "initial");
        let (x, y, w, h) = l.panel_model.get().unwrap();
        l.drag_from((x + w * 0.5, y + h * 0.5));
        l.scroll(75.0, 43.0);
        capture(&l, "rotated", "drag(75,43)");
        for (state, id) in [
            ("next-skin", ButtonId::CycleSkin(true)),
            ("previous-skin", ButtonId::CycleSkin(false)),
            ("wardrobe", ButtonId::EditSkin),
            ("reset", ButtonId::ResetSkinView),
            ("closed", ButtonId::CloseWardrobe),
            ("account-menu", ButtonId::Desktop(DesktopCommand::Account)),
            ("profile", ButtonId::Desktop(DesktopCommand::Profile)),
            (
                "account-menu-profile",
                ButtonId::Desktop(DesktopCommand::Account),
            ),
            ("accounts", ButtonId::OpenAccountSwitcher),
            ("back-profile", ButtonId::SettingsBack),
            ("feed", ButtonId::GoHome),
            ("profile-search", ButtonId::ToggleProfileSearch),
        ] {
            let pos = point(&l, size, id);
            assert!(with_ui(size, pos, |ui| l.click(ui)).is_none());
            capture(&l, state, &format!("click {id:?} at {pos:?}"));
        }
        l.typed("Azure");
        capture(&l, "profile-filtered", "type Azure");
        click_button(&mut l, size, ButtonId::SelectProfile(3));
        capture(&l, "detail-azure", "click SelectProfile(3)");
        for (state, id) in [
            (
                "profile-options",
                ButtonId::Desktop(DesktopCommand::ProfileOptions),
            ),
            (
                "edit-profile",
                ButtonId::Desktop(DesktopCommand::EditProfile),
            ),
            ("cancel-profile", ButtonId::Desktop(DesktopCommand::Dismiss)),
            ("settings", ButtonId::OpenSettings),
            ("game-log", ButtonId::OpenLog),
            ("settings-after-log", ButtonId::CloseLog),
        ] {
            assert!(click_button(&mut l, size, id).is_none());
            capture(&l, state, &format!("click {id:?}"));
        }
    }
}
