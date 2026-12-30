//! Android wardrobe geometry and non-mutating overlay replay through real native hit tests.
use super::*;

fn fixture(microsoft: bool, size: [u32; 2], density: f32) -> (MobileLauncher, Arc<Mutex<SkinStub>>, Account) {
    let name = "Long_Local_Account_IGN".to_owned();
    let owner = if microsoft { Account::Microsoft { name } } else { Account::Offline { name } };
    let mut backend = StubBackend {
        accounts: vec![owner.clone()],
        active: Some(0),
        setup: Setup::Ready,
        capes: (0..18).map(|n| Cape {
            id: format!("qa-{n}"), name: format!("Fixture cape {n}"), url: None, active: n==1,
        }).collect(),
        ..StubBackend::default()
    };
    backend.save_skin_slot(4, vec![4], true);
    backend.save_skin_slot(0, vec![0], false);
    let skins = backend.skins.clone();
    skins.lock().unwrap().status = SkinUpload::Done;
    let mut l = MobileLauncher::new(Box::new(backend));
    l.motion.on.set(false);
    l.test_android_add_sheet = true;
    l.test_android_account_drawer = true;
    l.set_safe_insets(SafeInsets::android_window(size[0] as f32 / density,size[1] as f32 / density,
        SafeInsets::default(), true));
    click_button(&mut l,size,ButtonId::OpenSkins);
    (l, skins, owner)
}

#[test]
fn worn_model_switch_is_local_and_survives_closing_the_sheet() {
    let size = [411, 914];
    for microsoft in [true, false] {
        let (mut l, skins, owner) = fixture(microsoft, size, 1.);
        let writes = skins.lock().unwrap().uploads.len();
        click_button(&mut l, size, ButtonId::SkinArms(true));
        assert!(l.backend.skin_slots(&owner)[0].as_ref().unwrap().slim);
        click_button(&mut l, size, ButtonId::EditSkin);
        click_button(&mut l, size, ButtonId::SkinArms(false));
        assert!(l.escape());
        assert!(!l.skin_slim);
        let slots = l.backend.skin_slots(&owner);
        assert!(slots[0].as_ref().unwrap().worn && !slots[0].as_ref().unwrap().slim);
        assert!(slots[4].as_ref().unwrap().slim && !slots[4].as_ref().unwrap().worn);
        assert_eq!(skins.lock().unwrap().uploads.len(), writes);
    }
}

#[test]
fn android_portrait_wardrobe_model_and_three_visible_slots_keep_real_targets() {
    for (size,density) in [([320,640],1.0),([360,800],1.0),([414,920],1.0),([1080,2400],2.625)] {
        crate::ui_theme::set_min_density(density);
        let (mut l, skins, owner)=fixture(true,size,density);
        l.motion.on.set(false);
        assert_hits_fit_without_overlap(&l,size,"portrait appearance page");
        with_ui(size,(0.0,0.0),|ui| {
            let hits=l.layout(&mut Canvas::Hit(ui));
            let find=|id|hits.iter().find(|v|v.id==id).unwrap();
            let edit=find(ButtonId::EditSkin);
            let avatar=find(ButtonId::OpenPhoneAccountDrawer);
            let dock=find(ButtonId::OpenSkins);
            let model = l.skin_drag_bounds.get().unwrap();
            let b0=find(ButtonId::SkinSlot(0)); let b1=find(ButtonId::SkinSlot(1));
            let b2=find(ButtonId::SkinSlot(2)); let pager=find(ButtonId::FlipPortraitSkinSlots);
            assert_eq!(avatar.w, avatar.h);
            assert!((52.0..=120.0).contains(&avatar.w));
            assert_eq!((edit.w, edit.h), (64.0, 48.0));
            assert!(edit.y>=avatar.y+avatar.h);
            assert!(model.2>=190.0 && model.3>=146.0);
            assert!(b0.x>=model.0+model.2+15.9 && b0.w>=80.0, "model and skin slots need clear separation");
            assert!(b1.y>=b0.y+b0.h+7.9 && b2.y>=b1.y+b1.h+7.9);
            assert!(pager.y+pager.h<=model.1 && pager.x>=b0.x && pager.h>=44.0);
            assert!(hits.iter().filter(|hit| matches!(hit.id,ButtonId::SkinSlot(_)))
                .all(|hit| hit.w>=44.0 && hit.h>=44.0));
            assert_eq!(hits.iter().filter(|hit| matches!(hit.id,ButtonId::SkinSlot(_))).count(),3);
            assert!(!hits.iter().any(|h| matches!(h.id, ButtonId::SkinSlot(3..=5) | ButtonId::CycleSkin(_))));
            assert!(!hits.iter().any(|hit| hit.id == ButtonId::OpenCapes));
            for cape in hits.iter().filter(|h| matches!(h.id, ButtonId::UseInlineCape(_))) {
                assert!(cape.w >= 44.0 && cape.h >= 44.0 && cape.y + cape.h < dock.y);
            }
        });
        let (mx,my,mw,mh)=l.skin_drag_bounds.get().unwrap();
        let angle=(l.skin_yaw,l.skin_pitch);
        l.drag_from((mx+mw/2.0,my+mh/2.0));
        l.scroll(52.0,13.0);
        assert_ne!(angle,(l.skin_yaw,l.skin_pitch));
        click_button(&mut l,size,ButtonId::FlipPortraitSkinSlots);
        let hits=shown(&l,size);
        for index in [3,4,5] { assert!(hits.contains(&ButtonId::SkinSlot(index))); }
        for index in [0,1,2] { assert!(!hits.contains(&ButtonId::SkinSlot(index))); }
        // A tile puts its outfit on at once; the other tiles wait until that has finished.
        let finish=|l:&mut MobileLauncher| { skins.lock().unwrap().status=SkinUpload::Done; l.poll(); };
        click_button(&mut l,size,ButtonId::SkinSlot(4));
        assert!(l.backend.skin_slots(&owner)[4].as_ref().unwrap().worn);
        finish(&mut l);
        assert_eq!(l.skin_slot,4);
        assert!(shown(&l,size).contains(&ButtonId::SkinSlot(4)));
        click_button(&mut l,size,ButtonId::FlipPortraitSkinSlots);
        click_button(&mut l,size,ButtonId::SkinSlot(0));
        assert!(l.backend.skin_slots(&owner)[0].as_ref().unwrap().worn);
        finish(&mut l);
        assert_eq!(l.skin_slot,0);
        click_button(&mut l,size,ButtonId::EditSkin);
        assert!(l.wardrobe_open && l.route==Route::Skins);
        assert_hits_fit_without_overlap(&l,size,"portrait Wardrobe bottom sheet");
        with_ui(size,(0.0,0.0),|ui| {
            let hits=l.layout(&mut Canvas::Hit(ui));
            let find=|id|hits.iter().find(|v|v.id==id).unwrap();
            assert!(!hits.iter().any(|hit| matches!(hit.id,ButtonId::SkinSlot(_) | ButtonId::FlipPortraitSkinSlots | ButtonId::OpenSkins | ButtonId::GoHome)));
            let (left,right)=(find(ButtonId::CycleSkin(false)),find(ButtonId::CycleSkin(true)));
            assert_eq!((left.w,left.h,right.w,right.h),(48.0,48.0,48.0,48.0));
            assert!(find(ButtonId::SkinArms(false)).w>=44.0);
            assert!(find(ButtonId::SkinArms(true)).h>=48.0);
            let upload=find(ButtonId::PickSkin);
            let footer=hits.iter().rfind(|r|r.id==ButtonId::CloseWardrobe).unwrap();
            assert_eq!((footer.w,footer.h,footer.y),(upload.w,upload.h,upload.y));
            assert!(footer.h>=48.0 && footer.x-upload.x-upload.w>=11.9);
            let model=l.skin_drag_bounds.get().unwrap();
            assert!(model.3>=140.0 && model.0>=l.safe.left);
        });
    }
    crate::ui_theme::set_min_density(1.0);
}

#[test]
fn portrait_skins_places_header_below_stable_status_band_and_keeps_capes_reachable() {
    let size = [411, 914];
    crate::ui_theme::set_min_density(1.0);
    let (mut l, _, _) = fixture(true, size, 1.0);
    l.set_safe_insets(SafeInsets { top: 44.0, bottom: 32.0, left: 0.0, right: 0.0 });
    l.android_static_top = Some(30.0);
    with_ui(size, (0.0,0.0), |ui| {
        let hits = l.layout(&mut Canvas::Hit(ui));
        let find = |id| hits.iter().find(|h| h.id == id).unwrap();
        let back = hits.iter().filter(|h| h.id == ButtonId::GoHome)
            .min_by(|a, b| a.y.total_cmp(&b.y)).unwrap(); // The dock also has a Home target.
        let avatar = find(ButtonId::OpenPhoneAccountDrawer);
        let edit = find(ButtonId::EditSkin);
        let dock = find(ButtonId::OpenSkins);
        assert_eq!(back.y, 34.0);
        assert_eq!((avatar.y, avatar.w, avatar.h), (86.0, 112.0, 112.0));
        assert_eq!((edit.y, edit.w, edit.h), (214.0, 64.0, 48.0));
        assert!(hits.iter().any(|h| matches!(h.id, ButtonId::UseInlineCape(_)) && h.y + h.h < dock.y));
    });
    click_button(&mut l, size, ButtonId::EditSkin);
    assert!(l.wardrobe_open);
    assert!(shown(&l, size).contains(&ButtonId::UseInlineCape(None)));
    assert!(l.escape());
    assert_eq!(l.route, Route::Skins);
}

#[test]
fn android_portrait_wardrobe_retains_the_underlay_even_while_draft_changes() {
    let size=[411,914];
    let (mut l, skins, owner)=fixture(true,size,1.0);
    shown(&l,size);
    let ((sx,sy,sw,sh),_)=l.cape_strip_bounds.get().unwrap();
    l.drag_from((sx+sw*0.34,sy+sh*0.5));
    l.scroll(-50.0,0.0);
    assert_eq!(l.cape_scroll.get(),50.0);
    let before=account_route_vertices(&l,size);
    let original=(l.skin_slot,l.skin_slim,l.skin_yaw,l.skin_pitch);
    let slots=l.backend.skin_slots(&owner);
    let capes=l.backend.capes();
    let writes=skins.lock().unwrap().uploads.len();
    click_button(&mut l,size,ButtonId::EditSkin);
    let overlay=account_route_vertices(&l,size);
    assert_eq!(&overlay[..before.len()],&before);
    let ((sx,sy,sw,sh),_)=l.cape_grid_bounds.get().unwrap();
    l.drag_from((sx+sw*0.34,sy+sh*0.5));
    l.scroll(0.0,-78.0);
    assert!(l.cape_grid_scroll.get() > 0.0);
    assert_eq!(l.cape_scroll.get(),50.0);
    assert_eq!(&account_route_vertices(&l,size)[..before.len()],&before);
    click_button(&mut l,size,ButtonId::CycleSkin(true));
    click_button(&mut l,size,ButtonId::SkinArms(false));
    click_button(&mut l,size,ButtonId::ResetSkinView);
    assert_eq!(l.skin_slot,4);
    assert!(shown(&l,size).contains(&ButtonId::UseSkin));
    let edited=account_route_vertices(&l,size);
    assert_eq!(&edited[..before.len()],&before);
    assert_ne!(edited,overlay);
    // Options on the restored left edge include both None and the first cape.
    l.cape_grid_scroll.set(0.0);
    click_button(&mut l,size,ButtonId::UseInlineCape(Some(0)));
    assert!(l.wardrobe_open && !l.cape_modal_open);
    assert!(matches!(l.backend.capes(), CapeState::Ready(capes) if capes[0].active));
    click_button(&mut l,size,ButtonId::UseInlineCape(None));
    assert!(l.wardrobe_open && !l.cape_modal_open);
    assert!(matches!(l.backend.capes(), CapeState::Ready(capes) if capes.iter().all(|c| !c.active)));
    // A cape applies as soon as it is tapped, so closing keeps it: put the first one back on.
    click_button(&mut l,size,ButtonId::UseInlineCape(Some(1)));
    assert_eq!(l.skin_slot,4);
    assert!(l.escape() && !l.wardrobe_open);
    assert_eq!((l.skin_slot,l.skin_slim,l.skin_yaw,l.skin_pitch),original);
    assert_eq!(l.cape_scroll.get(),50.0);
    assert_eq!(account_route_vertices(&l,size),before);
    assert_eq!(l.backend.skin_slots(&owner),slots);
    assert_eq!(l.backend.capes(),capes);
    assert_eq!(skins.lock().unwrap().uploads.len(),writes);
}

#[test]
fn android_portrait_offline_wardrobe_retains_import_contract_without_capes() {
    let size=[411,914];
    let (mut l, skins, _)=fixture(false,size,1.0);
    assert!(!shown(&l,size).contains(&ButtonId::OpenCapes));
    assert!(l.backend.account().is_some());
    assert_eq!(click_button(&mut l,size,ButtonId::SkinSlot(2)),Some(Action::PickSkin));
    assert!(l.wardrobe_open);
    l.receive_offline_qa_skin();
    assert!(l.skin_pick.is_some());
    assert!(!shown(&l,size).contains(&ButtonId::OpenCapes));
    assert!(l.escape());
    assert_eq!(l.skin_slot,0);
    assert!(l.skin_pick.is_none());
    assert_eq!(skins.lock().unwrap().uploads.len(),2);
    l.set_safe_insets(SafeInsets::minimum(914.0,411.0));
    assert!(!l.portrait_skin_page(914.0,411.0));
    assert!(shown(&l,[914,411]).contains(&ButtonId::EditSkin));
    l.set_desktop(true);
    assert!(!l.portrait_skin_page(411.0,914.0));
}

#[test]
fn android_portrait_second_skin_page_preserves_real_picker_launch_cancel_and_use() {
    let size = [414, 920];
    let mut l = MobileLauncher::new_offline_qa();
    l.motion.on.set(false);
    l.test_android_add_sheet = true;
    l.set_safe_insets(SafeInsets::android_window(414.0,920.0,SafeInsets::default(),true));
    click_button(&mut l, size, ButtonId::OpenSkins);
    click_button(&mut l, size, ButtonId::FlipPortraitSkinSlots);
    let owner = l.backend().account().unwrap();
    let original = l.backend().skin_slots(&owner);
    assert!(original[5].is_none());
    assert_eq!(click_button(&mut l,size,ButtonId::SkinSlot(5)),Some(Action::PickSkin));
    assert!(l.wardrobe_open);
    l.receive_offline_qa_skin();
    assert!(l.skin_pick.is_some());
    assert!(shown(&l,size).contains(&ButtonId::UseSkin));
    assert!(l.escape());
    assert_eq!(l.backend().skin_slots(&owner), original);
    assert!(shown(&l,size).contains(&ButtonId::SkinSlot(5)));
    assert_eq!(click_button(&mut l,size,ButtonId::SkinSlot(5)),Some(Action::PickSkin));
    l.receive_offline_qa_skin();
    click_button(&mut l,size,ButtonId::UseSkin);
    l.poll();
    click_button(&mut l,size,ButtonId::CloseWardrobe);
    let current=l.backend().skin_slots(&owner);
    assert!(current[5].as_ref().is_some_and(|s| s.worn && !s.png.is_empty()));
    for (previous, saved) in original.iter().zip(&current).take(5) {
        assert_eq!(previous.as_ref().map(|s| &s.png), saved.as_ref().map(|s| &s.png));
    }
    click_button(&mut l,size,ButtonId::GoHome);
    click_button(&mut l,size,ButtonId::OpenSkins);
    assert_eq!(l.skin_slot,5);
    assert!(shown(&l,size).contains(&ButtonId::SkinSlot(5)));
    assert!(!shown(&l,size).contains(&ButtonId::SkinSlot(0)));
}

#[test]
fn android_capes_grip_only_dismisses_a_deliberate_pull_and_keeps_wardrobe_draft() {
    let size = [411, 914];
    for nested in [false, true] {
        let (mut l, skins, owner) = fixture(true, size, 1.0);
        if nested {
            click_button(&mut l, size, ButtonId::EditSkin);
            click_button(&mut l, size, ButtonId::CycleSkin(true));
            click_button(&mut l, size, ButtonId::SkinArms(false));
        }
        let before = account_route_vertices(&l, size);
        let slots = l.backend.skin_slots(&owner);
        let capes = l.backend.capes();
        let writes = skins.lock().unwrap().uploads.len();
        // Exercise the retained modal implementation directly. Android portrait
        // no longer emits a hit that opens it; other layouts still do.
        l.handle_button(ButtonId::OpenCapes);
        click_button(&mut l, size, ButtonId::UseCape(Some(0)));
        shown(&l, size);
        let grip = with_ui(size, (0.0, 0.0), |ui| {
            let close = l.layout(&mut Canvas::Hit(ui)).into_iter()
                .find(|h| h.id == ButtonId::CloseCapes).unwrap();
            (ui.w * 0.5, close.y - 10.0)
        });
        let at_rest = account_route_vertices(&l, size);
        for (dx, dy, released) in [(0.0, 24.0, true), (70.0, 18.0, true), (0.0, 80.0, false)] {
            l.drag_from(grip);
            assert!(l.phone_cape_grip_locked());
            l.scroll(dx, dy);
            assert!(l.cape_modal_open);
            if dx == 0.0 {
                assert_ne!(account_route_vertices(&l, size), at_rest);
            }
            l.finish_phone_detail_pull(released);
            assert!(l.cape_modal_open);
            assert_eq!(account_route_vertices(&l, size), at_rest);
        }
        let (x, y, w, h) = l.panel_model.get().unwrap();
        let old_angle = l.skin_yaw;
        l.drag_from((x + w * 0.5, y + h * 0.5));
        assert!(!l.phone_cape_grip_locked());
        l.scroll(40.0, 60.0);
        l.finish_phone_detail_pull(true);
        assert!(l.cape_modal_open);
        assert_ne!(l.skin_yaw, old_angle);
        l.drag_from(grip);
        l.scroll(0.0, 47.0);
        l.finish_phone_detail_pull_with_offset(true, 0.0, 1.0);
        assert!(!l.cape_modal_open);
        assert_eq!(l.wardrobe_open, nested);
        assert_eq!(account_route_vertices(&l, size), before);
        assert_eq!(l.backend.skin_slots(&owner), slots);
        assert_eq!(l.backend.capes(), capes);
        assert_eq!(skins.lock().unwrap().uploads.len(), writes);
    }
}

#[test]
fn android_offline_fixture_reaches_all_eighteen_inline_capes_without_sync() {
    let size = [411, 914];
    let mut l = MobileLauncher::new_offline_qa();
    l.test_android_add_sheet = true;
    l.motion.on.set(false);
    click_button(&mut l, size, ButtonId::OpenSkins);
    click_button(&mut l, size, ButtonId::EditSkin);
    assert!(l.wardrobe_open && !l.cape_modal_open);
    let mut visited = std::collections::BTreeSet::new();
    let mut reach = |l: &mut MobileLauncher| {
        let hits = shown(l, size);
        for id in &hits {
            if let ButtonId::UseInlineCape(Some(i)) = *id {
                visited.insert(i);
            }
        }
        hits
    };
    let first = reach(&mut l);
    assert!(first.contains(&ButtonId::UseInlineCape(None)));
    assert!(!first.contains(&ButtonId::OpenCapes));
    let ((x, y, w, h), max) = l.cape_grid_bounds.get().unwrap();
    with_ui(size, (0.0, 0.0), |ui| {
        let hits = l.layout(&mut Canvas::Hit(ui));
        let cards = hits.iter().filter(|r| matches!(r.id, ButtonId::UseInlineCape(_))).collect::<Vec<_>>();
        assert_eq!(cards.iter().filter(|r| (r.y - y).abs() < 0.01).count(), 4);
        assert!(cards.iter().all(|r| r.w >= 44.0 && r.h >= 44.0 && r.y >= y && r.y + r.h <= y + h + 0.01));
        let upload = hits.iter().find(|r| r.id == ButtonId::PickSkin).unwrap();
        let model = l.panel_model.get().unwrap();
        assert!(y + h < upload.y && model.1 + model.3 < y);
    });
    l.drag_from((x + w * 0.5, y + h * 0.5));
    for _ in 0..=(max / 78.0).ceil() as usize {
        l.scroll(0.0, -78.0);
        reach(&mut l);
    }
    assert_eq!(visited, (0..18).collect());
    click_button(&mut l, size, ButtonId::UseInlineCape(Some(17)));
    assert!(matches!(l.backend.capes(), CapeState::Ready(c) if c.len() == 18 && c[17].active));
    assert!(l.wardrobe_open && !l.cape_modal_open);
    l.drag_from((x + w * 0.5, y + h * 0.5));
    l.scroll(0.0, max + 78.0);
    click_button(&mut l, size, ButtonId::UseInlineCape(None));
    assert!(matches!(l.backend.capes(), CapeState::Ready(c) if !c.iter().any(|v| v.active)));
    assert!(matches!(l.backend.appearance_sync(), crate::launcher_backend::AppearanceSync::Idle));
}
