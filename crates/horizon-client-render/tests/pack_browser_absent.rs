//! Runs in its own process so reading the pack browser slot does not seal it for other tests.
use horizon_client_render::{extras, pack_browser};

// Meridian's browser has a built-in backend (upstream hides it without a registered provider).
#[test]
fn without_a_provider_meridians_built_in_pack_browser_is_offered() {
    assert!(pack_browser::available());
    assert!(pack_browser::Browser::open().is_some());
    assert_eq!(pack_browser::filters().len(), pack_browser::FILTERS.len());
    assert!(extras::rows().contains(&Ok(extras::Item::PackBrowser)));
}
