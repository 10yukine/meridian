//! Search-only worker for Profiles → Detail → Add content. A job can drain while its
//! sheet is closed, but cannot publish results to any different submission.

use horizon_client_render::pack_browser::{Hit, ProjectType};
#[cfg(all(target_os = "android", not(any(test, feature = "offline-qa"))))]
use horizon_client_render::pack_browser::{Browser, Message};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SearchKey {
    serial: u64,
    session: u64,
    owner: String,
    project: ProjectType,
    query: String,
}

impl SearchKey {
    pub(super) fn matches(&self, session: u64, owner: &str, project: ProjectType, query: &str) -> bool {
        self.session == session && self.owner == owner && self.project == project
            && self.query == query.trim()
    }
}

pub(super) enum SearchReply {
    Hits(Vec<Hit>),
    Failed,
}

#[derive(Default)]
pub(super) enum SearchView {
    #[default]
    Preview,
    Loading(SearchKey),
    Waiting,
    Results(Vec<Hit>),
    Failed,
    Offline,
}

pub(super) enum SearchStart {
    Started(SearchKey),
    Busy,
    Offline,
}

struct PackJob {
    key: SearchKey,
    #[cfg(all(target_os = "android", not(any(test, feature = "offline-qa"))))]
    browser: Browser,
}

/// One slot per launcher, not per sheet. Dropping a Browser does not stop the provider's
/// worker; holding the slot until its response prevents repeated close/reopen from piling up calls.
#[derive(Default)]
pub(super) struct AddPackSearch {
    serial: u64,
    job: Option<PackJob>,
}

impl AddPackSearch {
    pub(super) fn advance(&mut self) -> u64 {
        self.serial = self.serial.checked_add(1).expect("Add search must not recycle an intent");
        self.serial
    }

    pub(super) fn busy(&self) -> bool {
        self.job.is_some()
    }

    pub(super) fn start(
        &mut self, session: u64, owner: &str, project: ProjectType, query: &str, game: &str,
    ) -> SearchStart {
        let _ = game; // Only the phone's build searches.
        if cfg!(all(feature = "offline-qa", not(test))) || cfg!(not(any(target_os = "android", test))) {
            return SearchStart::Offline;
        }
        if self.busy() {
            return SearchStart::Busy;
        }
        let key = SearchKey {
            serial: self.advance(), session, owner: owner.to_owned(), project, query: query.to_owned(),
        };
        self.job = Some(PackJob {
            key: key.clone(),
            #[cfg(all(target_os = "android", not(any(test, feature = "offline-qa"))))]
            browser: {
                let mut browser = Browser::for_launcher_project(project).for_game(game);
                browser.query = query.to_owned();
                browser.search();
                browser
            },
        });
        SearchStart::Started(key)
    }

    pub(super) fn poll(&mut self) -> Option<(SearchKey, SearchReply)> {
        #[cfg(all(target_os = "android", not(any(test, feature = "offline-qa"))))]
        {
            let job = self.job.as_mut()?;
            while let Some(message) = job.browser.poll() {
                let reply = match message {
                    Message::Results(hits) => SearchReply::Hits(hits),
                    Message::Failed(_) => SearchReply::Failed,
                    // This browser never asks for icons or downloads, and its query is never
                    // empty, so it has no stored rows.
                    Message::Stored(_) | Message::Icon(..) | Message::Downloaded(_) => continue,
                };
                return self.job.take().map(|job| (job.key, reply));
            }
        }
        None
    }

    #[cfg(test)]
    pub(super) fn pending(&self) -> Option<&SearchKey> {
        self.job.as_ref().map(|job| &job.key)
    }

    /// Feed the existing reducer a synthetic completion, without constructing a provider.
    #[cfg(test)]
    pub(super) fn complete(
        &mut self, key: &SearchKey, reply: SearchReply,
    ) -> Option<(SearchKey, SearchReply)> {
        if self.pending() != Some(key) {
            return None;
        }
        self.job.take().map(|job| (job.key, reply))
    }
}
