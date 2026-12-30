//! Android installed resource/shader pack presentation. Filenames still own disk identity.

const SUFFIXES: [&str; 2] = [".zip", ".hshader"];

fn legacy_display_name(file: &str) -> (String, Option<String>) {
    if file.eq_ignore_ascii_case("NewGlowingOres-_6[Border]_r.zip") {
        return ("New Glowing Ores".into(), None);
    }
    let stem = SUFFIXES.iter().find_map(|suffix| {
        file.len().checked_sub(suffix.len())
            .filter(|offset| file.get(*offset..).is_some_and(|end| end.eq_ignore_ascii_case(suffix)))
            .and_then(|offset| file.get(..offset))
    }).unwrap_or(file);
    let words: Vec<_> = stem.split(['_', '-', ' ']).filter(|p| !p.is_empty()).collect();
    let version_at = words.iter().enumerate().skip(1).find_map(|(i, part)| {
        let version = part.strip_prefix(['v', 'V', 'r', 'R']).unwrap_or(part);
        let (major, rest) = version.split_once('.')?;
        (!major.is_empty() && major.bytes().all(|b| b.is_ascii_digit())
            && rest.as_bytes().first().is_some_and(u8::is_ascii_digit)).then_some(i)
    });
    let name = words[..version_at.unwrap_or(words.len())].join(" ");
    let mut title = String::new();
    let mut previous: Option<char> = None;
    for current in name.chars().filter(|c| !c.is_control() && !matches!(u32::from(*c), 0x202a..=0x202e | 0x2066..=0x2069)) {
        if current.is_uppercase() && previous.is_some_and(char::is_lowercase) {
            title.push(' ');
        }
        title.push(current);
        previous = Some(current);
    }
    let version = version_at.map(|i| words[i..].join(" "));
    (title.trim().to_owned(), version)
}

fn compact_search(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn installed_name_matches(file: &str, title: Option<&str>, query: &str) -> bool {
    if query.is_empty() || file.to_lowercase().contains(query) {
        return true;
    }
    let (fallback, version) = legacy_display_name(file);
    let title = title.filter(|s| !s.is_empty()).unwrap_or(&fallback);
    let needle = compact_search(query);
    !needle.is_empty()
        && (compact_search(title).contains(&needle)
            || compact_search(&format!("{} {}", title, version.as_deref().unwrap_or(""))).contains(&needle))
}

fn installed_name_key(file: &str, title: Option<&str>) -> String {
    if let Some(title) = title.filter(|s| !s.is_empty()) {
        return title.to_lowercase();
    }
    let (fallback, _) = legacy_display_name(file);
    if fallback.is_empty() { file.to_lowercase() } else { fallback.to_lowercase() }
}

#[cfg(test)]
mod names_tests {
    use super::*;
    #[test]
    fn old_catalogue_and_manual_archives_get_a_clean_label() {
        for (file, title, version) in [
            ("FreshAnimations_v1.11.2_26.1_.zip", "Fresh Animations", Some("v1.11.2 26.1")),
            ("ComplementaryReimagined_r5.10.1.zip", "Complementary Reimagined", Some("r5.10.1")),
            ("MakeUp-UltraFast-9.6b.zip", "Make Up Ultra Fast", Some("9.6b")),
            ("みどり.HSHADER", "みどり", None),
            ("Sildurs-Vibrant-shaders.zip", "Sildurs Vibrant shaders", None),
            ("Classic Resource Pack", "Classic Resource Pack", None),
        ] {
            let (given_title, given_ver) = legacy_display_name(file);
            assert_eq!((given_title.as_str(), given_ver.as_deref()), (title, version), "{file}");
        }
    }

    #[test]
    fn profile_search_accepts_friendly_titles_as_well_as_real_archive_names() {
        assert!(installed_name_matches("ComplementaryReimagined_r5.10.1.zip", None, "complementary reimagined"));
        assert!(installed_name_matches("MakeUp-UltraFast-9.6b.zip", None, "make up ultra fast"));
        assert!(installed_name_matches("LowOnFire v26.2_8.zip", None, "low on fire v26.2"));
        assert!(installed_name_matches("NewGlowingOres-_6[Border]_r.zip", None, "[border]"));
        assert!(installed_name_matches("random.zip", Some("Catalog Cover"), "catalog cover"));
        assert!(!installed_name_matches("random.zip", Some("Catalog Cover"), "?"));
    }

    #[test]
    fn rendered_title_controls_search_and_name_order_without_losing_archive_identity() {
        let file = "VanillaLabel.zip";
        let title = Some("Photon Glow");
        assert!(!installed_name_matches(file, None, "photon glow"));
        assert!(installed_name_matches(file, title, "photon glow"));
        assert!(installed_name_matches(file, title, "vanillalabel.zip"));
        assert!(installed_name_key(file, title) < installed_name_key("Quartz.zip", None));
        assert!(installed_name_key(file, None) > installed_name_key("Quartz.zip", None));
    }

}

use super::*;
use super::installed_row_metrics::InstalledRowMetrics;
use super::pack_kind::PackKind;
use super::phone_mod_actions::{Sheet, ActionRow};
use crate::launcher_backend::profile_art::Art;

impl MobileLauncher {
    fn installed_pack_title(&self, owner: &str, kind: ProfileContent, file: &str) -> Option<String> {
        let pack = PackKind::from_content(kind)?;
        let root = self.pack_root.as_deref()?;
        let path = crate::launcher_backend::profile_dir(root, owner).join(pack.folder()).join(file);
        let mut cache = self.phone_detail_all.installed_display.borrow_mut();
        cache.request_metadata(root, &path, pack.project());
        cache.record(&path).map(|r| r.title.clone())
    }

    pub(super) fn installed_pack_matches(
        &self, owner: &str, kind: ProfileContent, file: &str, query: &str,
    ) -> bool {
        if installed_name_matches(file, None, query) {
            return true;
        }
        let title = self.installed_pack_title(owner, kind, file);
        title.is_some_and(|title| installed_name_matches(file, Some(&title), query))
    }

    pub(super) fn installed_pack_name_key(&self, owner: &str, kind: ProfileContent, file: &str) -> String {
        let title = self.installed_pack_title(owner, kind, file);
        installed_name_key(file, title.as_deref())
    }

    /// The menu button of an installed pack, where it may be removed.
    pub(super) fn pack_menu_button(&self, owner: &str, kind: ProfileContent, file: &str) -> Option<ButtonId> {
        (self.backend.selected_profile() == owner && self.pack_root.is_some() && safe_archive_leaf(file, kind)).then(|| {
            let mut targets = self.installed_pack_actions.borrow_mut();
            targets.push(PackTarget { owner: owner.into(), kind, file: file.into() });
            ButtonId::OpenInstalledPackMenu(targets.len() - 1)
        })
    }

    pub(super) fn draw_installed_pack_row(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, (x, y, w, row): (f32, f32, f32, f32),
        owner: &str, kind: ProfileContent, file: &str,
    ) {
        if PackKind::from_content(kind).is_none() || w < 132.0 || row < 48.0 { return; }
        let action = self.pack_menu_button(owner, kind, file).map(|id| {
            let hit = HitRect { id, x: x + w - 48.0, y: y + (row - 48.0) * 0.5, w: 48.0, h: 48.0 };
            hits.push(hit);
            hit.x + 24.0
        });
        let Some(p) = ui.paint() else { return };
        if let Some(cx) = action {
            let cy = y + row * 0.5;
            if !super::contour_icons::draw(p, super::contour_icons::Icon::MoreV, cx, cy, 24.0, palette::value()) {
                for dy in [-6.0, 0.0, 6.0] {
                    p.rounded(cx - 1.5, cy + dy - 1.5, 3.0, 3.0, 1.5, palette::value());
                }
            }
        }
        self.with_installed_pack_display(owner, kind, file, |title, subtitle, art| {
            let InstalledRowMetrics { art_size, art_y, text_x, title_y, subtitle_y, .. } =
                InstalledRowMetrics::new(x, y, row);
            let text_w = (x + w - text_x - if action.is_some() { 48.0 } else { 8.0 }).max(1.0);
            super::pack_catalog::draw_catalogue_tile(p, (x, art_y, art_size), title,
                art.into(), false, 5.0, 5.0);
            let name = truncate_to_fit(p, Face::Regular, 16.0, title, text_w);
            p.text_line(Face::Regular, 16.0, 24.0, text_x, title_y, palette::text(), &name);
            let meta = truncate_to_fit(p, Face::Regular, 13.0, &subtitle, text_w);
            p.text_line(Face::Regular, 13.0, 19.0, text_x, subtitle_y, palette::muted(), &meta);
        });
    }

    pub(super) fn with_installed_pack_display(
        &self, owner: &str, kind: ProfileContent, file: &str,
        draw: impl FnOnce(&str, &str, Option<&Art>),
    ) {
        let Some(pack) = PackKind::from_content(kind) else { return };
        let folder = pack.folder();
        let project = pack.project();
        let kind_label = match pack {
            PackKind::Resource => tr("Resource pack"),
            PackKind::Shader => tr("Shader pack"),
        };
        let root = self.pack_root.as_deref();
        let path = root.map(|root| {
            crate::launcher_backend::profile_dir(root, owner).join(folder).join(file)
        });
        let mut cache = self.phone_detail_all.installed_display.borrow_mut();
        if let (Some(root), Some(path)) = (root, path.as_deref()) {
            cache.request(root, path, project);
        }
        let loaded = path.as_deref().and_then(|path| cache.get(path));
        let record = path.as_deref().and_then(|path| cache.record(path));
        let (title, fallback_version) = if record.is_none() || record.is_some_and(|r| r.version.is_none()) {
            legacy_display_name(file)
        } else {
            (String::new(), None)
        };
        let title = record.map(|r| r.title.as_str()).filter(|t| !t.is_empty())
            .or_else(|| (!title.is_empty()).then_some(title.as_str())).unwrap_or(kind_label);
        let version = record.and_then(|r| r.version.as_deref()).or(fallback_version.as_deref());
        let subtitle = version.map(|v| format!("{v} · {kind_label}")).unwrap_or_else(|| kind_label.to_owned());
        let art = record.and_then(|r| self.discovery_art.get(project, &r.project))
            .or_else(|| loaded.and_then(|row| row.art.as_ref()));
        draw(title, &subtitle, art);
    }
}

#[derive(Clone)]
pub(super) struct PackTarget {
    owner: String,
    kind: ProfileContent,
    file: String,
}

fn safe_leaf(s: &str) -> bool {
    !s.is_empty() && !s.ends_with(['.', ' ']) && !s.starts_with(' ')
        && !s.chars().any(|c| c.is_control() || matches!(c, '/' | '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*'))
}

fn safe_archive_leaf(s: &str, kind: ProfileContent) -> bool {
    let lower = s.to_ascii_lowercase();
    safe_leaf(s) && (lower.ends_with(".zip")
        || (kind == ProfileContent::Shaders && lower.ends_with(".hshader")))
}

fn plain(meta: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 { return false; }
    }
    !meta.file_type().is_symlink()
}

fn scoped_archive(root: &std::path::Path, target: &PackTarget) -> Option<std::path::PathBuf> {
    if !safe_leaf(&target.owner)
        || !safe_archive_leaf(&target.file, target.kind) { return None; }
    let pack = PackKind::from_content(target.kind)?;
    let mut path = root.canonicalize().ok()?;
    // Vanilla's folder is the root itself, as in `profile_dir`.
    let dirs = ["profiles", target.owner.as_str(), pack.folder()];
    for dir in &dirs[if target.owner == VANILLA { 2 } else { 0 }..] {
        path.push(dir);
        let meta = path.symlink_metadata().ok()?;
        if !plain(&meta) || !meta.is_dir() { return None; }
    }
    path.push(&target.file);
    let meta = path.symlink_metadata().ok()?;
    (plain(&meta) && meta.is_file()).then_some(path)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PackStamp {
    len: u64,
    modified: std::time::SystemTime,
    created: Option<std::time::SystemTime>,
    // Android/Linux may not report file birth time. The device and inode
    // identify the file there, and ctime rejects changes to that identity.
    unix_identity: Option<(u64, u64, i64, i64)>,
}

impl PackStamp {
    fn new(
        len: u64,
        modified: std::time::SystemTime,
        created: Option<std::time::SystemTime>,
        unix_identity: Option<(u64, u64, i64, i64)>,
    ) -> Option<Self> {
        if created.is_none() && unix_identity.is_none() { return None; }
        Some(Self { len, modified, created, unix_identity })
    }
}

fn stamp(path: &std::path::Path) -> Option<PackStamp> {
    let m = path.symlink_metadata().ok()?;
    if !plain(&m) || !m.is_file() { return None; }
    #[cfg(unix)]
    let unix_identity = {
        use std::os::unix::fs::MetadataExt;
        Some((m.dev(), m.ino(), m.ctime(), m.ctime_nsec()))
    };
    #[cfg(not(unix))]
    let unix_identity = None;
    PackStamp::new(m.len(), m.modified().ok()?, m.created().ok(), unix_identity)
}

/// The caller has already resolved the archive inside the selected profile. A
/// sidecar is optional: remove it only if it is the exact unchanged, plain file
/// containing canonical app metadata for this archive. Otherwise leave it alone.
fn remove_installed_archive(path: &std::path::Path, expected: PackStamp) -> bool {
    use horizon_client_render::pack_browser::{display_path, is_owned_installed_display};
    let sidecar = display_path(path);
    let sidecar_stamp = stamp(&sidecar).filter(|mark| {
        is_owned_installed_display(path) && stamp(&sidecar) == Some(*mark)
    });
    if stamp(path) != Some(expected) || std::fs::remove_file(path).is_err() {
        return false;
    }
    if sidecar_stamp.is_some() && stamp(&sidecar) == sidecar_stamp {
        let _ = std::fs::remove_file(sidecar);
    }
    true
}

impl MobileLauncher {
    fn resolve_installed_pack(&self, target: &PackTarget) -> Option<std::path::PathBuf> {
        if self.route != Route::Home || !(self.profile_detail || self.desktop) || self.running_since.is_some()
            || self.file_busy || self.phone_pack_downloads.busy()
            || matches!(self.backend.setup(), Setup::Running(_))
            || self.backend.selected_profile() != target.owner
            || !self.backend.profiles().iter().any(|p| p.id == target.owner) {
            return None;
        }
        scoped_archive(self.pack_root.as_deref()?, target)
    }

    pub(super) fn click_installed_pack_menu(
        &mut self, id: Option<ButtonId>, at: (f32, f32), (w, h): (f32, f32),
    ) -> bool {
        if let Some(DesktopMenu::PhoneInstalled(sheet)) = &self.library.menu
            && let Some((target, confirmation)) = sheet.pack()
        {
            let target = target.clone();
            match id {
                Some(ButtonId::AskRemoveInstalledPack) if confirmation.is_none() => {
                    if let Some(mark) = self.resolve_installed_pack(&target).as_deref().and_then(stamp) {
                        self.library.menu = Some(DesktopMenu::PhoneInstalled(Sheet::new_pack(target, Some(mark))));
                    }
                }
                Some(ButtonId::CancelInstalledPackMenu) if self.desktop => self.library.menu = None,
                Some(ButtonId::CancelInstalledPackMenu) if confirmation.is_some() => {
                    self.library.menu = Some(DesktopMenu::PhoneInstalled(Sheet::new_pack(target, None)));
                }
                Some(ButtonId::ConfirmRemoveInstalledPack) if confirmation.is_some() => {
                    self.library.menu = None;
                    if let Some(path) = self.resolve_installed_pack(&target)
                        && let Some(expected) = confirmation
                        && remove_installed_archive(&path, expected) {
                        self.refresh_profile_pack_files();
                    }
                }
                _ if sheet.tapped_outside(at) => { self.library.menu = None; }
                _ => {}
            }
            return true;
        }
        if let Some(ButtonId::OpenInstalledPackMenu(index)) = id {
            let target = self.installed_pack_actions.borrow().get(index).cloned();
            if self.library.menu.is_none() && self.portrait_pack_rows(w, h)
                && let Some(target) = target && self.resolve_installed_pack(&target).is_some() {
                self.installed_search_focused = false;
                self.library.menu_anchor = super::phone_mod_actions::menu_below(at);
                self.library.menu = Some(DesktopMenu::PhoneInstalled(Sheet::new_pack(target, None)));
            }
            return true;
        }
        false
    }

    pub(super) fn draw_phone_pack_sheet(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, sheet: &Sheet,
        target: &PackTarget, confirmation: Option<PackStamp>,
        frame: Option<super::phone_sheet_motion::Frame<super::phone_sheet_motion::ProfileSheet>>,
    ) {
        let Some(path) = self.resolve_installed_pack(target) else { return };
        let Some(profile) = self.backend.profiles().into_iter().find(|p| p.id == target.owner) else { return };
        let can_remove = confirmation.is_none_or(|mark| stamp(&path) == Some(mark));
        let rows = [Some(ActionRow::remove(ButtonId::AskRemoveInstalledPack))];
        let size = std::fs::metadata(&path).ok().map(|m| m.len()).filter(|&size| size > 0);
        self.with_installed_pack_display(&target.owner, target.kind, &target.file, |title, subtitle, art| {
            let subtitle = size.map(|bytes| format!("{subtitle} · {}", widgets::format_size(bytes)))
                .unwrap_or_else(|| subtitle.to_owned());
            self.draw_phone_installed_sheet(ui, hits, sheet, frame,
                (title, &subtitle, art.into(), &profile.name), &rows,
                (ButtonId::CancelInstalledPackMenu, can_remove.then_some(ButtonId::ConfirmRemoveInstalledPack)));
        });
    }
}

#[cfg(test)]
#[test]
fn archive_removal_binding_rejects_other_scope_and_detects_changed_file() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("profiles/owner/resourcepacks");
    std::fs::create_dir_all(&dir).unwrap();
    let actual = dir.join("One.zip");
    std::fs::write(&actual, b"one").unwrap();
    let good = PackTarget { owner: "owner".into(), kind: ProfileContent::Packs, file: "One.zip".into() };
    let original = scoped_archive(root.path(), &good).unwrap();
    let mark = stamp(&original).unwrap();
    std::fs::write(&actual, b"replacement").unwrap();
    assert_ne!(stamp(&original), Some(mark));
    for target in [
        PackTarget { owner: VANILLA.into(), ..good.clone() },
        PackTarget { owner: "somebody-else".into(), ..good.clone() },
        PackTarget { owner: "../owner".into(), ..good.clone() },
        PackTarget { file: "../One.zip".into(), ..good.clone() },
        PackTarget { file: "One.zip:stream".into(), ..good.clone() },
        PackTarget { kind: ProfileContent::Shaders, ..good },
    ] {
        assert!(scoped_archive(root.path(), &target).is_none());
    }
    let own = root.path().join("resourcepacks");
    std::fs::create_dir_all(&own).unwrap();
    std::fs::write(own.join("One.zip"), b"vanilla's").unwrap();
    let target = PackTarget { owner: VANILLA.into(), kind: ProfileContent::Packs, file: "One.zip".into() };
    assert_eq!(std::fs::read(scoped_archive(root.path(), &target).unwrap()).unwrap(), b"vanilla's");
}

#[cfg(test)]
#[test]
fn archive_stamp_without_birth_time_requires_and_checks_file_identity() {
    let modified = std::time::SystemTime::UNIX_EPOCH;
    let original = PackStamp::new(3, modified, None, Some((10, 42, 120, 1))).unwrap();
    assert_eq!(PackStamp::new(3, modified, None, Some((10, 42, 120, 1))), Some(original));
    assert_ne!(PackStamp::new(3, modified, None, Some((10, 43, 120, 1))), Some(original));
    assert_ne!(PackStamp::new(3, modified, None, Some((11, 42, 120, 1))), Some(original));
    assert_ne!(PackStamp::new(3, modified, None, Some((10, 42, 120, 2))), Some(original));
    assert_ne!(PackStamp::new(4, modified, None, Some((10, 42, 120, 1))), Some(original));
    assert!(PackStamp::new(3, modified, None, None).is_none());
    assert!(PackStamp::new(3, modified, Some(modified), None).is_some());
}

#[cfg(test)]
#[test]
fn archive_removal_cleans_only_matching_app_metadata_and_allows_reinstall() {
    use horizon_client_render::pack_browser::{display_path, free_path, read_installed_display};
    let root = tempfile::tempdir().unwrap();
    for (name, title) in [("Pack.zip", "Fresh Animations"), ("Shader.hshader", "Daybreak")] {
        let path = root.path().join(name);
        let sidecar = display_path(&path);
        let save = |path: &std::path::Path, title: &str| {
            let m = std::fs::metadata(path).unwrap();
            let modified = m.modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis();
            let record = format!(r#"{{"project":"fixture","title":"{title}","version":"1.2.3","file_size":{},"modified_ms":{modified}}}"#, m.len());
            std::fs::write(display_path(path), record).unwrap();
        };
        std::fs::write(&path, b"archive").unwrap();
        save(&path, title);
        assert_eq!(read_installed_display(&path).unwrap().title, title);
        assert!(remove_installed_archive(&path, stamp(&path).unwrap()));
        assert!(!path.exists() && !sidecar.exists());
        assert_eq!(free_path(root.path(), name), Some(path.clone()));
        std::fs::write(&path, b"reinstalled archive").unwrap();
        save(&path, title);
        let record = read_installed_display(&path).unwrap();
        assert_eq!(record.title, title);
        assert_eq!(record.project, "fixture");
        assert_eq!(record.version.as_deref(), Some("1.2.3"));
        // Foreign/changed metadata must remain and reserve the name safely.
        std::fs::write(&sidecar, b"foreign file").unwrap();
        assert!(remove_installed_archive(&path, stamp(&path).unwrap()));
        assert_eq!(std::fs::read(&sidecar).unwrap(), b"foreign file");
        let fresh = free_path(root.path(), name).unwrap();
        assert_ne!(fresh, path);
        assert!(!display_path(&fresh).exists());
    }
}

#[cfg(all(test, unix))]
#[test]
fn archive_removal_never_follows_a_sidecar_symlink() {
    use horizon_client_render::pack_browser::{display_path, free_path};
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("Pack.zip");
    let external = root.path().join("other-profile.json");
    std::fs::write(&path, b"archive").unwrap();
    std::fs::write(&external, b"do not touch").unwrap();
    let sidecar = display_path(&path);
    std::os::unix::fs::symlink(&external, &sidecar).unwrap();
    assert!(remove_installed_archive(&path, stamp(&path).unwrap()));
    assert!(sidecar.symlink_metadata().unwrap().file_type().is_symlink());
    assert_eq!(std::fs::read(external).unwrap(), b"do not touch");
    assert_ne!(free_path(root.path(), "Pack.zip"), Some(path));
}
