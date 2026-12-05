use super::*;
use horizon_client_render::pack_browser::{Browser, Message, ProjectType};

impl MobileLauncher {
    /// The host supplies the same root used for launching and importing profiles.
    pub fn set_pack_root(&mut self, root: PathBuf) {
        self.pack_root = Some(root);
        self.pack_view = None;
        self.refresh_pack_view();
    }

    pub(super) fn refresh_pack_view(&mut self) {
        let kind = self.profile_content;
        let project = match kind {
            ProfileContent::Mods => return,
            ProfileContent::Packs => ProjectType::ResourcePack,
            ProfileContent::Shaders => ProjectType::Shader,
        };
        let profile = self.effective_mods_profile_id(&self.backend.profiles());
        let view = (profile, kind);
        if self.pack_view.as_ref() == Some(&view) {
            return;
        }
        self.pack_view = Some(view);
        if self
            .profile_pack_browser
            .as_ref()
            .is_none_or(|b| b.project_type != project)
        {
            if let Some(browser) = self.profile_pack_browser.take()
                && browser.installing.is_some()
            {
                self.background_pack_browsers
                    .push((browser, self.pack_download_profile.take()));
            }
            self.pack_download_profile = None;
            let mut browser = Browser::for_project(project);
            if self.pack_root.is_some() {
                browser.search();
            }
            self.profile_pack_browser = Some(browser);
        } else if let Some(browser) = &mut self.profile_pack_browser {
            browser.installed.clear();
        }
        self.refresh_profile_pack_files();
    }

    /// Refresh after a local import or a completed download, never on every frame.
    pub fn refresh_profile_pack_files(&mut self) {
        self.profile_pack_files.clear();
        let (Some(root), Some((profile, kind))) = (&self.pack_root, &self.pack_view) else {
            return;
        };
        let folder = match kind {
            ProfileContent::Packs => "resourcepacks",
            ProfileContent::Shaders => "shaderpacks",
            ProfileContent::Mods => return,
        };
        let dir = crate::launcher_backend::profile_dir(root, profile).join(folder);
        if let Ok(entries) = std::fs::read_dir(dir) {
            self.profile_pack_files = entries
                .flatten()
                .filter_map(|entry| {
                    let ty = entry.file_type().ok()?;
                    let name = entry.file_name().to_string_lossy().into_owned();
                    (ty.is_dir()
                        || (ty.is_file() && {
                            let lower = name.to_ascii_lowercase();
                            lower.ends_with(".zip")
                                || (*kind == ProfileContent::Shaders && lower.ends_with(".hshader"))
                        }))
                    .then_some(name)
                })
                .collect();
            self.profile_pack_files
                .sort_by_key(|name| name.to_lowercase());
        }
    }

    pub(super) fn install_profile_pack(&mut self, index: usize) {
        let (Some(root), Some((profile, kind)), Some(browser)) = (
            &self.pack_root,
            &self.pack_view,
            &mut self.profile_pack_browser,
        ) else {
            return;
        };
        if browser.busy || index >= browser.hits.len() {
            return;
        }
        let folder = match kind {
            ProfileContent::Packs => "resourcepacks",
            ProfileContent::Shaders => "shaderpacks",
            ProfileContent::Mods => return,
        };
        let dir = crate::launcher_backend::profile_dir(root, profile).join(folder);
        self.pack_download_profile = Some(profile.clone());
        browser.download(index, &dir, horizon_core::VANILLA_VERSION);
    }

    pub(super) fn poll_pack_catalog(&mut self) -> bool {
        let mut changed = false;
        let mut refresh = false;
        if let Some(browser) = &mut self.profile_pack_browser {
            while let Some(message) = browser.poll() {
                changed = true;
                match message {
                    Message::Downloaded(_) => {
                        if self.pack_download_profile.as_ref()
                            != self.pack_view.as_ref().map(|v| &v.0)
                        {
                            browser.installed.clear();
                        }
                        self.pack_download_profile = None;
                        refresh = true;
                    }
                    Message::Failed(_) => self.pack_download_profile = None,
                    _ => {}
                }
            }
        }
        self.background_pack_browsers.retain_mut(|(browser, _)| {
            while let Some(message) = browser.poll() {
                changed = true;
                if matches!(message, Message::Downloaded(_)) {
                    refresh = true;
                }
            }
            browser.busy
        });
        if refresh {
            self.refresh_profile_pack_files();
        }
        changed
    }

    pub fn pack_download_busy(&self) -> bool {
        self.profile_pack_browser
            .as_ref()
            .is_some_and(|b| b.installing.is_some())
            || self
                .background_pack_browsers
                .iter()
                .any(|(b, _)| b.installing.is_some())
    }
}
