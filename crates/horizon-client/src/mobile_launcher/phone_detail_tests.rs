use super::*;
use crate::mobile_launcher::phone_detail::Command;
use crate::launcher_backend::ProfileKind;

const MODDED: &str = "orchard";
fn id(command: Command) -> ButtonId { ButtonId::PhoneDetail(command) }

fn detail(size: [u32;2]) -> MobileLauncher {
    let mut launcher = android_add_fixture(size);
    launcher.motion.on.set(false);
    launcher.test_android_profile_create = true;
    launcher.open_player_detail();
    launcher
}

fn open(launcher: &mut MobileLauncher, size: [u32;2]) {
    assert_eq!(click_button(launcher, size, ButtonId::ProfileOptions), None);
    assert!(matches!(launcher.library.menu, Some(DesktopMenu::PhoneDetail(_))));
}

#[test]
fn share_from_either_button_is_local_reversible_and_has_no_host_action() {
    let size = [411, 914];
    let mut l = detail(size);
    let state = (l.status_note.clone(), l.backend.profiles(), l.backend.selected_profile());
    let before = account_route_vertices(&l, size);
    for command in [Command::ToolbarShare, Command::Share] {
        if command == Command::Share { open(&mut l, size); }
        assert!(click_button(&mut l, size, id(command)).is_none());
        use crate::mobile_launcher::{phone_share::Command as Share, profile_poster};
        let mut expected=profile_poster::Style::ALL.into_iter().map(|s|id(Command::Poster(Share::Style(s)))).collect::<Vec<_>>();
        expected.extend([id(Command::Poster(Share::CopyImage)),id(Command::Poster(Share::Messenger)),
            id(Command::Poster(Share::Discord)),id(Command::Poster(Share::More)),id(Command::Done)]);
        assert_eq!(shown(&l,size),expected);
        assert!(click_button(&mut l,size,id(Command::Poster(Share::Style(profile_poster::Style::Night)))).is_none());
        assert!(!l.file_busy && l.resume_installed_import.is_none() && !l.diagnostics_exporting);
        assert!(!l.installed_import_open && l.icon_editor.is_none() && l.detail_add.is_none());
        assert!(l.pending_open.is_none() && l.updates.state() == crate::launcher_backend::update::State::Idle);
        assert_eq!((l.status_note.clone(), l.backend.profiles(), l.backend.selected_profile()), state);
        click_button(&mut l, size, id(Command::Done));
        assert!(l.library.menu.is_none() && l.profile_detail);
        assert!(account_route_vertices(&l, size) == before, "Share did not reflow Detail");
    }
}

#[test]
fn menu_add_uses_the_existing_scoped_sheet_and_never_an_import_picker() {
    let size = [411, 914];
    let mut l = detail(size);
    for (from, expected) in [
        (ProfileContent::Packs, ProfileContent::Packs),
        (ProfileContent::Shaders, ProfileContent::Shaders),
        (ProfileContent::Mods, ProfileContent::Mods),
        (ProfileContent::Imported, ProfileContent::Packs),
    ] {
        if from == ProfileContent::Imported {
            // No chip upright; a wider layout can still leave the profile on Imported.
            assert!(!shown(&l, size).contains(&ButtonId::SelectProfileContent(from)));
            l.handle_button(ButtonId::SelectProfileContent(from));
        } else {
            click_button(&mut l, size, ButtonId::SelectProfileContent(from));
        }
        l.installed_search = Some("keep".into());
        l.installed_order = super::super::InstalledOrder::Name;
        shown(&l, size);
        l.feed_scroll.set(l.feed_limit.get().min(28.0));
        let scroll = l.feed_scroll.get();
        open(&mut l, size);
        assert_eq!(click_button(&mut l, size, id(Command::AddContent)), None);
        let sheet = l.detail_add.as_ref().unwrap();
        assert_eq!(sheet.kind, expected);
        assert_eq!(sheet.profile_id, MODDED);
        assert!(!l.installed_import_open && !l.file_busy && !l.add_pack_search.busy());
        assert!(l.library.menu.is_none() && l.profile_detail && l.route == Route::Home);
        assert!(l.escape());
        assert_eq!(l.profile_content, from);
        assert_eq!(l.feed_scroll.get(), scroll);
        assert_eq!(l.installed_search.as_deref(), Some("keep"));
        assert_eq!(l.installed_order, super::super::InstalledOrder::Name);
    }
}

#[test]
fn named_vanilla_can_rename_and_change_cover_without_unlocking_premade_vanilla() {
    let size = [411, 914];
    let mut l = detail(size);
    let my_id = l.backend.create_named_vanilla("Quiet World", crate::launcher_backend::engines::MAIN).unwrap();
    l.backend.select_profile(&my_id).unwrap();
    assert_eq!(l.backend.profile_kind(&my_id), ProfileKind::Vanilla);
    assert_ne!(my_id, VANILLA);
    open(&mut l, size);
    click_button(&mut l, size, id(Command::Name));
    assert!(matches!(&l.library.menu, Some(DesktopMenu::ProfileForm { id: Some(bound), name, .. })
        if *bound == my_id && name == "Quiet World"));
    click_button(&mut l, size, ButtonId::Desktop(DesktopCommand::FocusName));
    for _ in "Quiet World".chars() { l.backspace(); }
    l.typed("Cherry Grove");
    click_button(&mut l, size, ButtonId::Desktop(DesktopCommand::SaveProfile));
    assert!(matches!(&l.library.menu, Some(DesktopMenu::ProfileForm { error: Some(_), .. })));
    assert!(l.backend.profiles().iter().any(|p| p.id == my_id && p.name == "Quiet World"));
    for _ in "Cherry Grove".chars() { l.backspace(); }
    l.typed("Fresh Field");
    click_button(&mut l, size, ButtonId::Desktop(DesktopCommand::SaveProfile));
    assert!(l.backend.profiles().iter().any(|p| p.id == my_id && p.name == "Fresh Field"));
    assert!(l.profile_detail && l.library.menu.is_none());
    assert_eq!(l.backend.selected_profile(), my_id);

    // Imported does not invoke a picker and a stale Mods tab is not available to a Vanilla kind.
    for content in [ProfileContent::Imported, ProfileContent::Mods] {
        l.profile_content = content;
        open(&mut l, size);
        assert_eq!(click_button(&mut l, size, id(Command::AddContent)), None);
        let add = l.detail_add.as_ref().unwrap();
        assert_eq!((add.profile_id.as_str(), add.kind), (my_id.as_str(), ProfileContent::Packs));
        assert!(l.escape());
        assert_eq!(l.profile_content, content);
        assert!(!l.file_busy && !l.installed_import_open);
    }
    l.profile_content = ProfileContent::Packs;

    open(&mut l, size);
    assert!(click_button(&mut l, size, id(Command::Cover)).is_none());
    assert!(l.icon_editor.is_some() && l.library.menu.is_none());
    assert!(shown(&l, size).contains(&ButtonId::UploadIcon));
    assert!(l.escape());
    assert!(l.icon_editor.is_none() && l.profile_detail);

    l.backend.select_profile(VANILLA).unwrap();
    assert_eq!(l.backend.profile_kind(VANILLA), ProfileKind::Vanilla);
    assert!(!shown(&l, size).contains(&ButtonId::EditIcon));
    open(&mut l, size);
    for command in [Command::Name, Command::Cover, Command::Delete] {
        assert!(!shown(&l, size).contains(&id(command)));
        assert!(l.handle_phone_detail(command, (411.0, 914.0)).is_none());
    }
    assert!(l.icon_editor.is_none() && l.confirm_remove_profile.is_none());
    assert!(l.backend.profiles().iter().any(|p| p.id == VANILLA && p.name == "Vanilla"));
}

#[test]
fn profile_change_invalidates_every_row_including_add_pin_cover_and_delete() {
    let size = [411, 914];
    let mut l = detail(size);
    let pin = l.pinned(MODDED);
    open(&mut l, size);
    l.backend.select_profile(VANILLA).unwrap();
    assert!(shown(&l, size).is_empty());
    for command in [Command::Share, Command::AddContent, Command::Pin, Command::Name, Command::Cover, Command::Delete] {
        assert!(l.handle_phone_detail(command, (411.0, 914.0)).is_none());
        assert!(matches!(&l.library.menu, Some(DesktopMenu::PhoneDetail(sheet)) if sheet.profile_id == MODDED));
    }
    assert!(l.detail_add.is_none() && l.confirm_remove_profile.is_none() && l.icon_editor.is_none());
    assert_eq!(l.pinned(MODDED), pin);
    assert!(!l.pinned(VANILLA));
    assert!(l.escape());
    assert!(l.profile_detail);
}

#[test]
fn compact_menu_scroll_and_grip_never_move_or_trigger_the_underlay() {
    let full = [411, 914];
    let compact = [255, 384];
    let mut l = detail(full);
    open(&mut l, full);
    l.set_safe_insets(SafeInsets { left: 3.0, top: 28.0, right: 3.0, bottom: 32.0 });
    let ids = shown(&l, compact);
    assert!(ids.contains(&id(Command::Share)) && !ids.contains(&id(Command::Delete)));
    assert_hits_fit_without_overlap(&l, compact, "compact Detail settings before scroll");
    let old = l.feed_scroll.get();
    let (y, list_y) = with_ui(compact, (0.0, 0.0), |ui| {
        let hits = l.layout(&mut Canvas::Hit(ui));
        let row = hits.iter().find(|r| r.id == id(Command::Share)).unwrap();
        (l.library.menu_bounds.get().unwrap().1, row.y + 10.0)
    });
    l.drag_from((30.0, y - 3.0));
    l.scroll(0.0, -999.0);
    assert_eq!(shown(&l, compact), ids, "outside drag cannot scroll the sheet");
    l.drag_from((30.0, list_y));
    l.scroll(0.0, -999.0);
    assert!(shown(&l, compact).contains(&id(Command::Delete)));
    assert_hits_fit_without_overlap(&l, compact, "compact Detail settings after scroll");
    assert_eq!(l.feed_scroll.get(), old);
    assert!(l.confirm_remove_profile.is_none());
    l.drag_from((100.0, y + 10.0));
    l.scroll(0.0, 62.0);
    assert!(l.library.menu.is_none() && l.profile_detail);
    assert_eq!(l.feed_scroll.get(), old);
}

#[test]
fn landscape_uses_legacy_profile_menu_not_the_new_android_portrait_actions() {
    let size = [844, 390];
    let mut l = detail(size);
    assert!(!shown(&l, size).contains(&id(Command::ToolbarShare)));
    click_button(&mut l, size, ButtonId::ProfileOptions);
    assert!(matches!(&l.library.menu, Some(DesktopMenu::Profile { id, .. }) if id == MODDED));
    assert!(shown(&l, size).contains(&ButtonId::Desktop(DesktopCommand::EditProfile)));
    assert!(!shown(&l, size).iter().any(|id| matches!(id, ButtonId::PhoneDetail(_))));
}

#[test]
fn portrait_detail_name_keeps_buttons_reachable_while_editing_and_back_discards() {
    let size = [416, 924];
    let mut l = detail(size);
    l.set_safe_insets(SafeInsets { top: 28.0, bottom: 10.0, left: 0.0, right: 0.0 });
    let profile_names = l.backend.profiles();
    let origin = (l.route, l.profile_content, l.feed_scroll.get());
    let before = account_route_vertices(&l, size);
    let save = ButtonId::Desktop(DesktopCommand::SaveProfile);
    let focus = ButtonId::Desktop(DesktopCommand::FocusName);
    let cancel = ButtonId::Desktop(DesktopCommand::Dismiss);
    let mut last_focus = None;
    for use_back in [false, true] {
        open(&mut l, size);
        click_button(&mut l, size, id(Command::Name));
        assert!(matches!(&l.library.menu,
            Some(DesktopMenu::ProfileForm { id: Some(id), name, phone_detail: true, .. })
                if id == MODDED && name == "Cherry Grove"));
        assert!(!l.wants_text() && l.android_profile_name_ime_ticket().is_none());
        assert!(!shown(&l, size).contains(&save), "unchanged names have no Save hit");
        assert_hits_fit_without_overlap(&l, size, "resting Detail Name");
        let resting = l.library.menu_bounds.get().unwrap();
        assert!(resting.1 > 0.0 && (resting.1 + resting.3 - 924.0).abs() < 0.01);
        l.typed("ignored");
        click_button(&mut l, size, focus);
        assert!(l.wants_text());
        let ticket = l.android_profile_name_ime_ticket().unwrap();
        assert_ne!(last_focus, Some(ticket));
        last_focus = Some(ticket);
        l.typed(" QA draft");
        for overlap in [0, 382, 664, 382] {
            l.set_android_overlay_ime_occlusion(overlap);
            assert_hits_fit_without_overlap(&l, size, "portrait Name above keyboard");
            with_ui(size, (0.0, 0.0), |ui| {
                let hits = l.layout(&mut Canvas::Draw(ui));
                assert_eq!(ui.batch.blur_at, 0);
                assert_eq!(hits.iter().map(|h| h.id).collect::<Vec<_>>(), [cancel, save, focus, id(Command::Cover)]);
                if overlap == 382 {
                    let raised = l.library.menu_bounds.get().unwrap();
                    assert!((raised.1 + overlap as f32 / ui.density - resting.1).abs() < 0.01);
                }
                for hit in hits {
                    assert!(hit.h >= 48.0 && hit.w >= 48.0);
                    assert!(hit.y + hit.h < ui.h - overlap as f32 / ui.density);
                }
            });
        }
        if use_back {
            assert!(l.escape(), "first Back belongs to the keyboard");
            assert!(!l.wants_text() && l.android_profile_name_ime_ticket().is_none());
            l.set_android_overlay_ime_occlusion(0);
            assert!(shown(&l, size).contains(&save));
            assert_eq!(l.library.menu_bounds.get().unwrap(), resting);
            assert!(matches!(&l.library.menu, Some(DesktopMenu::ProfileForm { name, .. })
                if name == "Cherry Grove QA draft"));
            assert!(l.escape(), "second Back cancels");
        } else {
            assert_eq!(click_button(&mut l, size, cancel), None);
        }
        assert!(!l.wants_text() && l.library.menu.is_none() && l.profile_detail);
        assert_eq!(l.backend.profiles(), profile_names);
        assert_eq!((l.route, l.profile_content, l.feed_scroll.get()), origin);
        let after = account_route_vertices(&l, size);
        assert_eq!(after.len(), before.len());
        assert!(before.iter().zip(&after).all(|(a, b)| (a.0, a.2, a.3) == (b.0, b.2, b.3)));
    }
}

#[test]
fn name_sheet_preview_refuses_all_changes_including_side_actions_and_ime_done() {
    let size = [416, 924];
    let mut l = detail(size);
    l.phone_detail_name.preview = true;
    let before = (l.pinned(MODDED), l.backend.profiles(), l.backend.selected_profile());
    open(&mut l, size);
    click_button(&mut l, size, id(Command::Name));
    for cmd in [Command::Pin, Command::Delete] {
        assert_eq!(click_button(&mut l, size, id(cmd)), None);
        assert!(l.icon_editor.is_none() && l.confirm_remove_profile.is_none());
        assert!(matches!(&l.library.menu, Some(DesktopMenu::ProfileForm { error: Some(_), .. })));
    }
    let focus = ButtonId::Desktop(DesktopCommand::FocusName);
    click_button(&mut l, size, focus);
    let first = l.android_profile_name_ime_ticket().unwrap();
    l.typed(" draft\n");
    assert!(!l.wants_text() && l.android_profile_name_ime_ticket().is_none());
    assert!(matches!(&l.library.menu, Some(DesktopMenu::ProfileForm { error: None, name, .. })
        if name == "Cherry Grove draft"));
    click_button(&mut l, size, focus);
    assert_ne!(l.android_profile_name_ime_ticket().unwrap(), first);
    assert_eq!(click_button(&mut l, size, ButtonId::Desktop(DesktopCommand::SaveProfile)), None);
    assert!(matches!(&l.library.menu, Some(DesktopMenu::ProfileForm { error: Some(_), .. })));
    assert_eq!((l.pinned(MODDED), l.backend.profiles(), l.backend.selected_profile()), before);
}

#[test]
fn name_dirty_shortcuts_and_stale_owner_never_target_another_profile() {
    let size = [416, 924];
    let mut l = detail(size);
    let before = (l.pinned(MODDED), l.backend.profiles());
    open(&mut l, size);
    click_button(&mut l, size, id(Command::Name));
    click_button(&mut l, size, ButtonId::Desktop(DesktopCommand::FocusName));
    l.typed(" draft");
    for cmd in [Command::Pin, Command::Delete] {
        assert!(!shown(&l, size).contains(&id(cmd)));
        assert!(l.handle_phone_detail(cmd, (416.0, 924.0)).is_none());
        assert!(l.icon_editor.is_none() && l.confirm_remove_profile.is_none());
        assert!(matches!(&l.library.menu, Some(DesktopMenu::ProfileForm { name, .. })
            if name == "Cherry Grove draft"));
    }
    l.backend.select_profile(VANILLA).unwrap();
    assert!(shown(&l, size).is_empty());
    l.handle_button(ButtonId::Desktop(DesktopCommand::SaveProfile));
    assert_eq!((l.pinned(MODDED), l.backend.profiles()), before);
    assert_eq!(l.backend.selected_profile(), VANILLA);
}

#[test]
fn cover_preview_round_trips_a_dirty_name_without_ime_or_picker_side_effects() {
    let size = [416, 924];
    let mut l = detail(size);
    l.phone_detail_name.preview = true;
    let before = (l.backend.profiles(), l.pinned(MODDED), l.feed_scroll.get());
    open(&mut l, size);
    click_button(&mut l, size, id(Command::Name));
    click_button(&mut l, size, ButtonId::Desktop(DesktopCommand::FocusName));
    l.typed(" draft");
    for use_back in [true, false] {
        #[cfg(target_os = "android")]
        let original_session = l.android_overlay_sheet_ticket();
        click_button(&mut l, size, id(Command::Cover));
        assert!(l.phone_cover_open() && l.library.menu.is_none() && !l.wants_text());
        assert!(l.android_profile_name_ime_ticket().is_none());
        assert_eq!(shown(&l, size), [ButtonId::CancelIcon, ButtonId::CoverOptions, ButtonId::UploadIcon]);
        assert_hits_fit_without_overlap(&l, size, "Android preview");
        assert_eq!(click_button(&mut l, size, ButtonId::UploadIcon), None);
        assert!(!l.icon_editor.as_ref().unwrap().picking && !l.poll_icon());
        assert!(l.edit_icon(ButtonId::SaveIcon).is_none());
        click_button(&mut l, size, ButtonId::CoverOptions);
        assert!(!shown(&l, size).contains(&ButtonId::UploadIcon));
        assert!(l.edit_icon(ButtonId::UploadIcon).is_none());
        for probe in [size, [320, 568], [255, 384], [914, 411]] {
            assert_hits_fit_without_overlap(&l, probe, "Android cover options");
        }
        click_button(&mut l, size, ButtonId::SelectIcon(5));
        click_button(&mut l, size, ButtonId::IconCircle(true));
        assert!(l.escape(), "Back from options returns to preview");
        assert!(l.phone_cover_open() && !shown(&l, size).contains(&ButtonId::SaveIcon));
        if use_back { assert!(l.escape()); } else { click_button(&mut l, size, ButtonId::CancelIcon); }
        assert!(l.android_profile_name_sheet_open() && !l.wants_text());
        assert!(matches!(&l.library.menu, Some(DesktopMenu::ProfileForm { name, .. }) if name == "Cherry Grove draft"));
        #[cfg(target_os = "android")]
        assert_ne!(l.android_overlay_sheet_ticket(), original_session);
        assert_eq!((l.backend.profiles(), l.pinned(MODDED), l.feed_scroll.get()), before);
    }
}

#[test]
fn direct_cover_preview_routes_only_labelled_upload_and_never_writes_on_cancel() {
    let size = [418, 936];
    let mut l = detail(size);
    l.set_safe_insets(SafeInsets { top: 28.0, bottom: 10.0, left: 0.0, right: 0.0 });
    let before = (l.backend.profiles(), l.feed_scroll.get());
    click_button(&mut l, size, ButtonId::EditIcon);
    assert!(l.phone_cover_open());
    with_ui(size, (209.0, 388.0), |ui| {
        let hits = l.layout(&mut Canvas::Draw(ui));
        assert!(hits.iter().all(|r| !r.contains(ui.cursor) && r.h >= 48.0 && r.w >= 48.0));
        let pill = hits.iter().find(|r| r.id == ButtonId::CoverOptions).unwrap();
        let upload = hits.iter().find(|r| r.id == ButtonId::UploadIcon).unwrap();
        assert!((pill.y + pill.h * 0.5 - ui.h * 0.680).abs() < 1.0);
        assert!((upload.y + upload.h * 0.5 - ui.h * 0.770).abs() < 1.0);
        assert_eq!(l.click(ui), None, "the art is not an upload shortcut");
    });
    l.drag_from((200.0, 357.0));
    l.scroll(0.0, -180.0);
    l.wheel((200.0, 357.0), -180.0);
    assert_eq!(click_button(&mut l, size, ButtonId::UploadIcon), Some(Action::PickProfileIcon));
    assert!(shown(&l, size).is_empty() && l.escape() && l.phone_cover_open());
    l.icon_picker_unavailable();
    assert!(!shown(&l, size).contains(&ButtonId::SaveIcon));
    click_button(&mut l, size, ButtonId::CoverOptions);
    click_button(&mut l, size, ButtonId::IconCircle(true));
    click_button(&mut l, size, ButtonId::CoverOptions);
    assert!(shown(&l, size).contains(&ButtonId::SaveIcon));
    click_button(&mut l, size, ButtonId::CancelIcon);
    assert!(l.profile_detail && l.library.menu.is_none() && !l.phone_cover_open());
    assert_eq!((l.backend.profiles(), l.feed_scroll.get()), before);
    click_button(&mut l, size, ButtonId::EditIcon);
    assert!(!shown(&l, size).contains(&ButtonId::SaveIcon));
    assert!(l.escape());
}

#[test]
fn stale_cover_owner_cannot_pick_save_or_restore_another_profiles_form() {
    let size = [416, 924];
    let mut l = detail(size);
    open(&mut l, size);
    click_button(&mut l, size, id(Command::Name));
    click_button(&mut l, size, id(Command::Cover));
    l.backend.select_profile(VANILLA).unwrap();
    assert_eq!(shown(&l, size), [ButtonId::CancelIcon]);
    assert!(l.edit_icon(ButtonId::UploadIcon).is_none());
    assert!(l.edit_icon(ButtonId::SaveIcon).is_none());
    assert!(l.icon_editor.is_none() && l.library.menu.is_none());
    assert_eq!(l.backend.selected_profile(), VANILLA);
}


#[test]
fn only_detail_name_uses_the_bottom_sheet_and_validation_keeps_the_same_presentation() {
    let size = [411, 914];
    let mut l = detail(size);
    let back = ButtonId::Desktop(DesktopCommand::Dismiss);
    let save = ButtonId::Desktop(DesktopCommand::SaveProfile);
    l.open_profile_form(None);
    assert!(matches!(&l.library.menu, Some(DesktopMenu::ProfileForm { id: None, phone_detail: false, .. })));
    assert!(shown(&l, size).iter().filter(|&&id| id == back).count() > 1, "legacy Create retains X and Cancel");
    assert!(l.escape());
    l.open_profile_form(Some(MODDED.into()));
    assert!(matches!(&l.library.menu, Some(DesktopMenu::ProfileForm { phone_detail: false, .. })));
    assert!(l.escape());

    open(&mut l, size);
    click_button(&mut l, size, id(Command::Name));
    click_button(&mut l, size, ButtonId::Desktop(DesktopCommand::FocusName));
    for _ in "Cherry Grove".chars() { l.backspace(); }
    click_button(&mut l, size, save);
    assert!(matches!(&l.library.menu,
        Some(DesktopMenu::ProfileForm { id: Some(id), name, phone_detail: true, error: Some(_), .. })
        if id == MODDED && name.is_empty()));
    assert_eq!(shown(&l, size).iter().filter(|&&id| id == back).count(), 1);
    assert!(l.backend.profiles().iter().any(|p| p.id == MODDED && p.name == "Cherry Grove"));
}

#[test]
fn vanilla_options_while_preparing_only_expose_share() {
    use crate::launcher_backend::{Progress, Setup, Stage};
    let size = [411, 914];
    let mut l = phone_player_fixture(size, Setup::Running(Progress {
        stage: Stage::Download, done: 1, total: 4, bytes_per_second: 1, note: None,
    }));
    l.test_android_add_sheet = true;
    l.motion.on.set(false);
    l.install_modal_open = false;
    l.open_player_detail();
    open(&mut l, size);
    assert_eq!(shown(&l, size), [id(Command::Share)]);
    assert!(l.handle_phone_detail(Command::Delete, (411.0, 914.0)).is_none());
    assert!(l.confirm_remove_profile.is_none() && !l.install_modal_open);
    assert!(l.escape() && l.profile_detail);
}
