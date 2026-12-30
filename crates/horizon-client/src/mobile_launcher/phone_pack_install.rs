//! Android Add Pack/Shader downloads are scoped to the hit, profile, and account at tap.
use super::{MobileLauncher, ProfileContent, pack_kind::PackKind};
use crate::launcher_backend::{Account, AccountDetails, Setup, i18n::tr};
use horizon_client_render::pack_browser::{
    Browser, Hit, Message, ProjectType, read_installed_display,
};
use std::{cell::RefCell, collections::BTreeSet, path::{Path, PathBuf}};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Owner {
    root: PathBuf,
    profile: String,
    account: Account,
    details: Option<AccountDetails>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Key {
    owner: Owner,
    kind: ProfileContent,
    project: String,
}

fn destination(root: &Path, owner: &str, kind: ProfileContent) -> Option<(PathBuf, ProjectType)> {
    let pack = PackKind::from_content(kind)?;
    Some((
        crate::launcher_backend::profile_dir(root, owner).join(pack.folder()),
        pack.project(),
    ))
}

/// The hit tester emits only a compact token. The token refers to an immutable
/// snapshot of exact provider hits (not the row index in a mutable search).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Ticket {
    session: u64,
    revision: u64,
    row: usize,
}

#[derive(Default)]
pub(super) struct Rows {
    revision: u64,
    hits: Vec<Hit>,
}

impl Rows {
    pub(super) fn bind(&mut self, hits: &[&Hit]) {
        if !self.hits.iter().eq(hits.iter().copied()) {
            self.revision = self
                .revision
                .checked_add(1)
                .expect("Add pack rows must not recycle");
            self.hits = hits.iter().map(|hit| (*hit).clone()).collect();
        }
    }

    pub(super) fn clear(&mut self) {
        self.bind(&[]);
    }

    pub(super) fn ticket(&self, session: u64, row: usize) -> Option<Ticket> {
        self.hits.get(row)?;
        Some(Ticket {
            session,
            revision: self.revision,
            row,
        })
    }

    pub(super) fn hit(&self, session: u64, token: Ticket) -> Option<&Hit> {
        if token.session != session || token.revision != self.revision {
            return None;
        }
        self.hits.get(token.row)
    }
}

struct Job {
    key: Key,
    browser: Browser,
}

enum Outcome {
    Installed(PathBuf),
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Status {
    Install,
    Installing,
    Installed,
    Busy,
    Retry,
    Unavailable,
}

#[derive(Default)]
pub(super) struct Downloads {
    active: Option<Job>,
    history: Vec<(Key, Outcome)>,
    /// The project ids recorded beside the packs of one folder, read once until it is refreshed.
    on_disk: RefCell<Option<(PathBuf, BTreeSet<String>)>>,
}

impl Downloads {
    pub(super) fn busy(&self) -> bool {
        self.active.is_some()
    }

    pub(super) fn for_profile(&self, profile: &str) -> bool {
        self.active
            .as_ref()
            .is_some_and(|job| job.key.owner.profile == profile)
    }

    fn status(&self, owner: &Owner, kind: ProfileContent, project: &str) -> Status {
        let matches = |key: &Key| key.owner == *owner && key.kind == kind && key.project == project;
        if self.active.as_ref().is_some_and(|job| matches(&job.key)) {
            return Status::Installing;
        }
        let outcome = self
            .history
            .iter()
            .rev()
            .find(|(key, _)| matches(key))
            .map(|(_, status)| status);
        if matches!(outcome, Some(Outcome::Installed(path)) if path.is_file())
            || self.in_folder(owner, kind, project)
        {
            return Status::Installed;
        }
        if self.busy() {
            return Status::Busy;
        }
        if matches!(outcome, Some(Outcome::Failed)) {
            Status::Retry
        } else {
            Status::Install
        }
    }

    /// Whether the profile's folder already holds the project: `history` doesn't outlive a game.
    fn in_folder(&self, owner: &Owner, kind: ProfileContent, project: &str) -> bool {
        let Some((dir, _)) = destination(&owner.root, &owner.profile, kind) else { return false };
        let mut cache = self.on_disk.borrow_mut();
        if cache.as_ref().is_none_or(|(read, _)| *read != dir) {
            let projects = std::fs::read_dir(&dir)
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|entry| read_installed_display(&entry.path()))
                .map(|display| display.project)
                .collect();
            *cache = Some((dir, projects));
        }
        cache.as_ref().is_some_and(|(_, projects)| projects.contains(project))
    }

    pub(super) fn forget_folder(&self) {
        self.on_disk.take();
    }

    fn complete(&mut self, key: Key, outcome: Outcome) {
        const HISTORY: usize = 64;
        self.history.retain(|(previous, _)| previous != &key);
        if self.history.len() >= HISTORY {
            self.history.remove(0);
        }
        self.history.push((key, outcome));
    }
}

impl MobileLauncher {
    pub(super) fn phone_pack_owner(&self, profile: &str) -> Option<Owner> {
        Some(Owner {
            root: self.pack_root.clone()?,
            profile: profile.to_owned(),
            account: self.backend.account()?,
            details: self.backend.account_details(),
        })
    }

    pub(super) fn phone_pack_status(
        &self,
        owner: Option<&Owner>,
        kind: ProfileContent,
        project: &str,
    ) -> Status {
        let Some(owner) = owner else {
            return Status::Unavailable;
        };
        if self.file_busy
            || self.running_since.is_some()
            || matches!(self.backend.setup(), Setup::Running(_))
        {
            return Status::Busy;
        }
        let status = self.phone_pack_downloads.status(owner, kind, project);
        if matches!(status, Status::Install | Status::Retry) && self.pack_download_busy() {
            Status::Busy
        } else {
            status
        }
    }

    pub(super) fn start_phone_pack_download(
        &mut self,
        owner: Option<Owner>,
        profile: &str,
        kind: ProfileContent,
        hit: Hit,
    ) -> Result<(), &'static str> {
        // Neither host tests nor the isolated Offline QA APK can start a worker.
        if cfg!(any(
            test,
            feature = "offline-qa",
            not(any(target_os = "android", windows))
        )) {
            return Err(tr("Offline QA: external actions are disabled."));
        }
        let Some(owner) = owner.filter(|owner| {
            owner.profile == profile
                && self.backend.selected_profile() == profile
                && self.backend.profiles().iter().any(|p| p.id == profile)
                && self.phone_pack_owner(profile).as_ref() == Some(owner)
        }) else {
            return Err(tr("This profile is no longer open."));
        };
        let Some((dir, project)) = destination(&owner.root, &owner.profile, kind) else {
            return Err(tr("This profile is no longer open."));
        };
        if !matches!(
            self.phone_pack_status(Some(&owner), kind, &hit.id),
            Status::Install | Status::Retry
        ) {
            return Ok(()); // Duplicate, already installed, or another write in progress.
        }
        let key = Key {
            owner,
            kind,
            project: hit.id.clone(),
        };
        let mut browser = Browser::for_project(project);
        browser.hits.push(hit);
        // Reuse the existing provider/version/install worker. No implicit query.
        browser.download_for_launcher(0, &dir, &self.backend.profile_game(profile));
        self.phone_pack_downloads.active = Some(Job { key, browser });
        Ok(())
    }

    pub(super) fn poll_phone_pack_download(&mut self) -> bool {
        // The job lives at launcher scope, not in the transient Add sheet.
        let Some(job) = self.phone_pack_downloads.active.as_mut() else {
            return false;
        };
        let Some(message) = job.browser.poll() else {
            return false;
        };
        let outcome = match message {
            Message::Downloaded(name) => {
                destination(&job.key.owner.root, &job.key.owner.profile, job.key.kind)
                    .map(|(dir, _)| Outcome::Installed(dir.join(name)))
            }
            Message::Failed(reason) => {
                eprintln!("Meridian: {} did not install: {reason}", job.key.project);
                Some(Outcome::Failed)
            }
            Message::Results(_) | Message::Stored(_) | Message::Icon(..) => None,
        };
        if let Some(outcome) = outcome {
            let job = self.phone_pack_downloads.active.take().unwrap();
            let installed = matches!(outcome, Outcome::Installed(_));
            self.phone_pack_downloads.complete(job.key, outcome);
            if installed {
                self.refresh_profile_pack_files();
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(id: &str) -> Hit {
        Hit {
            id: id.into(),
            title: "Same title".into(),
            author: String::new(),
            description: String::new(),
            downloads: 0,
            icon_url: String::new(),
        }
    }

    #[test]
    fn row_ticket_is_exact_and_stale_tickets_are_rejected() {
        let a = hit("pack-a");
        let b = hit("pack-b");
        let mut rows = Rows::default();
        rows.bind(&[&a, &b]);
        let token = rows.ticket(7, 1).unwrap();
        assert_eq!(rows.hit(7, token).unwrap().id, b.id);
        assert!(rows.hit(8, token).is_none());
        rows.bind(&[&a, &b]);
        assert_eq!(rows.hit(7, token).unwrap().id, b.id);
        rows.bind(&[&b, &a]);
        assert!(rows.hit(7, token).is_none());
        let changed = rows.ticket(7, 0).unwrap();
        assert_eq!(rows.hit(7, changed).unwrap().id, b.id);
        rows.clear();
        assert!(rows.hit(7, changed).is_none());
    }

    #[test]
    fn a_pack_in_the_folder_is_installed_after_a_restart() {
        let temp = tempfile::tempdir().unwrap();
        let owner = Owner {
            root: temp.path().into(),
            profile: "grove".into(),
            account: Account::Offline { name: "Steve".into() },
            details: None,
        };
        let (dir, _) = destination(temp.path(), "grove", ProfileContent::Packs).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        let pack = dir.join("pack.zip");
        std::fs::write(&pack, b"zip").unwrap();
        let modified = std::fs::metadata(&pack).unwrap().modified().unwrap()
            .duration_since(std::time::UNIX_EPOCH).unwrap().as_millis();
        std::fs::write(
            horizon_client_render::pack_browser::display_path(&pack),
            format!(r#"{{"project":"abc","title":"T","version":null,"file_size":3,"modified_ms":{modified}}}"#),
        )
        .unwrap();
        let downloads = Downloads::default();
        let status = |id: &str| downloads.status(&owner, ProfileContent::Packs, id);
        assert_eq!(status("abc"), Status::Installed);
        assert_eq!(status("other"), Status::Install);
        std::fs::remove_file(&pack).unwrap();
        downloads.forget_folder();
        assert_eq!(status("abc"), Status::Install);
    }

    #[test]
    fn destinations_are_typed_and_profile_scoped() {
        let root = Path::new("fixture");
        let (packs, kind) = destination(root, "grove", ProfileContent::Packs).unwrap();
        assert_eq!(kind, ProjectType::ResourcePack);
        assert_eq!(
            packs,
            crate::launcher_backend::profile_dir(root, "grove").join("resourcepacks")
        );
        let (shaders, kind) = destination(root, "valley", ProfileContent::Shaders).unwrap();
        assert_eq!(kind, ProjectType::Shader);
        assert_eq!(
            shaders,
            crate::launcher_backend::profile_dir(root, "valley").join("shaderpacks")
        );
        assert!(destination(root, "grove", ProfileContent::Mods).is_none());
        assert!(destination(root, "grove", ProfileContent::Imported).is_none());
    }

    #[test]
    fn running_jobs_and_retries_cant_leak_to_another_owner_category_or_project() {
        let owner = Owner {
            root: "fixture".into(),
            profile: "grove".into(),
            account: Account::Offline {
                name: "Fixture".into(),
            },
            details: None,
        };
        let other = Owner {
            profile: "valley".into(),
            ..owner.clone()
        };
        let other_account = Owner {
            account: Account::Offline {
                name: "Different".into(),
            },
            ..owner.clone()
        };
        let other_root = Owner {
            root: "elsewhere".into(),
            ..owner.clone()
        };
        let kind = ProfileContent::Packs;
        let key = Key {
            owner: owner.clone(),
            kind,
            project: "project-a".into(),
        };
        let mut downloads = Downloads::default();
        downloads.active = Some(Job {
            key: key.clone(),
            browser: Browser::for_project(ProjectType::ResourcePack),
        });
        assert!(downloads.for_profile("grove"));
        assert!(!downloads.for_profile("valley"));
        assert_eq!(
            downloads.status(&owner, kind, "project-a"),
            Status::Installing
        );
        assert_eq!(downloads.status(&other, kind, "project-a"), Status::Busy);
        downloads.active = None;
        downloads.complete(key, Outcome::Failed);
        assert_eq!(downloads.status(&owner, kind, "project-a"), Status::Retry);
        for other in [other, other_account, other_root] {
            assert_eq!(downloads.status(&other, kind, "project-a"), Status::Install);
        }
        assert_eq!(
            downloads.status(&owner, ProfileContent::Shaders, "project-a"),
            Status::Install
        );
        assert_eq!(downloads.status(&owner, kind, "project-b"), Status::Install);
    }
}
