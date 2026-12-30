//! Meridian's native launcher. Desktop uses a profile library, a central workspace and
//! a wardrobe. Phones keep their navigation below the current page and move the launch
//! controls beside it in landscape. Both paint and hit testing use the same safe bounds.

mod artwork;
mod auth;
mod contour_icons;
mod capes;
mod desktop;
mod desktop_dialogs;
mod desktop_home;
mod desktop_menu;
mod desktop_input;
mod desktop_player;
mod desktop_profile;
mod desktop_search;
mod desktop_settings;
mod desktop_sign_in;
mod desktop_skins;
mod fine;
mod home;
mod home_genres;
mod install;
mod phone_first_download;
mod phone_glide;
mod login_settings;
mod mods;
mod motion;
#[cfg(any(test, all(target_os = "android", feature = "offline-qa")))]
mod offline_fixture;
mod pack_catalog;
mod pack_kind;
mod phone_account;
mod phone_account_details;
mod phone_add;
mod phone_add_search;
mod phone_page_header;
mod phone_search_chips;
mod pill_width;
mod phone_pack_install;
mod phone_dock;
mod phone_detail;
mod phone_share;
#[cfg(target_os = "android")]
pub mod share_cover;
mod profile_poster;
mod phone_mod_actions;
mod phone_profiles;
mod phone_create_grip;
mod phone_profile_create;
mod phone_skin;
mod phone_installed_search;
mod phone_search_motion;
mod phone_settings_section;
mod phone_detail_all;
mod installed_pack_art;
mod installed_pack_rows;
mod installed_row_metrics;
mod phone_imported;
mod phone_settings_sheet;
mod phone_sheet_motion;
mod phone_updates;
mod phone_news_pages;
#[cfg(all(target_os = "android", not(feature = "offline-qa")))]
mod live_announcements;
mod settings;
mod shell;
mod profile_search;
mod qr;
#[cfg(test)]
mod tests;
mod updates;
mod widgets;

pub use desktop::{density as desktop_density, text_scale};
pub use desktop_input::{Place, Shortcut};

use desktop_menu::{Command as DesktopCommand, Menu as DesktopMenu};
use phone_add::{AddCommand, AddSheet};
use phone_add_search::AddPackSearch;
use crate::launcher_backend::update::{Checker as UpdateChecker, State as UpdateState};
use crate::launcher_backend::{
    Account, AppearanceSync, Backend, CapeState, ELY_SKINS, GameOptions, ImportKind, Language,
    LanguageDownload, ModInfo, ModSearch, NEEDS_OWNER, PickedSkin, Profile, ProfileState,
    SKIN_SLOTS, Setup, SignIn, SkinUpload, VANILLA,
    i18n::{self, tr, trf},
};
use crate::menu_style;
use crate::ui_theme::{self, Face, Ui, color};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::time::Instant;
use widgets::{
    Canvas, HitRect, RailIcon, Tone, account_provider_tag, account_short, draw_backdrop,
    draw_button, draw_icon_chevron, draw_nav_item, draw_north_star_badge, draw_play_button,
    effective_profile_state, palette, profile_stats_line, stage_fraction,
    stage_name, truncate_to_fit,
};

/// About's links: the source, and the licenses of what Meridian is built from.
const SOURCE_CODE: &str = "https://github.com/10yukine/Meridian";
const WEBSITE: &str = "https://playmeridian.dev/";
const LICENSES: &str = "https://github.com/10yukine/Meridian/blob/main/THIRD_PARTY_NOTICES.md";
/// How far the screen's rounded corners, camera cutout or home bar reach in from each edge (dp).
/// Controls stay inside; backgrounds still reach the edges. All zero on a phone whose system keeps
/// the window clear of them (Android's default cutout mode); an iPhone in landscape is about
/// 59 left and right and 21 at the bottom.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SafeInsets {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl SafeInsets {
    /// Meridian: an iPhone 15's landscape safe area. Every phone keeps at least this much clear, so
    /// the launcher looks the same on Android as on an iPhone.
    pub const PHONE: Self = Self {
        top: 0.0,
        right: 59.0,
        bottom: 21.0,
        left: 59.0,
    };

    /// Fallback floors in logical points. The actual cutout and system bars can only increase them.
    pub fn minimum(width: f32, height: f32) -> Self {
        if width.min(height) >= 600.0 {
            Self {
                top: 24.0,
                bottom: 20.0,
                ..Self::default()
            }
        } else if height > width {
            Self {
                top: if width >= 400.0 { 68.0 } else { 59.0 },
                bottom: 34.0,
                ..Self::default()
            }
        } else {
            Self {
                top: 20.0,
                left: 68.0,
                right: 68.0,
                bottom: 29.0,
            }
        }
    }

    /// Each side's larger inset.
    pub fn max(self, other: Self) -> Self {
        Self {
            top: self.top.max(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
            left: self.left.max(other.left),
        }
    }

    /// An Android portrait window can use its measured top inset instead of
    /// reserving both the platform's shape and the larger iPhone-style fallback.
    #[doc(hidden)]
    pub fn android_window(width: f32, height: f32, measured: Self, offline_qa: bool) -> Self {
        let mut fallback = Self::minimum(width, height);
        if height > width && width < 600.0 {
            if offline_qa {
                // The fixture's plain NativeActivity already starts below the
                // system area. Keep space for the QA badge inside its viewport.
                fallback.top = 28.0;
                // NativeActivity's content stops above the Android navigation bar.
                // Keep just a visual gutter inside that already-inset viewport.
                fallback.bottom = 10.0;
            } else {
                // Keep startup conservative on the sides the platform hasn't reported.
                if measured.top > 0.0 {
                    fallback.top = 24.0;
                }
                if measured.top > 0.0 || measured.left > 0.0 || measured.right > 0.0 || measured.bottom > 0.0 {
                    // Once Android has supplied its bars/cutout, zero is a valid immersive
                    // bottom. Do not insert the 34dp startup-only iOS gutter above the dock.
                    // A visible navigation bar or mandatory gesture region still takes priority.
                    fallback.bottom = 10.0;
                }
            }
        }
        fallback.max(measured)
    }
}

/// Where a page of the signed-in shell goes, and what it shows.
struct Page<'a> {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    desktop_preview: bool,
    setup: &'a Setup,
    profiles: &'a [Profile],
    accounts: &'a [Account],
    active: Option<usize>,
    account: &'a Option<Account>,
    col_success: u32,
    col_danger: u32,
}

/// Settings' Animations switch, as kept in `horizon.txt`.
const THEME_KEY: &str = "launcherColorTheme";
const ANIMATIONS_KEY: &str = "launcherAnimations";
/// How far sideways (dp) a finger on a Mods list moves before the list turns its page.
const SWIPE: f32 = 40.0;

/// Details shown in the incoming intent confirmation modal before importing into the active profile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingOpenPrompt {
    pub recipe: Option<crate::launcher_backend::profile_recipe::ProfileRecipe>,
    pub kind: ImportKind,
    pub display_name: String,
    pub detail: String,
    /// A mod whose id is installed already: importing replaces it.
    pub replaces: bool,
}

/// User-selected handoff for the Android profile poster.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileCardShareDestination {
    /// Copy the rendered image to the system clipboard.
    CopyImage,
    /// Prefer Discord's share activity, with Android's chooser as a fallback.
    Discord,
    /// Prefer Messenger, with Android's chooser as a fallback.
    Messenger,
    /// Prefer Facebook with the same chooser fallback.
    Facebook,
    /// Save through the Android Files picker.
    SaveImage,
    /// Open Android's generic share chooser.
    More,
}

/// Action requested by clicking on [`MobileLauncher`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Prepared files and selected profile are ready: launch the game in `profile_dir`.
    Play,
    /// Open an external web link (for example Microsoft's device-code verification page).
    OpenUrl(String),
    /// Open Microsoft's sign-in page with the code on the clipboard, ready to paste there.
    OpenSignIn { url: String, code: String },
    /// Open the platform's file picker for a PNG skin (`MobileLauncher::poll` takes the file).
    PickSkin,
    PickProfileIcon,
    /// Put this on the clipboard (Copy on the game log).
    CopyText(String),
    /// Copy a verified canonical profile URL, no poster, sender or upload.
    CopyDesktopProfileLink(String),
    CopyProfileRecipe(crate::launcher_backend::profile_recipe::ProfileRecipe),
    /// Only the rendered public poster, on an explicit tap in the profile share preview.
    ShareProfileCard {
        ticket: i64,
        png: Vec<u8>,
        link: Option<(String, String)>,
        destination: ProfileCardShareDestination,
    },
    /// Explicit user handoff of a canonical profile URL and a separate caption.
    ShareProfileLink { ticket: i64, url: String, caption: String, destination: i32 },
    #[cfg(target_os = "android")]
    ShareProfileCover { prior: Box<Action>, width: u32, height: u32, rgba: Vec<u8> },
    /// Export redacted diagnostics (game log, crash reports, platform exits) and open the share
    /// sheet ([`MobileLauncher::diagnostics_saved`] takes the outcome).
    ExportDiagnostics,
    /// Open Android's file picker to import a world, resource pack, shader pack, mod or Pojav layout
    /// into the selected profile ([`MobileLauncher::file_transfer_finished`] takes the outcome).
    ImportFile(ImportKind),
    /// User confirmed importing the staged file opened via an Android `VIEW`/`SEND` intent.
    ConfirmPendingOpen,
    /// User cancelled importing the staged file opened via an Android `VIEW`/`SEND` intent.
    CancelPendingOpen,
    /// Zip `world` from the selected profile's `saves/` and open the share sheet
    /// ([`MobileLauncher::file_transfer_finished`] takes the outcome).
    ExportWorld(String),
    /// Close the launcher window.
    Quit,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum SettingsTab {
    #[default]
    Launcher,
    Game,
    Files,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Route {
    Home,
    Mods,
    Skins,
    AccountSwitcher,
    Settings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ModsPresentation {
    Search,
    Profiles,
    #[cfg(not(target_os = "android"))]
    LegacyCatalogue,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProfileContent {
    Mods,
    Packs,
    Shaders,
    Imported,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum PhoneSearchGroup {
    Profiles,
    Packs,
    Shaders,
    Mods,
    Tools,
}

impl PhoneSearchGroup {
    fn of(id: ButtonId) -> Self {
        match id {
            ButtonId::SelectProfile(_) => Self::Profiles,
            ButtonId::FindProject(ProfileContent::Packs, _) => Self::Packs,
            ButtonId::FindProject(ProfileContent::Shaders, _) => Self::Shaders,
            ButtonId::FindProject(ProfileContent::Mods, _) => Self::Mods,
            _ => Self::Tools,
        }
    }

    fn label(self) -> &'static str {
        tr(match self {
            Self::Profiles => "Profiles",
            Self::Packs => "Packs",
            Self::Shaders => "Shaders",
            Self::Mods => "Mods",
            Self::Tools => "Tools & Launcher",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AuthForm {
    Offline,
    Ely,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ElyField {
    Username,
    Password,
    Otp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SignInProvider {
    Microsoft,
    Ely,
}

/// What icon a PC's pointer shows where it sits (`sync_cursor`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CursorKind {
    #[default]
    Default,
    Pointer,
    Text,
    /// Over the edge of a side panel.
    Resize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ButtonId {
    // Persistent shell (top, sidebar, bottom)
    GoHome,
    DesktopHistory(bool),
    StopGame,
    LibrarySort,
    ToggleProfilesGrid,
    Desktop(DesktopCommand),
    ToggleProfileSearch,
    FocusProfileSearch,
    ProfileOptions,
    PhoneDetail(phone_detail::Command),
    PhoneModAction(phone_mod_actions::Command),
    OpenInstalledPackMenu(usize),
    AskRemoveInstalledPack,
    ConfirmRemoveInstalledPack,
    CancelInstalledPackMenu,
    PhoneImported(phone_imported::Command),
    ChooseLibrarySort(desktop_menu::LibraryOrder),
    SortContents,
    DetailAllContent,
    CloseInstalledSort,
    SetInstalledOrder(InstalledOrder),
    ToggleInstalledEnabled,
    CycleSkin(bool),
    EditSkin,
    CloseWardrobe,
    ResetSkinView,
    PinProfile(usize),
    FilterProfiles(usize),
    FeedFilter(Option<ProfileContent>),
    ToggleLibrary,
    ToggleWardrobe,
    ToggleMobilePanel,
    OpenActiveProfile,
    BackFromPlayer,
    OpenMods,
    OpenSkins,
    OpenSettings,
    OpenAccountSwitcher,
    OpenPhoneAccountDrawer,
    TogglePhoneAccountShelf,
    OpenMeridianDiscord,
    PhoneUpdates(phone_updates::Command),
    ToggleProfilePicker,
    // Onboarding & Auth
    SignInMicrosoft,
    OpenOfflineEntry,
    OpenElyEntry,
    CancelAddAccount,
    FocusOfflineName,
    ConfirmOffline,
    CancelOffline,
    FocusElyUsername,
    FocusElyPassword,
    FocusElyOtp,
    ConfirmEly,
    CancelEly,
    OpenBrowserUrl,
    CopySignInCode,
    CancelSignIn,
    RetrySignIn,
    // Home & Profiles
    OpenNewProfile,
    PhoneProfileCreate(phone_profile_create::Command),
    SelectProfile(usize),
    /// The Play on a cover: plays that profile and leaves the page as it is (PC).
    PlayProfile(usize),
    ProfileScrollUp,
    ProfileScrollDown,
    InstallSelected,
    PlaySelected,
    ViewInstallScreen,
    FirstDownload(phone_first_download::Command),
    Quit,
    // Install screen
    CancelSetup,
    RetrySetup,
    CloseInstallModal,
    // System health modal
    OpenHealthModal,
    CloseHealthModal,
    CheckUpdates,
    OpenUpdates,
    CloseUpdates,
    OpenReleasePage,
    #[cfg(windows)]
    RestartUpdate,
    OpenCapes,
    CloseCapes,
    RetryCapes,
    CapePage(bool),
    UseCape(Option<usize>),
    UseInlineCape(Option<usize>),
    TurnPhoneCape,
    ApplyPhoneCape,
    // Account switcher
    SwitchAccount(usize),
    RemoveAccount(usize),
    /// Previous / next page controls under Accounts.
    AccountsPrev,
    /// The page dots under Accounts: the next page, then the first again (or Next on a PC).
    AccountsNext,
    AddAccount,
    // New Profile makes one at once; its tab renames it in place and deletes it.
    RenameTabProfile,
    EditIcon,
    SelectIcon(u8),
    IconCircle(bool),
    UploadIcon,
    CoverOptions,
    SaveIcon,
    CancelIcon,
    DeleteTabProfile,
    // Mod manager
    ModManagerPickProfile(usize),
    ToggleProfileMod(usize),
    RemoveProfileMod(usize),
    /// Previous / next page controls under a list.
    ProfileModsPrev,
    /// The page dots under a list: the next page, then the first again (or Next on a PC).
    ProfileModsNext,
    FocusModSearch,
    ClearPhoneSearch,
    ClosePhoneBrowseSearch,
    ClearProfileSearch,
    FilterPhoneSearch(Option<PhoneSearchGroup>),
    SubmitModSearch,
    AddRegistryMod(usize),
    InstallProfilePack(usize),
    OpenProfileModDetails(usize),
    OpenRegistryModDetails(usize),
    CloseModDetails,
    /// Takes the message above the profile card away.
    DismissNote,
    AddDetailsMod,
    SelectProfileContent(ProfileContent),
    DetailAdd(AddCommand),
    Discover(ProfileContent),
    FindProject(ProfileContent, usize),
    RegistryModsPrev,
    RegistryModsNext,
    // Overlays
    CloseProfilePopup,
    CancelRemoveProfile,
    ConfirmRemoveProfile,
    FocusRenameInput,
    SaveRenameProfile,
    // Settings
    SettingsBack,
    OpenLoginSettingsPicker(login_settings::Picker),
    OpenPhoneSettingsTab(SettingsTab),
    OpenPhoneAccountDetails,
    CopyPhoneAccountUuid,
    PhoneSettingsLogout,
    TogglePhoneSettingsFilter,
    ToggleLauncherFont,
    /// Settings' Animations switch.
    SelectTheme(usize),
    ToggleAnimations,
    /// Settings: free the install cache (asks first).
    FreeSpace,
    ConfirmFreeSpace,
    CancelFreeSpace,
    // Skins
    PickSkin,
    SkinArms(bool),
    SkinSlot(usize),
    FlipPortraitSkinSlots,
    UseSkin,
    OpenElySkins,
    // Home's game log
    LogLevel(u8),
    SearchLibrary,
    SearchInstalled,
    OpenPhoneInstalled,
    OpenPhoneInstalledFromToolbar,
    BackPhoneInstalled,
    OpenInstalledImport,
    CloseInstalledImport,
    FocusInstalledSearch,
    BrowseFiles,
    OpenLog,
    CloseLog,
    ToggleLogSearch,
    FocusLogSearch,
    CopyLog,
    // Settings: the game's arguments, About's links, diagnostics export
    FocusSettingsFilter,
    FocusGameArgs,
    OpenSourceCode,
    ReleaseNotes,
    OpenAnnouncementMenu,
    OpenReleaseAnnouncementMenu,
    OpenLiveAnnouncement,
    OpenReleaseAnnouncement,
    CloseAnnouncementMenu,
    OpenLicenses,
    ExportDiagnostics,
    ToggleLanguagePicker,
    CloseLanguagePicker,
    SelectLanguage(usize),
    LanguageScrollUp,
    LanguageScrollDown,
    SelectSettingsTab(SettingsTab),
    ToggleGameOption(u8),
    ImportFile(ImportKind),
    ConfirmPendingOpen,
    CancelPendingOpen,
    CycleExportWorld,
    ExportWorld,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum InstalledOrder {
    #[default]
    Profile,
    Name,
    Enabled,
    Size,
}

impl ButtonId {
    fn is_text_input(self) -> bool {
        matches!(
            self,
            Self::FocusOfflineName
                | Self::FocusElyUsername
                | Self::FocusElyPassword
                | Self::FocusElyOtp
                | Self::FocusModSearch
                | Self::DetailAdd(AddCommand::Focus)
                | Self::FocusInstalledSearch
                | Self::FocusRenameInput
                | Self::FocusProfileSearch
                | Self::PhoneProfileCreate(phone_profile_create::Command::FocusName)
                | Self::Desktop(DesktopCommand::FocusName)
                | Self::FocusLogSearch
                | Self::FocusSettingsFilter
                | Self::FocusGameArgs
        )
    }

    /// Looking around: pages, lists, details, the log and how the launcher itself looks. Nothing here
    /// touches a profile's files, the account or the game's settings, so it works beside a running game.
    fn looks_around(self) -> bool {
        use DesktopCommand as Pc;
        matches!(
            self,
            Self::GoHome | Self::DesktopHistory(_) | Self::OpenActiveProfile | Self::SelectProfile(_)
                | Self::ToggleLibrary | Self::ToggleWardrobe | Self::ToggleProfilesGrid | Self::PinProfile(_)
                | Self::FilterProfiles(_) | Self::LibrarySort | Self::ChooseLibrarySort(_)
                | Self::ToggleProfileSearch | Self::FocusProfileSearch | Self::ClearProfileSearch
                | Self::ProfileScrollUp | Self::ProfileScrollDown
                | Self::Desktop(Pc::Account | Pc::Profile | Pc::News | Pc::Release | Pc::Website | Pc::Discord
                    | Pc::Detail | Pc::MaximizeLibrary | Pc::ExpandWardrobe | Pc::CloseStudio | Pc::SwitchSkinProfiles | Pc::ScrollBar | Pc::DropDown | Pc::Dismiss)
                | Self::SelectProfileContent(_) | Self::SortContents | Self::SetInstalledOrder(_) | Self::CloseInstalledSort
                | Self::SearchInstalled | Self::FocusInstalledSearch | Self::ProfileModsPrev | Self::ProfileModsNext
                | Self::SearchLibrary | Self::FocusModSearch | Self::SubmitModSearch | Self::ClearPhoneSearch
                | Self::FeedFilter(_) | Self::Discover(_) | Self::FindProject(..) | Self::RegistryModsPrev
                | Self::RegistryModsNext | Self::OpenProfileModDetails(_) | Self::OpenRegistryModDetails(_)
                | Self::CloseModDetails | Self::DismissNote
                | Self::DetailAdd(AddCommand::Open(_) | AddCommand::Close | AddCommand::Select(_) | AddCommand::Focus
                    | AddCommand::Clear | AddCommand::Submit)
                | Self::OpenSettings | Self::SettingsBack | Self::SelectSettingsTab(_) | Self::FocusSettingsFilter
                | Self::SelectTheme(_) | Self::ToggleAnimations | Self::ToggleLauncherFont
                | Self::ToggleLanguagePicker | Self::CloseLanguagePicker | Self::SelectLanguage(_)
                | Self::LanguageScrollUp | Self::LanguageScrollDown
                | Self::OpenLog | Self::CloseLog | Self::LogLevel(_) | Self::ToggleLogSearch | Self::FocusLogSearch
                | Self::CopyLog
                | Self::OpenUpdates | Self::CloseUpdates | Self::CheckUpdates | Self::OpenReleasePage | Self::ReleaseNotes
                | Self::OpenAnnouncementMenu | Self::OpenReleaseAnnouncementMenu | Self::OpenLiveAnnouncement
                | Self::OpenReleaseAnnouncement | Self::CloseAnnouncementMenu
                | Self::OpenSourceCode | Self::OpenLicenses | Self::OpenMeridianDiscord
        )
    }
}

/// The last question shown over the page, kept so it can draw while fading out (0.14 s).
#[derive(Clone)]
enum ClosedDialog {
    FreeSpace { bytes: u64 },
    Language,
    Remove { name: String, worlds: usize },
    Health,
    PendingOpen(PendingOpenPrompt),
}

/// Interactive Meridian launcher backed by [`Backend`].
pub struct MobileLauncher {
    backend: Box<dyn Backend>,
    /// Folder holding `horizon.txt` for persisted launcher UI preferences (`None` in unit tests).
    prefs_dir: Option<PathBuf>,
    theme: usize,
    previous_page: Route,
    account_origin: Route,
    phone_accounts: phone_account::State,
    phone_accounts_bounds: Cell<Option<(phone_account::Geometry, f32)>>,
    // Only an explicit Add Account leaves the current route for onboarding.
    phone_accounts_add_origin: Option<Route>,
    phone_updates: phone_updates::State,
    phone_appearance_motion: phone_sheet_motion::State<bool>,
    #[cfg(test)]
    test_android_account_drawer: bool,
    route: Route,
    profile_popup_open: bool,
    artwork: artwork::Library,
    icon_editor: Option<artwork::Editor>,
    language_popup_open: bool,
    language_scroll: usize,
    language_fraction: f32,
    language_step: Cell<f32>,
    install_modal_open: bool,
    first_download: Option<phone_first_download::FirstDownload>,
    health_modal_open: bool,
    phone_settings_sheet: phone_settings_sheet::State,
    updates: UpdateChecker,
    #[cfg(windows)]
    desktop_update: updates::DesktopUpdate,
    updates_open: bool,
    cape_modal_open: bool,
    cape_page: usize,
    last_capes: CapeState,
    /// Whether the active atlas has the prepared pack's font sheets (Unifont / pixel bitmap).
    pub(super) pack_font_ready: Cell<bool>,
    // Auth & account addition
    adding_account: bool,
    accounts_before_add: usize,
    // Never treat the active account's background restore as a user-initiated Add.
    phone_add_pending: Option<SignInProvider>,
    phone_add_failed: bool,
    auth_form: Option<AuthForm>,
    auth_scroll: Cell<f32>,
    auth_scroll_max: Cell<f32>,
    auth_view: Cell<Option<(AuthForm, ElyField, f32)>>,
    sign_in_provider: SignInProvider,
    offline_name: String,
    offline_error: Option<String>,
    ely_field: ElyField,
    ely_username: String,
    ely_password: String,
    ely_otp: String,
    ely_error: Option<String>,
    status_note: Option<String>,
    /// A note from the host (a failed start, a crash): it stays until it's dismissed.
    kept_note: Option<String>,
    /// The note in the phone's message bar and since when it is there.
    phone_note: RefCell<Option<(String, Instant)>>,
    code_copied: bool,
    // Device-code hints live on the sign-in card, never in Home's status note.
    auth_code_hint: Option<String>,
    // Paging & dropdown scroll
    library: desktop::LibraryView,
    phone_mod_targets: RefCell<Vec<phone_mod_actions::Target>>,
    phone_profiles_mode: phone_profiles::ViewMode,
    #[cfg(test)]
    test_android_profiles_views: bool,
    phone_profile_create: Option<phone_profile_create::Flow>,
    phone_profile_create_ticket: u64,
    phone_detail_name: phone_detail::NameState,
    phone_profile_sheet_motion: phone_sheet_motion::State<phone_sheet_motion::ProfileSheet>,
    retained_phone_profile_sheet: RefCell<Option<DesktopMenu>>,
    #[cfg(test)]
    test_android_profile_create: bool,
    #[cfg(test)]
    test_offline_qa_profile_create: bool,
    profile_detail: bool,
    /// Detail was opened from the Profiles list: its back circle and Back return there.
    detail_from_list: bool,
    /// A player tap can come from any root, not just Home and Profiles.
    player_origin: Option<home::PlayerOrigin>,
    mobile_panel_hidden: bool,
    // The Recents, Packs, Shaders and Mods rows scroll independently of the feed.
    phone_shelves: [home::PhoneShelf; home_genres::SHELF_COUNT],
    phone_news: phone_news_pages::Carousel,
    shelf_drag: Option<usize>,
    /// Phone: Mods shows the profile's content tabs and catalogue (opened from Detail's "Add
    /// content", or a new profile's name) instead of the Profiles list.
    legacy_mods: bool,
    running_since: Option<Instant>,
    /// The profile the running game plays; the page may show another one meanwhile.
    playing: Option<String>,
    /// When a click last had to wait for the game's end; the bar says so for a moment.
    held_by_game: Option<Instant>,
    /// A PC's Play that has to install something first, and whether it may start one more step after it
    /// (the game's own files, then the profile's mods).
    play_when_ready: Option<(String, bool)>,
    stop_pending: bool,
    stop_sent: bool,
    desktop_feed: bool,
    /// The PC's sign-in card is open and has asked Microsoft for its code.
    sign_in_asked: bool,
    history: Vec<(Route, bool)>,
    history_pos: usize,
    feed_filter: Option<ProfileContent>,
    /// The colour at the top of the PC's Home: now, before, and since when.
    home_tint: Cell<(u32, u32, Instant)>,
    feed_motion: Cell<(
        (bool, Option<ProfileContent>),
        (bool, Option<ProfileContent>),
        Instant,
    )>,
    catalog_open: bool,
    feed_scroll: Cell<f32>,
    feed_limit: Cell<f32>,
    phone_profile_search: Option<profile_search::Search>,
    #[cfg(any(test, all(target_os = "android", feature = "offline-qa")))]
    phone_profile_search_ticket: u64,
    #[cfg(test)]
    test_android_profile_search: bool,
    profile_scroll: usize,
    profile_fraction: f32,
    profile_step: Cell<f32>,
    account_page: usize,
    /// Settings list offset and its last measured overflow, in dp.
    log_scroll: f32,
    log_scroll_max: Cell<f32>,
    settings_scroll: f32,
    settings_scroll_max: Cell<f32>,
    login_settings_picker: Option<login_settings::Picker>,
    login_settings_return_scroll: f32,
    skin_drag_bounds: Cell<Option<(f32, f32, f32, f32)>>,
    skin_drag: bool,
    wardrobe_open: bool,
    phone_skin: phone_skin::State,
    panel_model: Cell<Option<(f32, f32, f32, f32)>>,
    panel_drag: bool,
    play_with_last_appearance: bool,
    cape_strip_bounds: Cell<Option<((f32, f32, f32, f32), f32)>>,
    inline_capes: RefCell<Option<(Account, Option<usize>, Vec<String>)>>,
    cape_scroll: Cell<f32>,
    cape_grid_bounds: Cell<Option<((f32, f32, f32, f32), f32)>>,
    cape_grid_scroll: Cell<f32>,
    cape_drag: bool,
    /// How far the list a drag scrolls can go, from the last layout.
    scroll_max: Cell<usize>,
    /// How far Mods' profile tabs are scrolled sideways (UI px), and the tab last scrolled into
    /// view (with whether it was being renamed and the strip width), as laid out.
    tab_scroll: Cell<f32>,
    tab_revealed: Cell<Option<(String, bool, u32)>>,
    /// Mods' two lists as laid out: where they start and the line between them (dp), and how
    /// many pages each has (the profile's, then the registry's). None without them.
    mod_lists: Cell<Option<shell::Lists>>,
    mod_pages: Cell<[usize; 2]>,
    /// Accounts' list as laid out: where its rows start (dp) and how many pages it has.
    account_list_top: Cell<Option<f32>>,
    account_pages: Cell<usize>,
    /// The paged list a drag began on (0: profile mods, 1: registry mods, 2: accounts) and how
    /// far it has moved sideways; None once it turned the page, so a swipe turns one.
    swipe: Option<(usize, Option<f32>)>,
    swipe_horizontal: Option<bool>,
    /// Each paged list's page dots panning: from where, to which page, since when (0: profile
    /// mods, 1: registry mods, 2: accounts).
    dots: Cell<[(f32, usize, Instant); 3]>,
    /// The motion of changes (`motion.rs`), and each moving thing's last value, the one before
    /// it and when it changed: the page shown, the rail's selected item, the profile pop-up, a
    /// question over the page, the sign-in step, signing in, Mods' profile and its mod count.
    motion: motion::Motion,
    pressed: Cell<Option<motion::Press>>,
    /// The screen's safe area, from the platform ([`Self::set_safe_insets`]).
    safe: SafeInsets,
    android_static_top: Option<f32>,
    android_dock_bottom: Option<f32>,
    keyboard_open: bool,
    /// The keyboard was put away on the search page: the card and tabs come back under the list.
    browse_keyboard_down: bool,
    /// A PC (R1, [`Self::set_desktop`]): a left sidebar and the account at the top right instead
    /// of the top bar and the dock; Play sits on Home's card.
    desktop: bool,
    /// The window's size in the last frame.
    laid: Cell<(f32, f32)>,
    /// Where Home's card put the profile picker on a PC (x, y, width with Play, height): the
    /// profile list drops down from it.
    desk_pill: Cell<Option<(f32, f32, f32, f32)>>,
    page_motion: Cell<(Route, Route, Instant)>,
    portrait_page_motion: Cell<Option<(motion::PortraitPage, motion::PortraitPage, Instant)>>,
    #[cfg(target_os = "android")]
    portrait_home_present: motion::HomePresentation,
    popup_motion: Cell<(bool, bool, Instant)>,
    account_motion: Cell<(bool, bool, Instant)>,
    dialog_motion: Cell<(bool, bool, Instant)>,
    last_dialog: RefCell<Option<ClosedDialog>>,
    step_motion: Cell<(u8, u8, Instant)>,
    shell_motion: Cell<(bool, bool, Instant)>,
    tab_motion: Cell<(u64, u64, Instant)>,
    added_motion: Cell<((u64, usize), (u64, usize), Instant)>,
    /// The last registry mod added (`(profile_id, mod_id)`), so both panes animate it.
    last_added_mod: Option<(String, String)>,
    // Mod manager state
    mods_profile_id: Option<String>,
    mods_list_page: usize,
    // Keep the phone's global search independent from each profile's catalogue query.
    phone_search_query: String,
    phone_search_filter: Option<PhoneSearchGroup>,
    mod_search_query: String,
    saved_mod_search_query: String,
    installed_search: Option<String>,
    phone_installed: Option<phone_installed_search::Search>,
    glide: phone_glide::Glide,
    phone_installed_reveal: phone_installed_search::Reveal,
    phone_imported: Option<phone_imported::State>,
    installed_search_focused: bool,
    installed_search_ime_generation: u64,
    installed_search_uses_android_ime: bool,
    installed_sort_open: bool,
    installed_sort_motion: phone_sheet_motion::State<()>,
    detail_add: Option<AddSheet>,
    add_find_ime_generation: u64,
    add_pack_search: AddPackSearch,
    #[cfg(test)]
    test_android_add_sheet: bool,
    #[cfg(test)]
    test_android_add_pages: bool,
    announcement_menu_open: bool,
    announcement_release_selected: bool,
    #[cfg(all(target_os = "android", not(feature = "offline-qa")))]
    live_announcements: live_announcements::Feed,
    announcement_sheet_bounds: Cell<Option<(f32, f32, f32, f32)>>,
    announcement_sheet_motion: phone_sheet_motion::State<()>,
    announcement_sheet_drag: Option<(Option<bool>, f32)>,
    installed_import_open: bool,
    resume_installed_import: Option<String>,
    installed_order: InstalledOrder,
    phone_detail_all: phone_detail_all::State,
    installed_enabled_only: bool,
    browsing: bool,
    mod_search_focused: bool,
    mod_details: Option<ModInfo>,
    phone_mod_details_body: RefCell<Option<mods::PhoneModDetailsBody>>,
    profile_content: ProfileContent,
    discovery: Vec<horizon_client_render::pack_browser::Browser>,
    discovery_art: pack_catalog::CatalogueArt,
    /// Whether the last poll was on Home itself: coming back to it reloads what failed.
    was_at_home: bool,
    /// A typed search left the backend's mod list narrowed to its matches.
    mods_narrowed: bool,
    profile_pack_browser: Option<horizon_client_render::pack_browser::Browser>,
    pack_counts: RefCell<Vec<((String, ProfileContent), usize)>>,
    profile_pack_files: Vec<String>,
    pack_root: Option<PathBuf>,
    pack_view: Option<(String, ProfileContent)>,
    installed_pack_actions: RefCell<Vec<installed_pack_rows::PackTarget>>,
    pack_download_profile: Option<String>,
    phone_pack_downloads: phone_pack_install::Downloads,
    background_pack_browsers: Vec<(horizon_client_render::pack_browser::Browser, Option<String>)>,
    mod_registry_page: usize,
    mods_error: Option<String>,
    // Modals: the profile to delete, its id and name.
    confirm_remove_profile: Option<(String, String)>,
    confirm_free_space: bool,
    pending_open: Option<PendingOpenPrompt>,
    /// What Settings' "Free up space" did: the bytes freed, or why not.
    freed: Option<Result<u64, String>>,
    /// The Mods tab being renamed in place: its id and the name typed so far (empty: the old
    /// name stays).
    profile_rename: Option<(String, String)>,
    /// The skin file chosen on Skins.
    skin_pick: Option<PickedSkin>,
    /// Which of the account's six skin slots is selected (0..SKIN_SLOTS).
    skin_slot: usize,
    /// Put the chosen skin on with slim arms (the player's choice; Classic at first).
    skin_slim: bool,
    /// The player flipped the Classic/Slim switch on the selected slot.
    skin_slim_edited: bool,
    /// The last skin upload failed, so Save stays on to retry it.
    skin_retry: bool,
    /// How the Skins page's figure is turned (about its height) and tilted, in radians.
    skin_yaw: f32,
    skin_pitch: f32,
    /// Why the chosen file can't be a skin, or no picker opened.
    skin_error: Option<String>,
    /// Putting `skin_pick` on was started and hasn't finished.
    skin_uploading: bool,
    /// Desktop-only picker ticket. A cleared owner consumes a late native response without writing.
    desktop_skin_picker: Option<(Option<Account>, usize, bool)>,
    /// A failed model-only save retries this operation, never equips an unworn preview.
    desktop_model_retry: bool,
    /// The game log's lines shown from this level up: 0 all, 1 warnings, 2 errors.
    log_level: u8,
    /// The last tap copied the game log.
    log_copied: bool,
    log_open: bool,
    log_search_open: bool,
    log_search_focused: bool,
    log_query: String,
    /// The game's arguments are being typed on Settings: what so far, and why the last was
    /// turned down.
    settings_filter: String,
    settings_filter_focused: bool,
    game_args_focused: bool,
    game_args_draft: String,
    game_args_error: Option<String>,
    /// Settings' Diagnostics export is running on a host worker.
    diagnostics_exporting: bool,
    /// What Settings' last Diagnostics export did: the shared ZIP's file name, or why not.
    diagnostics: Option<Result<String, String>>,
    /// Play is warming the selected profile's wasm mod cache before handing off to the game.
    compiling_mods: bool,
    /// Settings' active sub-tab (`Launcher`, `Game`, or `Files`).
    pub(super) settings_tab: SettingsTab,
    phone_settings: settings::PhoneSettings,
    /// Settings -> Game error message, if saving failed.
    pub(super) game_options_error: Option<String>,
    /// Settings -> Files import/export worker status.
    pub(super) file_busy: bool,
    // None = only waiting for the picker; Some(None) = actually exporting a world.
    file_work: Option<Option<ImportKind>>,
    pub(super) file_status: Option<Result<String, String>>,
    /// Index into `backend.profile_worlds` for Export World.
    pub(super) export_world_idx: usize,
}

#[cfg(not(any(test, all(target_os = "android", feature = "offline-qa"))))]
fn default_prefs_dir() -> Option<PathBuf> {
    std::env::var_os("HORIZON_HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
}

#[cfg(any(test, all(target_os = "android", feature = "offline-qa")))]
fn default_prefs_dir() -> Option<PathBuf> {
    None
}

impl MobileLauncher {
    pub fn new(backend: Box<dyn Backend>) -> Self {
        let prefs_dir = default_prefs_dir();
        if let Some(dir) = &prefs_dir {
            ui_theme::load_pixel_font_pref(dir);
        }
        let animations = prefs_dir
            .as_deref()
            .and_then(|dir| ui_theme::preference(dir, ANIMATIONS_KEY))
            // Until the player chooses here, the phone's "Remove animations" decides.
            .map_or_else(|| std::env::var_os("MERIDIAN_REDUCE_MOTION").is_none(), |value| value != "off");
        let recent = backend.recently_played();
        Self {
            backend,
            prefs_dir: prefs_dir.clone(),
            theme: prefs_dir
                .as_deref()
                .and_then(|dir| ui_theme::preference(dir, THEME_KEY))
                .and_then(|name| palette::THEMES.iter().position(|t| t.0 == name))
                .unwrap_or(palette::DEFAULT_THEME),
            previous_page: Route::Home,
            account_origin: Route::Home,
            phone_accounts: phone_account::State::default(),
            phone_accounts_bounds: Cell::new(None),
            phone_accounts_add_origin: None,
            phone_updates: phone_updates::State::new(prefs_dir.as_deref()),
            phone_appearance_motion: Default::default(),
            #[cfg(test)]
            test_android_account_drawer: false,
            route: Route::Home,
            profile_popup_open: false,
            artwork: artwork::Library::default(),
            icon_editor: None,
            language_popup_open: false,
            language_scroll: 0,
            language_fraction: 0.0,
            language_step: Cell::new(36.0),
            install_modal_open: false,
            first_download: None,
            health_modal_open: false,
            phone_settings_sheet: Default::default(),
            updates: UpdateChecker::default(),
            #[cfg(windows)]
            desktop_update: updates::DesktopUpdate::default(),
            updates_open: false,
            cape_modal_open: false,
            cape_page: 0,
            last_capes: CapeState::Idle,
            pack_font_ready: Cell::new(false),
            adding_account: false,
            accounts_before_add: 0,
            phone_add_pending: None,
            phone_add_failed: false,
            auth_form: None,
            auth_scroll: Cell::new(0.0),
            auth_scroll_max: Cell::new(0.0),
            auth_view: Cell::new(None),
            sign_in_provider: SignInProvider::Microsoft,
            offline_name: String::new(),
            offline_error: None,
            ely_field: ElyField::Username,
            ely_username: String::new(),
            ely_password: String::new(),
            ely_otp: String::new(),
            ely_error: None,
            status_note: None,
            kept_note: None,
            phone_note: RefCell::new(None),
            code_copied: false,
            auth_code_hint: None,
            library: desktop::LibraryView { recent, ..Default::default() },
            phone_mod_targets: RefCell::new(Vec::new()),
            phone_profiles_mode: phone_profiles::ViewMode::default(),
            #[cfg(test)]
            test_android_profiles_views: false,
            phone_profile_create: None,
            phone_profile_create_ticket: 0,
            phone_detail_name: phone_detail::NameState::default(),
            phone_profile_sheet_motion: Default::default(),
            retained_phone_profile_sheet: RefCell::new(None),
            #[cfg(test)]
            test_android_profile_create: false,
            #[cfg(test)]
            test_offline_qa_profile_create: false,
            profile_detail: false,
            detail_from_list: false,
            player_origin: None,
            mobile_panel_hidden: false,
            phone_shelves: Default::default(),
            shelf_drag: None,
            phone_news: phone_news_pages::Carousel::default(),
            legacy_mods: false,
            running_since: None,
            playing: None,
            held_by_game: None,
            play_when_ready: None,
            stop_pending: false,
            stop_sent: false,
            desktop_feed: false,
            sign_in_asked: false,
            history: Vec::new(),
            history_pos: 0,
            feed_filter: None,
            home_tint: Cell::new((0, 0, motion::long_ago())),
            feed_motion: Cell::new(((false, None), (false, None), motion::long_ago())),
            catalog_open: false,
            feed_scroll: Cell::new(0.0),
            feed_limit: Cell::new(0.0),
            phone_profile_search: None,
            #[cfg(any(test, all(target_os = "android", feature = "offline-qa")))]
            phone_profile_search_ticket: 0,
            #[cfg(test)]
            test_android_profile_search: false,
            profile_scroll: 0,
            profile_fraction: 0.0,
            profile_step: Cell::new(34.0),
            account_page: 0,
            log_scroll: 0.0,
            log_scroll_max: Cell::new(0.0),
            settings_scroll: 0.0,
            settings_scroll_max: Cell::new(0.0),
            login_settings_picker: None,
            login_settings_return_scroll: 0.0,
            skin_drag_bounds: Cell::new(None),
            skin_drag: true,
            wardrobe_open: false,
            phone_skin: Default::default(),
            panel_model: Cell::new(None),
            panel_drag: false,
            play_with_last_appearance: false,
            cape_strip_bounds: Cell::new(None),
            inline_capes: RefCell::new(None),
            cape_scroll: Cell::new(0.0),
            cape_grid_bounds: Cell::new(None),
            cape_grid_scroll: Cell::new(0.0),
            cape_drag: false,
            scroll_max: Cell::new(0),
            tab_scroll: Cell::new(0.0),
            tab_revealed: Cell::new(None),
            mod_lists: Cell::new(None),
            mod_pages: Cell::new([1, 1]),
            account_list_top: Cell::new(None),
            account_pages: Cell::new(1),
            swipe: None,
            swipe_horizontal: None,
            dots: Cell::new([(0.0, 0, motion::long_ago()); 3]),
            motion: motion::Motion::new(animations),
            pressed: Cell::new(None),
            safe: SafeInsets::default(),
            android_static_top: None,
            android_dock_bottom: None,
            keyboard_open: false,
            browse_keyboard_down: false,
            desktop: false,
            laid: Cell::default(),
            desk_pill: Cell::new(None),
            page_motion: Cell::new((Route::Home, Route::Home, motion::long_ago())),
            portrait_page_motion: Cell::new(None),
            #[cfg(target_os = "android")]
            portrait_home_present: motion::HomePresentation::default(),
            popup_motion: Cell::new((false, false, motion::long_ago())),
            account_motion: Cell::new((false, false, motion::long_ago())),
            dialog_motion: Cell::new((false, false, motion::long_ago())),
            last_dialog: RefCell::new(None),
            step_motion: Cell::new((0, 0, motion::long_ago())),
            shell_motion: Cell::new((false, false, motion::long_ago())),
            tab_motion: Cell::new((0, 0, motion::long_ago())),
            added_motion: Cell::new(((0, 0), (0, 0), motion::long_ago())),
            last_added_mod: None,
            mods_profile_id: None,
            mods_list_page: 0,
            phone_search_query: String::new(),
            phone_search_filter: None,
            mod_search_query: String::new(),
            saved_mod_search_query: String::new(),
            installed_search: None,
            phone_installed: None,
            glide: Default::default(),
            phone_installed_reveal: phone_installed_search::Reveal::default(),
            phone_imported: None,
            installed_search_focused: false,
            installed_search_ime_generation: 0,
            installed_search_uses_android_ime: false,
            installed_sort_open: false,
            installed_sort_motion: Default::default(),
            detail_add: None,
            add_find_ime_generation: 0,
            add_pack_search: AddPackSearch::default(),
            #[cfg(test)]
            test_android_add_sheet: false,
            #[cfg(test)]
            test_android_add_pages: false,
            announcement_menu_open: false,
            announcement_release_selected: false,
            #[cfg(all(target_os = "android", not(feature = "offline-qa")))]
            live_announcements: Default::default(),
            announcement_sheet_bounds: Cell::new(None),
            announcement_sheet_motion: Default::default(),
            announcement_sheet_drag: None,
            installed_import_open: false,
            resume_installed_import: None,
            installed_order: InstalledOrder::Profile,
            phone_detail_all: phone_detail_all::State::default(),
            installed_enabled_only: false,
            browsing: false,
            mod_search_focused: false,
            mod_details: None,
            phone_mod_details_body: RefCell::new(None),
            profile_content: ProfileContent::Packs,
            discovery: Vec::new(),
            discovery_art: Default::default(),
            was_at_home: false,
            mods_narrowed: false,
            profile_pack_browser: None,
            pack_counts: RefCell::new(Vec::new()),
            profile_pack_files: Vec::new(),
            pack_root: prefs_dir.clone(),
            pack_view: None,
            installed_pack_actions: RefCell::new(Vec::new()),
            pack_download_profile: None,
            phone_pack_downloads: phone_pack_install::Downloads::default(),
            background_pack_browsers: Vec::new(),
            mod_registry_page: 0,
            mods_error: None,
            confirm_remove_profile: None,
            confirm_free_space: false,
            pending_open: None,
            freed: None,
            profile_rename: None,
            skin_pick: None,
            skin_slot: 0,
            skin_slim: false,
            skin_slim_edited: false,
            skin_retry: false,
            skin_yaw: 0.5,
            skin_pitch: 0.2,
            skin_error: None,
            skin_uploading: false,
            desktop_skin_picker: None,
            desktop_model_retry: false,
            log_level: 0,
            log_copied: false,
            log_open: false,
            log_search_open: false,
            log_search_focused: false,
            log_query: String::new(),
            settings_filter: String::new(),
            settings_filter_focused: false,
            game_args_focused: false,
            game_args_draft: String::new(),
            game_args_error: None,
            diagnostics_exporting: false,
            diagnostics: None,
            compiling_mods: false,
            settings_tab: SettingsTab::Launcher,
            phone_settings: settings::PhoneSettings::default(),
            game_options_error: None,
            file_busy: false,
            file_work: None,
            file_status: None,
            export_world_idx: 0,
        }
    }

    /// Keeps the game's arguments typed on Settings, and stops typing them; why not, if they
    /// can't be kept.
    fn save_game_args(&mut self) {
        self.game_args_focused = false;
        self.game_args_error = self.backend.set_game_args(&self.game_args_draft).err();
    }

    /// Selects the active account's worn skin slot (or slot 1) and matches the arms switch to it.
    fn sync_skin_account(&mut self) {
        if self.desktop {
            if let Some((owner, _, _)) = &mut self.desktop_skin_picker { *owner = None; }
            self.desktop_model_retry = false;
        }
        if !self.desktop {
            self.phone_skin = Default::default();
            self.wardrobe_open = false;
            self.cape_modal_open = false;
            self.reset_preview_view();
        }
        self.cape_scroll.set(0.0);
        self.skin_pick = None;
        self.skin_error = None;
        self.skin_retry = false;
        self.skin_slim_edited = false;
        let slots = self
            .backend
            .account()
            .map(|a| self.backend.skin_slots(&a))
            .unwrap_or_default();
        let idx = slots
            .iter()
            .position(|s| s.as_ref().is_some_and(|s| s.worn))
            .unwrap_or(0);
        self.skin_slot = idx;
        self.skin_slim = slots[idx]
            .as_ref()
            .map(|s| s.slim)
            .or_else(|| {
                self.backend
                    .account()
                    .and_then(|a| self.backend.player_skin(&a).map(|(_, slim)| slim))
            })
            .unwrap_or(false);
    }

    /// Record the account, slot and arm choice before opening an asynchronous native picker.
    /// No selection is changed until a valid PNG comes back.
    fn desktop_pick_skin(&mut self, slot: usize) -> Option<Action> {
        if self.skin_uploading || self.desktop_skin_picker.is_some() { return None; }
        let owner = self.backend.account().filter(|a| matches!(a, Account::Microsoft { .. } | Account::Offline { .. }))?;
        self.desktop_skin_picker = Some((Some(owner), slot, self.skin_slim));
        if !self.skin_retry { self.skin_error = None; }
        Some(Action::PickSkin)
    }

    fn desktop_accept_skin(&mut self, slot: usize, slim: bool, pick: PickedSkin) {
        let png = pick.png.clone();
        self.skin_slot = slot;
        if self.route == Route::Skins && !self.wardrobe_open && !self.library.profile_overview {
            self.library.studio_skin_anchor = slot;
        }
        self.skin_pick = Some(pick);
        self.auto_save_skin(slot, png, slim);
    }

    /// Keep a chosen skin's local model without equipping a different preview.
    fn desktop_save_model(&mut self, slim: bool) {
        let Some(owner) = self.backend.account() else { return };
        let slot = self.skin_slot.min(SKIN_SLOTS - 1);
        self.skin_slim = slim;
        self.skin_slim_edited = true;
        self.skin_error = self.backend.set_saved_skin_model(&owner, slot, slim).err();
        self.desktop_model_retry = self.skin_error.is_some();
        self.skin_retry = self.desktop_model_retry;
        if self.desktop_model_retry {
            self.wardrobe_open = true;
        } else {
            self.skin_slim_edited = false;
            self.play_with_last_appearance = false;
        }
    }

    /// Saves and equips the local slot selection.
    fn auto_save_skin(&mut self, slot_idx: usize, png: Vec<u8>, slim: bool) {
        self.play_with_last_appearance = false;
        self.skin_slim = slim;
        self.skin_slim_edited = false;
        self.skin_retry = false;
        self.skin_error = None;
        if self.desktop { self.desktop_model_retry = false; }
        self.backend.save_skin_slot(slot_idx, png, slim);
        self.skin_uploading = true;
    }

    /// Once a frame: takes the skin file the platform's picker handed over.
    /// Whether anything changed.
    pub fn poll(&mut self) -> bool {
        let glided = self.step_glide(Instant::now());
        if self.icon_editor.is_none() && let Some(form) = self.library.form.take() {
            self.library.menu = Some(form);
        }
        let prep_finished = if let Some(job) = &mut self.first_download {
            match self.backend.setup() {
                Setup::Running(p) => {
                    job.observe_progress(&p, self.backend.setup_download(), std::time::Instant::now());
                    false
                }
                Setup::Ready | Setup::Needed => true,
                Setup::Failed { .. } => false,
            }
        } else { false };
        if prep_finished { self.first_download = None; }
        let mut changed = false;
        if self.desktop && let Some(result) = self.backend.take_desktop_skin_picker_result() {
            // A native picker belongs to the account and slot that opened it. Its result
            // is separate from drag/drop, so even cancellation or a late callback is safe.
            let pending = self.desktop_skin_picker.take();
            if let Some((Some(owner), slot, slim)) = pending
                && self.backend.account().as_ref() == Some(&owner)
                && self.showing_skins() && !self.skin_uploading
            {
                match result {
                    Ok(Some(pick)) => self.desktop_accept_skin(slot, slim, pick),
                    Ok(None) => {},
                    Err(why) => self.skin_error = Some(why),
                }
            }
            changed = true;
        }
        match self.backend.take_picked_skin() {
            Some(result) if !self.desktop => {
                self.phone_picked_skin(result);
                changed = true;
            }
            Some(Ok(pick)) => {
                // An explicit file drop belongs to the visible Skins editor, not a native
                // picker request. Never change the account through an outstanding dialog.
                if self.desktop_skin_picker.is_none() && self.showing_skins() && !self.skin_uploading {
                    self.desktop_accept_skin(self.skin_slot.min(SKIN_SLOTS - 1), self.skin_slim, pick);
                }
                changed = true;
            }
            Some(Err(why)) => {
                if self.desktop_skin_picker.is_none() && self.showing_skins() {
                    self.skin_error = Some(why);
                }
                changed = true;
            }
            None => {},
        }
        // The PC's card has its code ready for the phone's camera: asked for once, each time it opens.
        if self.desktop && self.prefs_dir.is_some() {
            let open = self.auth_form.is_none() && self.is_onboarding(&self.backend.accounts());
            if open && !self.sign_in_asked {
                self.handle_button(ButtonId::SignInMicrosoft);
                changed = true;
            }
            self.sign_in_asked = open;
        }
        if (self.code_copied || self.auth_code_hint.is_some())
            && !matches!(self.visible_sign_in(), SignIn::Code { .. }) {
            self.code_copied = false;
            self.auth_code_hint = None;
            changed = true;
        }
        let pending = self.phone_add_pending;
        self.finish_phone_account_add();
        changed |= pending != self.phone_add_pending || prep_finished;
        if !self.desktop && self.phone_skin_owner_changed() {
            self.sync_skin_account();
            changed = true;
        }
        if self.skin_uploading && self.backend.skin_upload() != SkinUpload::Uploading {
            self.skin_uploading = false;
            changed = true;
            // Put on: the account's own head shows it now.
            if !self.desktop {
                self.complete_phone_skin();
            } else if self.backend.skin_upload() == SkinUpload::Done {
                self.skin_pick = None;
                self.skin_retry = false;
            } else {
                // The slot write can succeed before the appearance record write fails.
                // Keep the exact chosen PNG/model until Retry finishes both.
                self.skin_error = match self.backend.skin_upload() {
                    SkinUpload::Failed(why) => Some(why),
                    _ => Some(tr("Skin model could not be saved.").to_owned()),
                };
                self.skin_slim_edited = true;
                self.skin_retry = true;
                self.wardrobe_open = true;
            }
        }
        // Only on Skins: the slots are read from disk once, then copied out on every call.
        if self.showing_skins()
            && !self.skin_slim_edited
            && self.skin_pick.is_none()
            && let Some(account) = self.backend.account()
            && let Some(slot) =
                &self.backend.skin_slots(&account)[self.skin_slot.min(SKIN_SLOTS - 1)]
            && self.skin_slim != slot.slim
        {
            self.skin_slim = slot.slim;
            changed = true;
        }
        if self.desktop || self.route == Route::Skins {
            let mut capes = self.backend.capes();
            // The remembered account can finish restoring after Skins first opens.
            if capes == CapeState::Idle
                && matches!(
                    self.backend.sign_in(),
                    SignIn::Done(Account::Microsoft { .. })
                )
            {
                self.backend.load_capes();
                capes = self.backend.capes();
            }
            if self.last_capes != capes {
                self.last_capes = capes;
                changed = true;
            }
        }
        #[cfg(windows)]
        if self.desktop {
            changed |= self.desktop_update.poll(&self.updates);
        }
        changed |= self.poll_icon();
        // Between frames, so a tap never lands on a list the screen hasn't drawn.
        changed |= self.backend.poll_mod_search();
        let discovering = (!self.desktop || self.desktop_feed) && self.route == Route::Home
            || self.browsing && self.route == Route::Mods;
        // The mods search follows the game of the profile being given mods.
        if self.backend.offered_games().len() > 1 {
            let game = self.content_game();
            self.backend.set_search_game(&game);
            if self.discovery.iter().any(|b| b.game() != game) {
                self.discovery.clear();
            }
        }
        let at_home = discovering && !self.profile_detail && self.route == Route::Home;
        if at_home && !self.was_at_home {
            self.reload_home_lists();
        }
        self.was_at_home = at_home;
        if (discovering || self.profile_detail)
            && self.pack_root.is_some()
            && self.backend.account().is_some()
            && !self.adding_account
            && matches!(self.backend.mod_search(), ModSearch::Idle)
        {
            self.backend.search_mods("");
        }
        if discovering
            && self.discovery.is_empty()
            && self.pack_root.is_some()
            && self.backend.account().is_some()
            && !self.adding_account
        {
            use horizon_client_render::pack_browser::{Browser, ProjectType};
            let game = self.content_game();
            for project in [ProjectType::ResourcePack, ProjectType::Shader] {
                let mut browser = Browser::for_launcher_project(project).for_game(&game);
                browser.search();
                self.discovery.push(browser);
            }
        }
        for browser in &mut self.discovery {
            while browser.poll().is_some() {
                changed = true;
            }
        }
        #[cfg(all(target_os = "android", not(feature = "offline-qa")))]
        if !self.desktop && self.route == Route::Home && !self.profile_detail
            && self.running_since.is_none() && !self.announcement_menu_open
            && self.backend.account().is_some() && !self.adding_account
        {
            changed |= self.live_announcements.poll();
        }
        changed |= self.discovery_art.poll();
        changed |= self.poll_pack_catalog();
        changed |= self.phone_detail_all.installed_display.get_mut().poll();
        changed |= self.poll_phone_pack_download();
        changed |= if self.desktop { self.poll_add_panel() } else { self.poll_detail_add_search() };
        changed |= self.poll_phone_create_grip();
        changed |= self.poll_phone_cape_grip();
        changed |= self.expire_phone_note(Instant::now());
        changed || glided
    }

    /// The Home lists after the connection is back or a search narrowed them: loads again what
    /// didn't reach its provider and shows the whole mod catalogue.
    pub fn reload_home_lists(&mut self) {
        if self.route != Route::Home {
            return;
        }
        if std::mem::take(&mut self.mods_narrowed)
            || matches!(self.backend.mod_search(), ModSearch::Failed(_))
            || self.backend.mod_search_stale()
        {
            self.backend.search_mods("");
        }
        for browser in &mut self.discovery {
            if browser.unreached() {
                browser.search();
            }
        }
    }

    /// Whether the screen changes without input: an install, a sign-in, a skin upload, a
    /// diagnostics export or a language download under way. The host draws ten frames a second
    /// then, and one otherwise.
    pub fn moving(&self) -> bool {
        self.live_announcement_busy()
            || self.add_pack_search.busy()
            || self.discovery_art.busy()
            || self.phone_detail_all.installed_display.borrow().busy()
            || self.discovery.iter().any(|b| b.busy)
            || matches!(self.backend.mod_search(), ModSearch::Searching)
            || self.profile_pack_browser.as_ref().is_some_and(|b| b.busy)
            || !self.background_pack_browsers.is_empty()
            || self.phone_pack_downloads.busy()
            || matches!(self.backend.setup(), Setup::Running(_))
            || matches!(
                self.backend.sign_in(),
                SignIn::Starting | SignIn::Code { .. }
            )
            || self.skin_uploading
            || self.desktop_skin_picker.is_some()
            || ((self.desktop || self.route == Route::Skins)
                && (matches!(self.backend.capes(), CapeState::Loading)
                    || self.backend.cape_art_pending()))
            || self.diagnostics_exporting
            || (self.updates_open && self.updates.state() == UpdateState::Checking)
            || self.file_busy
            || matches!(
                self.backend.language_download(),
                LanguageDownload::Downloading(_)
            )
            || self
                .backend
                .profiles()
                .iter()
                .any(|p| matches!(p.state, ProfileState::Installing(_)))
    }

    /// Records how the host's diagnostics export ended: the shared ZIP's file name, or why not.
    pub fn diagnostics_saved(&mut self, result: Result<String, String>) {
        self.diagnostics_exporting = false;
        self.diagnostics = Some(result);
    }

    /// Only the host that actually started a worker can claim the operation is underway.
    pub fn file_transfer_started(&mut self, import: Option<ImportKind>) {
        if self.file_busy { self.file_work = Some(import); }
    }

    /// Records how a Settings -> Files import or world export ended (or `None` if cancelled).
    pub fn file_transfer_finished(&mut self, result: Option<Result<String, String>>) {
        self.file_busy = false;
        self.file_work = None;
        let resume = self.resume_installed_import.take();
        if result.is_none()
            && self.route == Route::Home
            && self.profile_content == ProfileContent::Imported
            && (self.profile_detail || self.desktop && !self.desktop_feed)
            && resume.as_deref().is_some_and(|id| id == self.backend.selected_profile())
        {
            self.installed_import_open = true;
        }
        if let Some(result) = result {
            // Settings' Files page shows it in its list. Elsewhere an upright phone has the message
            // bar: a shared link or a file opened from another app can end on any page.
            let settings = &self.phone_settings;
            let files_page = self.route == Route::Settings && self.settings_tab == SettingsTab::Files
                && settings.section && settings.account_page.is_none();
            if settings.portrait.get() && !files_page {
                self.status_note = Some(result.unwrap_or_else(|error| error));
            } else {
                self.file_status = Some(result);
            }
        }
        self.refresh_imported();
    }

    /// Refreshes backend profile state after a local `.hmod` import finishes.
    pub fn local_mod_imported(&mut self, profile: &str, mod_id: &str) {
        self.last_added_mod = Some((profile.to_owned(), mod_id.to_owned()));
    }

    /// Presents a confirmation dialog for an incoming file opened via Android `VIEW`/`SEND`.
    pub fn set_pending_open(&mut self, prompt: PendingOpenPrompt) {
        if self.phone_imported.take().is_some() { self.installed_import_open = false; }
        if self.phone_installed_actions_open() { self.library.menu = None; }
        self.phone_profile_create = None;
        self.phone_accounts.clear();
        self.phone_updates.close();
        self.phone_settings_sheet.reset();
        self.leave_phone_profile_search();
        self.pending_open = Some(prompt);
    }

    /// Clears any active incoming-file confirmation dialog.
    pub fn clear_pending_open(&mut self) {
        self.pending_open = None;
    }

    /// Whether the incoming-file confirmation dialog is currently displayed.
    pub fn has_pending_open(&self) -> bool {
        self.pending_open.is_some()
    }

    /// Whether the launcher needs the prepared pack's font sheets (Unifont / pixel bitmap):
    /// when the Pixel font is on, the Language picker is open (to display all 87 native scripts),
    /// or the chosen language uses glyphs outside the bundled Geist faces.
    pub fn needs_full_atlas(&self) -> bool {
        ui_theme::pixel_font()
            || (!ui_theme::system_launcher_text() && (self.language_popup_open
                || self.phone_settings_sheet.frame().is_some_and(|f| f.kind == phone_settings_sheet::Kind::Language)
                || !self.backend.language().bundled_font_supported()))
    }

    fn sync_language(&self) {
        let lang = self.backend.language();
        if i18n::is_loaded(lang) && (ui_theme::system_launcher_text() || lang.bundled_font_supported() || self.pack_font_ready.get()) {
            i18n::set(lang);
        } else {
            i18n::set(Language::English);
        }
    }

    /// Play stopped on the game's arguments: Settings shows why, under them.
    pub fn game_args_refused(&mut self, why: impl Into<String>) {
        self.profile_popup_open = false;
        self.previous_page = Route::Home;
        self.route = Route::Settings;
        if self.android_add_sheet_enabled() && self.phone_settings.portrait.get() {
            self.phone_settings.reset();
            self.phone_settings.enter_section(0.0);
            self.settings_tab = SettingsTab::Launcher;
            self.settings_filter.clear();
            self.settings_filter_focused = false;
            self.settings_scroll = 0.0;
        }
        self.game_args_error = Some(why.into());
    }

    /// An Android frame was actually presented, not merely painted into a batch.
    #[cfg(target_os = "android")]
    pub fn android_launcher_frame_presented(&self) {
        self.portrait_home_present.presented(
            &self.motion, &self.portrait_page_motion, Instant::now(),
        );
    }

    /// Whether something on screen moves by itself (page dots panning): the host draws every
    /// frame until it stops.
    pub fn animating(&self) -> bool {
        let dots = self.dots.get();
        #[cfg(target_os = "android")]
        if self.motion.on.get() && self.portrait_home_present.waiting(Instant::now()) {
            return true;
        }
        self.motion.running()
            // The first and final library frames must be drawn even before
            // Motion::ease starts its timer or after that timer expires. Layout
            // clears width_slide as it settles; reduced motion also snaps there.
            || (self.desktop && self.library.width_slide.get().is_some())
            || self.gliding()
            || (self.motion.on.get() && self.phone_news.animating(Instant::now()))
            || self.phone_skin_slot_slide().is_some()
            || self.phone_cape_grip_settling()
            || self.detail_add.as_ref().is_some_and(|page| page.entry_animating(Instant::now(), self.motion.on.get()))
            || self.phone_installed_reveal_animating()
            || self.phone_profile_create.as_ref().is_some_and(|flow| {
                flow.grip_settling() || flow.animating(Instant::now(), self.motion.on.get())
            })
            || self.phone_installed_alpha() < 1.0
            || self.phone_accounts.animating(Instant::now(), self.motion.on.get())
            || self.phone_settings_sheet.animating(Instant::now(), self.motion.on.get())
            || self.installed_sort_motion.animating(Instant::now(), self.motion.on.get())
            || self.phone_appearance_motion.animating(Instant::now(), self.motion.on.get())
            || self.phone_profile_sheet_motion.animating(Instant::now(), self.motion.on.get())
            || self.announcement_sheet_motion.animating(Instant::now(), self.motion.on.get())
            || self.phone_updates.animating(Instant::now(), self.motion.on.get())
            || self.first_download.as_ref()
                .is_some_and(|job| job.animating(Instant::now(), self.motion.on.get()))
            || dots
                .iter()
                .any(|&(_, _, since)| since.elapsed().as_secs_f32() < mods::DOTS_SECS)
    }

    /// Where list `list`'s page dots are: at `page`, or panning there, eased, after it turned.
    fn dots_at(&self, list: usize, page: usize) -> f32 {
        let at = |(from, to, since): (f32, usize, Instant)| {
            let t = since.elapsed().as_secs_f32() / mods::DOTS_SECS;
            let eased = 1.0 - (1.0 - t.min(1.0)).powi(3);
            from + (to as f32 - from) * eased
        };
        let mut dots = self.dots.get();
        if dots[list].1 != page {
            dots[list] = (at(dots[list]), page, Instant::now());
            self.dots.set(dots);
        }
        at(dots[list])
    }

    /// The platform has no file picker to open.
    pub fn no_file_picker(&mut self) {
        self.sync_language();
        self.clear_phone_picker();
        self.desktop_skin_picker = None;
        self.skin_error = Some(tr("This device has no file picker.").into());
    }

    /// Bind launcher UI preferences (`horizon.txt`) to an explicit folder and load them immediately.
    pub fn with_prefs_dir(mut self, dir: PathBuf) -> Self {
        ui_theme::load_pixel_font_pref(&dir);
        self.phone_updates = phone_updates::State::new(Some(&dir));
        self.prefs_dir = Some(dir);
        self
    }

    /// A drag, `delta_x`/`delta_y` UI pixels (positive: the finger moved right/down, toward
    /// earlier rows): it scrolls the profile dropdown while that is open, else Mods' profile
    /// tabs sideways, Settings' rows or Home's game log.
    pub fn scroll(&mut self, delta_x: f32, delta_y: f32) {
        if self.desktop && self.install_modal_open && matches!(self.backend.setup(), Setup::Running(_) | Setup::Failed { .. })
            && !self.log_open && self.library.menu.is_none() && !self.wardrobe_open && !self.cape_modal_open {
            self.library.preparation_scroll.set((self.library.preparation_scroll.get() - delta_y)
                .clamp(0.0, self.library.preparation_limit.get()));
            return;
        }
        if self.install_modal_open && self.phone_first_download_active() {
            if let Some(job) = self.first_download.as_mut() && delta_y.abs() > delta_x.abs() {
                job.scroll(delta_y, Instant::now());
            }
            return;
        }
        let now = Instant::now();
        let animate = self.motion.on.get();
        if self.announcement_sheet_motion.closing(now, animate)
            || self.phone_profile_sheet_motion.closing(now, animate)
            || self.phone_appearance_motion.closing(now, animate)
            || self.installed_sort_motion.closing(now, animate)
            || self.phone_updates.closing(now, animate) {
            return;
        }
        if self.phone_cover_open() { return; }
        if let Some(state) = &self.phone_imported {
            if !self.installed_import_open { state.scroll(delta_y); }
            return;
        }
        if let Some(flow) = &mut self.phone_profile_create {
            flow.track_grip(delta_x, delta_y);
            return;
        }
        if self.announcement_menu_open {
            if let Some((axis, distance)) = &mut self.announcement_sheet_drag {
                if (delta_x != 0.0 || delta_y != 0.0)
                    && *axis.get_or_insert(delta_y.abs() > delta_x.abs())
                {
                    *distance = (*distance + delta_y).max(0.0);
                    if *distance >= 48.0 {
                        self.announcement_menu_open = false;
                        self.announcement_sheet_drag = None;
                    }
                }
            }
            return;
        }
        if self.track_phone_cape_grip(delta_x, delta_y) { return; }
        if self.phone_accounts_block_input() {
            self.phone_accounts.drag(delta_x, delta_y, SWIPE);
            return;
        }
        if self.phone_updates.is_open() {
            self.phone_updates.drag(delta_x, delta_y);
            return;
        }
        if let Some(frame) = self.phone_settings_sheet.frame() {
            let limit = self.phone_settings_sheet_scroll_limit(frame);
            let (dismiss, own_scroll) = self.phone_settings_sheet.drag(delta_x, delta_y, limit);
            if dismiss { self.close_phone_settings_sheet(frame.kind); }
            if own_scroll { self.scroll_sheet_rows(frame.kind, delta_y); }
            return;
        }
        if let Some(DesktopMenu::PhoneInstalled(sheet)) = &mut self.library.menu {
            if sheet.drag(delta_x, delta_y) { self.library.menu = None; }
            return;
        }
        if let Some(DesktopMenu::PhoneDetail(sheet)) = &mut self.library.menu {
            if sheet.drag(delta_x, delta_y) { self.library.menu = None; }
            return;
        }
        if let Some(sheet) = &mut self.detail_add {
            sheet.scroll(delta_y);
            return;
        }
        if self.announcement_menu_open || self.library.menu.is_some() || self.installed_sort_open || self.installed_import_open {
            return;
        }
        // The log belongs to the overlay, not to its originating route.
        if self.log_open {
            self.scroll_game_log(delta_y);
            return;
        }
        if self.mod_details.is_none() && !self.install_modal_open && self.pull_phone_installed(delta_x, delta_y) {
            return;
        }
        if self.mod_details.is_none() && !self.install_modal_open && self.scroll_phone_installed(delta_y) {
            return;
        }
        if self.panel_drag && (!self.cape_modal_open || !self.desktop) {
            self.skin_yaw += delta_x * 0.018;
            self.skin_pitch = (self.skin_pitch + delta_y * 0.01).clamp(-0.6, 0.6);
            return;
        }
        if self.wardrobe_open {
            if self.cape_drag {
                if let Some((_, max)) = self.cape_grid_bounds.get() {
                    if !*self.swipe_horizontal.get_or_insert(delta_x.abs() > delta_y.abs()) {
                        self.cape_grid_scroll.set((self.cape_grid_scroll.get() - delta_y).clamp(0.0, max));
                    }
                } else if let Some((_, max)) = self.cape_strip_bounds.get() {
                    self.cape_scroll.set((self.cape_scroll.get() - delta_x).clamp(0.0, max));
                }
            }
            return;
        }
        if let Some(which) = self.library.thumb {
            self.drag_scroll_bar(which, delta_y);
            return;
        }
        if let Some((edge, x)) = self.library.drag
            && let Some(layout) = self.library.layout.get()
        {
            let x = x + delta_x;
            self.library.drag = Some((edge, x));
            let width = layout.dragged(edge, x);
            if width.is_some() {
                self.library.widths[edge] = width;
            }
            self.show_panel(edge, width.is_some());
            return;
        }
        if self.auth_form.is_some()
            && self.route != Route::Settings
            && self.is_onboarding(&self.backend.accounts())
            && !matches!(
                self.visible_sign_in(),
                SignIn::Starting | SignIn::Code { .. } | SignIn::Failed(_)
            )
        {
            let max = self.auth_scroll_max.get();
            self.auth_scroll
                .set((self.auth_scroll.get() - delta_y).clamp(0.0, max));
            return;
        }
        if (self.route == Route::Mods && self.browsing || self.profiles_page())
            && !self.log_open
            && !self.profile_popup_open
            && !self.updates_open
        {
            self.feed_scroll
                .set((self.feed_scroll.get() - delta_y).clamp(0.0, self.feed_limit.get()));
            return;
        }
        match (self.profile_popup_open, self.route) {
            _ if self.confirm_free_space
                || self.confirm_remove_profile.is_some()
                || self.health_modal_open
                || self.updates_open
                || self.cape_modal_open
                || self.mod_details.is_some()
                || self.icon_editor.is_some()
                || (self.install_modal_open
                    && matches!(
                        self.backend.setup(),
                        Setup::Running(_) | Setup::Failed { .. }
                    )) =>
            {
                return;
            }
            _ if self.language_popup_open => {
                self.scroll_language_picker(delta_y);
                return;
            }
            (true, _) => {
                let at = (self.profile_scroll as f32 + self.profile_fraction
                    - delta_y / self.profile_step.get())
                .clamp(0.0, self.scroll_max.get() as f32);
                self.profile_scroll = at.floor() as usize;
                self.profile_fraction = at.fract();
                return;
            }
            (false, Route::Skins) if self.desktop && !self.log_open && (self.library.profile_overview || !self.skin_drag) => {
                self.feed_scroll.set((self.feed_scroll.get() - delta_y).clamp(0.0, self.feed_limit.get()));
                return;
            }
            (false, Route::Skins) => {
                if self.cape_drag {
                    if *self
                        .swipe_horizontal
                        .get_or_insert(delta_x.abs() >= delta_y.abs())
                        && let Some((_, max)) = self.cape_strip_bounds.get()
                    {
                        self.cape_scroll
                            .set((self.cape_scroll.get() - delta_x).clamp(0.0, max));
                    }
                } else if self.skin_drag {
                    // The figure turns as far as the finger moves sideways, and tilts a little.
                    self.skin_yaw += delta_x * 0.012;
                    self.skin_pitch = (self.skin_pitch + delta_y * 0.006).clamp(0.0, 0.6);
                }
                return;
            }
            (false, Route::Mods) => {
                if !*self
                    .swipe_horizontal
                    .get_or_insert(delta_x.abs() >= delta_y.abs())
                {
                    return;
                }
                match self.swipe {
                    // Begun on a list: far enough sideways, it shows that list's next page (the
                    // finger moved left) or the one before.
                    Some((list, Some(moved))) => {
                        let moved = moved + delta_x;
                        if moved.abs() < SWIPE {
                            self.swipe = Some((list, Some(moved)));
                            return;
                        }
                        self.swipe = Some((list, None));
                        let last = self.mod_pages.get()[list].saturating_sub(1);
                        let page = if list == 0 {
                            &mut self.mods_list_page
                        } else {
                            &mut self.mod_registry_page
                        };
                        let at = (*page).min(last);
                        *page = if moved < 0.0 {
                            (at + 1).min(last)
                        } else {
                            at.saturating_sub(1)
                        };
                    }
                    Some((_, None)) => {}
                    None => {
                        let max = self.scroll_max.get() as f32;
                        self.tab_scroll
                            .set((self.tab_scroll.get() - delta_x).clamp(0.0, max));
                    }
                }
                return;
            }
            (false, Route::AccountSwitcher) => {
                if !*self
                    .swipe_horizontal
                    .get_or_insert(delta_x.abs() >= delta_y.abs())
                {
                    return;
                }
                if let Some((2, Some(moved))) = self.swipe {
                    let moved = moved + delta_x;
                    if moved.abs() < SWIPE {
                        self.swipe = Some((2, Some(moved)));
                        return;
                    }
                    self.swipe = Some((2, None));
                    let last = self.account_pages.get().saturating_sub(1);
                    let at = self.account_page.min(last);
                    self.account_page = if moved < 0.0 {
                        (at + 1).min(last)
                    } else {
                        at.saturating_sub(1)
                    };
                }
                return;
            }
            (false, Route::Home) => {
                let delta_y = if !self.desktop && !self.profile_detail {
                    match self.phone_news.pan(delta_x, delta_y, Instant::now()) {
                        phone_news_pages::Pan::Consume => return,
                        phone_news_pages::Pan::Vertical(dy) => dy,
                        phone_news_pages::Pan::Outside => delta_y,
                    }
                } else { delta_y };
                if !self.desktop
                    && !self.profile_detail
                    && let Some(i) = self.shelf_drag
                    && (delta_x != 0.0 || delta_y != 0.0)
                    && *self.swipe_horizontal.get_or_insert(delta_x.abs() > delta_y.abs())
                    && self.phone_shelves[i].pan(delta_x)
                {
                    return;
                }
                let next = (self.feed_scroll.get() - delta_y).clamp(0.0, self.feed_limit.get());
                if !self.apply_phone_search_cover_scroll(next) {
                    self.feed_scroll.set(next);
                }
                return;
            }
            (false, Route::Settings) => {
                self.settings_scroll = (self.settings_scroll.min(self.settings_scroll_max.get())
                    - delta_y)
                    .clamp(0.0, self.settings_scroll_max.get());
                return;
            }
        };
    }

    /// Opens or closes a side panel (0: the profiles, 1: the right one).
    fn show_panel(&mut self, edge: usize, open: bool) {
        if edge == 1 {
            self.library.hidden = !open;
            self.library.add = None;
            return;
        }
        // Dragging stays direct and maximizing/restoring retains its own layout.
        if self.library.collapsed != !open {
            let from = if self.desktop && self.motion.on.get()
                && !self.library.maximized && self.library.drag.is_none()
            {
                self.library.layout.get().map(|layout| (layout, Instant::now()))
            } else {
                None
            };
            self.library.width_slide.set(from);
        } else if self.library.drag.is_some() {
            self.library.width_slide.set(None);
        }
        self.library.collapsed = !open;
        self.library.maximized = false;
        if !open {
            self.close_profile_search();
        } else if self.library.layout.get().is_some_and(|d| !d.fits_both()) {
            // No room for both: the profiles take the right panel's place.
            self.library.hidden = true;
            self.library.add = None;
        }
    }

    /// A mouse wheel on a PC, `delta_y` UI pixels (positive: toward earlier rows) with the pointer
    /// at `at` (dp): over Profiles' lists or Accounts' list it turns that list's page, one a
    /// notch; anywhere else it scrolls as a drag does.
    pub fn wheel(&mut self, at: (f32, f32), delta_y: f32) {
        self.phone_news.cancel();
        if self.phone_cover_open() { return; }
        if let Some(state) = &self.phone_imported {
            if !self.installed_import_open { state.scroll(delta_y); }
            return;
        }
        if self.phone_profile_create.is_some() { return; }
        if self.phone_accounts_block_input() {
            if delta_y != 0.0 && self.phone_account_list_at(at) {
                self.phone_accounts.turn(delta_y < 0.0);
            } else if self.phone_account_utilities_at(at) {
                self.phone_accounts.scroll_utilities(delta_y);
            }
            return;
        }
        if self.phone_updates.is_open() { return; }
        if let Some(frame) = self.phone_settings_sheet.frame() {
            if self.phone_settings_sheet.wheel(at, delta_y, self.phone_settings_sheet_scroll_limit(frame)) {
                self.scroll_sheet_rows(frame.kind, delta_y);
            }
            return;
        }
        if let Some(DesktopMenu::PhoneDetail(sheet)) = &self.library.menu {
            sheet.wheel(at, delta_y);
            return;
        }
        if let Some(sheet) = &mut self.detail_add {
            sheet.drag_from(at);
            sheet.scroll(delta_y);
            return;
        }
        self.library.drag = None;
        self.library.thumb = None;
        self.shelf_drag = None;
        self.panel_drag = false;
        self.skin_drag = false;
        if self.announcement_menu_open || self.library.menu.is_some() || self.installed_sort_open || self.installed_import_open {
            return;
        }
        if self.wheel_add_panel(at, delta_y) {
            return;
        }
        // The capes scroll under the mouse, whatever was dragged before.
        if self.desktop && self.showing_skins() {
            let over = |(x, y, w, h): (f32, f32, f32, f32)| (x..x + w).contains(&at.0) && (y..y + h).contains(&at.1);
            for (bounds, scroll) in [(&self.cape_grid_bounds, &self.cape_grid_scroll), (&self.cape_strip_bounds, &self.cape_scroll)] {
                if let Some((_, max)) = bounds.get().filter(|(bounds, _)| over(*bounds)) {
                    scroll.set((scroll.get() - delta_y).clamp(0.0, max));
                    return;
                }
            }
        }
        let no_modal = !self.log_open
            && self.icon_editor.is_none()
            && !self.confirm_free_space
            && self.confirm_remove_profile.is_none()
            && !self.language_popup_open
            && !self.wardrobe_open
            && !self.health_modal_open
            && !self.updates_open
            && !self.cape_modal_open
            && self.mod_details.is_none()
            && !self.install_modal_open
            && !self.profile_popup_open
            && self.profile_rename.is_none();
        if delta_y != 0.0 && no_modal {
            if self.desktop
                && self.route != Route::AccountSwitcher
                && !self.catalog_open
                && let Some((x, y, w, h, limit)) = self.library.bounds.get()
                && at.0 >= x
                && at.0 < x + w
                && at.1 >= y
                && at.1 < y + h
            {
                let scroll = &self.library.scroll;
                scroll.set((scroll.get().min(limit) - delta_y).clamp(0.0, limit));
                return;
            }
            match self.route {
                Route::Mods => {
                    if let Some(list) = self.mod_lists.get().and_then(|l| l.list_at(at)) {
                        let list =
                            if self.catalog_open && self.profile_content == ProfileContent::Mods {
                                1
                            } else {
                                list
                            };
                        let total = self.mod_pages.get()[list];
                        let page = if list == 0 {
                            &mut self.mods_list_page
                        } else {
                            &mut self.mod_registry_page
                        };
                        turn_page(page, total, false, delta_y < 0.0);
                        return;
                    }
                }
                Route::AccountSwitcher => {
                    if self.account_list_top.get().is_some_and(|top| at.1 >= top) {
                        turn_page(
                            &mut self.account_page,
                            self.account_pages.get(),
                            false,
                            delta_y < 0.0,
                        );
                        return;
                    }
                }
                _ => {}
            }
        }
        self.scroll(0.0, delta_y);
    }

    /// Release the Home announcement rail, or discard an interrupted drag.
    pub fn finish_phone_news_drag(&self, released: bool, dx: f32, dy: f32) -> bool {
        if released && self.route == Route::Home && !self.desktop && !self.profile_detail
            && !self.announcement_menu_open && self.library.menu.is_none()
        {
            self.phone_news.finish(dx, dy, Instant::now(), self.motion.on.get())
        } else {
            self.phone_news.cancel()
        }
    }

    /// A drag began at `at` (dp). On Mods and Accounts, one begun on a paged list turns its
    /// pages ([`Self::scroll`]); above Mods' lists it scrolls the profile tabs.
    pub fn drag_from(&mut self, at: (f32, f32)) {
        self.phone_news.cancel();
        if self.phone_cover_open() { return; }
        if self.phone_imported.is_some() { return; }
        if self.phone_settings_sheet.frame().is_some() {
            self.phone_settings_sheet.drag_from(at);
            return;
        }
        self.finish_phone_detail_pull(false);
        if let Some(flow) = &mut self.phone_profile_create {
            flow.start_grip(at);
            return;
        }
        if self.announcement_menu_open {
            self.announcement_sheet_drag = self.announcement_sheet_bounds.get()
                .filter(|&(x, y, w, _)| (x..x + w).contains(&at.0) && (y..y + 32.0).contains(&at.1))
                .map(|_| (None, 0.0));
            return;
        }
        if self.start_phone_cape_grip(at) { return; }
        if self.phone_accounts_block_input() {
            self.phone_accounts.drag_from(self.phone_account_list_at(at), self.phone_account_utilities_at(at));
            return;
        }
        if self.phone_updates.is_open() {
            self.phone_updates.drag_from(at);
            return;
        }
        if let Some(DesktopMenu::PhoneInstalled(sheet)) = &mut self.library.menu {
            sheet.drag_from(at);
            return;
        }
        if let Some(DesktopMenu::PhoneDetail(sheet)) = &mut self.library.menu {
            sheet.drag_from(at);
            return;
        }
        if let Some(sheet) = &mut self.detail_add {
            sheet.drag_from(at);
            return;
        }
        self.swipe_horizontal = None;
        self.shelf_drag = self.phone_shelves.iter().position(|shelf| shelf.contains(at));
        self.panel_drag = false;
        self.skin_drag = false;
        self.library.model_focused = false;
        self.library.drag = None;
        self.library.thumb = None;
        if self.announcement_menu_open || self.library.menu.is_some() || self.running_since.is_some() && !self.desktop
            || self.installed_sort_open || self.installed_import_open || self.log_open
        {
            return;
        }
        if self.route == Route::Home && !self.desktop && !self.profile_detail
            && self.phone_news.begin(at)
        {
            self.shelf_drag = None;
            self.swipe = None;
            return;
        }
        self.arm_phone_detail_pull(at);
        self.library.drag = self
            .library
            .layout
            .get()
            .and_then(|layout| layout.divider(at))
            .map(|edge| (edge, at.0));
        if self.library.drag.is_some() || self.hold_scroll_bar(at) {
            return;
        }
        self.panel_drag = self.panel_model.get().is_some_and(|(x, y, w, h)| {
            at.0 >= x && at.0 < x + w && at.1 >= y && at.1 < y + h
        });
        if self.panel_drag {
            self.library.model_focused = self.desktop || self.route == Route::Skins;
            self.library.search_focused = false;
            self.cape_drag = false;
            self.skin_drag = false;
            self.swipe = None;
            return;
        }
        if self.showing_skins() {
            let contains = |(x, y, w, h)| at.0 >= x && at.0 < x + w && at.1 >= y && at.1 < y + h;
            self.skin_drag = self.skin_drag_bounds.get().is_some_and(contains);
            self.cape_drag = self
                .cape_grid_bounds
                .get()
                .or_else(|| self.cape_strip_bounds.get())
                .is_some_and(|(bounds, _)| contains(bounds));
        }
        self.swipe = match self.route {
            Route::Mods => self
                .mod_lists
                .get()
                .and_then(|l| l.list_at(at))
                .map(|list| (list, Some(0.0))),
            Route::AccountSwitcher => self
                .account_list_top
                .get()
                .filter(|&top| at.1 >= top)
                .map(|_| (2, Some(0.0))),
            _ => None,
        };
    }

    /// A sign-in that failed, or the welcome screen's one still running, is dropped before
    /// another way in opens. The active account's own sign-in, while adding one, keeps going.
    fn drop_stale_sign_in(&mut self) {
        let stale = match self.backend.sign_in() {
            SignIn::Failed(_) => true,
            // On the PC it is always the card's own request, never an account that comes back.
            SignIn::Starting | SignIn::Code { .. } => self.desktop || !self.adding_account,
            SignIn::Idle | SignIn::Done(_) => false,
        };
        if stale {
            self.backend.dismiss_sign_in();
        }
    }

    /// The screen's safe area, as the platform reports it.
    pub fn set_safe_insets(&mut self, insets: SafeInsets) {
        self.safe = insets;
    }

    #[cfg(target_os = "android")]
    pub fn set_android_chrome_insets(&mut self, top: Option<f32>, bottom: Option<f32>) {
        self.android_static_top = top;
        self.android_dock_bottom = bottom;
    }

    /// While the phone's keyboard is up, the tabs and the mini player leave the page to the field.
    #[cfg(any(target_os = "android", test))]
    pub fn set_keyboard_open(&mut self, open: bool) {
        if self.keyboard_open != open { self.browse_keyboard_down = !open; }
        self.keyboard_open = open;
    }

    /// A safe origin for static taps, not for scroll/drag targets in other routes.
    fn portrait_static_top(&self) -> f32 {
        phone_dock::android_header_top(self.safe.top, self.android_static_top)
    }

    #[cfg(windows)]
    pub fn theme_rgb(&self) -> u32 {
        palette::THEMES[self.theme].1
    }

    /// Use the desktop library and wardrobe instead of the mobile dock.
    pub fn set_desktop(&mut self, desktop: bool) {
        if desktop && !self.desktop {
            if self.phone_installed_actions_open() { self.library.menu = None; }
            self.leave_phone_profile_search();
            self.phone_profile_create = None;
            self.phone_accounts.clear();
            self.phone_accounts_add_origin = None;
            self.phone_add_pending = None;
            self.phone_updates.close();
            self.phone_settings_sheet.reset();
            self.reset_preview_view();
            self.load_window();
        }
        self.desktop = desktop;
    }

    /// Esc on a PC: closes what is open over the page (a question, a pop-up, the profile list,
    /// the account list, a name or args being typed, an open auth form, the log's search). Whether anything was.
    pub fn escape(&mut self) -> bool {
        if self.desktop_form_cover_picking() { return true; }
        self.catch_glide();
        if self.install_modal_open && self.phone_first_download_active() {
            let animate = self.motion.on.get();
            let now = Instant::now();
            if !self.first_download.as_mut().is_some_and(|job| {
                job.back() || job.sheet_motion.closing(now, animate)
            }) {
                self.install_modal_open = false;
            }
            return true;
        }
        if self.back_phone_cover() { return true; }
        if self.finish_phone_account_add() { return true; }
        if self.phone_imported_back() { return true; }
        if let Some(flow) = &mut self.phone_profile_create {
            if !flow.defer_back_if_grip_held() && !flow.dismiss(self.motion.on.get()) {
                self.phone_profile_create = None;
            }
            return true;
        }
        if self.phone_accounts_block_input() {
            self.phone_accounts.close(Instant::now(), self.motion.on.get());
            return true;
        }
        if self.phone_updates.closing(Instant::now(), self.motion.on.get()) || self.phone_updates.back() { return true; }
        if let Some(frame) = self.phone_settings_sheet.frame() {
            // The IME already had first refusal. Fold the log filter before closing the log.
            if frame.kind == phone_settings_sheet::Kind::GameLog && self.log_search_open {
                self.handle_button(ButtonId::ToggleLogSearch);
            } else if frame.opening {
                self.close_phone_settings_sheet(frame.kind);
            }
            return true;
        }
        // Android gives Back to the IME first; after it reaches the launcher, close the sheet.
        if self.back_detail_add() {
            return true;
        }
        if std::mem::take(&mut self.announcement_menu_open) { return true; }
        if self.release_android_profile_name_ime() { return true; }
        if self.library.menu.take().is_some() {
            return true;
        }
        if self.announcement_sheet_motion.closing(Instant::now(), self.motion.on.get())
            || self.phone_profile_sheet_motion.closing(Instant::now(), self.motion.on.get())
            || self.phone_appearance_motion.closing(Instant::now(), self.motion.on.get()) {
            return true;
        }
        if self.library.search_open && (self.library.search_focused || self.profiles_page()) {
            self.close_profile_search();
            return true;
        }
        if (self.wardrobe_open || !self.desktop) && self.cape_modal_open {
            if !self.defer_phone_cape_grip_back() { self.handle_button(ButtonId::CloseCapes); }
            return true;
        }
        if self.wardrobe_open && !self.cape_modal_open {
            self.handle_button(ButtonId::CloseWardrobe);
            return true;
        }
        if self.icon_editor.is_some() {
            if !self.icon_editor.as_ref().is_some_and(|e| e.picking) {
                self.icon_editor = None;
            }
            return true;
        }
        if self.android_login_settings_active() {
            self.handle_button(ButtonId::SettingsBack);
            return true;
        }
        if !self.desktop && self.route != Route::Settings && self.is_onboarding(&self.backend.accounts())
            && matches!(self.visible_sign_in(), SignIn::Starting | SignIn::Code { .. } | SignIn::Failed(_))
        {
            self.handle_button(ButtonId::CancelSignIn);
            return true;
        }
        if self.auth_form.is_some() {
            self.auth_form = None;
            self.offline_error = None;
            self.ely_error = None;
            self.clear_ely_secrets();
            return true;
        }
        if self.log_open {
            self.handle_button(if self.log_search_open {
                ButtonId::ToggleLogSearch
            } else {
                ButtonId::CloseLog
            });
            return true;
        }
        // Android gives the IME first refusal. Progress and Log belong above the query.
        if self.phone_profile_search.is_some() {
            if std::mem::take(&mut self.install_modal_open) {
                return true;
            }
            return self.leave_phone_profile_search();
        }
        if std::mem::take(&mut self.installed_import_open) {
            return true;
        }
        if self.installed_sort_motion.closing(Instant::now(), self.motion.on.get()) || std::mem::take(&mut self.installed_sort_open) {
            return true;
        }
        if self.library.add.as_ref().is_some_and(|sheet| sheet.focused) {
            self.library.add = None;
            return true;
        }
        if self.phone_installed.is_some() {
            if self.mod_details.take().is_some() { return true; }
            if self.release_android_installed_search_ime() {
                return true;
            }
            return self.leave_phone_installed();
        }
        if self.route == Route::Home && self.installed_search.take().is_some() {
            self.installed_search_focused = false;
            self.mods_list_page = 0;
            return true;
        }
        if self.settings_filter_is_active() {
            self.settings_filter_focused = false;
            self.settings_filter.clear();
            if self.route == Route::Settings && self.phone_settings.landing()
                && self.phone_settings.filter_open
            {
                self.phone_settings.filter_open = false;
                self.settings_scroll = self.phone_settings.filter_return_scroll;
            } else {
                self.settings_scroll = 0.0;
            }
            return true;
        }
        let open = self.confirm_free_space
            || self.confirm_remove_profile.is_some()
            || self.language_popup_open
            || self.health_modal_open
            || self.updates_open
            || self.cape_modal_open
            || self.mod_details.is_some()
            || self.install_modal_open
            || self.profile_popup_open
            || self.profile_rename.is_some()
            || self.log_search_open
            || self.game_args_focused
            || self.route == Route::AccountSwitcher;
        if !open && self.phone_browsing()
            && ((self.android_add_sheet_enabled()
                && (self.mod_search_focused || !self.phone_search_query.trim().is_empty()))
                || (self.mod_search_focused && !self.phone_search_query.is_empty()))
        {
            // Android Back already dismissed the platform keyboard. A second
            // Back leaves the results and focus, instead of reviving the caret.
            let keep_focus = !self.android_add_sheet_enabled();
            self.clear_phone_search(keep_focus);
            return true;
        }
        let open = open || self.mod_search_focused;
        if !open && self.library.add.take().is_some() {
            return true;
        }
        self.confirm_free_space = false;
        self.confirm_remove_profile = None;
        self.language_popup_open = false;
        self.health_modal_open = false;
        self.updates_open = false;
        self.cape_modal_open = false;
        self.mod_details = None;
        self.install_modal_open = false;
        self.profile_popup_open = false;
        self.profile_rename = None;
        self.log_search_open = false;
        self.log_search_focused = false;
        self.mod_search_focused = false;
        if self.game_args_focused {
            self.save_game_args();
        }
        if self.adding_account && self.route != Route::Settings {
            self.handle_button(ButtonId::CancelAddAccount);
            return true;
        }
        if self.route == Route::AccountSwitcher || (!open && self.route == Route::Settings) {
            self.navigate(ButtonId::SettingsBack);
            return true;
        }
        if !open && self.desktop && self.route == Route::Skins && !self.library.profile_overview {
            self.handle_button(ButtonId::Desktop(DesktopCommand::CloseStudio));
            return true;
        }
        if !open && self.profile_detail && self.route == Route::Home {
            self.navigate(self.mobile_detail_back());
            return true;
        }
        if !open
            && (self.route != Route::Home
                || self.profile_detail
                || self.desktop && !self.desktop_feed)
        {
            self.navigate(ButtonId::GoHome);
            return true;
        }
        open
    }

    /// Whether the Skins page is open (a PC takes a PNG dropped on the window there).
    pub fn showing_skins(&self) -> bool {
        (self.route == Route::Skins && !self.library.profile_overview) || self.wardrobe_open
    }

    /// What icon a PC's pointer should show over `ui.cursor` (I-beam over text fields, hand over
    /// buttons and rows, arrow elsewhere).
    pub fn cursor_kind(&self, ui: &Ui) -> CursorKind {
        let hits = self.layout(&mut Canvas::Hit(ui));
        if self
            .library
            .layout
            .get()
            .is_some_and(|d| self.library.drag.is_some() || d.divider(ui.cursor).is_some())
        {
            return CursorKind::Resize;
        }
        if self.over_preview(ui.cursor) {
            return CursorKind::Pointer;
        }
        match hits.iter().rev().find(|h| h.contains(ui.cursor)) {
            Some(hit) if hit.id.is_text_input() || self.desktop && hit.id == ButtonId::SearchLibrary => CursorKind::Text,
            Some(hit) if matches!(hit.id, ButtonId::Desktop(DesktopCommand::ScrollBar | DesktopCommand::DropDown)) => CursorKind::Default,
            Some(_) => CursorKind::Pointer,
            None => CursorKind::Default,
        }
    }

    /// Whether the pointer is over something that takes a click (a PC shows a hand there).
    pub fn hovering(&self, ui: &Ui) -> bool {
        self.cursor_kind(ui) != CursorKind::Default
    }

    fn is_onboarding(&self, accounts: &[Account]) -> bool {
        accounts.is_empty() || self.adding_account
            && (self.android_account_ui() || accounts.len() <= self.accounts_before_add)
    }

    // During Add, the previous account may still be restoring. Keep that worker
    // running without showing its code/error, hijacking Back, or blocking form scroll.
    // First sign-in (no Add flow) keeps the original progress and retry behavior.
    fn visible_sign_in(&self) -> SignIn {
        let status = self.backend.sign_in();
        if self.adding_account && self.android_account_ui() && self.phone_add_pending.is_none()
            && !(self.phone_add_failed && matches!(status, SignIn::Failed(_)))
        {
            SignIn::Idle
        } else {
            status
        }
    }

    fn start_microsoft_auth(&mut self) {
        self.backend.sign_in_microsoft();
        if self.adding_account && self.android_account_ui() {
            // The Microsoft start API has no Result. Its accepted request enters
            // Starting/Code; an unchanged Done from a prior session is not a new sign-in.
            let status = self.backend.sign_in();
            self.phone_add_failed = matches!(status, SignIn::Failed(_));
            self.phone_add_pending = matches!(status,
                SignIn::Starting | SignIn::Code { .. }).then_some(SignInProvider::Microsoft);
        }
    }

    /// An explicit add can refresh a remembered account without changing shelf length.
    /// Poll also runs between input events; consume a late success before a stale tap/Back.
    fn finish_phone_account_add(&mut self) -> bool {
        let Some(provider) = self.phone_add_pending else { return false; };
        if !self.adding_account || !self.android_account_ui() {
            self.phone_add_pending = None;
            return false;
        }
        let state = self.backend.sign_in();
        if matches!(state, SignIn::Starting | SignIn::Code { .. }) { return false; }
        self.phone_add_pending = None;
        self.phone_add_failed = matches!(state, SignIn::Failed(_));
        let SignIn::Done(account) = state else { return false; };
        if !matches!((provider, &account),
            (SignInProvider::Microsoft, Account::Microsoft { .. }) |
            (SignInProvider::Ely, Account::Ely { .. }))
            || self.backend.account().as_ref() != Some(&account)
        {
            return false;
        }
        self.adding_account = false;
        self.phone_accounts_add_origin = None;
        self.auth_form = None;
        self.clear_ely_secrets();
        self.code_copied = false;
        self.auth_code_hint = None;
        self.status_note = None;
        self.route = Route::Home;
        self.sync_skin_account(); // Local preview state only; never publish during sign-in.
        true
    }

    pub fn backend(&self) -> &dyn Backend {
        self.backend.as_ref()
    }

    pub fn start_play_appearance_sync(&mut self) {
        if !self.play_with_last_appearance {
            self.backend.start_appearance_sync();
        }
    }

    /// Restarts a sign-in that failed at launch; see [`Backend::retry_sign_in`].
    pub fn retry_sign_in(&mut self) -> bool {
        self.backend.retry_sign_in()
    }

    pub fn play_appearance_sync(&self) -> AppearanceSync {
        if self.play_with_last_appearance {
            AppearanceSync::Idle
        } else {
            self.backend.appearance_sync()
        }
    }

    pub fn play_appearance_failed(&mut self, reason: String) {
        self.play_with_last_appearance = true;
        self.route = Route::Home;
        self.note(reason);
    }

    fn clear_ely_secrets(&mut self) {
        self.ely_password.clear();
        self.ely_otp.clear();
    }

    fn active_text_mut(&mut self) -> Option<&mut String> {
        let settings_filter_active = self.settings_filter_is_active();
        if self.profile_popup_open {
            return None;
        }
        if self.profile_rename.is_some() {
            return self.profile_rename.as_mut().map(|(_, text)| text);
        }
        let accounts = self.backend.accounts();
        if self.is_onboarding(&accounts) {
            if self.android_add_sheet_enabled() && self.route == Route::Settings {
                return None;
            }
            return match self.auth_form {
                Some(AuthForm::Offline) => Some(&mut self.offline_name),
                Some(AuthForm::Ely) => Some(match self.ely_field {
                    ElyField::Username => &mut self.ely_username,
                    ElyField::Password => &mut self.ely_password,
                    ElyField::Otp => &mut self.ely_otp,
                }),
                None => None,
            };
        }
        if let Some(menu) = self.library.menu.as_mut() {
            return match menu {
                DesktopMenu::ProfileForm { phone_detail: true, .. } if !self.phone_detail_name.focused => None,
                DesktopMenu::ProfileForm { id, cover_picking, .. }
                    if self.desktop && (*cover_picking || id.as_deref() == Some(VANILLA)) => None,
                DesktopMenu::ProfileForm { name, .. } => Some(name),
                _ => None,
            };
        }
        if self.log_open {
            return self.log_search_focused.then_some(&mut self.log_query);
        }
        if let Some(search) = &mut self.phone_profile_search {
            return search.focused.then_some(&mut search.query);
        }
        if self.library.search_focused {
            return Some(&mut self.library.query);
        }
        match self.route {
            Route::Home if self.installed_search_focused
                && (self.profile_detail || self.desktop && !self.desktop_feed) =>
            {
                self.installed_search.as_mut()
            }
            Route::Mods if self.mod_search_focused && !self.desktop && self.browsing => {
                Some(&mut self.phone_search_query)
            }
            Route::Mods if self.mod_search_focused => Some(&mut self.mod_search_query),
            Route::Settings if settings_filter_active => Some(&mut self.settings_filter),
            Route::Settings if self.game_args_focused => Some(&mut self.game_args_draft),
            _ => None,
        }
    }

    fn max_chars_for_active(&self) -> usize {
        if self.profile_rename.is_some() || matches!(self.library.menu, Some(DesktopMenu::ProfileForm { .. })) {
            return 32;
        }
        if self.game_args_focused {
            return 512;
        }
        match self.auth_form {
            Some(AuthForm::Offline) => 16,
            Some(AuthForm::Ely) => match self.ely_field {
                ElyField::Username | ElyField::Password => 128,
                ElyField::Otp => 6,
            },
            None => 64,
        }
    }

    fn char_allowed_for_active(&self, ch: char) -> bool {
        if self.profile_rename.is_some() {
            return !ch.is_control();
        }
        if self.auth_form == Some(AuthForm::Offline) {
            return ch.is_ascii_alphanumeric() || ch == '_';
        }
        if self.auth_form == Some(AuthForm::Ely) && self.ely_field == ElyField::Otp {
            return ch.is_ascii_digit();
        }
        !ch.is_control()
    }

    pub fn typed(&mut self, text: &str) {
        if self.phone_cover_open() { return; }
        if self.android_login_settings_active() { return; }
        if self.phone_imported.is_some() { return; }
        if self.phone_installed_actions_open() { return; }
        if let Some(flow) = &mut self.phone_profile_create {
            flow.type_text(text);
            return;
        }
        if self.phone_accounts_block_input() || self.phone_updates.is_open() {
            return;
        }
        if let Some(sheet) = &mut self.detail_add {
            if sheet.type_text(text) {
                self.handle_detail_add(AddCommand::Submit);
            }
            return;
        }
        if let Some(sheet) = self.library.add.as_mut().filter(|sheet| sheet.focused) {
            if sheet.type_text(text) {
                self.handle_add_panel(AddCommand::Submit);
            }
            return;
        }
        if self.installed_search_focused && !self.reset_phone_installed_scroll() {
            self.mods_list_page = 0;
        }
        if self.phone_profile_search.as_ref().is_some_and(|s| s.focused) {
            self.feed_scroll.set(0.0);
        } else if self.library.search_focused {
            self.reset_profile_scroll();
        }
        if self.settings_filter_is_active() {
            self.settings_scroll = 0.0;
        }
        if self.log_search_focused {
            self.log_scroll = 0.0;
        }
        if self.browsing && self.route == Route::Mods {
            self.feed_scroll.set(0.0);
        }
        for ch in text.chars() {
            if ch == '\r' || ch == '\n' {
                self.submit_active_form();
                return;
            }
            if ch == '\t' && self.auth_form == Some(AuthForm::Ely) {
                self.ely_field = match self.ely_field {
                    ElyField::Username => ElyField::Password,
                    ElyField::Password => ElyField::Otp,
                    ElyField::Otp => ElyField::Username,
                };
                continue;
            }
            if !self.char_allowed_for_active(ch) {
                continue;
            }
            let max_len = self.max_chars_for_active();
            if let Some(buf) = self.active_text_mut()
                && buf.chars().count() < max_len
            {
                buf.push(ch);
                self.clear_detail_name_error();
            }
        }
    }

    /// A line for the player on the screen's status note (the last game closed unexpectedly).
    pub fn note(&mut self, text: impl Into<String>) {
        self.status_note = Some(text.into());
        self.kept_note = self.status_note.clone();
    }

    /// Takes the status note away if it still says `text`.
    pub fn drop_note(&mut self, text: &str) {
        if self.status_note.as_deref() == Some(text) {
            self.status_note = None;
        }
    }

    /// Takes the status note away (a PC's launcher, once the game it started has ended).
    pub fn clear_note(&mut self) {
        self.status_note = None;
    }

    /// Marks whether Play is warming the selected profile's wasm mod cache before starting.
    pub fn set_compiling_mods(&mut self, compiling: bool) {
        self.compiling_mods = compiling;
    }

    /// Whether a text field has the focus: the phone's keyboard shows for it.
    pub fn wants_text(&mut self) -> bool {
        if self.phone_cover_open() { return false; }
        if self.phone_imported.is_some() { return false; }
        if self.phone_installed_actions_open() { return false; }
        if let Some(flow) = &self.phone_profile_create { return flow.wants_text(); }
        if self.phone_accounts_block_input() || self.phone_updates.is_open() {
            return false;
        }
        if let Some(sheet) = &self.detail_add {
            return sheet.focused;
        }
        self.library.add.as_ref().is_some_and(|sheet| sheet.focused) || self.active_text_mut().is_some()
    }

    pub fn backspace(&mut self) {
        if self.phone_cover_open() { return; }
        if self.phone_imported.is_some() { return; }
        if self.phone_installed_actions_open() { return; }
        if let Some(flow) = &mut self.phone_profile_create {
            flow.backspace();
            return;
        }
        if self.phone_accounts_block_input() || self.phone_updates.is_open() {
            return;
        }
        if let Some(sheet) = &mut self.detail_add {
            sheet.backspace();
            return;
        }
        if let Some(sheet) = self.library.add.as_mut().filter(|sheet| sheet.focused) {
            sheet.backspace();
            return;
        }
        if self.phone_browsing() && self.mod_search_focused {
            self.feed_scroll.set(0.0);
        }
        if self.installed_search_focused && !self.reset_phone_installed_scroll() {
            self.mods_list_page = 0;
        }
        if self.phone_profile_search.as_ref().is_some_and(|s| s.focused) {
            self.feed_scroll.set(0.0);
        } else if self.library.search_focused {
            self.reset_profile_scroll();
        }
        if self.settings_filter_is_active() {
            self.settings_scroll = 0.0;
        }
        if self.log_search_focused {
            self.log_scroll = 0.0;
        }
        if self.active_text_mut().and_then(String::pop).is_some() {
            self.clear_detail_name_error();
        }
    }

    fn clear_detail_name_error(&mut self) {
        if let Some(DesktopMenu::ProfileForm { phone_detail: true, error, .. }) = &mut self.library.menu {
            *error = None;
        }
    }

    fn submit_active_form(&mut self) {
        if self.phone_installed_actions_open() { return; }
        if self.android_profile_name_sheet_open() {
            // IME Done only ends editing. Save is always an explicit header tap.
            self.release_android_profile_name_ime();
            return;
        }
        if matches!(self.library.menu, Some(DesktopMenu::ProfileForm { .. })) {
            self.navigate(ButtonId::Desktop(DesktopCommand::SaveProfile));
            return;
        }
        if let Some(search) = &mut self.phone_profile_search {
            search.focused = false;
            return;
        }
        if self.library.search_focused {
            self.library.search_focused = false;
            return;
        }
        if self.profile_rename.is_some() {
            self.handle_button(ButtonId::SaveRenameProfile);
            return;
        }
        let accounts = self.backend.accounts();
        if self.is_onboarding(&accounts) {
            if self.android_add_sheet_enabled() && self.route == Route::Settings {
                return;
            }
            match self.auth_form {
                Some(AuthForm::Offline) => {
                    self.handle_button(ButtonId::ConfirmOffline);
                }
                Some(AuthForm::Ely) => self.submit_ely(),
                None => {}
            }
            return;
        }
        if self.log_open {
            self.log_search_focused = false;
            return;
        }
        match self.route {
            Route::Home if self.installed_search_focused => self.installed_search_focused = false,
            Route::Mods if self.mod_search_focused => {
                self.handle_button(ButtonId::SubmitModSearch);
            }
            Route::Settings if self.settings_filter_is_active() => self.settings_filter_focused = false,
            Route::Settings if self.game_args_focused => self.save_game_args(),
            _ => {}
        }
    }

    fn submit_ely(&mut self) {
        self.sync_language();
        let user = self.ely_username.trim().to_owned();
        if user.is_empty() {
            self.ely_field = ElyField::Username;
            self.ely_error = Some(tr("Enter your Ely.by username or email.").to_owned());
            return;
        }
        if self.ely_password.is_empty() {
            self.ely_field = ElyField::Password;
            self.ely_error = Some(tr("Enter your Ely.by password.").to_owned());
            return;
        }
        self.play_with_last_appearance = false;
        let result = self
            .backend
            .sign_in_ely(&user, &self.ely_password, self.ely_otp.trim());
        self.clear_ely_secrets();
        match result {
            Ok(()) => {
                self.ely_error = None;
                self.sign_in_provider = SignInProvider::Ely;
                if self.adding_account && self.android_account_ui() {
                    // A successful submission starts the worker; only Done can finish the add.
                    self.phone_add_pending = Some(SignInProvider::Ely);
                    self.finish_phone_account_add();
                } else if self.backend.account().is_some()
                    && !matches!(
                        self.backend.sign_in(),
                        SignIn::Starting | SignIn::Code { .. }
                    )
                {
                    self.auth_form = None;
                    self.adding_account = false;
                    self.phone_accounts_add_origin = None;
                    self.route = Route::Home;
                }
            }
            Err(err) => {
                self.phone_add_pending = None;
                self.ely_error = Some(err);
            }
        }
    }

    fn selected_profile_snapshot(&self) -> (Vec<Profile>, String, usize) {
        let profiles = self.backend.profiles();
        let selected_id = self.backend.selected_profile();
        let idx = profiles
            .iter()
            .position(|p| p.id == selected_id)
            .unwrap_or(0);
        let id = profiles
            .get(idx)
            .map_or_else(|| VANILLA.to_owned(), |p| p.id.clone());
        (profiles, id, idx)
    }

    /// The game of the profile being given content.
    fn content_game(&self) -> String {
        let id = match &self.detail_add {
            Some(sheet) => sheet.profile_id.clone(),
            None => self.effective_mods_profile_id(&self.backend.profiles()),
        };
        self.backend.profile_game(&id)
    }

    pub(super) fn effective_mods_profile_id(&self, profiles: &[Profile]) -> String {
        // Home's installed rows belong to the active modded profile. When playing
        // Vanilla, retain the last modded destination for incoming mod files.
        let sel = self.backend.selected_profile();
        if (self.desktop || self.profile_detail) && self.route == Route::Home && sel != VANILLA {
            return sel;
        }
        if let Some(id) = &self.mods_profile_id
            && profiles.iter().any(|p| &p.id == id)
        {
            return id.clone();
        }
        if sel != VANILLA && profiles.iter().any(|p| p.id == sel) {
            return sel;
        }
        profiles
            .iter()
            .find(|p| p.id != VANILLA)
            .or_else(|| profiles.first())
            .map_or_else(|| VANILLA.to_owned(), |p| p.id.clone())
    }

    pub fn draw(&self, ui: &mut Ui) {
        let hits = self.layout(&mut Canvas::Draw(ui));
        self.draw_press(ui, &hits);
        self.draw_focus(ui, &hits);
        #[cfg(all(target_os = "android", feature = "offline-qa"))]
        {
            // Draw the fixture marker in the launcher library, which owns its paint APIs.
            let x = ui.w * 0.5 - 58.0;
            ui.rounded(x, 3.0, 116.0, 20.0, 9.0, color::hex(0x241643, 255));
            ui.text_centered(
                Face::SemiBold,
                11.0,
                x + 58.0,
                5.0,
                color::hex(0xffffff, 255),
                "MERIDIAN QA · OFFLINE",
            );
        }
    }

    pub fn set_game_running(&mut self, started: Option<Instant>) {
        self.running_since = started;
        self.stop_pending = false;
        self.stop_sent = false;
        if started.is_none() {
            // It may have made worlds, and packs may have been put in its folder.
            if let Some(id) = self.playing.take() {
                self.backend.profile_played(&id);
                self.refresh_profile_pack_files();
            }
        } else {
            self.playing.get_or_insert_with(|| self.backend.selected_profile());
            self.leave_phone_profile_search();
            self.phone_profile_create = None;
            self.phone_accounts.clear();
            self.phone_updates.close();
            if let Some(frame) = self.phone_settings_sheet.frame() {
                // An already open log returns to the existing running-game surface.
                if frame.kind != phone_settings_sheet::Kind::GameLog {
                    self.close_phone_settings_sheet(frame.kind);
                }
                self.phone_settings_sheet.reset();
            }
            self.detail_add = None;
            self.installed_import_open = false;
            self.installed_sort_open = false;
            self.library.menu = None;
            self.library.model_focused = false;
            self.close_profile_search();
            // Only a real game session counts toward Recents, never clicking a profile or Play.
            let id = self.playing.clone().unwrap_or_default();
            self.library.recent.retain(|old| old != &id);
            self.library.recent.insert(0, id);
            // A PC stays on the page where Play was pressed.
            if !self.desktop {
                self.route = Route::Home;
                self.desktop_feed = true;
            }
            self.catalog_open = false;
            self.install_modal_open = false;
            self.profile_popup_open = false;
            self.mod_search_focused = false;
        }
    }

    pub fn requested_game_stop(&mut self) -> bool {
        std::mem::take(&mut self.stop_pending)
    }

    #[doc(hidden)]
    pub fn android_installed_search_ime_ticket(&self) -> Option<u64> {
        (self.installed_search_uses_android_ime
            && self.android_add_sheet_enabled()
            && self.route == Route::Home && self.profile_detail
            && self.installed_search_focused && self.installed_search.is_some()
            && self.library.menu.is_none() && self.detail_add.is_none())
            .then_some(self.installed_search_ime_generation)
    }

    #[doc(hidden)]
    pub fn release_android_installed_search_ime(&mut self) -> bool {
        if self.android_installed_search_ime_ticket().is_none() {
            return false;
        }
        self.installed_search_focused = false;
        true
    }

    pub fn click(&mut self, ui: &Ui) -> Option<Action> {
        if self.desktop_form_cover_picking() || self.phone_cape_grip_locked() { return None; }
        // Rotating an open portrait-only sheet restores the existing landscape controls.
        if let Some(DesktopMenu::PhoneInstalled(sheet)) = &self.library.menu
            && !self.phone_installed_sheet_allowed(sheet, ui.w, ui.h) {
            self.library.menu = None;
        }
        let hits = self.layout(&mut Canvas::Hit(ui));
        let id = hits.iter().rev().find(|h| h.contains(ui.cursor)).map(|h| h.id);
        // The keyboard goes on from a field; any other click takes its ring away.
        if let Some(sheet) = &mut self.library.add
            && !matches!(id, Some(ButtonId::DetailAdd(_) | ButtonId::Desktop(DesktopCommand::ScrollBar)))
        {
            sheet.focused = false;
        }
        // A click past the list under the search field closes it.
        if self.search_drops() && !matches!(id, Some(
            ButtonId::FocusModSearch | ButtonId::ClearPhoneSearch | ButtonId::Desktop(DesktopCommand::DropDown)
        )) {
            self.mod_search_focused = false;
        }
        if !std::mem::take(&mut self.library.keyed) {
            self.library.focus = id.filter(|id| self.desktop && id.is_text_input()).map(|id| (id, 0));
        }
        if self.phone_cover_open() { return id.and_then(|id| self.edit_icon(id)); }
        if let Some(frame) = self.phone_settings_sheet.frame() {
            if frame.opening && frame.outside(ui.cursor) {
                self.close_phone_settings_sheet(frame.kind);
                return None;
            }
            if !frame.actionable() { return None; }
            use phone_settings_sheet::Kind;
            match (frame.kind, id) {
                (Kind::Health, Some(ButtonId::CloseHealthModal)) |
                (Kind::Language, Some(ButtonId::CloseLanguagePicker)) |
                (Kind::ModDetails, Some(ButtonId::CloseModDetails)) |
                (Kind::GameLog, Some(ButtonId::CloseLog)) => self.close_phone_settings_sheet(frame.kind),
                (Kind::ModDetails, Some(ButtonId::AddDetailsMod)) => self.add_details_mod(),
                (Kind::GameLog, Some(id @ (ButtonId::ToggleLogSearch | ButtonId::FocusLogSearch
                    | ButtonId::LogLevel(_) | ButtonId::CopyLog))) => return self.handle_button(id),
                (Kind::Health, Some(ButtonId::ExportDiagnostics)) => return self.request_diagnostics_export(),
                (Kind::Language, Some(id @ ButtonId::SelectLanguage(_))) => return self.handle_button(id),
                _ => {}
            }
            return None;
        }
        if self.phone_imported.is_some() || matches!(id, Some(ButtonId::PhoneImported(_))) {
            return self.click_phone_imported(id, ui.w, ui.h);
        }
        if let Some(flow) = &mut self.phone_profile_create {
            if let Some(ButtonId::PhoneProfileCreate(command)) = id {
                return self.handle_phone_profile_create(command);
            }
            if flow.tapped_outside(ui.cursor) && !flow.dismiss(self.motion.on.get()) {
                self.phone_profile_create = None;
            }
            return None;
        }
        if id == Some(ButtonId::PhoneProfileCreate(phone_profile_create::Command::Open)) {
            return self.handle_phone_profile_create(phone_profile_create::Command::Open);
        }
        if self.phone_accounts_bounds.get().is_some() || self.phone_accounts_block_input() {
            return self.click_phone_accounts(id, ui.cursor);
        }
        if self.phone_updates.is_open() {
            return self.click_phone_updates(id, ui.cursor);
        }
        if self.announcement_menu_open && let Some((x, y, w, h)) = self.announcement_sheet_bounds.get() {
            self.announcement_sheet_drag = None;
            match id {
                Some(action @ (ButtonId::ReleaseNotes | ButtonId::OpenLiveAnnouncement | ButtonId::OpenReleaseAnnouncement)) =>
                    return self.handle_button(action),
                Some(ButtonId::PhoneUpdates(phone_updates::Command::Open)) => {
                    self.announcement_menu_open = false;
                    self.phone_updates.open();
                }
                _ if !(x..x + w).contains(&ui.cursor.0) || !(y..y + h).contains(&ui.cursor.1) => {
                    self.announcement_menu_open = false;
                }
                _ => {}
            }
            return None;
        }
        if id == Some(ButtonId::OpenPhoneAccountDrawer) {
            self.phone_accounts.open(Instant::now(), self.motion.on.get());
            return None;
        }
        if self.desktop
            && let Some(id @ (ButtonId::OpenInstalledPackMenu(_) | ButtonId::PhoneModAction(_))) = id
            && self.game_holds(id)
        {
            return None;
        }
        if self.click_installed_pack_menu(id, ui.cursor, (ui.w, ui.h)) { return None; }
        if self.phone_installed_actions_open() || matches!(id, Some(ButtonId::PhoneModAction(_))) {
            self.click_phone_mod_action(id, ui.cursor, (ui.w, ui.h));
            return None;
        }
        self.library.menu_anchor = ui.cursor;
        self.library.model_focused =
            (self.desktop || self.route == Route::Skins) && self.over_preview(ui.cursor);
        let Some(id) = id else {
            if let Some(sheet) = &self.detail_add {
                if sheet.tapped_outside(ui.cursor) {
                    self.detail_add = None;
                }
                return None;
            }
            if !self.desktop && (self.wardrobe_open || self.cape_modal_open) {
                self.dismiss_phone_sheet_at(ui.cursor);
                return None;
            }
            if std::mem::take(&mut self.announcement_menu_open) { return None; }
            // Menus consume the entire click. Never pass an outside click through to Play.
            if self.installed_import_open || self.installed_sort_open {
                self.installed_import_open = false;
                self.installed_sort_open = false;
                return None;
            }
            let inside = self.library.menu_bounds.get().is_some_and(|(x, y, w, h)| {
                (x..x+w).contains(&ui.cursor.0) && (y..y+h).contains(&ui.cursor.1)
            });
            if !inside && self.library.menu.take().is_none() && self.desktop && !self.cape_modal_open {
                if self.wardrobe_open {
                    self.handle_button(ButtonId::CloseWardrobe);
                } else if self.route == Route::AccountSwitcher {
                    self.navigate(ButtonId::SettingsBack);
                }
            }
            if let Some(search) = &mut self.phone_profile_search {
                search.focused = false;
            }
            self.library.search_focused = false;
            return None;
        };
        if self.game_holds(id) {
            return None;
        }
        if let ButtonId::UseInlineCape(index) = id {
            if self.portrait_skin_page(ui.w, ui.h) {
                self.apply_inline_cape(index);
            }
            return None;
        }
        if id == ButtonId::ProfileOptions && ui.w < ui.h && self.android_add_sheet_enabled()
            && self.route == Route::Home && self.profile_detail
        {
            self.open_portrait_profile_options((ui.w, ui.h));
            return None;
        }
        if id == ButtonId::EditIcon && ui.w < ui.h && self.android_add_sheet_enabled()
            && self.route == Route::Home && self.profile_detail
        {
            self.open_phone_cover();
            return None;
        }
        if let ButtonId::PhoneDetail(command) = id {
            return self.handle_phone_detail(command, (ui.w, ui.h));
        }
        if let ButtonId::Discover(kind) = id
            && self.open_phone_discovery_catalogue(kind)
        {
            return None;
        }
        // Capture portrait at entry. Resizing the window for the IME is not a rotation
        // and must never swap the page back to the small inline desktop-style input.
        if id == ButtonId::ToggleProfileSearch && self.enter_phone_profile_search(ui.w, ui.h) {
            return None;
        }
        // Extremely short portrait canvases use the compact toolbar, whose
        // untyped SearchInstalled action would otherwise open the inline album field.
        if id == ButtonId::SearchInstalled && ui.h > ui.w && self.android_add_sheet_enabled()
            && self.route == Route::Home && self.profile_detail
        {
            self.enter_phone_installed(false);
            return None;
        }
        if matches!(id, ButtonId::SearchInstalled | ButtonId::FocusInstalledSearch)
            && self.android_add_sheet_enabled() && self.route == Route::Home && self.profile_detail
        {
            if !self.installed_search_focused {
                self.installed_search_uses_android_ime = ui.w < ui.h;
                self.installed_search_ime_generation = self.installed_search_ime_generation.wrapping_add(1);
            }
        }
        self.navigate(id)
    }

    /// While a game runs a PC's window stays open for looking around; what could change the game has
    /// to wait for its end. True when `id` is dealt with here.
    fn game_holds(&mut self, id: ButtonId) -> bool {
        if self.running_since.is_none() || self.desktop && id.looks_around() {
            return false;
        }
        if id == ButtonId::StopGame {
            self.stop_pending |= !self.stop_sent;
            self.stop_sent = true;
        } else if self.desktop {
            self.held_by_game = Some(Instant::now());
        }
        true
    }

    // Record top-level clicks once. Nested actions (e.g. Search opening Mods)
    // and transient dialogs do not add intermediate pages to the history.
    fn navigate(&mut self, id: ButtonId) -> Option<Action> {
        if !self.desktop || self.catalog_open || self.route == Route::AccountSwitcher {
            return self.handle_button(id);
        }
        if id == ButtonId::SettingsBack && self.history_pos > 0 {
            return self.handle_button(ButtonId::DesktopHistory(false));
        }
        let before = self.desktop_page();
        let action = self.handle_button(id);
        if self.route != Route::AccountSwitcher
            && !self.catalog_open
            && !matches!(id, ButtonId::DesktopHistory(_) | ButtonId::Desktop(DesktopCommand::CloseStudio))
            && self.desktop_page() != before
        {
            self.history.truncate(self.history_pos);
            if self.history.len() == 64 {
                self.history.remove(0);
            }
            self.history.push(before);
            self.history_pos = self.history.len();
        }
        action
    }

    /// The page on the screen: behind the PC's accounts window the one it was opened on.
    fn page_shown(&self) -> Route {
        if self.desktop && self.route == Route::AccountSwitcher { self.account_origin } else { self.route }
    }

    fn on_home(&self) -> bool {
        self.desktop_feed && self.page_shown() == Route::Home
    }

    fn desktop_full_page(&self, setup: &Setup) -> bool {
        self.desktop && ((self.page_shown() == Route::Skins && !self.library.profile_overview)
            || self.install_modal_open && matches!(setup, Setup::Running(_) | Setup::Failed { .. }))
    }

    fn desktop_page(&self) -> (Route, bool) {
        (self.route, match self.route {
            Route::Home => self.desktop_feed,
            Route::Mods => self.browsing,
            Route::Skins => self.library.profile_overview,
            _ => false,
        })
    }

    /// Honor only shortcuts whose matching button is currently interactive.
    pub fn search_shortcut(&mut self) {
        if self.desktop
            && self.library.menu.is_none()
            && self.route != Route::AccountSwitcher
            && !self.catalog_open
            && !self.installed_import_open
            && !self.installed_sort_open
            && !self.is_onboarding(&self.backend.accounts())
            && !self.log_open
            && !self.install_modal_open
            && !self.profile_popup_open
            && !self.wardrobe_open
            && !self.health_modal_open
            && !self.updates_open
            && !self.cape_modal_open
            && self.icon_editor.is_none()
            && self.mod_details.is_none()
            && self.confirm_remove_profile.is_none()
            && !self.confirm_free_space
            && !self.language_popup_open
            && self.pending_open.is_none()
            && self.profile_rename.is_none()
        {
            self.navigate(ButtonId::SearchLibrary);
        }
    }

    /// Layout and the Profiles header share this choice. Search wins even if a
    /// stale catalogue/focus flag survives an older route.
    fn mods_presentation(&self) -> ModsPresentation {
        if self.browsing {
            return ModsPresentation::Search;
        }
        #[cfg(target_os = "android")]
        {
            ModsPresentation::Profiles
        }
        #[cfg(not(target_os = "android"))]
        {
            if !self.desktop && !self.mod_search_focused && !self.legacy_mods {
                ModsPresentation::Profiles
            } else {
                ModsPresentation::LegacyCatalogue
            }
        }
    }

    /// The phone's Profiles page: Mods, but neither Search nor the content view.
    fn profiles_page(&self) -> bool {
        self.route == Route::Mods && self.mods_presentation() == ModsPresentation::Profiles
    }

    fn desktop_catalogue_visible(&self) -> bool {
        #[cfg(target_os = "android")]
        {
            false
        }
        #[cfg(not(target_os = "android"))]
        {
            self.desktop && self.catalog_open && self.route == Route::Mods
        }
    }

    fn open_content(&mut self, content: ProfileContent) {
        self.legacy_mods = false;
        self.browsing = false;
        self.catalog_open = false;
        self.profile_popup_open = false;
        self.confirm_remove_profile = None;
        self.profile_rename = None;
        self.mods_profile_id = Some(self.backend.selected_profile());
        self.route = Route::Mods;
        self.handle_button(ButtonId::SelectProfileContent(content));
    }

    fn close_game_log(&mut self) {
        self.log_open = false;
        self.log_search_open = false;
        self.log_search_focused = false;
        self.log_copied = false;
        self.log_query.clear();
    }

    fn handle_button(&mut self, id: ButtonId) -> Option<Action> {
        if self.desktop_form_cover_picking() { return None; }
        if self.desktop && self.install_modal_open && matches!(id, ButtonId::GoHome | ButtonId::SearchLibrary
            | ButtonId::FocusModSearch | ButtonId::OpenSettings | ButtonId::OpenSkins
            | ButtonId::Desktop(DesktopCommand::ExpandWardrobe | DesktopCommand::Profile)) {
            self.install_modal_open = false;
        }
        if self.desktop && matches!(id, ButtonId::GoHome | ButtonId::SearchLibrary | ButtonId::FocusModSearch
            | ButtonId::SelectProfile(_) | ButtonId::OpenActiveProfile | ButtonId::DesktopHistory(_)
            | ButtonId::OpenSettings | ButtonId::Desktop(DesktopCommand::Profile))
        {
            self.library.maximized = false;
        }
        if let ButtonId::FirstDownload(command) = id {
            return self.handle_first_download(command);
        }
        // Typed Android Search rows and keyboard activation must open the same details.
        // Normalize before any route/IME cleanup so a result tap never enters Discover.
        let id = match id {
            ButtonId::FindProject(ProfileContent::Mods, index)
                if self.android_add_sheet_enabled() && self.phone_browsing() =>
            {
                ButtonId::OpenRegistryModDetails(index)
            }
            id => id,
        };
        if self.phone_cover_open() { return self.edit_icon(id); }
        if self.finish_phone_account_add() { return None; }
        if matches!(id, ButtonId::CancelSignIn | ButtonId::RetrySignIn) && self.adding_account
            && self.android_account_ui() && !matches!((id, self.visible_sign_in()),
                (_, SignIn::Failed(_)) | (ButtonId::CancelSignIn, SignIn::Starting | SignIn::Code { .. }))
        {
            return None; // A stale control must not cancel or retry a background restore.
        }
        if id == ButtonId::AddAccount && self.android_account_ui()
            && self.backend.accounts().len() >= phone_account::MAX_ACCOUNTS
        {
            return None; // Reject a stale Add hit before any route, search or form cleanup.
        }
        if id == ButtonId::SettingsBack && self.android_login_settings_active() {
            // Before generic button cleanup: backing out must not tear down a hidden auth form.
            if !self.close_android_login_settings_child() {
                self.route = self.previous_page;
            }
            return None;
        }
        self.sync_language();
        match id {
            ButtonId::OpenPhoneInstalledFromToolbar => { self.enter_phone_installed(false); return None; }
            ButtonId::OpenPhoneInstalled => { self.enter_phone_installed(true); return None; }
            ButtonId::BackPhoneInstalled => { self.leave_phone_installed(); return None; }
            ButtonId::FocusInstalledSearch if self.phone_installed.is_some() => {
                self.focus_phone_installed();
                return None;
            }
            ButtonId::GoHome | ButtonId::SearchLibrary | ButtonId::OpenMods | ButtonId::OpenSkins
            | ButtonId::OpenActiveProfile | ButtonId::SelectProfile(_) => {
                self.leave_phone_installed();
                self.phone_installed_reveal = phone_installed_search::Reveal::default();
            }
            _ => {}
        }
        if let ButtonId::DetailAdd(command) = id {
            return if self.desktop { self.handle_add_panel(command) } else { self.handle_detail_add(command) };
        }
        // Other destinations may leave Search; Add is an overlay and must return to the same draft.
        if self.phone_profile_search.is_some() {
            match id {
                ButtonId::ToggleProfileSearch | ButtonId::OpenMods => {
                    self.leave_phone_profile_search();
                    return None;
                }
                ButtonId::FocusProfileSearch | ButtonId::ClearProfileSearch | ButtonId::SelectProfile(_) => {}
                ButtonId::OpenActiveProfile | ButtonId::OpenLog | ButtonId::CloseLog
                | ButtonId::ToggleLogSearch | ButtonId::FocusLogSearch | ButtonId::CopyLog
                | ButtonId::LogLevel(_) | ButtonId::ViewInstallScreen | ButtonId::InstallSelected
                | ButtonId::CloseInstallModal | ButtonId::RetrySetup | ButtonId::CancelSetup => {
                    self.release_android_profile_search_ime();
                }
                _ => { self.leave_phone_profile_search(); }
            }
        }
        if self.handle_android_home_mod_details(id) {
            return None;
        }
        if let ButtonId::FindProject(kind @ (ProfileContent::Packs | ProfileContent::Shaders), index) = id
            && self.open_phone_discovery_pack(kind, index)
        {
            return None;
        }
        if let ButtonId::PhoneProfileCreate(command) = id {
            return self.handle_phone_profile_create(command);
        }
        if id == ButtonId::OpenNewProfile && self.android_typed_create_enabled() {
            return self.handle_phone_profile_create(phone_profile_create::Command::Open);
        }
        self.detail_add = None;
        let previous_menu = self.library.menu.take();
        let profiles_visit = (matches!(id, ButtonId::SelectProfile(_))
            && self.profiles_page() && !self.profile_popup_open && !self.library.search_open
            && self.phone_profiles_mode.measured.get().is_some())
            .then(|| (self.library.filter, self.feed_scroll.get().min(self.feed_limit.get())));
        if self.phone_browsing()
            && !matches!(id, ButtonId::FocusModSearch | ButtonId::ClearPhoneSearch | ButtonId::SubmitModSearch)
        {
            self.mod_search_focused = false;
        }
        self.library.model_focused = false;
        self.panel_drag = false;
        self.library.search_focused = id == ButtonId::FocusProfileSearch;
        if !self.desktop && self.library.search_open
            && !matches!(id, ButtonId::FocusProfileSearch | ButtonId::ToggleProfileSearch
                | ButtonId::FilterProfiles(_) | ButtonId::LibrarySort | ButtonId::ChooseLibrarySort(_)
                | ButtonId::ToggleProfilesGrid) {
            self.close_profile_search();
        }
        if id == ButtonId::OpenAccountSwitcher && self.route != Route::AccountSwitcher {
            self.account_origin = self.route;
        }
        if id == ButtonId::OpenSettings
            && self.route == Route::AccountSwitcher
            && self.account_origin != Route::Settings
        {
            self.previous_page = self.account_origin;
        }
        if id == ButtonId::OpenSettings
            && !matches!(self.route, Route::Settings | Route::AccountSwitcher)
        {
            self.previous_page = self.route;
        }
        if self.adding_account && !self.android_account_ui()
            && self.backend.accounts().len() > self.accounts_before_add
        {
            self.adding_account = false;
            self.phone_accounts_add_origin = None;
            self.auth_form = None;
        }
        self.settings_filter_focused = id == ButtonId::FocusSettingsFilter;
        // A tap anywhere else keeps the name being typed on a Mods tab.
        if !matches!(id, ButtonId::FocusRenameInput | ButtonId::SaveRenameProfile)
            && let Some((tab, name)) = self.profile_rename.take()
            && !name.trim().is_empty()
            && let Err(err) = self.backend.rename_profile(&tab, name.trim())
        {
            self.mods_error = Some(err);
        }
        // A tap anywhere else keeps the game's arguments typed so far.
        if self.game_args_focused && id != ButtonId::FocusGameArgs {
            self.save_game_args();
        }
        // Any other tap answers "Free up space?" with no.
        self.confirm_free_space = matches!(id, ButtonId::FreeSpace | ButtonId::ConfirmFreeSpace);
        if !matches!(
            id,
            ButtonId::ToggleLanguagePicker
                | ButtonId::LanguageScrollUp
                | ButtonId::LanguageScrollDown
        ) {
            self.language_popup_open = false;
        }
        if !matches!(id, ButtonId::OpenHealthModal | ButtonId::ExportDiagnostics) {
            self.health_modal_open = false;
        }
        self.updates_open = matches!(id, ButtonId::OpenUpdates | ButtonId::CheckUpdates);
        if !matches!(
            id,
            ButtonId::OpenCapes
                | ButtonId::RetryCapes
                | ButtonId::CapePage(_)
                | ButtonId::UseCape(_)
                | ButtonId::TurnPhoneCape
                | ButtonId::ApplyPhoneCape
        ) {
            self.cape_modal_open = false;
        }
        self.mod_details = None;
        if !matches!(
            id,
            ButtonId::InstallSelected | ButtonId::ViewInstallScreen | ButtonId::RetrySetup
        ) {
            self.install_modal_open = false;
        }
        self.log_copied = false;
        let import_from_detail = self.installed_import_open && matches!(id, ButtonId::ImportFile(_));
        self.installed_import_open = id == ButtonId::OpenInstalledImport;
        if id != ButtonId::SortContents {
            self.installed_sort_open = false;
        }
        if !matches!(id, ButtonId::SearchInstalled | ButtonId::FocusInstalledSearch) {
            self.installed_search_focused = false;
        }
        if matches!(
            id,
            ButtonId::SearchLibrary
                | ButtonId::GoHome
                | ButtonId::OpenMods
                | ButtonId::SelectProfile(_)
                | ButtonId::SelectProfileContent(_)
        ) {
            self.installed_search = None;
        }
        if !matches!(id, ButtonId::ToggleLogSearch | ButtonId::FocusLogSearch) {
            self.log_search_focused = false;
        }

        match id {
            // Dedicated portrait search buttons were handled before modal/routing fallbacks.
            ButtonId::OpenPhoneInstalledFromToolbar | ButtonId::OpenPhoneInstalled | ButtonId::BackPhoneInstalled => return None,
            ButtonId::Desktop(DesktopCommand::Website) => return Some(Action::OpenUrl(WEBSITE.into())),
            ButtonId::Desktop(DesktopCommand::Discord) => return Some(auth::meridian_discord_action()),
            ButtonId::Desktop(DesktopCommand::FormCover) if self.desktop
                && matches!(&previous_menu, Some(DesktopMenu::ProfileForm { id: None, .. })) =>
            {
                return self.pick_new_profile_cover(previous_menu);
            }
            ButtonId::Desktop(DesktopCommand::ShareProfile) => {
                if let Some(DesktopMenu::Profile { id, .. }) = previous_menu {
                    return self.desktop_profile_link_action(&id,
                        !cfg!(feature = "offline-qa") && crate::launcher_backend::profile_recipe::desktop_links_enabled());
                }
            }
            ButtonId::Desktop(command) => self.desktop_command(command, previous_menu),
            ButtonId::ProfileOptions => self.active_profile_menu(),
            ButtonId::OpenInstalledPackMenu(_) | ButtonId::AskRemoveInstalledPack
            | ButtonId::ConfirmRemoveInstalledPack | ButtonId::CancelInstalledPackMenu => {},
            ButtonId::PhoneDetail(_) | ButtonId::PhoneModAction(_) | ButtonId::PhoneImported(_) => {} // Viewport-scoped; handled in click.
            ButtonId::ToggleProfileSearch => {
                if self.library.search_open {
                    self.close_profile_search();
                } else {
                    self.mod_search_focused = false;
                    self.library.search_open = true;
                    self.library.search_focused = true;
                    self.reset_profile_scroll();
                }
            }
            ButtonId::FocusProfileSearch | ButtonId::ClearProfileSearch => {
                self.mod_search_focused = false;
                if let Some(search) = &mut self.phone_profile_search {
                    self.library.search_focused = false;
                    search.focused = true;
                    if id == ButtonId::ClearProfileSearch {
                        search.query.clear();
                        self.feed_scroll.set(0.0);
                    }
                }
            }
            ButtonId::StopGame => return None,
            ButtonId::DesktopHistory(forward) => {
                if self.install_modal_open {
                    self.install_modal_open = false;
                    return None;
                }
                let restore = if !forward && self.route == Route::Skins && !self.library.profile_overview {
                    self.library.studio_return.take()
                } else { None };
                let pos = if forward {
                    self.history_pos
                } else {
                    self.history_pos.checked_sub(1)?
                };
                // Swap the current page into the traversed slot for the reverse trip.
                let current = self.desktop_page();
                let (route, alternate) = std::mem::replace(self.history.get_mut(pos)?, current);
                self.history_pos = pos + usize::from(forward);
                let target = match route {
                    Route::Home => ButtonId::GoHome,
                    Route::Mods if alternate => ButtonId::SearchLibrary,
                    Route::Mods => ButtonId::OpenMods,
                    Route::Skins if alternate => ButtonId::Desktop(DesktopCommand::Profile),
                    Route::Skins => ButtonId::OpenSkins,
                    Route::Settings => ButtonId::OpenSettings,
                    Route::AccountSwitcher => return None,
                };
                self.handle_button(target);
                if route == Route::Home {
                    self.desktop_feed = alternate;
                }
                if let Some((scroll, maximized, filter, query)) = restore {
                    self.feed_scroll.set(scroll);
                    self.library.maximized = maximized;
                    self.feed_filter = filter;
                    self.mod_search_query = query;
                }
            }
            ButtonId::FeedFilter(filter) => {
                if self.feed_filter != filter {
                    self.feed_filter = filter;
                    self.feed_scroll.set(0.0);
                }
            }
            ButtonId::FilterProfiles(filter) => {
                self.library.filter = filter;
                self.reset_profile_scroll();
            }
            ButtonId::LibrarySort if self.profiles_page() && self.android_add_sheet_enabled() => {
                self.installed_sort_open = true;
            }
            ButtonId::LibrarySort => self.library.menu = Some(DesktopMenu::Sort),
            ButtonId::ToggleProfilesGrid if self.desktop && self.library.maximized => {
                self.library.maximized_list = !self.library.maximized_list;
                self.library.scroll.set(0.0);
            }
            ButtonId::ToggleProfilesGrid => {
                if self.profiles_page()
                    && let Some(shifted) = self.phone_profiles_mode.toggle(
                        self.feed_scroll.get().min(self.feed_limit.get()),
                    )
                {
                    self.feed_scroll.set(shifted);
                }
            }
            ButtonId::ChooseLibrarySort(order) => {
                self.library.order = order;
                self.reset_profile_scroll();
            }
            ButtonId::SortContents => {
                self.installed_sort_open = !self.installed_sort_open;
            }
            ButtonId::CloseInstalledSort | ButtonId::OpenInstalledImport | ButtonId::CloseInstalledImport => {}
            ButtonId::SetInstalledOrder(order) => {
                self.installed_order = order;
                self.mods_list_page = 0;
            }
            ButtonId::ToggleInstalledEnabled => {
                self.installed_enabled_only = !self.installed_enabled_only;
                self.mods_list_page = 0;
            }
            ButtonId::PinProfile(i) => {
                if let Some(profile) = self.backend.profiles().get(i) {
                    self.pin(&profile.id);
                }
            }
            ButtonId::FlipPortraitSkinSlots => return self.phone_skin_action(id),
            ButtonId::SkinSlot(_)
            | ButtonId::PickSkin
            | ButtonId::SkinArms(_)
            | ButtonId::UseSkin
            | ButtonId::EditSkin
            | ButtonId::CloseWardrobe
            | ButtonId::CycleSkin(_) if !self.desktop => return self.phone_skin_action(id),
            ButtonId::EditSkin => {
                self.wardrobe_open = true;
                if !self.skin_slim_edited && let Some(account) = self.backend.account()
                    && let Some(slot) = &self.backend.skin_slots(&account)[self.skin_slot]
                {
                    self.skin_slim = slot.slim;
                }
                self.mod_search_focused = false;
                if matches!(self.backend.account(), Some(Account::Microsoft { .. }))
                    && matches!(self.backend.capes(), CapeState::Idle)
                {
                    self.backend.load_capes();
                }
            }
            ButtonId::CloseWardrobe => {
                // Neither Done, X nor Escape discards an in-flight or failed local write.
                if !self.skin_uploading && !self.skin_retry {
                    self.wardrobe_open = false;
                    self.panel_drag = false;
                    self.sync_skin_account();
                }
            }
            ButtonId::ResetSkinView => self.reset_preview_view(),
            ButtonId::CycleSkin(right) => {
                if self.skin_uploading || self.skin_retry || self.desktop_skin_picker.is_some() { return None; }
                if let Some(account) = self.backend.account() {
                    let slots = self.backend.skin_slots(&account);
                    for step in 1..SKIN_SLOTS {
                        let i = (self.skin_slot + if right { step } else { SKIN_SLOTS - step }) % SKIN_SLOTS;
                        if let Some(slot) = &slots[i] {
                            self.skin_slot = i;
                            self.skin_slim = slot.slim;
                            self.skin_slim_edited = false;
                            self.skin_pick = None;
                            self.skin_error = None;
                            break;
                        }
                    }
                }
            }
            ButtonId::SettingsBack => {
                if self.route == Route::Settings && self.phone_settings.portrait.get() {
                    if self.phone_settings.filter_open {
                        self.phone_settings.filter_open = false;
                        self.settings_filter.clear();
                        self.settings_scroll = self.phone_settings.filter_return_scroll;
                        return None;
                    }
                    if self.phone_settings.files_shortcut {
                        self.phone_settings.reset();
                        self.settings_scroll = 0.0;
                    } else if let Some(scroll) = self.phone_settings.leave_section() {
                        self.settings_scroll = scroll;
                        return None;
                    }
                }
                self.route = if self.route == Route::AccountSwitcher {
                    self.account_origin
                } else {
                    self.previous_page
                };
            }
            ButtonId::GoHome => {
                if !self.catalog_open {
                    self.desktop_feed = self.desktop;
                    self.feed_filter = None;
                    self.feed_scroll.set(0.0);
                    self.player_origin = None;
                }
                self.profile_detail = false;
                self.legacy_mods = false;
                self.catalog_open = false;
                self.mods_profile_id = Some(self.backend.selected_profile());
                self.refresh_pack_view();
                self.profile_popup_open = false;
                self.confirm_remove_profile = None;
                self.profile_rename = None;
                self.mod_search_focused = false;
                self.route = Route::Home;
            }
            ButtonId::ToggleLanguagePicker => {
                self.language_popup_open = !self.language_popup_open;
                if self.language_popup_open {
                    self.language_scroll = self.backend.language().index().saturating_sub(2);
                    self.language_fraction = 0.0;
                }
            }
            ButtonId::CloseLanguagePicker => {
                self.language_popup_open = false;
            }
            // A tap on the list's scrollbar track: a controller's pointer cannot drag.
            ButtonId::LanguageScrollUp => {
                let max_scroll = self.scroll_max.get();
                self.language_scroll = self.language_scroll.min(max_scroll).saturating_sub(4);
                self.language_fraction = 0.0;
            }
            ButtonId::LanguageScrollDown => {
                let max_scroll = self.scroll_max.get();
                self.language_scroll = (self.language_scroll + 4).min(max_scroll);
                self.language_fraction = 0.0;
            }
            ButtonId::SelectLanguage(idx) => {
                if let Some(&lang) = Language::ALL.get(idx)
                    && (ui_theme::system_launcher_text() || lang.bundled_font_supported() || self.pack_font_ready.get())
                {
                    self.backend.set_language(lang);
                    self.sync_language();
                }
            }
            ButtonId::ToggleProfilePicker => {
                self.confirm_remove_profile = None;
                self.profile_rename = None;
                self.mod_search_focused = false;
                self.profile_popup_open = !self.profile_popup_open;
                if self.profile_popup_open {
                    let (_, _, sel_idx) = self.selected_profile_snapshot();
                    self.profile_scroll = sel_idx.saturating_sub(2);
                    self.profile_fraction = 0.0;
                }
            }
            ButtonId::CloseProfilePopup => {
                self.profile_popup_open = false;
            }
            ButtonId::FreeSpace | ButtonId::CancelFreeSpace => {}
            ButtonId::ConfirmFreeSpace => {
                self.confirm_free_space = false;
                self.freed = Some(self.backend.free_space());
            }
            ButtonId::OpenLoginSettingsPicker(picker) => {
                if self.android_login_settings_active() {
                    self.login_settings_picker = Some(picker);
                    self.login_settings_return_scroll = self.settings_scroll;
                    self.settings_scroll = 0.0;
                }
            }
            ButtonId::SelectTheme(i) => {
                if let Some(&(name, _)) = palette::THEMES.get(i) {
                    self.theme = i;
                    if let Some(dir) = &self.prefs_dir {
                        ui_theme::set_preference(dir, THEME_KEY, Some(name));
                    }
                    if self.login_settings_picker == Some(login_settings::Picker::Theme)
                        && self.android_login_settings_active()
                    {
                        self.close_android_login_settings_child();
                    }
                }
            }
            ButtonId::ToggleAnimations => {
                let on = !self.motion.on.get();
                self.motion.on.set(on);
                if let Some(dir) = &self.prefs_dir {
                    ui_theme::set_preference(
                        dir,
                        ANIMATIONS_KEY,
                        Some(if on { "on" } else { "off" }),
                    );
                }
            }
            ButtonId::ToggleLauncherFont => {
                let next = !ui_theme::pixel_font();
                if let Some(dir) = &self.prefs_dir {
                    ui_theme::save_pixel_font_pref(dir, next);
                } else {
                    ui_theme::set_pixel_font(next);
                }
                if self.login_settings_picker == Some(login_settings::Picker::Font)
                    && self.android_login_settings_active()
                {
                    self.close_android_login_settings_child();
                }
            }
            ButtonId::ViewInstallScreen => {
                self.profile_popup_open = false;
                self.confirm_remove_profile = None;
                self.profile_rename = None;
                if matches!(
                    self.backend.setup(),
                    Setup::Running(_) | Setup::Failed { .. }
                ) {
                    self.install_modal_open = true;
                }
            }
            ButtonId::FirstDownload(_) => unreachable!("first-download controls are handled before cleanup"),
            ButtonId::CloseInstallModal => {
                self.install_modal_open = false;
            }
            ButtonId::OpenHealthModal => {
                self.health_modal_open = true;
            }
            ButtonId::CloseHealthModal => {
                self.health_modal_open = false;
            }
            #[cfg(windows)]
            ButtonId::RestartUpdate => {
                if self.desktop && self.desktop_update.ready() && !self.moving() && self.running_since.is_none() {
                    match self.desktop_update.stager.restart() {
                        Ok(()) => return Some(Action::Quit),
                        Err(error) => self.desktop_update.error = Some(error),
                    }
                }
                self.updates_open = true;
            }
            ButtonId::CheckUpdates => {
                #[cfg(windows)]
                self.desktop_update.retry();
                if !cfg!(all(target_os = "android", feature = "offline-qa")) {
                    self.updates.check();
                } else {
                    self.note("Offline QA: update checks are disabled.");
                }
            }
            ButtonId::OpenUpdates | ButtonId::CloseUpdates => {}
            ButtonId::OpenReleasePage => {
                if let UpdateState::Available(offer) = self.updates.state() {
                    return Some(Action::OpenUrl(offer.url));
                }
            }
            ButtonId::UseInlineCape(_) => {} // Portrait viewport-scoped; handled in click.
            ButtonId::OpenCapes
            | ButtonId::CloseCapes
            | ButtonId::UseCape(_) if !self.desktop => self.phone_cape_action(id),
            ButtonId::TurnPhoneCape | ButtonId::ApplyPhoneCape => {
                if !self.desktop {
                    self.phone_cape_action(id);
                }
            }
            ButtonId::OpenCapes => {
                if matches!(self.backend.account(), Some(Account::Microsoft { .. })) {
                    self.cape_modal_open = true;
                    self.cape_page = 0;
                    if matches!(self.backend.capes(), CapeState::Idle) {
                        self.backend.load_capes();
                    }
                }
            }
            ButtonId::CloseCapes => self.cape_modal_open = false,
            ButtonId::RetryCapes => self.backend.load_capes(),
            ButtonId::CapePage(next) => {
                self.cape_page = if next {
                    self.cape_page.saturating_add(1)
                } else {
                    self.cape_page.saturating_sub(1)
                };
            }
            ButtonId::UseCape(index) => {
                if self.skin_uploading || self.skin_retry || self.desktop_skin_picker.is_some() { return None; }
                if let CapeState::Ready(capes) = self.backend.capes() {
                    let selection = match index {
                        Some(index) => capes
                            .get(index)
                            .filter(|cape| !cape.active)
                            .map(|cape| Some(cape.id.clone())),
                        None if capes.iter().any(|cape| cape.active) => Some(None),
                        None => None,
                    };
                    if let Some(selection) = selection {
                        self.play_with_last_appearance = false;
                        self.skin_error = self.backend.use_cape(selection).err();
                        if self.skin_error.is_some() {
                            self.cape_modal_open = false;
                        }
                    }
                }
            }
            // What the player sees counts: a narrow window closes a panel by itself.
            ButtonId::ToggleLibrary => {
                // While sliding, reverse the requested end state rather than
                // inferring that state from a fractional width.
                let open = if self.library.width_slide.get().is_some() {
                    self.library.collapsed
                } else {
                    self.library.layout.get().map_or(self.library.collapsed, |d| d.library == shell::RAIL)
                };
                self.show_panel(0, open);
            }
            ButtonId::ToggleWardrobe => self.show_panel(1, self.library.layout.get().map_or(self.library.hidden, |d| d.reopen)),
            ButtonId::ToggleMobilePanel => {
                self.mobile_panel_hidden = !self.mobile_panel_hidden;
            }
            ButtonId::OpenActiveProfile => {
                // Reopen progress, never re-queue an install or start the game from the title.
                if matches!(self.backend.setup(), Setup::Running(_) | Setup::Failed { .. }) {
                    return self.handle_button(ButtonId::ViewInstallScreen);
                }
                self.open_player_detail();
            }
            ButtonId::BackFromPlayer => self.restore_player_origin(),
            // The PC has its profiles beside every page.
            ButtonId::OpenMods if self.desktop => self.show_panel(0, true),
            ButtonId::OpenMods => {
                // The phone's Profiles list, from the dock or from Detail's back.
                let visit = self.phone_profiles_mode.detail_return.take();
                let returning = self.route == Route::Home && self.profile_detail && self.detail_from_list;
                self.player_origin = None;
                self.profile_detail = false;
                self.feed_scroll.set(0.0);
                self.open_content(ProfileContent::Packs);
                if returning && let Some((filter, scroll)) = visit {
                    self.library.filter = filter;
                    self.feed_scroll.set(scroll);
                }
            }
            ButtonId::OpenSkins => {
                // From the player's page too, which has the same route.
                let opened = std::mem::take(&mut self.library.profile_overview) || self.route != Route::Skins;
                if self.desktop {
                    if opened {
                        self.library.studio_return = Some((self.feed_scroll.get(), self.library.maximized,
                            self.feed_filter, self.mod_search_query.clone()));
                        self.library.studio_skin_anchor = 0;
                    }
                    self.library.maximized = false;
                    self.feed_scroll.set(0.0);
                }
                self.profile_popup_open = false;
                self.confirm_remove_profile = None;
                self.profile_rename = None;
                self.mod_search_focused = false;
                if opened {
                    self.sync_skin_account();
                    if self.desktop { self.library.studio_skin_anchor = self.skin_slot; }
                    if matches!(self.backend.account(), Some(Account::Microsoft { .. })) {
                        self.backend.load_capes();
                    }
                }
                self.route = Route::Skins;
            }
            ButtonId::OpenSettings => {
                self.login_settings_picker = None;
                self.login_settings_return_scroll = 0.0;
                self.settings_filter.clear();
                self.phone_settings.reset();
                self.settings_scroll = 0.0;
                self.profile_popup_open = false;
                self.confirm_remove_profile = None;
                self.profile_rename = None;
                self.mod_search_focused = false;
                self.route = Route::Settings;
            }
            // Android's portrait layer handles these before general route/search cleanup.
            ButtonId::OpenPhoneAccountDrawer | ButtonId::TogglePhoneAccountShelf
            | ButtonId::OpenMeridianDiscord | ButtonId::PhoneUpdates(_) => {}
            ButtonId::OpenAccountSwitcher => {
                self.profile_popup_open = false;
                self.confirm_remove_profile = None;
                self.profile_rename = None;
                self.mod_search_focused = false;
                self.route = if self.route == Route::AccountSwitcher {
                    self.account_origin
                } else {
                    Route::AccountSwitcher
                };
            }
            ButtonId::SignInMicrosoft => {
                self.sign_in_provider = SignInProvider::Microsoft;
                self.auth_form = None;
                self.offline_error = None;
                self.ely_error = None;
                self.clear_ely_secrets();
                self.status_note = None;
                self.code_copied = false;
                self.auth_code_hint = None;
                self.play_with_last_appearance = false;
                self.start_microsoft_auth();
            }
            ButtonId::OpenOfflineEntry => {
                self.auth_view.set(None);
                self.auth_scroll.set(0.0);
                self.drop_stale_sign_in();
                self.ely_error = None;
                self.clear_ely_secrets();
                // A release build without a game owner on the phone: why, at once (the backend
                // refuses the account too).
                self.offline_error =
                    (!self.backend.game_allowed()).then(|| tr(NEEDS_OWNER).to_owned());
                self.auth_form = Some(AuthForm::Offline);
                self.status_note = None;
            }
            ButtonId::OpenElyEntry => {
                self.auth_view.set(None);
                self.auth_scroll.set(0.0);
                self.drop_stale_sign_in();
                self.offline_error = None;
                self.ely_error = (!self.backend.game_allowed()).then(|| tr(NEEDS_OWNER).to_owned());
                self.ely_field = ElyField::Username;
                self.clear_ely_secrets();
                self.auth_form = Some(AuthForm::Ely);
                self.status_note = None;
            }
            ButtonId::CancelAddAccount => {
                if self.phone_add_pending.take().is_some() { self.backend.dismiss_sign_in(); }
                if self.desktop { self.drop_stale_sign_in(); }
                self.adding_account = false;
                self.auth_form = None;
                self.clear_ely_secrets();
                if let Some(origin) = self.phone_accounts_add_origin.take() {
                    self.route = origin;
                    self.phone_accounts.open(Instant::now(), self.motion.on.get());
                } else {
                    self.route = Route::AccountSwitcher;
                }
            }
            ButtonId::FocusOfflineName => {}
            ButtonId::ConfirmOffline => {
                let name = self.offline_name.trim().to_owned();
                self.play_with_last_appearance = false;
                match self.backend.sign_in_offline(&name) {
                    Ok(_) => {
                        self.auth_form = None;
                        self.offline_error = None;
                        self.phone_add_pending = None;
                        self.adding_account = false;
                        self.phone_accounts_add_origin = None;
                        self.status_note = None;
                        self.route = Route::Home;
                    }
                    Err(err) => {
                        self.offline_error = Some(err);
                    }
                }
            }
            ButtonId::CancelOffline => {
                self.auth_form = None;
                self.offline_error = None;
            }
            ButtonId::FocusElyUsername => self.ely_field = ElyField::Username,
            ButtonId::FocusElyPassword => self.ely_field = ElyField::Password,
            ButtonId::FocusElyOtp => self.ely_field = ElyField::Otp,
            ButtonId::ConfirmEly => self.submit_ely(),
            ButtonId::CancelEly => {
                self.auth_form = None;
                self.ely_error = None;
                self.clear_ely_secrets();
            }
            ButtonId::OpenBrowserUrl => {
                if let SignIn::Code { url, code } = self.visible_sign_in() {
                    self.auth_code_hint =
                        Some(trf("Open {url} and enter the code.", &[("url", &url)]));
                    if self.desktop {
                        self.code_copied = true;
                        return Some(Action::OpenSignIn { url, code });
                    }
                    return Some(Action::OpenUrl(url));
                }
            }
            ButtonId::CopySignInCode => {
                if let SignIn::Code { code, .. } = self.visible_sign_in() {
                    self.code_copied = true;
                    if !self.desktop {
                        self.auth_code_hint = Some(tr("Code copied — paste it in your browser.").into());
                    }
                    return Some(Action::CopyText(code));
                }
            }
            ButtonId::CancelSignIn => {
                self.phone_add_failed = false;
                self.phone_add_pending = None;
                self.backend.dismiss_sign_in();
                self.status_note = None;
                self.code_copied = false;
                self.auth_code_hint = None;
                if self.sign_in_provider == SignInProvider::Ely {
                    self.auth_form = Some(AuthForm::Ely);
                    self.ely_error = None;
                    self.clear_ely_secrets();
                }
            }
            ButtonId::RetrySignIn => {
                self.phone_add_failed = false;
                self.status_note = None;
                self.code_copied = false;
                self.auth_code_hint = None;
                self.play_with_last_appearance = false;
                match self.sign_in_provider {
                    SignInProvider::Microsoft => self.start_microsoft_auth(),
                    SignInProvider::Ely => {
                        self.phone_add_pending = None;
                        self.backend.dismiss_sign_in();
                        self.auth_form = Some(AuthForm::Ely);
                        self.ely_field = ElyField::Password;
                        self.ely_error = None;
                        self.clear_ely_secrets();
                    }
                }
            }
            ButtonId::SelectProfile(idx) => {
                if let Some(p) = self.backend.profiles().get(idx) {
                    if let Err(err) = self.backend.select_profile(&p.id) {
                        self.status_note = Some(err);
                        return None;
                    }
                    if self.phone_profile_search.is_some() {
                        // Selection is intentional. The search and its underlying library are
                        // separate return destinations; don't discard the current filter here.
                        self.mods_error = None;
                        self.open_player_detail();
                        self.status_note = None;
                        return None;
                    }
                    self.close_profile_search();
                    self.library.filter = 0;
                    self.mods_list_page = 0;
                    self.mod_registry_page = 0;
                    self.mods_error = None;
                    if self.desktop {
                        self.desktop_feed = false;
                        self.feed_scroll.set(0.0);
                        self.route = Route::Home;
                        self.mod_search_focused = false;
                    }
                    if self.phone_browsing() && !self.profile_popup_open {
                        // A result is a link over Search, not a shortcut from the Home feed.
                        self.open_player_detail();
                        self.status_note = None;
                        return None;
                    }
                    // A row of the phone's Profiles list opens that profile's Detail too.
                    let from_list = self.profiles_page() && !self.profile_popup_open;
                    self.phone_profiles_mode.detail_return = profiles_visit.filter(|_| from_list);
                    if from_list {
                        self.route = Route::Home;
                    }
                    if self.route == Route::Home && !self.profile_popup_open {
                        self.player_origin = None;
                        self.profile_detail = !self.desktop;
                        self.detail_from_list = from_list;
                        self.feed_scroll.set(0.0);
                        self.handle_button(ButtonId::SelectProfileContent(ProfileContent::Packs));
                        self.phone_detail_all.selected = self.android_add_sheet_enabled();
                    } else if self.route == Route::Mods || self.desktop || self.profile_detail {
                        self.mods_profile_id = Some(p.id.clone());
                        self.refresh_pack_view();
                    }
                    self.status_note = None;
                    self.profile_popup_open = false;
                }
            }
            ButtonId::ProfileScrollUp => {
                self.profile_scroll = self.profile_scroll.saturating_sub(1);
                self.profile_fraction = 0.0;
            }
            ButtonId::ProfileScrollDown => {
                let max_idx = self.backend.profiles().len().saturating_sub(1);
                self.profile_scroll = (self.profile_scroll + 1).min(max_idx);
                self.profile_fraction = 0.0;
            }
            ButtonId::InstallSelected => {
                self.profile_popup_open = false;
                let (profiles, sel_id, _) = self.selected_profile_snapshot();
                let setup = self.backend.setup();
                if self.android_add_sheet_enabled() && !self.desktop {
                    if matches!(setup, Setup::Running(_)) {
                        // Reopen the existing job without rebinding it to the selection.
                        self.install_modal_open = true;
                    } else if let Some(profile) = profiles.iter().find(|p| p.id == sel_id) {
                        let launch_setup = self.backend.launch_setup(&setup);
                        let needs_setup = !matches!(launch_setup, Setup::Ready)
                            || matches!(effective_profile_state(profile, launch_setup), ProfileState::Available | ProfileState::Failed(_));
                        if needs_setup {
                            self.request_phone_preparation(profile, false);
                        }
                    }
                    return None;
                }
                self.play_when_ready = self.desktop.then(|| (sel_id.clone(), true));
                // Another game's profile brings its own base files; Vanilla's are no use to it.
                let own_game = self.backend.profile_game(&sel_id) == crate::launcher_backend::engines::MAIN;
                if sel_id == VANILLA || !matches!(setup, Setup::Ready) {
                    if !matches!(setup, Setup::Running(_)) {
                        if self.desktop {
                            self.library.preparation_scroll.set(0.0);
                            self.library.preparation_started.set(Some(Instant::now()));
                        }
                        self.backend.install_profile(if own_game { VANILLA } else { &sel_id });
                        if matches!(self.backend.setup(), Setup::Needed | Setup::Failed { .. }) {
                            self.backend.start_setup();
                        }
                    }
                    self.install_modal_open = true;
                } else if profiles.iter().any(|p| p.id == sel_id) {
                    self.backend.install_profile(&sel_id);
                }
            }
            ButtonId::PlayProfile(i) => {
                let id = self.backend.profiles().get(i)?.id.clone();
                self.select_in_place(i);
                let setup = self.backend.setup();
                if self.backend.selected_profile() == id
                    && let Some(start) = self.launch_control(&setup, self.backend.profiles().get(i))
                {
                    return self.handle_button(start);
                }
            }
            ButtonId::PlaySelected => {
                self.profile_popup_open = false;
                let (profiles, sel_id, _) = self.selected_profile_snapshot();
                let setup = self.backend.setup();
                let launch_setup = self.backend.launch_setup(&setup);
                let ready = matches!(launch_setup, Setup::Ready)
                    && profiles.iter().find(|p| p.id == sel_id).is_some_and(|p| {
                        effective_profile_state(p, launch_setup) == ProfileState::Installed
                    });
                if ready {
                    return Some(Action::Play);
                }
            }
            ButtonId::RetrySetup => {
                self.status_note = None;
                if self.android_add_sheet_enabled() && !self.desktop
                    && let Some(owner) = self.first_download.as_ref().map(|job| job.owner.clone())
                {
                    if let Some(profile) = self.backend.profiles().into_iter().find(|profile| profile.id == owner) {
                        self.request_phone_preparation(&profile, true);
                    } else {
                        self.first_download = None;
                        self.install_modal_open = false;
                        self.status_note = Some(tr("The profile is no longer available.").into());
                    }
                    return None;
                }
                self.play_when_ready = self.desktop.then(|| (self.backend.selected_profile(), true));
                if self.desktop {
                    self.library.preparation_scroll.set(0.0);
                    self.library.preparation_started.set(Some(Instant::now()));
                }
                self.backend.start_setup();
                self.install_modal_open = true;
            }
            ButtonId::CancelSetup => {
                self.play_when_ready = None;
                self.backend.cancel_setup();
                self.install_modal_open = matches!(
                    self.backend.setup(),
                    Setup::Running(_) | Setup::Failed { .. }
                );
            }
            ButtonId::SwitchAccount(idx) => {
                if let Err(err) = self.backend.switch_account(idx) {
                    self.status_note = Some(err);
                } else {
                    self.status_note = None;
                    self.phone_search_query.clear();
                    self.phone_search_filter = None;
                    self.play_with_last_appearance = false;
                    self.phone_accounts.clear();
                    self.sync_skin_account();
                    self.route = Route::Home;
                }
            }
            ButtonId::RemoveAccount(idx) => {
                if self.desktop {
                    self.ask_sign_out(idx);
                } else {
                    self.forget_account(idx);
                }
            }
            ButtonId::AccountsPrev | ButtonId::AccountsNext => {
                turn_page(
                    &mut self.account_page,
                    self.account_pages.get(),
                    !self.desktop,
                    id == ButtonId::AccountsNext,
                );
            }
            ButtonId::AddAccount => {
                self.phone_add_failed = false;
                self.phone_add_pending = None;
                self.accounts_before_add = self.backend.accounts().len();
                self.adding_account = true;
                self.drop_stale_sign_in();
                self.route = Route::Home;
                self.auth_form = None;
                self.offline_error = None;
                self.ely_error = None;
                self.clear_ely_secrets();
            }
            ButtonId::PhoneProfileCreate(_) => unreachable!("handled before Profiles route changes"),
            ButtonId::OpenNewProfile => {
                if self.desktop {
                    self.open_profile_form(None);
                    return None;
                }
                self.catalog_open = false;
                self.profile_popup_open = false;
                if !self.file_busy {
                    self.file_status = None;
                }
                let profiles = self.backend.profiles();
                // "Profile 1", "Profile 2"...: the first name no profile has (its folder is made
                // unique by `profile_id`).
                let name = (1..)
                    .map(|n| format!("Profile {n}"))
                    .find(|name| profiles.iter().all(|p| !p.name.eq_ignore_ascii_case(name)))
                    .unwrap_or_default();
                match self.backend.create_profile(&name, None, &[], crate::launcher_backend::engines::MAIN) {
                    Ok(id) => {
                        let _ = self.backend.select_profile(&id);
                        self.route = Route::Mods;
                        // Its name is typed on the content view's tab.
                        self.legacy_mods = !self.desktop;
                        self.mods_profile_id = Some(id.clone());
                        self.refresh_pack_view();
                        self.mods_list_page = 0;
                        self.mods_error = None;
                        // Its name, ready to type over; tapping away keeps "Profile 1".
                        self.profile_rename = Some((id, String::new()));
                    }
                    Err(err) => self.mods_error = Some(err),
                }
            }
            ButtonId::ModManagerPickProfile(idx) => {
                if let Some(p) = self.backend.profiles().get(idx) {
                    self.mods_profile_id = Some(p.id.clone());
                    self.refresh_pack_view();
                    self.mods_list_page = 0;
                    self.mod_registry_page = 0;
                    self.mods_error = None;
                    if !self.file_busy {
                        self.file_status = None;
                    }
                }
            }
            ButtonId::OpenLog => {
                self.mod_search_focused = false;
                self.log_open = true;
            }
            ButtonId::CloseLog => self.close_game_log(),
            ButtonId::BrowseFiles => {
                let shortcut = self.phone_browsing() && self.android_add_sheet_enabled();
                self.handle_button(ButtonId::OpenSettings);
                if shortcut && self.route == Route::Settings {
                    self.phone_settings.enter_section(0.0);
                    self.phone_settings.files_shortcut = true;
                    self.settings_tab = SettingsTab::Files;
                } else {
                    self.handle_button(ButtonId::SelectSettingsTab(SettingsTab::Files));
                }
            }
            ButtonId::SearchInstalled => {
                self.installed_search = if self.installed_search.is_none() {
                    Some(String::new())
                } else {
                    None
                };
                self.installed_search_focused = self.installed_search.is_some();
                self.mods_list_page = 0;
            }
            ButtonId::FocusInstalledSearch => {
                self.installed_search_focused = self.installed_search.is_some();
            }
            ButtonId::SearchLibrary if !self.desktop => {
                // The dock and the player's plus reopen the same search. Do not switch the
                // active content tab, submit a registry query, or discard earlier text.
                self.route = Route::Mods;
                self.browsing = true;
                self.legacy_mods = false;
                self.catalog_open = false;
                self.profile_detail = false;
                self.player_origin = None;
                self.profile_popup_open = false;
                self.mod_search_focused = false;
                self.feed_scroll.set(0.0);
            }
            ButtonId::SearchLibrary => {
                let content = self.profile_content;
                let from_home = self.route == Route::Home;
                if content == ProfileContent::Imported {
                    self.open_content(ProfileContent::Packs);
                } else if self.route != Route::Mods {
                    self.open_content(content);
                }
                self.browsing = true;
                self.catalog_open = false;
                self.mod_search_focused = self.desktop;
                if from_home {
                    self.feed_scroll.set(0.0);
                }
                self.mod_search_query.clear();
            }
            ButtonId::FindProject(content, i) if self.desktop => self.open_add_entry(content, i),
            ButtonId::FindProject(content, i) => {
                let title = match content {
                    ProfileContent::Mods => {
                        if let ModSearch::Done(entries) = self.backend.mod_search() {
                            entries.get(i).map(|m| m.name.clone())
                        } else {
                            None
                        }
                    }
                    _ => self.catalogue_hit(content, i).map(|(_, h)| h.title.clone()),
                };
                self.handle_button(ButtonId::Discover(content));
                if let Some(title) = title {
                    self.mod_search_query = title;
                    self.handle_button(ButtonId::SubmitModSearch);
                }
            }
            ButtonId::DetailAdd(_) => unreachable!("handled before underlying page state is changed"),
            ButtonId::Discover(content) if self.desktop => self.open_add_panel(content, true),
            ButtonId::Discover(content) => {
                self.open_content(content);
                // The content view: tabs, catalogue and files, which the Profiles list lacks.
                self.legacy_mods = !self.desktop;
                self.catalog_open = self.desktop;
            }
            ButtonId::DetailAllContent => {
                if self.android_add_sheet_enabled() && self.route == Route::Home && self.profile_detail {
                    self.phone_detail_all.selected = true;
                    self.installed_enabled_only = false;
                    self.feed_scroll.set(0.0);
                }
            }
            ButtonId::SelectProfileContent(content) => {
                self.phone_detail_all.selected = false;
                if self.route == Route::Home {
                    self.mods_profile_id = Some(self.backend.selected_profile());
                }
                if self.profile_content == ProfileContent::Mods && content != ProfileContent::Mods {
                    self.saved_mod_search_query = self.mod_search_query.clone();
                }
                if content == ProfileContent::Imported
                    || self.profile_content == ProfileContent::Imported
                    || (content != ProfileContent::Mods && self.installed_order == InstalledOrder::Enabled)
                {
                    self.installed_order = InstalledOrder::Profile;
                }
                self.profile_content = content;
                self.installed_enabled_only = false;
                if content == ProfileContent::Mods {
                    self.mod_search_query = self.saved_mod_search_query.clone();
                    if matches!(self.backend.mod_search(), ModSearch::Idle) {
                        self.mods_narrowed = !self.mod_search_query.trim().is_empty();
                        self.backend.search_mods(&self.mod_search_query);
                    }
                } else {
                    self.refresh_pack_view();
                    if let Some(browser) = &self.profile_pack_browser {
                        self.mod_search_query = browser.query.clone();
                    }
                }
                self.mods_list_page = 0;
                self.mod_registry_page = 0;
                self.mod_search_focused = false;
                self.mods_error = None;
                if !self.file_busy {
                    self.file_status = None;
                }
            }
            ButtonId::ToggleProfileMod(idx) => {
                if !self.file_busy {
                    self.file_status = None;
                }
                let profiles = self.backend.profiles();
                let pid = self.effective_mods_profile_id(&profiles);
                if let Some(pm) = self.backend.mods(&pid).get(idx)
                    && let Err(err) = self.backend.set_mod_enabled(&pid, &pm.info.id, !pm.enabled)
                {
                    self.mods_error = Some(err);
                }
            }
            ButtonId::OpenProfileModDetails(idx) => {
                let pid = self.effective_mods_profile_id(&self.backend.profiles());
                self.mod_details = self.backend.mods(&pid).get(idx).map(|m| m.info.clone());
                self.mod_search_focused = false;
            }
            ButtonId::OpenRegistryModDetails(idx) => {
                if let ModSearch::Done(mods) = self.backend.mod_search() {
                    self.mod_details = mods.get(idx).cloned();
                }
                self.mod_search_focused = false;
            }
            ButtonId::CloseModDetails | ButtonId::AddDetailsMod => {}
            ButtonId::DismissNote => self.status_note = None,
            ButtonId::RemoveProfileMod(idx) => {
                if !self.file_busy {
                    self.file_status = None;
                }
                let profiles = self.backend.profiles();
                let pid = self.effective_mods_profile_id(&profiles);
                if let Some(pm) = self.backend.mods(&pid).get(idx) {
                    if self.desktop {
                        let sheet = phone_mod_actions::Sheet::remove_mod(pid, pm.info.id.clone());
                        self.library.menu = Some(DesktopMenu::PhoneInstalled(sheet));
                    } else if let Err(err) = self.backend.remove_mod(&pid, &pm.info.id) {
                        self.mods_error = Some(err);
                    }
                }
            }
            ButtonId::ProfileModsPrev | ButtonId::ProfileModsNext => {
                turn_page(
                    &mut self.mods_list_page,
                    self.mod_pages.get()[0],
                    !self.desktop,
                    id == ButtonId::ProfileModsNext,
                );
            }
            ButtonId::FocusModSearch => {
                if self.phone_browsing() && self.phone_search_query.trim().is_empty() {
                    self.feed_scroll.set(0.0);
                }
                self.mod_search_focused = true;
                self.browse_keyboard_down = false;
            }
            ButtonId::ClosePhoneBrowseSearch => {
                if self.phone_browsing() {
                    self.clear_phone_search(false);
                }
            }
            ButtonId::ClearPhoneSearch => {
                if self.phone_browsing() {
                    self.clear_phone_search(true);
                } else {
                    self.mod_search_query.clear();
                    self.mod_search_focused = true;
                }
            }
            ButtonId::FilterPhoneSearch(filter) => {
                if self.phone_browsing() {
                    self.phone_search_filter = filter;
                    self.feed_scroll.set(0.0);
                }
            }
            ButtonId::SubmitModSearch if self.phone_browsing() => {
                if let Some(next) = self.phone_search_target() {
                    return self.handle_button(next);
                }
            }
            ButtonId::SubmitModSearch if self.desktop => self.search_catalogue(),
            ButtonId::SubmitModSearch => {
                self.browsing = false;
                self.mod_search_focused = false;
                self.mod_registry_page = 0;
                if self.profile_content == ProfileContent::Mods {
                    self.mods_narrowed = !self.mod_search_query.trim().is_empty();
                    self.backend.search_mods(self.mod_search_query.trim());
                } else if let Some(browser) = &mut self.profile_pack_browser
                    && !browser.busy && !cfg!(all(target_os = "android", feature = "offline-qa"))
                {
                    browser.query = self.mod_search_query.trim().to_owned();
                    browser.search();
                }
            }
            ButtonId::InstallProfilePack(idx) => self.install_profile_pack(idx),
            ButtonId::AddRegistryMod(idx) => {
                if !self.file_busy {
                    self.file_status = None;
                }
                let profiles = self.backend.profiles();
                let pid = self.effective_mods_profile_id(&profiles);
                if !self.backend.profile_kind(&pid).is_vanilla()
                    && let ModSearch::Done(mods) = self.backend.mod_search()
                    && let Some(m) = mods.get(idx)
                {
                    match self.backend.add_mod(&pid, &m.id) {
                        Ok(()) => {
                            self.mods_error = None;
                            self.last_added_mod = Some((pid, m.id.clone()));
                        }
                        Err(err) => self.mods_error = Some(err),
                    }
                }
            }
            ButtonId::RegistryModsPrev | ButtonId::RegistryModsNext => {
                turn_page(
                    &mut self.mod_registry_page,
                    self.mod_pages.get()[1],
                    !self.desktop,
                    id == ButtonId::RegistryModsNext,
                );
            }
            ButtonId::EditIcon
            | ButtonId::SelectIcon(_)
            | ButtonId::IconCircle(_)
            | ButtonId::UploadIcon
            | ButtonId::CoverOptions
            | ButtonId::SaveIcon
            | ButtonId::CancelIcon => {
                return self.edit_icon(id);
            }
            ButtonId::RenameTabProfile => {
                let pid = self.effective_mods_profile_id(&self.backend.profiles());
                if pid != VANILLA {
                    self.profile_rename = Some((pid, String::new()));
                }
            }
            ButtonId::FocusRenameInput => {}
            ButtonId::SaveRenameProfile => {
                if let Some((tab, name)) = self.profile_rename.take()
                    && !name.trim().is_empty()
                {
                    match self.backend.rename_profile(&tab, name.trim()) {
                        Ok(()) => self.mods_error = None,
                        Err(err) => {
                            // Still typing: the reason shows under the tabs.
                            self.mods_error = Some(err);
                            self.profile_rename = Some((tab, name));
                        }
                    }
                }
            }
            ButtonId::DeleteTabProfile => {
                let profiles = self.backend.profiles();
                let pid = match previous_menu {
                    Some(DesktopMenu::Profile { id, .. }) if id == self.backend.selected_profile()
                        && !matches!(self.backend.setup(), Setup::Running(_)) => id,
                    Some(DesktopMenu::Profile { .. }) => return None,
                    _ => self.effective_mods_profile_id(&profiles),
                };
                if pid != VANILLA
                    && let Some(p) = profiles.iter().find(|p| p.id == pid)
                {
                    self.confirm_remove_profile = Some((p.id.clone(), p.name.clone()));
                }
            }
            ButtonId::CancelRemoveProfile => {
                self.confirm_remove_profile = None;
            }
            ButtonId::ConfirmRemoveProfile => {
                if let Some((id, name)) = self.confirm_remove_profile.take() {
                    if self.phone_pack_downloads.for_profile(&id)
                        || self.pack_download_profile.as_deref() == Some(id.as_str())
                        || self
                            .background_pack_browsers
                            .iter()
                            .any(|(_, profile)| profile.as_deref() == Some(id.as_str()))
                    {
                        self.status_note = Some(
                            tr("Wait for the pack download to finish before deleting this profile.")
                                .into(),
                        );
                        return None;
                    }
                    match self.backend.remove_profile(&id) {
                        Ok(()) => {
                            if self.desktop {
                                // The page goes on with the profile selected now.
                                self.mods_profile_id = Some(self.backend.selected_profile());
                            }
                            self.refresh_pack_view();
                            // Its page is gone too: back to where it was opened from.
                            if self.android_add_sheet_enabled() && self.route == Route::Home && self.profile_detail {
                                self.handle_button(self.mobile_detail_back());
                            }
                            self.status_note = Some(trf(
                                "Removed {name} and its saved worlds.",
                                &[("name", &name)],
                            ));
                        }
                        Err(err) => {
                            self.status_note = Some(err);
                        }
                    }
                }
            }
            // The host waits for the transfer before it exits, with nothing reading touches.
            ButtonId::Quit if self.file_busy => self.note(tr("Finish the file transfer before quitting.")),
            ButtonId::Quit => return Some(Action::Quit),
            ButtonId::PickSkin => {
                return self.desktop_pick_skin(self.skin_slot.min(SKIN_SLOTS - 1));
            }
            ButtonId::SkinArms(slim) => {
                if self.skin_uploading || self.skin_retry || self.desktop_skin_picker.is_some() { return None; }
                if let Some(pick) = &self.skin_pick {
                    self.auto_save_skin(self.skin_slot.min(SKIN_SLOTS - 1), pick.png.clone(), slim);
                } else {
                    let slot = self.skin_slot.min(SKIN_SLOTS - 1);
                    let saved = self.backend.account().and_then(|a| self.backend.skin_slots(&a)[slot].clone());
                    if let Some(saved) = saved {
                        if saved.slim != slim {
                            if saved.worn {
                                // Reuse the local slot+appearance write for the equipped skin.
                                // Retry must repeat both writes even after a partial failure.
                                self.auto_save_skin(slot, saved.png, slim);
                            } else {
                                self.desktop_save_model(slim);
                            }
                        }
                    } else {
                        // No real skin exists yet. Remember the model for the next import.
                        self.skin_slim = slim;
                        self.skin_slim_edited = true;
                    }
                }
            }
            ButtonId::SkinSlot(idx) => {
                if self.skin_uploading || self.skin_retry || self.desktop_skin_picker.is_some() { return None; }
                let idx = idx.min(SKIN_SLOTS - 1);
                let filled = self.backend.account().and_then(|a| self.backend.skin_slots(&a)[idx].clone());
                if filled.is_none() { return self.desktop_pick_skin(idx); }
                self.skin_slot = idx;
                if self.route == Route::Skins && !self.wardrobe_open && !self.library.profile_overview {
                    self.library.studio_skin_anchor = idx;
                }
                self.skin_pick = None;
                self.skin_error = None;
                self.skin_retry = false;
                self.skin_slim_edited = false;
                if let Some(slot) = filled {
                    self.skin_slim = slot.slim;
                    if !slot.worn && !self.skin_uploading {
                        self.auto_save_skin(idx, slot.png, slot.slim);
                    }
                }
            }
            ButtonId::UseSkin => {
                if self.desktop_model_retry {
                    self.desktop_save_model(self.skin_slim);
                    return None;
                }
                if !self.skin_uploading && self.desktop_skin_picker.is_none() {
                    let slot_idx = self.skin_slot.min(SKIN_SLOTS - 1);
                    let saved = self
                        .backend
                        .account()
                        .and_then(|a| self.backend.skin_slots(&a)[slot_idx].clone());
                    let png = self
                        .skin_pick
                        .as_ref()
                        .map(|pick| pick.png.clone())
                        .or_else(|| saved.as_ref().map(|slot| slot.png.clone()));
                    if let Some(png) = png {
                        let slim = match (
                            self.skin_pick.is_some() || self.skin_slim_edited,
                            saved.as_ref(),
                        ) {
                            (false, Some(slot)) => slot.slim,
                            _ => self.skin_slim,
                        };
                        self.auto_save_skin(slot_idx, png, slim);
                    }
                }
            }
            ButtonId::OpenElySkins => return Some(Action::OpenUrl(ELY_SKINS.into())),
            ButtonId::LogLevel(level) => {
                self.log_level = level;
                self.log_scroll = 0.0;
            }
            ButtonId::ToggleLogSearch => {
                self.log_scroll = 0.0;
                self.log_search_open = !self.log_search_open;
                self.log_search_focused = self.log_search_open;
                if !self.log_search_open {
                    self.log_query.clear();
                }
            }
            ButtonId::FocusLogSearch => {
                self.log_search_focused = true;
                // The PC's field is always there: Esc empties it before it closes the log.
                self.log_search_open |= self.desktop;
            }
            ButtonId::FocusSettingsFilter => {}
            ButtonId::FocusGameArgs => {
                if !self.game_args_focused {
                    self.game_args_draft = self.backend.game_args();
                    self.game_args_focused = true;
                    self.game_args_error = None;
                }
            }
            ButtonId::OpenAnnouncementMenu => {
                self.announcement_sheet_drag = None;
                self.announcement_release_selected = false;
                self.announcement_menu_open = !self.desktop;
            }
            ButtonId::OpenReleaseAnnouncementMenu => {
                self.announcement_sheet_drag = None;
                self.announcement_release_selected = self.github_announcement_display().is_some();
                self.announcement_menu_open = self.announcement_release_selected;
            }
            ButtonId::CloseAnnouncementMenu => self.announcement_menu_open = false,
            ButtonId::OpenLiveAnnouncement => {
                let url = self.live_announcement_display().map(|(_, _, url, _)| url.to_owned());
                self.announcement_menu_open = false;
                return url.map(Action::OpenUrl);
            }
            ButtonId::OpenReleaseAnnouncement => {
                let url = (self.announcement_menu_open && self.announcement_release_selected)
                    .then(|| self.github_announcement_display().map(|(_, _, url, _)| url.to_owned()))
                    .flatten();
                self.announcement_menu_open = false;
                return url.map(Action::OpenUrl);
            }
            ButtonId::ReleaseNotes => {
                self.announcement_menu_open = false;
                if self.desktop {
                    self.close_news();
                }
                return Some(Action::OpenUrl(home::release_notes_url()));
            }
            ButtonId::OpenSourceCode => return Some(Action::OpenUrl(SOURCE_CODE.into())),
            ButtonId::OpenLicenses => return Some(Action::OpenUrl(LICENSES.into())),
            ButtonId::ExportDiagnostics => return self.request_diagnostics_export(),
            ButtonId::CopyLog => {
                let lines = self.backend.game_log(&self.log_profile());
                let shown: Vec<&str> = self
                    .filtered_game_log(&lines)
                    .into_iter()
                    .map(|(line, _)| line.as_str())
                    .collect();
                self.log_copied = true;
                return Some(Action::CopyText(shown.join("\n")));
            }
            ButtonId::PhoneSettingsLogout => {
                self.phone_settings_logout(Self::phone_settings_logout_is_preview());
            }
            ButtonId::OpenPhoneSettingsTab(tab) => {
                if self.route == Route::Settings && self.phone_settings.landing() {
                    self.phone_settings.enter_section(self.settings_scroll);
                    self.settings_tab = tab;
                    self.settings_scroll = 0.0;
                    self.game_args_focused = false;
                    self.game_options_error = None;
                }
            }
            ButtonId::OpenPhoneAccountDetails => {
                if self.route == Route::Settings && self.phone_settings.landing() && self.backend.account().is_some() {
                    self.phone_settings.enter_section(self.settings_scroll);
                    self.phone_settings.account_page = Some(phone_account_details::Page::new(self.backend.account_details()));
                    self.settings_scroll = 0.0;
                }
            }
            ButtonId::CopyPhoneAccountUuid => return self.copy_phone_account_uuid(),
            ButtonId::TogglePhoneSettingsFilter => {
                if self.route == Route::Settings && self.phone_settings.landing() {
                    self.phone_settings.filter_open = !self.phone_settings.filter_open;
                    self.settings_filter.clear();
                    self.settings_filter_focused = self.phone_settings.filter_open;
                    if self.phone_settings.filter_open {
                        self.phone_settings.filter_return_scroll = self.settings_scroll;
                        self.settings_scroll = 0.0;
                    } else {
                        self.settings_scroll = self.phone_settings.filter_return_scroll;
                    }
                }
            }
            ButtonId::SelectSettingsTab(tab) => {
                self.settings_filter.clear();
                self.phone_settings.section_from_filter = false;
                self.phone_settings.account_page = None;
                self.settings_tab = tab;
                self.settings_scroll = 0.0;
                self.game_args_focused = false;
                self.game_options_error = None;
            }
            ButtonId::ToggleGameOption(which) => {
                let profile = self.backend.selected_profile();
                let mut opts: GameOptions = self.backend.game_options(&profile);
                match which {
                    0 => opts.dynamic_lights = !opts.dynamic_lights,
                    1 => opts.coords = !opts.coords,
                    2 => opts.sort = !opts.sort,
                    3 => opts.far_terrain = !opts.far_terrain,
                    4 => opts.auto_jump = !opts.auto_jump,
                    5 => opts.pause_in_background = !opts.pause_in_background,
                    6 => opts.perf_mode = opts.perf_mode.next(),
                    7 => opts.refresh_rate = opts.refresh_rate.next(),
                    _ => return None,
                }
                self.game_options_error = self.backend.set_game_options(&profile, opts).err();
            }
            ButtonId::ImportFile(kind) => {
                if self.blocked_named_vanilla_import(kind, &self.import_profile(kind)) {
                    self.file_status = Some(Err(tr(crate::launcher_backend::NAMED_VANILLA_MODS).into()));
                    return None;
                }
                if !self.file_busy {
                    self.file_busy = true;
                    self.file_status = None;
                    self.mods_error = None;
                    self.resume_installed_import =
                        import_from_detail.then(|| self.backend.selected_profile());
                    return Some(Action::ImportFile(kind));
                }
            }
            ButtonId::ConfirmPendingOpen => {
                if !self.file_busy && let Some(recipe) = self.pending_open.as_mut().and_then(|p| p.recipe.take()) {
                    self.pending_open = None;
                    self.file_busy = true;
                    self.file_status = None;
                    return Some(Action::CopyProfileRecipe(recipe));
                }
                if let Some(prompt) = &self.pending_open
                    && self.blocked_named_vanilla_import(prompt.kind, &self.import_profile(prompt.kind))
                {
                    self.pending_open = None;
                    self.file_status = Some(Err(tr(crate::launcher_backend::NAMED_VANILLA_MODS).into()));
                    return Some(Action::CancelPendingOpen);
                }
                // While busy the prompt stays: the host still holds the staged file, and
                // clearing the prompt now would leave it with no way to be confirmed.
                if !self.file_busy {
                    self.pending_open = None;
                    self.file_busy = true;
                    self.file_status = None;
                    return Some(Action::ConfirmPendingOpen);
                }
            }
            ButtonId::CancelPendingOpen => {
                if self.pending_open.take().is_some_and(|p| p.recipe.is_some()) { return None; }
                return Some(Action::CancelPendingOpen);
            }
            ButtonId::CycleExportWorld => {
                let worlds = self
                    .backend
                    .profile_worlds(&self.backend.selected_profile());
                if !worlds.is_empty() {
                    self.export_world_idx = (self.export_world_idx + 1) % worlds.len();
                }
            }
            ButtonId::ExportWorld => {
                if !self.file_busy {
                    let worlds = self
                        .backend
                        .profile_worlds(&self.backend.selected_profile());
                    if let Some(world) = worlds.get(self.export_world_idx % worlds.len().max(1)) {
                        self.file_busy = true;
                        self.file_status = None;
                        return Some(Action::ExportWorld(world.clone()));
                    }
                }
            }
        }
        None
    }

    fn request_diagnostics_export(&mut self) -> Option<Action> {
        if self.diagnostics_exporting { return None; }
        if cfg!(all(target_os = "android", feature = "offline-qa")) {
            self.diagnostics = Some(Err(tr("Offline QA: external actions are disabled.").into()));
            return None;
        }
        self.diagnostics_exporting = true;
        self.diagnostics = None;
        Some(Action::ExportDiagnostics)
    }

    fn reset_phone_profile_sheet_motion(&self) {
        self.phone_profile_sheet_motion.clear();
        self.retained_phone_profile_sheet.borrow_mut().take();
    }

    fn layout(&self, ui: &mut Canvas<'_, '_>) -> Vec<HitRect> {
        ui.ro().fine.set(self.desktop);
        let size = (ui.ro().w, ui.ro().h);
        let last = self.laid.replace(size);
        ui.ro().moving.set(self.library.drag.is_some() || last != size && last != (0.0, 0.0));
        self.inline_capes.borrow_mut().take();
        self.cape_grid_bounds.set(None);
        palette::set_theme(self.theme);
        self.pack_font_ready
            .set(ui_theme::pack_font_ready(ui.ro().atlas));
        self.sync_language();
        self.library.bars.iter().for_each(|bar| bar.set(None));
        self.library.layout.set(None);
        self.panel_model.set(None);
        self.library.menu_bounds.set(None);
        self.phone_mod_targets.borrow_mut().clear();
        self.installed_pack_actions.borrow_mut().clear();
        self.phone_installed_reveal.bounds.set(None);
        self.phone_installed_reveal.cover_scroll_limit.set(None);
        self.phone_accounts_bounds.set(None);
        for shelf in &self.phone_shelves {
            shelf.bounds.set(None);
        }
        self.phone_news.bounds.set(None);
        let mut hits = Vec::new();
        // The list a drag scrolls sets it as it's laid out.
        self.scroll_max.set(0);
        let styles = &menu_style::get().settings;
        let col_success = color::hex(styles.success, 255);
        let col_danger = color::hex(styles.danger, 255);

        let (ui_w, ui_h) = (ui.ro().w, ui.ro().h);
        if !(self.route == Route::Home && self.profile_detail || self.profiles_page()) || self.desktop
            || self.running_since.is_some() || self.phone_imported.is_some()
            || self.detail_add.is_some() || self.library.menu.is_some() {
            self.installed_sort_motion.clear();
        }
        if self.draw_phone_cover(ui, &mut hits) {
            self.reset_phone_profile_sheet_motion();
            return hits;
        }
        if self.phone_imported.is_some() && self.can_show_phone_imported(ui_w, ui_h) {
            self.reset_phone_profile_sheet_motion();
            self.draw_phone_imported(ui, &mut hits);
            return hits;
        }
        if self.phone_profile_create.as_ref().is_some_and(phone_profile_create::Flow::naming_page) {
            // This explicit stage is full-screen. Never lay out the retained Library
            // against the keyboard-shrunken viewport while the draft owns input.
            self.reset_phone_profile_sheet_motion();
            self.draw_phone_profile_naming(ui, &mut hits);
            return hits;
        }
        let page_start = motion::mark(ui);
        if let Some(p) = ui.paint() {
            if self.desktop {
                p.rounded(0.0, 0.0, ui_w, ui_h, 0.0, color::hex(0x060607, 255));
            } else if ui_w > ui_h && self.phone_profile_search.is_none() {
                draw_backdrop(p, ui_w, ui_h);
            } else {
                // The safe rectangle constrains the controls, never the page background.
                p.rounded(0.0, 0.0, ui_w, ui_h, 0.0, palette::page());
            }
        }

        let kb_h = ui_h < 300.0;
        let short_h = ui_h < 580.0;
        let compact_w = ui_w < 860.0;
        let wide_w = ui_w >= 1200.0;
        let pad = if kb_h {
            10.0
        } else if compact_w {
            if !self.desktop && ui_h > ui_w && ui_w >= 360.0 { 16.0 } else { 12.0 }
        } else if short_h {
            14.0
        } else {
            18.0
        };
        let top_h = if kb_h {
            34.0
        } else if ui_h < 380.0 {
            44.0
        } else if short_h {
            46.0
        } else {
            phone_page_header::HEIGHT
        };
        // Controls stay inside the safe area; the bars' backgrounds reach the screen's edges.
        let safe = self.safe;
        let (x0, x1) = (safe.left, ui_w - safe.right);
        let (y0, y1) = (safe.top, ui_h - safe.bottom);
        let safe_w = (x1 - x0).max(0.0);

        let accounts = self.backend.accounts();
        let active_idx = self.backend.active_account();
        let account = active_idx.and_then(|i| accounts.get(i).cloned());
        let onboarding = self.is_onboarding(&accounts);
        let settings_ime = self.route == Route::Settings
            && (self.phone_settings.filter_open || self.phone_settings.section && self.game_args_focused);
        self.phone_settings.portrait.set(!onboarding && self.android_add_sheet_enabled()
            && settings::phone_settings_portrait(ui_w, ui_h, settings_ime));
        let phone_settings_page = self.route == Route::Settings && self.phone_settings.portrait.get();
        // Android's status/cutout clearance is enough for Settings' fixed toolbar.
        // The larger pull-down gesture band still protects other scroll/drag routes.
        let phone_settings_top = if phone_settings_page { self.portrait_static_top() } else { y0 };
        let phone_settings_landing = phone_settings_page && self.phone_settings.landing();
        let setup = self.backend.setup();
        let sign_in = self.visible_sign_in();
        let profiles = self.backend.profiles();
        // Into the launcher after signing in: the whole screen zooms in (0.30 s).
        let (was_onboarding, shell_since) = motion::changed(&self.shell_motion, onboarding);
        let shell_start = motion::mark(ui);

        if !onboarding && self.draw_first_download_screen(ui, &mut hits, &setup, (x0, y0, safe_w, y1), true) {
            return hits;
        }
        if onboarding {
            self.phone_settings_sheet.reset();
            if self.desktop {
                let adding = !accounts.is_empty() && self.adding_account;
                self.draw_desktop_sign_in(ui, &mut hits, adding, &setup, (col_success, col_danger));
                return hits;
            }
            // Each sign-in step slides in 18 dp from its side (deeper from the right) while the
            // top bar stays.
            let progress = matches!(
                sign_in,
                SignIn::Starting | SignIn::Code { .. } | SignIn::Failed(_)
            ) && (account.is_none() || self.adding_account);
            let step: u8 = if self.route == Route::Settings {
                3
            } else if progress {
                2
            } else if self.auth_form.is_some() {
                1
            } else {
                0
            };
            let (from_step, step_since) = motion::changed(&self.step_motion, step);
            if step == 3 && self.android_add_sheet_enabled() {
                self.draw_android_login_settings(
                    ui, &mut hits, (x0, y0, safe_w, y1), col_success, col_danger,
                );
                return hits;
            }
            let x = x0 + pad;
            let y = y0 + 6.0;
            let width = safe_w - 2.0 * pad;
            let height = (y1 - y - 6.0).max(0.0);
            let wide = width >= 560.0;
            let form_w = if wide { width * 0.52 } else { width - 22.0 }.min(360.0);
            let cx = if wide {
                x + width - (width * 0.24).max(form_w * 0.5 + 8.0)
            } else {
                x + width * 0.5
            };
            let fx = cx - form_w * 0.5;
            if step == 3 {
                self.draw_onboarding_top_bar(ui, &mut hits, ui_w, x0, x1, y0, pad, top_h);
            } else if let Some(p) = ui.paint() {
                auth::backdrop(p, wide, fx, form_w, y, height);
            }
            let card_start = motion::mark(ui);
            let slid = self.motion.ease(step_since, 0.0, 0.24);
            let side = if step >= from_step { 18.0 } else { -18.0 };
            let slide = |ui: &mut Canvas<'_, '_>| {
                motion::shape(
                    ui,
                    card_start,
                    slid,
                    side * (1.0 - slid),
                    0.0,
                    1.0,
                    0.0,
                    0.0,
                );
            };
            let v_margin = if kb_h {
                4.0
            } else if short_h {
                8.0
            } else {
                18.0
            };
            let content_top = y0 + top_h + v_margin;
            let content_h = (y1 - content_top - v_margin).max(0.0);
            let card_w = (safe_w - pad * 2.0).min(if wide_w { 760.0 } else { 640.0 });
            let card_x = x0 + ((safe_w - card_w) * 0.5).round();

            if self.route == Route::Settings {
                if self.language_popup_open {
                    self.draw_language_popup(
                        ui,
                        &mut hits,
                        card_x,
                        content_top,
                        card_w,
                        content_h,
                        col_success,
                    );
                } else {
                    self.draw_settings_view(
                        ui,
                        &mut hits,
                        card_x,
                        content_top,
                        card_w,
                        content_h,
                        true,
                        &setup,
                        col_success,
                        col_danger,
                    );
                }
                slide(ui);
                return hits;
            }
            let inset = if wide { 0.0 } else { 48.0 };
            let card_w = form_w;
            let card_x = fx;
            let content_h = (height - inset).min(if wide { 460.0 } else { 350.0 }).max(0.0);
            let content_top = if wide { y + (height - content_h) * 0.5 } else {
                (y + height - content_h - 24.0).max(y + inset)
            };
            if step != 0 {
                let back = if progress { ButtonId::CancelSignIn } else if self.auth_form == Some(AuthForm::Ely) {
                    ButtonId::CancelEly
                } else { ButtonId::CancelOffline };
                desktop::tool(ui, &mut hits, back, x, y, 44.0);
                // The disc is 44 dp as drawn; the tap target is 48 dp, Android's minimum.
                if let Some(h) = hits.last_mut() {
                    (h.x, h.y, h.w, h.h) = (x - 2.0, y - 2.0, 48.0, 48.0);
                }
            }
            match &sign_in {
                SignIn::Starting | SignIn::Code { .. } | SignIn::Failed(_)
                    if account.is_none() || self.adding_account =>
                {
                    self.draw_signin_progress(
                        ui,
                        &mut hits,
                        card_x,
                        content_top,
                        card_w,
                        content_h,
                        &sign_in,
                    );
                    slide(ui);
                    return hits;
                }
                _ => {}
            }
            match self.auth_form {
                Some(AuthForm::Offline) => self.draw_offline_entry(
                    ui,
                    &mut hits,
                    card_x,
                    content_top,
                    card_w,
                    content_h,
                    col_danger,
                ),
                Some(AuthForm::Ely) => self.draw_ely_entry(
                    ui,
                    &mut hits,
                    card_x,
                    content_top,
                    card_w,
                    content_h,
                    col_danger,
                ),
                None => self.draw_welcome(
                    ui,
                    &mut hits,
                    x, y, width, height, fx, form_w,
                    !accounts.is_empty() && self.adding_account,
                ),
            }
            slide(ui);
            return hits;
        }

        if !self.desktop && kb_h
            && let Some(menu @ DesktopMenu::ProfileForm { phone_detail: false, .. }) = self.library.menu.as_ref()
        {
            self.phone_settings_sheet.reset();
            self.draw_desktop_menu(ui, &mut hits, menu, None);
            return hits;
        }

        let phone_updates = self.phone_updates.is_open();
        let phone_search = self.phone_profile_search.as_ref().filter(|_| !phone_updates);
        let installed_page = self.phone_installed.is_some() && self.route == Route::Home && self.profile_detail;
        let focused_browse = self.focused_phone_browse(safe_w);
        let hide_search_chrome = focused_browse && !self.browse_keyboard_down || phone_search.is_some_and(|s| s.hide_chrome(ui_w, ui_h));
        let hide_installed_chrome = installed_page && self.installed_search_focused;

        // Give a focused field the full safe rectangle when a phone keyboard leaves little room.
        // ponytail: "keyboard up" is the keyboard-lifted height (kb_h); a tablet's keyboard leaves
        // more room and keeps the dock. Pass the keyboard's height from the host if that matters.
        let typing = hide_search_chrome || hide_installed_chrome || (!self.desktop
            && !phone_updates
            && kb_h
            && !self.profile_popup_open
            && (self.profile_rename.is_some()
                || self.library.search_focused && self.profiles_page()
                || self.log_open && self.log_search_focused
                || self.route == Route::Mods && self.mod_search_focused
                || self.route == Route::Settings && self.game_args_focused
                || phone_settings_landing && self.settings_filter_focused));
        let pane = if self.desktop || typing || phone_search.is_some() || phone_updates || installed_page {
            0.0
        } else {
            shell::launch_width(safe_w, y1 - y0, self.route == Route::Home)
        };
        // In landscape both panels sit inside the system insets, with a floating dock on the left.
        let edge = if pane > 0.0 { 8.0 } else { 0.0 };
        let (x0, x1, y0, y1) = (x0 + edge, x1 - edge, y0 + edge, y1 - edge);
        let safe_w = x1 - x0;
        let pad = if pane > 0.0 { (ui_w * 0.02).min(24.0) } else { pad };
        let bottom_h = if typing || self.keyboard_open || self.desktop {
            0.0
        } else if kb_h {
            46.0
        } else if pane > 0.0 {
            78.0
        } else {
            phone_dock::resting_dock_height(ui_h)
        };
        // Ordinary dock taps need clearance from visible system UI. Do not
        // apply the full reserved gesture band to this non-dragging footer.
        let dock_edge = if self.android_add_sheet_enabled() && ui_h > ui_w && ui_w < 600.0
            && pane == 0.0 && !kb_h && !typing && !self.keyboard_open
        {
            phone_dock::android_dock_edge(ui_h, y1, self.android_dock_bottom)
        } else {
            y1
        };
        let dock_y = dock_edge - bottom_h;
        let catalog = self.desktop_catalogue_visible();
        let transfer = matches!(setup, Setup::Running(_));
        // One full-width strip under the three panels on every page, so they never change their height.
        let bar = self.desktop;
        let bar_h = if bar { shell::bar_height(ui_h) } else { 0.0 };
        let normal_desktop = shell::Desktop::new(ui_w, ui_h - bar_h, self.on_home(),
            self.library.collapsed, self.library.hidden && self.library.add.is_none(), self.library.widths);
        let full_library = self.desktop && self.library.maximized && !catalog
            && self.route != Route::AccountSwitcher;
        let desktop = if full_library {
            self.library.width_slide.set(None);
            normal_desktop.maximize_library()
        } else if let Some((from, since)) = self.library.width_slide.get() {
            let shown = self.motion.ease(since, 0.0, 0.24);
            if shown >= 1.0 || self.library.drag.is_some() || catalog || self.route == Route::AccountSwitcher {
                self.library.width_slide.set(None);
                normal_desktop
            } else if let Some(frame) = normal_desktop.slide_library(from, shown) {
                frame
            } else {
                self.library.width_slide.set(None);
                normal_desktop
            }
        } else {
            normal_desktop
        };
        let mini = !self.desktop && !typing && !self.keyboard_open && pane == 0.0 && phone_dock::mini_fits(safe_w, y1 - y0);
        let mut picker_y = if pane > 0.0 {
            dock_y - 48.0
        } else if mini {
            dock_y - phone_dock::MINI_STRIP_HEIGHT
        } else {
            dock_y
        };
        let mut bg_hits = Vec::new();
        // Exactly one overlay owns input. Only these Android portrait informational
        // tools use the sheet; other questions keep their existing presentation.
        let install_active =
            !self.desktop && self.install_modal_open && matches!(setup, Setup::Running(_) | Setup::Failed { .. });
        let desktop_preparation = self.desktop && self.install_modal_open && matches!(setup, Setup::Running(_) | Setup::Failed { .. });
        let desktop_full_page = self.desktop_full_page(&setup);
        let announcement_allowed = self.android_add_sheet_enabled() && ui_h > ui_w
            && !phone_updates && self.running_since.is_none() && !install_active
            && !self.phone_accounts_block_input() && self.detail_add.is_none()
            && self.library.menu.is_none() && !self.wardrobe_open && !self.cape_modal_open;
        let announcement = if announcement_allowed {
            self.announcement_sheet_motion.frame(self.announcement_menu_open.then_some(()), Instant::now(), self.motion.on.get())
        } else {
            self.announcement_sheet_motion.clear();
            None
        };
        let appearance_allowed = !self.desktop && self.route == Route::Skins
            && self.portrait_skin_page(ui_w, ui_h)
            && matches!(account, Some(Account::Microsoft { .. } | Account::Offline { .. }))
            && self.running_since.is_none() && !install_active && !phone_updates
            && !self.log_open && !self.language_popup_open && !self.health_modal_open
            && !self.phone_accounts_block_input() && self.library.menu.is_none()
            && self.mod_details.is_none() && !self.updates_open && !self.confirm_free_space
            && self.icon_editor.is_none() && self.confirm_remove_profile.is_none() && self.pending_open.is_none();
        let appearance_frame = if appearance_allowed {
            self.phone_appearance_motion.frame(
                (self.wardrobe_open || self.cape_modal_open).then_some(self.cape_modal_open),
                Instant::now(), self.motion.on.get(),
            )
        } else {
            self.phone_appearance_motion.clear();
            None
        };
        let other_popup = self.announcement_menu_open || announcement.is_some() || appearance_frame.is_some() || self.wardrobe_open
            || self.icon_editor.is_some()
            || self.confirm_free_space
            || self.confirm_remove_profile.is_some()
            || self.pending_open.is_some()
            || install_active
            || self.updates_open
            || self.cape_modal_open;
        use phone_settings_sheet::Kind as SettingsSheet;
        let requested = if self.log_open {
            Some(SettingsSheet::GameLog)
        } else if self.language_popup_open && self.route == Route::Settings {
            Some(SettingsSheet::Language)
        } else if self.health_modal_open && !self.language_popup_open {
            Some(SettingsSheet::Health)
        } else if self.mod_details.is_some() {
            Some(SettingsSheet::ModDetails)
        } else {
            None
        };
        let sheet_allowed = (self.android_account_ui() || self.android_add_sheet_enabled())
            && ui_h > ui_w && account.is_some() && self.running_since.is_none()
            && !other_popup && !self.phone_accounts_block_input() && !phone_updates
            && self.library.menu.is_none() && self.detail_add.is_none() && self.phone_imported.is_none()
            && (!self.language_popup_open || self.route == Route::Settings)
            && (!self.log_open || (!self.language_popup_open && !self.health_modal_open))
            && (self.mod_details.is_none() || requested == Some(SettingsSheet::ModDetails));
        if sheet_allowed && requested == Some(SettingsSheet::ModDetails) {
            if let Some(info) = &self.mod_details {
                let width = ui_w - safe.left - safe.right - 40.0;
                let mut body = self.phone_mod_details_body.borrow_mut();
                let add = self.details_add(info);
                if body.as_ref().is_none_or(|body| !body.matches(info, width, &add)) {
                    *body = Some(mods::PhoneModDetailsBody::new(ui, info, width, add));
                }
            }
        }
        let phone_settings_sheet = self.phone_settings_sheet.layout(
            requested, sheet_allowed, Instant::now(), self.motion.on.get(),
            |kind| self.phone_settings_sheet_layout(kind, (ui_w, ui_h), safe),
        );
        if !phone_settings_sheet.is_some_and(|frame| frame.kind == SettingsSheet::ModDetails) {
            self.phone_mod_details_body.borrow_mut().take();
        }
        let popup = other_popup || self.log_open || self.language_popup_open || self.health_modal_open
            || self.mod_details.is_some() || phone_settings_sheet.is_some();
        if popup || self.detail_add.is_some() || self.installed_import_open || self.installed_sort_open {
            self.reset_phone_profile_sheet_motion();
        }

        // This Add page starts with an opaque viewport fill; only its foreground
        // contents animate. Hidden Home covers must not spend the same atlas
        // capacity as the visible Add thumbnails and labels.
        if ui_h > ui_w && !popup && !phone_updates && self.home_add_replaces_underlay(safe_w, y1 - y0) {
            let page = motion::PortraitPage::Add;
            let paint = matches!(&*ui, Canvas::Draw(_));
            let now = Instant::now();
            #[cfg(target_os = "android")]
            self.portrait_home_present.prepare(
                &self.motion, &self.portrait_page_motion, Some(page), paint, now,
            );
            let _ = motion::portrait_page_progress(
                &self.motion, &self.portrait_page_motion, page, paint, now,
            );
            motion::changed(&self.dialog_motion, false);
            self.announcement_sheet_bounds.set(None);
            self.draw_detail_add_sheet(ui, &mut hits, &profiles, (x0, y0, safe_w, y1 - y0));
            if let Some(p) = ui.paint() {
                p.batch.blur_at = 0;
            }
            return hits;
        }

        // Profile pop-up (0.20 s in, 0.13 s out) and Accounts (0.33 s) openness: shared by the
        // dock's rotating chevrons and the profile pop-up itself.
        let (was_popup, popup_since) = motion::changed(&self.popup_motion, self.profile_popup_open);
        let popup_open = if self.profile_popup_open {
            self.motion.ease(popup_since, 0.0, 0.20)
        } else if was_popup {
            1.0 - self.motion.ease(popup_since, 0.0, 0.13)
        } else {
            0.0
        };
        let accounts_open_now = self.route == Route::AccountSwitcher;
        let (was_accounts, accounts_since) =
            motion::changed(&self.account_motion, accounts_open_now);
        let accounts_open = if accounts_open_now {
            self.motion.ease(accounts_since, 0.0, 0.33)
        } else if was_accounts {
            1.0 - self.motion.ease(accounts_since, 0.0, 0.33)
        } else {
            0.0
        };

        self.desk_pill.set(None);
        self.library.layout.set(
            (self.desktop && !desktop_full_page
                && !catalog
                && !popup
                && self.route != Route::AccountSwitcher
                && !self.profile_popup_open)
            .then_some(desktop),
        );
        let panel_hidden = pane > 0.0 && self.mobile_panel_hidden;
        let panel_w = if panel_hidden {
            safe_w - 36.0
        } else {
            safe_w - pane - if pane > 0.0 { 10.0 } else { 0.0 }
        };
        let phone_skin = !self.desktop && self.route == Route::Skins
            && matches!(account, Some(Account::Microsoft { .. } | Account::Offline { .. }));
        let phone_feed = (pane > 0.0 || mini) && self.route == Route::Home && !self.profile_detail;
        let portrait_icons = ui_h > ui_w && self.android_add_sheet_enabled();
        let compact_portrait = portrait_icons && ui_w < 600.0 && !typing && !kb_h;
        let home_top = if compact_portrait && phone_feed { self.portrait_static_top() } else { y0 };
        let search_uses_static_top = compact_portrait && self.android_search_portrait(ui_w, ui_h);
        let browse_top = if search_uses_static_top { self.portrait_static_top() } else { y0 };
        let profiles_top = if compact_portrait
            && self.profiles_page() && phone_search.is_none()
            && self.android_profiles_views(ui_w, ui_h)
        {
            self.portrait_static_top()
        } else {
            y0
        };
        let home_dock_overlay = portrait_icons
            && mini && phone_feed && phone_search.is_none() && !phone_updates
            && matches!(ui, Canvas::Draw(_));
        let mut paint_dock = None;
        let mut paint_player = None;
        let portrait_skin = phone_skin && self.portrait_skin_page(ui_w, ui_h);
        // Portrait roots share Skins' 58dp content start below the safe top.
        // Each root positions its 44dp controls inside that strip, not above the safe edge.
        let portrait_root = mini && ui_h > ui_w && (
            phone_feed
                || phone_skin
                || self.profiles_page()
                || (self.route == Route::Mods && self.browsing)
        );
        let top_h = if phone_feed && ui_h >= 380.0 { 58.0 } else { top_h };
        let column = (panel_w - pad * 2.0).max(0.0);
        let phone_settings_header = settings::phone_settings_header(x0, phone_settings_top, safe_w, top_h);
        let mut bar_name = None;
        let (prof_x, prof_w) = if self.desktop {
            let controls = if self.profile_popup_open || popup || catalog {
                &mut bg_hits
            } else {
                &mut hits
            };
            self.draw_desktop(
                ui,
                controls,
                desktop,
                &account,
                &profiles,
                &setup,
                accounts_open,
            );
            if bar {
                bar_name = self.draw_session_bar(ui, controls, desktop, &profiles, &setup, &account);
            }
            (0.0, 0.0)
        } else if typing {
            // Keep the Settings toolbar above the search field or the compact arguments editor.
            // The normal keyboard path still tucks the dock away.
            if phone_settings_page {
                let controls = if popup { &mut bg_hits } else { &mut hits };
                self.draw_phone_settings_header(ui, controls, phone_settings_header);
            }
            (0.0, 0.0)
        } else {
            let x = x0 + pad;
            if let Some(p) = ui.paint() {
                if !portrait_skin && pane > 0.0 {
                    p.rounded(
                        x0,
                        y0,
                        panel_w,
                        y1 - y0,
                        16.0,
                        palette::page(),
                    );
                } else if ui_w > ui_h {
                    p.rounded(0.0, 0.0, ui_w, ui_h, 0.0, palette::page());
                }
            }
            let controls = if self.profile_popup_open || popup {
                &mut bg_hits
            } else {
                &mut hits
            };
            let inline = pane == 0.0 && !mini;
            let brand = 44.0;
            let nav_w = if pane > 0.0 { (panel_w - 28.0).min(440.0) } else { safe_w.min(480.0) };
            let nav_x = x + (column - nav_w) * 0.5;
            let nav_h = if pane > 0.0 { 66.0 } else { bottom_h };
            let nav_y = dock_y;
            let draw_dock = move |ui: &mut Canvas<'_, '_>, controls: &mut Vec<HitRect>| {
                if pane > 0.0
                    && let Some(p) = ui.paint()
                {
                    p.rounded(
                        nav_x,
                        nav_y,
                        nav_w,
                        nav_h,
                        28.0,
                        palette::surface_hover(),
                    );
                    p.border(
                        nav_x,
                        nav_y,
                        nav_w,
                        nav_h,
                        28.0,
                        color::hex(0xffffff, 20),
                    );
                }
                if home_dock_overlay {
                    if let Some(p) = ui.paint() {
                        phone_dock::draw_home_scrim(p, dock_y, dock_edge);
                    }
                } else if pane == 0.0
                    && let Some(p) = ui.paint()
                {
                    let page = if portrait_icons { palette::bg_outer() } else { palette::page() };
                    let (strong, h) = (color::with_alpha(page, 0.92), ui_h - dock_y);
                    desktop::fade(
                        p,
                        0.0,
                        dock_y,
                        ui_w,
                        h * 0.3,
                        0.0,
                        color::with_alpha(page, 0.0),
                        strong,
                        false,
                    );
                    desktop::fade(p, 0.0, dock_y + h * 0.3, ui_w, h * 0.7, 0.0, strong, page, false);
                }
                let inset = if pane > 0.0 { 6.0 } else { 0.0 };
                let tab_h = if pane > 0.0 { 46.0 } else { 50.0_f32.min(nav_h - 2.0) };
                let tab_y = if pane == 0.0 && nav_h >= 69.0 {
                    nav_y + 13.0
                } else {
                    nav_y + (nav_h - tab_h) * 0.5
                };
                self.draw_navigation(
                    ui,
                    controls,
                    nav_x + inset,
                    tab_y,
                    (nav_w - inset * 2.0 - 3.0) * 0.25,
                    tab_h,
                    1.0,
                    portrait_icons,
                );
            };
            // Collect the old action rectangles in their old slots. Only painting, not
            // hit precedence (the dock and mini-player both offer Search), moves after Home.
            if self.keyboard_open {
                // No tabs: the page belongs to the field being typed in.
            } else if home_dock_overlay {
                draw_dock(&mut Canvas::Hit(ui.ro()), controls);
                paint_dock = Some(draw_dock);
            } else {
                draw_dock(ui, controls);
            }
            let ah = top_h.min(44.0);
            let library_header = portrait_root && self.profiles_page()
                && phone_search.is_none() && self.android_profiles_views(ui_w, ui_h);
            let header_origin = if library_header { profiles_top } else { home_top };
            let ay = header_origin + if portrait_root && portrait_icons && phone_feed {
                0.0
            } else if library_header {
                2.0
            } else if portrait_root {
                5.0
            } else {
                (top_h - ah) * 0.5
            };
            // The short layout keeps its gear in the avatar's place. Elsewhere Settings lives
            // behind the avatar: the Accounts sheet has its own Settings button.
            let detail = self.profile_detail && self.route == Route::Home;
            if phone_search.is_some() || phone_updates || focused_browse {
                // These subpages supply their own headers but share the ordinary dock/player.
            } else if portrait_skin || (phone_skin && pane > 0.0) {
                // Skins supplies its own identity controls.
            } else if detail {
                // A profile's Detail has neither: its back circle floats over the hero.
            } else if phone_settings_page {
                self.draw_phone_settings_header(ui, controls, phone_settings_header);
            } else if self.route == Route::Settings {
                // Settings: back circle, centred title, empty 44 dp spacer; no avatar, no gear.
                // Landscape keeps the back circle only, as in the mock.
                let d = 44.0;
                let by = y0 + (top_h - d) * 0.5;
                desktop::back_circle(ui, controls, ButtonId::SettingsBack, x, by, d);
                if pane == 0.0
                    && !inline
                    && let Some(p) = ui.paint()
                {
                    let title =
                        truncate_to_fit(p, Face::SemiBold, 17.0, tr("Settings"), column - 2.0 * (d + 8.0));
                    let tw = p.measure(Face::SemiBold, 17.0, &title);
                    let tx = x + ((column - tw) * 0.5).round();
                    p.text_line(Face::SemiBold, 17.0, d, tx, by, palette::text(), &title);
                }
            } else if inline {
                desktop::tool(ui, controls, ButtonId::OpenSettings, x, ay, ah);
            } else {
                let portrait_search = self.android_search_portrait(ui_w, ui_h);
                // The same height as the Profiles title.
                let ay = if portrait_search { browse_top + if search_uses_static_top { 2.0 } else { 0.0 } } else { ay };
                let home_identity = (compact_portrait && portrait_root && phone_feed && ah >= 44.0)
                    .then(|| home::phone_home_identity(x, ay, column, ah));
                // The other upright pages show the same 32 dp face, still in its 44 dp target.
                let small_face = compact_portrait && portrait_root && ah >= 44.0;
                if self.route == Route::Home && !self.profile_detail {
                    let (fx, fy, fw, fh) = home_identity.map_or(
                        (x + 49.0, ay, column - 49.0, ah), |identity| identity.filters,
                    );
                    self.feed_filters(ui, controls, fx, fy, fw, fh);
                } else if pane > 0.0 && self.route == Route::Mods && self.browsing {
                    self.draw_browse_input(ui, controls, x + 52.0, ay, column - 52.0, false);
                } else if let Some(p) = ui.paint() {
                    let label = match self.route {
                        Route::Home => tr("Profile"),
                        Route::Mods if self.browsing || self.mod_search_focused => tr("Search"),
                        Route::Mods => tr("Profiles"),
                        Route::Skins => tr("Skins"),
                        Route::Settings => tr("Settings"),
                        Route::AccountSwitcher => tr("Accounts"),
                    };
                    let size = if self.profiles_page() {
                        if library_header {
                            24.0
                        } else if ui_w > ui_h && ui_w >= 620.0 {
                            if ui_w <= 1000.0 { 21.0 } else { 23.0 }
                        } else {
                            29.0
                        }
                    } else if pane > 0.0 {
                        20.0
                    } else if portrait_search {
                        24.0
                    } else {
                        26.0
                    };
                    // Profiles: reserve the existing two 44 dp header targets at the right.
                    let label_x = if small_face { 48.0 } else { 54.0 };
                    let room = column - label_x - if self.profiles_page() { 92.0 } else { 0.0 };
                    let title = truncate_to_fit(p, Face::SemiBold, size, label, room);
                    p.text_line(
                        Face::SemiBold,
                        size,
                        ah,
                        x + label_x,
                        ay,
                        palette::text(),
                        &title,
                    );
                }
                if self.profiles_page() {
                    for (i, id) in [ButtonId::ToggleProfileSearch, ButtonId::OpenNewProfile]
                        .into_iter()
                        .enumerate()
                    {
                        let cx = if library_header {
                            // Match the portrait reference's trailing rhythm without shrinking hit zones.
                            let right = (x + column + 14.0).min(x1 - 2.0);
                            right - 92.0 + 48.0 * i as f32
                        } else {
                            x + column - 88.0 + 44.0 * i as f32
                        };
                        if portrait_icons {
                            widgets::draw_portrait_profile_tool(ui, controls, id, cx, ay, ah);
                        } else {
                            desktop::circle_tool(ui, controls, id, cx, ay, ah);
                        }
                        if id == ButtonId::OpenNewProfile
                            && self.android_typed_create_enabled()
                            && let Some(hit) = controls.last_mut()
                        {
                            // Same 44dp target and '+' glyph; only the header action is staged.
                            hit.id = ButtonId::PhoneProfileCreate(phone_profile_create::Command::Open);
                        }
                    }
                }
                let avatar_hits = if popup { &mut bg_hits } else { &mut hits };
                self.draw_account_button_with_optics(
                    ui, avatar_hits, x, ay, 44.0, ah, &account, accounts_open,
                    home_identity.map(|identity| identity.avatar)
                        .or(small_face.then(|| (x, ay + (ah - 32.0) * 0.5, 32.0))),
                );
            }
            // Keep the picker accessible when its drop-down is open.
            let controls = if popup { &mut bg_hits } else { &mut hits };
            if (phone_search.is_some() || phone_updates) && !mini {
                // Compact subpages retain the dock without borrowing the inline avatar strip.
                (0.0, 0.0)
            } else if panel_hidden {
                let (tx, ty) = (x1 - 36.0, (y0 + y1 - 68.0) * 0.5);
                if let Some(p) = ui.paint() {
                    p.rounded(tx, ty, 44.0, 68.0, 16.0, palette::surface_hover());
                    widgets::draw_icon_chevron_x(p, tx + 22.0, ty + 34.0, 13.0, palette::text(), true);
                }
                if !self.profile_popup_open {
                    controls.push(HitRect {
                        id: ButtonId::ToggleMobilePanel,
                        x: tx,
                        y: ty,
                        w: 44.0,
                        h: 68.0,
                    });
                }
                // Detail's overflow menu still has a full anchor when the panel is tucked away.
                picker_y = dock_y;
                let width = 320.0_f32.min(column);
                (x + (column - width) * 0.5, width)
            } else if pane > 0.0 {
                let px = x1 - pane + 16.0;
                let pw = pane - 32.0;
                let selected = self.backend.selected_profile();
                let profile = profiles.iter().find(|p| p.id == selected);
                let launch = self.launch_control(&setup, profile).filter(|_| account.is_some());
                let d = if launch.is_some() && ui_h >= 380.0 { 50.0 } else { 44.0 };
                let by = y1 - d - 14.0;
                let profile_y = y0 + 52.0;
                let stats = !transfer && by - profile_y >= 178.0;
                let profile_h = by - profile_y - if stats { 30.0 } else { 6.0 };
                let art = (y1 - y0 - 274.0)
                    .clamp(64.0, (ui_h * 0.34).min(pw).max(64.0))
                    .min((profile_h - 56.0).max(40.0));
                let art_y = profile_y + (profile_h - art - 55.0).max(0.0) * 0.5;
                let title_y = art_y + art + 10.0;
                let tint = palette::mix(self.cover_tint(&selected), color::hex(0x242428, 255), 0.38);
                let white = color::hex(0xffffff, 255);
                if let Some(p) = ui.paint() {
                    p.rounded(px - 16.0, y0, pane, y1 - y0, 16.0, tint);
                    desktop::icon(p, ButtonId::ToggleWardrobe, px + 14.0, y0 + 26.0, 18.0, white);
                    let label =
                        truncate_to_fit(p, Face::SemiBold, 13.0, tr("Active profile"), pw - 76.0);
                    p.text_centered(
                        Face::SemiBold,
                        13.0,
                        px + pw * 0.5,
                        y0 + 17.0,
                        white,
                        &label,
                    );
                    self.draw_cover(p, &selected, px + (pw - art) * 0.5, art_y, art);
                    let name = profile.map_or(tr("Vanilla"), |a| &a.name);
                    let size = (ui_w * 0.026).clamp(20.0, 30.0);
                    let fit = truncate_to_fit(p, Face::SemiBold, size, name, pw);
                    p.text_line(Face::SemiBold, size, 26.0, px, title_y, white, &fit);
                    let sub = format!(
                        "Minecraft {} · {}",
                        self.backend.profile_game(&selected),
                        account.as_ref().map_or(tr("Player"), account_short)
                    );
                    let sub = truncate_to_fit(p, Face::Regular, 13.0, &sub, pw);
                    p.text_line(
                        Face::Regular,
                        13.0,
                        18.0,
                        px,
                        title_y + 27.0,
                        color::hex(0xffffff, 184),
                        &sub,
                    );
                    if stats && let Some(profile) = profile {
                        let line = truncate_to_fit(
                            p,
                            Face::Regular,
                            11.5,
                            &profile_stats_line(profile),
                            pw,
                        );
                        p.text_line(
                            Face::Regular,
                            11.5,
                            17.0,
                            px,
                            by - 25.0,
                            color::hex(0xffffff, 188),
                            &line,
                        );
                    }
                }
                picker_y = title_y.max(y0 + top_h + 96.0).min(by - 44.0);
                if self.profile_popup_open {
                    controls.push(HitRect {
                        id: ButtonId::ToggleProfilePicker,
                        x: px,
                        y: picker_y,
                        w: pw,
                        h: 44.0,
                    });
                } else {
                    controls.push(HitRect {
                        id: ButtonId::ToggleMobilePanel,
                        x: px - 8.0,
                        y: y0 + 4.0,
                        w: 44.0,
                        h: 44.0,
                    });
                    desktop::tool(
                        ui,
                        controls,
                        ButtonId::ProfileOptions,
                        px + pw - 36.0,
                        y0 + 4.0,
                        44.0,
                    );
                    controls.push(HitRect {
                        id: ButtonId::OpenActiveProfile,
                        x: px,
                        y: profile_y,
                        w: pw,
                        h: profile_h,
                    });
                }
                if let Some(action) = launch {
                    let gap = (pw - d - 100.0) * 0.25;
                    let log_x = px + gap;
                    let add_x = px + pw - gap - 44.0;
                    let bx = px + (pw - d) * 0.5;
                    let ty = by + (d - 44.0) * 0.5;
                    if let Some(p) = ui.paint() {
                        desktop::icon(p, ButtonId::OpenLog, log_x + 22.0, ty + 22.0, 20.0, white);
                        desktop::icon(p, ButtonId::OpenNewProfile, add_x + 22.0, ty + 22.0, 20.0, white);
                        p.rounded(bx, by, d, d, d * 0.5, white);
                        widgets::draw_icon_play(
                            p,
                            bx + d * 0.53,
                            by + d * 0.5,
                            d * 0.40,
                            color::hex(0x111111, 255),
                        );
                    }
                    for (id, tx) in [(ButtonId::OpenLog, log_x), (ButtonId::SearchLibrary, add_x)] {
                        controls.push(HitRect { id, x: tx, y: ty, w: 44.0, h: 44.0 });
                    }
                    controls.push(HitRect { id: action, x: bx, y: by, w: d, h: d });
                } else {
                    desktop::tool(ui, controls, ButtonId::OpenLog, px, by, 44.0);
                    self.draw_play_action(
                        ui, controls, px + 48.0, by, pw - 48.0, d, &account, &setup, &profiles, false,
                    );
                }
                (px, pw)
            } else {
                let acct = if inline && column > 720.0 {
                    150.0
                } else {
                    46.0
                };
                // Settings has no avatar; the short layout keeps its profile and Play.
                if inline && self.route != Route::Settings && phone_search.is_none() && !portrait_skin {
                    self.draw_account_button(
                        ui,
                        controls,
                        x + column - acct,
                        ay,
                        acct,
                        ah,
                        &account,
                        accounts_open,
                    );
                }
                let portrait_player = mini && portrait_icons;
                let (start, end, by, bh) = if mini {
                    let mini_y = if portrait_player {
                        phone_dock::portrait_mini_controls_top(picker_y)
                    } else {
                        picker_y + 2.0
                    };
                    (x0 + 16.0, x1 - 18.0, mini_y, 44.0)
                } else {
                    (x + brand + 6.0, x + column - acct - 6.0, ay, ah)
                };
                let width = (end - start).min(512.0);
                let selected = self.backend.selected_profile();
                let launch = self.launch_control(&setup, profiles.iter().find(|p| p.id == selected));
                let round = mini && launch.is_some();
                let play = if round {
                    bh
                } else {
                    (width * 0.34).clamp(64.0, 158.0)
                };
                let px = start + (end - start - width) * 0.5;
                let add = mini && width - play >= 208.0;
                let pw = width - play - if add { 98.0 } else if mini { 52.0 } else { 8.0 };
                if mini {
                    let (account, setup, profiles) = (&account, &setup, &profiles);
                    let draw_player = move |ui: &mut Canvas<'_, '_>, controls: &mut Vec<HitRect>| {
                        if portrait_player && self.phone_first_download_active()
                            && let (Some(job), Setup::Running(progress)) = (&self.first_download, setup)
                        {
                            let layout = phone_dock::mini_player(px, by, width, bh, width);
                            self.draw_first_download_dock(ui, controls, job, progress, layout);
                            return;
                        }
                        if let Some(p) = ui.paint() {
                            let tint = self.cover_tint(&selected);
                            let (paint, radius, cover, text_x, text_w, title_y, meta_y, ink) = if portrait_player {
                                let m = phone_dock::mini_player(px, by, width, bh, pw);
                                (m.plate, m.radius, m.cover, m.text_x, m.text_w, m.title_y, m.meta_y,
                                    phone_dock::mini_player_backdrop(tint))
                            } else {
                                ((px - 8.0, by - 6.0, width + 18.0, bh + 12.0), 8.0,
                                    (px, by + 2.0, 40.0), px + 50.0, pw - bh - 8.0, by + 1.0, by + 22.0,
                                    palette::mix(tint, color::hex(0x242428, 255), 0.38))
                            };
                            p.rounded(paint.0, paint.1, paint.2, paint.3, radius, ink);
                            if portrait_player {
                                self.draw_mini_cover(p, &selected, cover.0, cover.1, cover.2);
                            } else {
                                self.draw_cover(p, &selected, cover.0, cover.1, cover.2);
                            }
                            let profile = profiles.iter().find(|p| p.id == selected);
                            let name = profile.map_or(tr("Vanilla"), |p| &p.name);
                            let name = truncate_to_fit(p, Face::SemiBold, 13.5, name, text_w);
                            let game = self.backend.profile_game(&selected);
                            // Where the name stands while Play goes on without a connection.
                            let player = if self.backend.offline_player().is_some() { tr("Offline") }
                                else { account.as_ref().map_or(tr("Player"), account_short) };
                            let mut meta = format!("Minecraft {game} · {player}");
                            // Beside the buttons, the version and the name go before the word.
                            if p.measure(Face::Regular, 12.0, &meta) > text_w {
                                meta = format!("{game} · {player}");
                            }
                            let meta = truncate_to_fit(p, Face::Regular, 12.0, &meta, text_w);
                            p.text_line(
                                Face::SemiBold,
                                13.5,
                                22.0,
                                text_x,
                                title_y,
                                color::hex(0xffffff, 255),
                                &name,
                            );
                            p.text_line(
                                Face::Regular,
                                12.0,
                                18.0,
                                text_x,
                                meta_y,
                                color::hex(0xffffff, if portrait_player { phone_dock::MINI_META_ALPHA } else { 184 }),
                                &meta,
                            );
                        }
                        controls.push(HitRect {
                            id: if self.profile_popup_open {
                                ButtonId::ToggleProfilePicker
                            } else {
                                ButtonId::OpenActiveProfile
                            },
                            x: px,
                            y: by,
                            w: pw,
                            h: bh,
                        });
                        // White, plateless 44 dp targets on the tinted bar.
                        let white = color::hex(0xffffff, 255);
                        let ink_shift = if portrait_player { phone_dock::MINI_INK_SHIFT } else { 0.0 };
                        let (cy, tool_y) = (by + bh * 0.5 + ink_shift, by + (bh - 44.0) * 0.5);
                        let log_x = px + pw + 6.0;
                        if let Some(p) = ui.paint() {
                            if portrait_player && cfg!(target_os = "android") {
                                widgets::draw_phone_terminal(p, log_x + 22.0, cy, 25.0, white);
                            } else {
                                desktop::icon(p, ButtonId::OpenLog, log_x + 22.0, cy,
                                    if portrait_player { 22.0 } else { 18.0 }, white);
                            }
                            if add {
                                let cx = log_x + 68.0 + if portrait_player {
                                    phone_dock::MINI_ADD_INK_SHIFT
                                } else { 0.0 };
                                widgets::draw_icon_plus_ring(p, cx, cy,
                                    if portrait_player { widgets::PHONE_ADD_RING_DP } else { 20.0 }, white);
                            }
                        }
                        controls.push(HitRect {
                            id: ButtonId::OpenLog,
                            x: log_x,
                            y: tool_y,
                            w: 44.0,
                            h: 44.0,
                        });
                        if add {
                            controls.push(HitRect {
                                id: if portrait_player && self.android_add_sheet_enabled() {
                                    ButtonId::DetailAdd(phone_add::AddCommand::FromMiniPlayer)
                                } else { ButtonId::SearchLibrary },
                                x: log_x + 46.0,
                                y: tool_y,
                                w: 44.0,
                                h: 44.0,
                            });
                        }
                        if account.is_some() && let Some(action) = launch {
                            // Ready: a bare white triangle, not the accent circle.
                            widgets::draw_bare_play(
                                ui,
                                controls,
                                action,
                                px + width - play,
                                by,
                                play,
                                bh,
                                portrait_player,
                            );
                        } else {
                            // Busy/failed setup stays on the existing real status/action path.
                            self.draw_play_action(
                                ui,
                                controls,
                                px + width - play,
                                by,
                                play,
                                bh,
                                account,
                                setup,
                                profiles,
                                false,
                            );
                        }
                    };
                    if home_dock_overlay {
                        draw_player(&mut Canvas::Hit(ui.ro()), controls);
                        paint_player = Some(draw_player);
                    } else {
                        draw_player(ui, controls);
                    }
                } else {
                    self.draw_profile_pill(
                        ui,
                        controls,
                        px,
                        by,
                        pw,
                        bh,
                        &setup,
                        &profiles,
                        true,
                        popup_open,
                        col_success,
                        col_danger,
                    );
                    self.draw_play_action(ui, controls, px + width - play, by, play, bh,
                        &account, &setup, &profiles, false);
                }
                (px, pw)
            }
        };
        let v_margin = if kb_h {
            4.0
        } else if short_h {
            6.0
        } else {
            12.0
        };
        // The peek overlays the live page. Only profile detail needs a protected action gutter;
        // reserve that while the rail is closed, not frame-by-frame as the cursor crosses it.
        let peek = self.library.layout.get().filter(|layout| layout.reopen
            && self.library.add.is_none() && !self.search_drops())
            .map_or(0.0, |layout| self.wardrobe_peek_width(ui, &hits, layout));
        let (main_x, main_y, main_w, main_h) = if self.desktop {
            let (x, y, w, h) = if desktop_full_page {
                (shell::GAP + shell::INSET, shell::HEADER, ui_w - 2.0 * (shell::GAP + shell::INSET), normal_desktop.height)
            } else { normal_desktop.page() };
            let gutter = if !desktop_full_page && normal_desktop.reopen && self.page_shown() == Route::Home && !self.on_home() {
                desktop::peek_extra(w)
            } else { 0.0 };
            (x, y, w - gutter, h)
        } else {
            let main_y = if focused_browse {
                self.portrait_static_top() + 2.0
            } else if phone_settings_page {
                phone_settings_header.bottom() + v_margin
            } else if portrait_skin {
                self.portrait_skin_content_top()
            } else if portrait_root && search_uses_static_top {
                browse_top + 58.0
            } else if portrait_root {
                if compact_portrait && phone_feed { home_top + 50.0 } else { profiles_top + 58.0 }
            } else if phone_skin && (pane > 0.0 || mini) {
                y0 + if pane > 0.0 { 8.0 } else { 58.0 }
            } else if pane > 0.0 && self.profile_detail && self.route == Route::Home {
                y0
            } else if phone_feed && ui_h >= 380.0 {
                y0 + top_h + 14.0
            } else {
                y0 + (if typing { 0.0 } else { top_h }) + v_margin
            };
            (
                x0 + pad,
                main_y,
                column,
                ((if mini { picker_y } else { dock_y }) - main_y - v_margin).max(0.0),
            )
        };

        let top_hits = if self.profile_popup_open || popup {
            &mut bg_hits
        } else {
            &mut hits
        };

        let page = Page {
            x: main_x,
            y: main_y,
            w: main_w,
            h: main_h,
            desktop_preview: self.desktop && !desktop_full_page && desktop.right > 0.0 && self.library.add.is_none(),
            setup: &setup,
            profiles: &profiles,
            accounts: &accounts,
            active: active_idx,
            account: &account,
            col_success,
            col_danger,
        };
        // Changing pages fades through: the old page fades out (0.10 s, drifting 6 dp), then the
        // new one fades in (0.26 s) rising 12 dp from the side it sits on in the rail. Accounts
        // comes up from the dock.
        let route = self.page_shown();
        let (before, since) = motion::changed(&self.page_motion, route);
        let rank = |route: Route| match route {
            Route::Home => 0,
            Route::Mods => 1,
            Route::Skins => 2,
            Route::Settings => 3,
            Route::AccountSwitcher => 4,
        };
        use motion::PortraitPage;
        let paint_page = matches!(&*ui, Canvas::Draw(_));
        let portrait_page = if self.detail_add.is_some() { PortraitPage::Add }
            else if self.phone_browsing() { PortraitPage::Search }
            else if self.profiles_page() { PortraitPage::Profiles }
            else if self.route == Route::Home && self.profile_detail { PortraitPage::ProfileDetail }
            else if self.route == Route::Home { PortraitPage::Home }
            else { PortraitPage::Other(self.route) };
        let paint_at = Instant::now();
        #[cfg(target_os = "android")]
        self.portrait_home_present.prepare(
            &self.motion, &self.portrait_page_motion, portrait_icons.then_some(portrait_page), paint_page, paint_at,
        );
        let portrait_progress = if portrait_icons {
            motion::portrait_page_progress(
                &self.motion, &self.portrait_page_motion, portrait_page, paint_page, paint_at,
            )
        } else {
            if paint_page { self.portrait_page_motion.set(None); }
            None
        };
        let portrait_managed = portrait_icons && (!matches!(portrait_page, PortraitPage::Other(_)) || portrait_progress.is_some());
        let down = if portrait_managed {
            !matches!(portrait_page, PortraitPage::Home)
        } else { rank(route) >= rank(before) };
        let (cx, cy) = (main_x + main_w * 0.5, main_y + main_h * 0.5);
        // Search/Profiles reuse Mods and Detail/Feed reuse Home. Do not reconstruct an
        // outgoing portrait page from state that now belongs to its destination.
        // Desktop Home and Search use different insets. Never redraw the previous page using
        // its destination's geometry, nor translate its replacement on fast reversals.
        let direct = desktop::direct_navigation(self.desktop, before, route) || full_library || desktop_full_page;
        let out = if portrait_managed || direct { 1.0 } else { self.motion.ease(since, 0.0, 0.10) };
        if phone_search.is_none() && !phone_updates && !catalog && before != route && out < 1.0 && matches!(ui, Canvas::Draw(_)) {
            let start = motion::mark(ui);
            self.draw_page(before, ui, &mut Vec::new(), &page, None);
            self.scroll_max.set(0);
            let drift = if down { -6.0 } else { 6.0 } * out;
            motion::shape(ui, start, 1.0 - out, 0.0, drift, 1.0, cx, cy);
        }
        let shown = if direct { 1.0 } else if portrait_managed { portrait_progress.unwrap_or(1.0) }
            else { self.motion.ease(since, 0.07, 0.26) };
        let start = motion::mark(ui);
        if desktop_preparation {
            self.draw_desktop_preparation(ui, top_hits, &page);
        } else if full_library && !desktop_full_page {
            // The library already drew across the centre; don't paint (or register hidden
            // controls for) Home/Search over it. The top bar, wardrobe and player stay live.
        } else if phone_updates {
            let bottom = (if mini { picker_y } else { dock_y }) - 8.0;
            let width = (safe_w - 2.0 * pad).clamp(0.0, 600.0);
            let x = x0 + (safe_w - width) * 0.5;
            self.draw_phone_updates(ui, top_hits, (x, y0 + 3.0, width, bottom));
        } else if installed_page {
            let bottom = if hide_installed_chrome { y1 } else if mini { picker_y - 8.0 } else { dock_y - 8.0 };
            let installed_start = motion::mark(ui);
            self.draw_phone_installed(ui, top_hits, x0 + 16.0, y0 + 6.0, safe_w - 32.0, bottom);
            motion::shape(ui, installed_start, self.phone_installed_alpha(), 0.0, 0.0, 1.0, x0, y0);
        } else if let Some(search) = phone_search {
            let bottom = if hide_search_chrome { y1 } else if mini { picker_y - 8.0 } else { dock_y - 8.0 };
            self.draw_phone_profile_search(ui, top_hits, search, &profiles, bottom);
        } else if catalog {
            #[cfg(not(target_os = "android"))]
            {
                self.draw_page(Route::Home, ui, &mut Vec::new(), &page, None);
                self.desk_pill.set(None);
                let width = (ui_w - 48.0).min(740.0);
                let height = (ui_h - 48.0).min(660.0);
                let x = (ui_w - width) * 0.5;
                let y = (ui_h - height) * 0.5;
                if let Some(p) = ui.paint() {
                    p.batch.blur_at = p.batch.vertices.len() as u32;
                    p.rounded(0.0, 0.0, ui_w, ui_h, 0.0, color::hex(0x000000, 155));
                    p.rounded(x, y, width, height, 18.0, color::hex(0x1d1d20, 255));
                    p.border(x, y, width, height, 18.0, palette::border());
                    let pid = self.effective_mods_profile_id(&profiles);
                    let name = profiles
                        .iter()
                        .find(|q| q.id == pid)
                        .map_or(tr("Vanilla"), |q| q.name.as_str());
                    let title = trf("Add to {profile}", &[("profile", name)]);
                    let title = truncate_to_fit(p, Face::SemiBold, 21.0, &title, width - 108.0);
                    p.text_line(
                        Face::SemiBold,
                        21.0,
                        68.0,
                        x + 22.0,
                        y,
                        palette::text(),
                        &title,
                    );
                    widgets::draw_icon_search(
                        p,
                        x + width - 38.0,
                        y + 34.0,
                        18.0,
                        palette::body(),
                        true,
                    );
                }
                top_hits.push(HitRect {
                    id: ButtonId::GoHome,
                    x: x + width - 60.0,
                    y: y + 12.0,
                    w: 44.0,
                    h: 44.0,
                });
                self.draw_mods_view(
                    ui,
                    top_hits,
                    x + 22.0,
                    y + 68.0,
                    width - 44.0,
                    height - 88.0,
                    &profiles,
                    col_success,
                    col_danger,
                );
            }
        } else if self.desktop && self.route == Route::AccountSwitcher {
            self.draw_page(self.account_origin, ui, &mut Vec::new(), &page, None);
            self.draw_desktop_accounts(ui, top_hits, &page);
        } else if !self.desktop && self.route == Route::AccountSwitcher {
            // Keep the dock reachable. The account drawer owns the safe space above it.
            top_hits.retain(|r| r.y >= dock_y);
            self.draw_page(self.account_origin, ui, &mut Vec::new(), &page, None);
            let drawer_w = (safe_w - 38.0).clamp(304.0, 410.0).min(safe_w);
            let h = dock_y - y0;
            if let Some(p) = ui.paint() {
                p.rounded(0.0, 0.0, ui_w, dock_y, 0.0, color::hex(0x000000, 145));
            }
            let mark = motion::mark(ui);
            if let Some(p) = ui.paint() {
                p.rounded(x0, y0, drawer_w, h, 14.0, palette::card_solid());
            }
            self.draw_account_button(
                ui,
                top_hits,
                x0 + 12.0,
                y0 + 6.0,
                drawer_w - 72.0,
                44.0,
                &account,
                0.0,
            );
            desktop::tool(
                ui,
                top_hits,
                ButtonId::OpenSettings,
                x0 + drawer_w - 56.0,
                y0 + 6.0,
                44.0,
            );
            if h >= 112.0 {
                self.draw_account_switcher(
                    ui,
                    top_hits,
                    x0 + 12.0,
                    y0 + 54.0,
                    drawer_w - 24.0,
                    h - 54.0,
                    &accounts,
                    active_idx,
                    col_success,
                );
            }
            if safe_w > drawer_w {
                top_hits.push(HitRect {
                    id: ButtonId::SettingsBack,
                    x: x0 + drawer_w,
                    y: y0,
                    w: safe_w - drawer_w,
                    h,
                });
            }
            motion::shape(
                ui,
                mark,
                1.0,
                -(1.0 - accounts_open) * drawer_w,
                0.0,
                1.0,
                x0,
                y0,
            );
        } else {
            self.draw_page(self.route, ui, top_hits, &page, home_dock_overlay.then_some(y1));
        }
        if !installed_page && !popup && self.android_installed_search_ime_ticket().is_some()
            && let Some(input) = self.installed_search.as_deref()
            && let Some((field_y, field_h)) = home::focused_installed_search_bounds(y0, y1)
        {
            self.draw_installed_search_field(ui, top_hits, x0 + pad, field_y,
                safe_w - 2.0 * pad, field_h, input);
        }
        let drift = if portrait_progress.is_some() { 8.0 } else { 12.0 };
        let rise = (1.0 - shown) * if down { drift } else { -drift };
        if phone_search.is_none() && !phone_updates && !installed_page {
            motion::shape(ui, start, shown, 0.0, rise, 1.0, cx, cy);
        }
        if !popup && self.route != Route::AccountSwitcher
            && let (Some(name), Some(p)) = (&bar_name, ui.paint())
        {
            desktop::bar_name(p, name);
        }

        // Complete the Home shell in paint order before any drawer, blur, or sheet. The
        // mini-player stays opaque and sits above the scrim at their shared edge.
        if let (Some(draw_dock), Some(draw_player)) = (paint_dock, paint_player) {
            let mut paint_only = Vec::new();
            draw_dock(ui, &mut paint_only);
            paint_only.clear();
            draw_player(ui, &mut paint_only);
        }
        if mini && portrait_icons && !install_active && let Some(note) = &self.status_note {
            let plate = phone_dock::portrait_mini_controls_top(picker_y) - 6.0;
            self.draw_phone_note(ui, if popup { &mut bg_hits } else { &mut hits }, x0 + 8.0, plate - 8.0, safe_w - 16.0, note);
        }

        let (was_dialog, dialog_since) = motion::changed(&self.dialog_motion, popup && phone_settings_sheet.is_none());
        let entered = was_onboarding && !onboarding;
        if let Some(frame) = phone_settings_sheet {
            *self.last_dialog.borrow_mut() = None;
            hits.clear();
            self.draw_phone_settings_sheet(ui, &mut hits, frame, &setup, &profiles, col_success, col_danger);
            if entered { self.enter_shell(ui, shell_start, shell_since, ui_w, ui_h); }
            return hits;
        }
        self.announcement_sheet_bounds.set(None);
        if let Some(frame) = announcement {
            *self.last_dialog.borrow_mut() = None;
            hits.clear();
            self.draw_phone_announcement_sheet(ui, &mut hits, x0, y0, safe_w, y1, frame);
            if entered { self.enter_shell(ui, shell_start, shell_since, ui_w, ui_h); }
            return hits;
        }
        if self.draw_first_download_screen(ui, &mut hits, &setup, (x0, y0, safe_w, y1), false) {
            return hits;
        }
        let (pop_y, pop_h) = (y0, y1 - y0);
        let (dialog_cx, dialog_cy) = ((x0 + x1) * 0.5, (y0 + y1) * 0.5);
        if popup {
            let target_pop_w = if self.log_open {
                840.0
            } else if self.mod_details.is_some() {
                600.0
            } else if install_active || self.health_modal_open || self.cape_modal_open {
                500.0
            } else {
                460.0
            };
            let pop_w = f32::min(target_pop_w, safe_w - 2.0 * pad);
            let pop_x = x0 + ((safe_w - pop_w) * 0.5).round();
            // A question zooms in (0.96 to 1, opaque a third of the way) while the dim eases in.
            let shown = self.motion.ease(dialog_since, 0.0, 0.24);
            // Keep the portrait appearance page legible and fixed behind its bottom sheet.
            // Other questions keep their familiar blurred background.
            let appearance = appearance_frame.is_some() || (portrait_skin && (self.wardrobe_open || self.cape_modal_open));
            let dim = appearance_frame.map_or(shown, |frame| frame.scrim);
            if let Some(p) = ui.paint() {
                if !appearance {
                    p.batch.blur_at = p.batch.vertices.len() as u32;
                }
                p.rounded(
                    0.0,
                    0.0,
                    ui_w,
                    ui_h,
                    0.0,
                    color::with_alpha(palette::bg_outer(), 0.55 * dim),
                );
            }
            let card_start = motion::mark(ui);
            if let Some(frame) = appearance_frame {
                *self.last_dialog.borrow_mut() = None;
                hits.clear();
                self.draw_phone_appearance_sheet(ui, &mut hits, (x0, y0, safe_w, pop_h), &account, Some(frame));
                if !frame.actionable() {
                    hits.clear();
                    self.skin_drag_bounds.set(None);
                    self.cape_strip_bounds.set(None);
                }
            } else if self.log_open && self.desktop {
                *self.last_dialog.borrow_mut() = None;
                self.draw_desktop_log(ui, &mut hits, col_danger);
            } else if self.log_open {
                *self.last_dialog.borrow_mut() = None;
                self.draw_log_dialog(ui, &mut hits, pop_x, pop_y, pop_w, pop_h, col_danger);
            } else if let Some(editor) = &self.icon_editor {
                *self.last_dialog.borrow_mut() = None;
                editor.draw(ui, &mut hits, pop_x, pop_y, pop_w, pop_h);
            } else if self.confirm_free_space {
                let bytes = self.backend.reclaimable().unwrap_or(0);
                *self.last_dialog.borrow_mut() = Some(ClosedDialog::FreeSpace { bytes });
                self.draw_free_space_confirm(ui, &mut hits, pop_x, pop_y, pop_w, pop_h, bytes);
            } else if self.language_popup_open {
                *self.last_dialog.borrow_mut() = Some(ClosedDialog::Language);
                self.draw_language_popup(ui, &mut hits, pop_x, pop_y, pop_w, pop_h, col_success);
            } else if let Some((ref id, ref name)) = self.confirm_remove_profile {
                // As counted now, not when the bin was tapped.
                let worlds = profiles
                    .iter()
                    .find(|p| &p.id == id)
                    .map_or(0, |p| p.worlds);
                *self.last_dialog.borrow_mut() = Some(ClosedDialog::Remove {
                    name: name.clone(),
                    worlds,
                });
                self.draw_remove_confirm(
                    ui, &mut hits, pop_x, pop_y, pop_w, pop_h, name, worlds,
                );
            } else if let Some(ref open) = self.pending_open {
                *self.last_dialog.borrow_mut() = Some(ClosedDialog::PendingOpen(open.clone()));
                let target_id = self.import_profile(open.kind);
                let profile_name = profiles
                    .iter()
                    .find(|p| p.id == target_id)
                    .or_else(|| profiles.first())
                    .map_or("Default", |p| p.name.as_str());
                self.draw_pending_open_confirm(
                    ui,
                    &mut hits,
                    pop_x,
                    pop_y,
                    pop_w,
                    pop_h,
                    open,
                    profile_name,
                );
            } else if self.cape_modal_open {
                *self.last_dialog.borrow_mut() = None;
                if self.desktop {
                    self.draw_cape_picker(ui, &mut hits, pop_x, pop_y, pop_w, pop_h);
                } else {
                    self.draw_phone_appearance_sheet(ui, &mut hits, (x0, y0, safe_w, pop_h), &account, None);
                }
            } else if self.announcement_menu_open {
                *self.last_dialog.borrow_mut() = None;
                self.draw_announcement_menu(ui, &mut hits, pop_x, pop_y, pop_w, pop_h);
            } else if self.updates_open {
                *self.last_dialog.borrow_mut() = None;
                self.draw_updates(ui, &mut hits, pop_x, pop_y, pop_w, pop_h);
            } else if let Some(info) = &self.mod_details {
                *self.last_dialog.borrow_mut() = None;
                self.draw_mod_details(ui, &mut hits, pop_x, pop_y, pop_w, pop_h, info);
            } else if self.health_modal_open {
                *self.last_dialog.borrow_mut() = Some(ClosedDialog::Health);
                self.draw_health_modal(
                    ui,
                    &mut hits,
                    pop_x,
                    pop_y,
                    pop_w,
                    pop_h,
                    &setup,
                    &profiles,
                    col_success,
                    col_danger,
                );
            } else if self.wardrobe_open {
                *self.last_dialog.borrow_mut() = None;
                if self.desktop {
                    self.draw_wardrobe_dialog(ui, &mut hits, pop_x, pop_y, pop_w, pop_h, &account);
                } else {
                    self.draw_phone_appearance_sheet(ui, &mut hits, (x0, y0, safe_w, pop_h), &account, None);
                }
            } else if install_active {
                *self.last_dialog.borrow_mut() = None;
                match &setup {
                    Setup::Running(progress) => self.draw_setup_running(
                        ui,
                        &mut hits,
                        pop_x,
                        pop_y,
                        pop_w,
                        pop_h,
                        progress,
                        col_success,
                    ),
                    Setup::Failed { stage, error } => self.draw_setup_failed(
                        ui, &mut hits, pop_x, pop_y, pop_w, pop_h, *stage, error,
                    ),
                    _ => {}
                }
            }
            if !appearance {
                let scale = 0.96 + 0.04 * shown;
                motion::shape(ui, card_start, shown * 3.0, 0.0, 0.0, scale, dialog_cx, dialog_cy);
            }
            if entered {
                self.enter_shell(ui, shell_start, shell_since, ui_w, ui_h);
            }
            return hits;
        }
        if self.detail_add.is_some() {
            self.library.layout.set(None);
            self.panel_model.set(None);
            hits.clear();
            self.draw_detail_add_sheet(ui, &mut hits, &profiles, (x0, y0, safe_w, y1 - y0));
            return hits;
        }
        if self.installed_import_open || self.installed_sort_open
            || self.installed_sort_motion.closing(Instant::now(), self.motion.on.get()) {
            self.library.layout.set(None);
            self.panel_model.set(None);
            // Expose only the foreground controls. Empty space is consumed in click()
            // without letting an underlying action or divider handle the gesture.
            if self.installed_import_open {
                hits.clear();
                self.draw_installed_import(ui, &mut hits);
                hits.retain(|h| h.id != ButtonId::CloseInstalledImport || h.w < ui_w);
            } else {
                if self.profiles_page() {
                    use desktop_menu::LibraryOrder::{ModCount, Name, Recents};
                    let rows = [Recents, Name, ModCount].map(|order| {
                        (ButtonId::ChooseLibrarySort(order), order.label(), self.library.order == order)
                    });
                    self.draw_sort_sheet(ui, &mut hits, &rows);
                }
                hits.retain(|h| matches!(
                    h.id, ButtonId::SetInstalledOrder(_) | ButtonId::ToggleInstalledEnabled
                        | ButtonId::ChooseLibrarySort(_)
                ));
            }
            return hits;
        }
        // On a PC the list drops down from Home's picker (no dim: a PC's menus don't dim the window).
        let drop = self.desk_pill.get().filter(|_| self.desktop);
        if (self.profile_popup_open
            || (popup_open > 0.0 && !typing && matches!(ui, Canvas::Draw(_))))
            && (!self.desktop || drop.is_some())
        {
            // The pop-up rises out of the profile pill (0.20 s) and lowers back into it (0.13 s);
            // while closing, it takes no taps and leaves the page's scroll_max alone.
            if let Some(p) = ui.paint()
                && drop.is_none()
            {
                p.rounded(
                    0.0,
                    0.0,
                    ui_w,
                    dock_y,
                    0.0,
                    color::with_alpha(palette::bg_outer(), 0.58 * popup_open),
                );
            }
            let saved_scroll = self.scroll_max.get();
            let mut closing_hits = Vec::new();
            let popup_hits = if self.profile_popup_open {
                &mut hits
            } else {
                &mut closing_hits
            };
            let (top_lim, bottom_lim, list_x, list_w) = match drop {
                Some((x, y, w, h)) => (y + h, ui_h - 8.0, x, w),
                None if pane == 0.0 && prof_w < 260.0 => {
                    // A narrow dock pill is too small for the menu's title, action and row details.
                    let width = 320.0_f32.min(main_w);
                    let x = (prof_x + (prof_w - width) * 0.5)
                        .clamp(main_x, (main_x + main_w - width).max(main_x));
                    (y0 + top_h, picker_y, x, width)
                }
                None => (y0 + top_h, picker_y, prof_x, prof_w),
            };
            let start = motion::mark(ui);
            self.draw_profile_popup(
                ui,
                popup_hits,
                ui_w,
                top_lim,
                bottom_lim,
                list_x,
                list_w,
                drop.is_some(),
                &setup,
                &profiles,
                col_success,
                col_danger,
            );
            if !self.profile_popup_open {
                self.scroll_max.set(saved_scroll);
            }
            let (cx, cy) = (
                list_x + list_w * 0.5,
                if drop.is_some() { top_lim } else { dock_y },
            );
            let rise = if drop.is_some() { -8.0 } else { 10.0 } * (1.0 - popup_open);
            motion::shape(
                ui,
                start,
                popup_open,
                0.0,
                rise,
                0.97 + 0.03 * popup_open,
                cx,
                cy,
            );
        }
        if was_dialog {
            let out = 1.0 - self.motion.ease(dialog_since, 0.0, 0.14);
            if out > 0.0
                && matches!(ui, Canvas::Draw(_))
                && let Some(closed) = self.last_dialog.borrow().clone()
            {
                if let Some(p) = ui.paint() {
                    p.rounded(
                        0.0,
                        0.0,
                        ui_w,
                        ui_h,
                        0.0,
                        color::with_alpha(palette::bg_outer(), 0.55 * out),
                    );
                }
                let saved_scroll = self.scroll_max.get();
                let card_start = motion::mark(ui);
                let mut inert = Vec::new();
                let target_pop_w = if matches!(closed, ClosedDialog::Health) {
                    500.0
                } else {
                    460.0
                };
                let pop_w = f32::min(target_pop_w, safe_w - 2.0 * pad);
                let pop_x = x0 + ((safe_w - pop_w) * 0.5).round();
                match closed {
                    ClosedDialog::FreeSpace { bytes } => self
                        .draw_free_space_confirm(ui, &mut inert, pop_x, pop_y, pop_w, pop_h, bytes),
                    ClosedDialog::Language => self.draw_language_popup(
                        ui,
                        &mut inert,
                        pop_x,
                        pop_y,
                        pop_w,
                        pop_h,
                        col_success,
                    ),
                    ClosedDialog::Remove { ref name, worlds } => self.draw_remove_confirm(
                        ui, &mut inert, pop_x, pop_y, pop_w, pop_h, name, worlds,
                    ),
                    ClosedDialog::Health => self.draw_health_modal(
                        ui,
                        &mut inert,
                        pop_x,
                        pop_y,
                        pop_w,
                        pop_h,
                        &setup,
                        &profiles,
                        col_success,
                        col_danger,
                    ),
                    ClosedDialog::PendingOpen(ref open) => {
                        let target_id = self.import_profile(open.kind);
                        let profile_name = profiles
                            .iter()
                            .find(|p| p.id == target_id)
                            .or_else(|| profiles.first())
                            .map_or("Default", |p| p.name.as_str());
                        self.draw_pending_open_confirm(
                            ui,
                            &mut inert,
                            pop_x,
                            pop_y,
                            pop_w,
                            pop_h,
                            open,
                            profile_name,
                        );
                    }
                }
                self.scroll_max.set(saved_scroll);
                let scale = 0.96 + 0.04 * out;
                motion::shape(
                    ui,
                    card_start,
                    out * 3.0,
                    0.0,
                    0.0,
                    scale,
                    dialog_cx,
                    dialog_cy,
                );
            }
        }
        if entered {
            self.enter_shell(ui, shell_start, shell_since, ui_w, ui_h);
        }
        let menu = self.library.menu.as_ref();
        let can_render_menu = (self.desktop || self.running_since.is_none())
            && match menu {
                Some(DesktopMenu::PhoneInstalled(sheet)) => self.phone_installed_sheet_allowed(sheet, ui_w, ui_h),
                _ => true,
            };
        let profile_sheet_kind = menu.and_then(DesktopMenu::phone_sheet_kind);
        let profile_sheet_allowed = can_render_menu && self.android_add_sheet_enabled()
            && ((self.route == Route::Home && self.profile_detail)
                || self.phone_library_context(ui_w, ui_h))
            && !phone_updates && self.phone_profile_create.is_none() && !self.phone_accounts_block_input()
            && (ui_h > ui_w || profile_sheet_kind == Some(phone_sheet_motion::ProfileSheet::Name));
        let profile_sheet = if profile_sheet_allowed && (menu.is_none() || profile_sheet_kind.is_some()) {
            self.phone_profile_sheet_motion.frame(profile_sheet_kind, Instant::now(), self.motion.on.get())
        } else {
            self.phone_profile_sheet_motion.clear();
            None
        };
        if can_render_menu && let Some(menu) = menu {
            self.library.layout.set(None);
            self.panel_model.set(None);
            self.draw_desktop_menu(ui, &mut hits, menu, profile_sheet);
            if self.motion.on.get() && profile_sheet.is_some() {
                *self.retained_phone_profile_sheet.borrow_mut() = Some(menu.clone());
            } else {
                self.retained_phone_profile_sheet.borrow_mut().take();
            }
        } else if let Some(frame) = profile_sheet {
            if let Some(previous) = self.retained_phone_profile_sheet.borrow().as_ref() {
                self.library.layout.set(None);
                self.panel_model.set(None);
                self.draw_desktop_menu(ui, &mut hits, previous, Some(frame));
                hits.clear();
                self.library.menu_bounds.set(None);
            }
        } else {
            self.retained_phone_profile_sheet.borrow_mut().take();
        }
        if !self.desktop && (!phone_skin || popup && !(self.wardrobe_open || self.cape_modal_open)
            || self.profile_popup_open || self.running_since.is_some())
        {
            self.panel_model.set(None);
            self.skin_drag_bounds.set(None);
            self.cape_strip_bounds.set(None);
        }
        if let Some(layout) = self.library.layout.get() {
            if layout.reopen && self.library.add.is_none() && !self.search_drops() {
                self.wardrobe_peek(ui, &mut hits, layout, &account, peek);
            }
            // A window too narrow for three panels: Add content lies over the page.
            if layout.right <= 0.0 && self.library.add.is_some() {
                let at = (ui_w - 328.0, shell::HEADER, 320.0, layout.height);
                for hit in &mut hits {
                    if hit.x + hit.w * 0.5 >= at.0 && (at.1..at.1 + at.3).contains(&(hit.y + hit.h * 0.5)) {
                        hit.w = 0.0;
                    }
                }
                hits.push(HitRect { id: ButtonId::Desktop(DesktopCommand::ScrollBar), x: at.0, y: at.1, w: at.2, h: at.3 });
                self.draw_add_panel(ui, &mut hits, &profiles, at);
            }
            if self.search_drops() {
                self.draw_search_drop(ui, &mut hits, &profiles);
            }
        }
        if self.running_since.is_some() && !self.desktop {
            hits.retain(|hit| hit.id == ButtonId::StopGame);
        }
        if self.phone_profile_create.is_some() {
            hits.clear();
            self.draw_phone_profile_choices(ui, &mut hits);
            return hits;
        }
        if phone_updates {
            self.draw_phone_updates_sheet(ui, &mut hits, safe);
        }
        if let Some(openness) = self.phone_accounts.frame(Instant::now(), self.motion.on.get()) {
            // The drawer pushes the completed page as a whole. Never relayout or route the
            // underlying header, content or dock, and expose only the panel's controls.
            hits.clear();
            self.draw_phone_accounts(ui, &mut hits, &page, page_start, safe, openness);
            if !self.phone_accounts.is_open() {
                hits.clear(); // Closing sheet still shields the page, even though it has no rows.
            }
        }
        hits
    }

    /// Into the launcher after signing in: everything since `start` zooms from 0.985 to 1.
    fn enter_shell(&self, ui: &mut Canvas<'_, '_>, start: usize, since: Instant, w: f32, h: f32) {
        let shown = self.motion.ease(since, 0.0, 0.30);
        motion::shape(
            ui,
            start,
            1.0,
            0.0,
            0.0,
            0.985 + 0.015 * shown,
            w * 0.5,
            h * 0.5,
        );
    }

    fn phone_browsing(&self) -> bool {
        !self.desktop && self.route == Route::Mods && self.browsing
    }

    // Two-column global Search only. A keyboard-compressed window must retain its
    // compact field and all available rows; never shift the album or Add search.
    fn android_search_portrait(&self, w: f32, h: f32) -> bool {
        self.phone_browsing() && self.android_add_sheet_enabled() && h > w
            && (320.0..520.0).contains(&(w - self.safe.left - self.safe.right))
            && h - self.safe.top - self.safe.bottom >= 460.0
    }

    fn focused_phone_browse(&self, safe_w: f32) -> bool {
        self.phone_browsing() && self.android_add_sheet_enabled()
            && (320.0..520.0).contains(&safe_w)
            && (self.mod_search_focused || !self.phone_search_query.trim().is_empty())
    }

    fn clear_phone_search(&mut self, keep_focus: bool) {
        self.phone_search_query.clear();
        self.phone_search_filter = None;
        self.mod_search_focused = keep_focus;
        self.feed_scroll.set(0.0);
    }

    fn browse_query(&self) -> &str {
        if self.desktop {
            &self.mod_search_query
        } else {
            &self.phone_search_query
        }
    }

    fn browse_results<'a>(
        &'a self,
        profiles: &'a [Profile],
        source: &'a ModSearch,
        query: &str,
    ) -> Vec<(&'a str, &'a str, ButtonId)> {
        let mut results = Vec::new();
        for (i, profile) in profiles.iter().enumerate() {
            if profile.name.to_lowercase().contains(query) {
                results.push((
                    profile.name.as_str(),
                    tr("Profile"),
                    ButtonId::SelectProfile(i),
                ));
            }
        }
        for (name, id) in [
            (tr("Skins & Capes"), ButtonId::OpenSkins),
            (tr("Import files"), ButtonId::BrowseFiles),
            (tr("Game log"), ButtonId::OpenLog),
            (tr("Settings & Color theme"), ButtonId::OpenSettings),
        ] {
            if name.to_lowercase().contains(query) {
                results.push((name, tr("Launcher"), id));
            }
        }
        for (kind, label) in [
            (ProfileContent::Packs, tr("Pack")),
            (ProfileContent::Shaders, tr("Shader")),
        ] {
            let Some(browser) = self.catalogue_browser(kind) else { continue };
            for (i, item) in browser.hits.iter().enumerate() {
                if item.title.to_lowercase().contains(query) {
                    results.push((item.title.as_str(), label, ButtonId::FindProject(kind, i)));
                }
            }
        }
        if let ModSearch::Done(items) = source {
            for (i, item) in items.iter().enumerate() {
                if item.name.to_lowercase().contains(query) {
                    results.push((
                        item.name.as_str(),
                        tr("Mod"),
                        ButtonId::FindProject(ProfileContent::Mods, i),
                    ));
                }
            }
        }
        results
    }

    fn phone_search_results<'a>(
        &'a self,
        profiles: &'a [Profile],
        source: &'a ModSearch,
        query: &str,
    ) -> Vec<(&'a str, &'a str, ButtonId)> {
        let mut results = self.browse_results(profiles, source, query);
        if let Some(filter) = self.phone_search_filter {
            results.retain(|result| PhoneSearchGroup::of(result.2) == filter);
        }
        // Stable within each group. Keyboard and painting share this ordering.
        results.sort_by_key(|result| PhoneSearchGroup::of(result.2));
        results
    }

    fn phone_search_filters(&self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>,
        x: f32, y: f32, w: f32, h: f32,
    ) -> f32 {
        use phone_search_chips::{FONT, PILL, TAP, layout};
        let chips = [
            None, Some(PhoneSearchGroup::Profiles), Some(PhoneSearchGroup::Packs),
            Some(PhoneSearchGroup::Shaders), Some(PhoneSearchGroup::Mods),
        ].map(|filter| (filter, filter.map_or(tr("All"), PhoneSearchGroup::label)));
        let measured = chips.map(|(_, title)| ui.ro().measure(Face::SemiBold, FONT, title));
        let Some(layout) = layout(w, h, measured) else { return 0.0 };
        for ((filter, title), slot) in chips.into_iter().zip(layout.slots) {
            let bx = x + slot.x;
            let by = y + slot.y;
            let width = slot.width;
            hits.push(HitRect {
                id: ButtonId::FilterPhoneSearch(filter), x: bx, y: by, w: width, h: TAP,
            });
            if let Some(p) = ui.paint() {
                let active = self.phone_search_filter == filter;
                let fill = if active { palette::accent() } else { palette::pill() };
                let ink = if active { color::hex(0x121212, 255) } else { palette::text() };
                let title = truncate_to_fit(p, Face::SemiBold, FONT, title, width - 2.0 * layout.pad);
                p.rounded(bx, by + (TAP - PILL) * 0.5, width, PILL, PILL * 0.5, fill);
                let tw = p.measure(Face::SemiBold, FONT, &title);
                p.text_line(Face::SemiBold, FONT, TAP, bx + (width - tw) * 0.5, by, ink, &title);
            }
        }
        layout.advance
    }

    fn phone_search_target(&self) -> Option<ButtonId> {
        let query = self.phone_search_query.trim().to_lowercase();
        if query.is_empty() {
            return None;
        }
        let profiles = self.backend.profiles();
        let source = self.backend.mod_search();
        let results = self.phone_search_results(&profiles, &source, &query);
        // The keyboard may navigate locally, never import, download, launch or submit
        // an external search. Ignore a non-navigational first hit rather than skipping it.
        match results.first()?.2 {
            id @ (ButtonId::SelectProfile(_) | ButtonId::OpenSettings | ButtonId::OpenLog) => Some(id),
            ButtonId::FindProject(ProfileContent::Mods, i) => Some(ButtonId::OpenRegistryModDetails(i)),
            _ => None,
        }
    }

    fn draw_browse_input(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        roomy: bool,
    ) -> f32 {
        let portrait = roomy && self.android_search_portrait(ui.ro().w, ui.ro().h);
        let h = if portrait { 48.0 } else if roomy { 50.0 } else { 44.0 };
        let query = self.browse_query();
        let clear = !query.is_empty() && w >= 132.0;
        let lead = 44.0;
        let submit = HitRect {
            id: if self.phone_browsing() && query.trim().is_empty() {
                ButtonId::FocusModSearch
            } else {
                ButtonId::SubmitModSearch
            },
            x, y, w: lead, h,
        };
        let field = HitRect {
            id: ButtonId::FocusModSearch,
            x: x + lead,
            y,
            w: w - lead - if clear { 44.0 } else { 0.0 },
            h,
        };
        if let Some(p) = ui.paint() {
            let radius = if portrait { 4.0 } else if roomy { 6.0 } else { 8.0 };
            let (bg, ink) = (color::hex(0xffffff, 255), color::hex(0x17171a, 255));
            p.rounded(x, y, w, h, radius, bg);
            if self.mod_search_focused {
                p.border(x, y, w, h, radius, palette::accent());
            }
            let icon = if portrait { 28.0 } else if roomy { 26.0 } else { 18.0 };
            widgets::draw_icon_search(p, x + 22.0, y + h * 0.5, icon, ink, false);
            if clear {
                widgets::draw_icon_search(p, x + w - 22.0, y + h * 0.5, 20.0, ink, true);
            }
            let empty = query.is_empty();
            let text = if empty { tr("What do you want to play?") } else { query };
            let face = if roomy {
                if empty { Face::SemiBold } else { Face::Medium }
            } else {
                Face::Regular
            };
            let font_size = if portrait && empty { 16.0 } else if roomy { 15.0 } else { 14.0 };
            let mut shown = text;
            let room = field.w - 18.0;
            if !empty && self.mod_search_focused {
                while !shown.is_empty() && p.measure(face, font_size, shown) > room {
                    shown = &shown[shown.chars().next().unwrap().len_utf8()..];
                }
            }
            let label = truncate_to_fit(p, face, font_size, shown, room);
            p.text_line(face, font_size, h, field.x, y, if empty { color::with_alpha(ink, 0.7) } else { ink }, &label);
            if self.mod_search_focused {
                let caret = if empty { 0.0 } else { p.measure(face, font_size, &label) };
                let caret_h = if roomy { 22.0 } else { h - 24.0 };
                p.rounded(field.x + caret, y + (h - caret_h) * 0.5, 1.0, caret_h, 0.0, ink);
            }
        }
        hits.push(submit);
        hits.push(field);
        if clear {
            hits.push(HitRect { id: ButtonId::ClearPhoneSearch, x: x + w - 44.0, y, w: 44.0, h });
        }
        h
    }

    fn draw_focused_browse_bar(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, x: f32, y: f32, w: f32,
    ) -> f32 {
        const TAP: f32 = 44.0;
        const FIELD_H: f32 = 32.0;
        // The arrow sits on the page's margin; its target reaches out to the edge.
        let back = HitRect { id: ButtonId::ClosePhoneBrowseSearch, x: (x - 14.0).max(self.safe.left), y, w: TAP, h: TAP };
        let fx = back.x + TAP + 2.0;
        let fw = (x + w - fx).max(0.0);
        let query = self.browse_query();
        let clear = !query.is_empty();
        let field = HitRect {
            id: ButtonId::FocusModSearch, x: fx, y, w: fw - if clear { TAP } else { 0.0 }, h: TAP,
        };
        if let Some(p) = ui.paint() {
            let fy = y + (TAP - FIELD_H) * 0.5;
            widgets::draw_icon_back_arrow(p, back.x + TAP * 0.5, y + TAP * 0.5, palette::text());
            p.rounded(fx, fy, fw, FIELD_H, FIELD_H * 0.5, color::hex(0x343434, 255));
            if clear {
                widgets::draw_icon_search(p, fx + fw - TAP * 0.5, y + TAP * 0.5, 18.0, palette::text(), true);
            }
            let empty = query.is_empty();
            let mut text = if empty { tr("What do you want to play?") } else { query };
            let room = (field.w - 27.0).max(0.0);
            if self.mod_search_focused && !empty {
                while !text.is_empty() && p.measure(Face::Regular, 16.0, text) > room {
                    text = &text[text.chars().next().unwrap().len_utf8()..];
                }
            }
            let label = truncate_to_fit(p, Face::Regular, 16.0, text, room);
            let ink = if empty { palette::muted() } else { palette::text() };
            p.text_line(Face::Regular, 16.0, TAP, fx + 14.0, y, ink, &label);
            if self.mod_search_focused {
                let caret = if empty { 0.0 } else { p.measure(Face::Regular, 16.0, &label) };
                p.rounded(fx + 14.0 + caret, y + 11.0, 1.0, 22.0, 0.0, palette::text());
            }
        }
        hits.extend([back, field]);
        if clear {
            hits.push(HitRect { id: ButtonId::ClearPhoneSearch, x: fx + fw - TAP, y, w: TAP, h: TAP });
        }
        TAP + 8.0
    }

    fn draw_focused_browse_recents(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, profiles: &[Profile],
        (x, y, w, room): (f32, f32, f32, f32),
    ) {
        let row_top = y + 42.7;
        let height = (room - 42.7).max(0.0);
        let selected = self.backend.selected_profile();
        let ordered = profiles.iter().enumerate().filter(|(_, p)| p.id == selected)
            .chain(profiles.iter().enumerate().filter(|(_, p)| p.id != selected)).take(6);
        const ROW: f32 = 64.35;
        let limit = (profiles.len().min(6) as f32 * ROW - height).max(0.0);
        self.feed_limit.set(limit);
        if let Some(p) = ui.paint() {
            p.text_line(Face::SemiBold, 20.0, 32.0, x, y + 6.0, palette::text(), tr("Recents"));
        }
        if height == 0.0 { return; }
        let first = ui.paint().map(|p| p.batch.vertices.len());
        let before = hits.len();
        for (slot, (i, profile)) in ordered.enumerate() {
            let ry = row_top + slot as f32 * ROW - self.feed_scroll.get().min(limit);
            if ry + ROW <= row_top || ry >= row_top + height { continue; }
            if let Some(p) = ui.paint() {
                self.draw_cover(p, &profile.id, x, ry + 8.0, 48.0);
                let title = truncate_to_fit(p, Face::Regular, 16.0, &profile.name, (w - 67.0).max(1.0));
                p.text_line(Face::Regular, 16.0, 24.0, x + 60.0, ry + 10.6, palette::text(), &title);
                p.text_line(Face::Regular, 13.0, 20.0, x + 60.0, ry + 33.0, palette::muted(), tr("Profiles"));
            }
            hits.push(HitRect { id: ButtonId::SelectProfile(i), x, y: ry, w, h: ROW });
        }
        widgets::clip_list(ui, hits, first, before, x, row_top, w, height);
    }

    fn draw_browse(&self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, a: &Page<'_>) {
        if self.desktop {
            self.draw_desktop_browse(ui, hits, a);
            return;
        }
        let focused = self.focused_phone_browse(ui.ro().w - self.safe.left - self.safe.right);
        let portrait = !focused && self.android_search_portrait(ui.ro().w, ui.ro().h);
        let w = a.w.min(920.0);
        let x = a.x + (a.w - w) * 0.5;
        let y = a.y + if portrait {
            phone_dock::PORTRAIT_SEARCH_FIELD_GAP
        } else { 0.0 };
        let room = a.h - (y - a.y);
        self.mod_lists.set(None);
        // Phones keep the field inside the page.
        let landscape = shell::launch_width(
            ui.ro().w - self.safe.left - self.safe.right, ui.ro().h - self.safe.top - self.safe.bottom, false,
        ) > 0.0;
        // The search page's sizes: a strip behind the bar and its filters, 74 dp rows.
        let searching = focused && !self.browse_query().trim().is_empty();
        let input_h = if focused {
            if let Some(p) = ui.paint() {
                let end = y + if searching { 95.0 } else { 46.5 };
                p.rounded(0.0, 0.0, p.w, end, 0.0, color::hex(0x1f1f1f, 255));
            }
            self.draw_focused_browse_bar(ui, hits, x, y, w) - if searching { 5.3 } else { 0.0 }
        } else if landscape {
            0.0
        } else {
            let roomy = ui.ro().h >= 460.0 && ui.ro().h > ui.ro().w;
            self.draw_browse_input(ui, hits, x, y, w, roomy) + 8.0
        };
        let query = self.browse_query().trim().to_lowercase();
        if !query.is_empty() {
            let source = self.backend.mod_search();
            let filter_h = self.phone_search_filters(ui, hits, x, y + input_h, w, room - input_h);
            let results = self.phone_search_results(a.profiles, &source, &query);
            let top = y + input_h + filter_h;
            let height = (room - input_h - filter_h).max(0.0);
            let row = if focused { 73.6 } else { 54.0 };
            let pitch = row + if focused { 0.0 } else { 2.0 };
            let art = if focused { 48.0 } else { 42.0 };
            let art_x = if focused { 0.0 } else { 4.0 };
            let label_x = if focused { 60.0 } else { 58.0 };
            let title_size = if focused { 16.0 } else { 15.0 };
            let title_face = if focused { Face::Regular } else { Face::SemiBold };
            let meta_size = if focused { 13.0 } else { 12.0 };
            // Each row says what it is, so the search page needs no headings.
            let heading_h = if focused { 0.0 } else { 28.0 };
            let groups = results.iter().map(|result| PhoneSearchGroup::of(result.2))
                .collect::<Vec<_>>();
            let group_count = usize::from(!groups.is_empty())
                + groups.windows(2).filter(|pair| pair[0] != pair[1]).count();
            let limit = (results.len() as f32 * pitch + heading_h * group_count as f32 - height).max(0.0);
            self.feed_limit.set(limit);
            let first = ui.paint().map(|p| p.batch.vertices.len());
            let before = hits.len();
            if results.is_empty()
                && let Some(p) = ui.paint()
            {
                let msg = truncate_to_fit(
                    p,
                    Face::Regular,
                    13.0,
                    tr("No matches found"),
                    w,
                );
                p.text_line(Face::Regular, 13.0, 44.0, x, top, palette::muted(), &msg);
            }
            let mut next_y = top - self.feed_scroll.get().min(limit);
            let mut group = None;
            for (title, kind, id) in results {
                let current = PhoneSearchGroup::of(id);
                if heading_h > 0.0 && group != Some(current) {
                    group = Some(current);
                    if next_y + heading_h > top && next_y < top + height
                        && let Some(p) = ui.paint()
                    {
                        let title = truncate_to_fit(p, Face::SemiBold, 16.0, current.label(), w);
                        p.text_line(Face::SemiBold, 16.0, heading_h, x, next_y, palette::text(), &title);
                    }
                    next_y += heading_h;
                }
                let ry = next_y;
                next_y += pitch;
                if ry + row < top || ry > top + height {
                    continue;
                }
                let hit = HitRect {
                    id,
                    x,
                    y: ry,
                    w,
                    h: row,
                };
                if let Some(p) = ui.paint() {
                    if hit.contains(p.cursor) {
                        p.rounded(x, ry, w, row, 6.0, palette::surface_hover());
                    }
                    let art_y = ry + (row - art) * 0.5;
                    if let ButtonId::SelectProfile(index) = id {
                        self.draw_cover(p, &a.profiles[index].id, x + art_x, art_y, art);
                    } else {
                        pack_catalog::draw_catalogue_tile(p, (x + art_x, art_y, art), title,
                            self.catalogue_result_art(id, &source), false,
                            ui_theme::standard_cover_radius(art), art * 0.15);
                    }
                    let label = truncate_to_fit(p, title_face, title_size, title, w - label_x - 10.0);
                    p.text_line(
                        title_face,
                        title_size,
                        22.0,
                        x + label_x,
                        art_y + if focused { 2.9 } else { -1.0 },
                        palette::text(),
                        &label,
                    );
                    let detail = if let ButtonId::SelectProfile(index) = id {
                        let profile = &a.profiles[index];
                        let info = if self.backend.profile_kind(&profile.id).is_vanilla() {
                            tr("Vanilla").to_owned()
                        } else {
                            widgets::count_label(profile.mods, tr("mod"), tr("mods"))
                        };
                        format!("{kind} · {info}")
                    } else {
                        kind.to_owned()
                    };
                    let meta = truncate_to_fit(p, Face::Regular, meta_size, &detail, w - label_x - 10.0);
                    p.text_line(
                        Face::Regular,
                        meta_size,
                        18.0,
                        x + label_x,
                        art_y + if focused { 27.3 } else { 21.0 },
                        palette::muted(),
                        &meta,
                    );
                }
                hits.push(hit);
            }
            widgets::clip_list(ui, hits, first, before, x, top, w, height);
            return;
        }
        if focused {
            self.draw_focused_browse_recents(ui, hits, a.profiles, (x, y + input_h, w, room - input_h));
            return;
        }
        self.feed_limit.set(0.0);
        let cols = if landscape || w >= 490.0 { 3 } else { 2 };
        let rows = 6 / cols;
        // In portrait, go straight from the field to the six actions. The field
        // already reserves 8dp, leaving another 10dp before the first tile.
        let gap = if portrait { 16.0 } else { 10.0 };
        let header = if !portrait && room >= rows as f32 * 54.0 + input_h + 28.0 {
            36.0
        } else {
            0.0
        };
        if header > 0.0
            && let Some(p) = ui.paint()
        {
            p.text_line(
                Face::SemiBold,
                20.0,
                header,
                x,
                y + input_h,
                palette::text(),
                tr("Browse all"),
            );
        }
        let cw = (w + gap) / cols as f32 - gap;
        let grid_top = input_h + if portrait { 10.0 } else { 2.0 + header };
        let max_h = if portrait { 68.0 } else { 94.0 };
        let ch = ((room - grid_top + gap) / rows as f32 - gap).min(max_h);
        if ch < 44.0 {
            return;
        }
        for (i, (label, id, tint)) in [
            (
                tr("Resource packs"),
                ButtonId::Discover(ProfileContent::Packs),
                0x7a2968,
            ),
            (
                tr("Shaders"),
                ButtonId::Discover(ProfileContent::Shaders),
                0xb54925,
            ),
            (
                tr("Mods"),
                ButtonId::Discover(ProfileContent::Mods),
                0x176b45,
            ),
            (tr("Profiles"), ButtonId::OpenMods, 0x244b8f),
            (tr("Skins & Capes"), ButtonId::OpenSkins, 0x8c284a),
            (tr("Import files"), ButtonId::BrowseFiles, 0x47387a),
        ]
        .into_iter()
        .enumerate()
        {
            let tx = x + (i % cols) as f32 * (cw + gap);
            let ty = y + grid_top + (i / cols) as f32 * (ch + gap);
            let hit = HitRect {
                id,
                x: tx,
                y: ty,
                w: cw,
                h: ch,
            };
            if let Some(p) = ui.paint() {
                let radius = if portrait { 6.0 } else { 8.0 };
                p.rounded(tx, ty, cw, ch, radius, color::hex(tint, 255));
                if hit.contains(p.cursor) {
                    p.border(tx, ty, cw, ch, radius, palette::text());
                }
                let (art, size, pad, line_h, room) = if portrait && ch >= 64.0 {
                    // Reserve the rotated cover's leftmost extent, even on narrow phones.
                    let art = (ch * 0.8).min(cw * 0.33);
                    (art, 16.0, 9.0, 22.0, (cw - 9.0 - art * 1.15).min(108.0))
                } else {
                    let size = if ch < 86.0 { 14.0 } else { 16.0 };
                    let pad = if ch < 86.0 { 8.0 } else { 12.0 };
                    let room = (cw - 2.0 * pad).min(108.0);
                    ((ch * 0.57).min(60.0), size, pad, 18.0, room)
                };
                let lines = widgets::wrap_lines(p, Face::SemiBold, size, label, room);
                if ch >= 64.0 {
                    let ax = tx + cw - art + 4.0;
                    let ay = ty + ch - art + 4.0;
                    let first = p.batch.vertices.len();
                    if i == 4 {
                        let name = a.account.as_ref().map_or(tr("Player"), account_short);
                        let head = a.account.as_ref().and_then(|a| self.backend.player_head(a));
                        widgets::draw_player_head(p, ax, ay, art, head.as_ref(), name);
                    } else {
                        p.profile_cover(artwork::cover([1, 3, 0, 2, 4, 5][i]), ax, ay, art, false);
                    }
                    let last = p.batch.vertices.len();
                    motion::shape_range(p, first..last, 1.0, 0.0, 0.0, 1.0, ax + art * 0.5, ay + art * 0.5, 0.35);
                    let k = p.density / p.batch.scale;
                    p.batch.clip_since(first, tx * k, ty * k, (tx + cw) * k, (ty + ch) * k);
                }
                for (line, text) in lines.iter().take(2).enumerate() {
                    let size = if portrait { p.fit(Face::SemiBold, size, text, room) } else { size };
                    p.text_line(Face::SemiBold, size, line_h, tx + pad, ty + pad + line_h * line as f32, palette::text(), text);
                }
            }
            hits.push(hit);
        }
    }

    fn draw_page(
        &self,
        route: Route,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        a: &Page<'_>,
        home_paint_bottom: Option<f32>,
    ) {
        match route {
            Route::Home => self.draw_home(
                ui,
                hits,
                a.x,
                a.y,
                a.w,
                a.h,
                home_paint_bottom,
                a.setup,
                a.profiles,
                a.col_success,
                a.col_danger,
            ),
            Route::AccountSwitcher => self.draw_account_switcher(
                ui,
                hits,
                a.x,
                a.y,
                a.w,
                a.h,
                a.accounts,
                a.active,
                a.col_success,
            ),
            // Use the presentation of the page being drawn, even for its fade-out.
            Route::Mods => match self.mods_presentation() {
                ModsPresentation::Search => self.draw_browse(ui, hits, a),
                ModsPresentation::Profiles => {
                    self.draw_profiles_page(ui, hits, a.x, a.y, a.w, a.h, a.profiles);
                }
                #[cfg(not(target_os = "android"))]
                ModsPresentation::LegacyCatalogue => self.draw_mods_view(
                    ui,
                    hits,
                    a.x,
                    a.y,
                    a.w,
                    a.h,
                    a.profiles,
                    a.col_success,
                    a.col_danger,
                ),
            },
            Route::Skins if self.desktop && self.library.profile_overview => {
                self.draw_desktop_player(ui, hits, a);
            }
            Route::Skins if self.desktop => self.draw_desktop_skins(ui, hits, a),
            Route::Skins if matches!(a.account, Some(Account::Microsoft { .. } | Account::Offline { .. })) =>
            {
                self.draw_phone_skins(ui, hits, a);
            }
            Route::Skins => self.draw_skins_view(
                ui,
                hits,
                a.x,
                a.y,
                a.w,
                a.h,
                a.account,
                a.col_success,
                a.col_danger,
            ),
            Route::Settings if self.phone_settings.landing() => {
                self.draw_phone_settings_landing(ui, hits, (a.x, a.y, a.w, a.h), a.col_danger);
            }
            Route::Settings if self.phone_settings.portrait.get() && self.phone_settings.account_page.is_some() => {
                self.draw_phone_account_details(ui, hits, (a.x, a.y, a.w, a.h));
            }
            Route::Settings if self.phone_settings.portrait.get() && self.phone_settings.section => {
                self.draw_phone_settings_section(
                    ui, hits, (a.x, a.y, a.w, a.h), a.setup, a.col_success, a.col_danger,
                );
            }
            Route::Settings => self.draw_settings_view(
                ui,
                hits,
                a.x,
                a.y,
                a.w,
                a.h,
                false,
                a.setup,
                a.col_success,
                a.col_danger,
            ),
        }
    }

    /// Before sign-in: the logo and name, the version and Settings. The background spans the
    /// screen from its top; the rest stays in the safe area (`x0..x1`, from `y0`).
    #[allow(clippy::too_many_arguments)]
    fn draw_onboarding_top_bar(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        ui_w: f32,
        x0: f32,
        x1: f32,
        y0: f32,
        pad: f32,
        top_h: f32,
    ) {
        let (left, right) = (x0 + pad, x1 - pad);
        let tight_top = top_h < 40.0;
        let btn_h = (top_h - if tight_top { 6.0 } else { 10.0 }).clamp(26.0, 42.0);
        let btn_y = y0 + ((top_h - btn_h) * 0.5).round();
        let settings_label = tr("Settings");
        let settings_w = (ui
            .ro()
            .measure(Face::Medium, ui_theme::body(), settings_label)
            + 24.0)
            .max(86.0)
            .min((right - left) * 0.45);
        if let Some(p) = ui.paint() {
            p.rounded(0.0, 0.0, ui_w, y0 + top_h, 0.0, palette::rail());
            p.rounded(
                0.0,
                y0 + top_h - 1.0,
                ui_w,
                1.0,
                0.0,
                palette::border_subtle(),
            );
            let badge_sz = (top_h - if tight_top { 8.0 } else { 14.0 }).clamp(24.0, 36.0);
            draw_north_star_badge(p, left, y0 + ((top_h - badge_sz) * 0.5).round(), badge_sz);
            let title_sz = if tight_top { 15.5 } else { 18.5 };
            let title_x = left + badge_sz + 10.0;
            let title = tr("Meridian Launcher");
            let room = (right - settings_w - 12.0 - title_x).max(0.0);
            let game = self.backend.profile_game(&self.backend.selected_profile());
            let ver = format!("Minecraft {game}   v{}", crate::launcher_backend::VERSION);
            let vw = p.measure(Face::Regular, ui_theme::small(), &ver);
            if p.measure(Face::SemiBold, title_sz, title) + 14.0 + vw <= room {
                p.text_line(
                    Face::Regular,
                    ui_theme::small(),
                    top_h,
                    right - settings_w - 12.0 - vw,
                    y0,
                    palette::muted(),
                    &ver,
                );
            }
            let title = truncate_to_fit(p, Face::SemiBold, title_sz, title, room);
            p.text_line(
                Face::SemiBold,
                title_sz,
                top_h,
                title_x,
                y0,
                palette::text(),
                &title,
            );
        }
        draw_button(
            ui,
            hits,
            ButtonId::OpenSettings,
            right - settings_w,
            btn_y,
            settings_w,
            btn_h,
            if self.route == Route::Settings {
                Tone::Banner
            } else {
                Tone::Ghost
            },
            settings_label,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_navigation(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        nav_x: f32,
        nav_y: f32,
        item_w: f32,
        nav_h: f32,
        gap: f32,
        portrait_icons: bool,
    ) {
        // Shared four-destination dock. Settings is always accessible in the header.
        let page = if self.profile_detail && self.route == Route::Home {
            Route::Mods
        } else {
            self.route
        };
        let nav_items = [
            (
                ButtonId::GoHome,
                RailIcon::Home,
                tr("Home"),
                page == Route::Home,
            ),
            (
                ButtonId::SearchLibrary,
                RailIcon::Search,
                tr("Search"),
                page == Route::Mods
                    && (self.browsing || self.mod_search_focused)
                    && self.route == Route::Mods,
            ),
            (
                ButtonId::OpenMods,
                RailIcon::Mods,
                tr("Profiles"),
                page == Route::Mods
                    && (self.route == Route::Home || !self.browsing && !self.mod_search_focused),
            ),
            (
                ButtonId::OpenSkins,
                RailIcon::Skins,
                tr("Skins"),
                page == Route::Skins,
            ),
        ];
        for (i, (id, icon, label, active)) in nav_items.into_iter().enumerate() {
            let x = nav_x + i as f32 * (item_w + gap);
            draw_nav_item(ui, hits, id, x, nav_y, item_w, nav_h, active, icon, label, portrait_icons);
        }
    }

    /// The account: its head, name and provider, and a chevron that turns `turn` (0 to 1) as the
    /// account list opens. The account stays in the header or the landscape launch pane.
    #[allow(clippy::too_many_arguments)]
    fn draw_account_button(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        account: &Option<Account>,
        turn: f32,
    ) {
        self.draw_account_button_with_optics(ui, hits, x, y, w, h, account, turn, None);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_account_button_with_optics(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        account: &Option<Account>,
        turn: f32,
        avatar_optics: Option<(f32, f32, f32)>,
    ) {
        let acct_hit = HitRect {
            id: if self.desktop {
                ButtonId::Desktop(DesktopCommand::Account)
            } else if self.route != Route::AccountSwitcher
                && self.phone_account_portrait(ui.ro().w, ui.ro().h)
            {
                ButtonId::OpenPhoneAccountDrawer
            } else {
                ButtonId::OpenAccountSwitcher
            },
            x,
            y,
            w,
            h,
        };
        let (acct_name, acct_sub) = match account {
            Some(a) => (account_short(a), account_provider_tag(a)),
            None => (tr("Account"), tr("Not signed in")),
        };
        if let Some(p) = ui.paint() {
            let active = self.page_shown() == Route::AccountSwitcher || matches!(self.library.menu, Some(DesktopMenu::Account));
            let hovered = acct_hit.contains(p.cursor);
            if self.desktop {
                p.rounded(
                    x,
                    y,
                    w,
                    h,
                    h * 0.5,
                    if active || hovered {
                        palette::pill()
                    } else {
                        palette::raised()
                    },
                );
                let head = account.as_ref().and_then(|a| self.backend.player_head(a));
                widgets::draw_avatar(p, x + (w - 32.0) * 0.5, y + (h - 32.0) * 0.5, 32.0, head.as_ref(), acct_name);
                hits.push(acct_hit);
                return;
            }
            if active || hovered {
                p.rounded(
                    x,
                    y,
                    w,
                    h,
                    10.0,
                    if active {
                        color::with_alpha(palette::accent(), 0.16)
                    } else {
                        palette::surface()
                    },
                );
                if active {
                    p.border(
                        x,
                        y,
                        w,
                        h,
                        10.0,
                        color::with_alpha(palette::accent_star(), 0.65),
                    );
                }
            }

            let head_sz = (h - 8.0).clamp(28.0, 38.0);
            let head_y = y + ((h - head_sz) * 0.5).round();
            let head = account.as_ref().and_then(|a| {
                // Keep normal provider refresh; a local-only backend can supply its worn head.
                let head = self.backend.player_head(a);
                if head.is_none() && acct_hit.id == ButtonId::OpenPhoneAccountDrawer {
                    self.backend.cached_player_head(a)
                } else {
                    head
                }
            });
            let (avatar_x, avatar_y, avatar_side) = avatar_optics.unwrap_or((
                x + if w <= 46.0 { (w - head_sz) * 0.5 } else { 6.0 },
                head_y, head_sz,
            ));
            widgets::draw_avatar(p, avatar_x, avatar_y, avatar_side, head.as_ref(), acct_name);

            if w < head_sz + 64.0 {
                hits.push(acct_hit);
                return;
            }
            let tx = x + head_sz + 14.0;
            let max_tw = (w - head_sz - 24.0).max(40.0);
            let fit_n = truncate_to_fit(p, Face::SemiBold, 13.5, acct_name, max_tw - 14.0);
            let nw = p.measure(Face::SemiBold, 13.5, &fit_n);
            let name_y = y + if h < 42.0 {
                3.0
            } else if h < 46.0 {
                5.0
            } else {
                7.0
            };
            let name_h = if h < 42.0 { 16.0 } else { 18.0 };
            p.text_line(
                Face::SemiBold,
                13.5,
                name_h,
                tx,
                name_y,
                palette::text(),
                &fit_n,
            );
            let (acx, acy) = (tx + nw + 8.0, name_y + name_h * 0.5);
            let chev_start = p.batch.vertices.len();
            draw_icon_chevron(p, acx, acy, 6.0, palette::muted(), false);
            let chev_end = p.batch.vertices.len();
            motion::shape_range(
                p,
                chev_start..chev_end,
                1.0,
                0.0,
                0.0,
                1.0,
                acx,
                acy,
                std::f32::consts::PI * turn,
            );

            let fit_sub = truncate_to_fit(p, Face::Regular, 10.5, acct_sub, max_tw);
            p.text_line(
                Face::Regular,
                10.5,
                14.0,
                tx,
                name_y + name_h,
                palette::muted(),
                &fit_sub,
            );
        }
        hits.push(acct_hit);
    }

    /// The selected profile's pill: its state dot, name, stats (`stats`) and a chevron that turns
    /// `turn` as the profile list opens. Tapping it opens the list.
    #[allow(clippy::too_many_arguments)]
    fn draw_profile_pill(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        setup: &Setup,
        profiles: &[Profile],
        stats: bool,
        turn: f32,
        col_success: u32,
        col_danger: u32,
    ) {
        let selected_id = self.backend.selected_profile();
        let selected = profiles
            .iter()
            .find(|p| p.id == selected_id)
            .or_else(|| profiles.first());
        let sel_name = selected.map_or(tr("Vanilla"), |p| p.name.as_str());
        let sel_state = selected.map_or(ProfileState::Available, |p| {
            effective_profile_state(p, setup)
        });
        let prof_hit = HitRect {
            id: ButtonId::ToggleProfilePicker,
            x,
            y,
            w,
            h,
        };
        if let Some(p) = ui.paint() {
            let open = self.profile_popup_open;
            let hovered = prof_hit.contains(p.cursor);
            let fill = if open {
                color::with_alpha(palette::accent(), 0.16)
            } else if hovered {
                palette::surface_hover()
            } else {
                palette::surface()
            };
            let bdr = if open || hovered {
                color::with_alpha(palette::accent_star(), 0.75)
            } else {
                palette::border()
            };
            p.rounded(x, y, w, h, 11.0, fill);
            p.border(x, y, w, h, 11.0, bdr);
            let show_art = w >= 144.0 && (stats || self.desktop);
            let art = (h - 10.0).min(36.0);
            if show_art {
                self.draw_cover(p, &selected_id, x + 5.0, y + (h - art) * 0.5, art);
            }

            let summary = match (&sel_state, selected) {
                (ProfileState::Installing(prog), _) => {
                    let pct = (stage_fraction(prog) * 100.0).round() as u32;
                    trf("Installing {pct}%", &[("pct", &pct.to_string())])
                }
                (_, Some(prof)) => profile_stats_line(prof),
                _ => "...".to_owned(),
            };

            let tx = x + if show_art { art + 14.0 } else { 12.0 };
            let chev_x = x + w - 18.0;
            let max_tw = (chev_x - 10.0 - tx).max(0.0);
            let name_room = if stats && max_tw >= 160.0 {
                max_tw * 0.55
            } else {
                max_tw
            };
            let name_fit = truncate_to_fit(p, Face::SemiBold, 13.5, sel_name, name_room);
            let nw = p.measure(Face::SemiBold, 13.5, &name_fit);
            p.text_line(Face::SemiBold, 13.5, h, tx, y, palette::text(), &name_fit);
            let rem_w = max_tw - nw;
            if stats && rem_w > 46.0 {
                let sub = format!("   {summary}");
                let fit_s = truncate_to_fit(p, Face::Regular, ui_theme::small(), &sub, rem_w);
                p.text_line(
                    Face::Regular,
                    ui_theme::small(),
                    h,
                    tx + nw,
                    y,
                    match sel_state {
                        ProfileState::Failed(_) => col_danger,
                        ProfileState::Installing(_) => col_success,
                        _ => palette::muted(),
                    },
                    &fit_s,
                );
            }
            let (pcx, pcy) = (chev_x, y + h * 0.5);
            let chev_start = p.batch.vertices.len();
            draw_icon_chevron(p, pcx, pcy, 7.0, palette::muted(), false);
            let chev_end = p.batch.vertices.len();
            motion::shape_range(
                p,
                chev_start..chev_end,
                1.0,
                0.0,
                0.0,
                1.0,
                pcx,
                pcy,
                std::f32::consts::PI * turn,
            );
        }
        hits.push(prof_hit);
    }

    /// True once when a PC's Play that had to install something can go on: its profile is still the
    /// open one and has everything now.
    pub fn take_play_when_ready(&mut self) -> bool {
        let Some((wanted, more)) = self.play_when_ready.take() else { return false };
        if wanted != self.backend.selected_profile() {
            return false;
        }
        let setup = self.backend.setup();
        let profiles = self.backend.profiles();
        let profile = profiles.iter().find(|p| p.id == wanted);
        // The profile's own state ends a moment after the setup.
        if matches!(setup, Setup::Running(_)) || profile.is_some_and(|p| matches!(p.state, ProfileState::Installing(_))) {
            self.play_when_ready = Some((wanted, more));
            return false;
        }
        match self.launch_control(&setup, profile) {
            Some(ButtonId::PlaySelected) => return true,
            Some(install) if more => {
                self.handle_button(install);
                self.play_when_ready = Some((wanted, false));
            }
            _ => {}
        }
        false
    }

    /// Whose log the page shows. Every game writes the same file, so on a PC, where the page opens
    /// from everywhere, it is the last one played.
    fn log_profile(&self) -> String {
        let last = self.playing.as_ref().or(self.library.recent.first()).filter(|_| self.desktop);
        last.cloned().unwrap_or_else(|| self.backend.selected_profile())
    }

    /// What a pressed Play still waits for before the game starts.
    fn play_waits_for(&self) -> Option<&'static str> {
        let files = tr("Finishing game files…");
        if self.running_since.is_some() {
            Some(tr("Now playing"))
        } else if matches!(self.play_appearance_sync(), AppearanceSync::Syncing) {
            Some(tr("Syncing appearance…"))
        } else if self.compiling_mods {
            Some(tr("Compiling mods…"))
        } else {
            (self.status_note.as_deref() == Some(files)).then_some(files)
        }
    }

    /// Makes a profile the active one and stays on this page, with what is typed there. The page
    /// of the profile itself turns to the new one's.
    fn select_in_place(&mut self, i: usize) {
        let Some(id) = self.backend.profiles().get(i).map(|p| p.id.clone()) else { return };
        if id == self.backend.selected_profile() {
            return;
        }
        if self.route == Route::Home && !self.desktop_feed {
            self.handle_button(ButtonId::SelectProfile(i));
            return;
        }
        self.status_note = self.backend.select_profile(&id).err();
        self.mods_error = None;
        self.mods_list_page = 0;
        self.mods_profile_id = Some(self.backend.selected_profile());
        self.refresh_pack_view();
    }

    /// Use one Play affordance. Missing files enter preparation before gameplay.
    fn launch_control(&self, setup: &Setup, profile: Option<&Profile>) -> Option<ButtonId> {
        if self.play_with_last_appearance || self.compiling_mods
            || matches!(self.play_appearance_sync(), AppearanceSync::Syncing)
        {
            return None;
        }
        let setup = self.backend.launch_setup(setup);
        let android = self.android_add_sheet_enabled();
        match setup {
            Setup::Needed => Some(ButtonId::InstallSelected),
            Setup::Failed { .. } if android => Some(ButtonId::InstallSelected),
            Setup::Ready => match effective_profile_state(profile?, setup) {
                ProfileState::Available => Some(ButtonId::InstallSelected),
                ProfileState::Failed(_) if android => Some(ButtonId::InstallSelected),
                ProfileState::Installed => Some(ButtonId::PlaySelected),
                _ => None,
            },
            _ => None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_play_action(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        account: &Option<Account>,
        setup: &Setup,
        profiles: &[Profile],
        portrait_detail: bool,
    ) {
        let selected_id = self.backend.selected_profile();
        let selected = profiles
            .iter()
            .find(|p| p.id == selected_id)
            .or_else(|| profiles.first());
        let setup = self.backend.launch_setup(setup);
        let sel_id = selected.map_or(VANILLA, |p| p.id.as_str());
        let sel_state = selected.map_or(ProfileState::Available, |p| {
            effective_profile_state(p, setup)
        });
        // On a PC the bar at the bottom says what Play waits for; the button is only dim.
        if self.desktop && !self.play_with_last_appearance && self.play_waits_for().is_some() {
            draw_play_button(ui, &mut Vec::new(), ButtonId::PlaySelected, x, y, w, h, tr("Play"), true, false);
            if let Some(p) = ui.paint() {
                p.rounded(x, y, w, h, h * 0.5, color::with_alpha(palette::bg_outer(), 0.6));
            }
            return;
        }
        // The phone page's round button only has room for an icon: dim while Play has to wait.
        if portrait_detail {
            let id = if account.is_none() { Some(ButtonId::OpenAccountSwitcher) }
                else if self.play_with_last_appearance { Some(ButtonId::PlaySelected) }
                else { self.launch_control(setup, selected) };
            if let Some(id) = id {
                draw_play_button(ui, hits, id, x, y, w, h, tr("Play"), true, true);
            } else if let Some(p) = ui.paint() {
                p.rounded(x, y, w, h, h * 0.5, color::with_alpha(palette::accent(), 0.4));
                widgets::draw_icon_play(p, x + w * widgets::PHONE_DETAIL_PLAY_ANCHOR_X, y + h * 0.5, h * 0.36, palette::bg_outer());
            }
            return;
        }
        let base_ready = matches!(setup, Setup::Ready);
        let syncing = matches!(self.play_appearance_sync(), AppearanceSync::Syncing);
        let play_label = if self.play_with_last_appearance {
            tr("Play anyway")
        } else {
            tr("Play")
        };
        if self.compiling_mods || syncing {
            draw_button(
                ui,
                hits,
                ButtonId::PlaySelected,
                x,
                y,
                w,
                h,
                Tone::Banner,
                if syncing {
                    tr("Syncing appearance…")
                } else {
                    tr("Compiling mods…")
                },
            );
        } else if account.is_none() {
            draw_play_button(
                ui,
                hits,
                ButtonId::OpenAccountSwitcher,
                x,
                y,
                w,
                h,
                tr("Pick Account"),
                false,
                false,
            );
        } else if sel_id == VANILLA || !base_ready {
            match setup {
                Setup::Needed => draw_play_button(
                    ui,
                    hits,
                    ButtonId::InstallSelected,
                    x,
                    y,
                    w,
                    h,
                    tr("Play"),
                    true,
                    false,
                ),
                Setup::Running(prog) => {
                    let pct = (stage_fraction(prog) * 100.0).round() as u32;
                    draw_button(
                        ui,
                        hits,
                        ButtonId::ViewInstallScreen,
                        x,
                        y,
                        w,
                        h,
                        Tone::Banner,
                        &trf(
                            "{stage} {pct}%",
                            &[("stage", stage_name(prog.stage)), ("pct", &pct.to_string())],
                        ),
                    );
                }
                Setup::Failed { .. } => draw_button(
                    ui,
                    hits,
                    ButtonId::InstallSelected,
                    x,
                    y,
                    w,
                    h,
                    Tone::Danger,
                    tr("Retry Install"),
                ),
                Setup::Ready => draw_play_button(
                    ui,
                    hits,
                    ButtonId::PlaySelected,
                    x,
                    y,
                    w,
                    h,
                    play_label,
                    true,
                    false,
                ),
            }
        } else {
            match sel_state {
                ProfileState::Available => draw_play_button(
                    ui,
                    hits,
                    ButtonId::InstallSelected,
                    x,
                    y,
                    w,
                    h,
                    tr("Play"),
                    true,
                    false,
                ),
                ProfileState::Installing(ref prog) => {
                    let frac = stage_fraction(prog);
                    let pct = (frac * 100.0).round() as u32;
                    if let Some(p) = ui.paint() {
                        p.rounded(x, y, w, h, 11.0, palette::surface());
                        p.border(x, y, w, h, 11.0, palette::accent_star());
                        if frac > 0.0 {
                            p.rounded(
                                x + 3.0,
                                y + 3.0,
                                ((w - 6.0) * frac).max(12.0),
                                h - 6.0,
                                8.0,
                                color::with_alpha(palette::accent_fill(), 0.78),
                            );
                        }
                        let txt = trf("Installing {pct}%...", &[("pct", &pct.to_string())]);
                        let room = (w - 16.0).max(16.0);
                        let sz = p.fit(Face::SemiBold, 14.0, &txt, room);
                        let fit = truncate_to_fit(p, Face::SemiBold, sz, &txt, room);
                        let tw = p.measure(Face::SemiBold, sz, &fit);
                        p.text_line(
                            Face::SemiBold,
                            sz,
                            h,
                            x + ((w - tw) * 0.5).round(),
                            y,
                            palette::text(),
                            &fit,
                        );
                    }
                }
                ProfileState::Failed(_) => draw_button(
                    ui,
                    hits,
                    ButtonId::InstallSelected,
                    x,
                    y,
                    w,
                    h,
                    Tone::Danger,
                    tr("Retry Install"),
                ),
                ProfileState::Installed => draw_play_button(
                    ui,
                    hits,
                    ButtonId::PlaySelected,
                    x,
                    y,
                    w,
                    h,
                    play_label,
                    true,
                    false,
                ),
            }
        }
    }
}

fn turn_page(page: &mut usize, total: usize, wrap_at_end: bool, next: bool) {
    let last = total.saturating_sub(1);
    let at = (*page).min(last);
    *page = match (wrap_at_end, next) {
        (_, false) => at.saturating_sub(1),
        (true, true) => (*page + 1) % total.max(1),
        (false, true) => (at + 1).min(last),
    };
}
