//! Reads and writes Horizon's per-profile game feature switches (`horizon-extras.txt`,
//! `horizon-graphics.txt`, `options.txt`) while preserving all unknown settings lines.
use crate::{GameOptions, PerfMode, RefreshRate, sources};
use std::{fs, path::Path};

const EXTRAS_FILE: &str = "horizon-extras.txt";
const GRAPHICS_FILE: &str = "horizon-graphics.txt";
const OPTIONS_FILE: &str = "options.txt";
const DEFAULT_LOD_DISTANCE: u32 = 64;

fn parse_kv(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                return None;
            }
            let (k, v) = trimmed.split_once(':')?;
            Some((k.trim().to_owned(), v.trim().to_owned()))
        })
        .collect()
}

fn find_val<'a>(entries: &'a [(String, String)], key: &str) -> Option<&'a str> {
    entries
        .iter()
        .rev()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

fn update_kv_file(
    path: &Path,
    updates: &[(&str, String)],
    create_header: Option<(&str, &str)>,
) -> Result<(), String> {
    // Only a missing file starts fresh: any other read error (a non-UTF-8 options.txt, say)
    // fails the save rather than rebuilding the file from these few keys.
    let existing = match fs::read_to_string(path) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let mut lines: Vec<String> = existing
        .as_deref()
        .map(|s| s.lines().map(ToOwned::to_owned).collect())
        .unwrap_or_default();
    if existing.is_none()
        && let Some((k, v)) = create_header
    {
        lines.push(format!("{k}:{v}"));
    }
    for (key, value) in updates {
        let formatted = format!("{key}:{value}");
        // The last copy, which is the one `find_val` (and the game) reads.
        if let Some(pos) = lines.iter().rposition(|line| {
            line.trim_start()
                .split_once(':')
                .is_some_and(|(k, _)| k.trim() == *key)
        }) {
            lines[pos] = formatted;
        } else {
            lines.push(formatted);
        }
    }
    let mut out = lines.join("\n");
    if !out.is_empty() {
        out.push('\n');
    }
    sources::write_file(path, out.as_bytes())
}

/// Reads `GameOptions` for `profile_home`. Missing files or keys fall back to defaults.
pub fn load(profile_home: &Path) -> GameOptions {
    load_inheriting(profile_home, profile_home)
}

/// [`load`] for a profile that may not have been played: a file it lacks reads as Vanilla's (in
/// `vanilla_home`), which it gets a copy of (`launch::inherit_settings`).
pub(crate) fn load_inheriting(profile_home: &Path, vanilla_home: &Path) -> GameOptions {
    let read = |file: &str| {
        let own = profile_home.join(file);
        let path = if own.exists() { own } else { vanilla_home.join(file) };
        fs::read_to_string(path).map(|s| parse_kv(&s)).unwrap_or_default()
    };
    let extras = read(EXTRAS_FILE);
    let graphics = read(GRAPHICS_FILE);
    let options = read(OPTIONS_FILE);

    let lod = find_val(&graphics, "lodDistance")
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(0);
    let battery = find_val(&graphics, "batteryMode") == Some("true");
    let max_fps = find_val(&options, "maxFps").and_then(|v| v.parse::<u32>().ok());
    let perf_mode = if battery {
        PerfMode::Battery60
    } else if max_fps.is_some_and(|fps| fps >= 200) {
        PerfMode::MaxFps
    } else {
        PerfMode::Balanced
    };
    let refresh_rate = find_val(&extras, "refreshRate")
        .and_then(|v| v.parse::<u16>().ok())
        .map_or(RefreshRate::System, RefreshRate::from_hz);

    GameOptions {
        dynamic_lights: find_val(&extras, "dynamicLights") == Some("true"),
        coords: find_val(&extras, "hudCoords") == Some("true"),
        sort: find_val(&extras, "sort") == Some("true"),
        far_terrain: lod > 0,
        auto_jump: find_val(&options, "autoJump") == Some("true"),
        pause_in_background: find_val(&options, "pauseOnLostFocus") != Some("false"),
        perf_mode,
        refresh_rate,
    }
}

/// Persists `GameOptions` to `horizon-extras.txt`, `horizon-graphics.txt`, and `options.txt`,
/// preserving all unrelated lines in each file.
pub fn save(profile_home: &Path, opts: GameOptions) -> Result<(), String> {
    let bool_str = |b: bool| if b { "true" } else { "false" }.to_owned();
    // A profile with no `maxFps` yet gets its preset's caps too.
    let has_cap = fs::read_to_string(profile_home.join(OPTIONS_FILE))
        .ok()
        .is_some_and(|s| find_val(&parse_kv(&s), "maxFps").is_some());
    let perf_changed = !has_cap || load(profile_home).perf_mode != opts.perf_mode;
    update_kv_file(
        &profile_home.join(EXTRAS_FILE),
        &[
            ("dynamicLights", bool_str(opts.dynamic_lights)),
            ("hudCoords", bool_str(opts.coords)),
            ("sort", bool_str(opts.sort)),
            ("refreshRate", opts.refresh_rate.hz().to_string()),
        ],
        None,
    )?;

    let graphics_path = profile_home.join(GRAPHICS_FILE);
    let existing_lod = fs::read_to_string(&graphics_path)
        .ok()
        .and_then(|s| {
            let kv = parse_kv(&s);
            find_val(&kv, "lodDistance").and_then(|v| v.parse::<u32>().ok())
        })
        .unwrap_or(0);
    let lod = if opts.far_terrain {
        if existing_lod > 0 {
            existing_lod
        } else {
            DEFAULT_LOD_DISTANCE
        }
    } else {
        0
    };
    // The preset's frame caps are written only when the preset changed: every other save
    // would clobber a `maxFps`/`targetFps` the player set themselves.
    let mut graphics_updates = vec![("lodDistance", lod.to_string())];
    let mut options_updates = vec![
        ("autoJump", bool_str(opts.auto_jump)),
        ("pauseOnLostFocus", bool_str(opts.pause_in_background)),
    ];
    if perf_changed {
        let (max_fps, battery_mode, target_fps) = match opts.perf_mode {
            PerfMode::Battery60 => (60, true, 60),
            PerfMode::Balanced => (90, false, 60),
            PerfMode::MaxFps => (260, false, 120),
        };
        graphics_updates.push(("batteryMode", bool_str(battery_mode)));
        graphics_updates.push(("targetFps", target_fps.to_string()));
        options_updates.push(("maxFps", max_fps.to_string()));
    }
    // options.txt first: the preset is read back from the graphics file, so if this write
    // fails a retry still sees the change and writes `maxFps`.
    update_kv_file(
        &profile_home.join(OPTIONS_FILE),
        &options_updates,
        Some(("version", "4892")),
    )?;
    update_kv_file(&graphics_path, &graphics_updates, None)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn scratch() -> PathBuf {
        let mut nonce = [0u8; 8];
        getrandom::fill(&mut nonce).unwrap();
        let dir = std::env::temp_dir().join(format!(
            "meridian-gsettings-{:016x}",
            u64::from_ne_bytes(nonce)
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn saves_and_loads_game_options_preserving_unknown_lines() {
        let dir = scratch();
        fs::write(dir.join(EXTRAS_FILE), "customExtra:42\ndynamicLights:false\n").unwrap();
        fs::write(dir.join(GRAPHICS_FILE), "vsync:true\nlodDistance:128\n").unwrap();
        fs::write(dir.join(OPTIONS_FILE), "fov:90.0\nautoJump:false\n").unwrap();

        let loaded = load(&dir);
        assert!(loaded.far_terrain);
        assert!(!loaded.dynamic_lights);
        assert!(loaded.pause_in_background);

        let updated = GameOptions {
            dynamic_lights: true,
            coords: true,
            sort: false,
            far_terrain: true,
            auto_jump: true,
            pause_in_background: false,
            perf_mode: PerfMode::MaxFps,
            refresh_rate: RefreshRate::Hz120,
        };
        save(&dir, updated).unwrap();
        assert_eq!(load(&dir), updated);

        // Unknown lines and non-zero lodDistance preserved
        let extras_text = fs::read_to_string(dir.join(EXTRAS_FILE)).unwrap();
        assert!(extras_text.contains("customExtra:42"));
        assert!(extras_text.contains("dynamicLights:true"));
        assert!(extras_text.contains("hudCoords:true"));
        assert!(extras_text.contains("refreshRate:120"));
        let graphics_text = fs::read_to_string(dir.join(GRAPHICS_FILE)).unwrap();
        assert!(graphics_text.contains("vsync:true"));
        assert!(graphics_text.contains("lodDistance:128"));
        assert!(graphics_text.contains("batteryMode:false"));
        let options_text = fs::read_to_string(dir.join(OPTIONS_FILE)).unwrap();
        assert!(options_text.contains("fov:90.0"));
        assert!(options_text.contains("autoJump:true"));
        assert!(options_text.contains("pauseOnLostFocus:false"));
        assert!(options_text.contains("maxFps:260"));

        // Turning far_terrain off sets 0, turning back on sets 64
        let mut off = updated;
        off.far_terrain = false;
        save(&dir, off).unwrap();
        assert!(!load(&dir).far_terrain);
        let mut on = off;
        on.far_terrain = true;
        save(&dir, on).unwrap();
        assert!(
            fs::read_to_string(dir.join(GRAPHICS_FILE))
                .unwrap()
                .contains("lodDistance:64")
        );

        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn keeps_the_players_frame_caps_unless_the_preset_changes_and_wont_rebuild_an_unreadable_file() {
        let dir = scratch();
        fs::write(dir.join(OPTIONS_FILE), "maxFps:144\nmaxFps:120\nautoJump:false\n").unwrap();
        fs::write(dir.join(GRAPHICS_FILE), "targetFps:75\n").unwrap();
        let mut opts = load(&dir);
        opts.auto_jump = true;
        save(&dir, opts).unwrap();
        let options_text = fs::read_to_string(dir.join(OPTIONS_FILE)).unwrap();
        assert!(options_text.contains("maxFps:144\nmaxFps:120\n"));
        assert!(options_text.contains("autoJump:true"));
        assert!(fs::read_to_string(dir.join(GRAPHICS_FILE)).unwrap().contains("targetFps:75"));

        // A preset change writes its caps over the last copy, the one that is read.
        opts.perf_mode = PerfMode::MaxFps;
        save(&dir, opts).unwrap();
        assert!(
            fs::read_to_string(dir.join(OPTIONS_FILE))
                .unwrap()
                .contains("maxFps:144\nmaxFps:260\n")
        );
        assert_eq!(load(&dir).perf_mode, PerfMode::MaxFps);

        // Not UTF-8: the save fails and the file is left as it was.
        let bytes = [b'k', b'e', b'y', b':', 0xff, 0xfe, b'\n'];
        fs::write(dir.join(OPTIONS_FILE), bytes).unwrap();
        assert!(save(&dir, opts).is_err());
        assert_eq!(fs::read(dir.join(OPTIONS_FILE)).unwrap(), bytes);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn creates_options_txt_with_version_when_missing() {
        let dir = scratch();
        save(
            &dir,
            GameOptions {
                auto_jump: true,
                ..Default::default()
            },
        )
        .unwrap();
        let options_text = fs::read_to_string(dir.join(OPTIONS_FILE)).unwrap();
        assert!(options_text.contains("version:4892"));
        assert!(options_text.contains("autoJump:true"));
        assert!(options_text.contains("pauseOnLostFocus:true"));
        assert!(load(&dir).pause_in_background);
        fs::remove_dir_all(dir).unwrap();
    }
}
