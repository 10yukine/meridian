//! Gives the Windows executables their icons (Horizon's, and Meridian's for `meridian`) and their stack, as horizon-client's
//! (`packaging/windows/exe.rs`).
#[path = "../../packaging/windows/exe.rs"]
mod windows_exe;

fn main() {
    // Each executable has its own icon: Horizon's for the game, Meridian's for the launcher.
    windows_exe::resources_of("horizon-client", true);
    windows_exe::resources_of("meridian", true);
}
