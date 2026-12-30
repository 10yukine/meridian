// Portions adapted from Starling v0.9.0 (5432370d5736, MIT),
// Copyright (c) 2026 Ludovic Marie and the Horizon contributors.
//! The settings a phone starts with: Horizon's own graphics preset for its RAM class, Dynamic
//! Resolution holding 60 fps, and shorter distances, set once on a fresh install and never over
//! a saved choice.
use crate::{
    graphics::{Preset, apply_preset},
    settings::Settings,
};

/// A phone's RAM, by `/proc/meminfo`'s `MemTotal` (the kernel's share, a little under the box's).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RamClass {
    /// 4 GiB or less.
    Low,
    /// Up to 6 GiB.
    Mid,
    High,
}

/// `MemTotal` of `/proc/meminfo` text, in MiB.
pub fn mem_total_mib(meminfo: &str) -> Option<u64> {
    let line = meminfo.lines().find_map(|l| l.strip_prefix("MemTotal:"))?;
    let kib: u64 = line.trim().strip_suffix("kB")?.trim().parse().ok()?;
    Some(kib / 1024)
}

/// The class of `/proc/meminfo` text; text without a `MemTotal` is taken as Mid.
pub fn ram_class(meminfo: &str) -> RamClass {
    match mem_total_mib(meminfo) {
        Some(mib) if mib <= 4096 => RamClass::Low,
        Some(mib) if mib > 6144 => RamClass::High,
        _ => RamClass::Mid,
    }
}

/// The graphics preset a class starts from.
pub fn preset_for(ram: RamClass) -> Preset {
    match ram {
        RamClass::Low => Preset::FullPerformance,
        RamClass::Mid => Preset::Performance,
        RamClass::High => Preset::Balanced,
    }
}

/// Whether this is a first run: the game has saved neither its options nor its graphics. Either
/// one means a player (or an older start) already saved, so nothing is applied.
pub fn is_fresh(options_saved: bool, graphics_saved: bool) -> bool {
    !(options_saved || graphics_saved)
}

/// Sets the fresh-install phone defaults: the class's preset, then Dynamic Resolution toward
/// 60 fps above a floor of 75% on High and 50% on Low and Mid (measured on a Galaxy A14: its
/// GPU is pixel-bound, 30 fps at 75% and 45 at 50%), distances capped at 8 and 6 (6 and 5 on
/// Low), a 60 fps limit and auto-jump. Everything else stays as the
/// preset set it.
pub fn apply(ram: RamClass, s: &mut Settings) {
    apply_preset_with_phone_caps(preset_for(ram), s);
}
pub fn fastest_cpu_mhz_in(root: &std::path::Path) -> Option<u32> {
    let entries = std::fs::read_dir(root).ok()?;
    let mut max_khz: u64 = 0;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if let Some(digits) = name_str.strip_prefix("cpu") {
            if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
                let freq_path = entry.path().join("cpufreq").join("cpuinfo_max_freq");
                if let Ok(content) = std::fs::read_to_string(freq_path) {
                    if let Ok(khz) = content.trim().parse::<u64>() {
                        if khz > max_khz {
                            max_khz = khz;
                        }
                    }
                }
            }
        }
    }
    if max_khz > 0 {
        Some((max_khz / 1000) as u32)
    } else {
        None
    }
}

pub fn this_device_fastest_cpu_mhz() -> Option<u32> {
    #[cfg(any(target_os = "android", target_os = "linux"))]
    {
        fastest_cpu_mhz_in(std::path::Path::new("/sys/devices/system/cpu"))
    }
    #[cfg(not(any(target_os = "android", target_os = "linux")))]
    {
        None
    }
}

pub fn this_device_ram_mib() -> Option<u64> {
    #[cfg(any(target_os = "android", target_os = "linux"))]
    {
        let meminfo = std::fs::read_to_string("/proc/meminfo").ok()?;
        mem_total_mib(&meminfo)
    }
    #[cfg(not(any(target_os = "android", target_os = "linux")))]
    {
        horizon_system::ram_bytes().map(|b| b / (1024 * 1024))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceProfile<'a> {
    pub ram_mib: Option<u64>,
    pub fastest_cpu_mhz: Option<u32>,
    pub gpu_name: Option<&'a str>,
    pub gpu_type: Option<wgpu::DeviceType>,
    pub mobile: bool,
}

pub fn is_weak_gpu(name: &str, device_type: wgpu::DeviceType) -> bool {
    if device_type == wgpu::DeviceType::Cpu {
        return true;
    }
    let lower = name.to_ascii_lowercase();
    if lower.contains("swiftshader")
        || lower.contains("llvmpipe")
        || lower.contains("lavapipe")
        || lower.contains("microsoft basic render")
    {
        return true;
    }
    if lower.starts_with("apple") {
        return false;
    }
    if device_type == wgpu::DeviceType::DiscreteGpu {
        return false;
    }
    if (lower.contains("mali-400")
        || lower.contains("mali-450")
        || lower.contains("mali-t")
        || lower.contains("mali-g31")
        || lower.contains("mali-g51")
        || lower.contains("mali-g52"))
        && !lower.contains("mali-g57")
    {
        return true;
    }
    if lower.contains("powervr") || lower.contains("rogue") || lower.contains("img ") {
        return true;
    }
    if lower.contains("adreno") {
        if let Some(idx) = lower.find("adreno") {
            let bytes = lower.as_bytes();
            let mut i = idx + 6;
            while i < bytes.len() && !bytes[i].is_ascii_digit() {
                i += 1;
            }
            let mut num_val = 0u32;
            let mut digits_count = 0;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                num_val = num_val * 10 + (bytes[i] - b'0') as u32;
                digits_count += 1;
                i += 1;
            }
            if digits_count >= 3 && num_val < 618 {
                return true;
            }
        }
    }
    if lower.contains("videocore") || lower.contains("v3d ") {
        return true;
    }
    if lower.contains("intel")
        && (lower.contains("hd graphics")
            || lower.contains("uhd graphics 600")
            || lower.contains("uhd graphics 605")
            || lower.contains("uhd graphics 610")
            || lower.contains("uhd graphics 615")
            || lower.contains("uhd graphics 620")
            || lower.contains("gma "))
    {
        return true;
    }
    if lower.contains("radeon")
        && (lower.contains(" r2")
            || lower.contains(" r3")
            || lower.contains(" r4")
            || lower.contains(" r5")
            || lower.contains("vega 3")
            || lower.contains("hd 6")
            || lower.contains("hd 7")
            || lower.contains("hd 8"))
    {
        return true;
    }
    false
}

pub fn pick_preset(profile: DeviceProfile<'_>) -> Option<Preset> {
    let weak_gpu = profile
        .gpu_name
        .zip(profile.gpu_type)
        .is_some_and(|(n, t)| is_weak_gpu(n, t));

    if profile.mobile {
        if profile.ram_mib.is_some_and(|m| m <= 3072) || weak_gpu {
            return Some(Preset::Potato);
        }
        if profile.ram_mib.is_some_and(|m| m <= 4096)
            && profile.fastest_cpu_mhz.is_some_and(|mhz| mhz <= 2100)
        {
            return Some(Preset::Potato);
        }
        if profile.ram_mib.is_some_and(|m| m <= 4096) {
            return Some(Preset::FullPerformance);
        }
        if profile.fastest_cpu_mhz.is_some_and(|mhz| mhz <= 2100) {
            return Some(Preset::FullPerformance);
        }
        if profile.ram_mib.is_some_and(|m| m > 6144)
            && profile.fastest_cpu_mhz.is_none_or(|mhz| mhz >= 2350)
        {
            return Some(Preset::Balanced);
        }
        Some(Preset::Performance)
    } else {
        if profile.ram_mib.is_some_and(|m| m <= 4096) || weak_gpu {
            return Some(Preset::Potato);
        }
        if profile.gpu_type == Some(wgpu::DeviceType::IntegratedGpu)
            && !profile.gpu_name.is_some_and(|n| n.to_ascii_lowercase().starts_with("apple"))
            && profile.ram_mib.is_some_and(|m| m <= 6144)
        {
            return Some(Preset::Potato);
        }
        None
    }
}

pub fn apply_preset_with_phone_caps(preset: Preset, s: &mut Settings) {
    apply_preset(preset, s);
    cap_preset(preset, s);
    s.max_fps = 60;
    s.auto_jump = true;
}

/// Holds a preset's distances and resolution to what phones can draw, also for one the player
/// picks: the tables are made for computers. Settings no preset names stay the player's.
pub fn cap_preset(preset: Preset, s: &mut Settings) {
    if matches!(preset, Preset::Potato | Preset::Custom) {
        return;
    }
    let max_render = if preset == Preset::FullPerformance { 6 } else { 8 };
    let max_sim = if preset == Preset::FullPerformance { 5 } else { 6 };
    s.render_distance = s.render_distance.min(max_render);
    s.simulation_distance = s.simulation_distance.min(max_sim);
    s.horizon.dynamic_resolution = true;
    s.horizon.target_fps = 60;
    let max_scale = if matches!(preset, Preset::FullPerformance | Preset::Performance) {
        50
    } else {
        75
    };
    s.horizon.resolution_scale = s.horizon.resolution_scale.min(max_scale);
}

pub fn apply_for_this_device(s: &mut Settings) {
    let meminfo = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let ram_mib = mem_total_mib(&meminfo);
    let fastest_cpu_mhz = this_device_fastest_cpu_mhz();
    let profile = DeviceProfile {
        ram_mib,
        fastest_cpu_mhz,
        gpu_name: None,
        gpu_type: None,
        mobile: true,
    };
    let preset = pick_preset(profile).unwrap_or(Preset::Performance);
    apply_preset_with_phone_caps(preset, s);
    eprintln!(
        "Meridian: phone defaults for preset {:?} (RAM: {:?} MiB, CPU: {:?} MHz): render {}, sim {}, dyn-res {} fps from {}%",
        s.horizon.preset,
        ram_mib,
        fastest_cpu_mhz,
        s.render_distance,
        s.simulation_distance,
        s.horizon.target_fps,
        s.horizon.resolution_scale,
    );
}

pub fn apply_for_gpu_if_fresh(info: &wgpu::AdapterInfo, s: &mut Settings) -> bool {
    let ram_mib = this_device_ram_mib();
    let fastest_cpu_mhz = this_device_fastest_cpu_mhz();
    let mobile = cfg!(any(target_os = "android", target_os = "ios"));
    let profile = DeviceProfile {
        ram_mib,
        fastest_cpu_mhz,
        gpu_name: Some(&info.name),
        gpu_type: Some(info.device_type),
        mobile,
    };
    if pick_preset(profile) == Some(Preset::Potato) && s.horizon.preset != Preset::Potato {
        if profile.mobile {
            apply_preset_with_phone_caps(Preset::Potato, s);
        } else {
            apply_preset(Preset::Potato, s);
        }
        let msg = format!(
            "Meridian: refined fresh install to Potato preset for GPU '{}' ({:?}), RAM: {:?} MiB",
            info.name, info.device_type, ram_mib
        );
        eprintln!("{}", msg);
        log::info!("{}", msg);
        return true;
    }
    false
}

/// This device's RAM class cached from `/proc/meminfo` (`Mid` when unreadable).
pub fn this_device_ram_class() -> RamClass {
    static RAM: std::sync::OnceLock<RamClass> = std::sync::OnceLock::new();
    *RAM.get_or_init(|| {
        let meminfo = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
        ram_class(&meminfo)
    })
}

/// The most of the screen's resolution Auto draws the world at under a heavy shader pack on `ram`
/// (percent, 30 / 40 / 50).
/// Adapted from Starling v0.9.0 (`5432370d5736`), Copyright (c) 2026 Ludovic Marie and the Horizon contributors, MIT.
pub fn auto_shader_scale(ram: RamClass) -> u32 {
    match ram {
        RamClass::High => 50,
        RamClass::Mid => 40,
        RamClass::Low => 30,
    }
}

/// Auto shader profile rank (in `Screens::profiles_by_cost`) and shadow limits for `ram`:
/// `(rank, shadowMapResolution, shadowDistance)`.
/// Adapted from Starling v0.9.0 (`5432370d5736`), Copyright (c) 2026 Ludovic Marie and the Horizon contributors, MIT.
pub fn auto_shader_profile(ram: RamClass) -> (usize, f64, f64) {
    match ram {
        RamClass::High => (1, 1024.0, 64.0),
        RamClass::Mid => (0, 1024.0, 64.0),
        RamClass::Low => (0, 512.0, 64.0),
    }
}

/// A pack made to be cheap, which keeps the player's resolution under Auto.
/// Adapted from Starling v0.9.0 (`5432370d5736`), Copyright (c) 2026 Ludovic Marie and the Horizon contributors, MIT.
pub fn light_shader_pack(name: &str) -> bool {
    let plain = name.replace(['-', '_', ' '], "").to_ascii_lowercase();
    plain.starts_with("starlingvisuals") || plain.starts_with("makeup")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meminfo(kib: u64) -> String {
        format!("MemTotal:       {kib} kB\nMemFree:         123456 kB\nMemAvailable:   1234567 kB\n")
    }

    #[test]
    fn ram_class_reads_meminfo() {
        assert_eq!(ram_class(&meminfo(3_812_345)), RamClass::Low);
        assert_eq!(ram_class(&meminfo(4_194_304)), RamClass::Low);
        // The Galaxy A14 5G.
        assert_eq!(ram_class(&meminfo(5_728_944)), RamClass::Mid);
        assert_eq!(ram_class(&meminfo(6_291_456)), RamClass::Mid);
        assert_eq!(ram_class(&meminfo(7_900_000)), RamClass::High);
        assert_eq!(mem_total_mib(&meminfo(5_728_944)), Some(5594));
    }

    #[test]
    fn unreadable_meminfo_is_mid() {
        for text in ["", "garbage", "MemTotal: lots kB", "MemTotal: 12345", "MemFree: 5 kB"] {
            assert_eq!(ram_class(text), RamClass::Mid, "{text:?}");
        }
    }

    #[test]
    fn fresh_only_until_the_game_saved_its_settings() {
        assert!(is_fresh(false, false));
        for (options, graphics) in [(true, false), (false, true), (true, true)] {
            assert!(!is_fresh(options, graphics));
        }
    }

    #[test]
    fn apply_gives_each_class_its_preset_floor_and_caps() {
        // (class, preset, render, simulation, floor)
        for (ram, preset, render, sim, floor) in [
            (RamClass::Low, Preset::FullPerformance, 6, 5, 50),
            (RamClass::Mid, Preset::Performance, 8, 6, 50),
            (RamClass::High, Preset::Balanced, 8, 6, 75),
        ] {
            let mut s = Settings::default();
            apply(ram, &mut s);
            assert_eq!(preset_for(ram), preset);
            assert_eq!(s.horizon.preset, preset, "{ram:?}");
            assert!(s.horizon.dynamic_resolution, "{ram:?}");
            assert_eq!(s.horizon.target_fps, 60);
            assert_eq!(s.horizon.resolution_scale, floor, "{ram:?}");
            assert_eq!((s.render_distance, s.simulation_distance), (render, sim), "{ram:?}");
            assert_eq!(s.max_fps, 60);
            assert!(s.auto_jump);
            assert!(!s.extras.dynamic_lights);
        }
    }

    #[test]
    fn apply_leaves_what_no_rule_names_at_the_presets_values() {
        let mut preset_only = Settings::default();
        apply_preset(Preset::Balanced, &mut preset_only);
        let mut s = Settings::default();
        apply(RamClass::High, &mut s);
        assert_eq!(s.horizon.fxaa, preset_only.horizon.fxaa);
        assert_eq!(s.clouds, preset_only.clouds);
        assert_eq!(s.particles, preset_only.particles);
        assert_eq!(s.biome_blend, preset_only.biome_blend);
        assert_eq!(s.entity_distance, preset_only.entity_distance);
    }

    #[test]
    fn the_defaults_survive_a_save_and_parse() {
        let mut s = Settings::default();
        apply(RamClass::Mid, &mut s);
        let again = Settings::parse(&s.serialize());
        assert_eq!((again.render_distance, again.simulation_distance), (8, 6));
        assert_eq!(again.max_fps, 60);
        assert!(again.auto_jump);
    }

    #[test]
    fn pick_preset_selects_potato_on_weak_phones_and_pcs() {
        let weak_mobile = DeviceProfile {
            ram_mib: Some(2048),
            fastest_cpu_mhz: Some(1800),
            gpu_name: Some("Mali-400"),
            gpu_type: Some(wgpu::DeviceType::IntegratedGpu),
            mobile: true,
        };
        assert_eq!(pick_preset(weak_mobile), Some(Preset::Potato));

        let weak_pc = DeviceProfile {
            ram_mib: Some(8192),
            fastest_cpu_mhz: Some(3200),
            gpu_name: Some("llvmpipe"),
            gpu_type: Some(wgpu::DeviceType::Cpu),
            mobile: false,
        };
        assert_eq!(pick_preset(weak_pc), Some(Preset::Potato));

        let strong_pc = DeviceProfile {
            ram_mib: Some(16384),
            fastest_cpu_mhz: Some(4000),
            gpu_name: Some("NVIDIA RTX 3080"),
            gpu_type: Some(wgpu::DeviceType::DiscreteGpu),
            mobile: false,
        };
        assert_eq!(pick_preset(strong_pc), None);

        // Additional cases requested:
        // 1. Galaxy A32 (6 GB, 2000 MHz, Mali-G52 MC2, IntegratedGpu, mobile=true) -> Some(Preset::Potato)
        let a32 = DeviceProfile {
            ram_mib: Some(6144),
            fastest_cpu_mhz: Some(2000),
            gpu_name: Some("Mali-G52 MC2"),
            gpu_type: Some(wgpu::DeviceType::IntegratedGpu),
            mobile: true,
        };
        assert_eq!(pick_preset(a32), Some(Preset::Potato));

        // 2. Galaxy A14 5G (5594 MiB, 2200 MHz, Mali-G57 MC2, IntegratedGpu, mobile=true) -> Some(Preset::Performance)
        let a14 = DeviceProfile {
            ram_mib: Some(5594),
            fastest_cpu_mhz: Some(2200),
            gpu_name: Some("Mali-G57 MC2"),
            gpu_type: Some(wgpu::DeviceType::IntegratedGpu),
            mobile: true,
        };
        assert_eq!(pick_preset(a14), Some(Preset::Performance));

        // 3. 4 GB + 2000 MHz mobile -> Some(Preset::Potato)
        let low_4gb_slow = DeviceProfile {
            ram_mib: Some(4096),
            fastest_cpu_mhz: Some(2000),
            gpu_name: Some("Adreno 610"),
            gpu_type: Some(wgpu::DeviceType::IntegratedGpu),
            mobile: true,
        };
        assert_eq!(pick_preset(low_4gb_slow), Some(Preset::Potato));

        // 4. 4 GB + 2400 MHz Adreno 619 mobile -> Some(Preset::FullPerformance)
        let low_4gb_fast_adreno = DeviceProfile {
            ram_mib: Some(4096),
            fastest_cpu_mhz: Some(2400),
            gpu_name: Some("Adreno 619"),
            gpu_type: Some(wgpu::DeviceType::IntegratedGpu),
            mobile: true,
        };
        assert_eq!(pick_preset(low_4gb_fast_adreno), Some(Preset::FullPerformance));

        // 5. Adreno 610 mobile -> Some(Preset::Potato)
        let adreno_610 = DeviceProfile {
            ram_mib: Some(6144),
            fastest_cpu_mhz: Some(2200),
            gpu_name: Some("Adreno 610"),
            gpu_type: Some(wgpu::DeviceType::IntegratedGpu),
            mobile: true,
        };
        assert_eq!(pick_preset(adreno_610), Some(Preset::Potato));

        // 6. PowerVR GE8320 mobile -> Some(Preset::Potato)
        let powervr = DeviceProfile {
            ram_mib: Some(4096),
            fastest_cpu_mhz: Some(2000),
            gpu_name: Some("PowerVR GE8320"),
            gpu_type: Some(wgpu::DeviceType::IntegratedGpu),
            mobile: true,
        };
        assert_eq!(pick_preset(powervr), Some(Preset::Potato));

        // 7. 8 GB flagship (7500 MiB, 3000 MHz, Adreno 740, mobile=true) -> Some(Preset::Balanced)
        let flagship = DeviceProfile {
            ram_mib: Some(7500),
            fastest_cpu_mhz: Some(3000),
            gpu_name: Some("Adreno 740"),
            gpu_type: Some(wgpu::DeviceType::IntegratedGpu),
            mobile: true,
        };
        assert_eq!(pick_preset(flagship), Some(Preset::Balanced));

        // 8. Desktop Intel HD Graphics 620 (8 GB) -> Some(Preset::Potato)
        let intel_hd_620 = DeviceProfile {
            ram_mib: Some(8192),
            fastest_cpu_mhz: Some(2700),
            gpu_name: Some("Intel(R) HD Graphics 620"),
            gpu_type: Some(wgpu::DeviceType::IntegratedGpu),
            mobile: false,
        };
        assert_eq!(pick_preset(intel_hd_620), Some(Preset::Potato));

        // 9. Desktop Apple M4 (16 GB, IntegratedGpu) -> None
        let apple_m4 = DeviceProfile {
            ram_mib: Some(16384),
            fastest_cpu_mhz: Some(4000),
            gpu_name: Some("Apple M4"),
            gpu_type: Some(wgpu::DeviceType::IntegratedGpu),
            mobile: false,
        };
        assert_eq!(pick_preset(apple_m4), None);

        // 10. Desktop unknown RAM + discrete GPU -> None
        let unknown_discrete = DeviceProfile {
            ram_mib: None,
            fastest_cpu_mhz: None,
            gpu_name: Some("NVIDIA RTX 4070"),
            gpu_type: Some(wgpu::DeviceType::DiscreteGpu),
            mobile: false,
        };
        assert_eq!(pick_preset(unknown_discrete), None);
    }

    #[test]
    fn apply_preset_with_phone_caps_keeps_potato_floor_and_distances() {
        let mut s = Settings::default();
        apply_preset_with_phone_caps(Preset::Potato, &mut s);
        assert_eq!(s.horizon.preset, Preset::Potato);
        assert_eq!(s.render_distance, 4);
        assert_eq!(s.simulation_distance, 5);
        assert_eq!(s.horizon.resolution_scale, 25);
        assert!(s.horizon.dynamic_resolution);
        assert_eq!(s.max_fps, 60);

        let mut s2 = Settings::default();
        apply_preset_with_phone_caps(Preset::FullPerformance, &mut s2);
        assert_eq!(s2.horizon.preset, Preset::FullPerformance);
        assert!(s2.render_distance <= 6);
        assert!(s2.simulation_distance <= 5);
        assert!(s2.horizon.resolution_scale <= 50);
        assert!(s2.horizon.dynamic_resolution);
    }

    #[test]
    fn a_preset_picked_by_hand_is_capped_and_leaves_other_settings() {
        for preset in Preset::ALL {
            let mut s = Settings::default();
            (s.max_fps, s.auto_jump) = (90, false);
            apply_preset(preset, &mut s);
            let before = (s.render_distance, s.simulation_distance, s.horizon.resolution_scale);
            cap_preset(preset, &mut s);
            assert_eq!((s.max_fps, s.auto_jump), (90, false), "{preset:?}");
            if preset == Preset::Custom {
                assert_eq!((s.render_distance, s.simulation_distance, s.horizon.resolution_scale), before);
                continue;
            }
            assert_eq!(s.horizon.preset, preset);
            assert!(s.render_distance <= 8 && s.simulation_distance <= 6, "{preset:?}");
            assert!(s.horizon.resolution_scale <= 75 && s.horizon.dynamic_resolution, "{preset:?}");
        }
    }

    #[test]
    fn fastest_cpu_mhz_reads_highest_core_freq() {
        let tmp = tempfile::tempdir().unwrap();
        let cpu0 = tmp.path().join("cpu0/cpufreq");
        std::fs::create_dir_all(&cpu0).unwrap();
        std::fs::write(cpu0.join("cpuinfo_max_freq"), "1800000").unwrap();

        let cpu1 = tmp.path().join("cpu1/cpufreq");
        std::fs::create_dir_all(&cpu1).unwrap();
        std::fs::write(cpu1.join("cpuinfo_max_freq"), "2400000").unwrap();

        assert_eq!(fastest_cpu_mhz_in(tmp.path()), Some(2400));
    }

    #[test]
    fn auto_shader_helpers_scale_with_ram_and_recognize_light_packs() {
        assert_eq!(auto_shader_scale(RamClass::Low), 30);
        assert_eq!(auto_shader_scale(RamClass::Mid), 40);
        assert_eq!(auto_shader_scale(RamClass::High), 50);
        assert_eq!(auto_shader_profile(RamClass::Low), (0, 512.0, 64.0));
        assert_eq!(auto_shader_profile(RamClass::Mid), (0, 1024.0, 64.0));
        assert_eq!(auto_shader_profile(RamClass::High), (1, 1024.0, 64.0));
        assert!(light_shader_pack("MakeUp-UltraFast-5.12.zip"));
        assert!(light_shader_pack("starling_visuals"));
        assert!(!light_shader_pack("BSL_v8.4.zip"));
    }
}
