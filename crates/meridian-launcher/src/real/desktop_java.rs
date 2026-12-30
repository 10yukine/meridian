//! Java for preparing on a PC, ported from the desktop launcher (`launcher/src/backend.rs` `java`
//! and `launcher/src/mojang.rs` `java_runtime_http`, same repo and licence): a Java the player
//! has, else Minecraft's own from the official launcher, else Mojang's runtime, downloaded into
//! `<game>/runtime` where the next run finds it.
use crate::{
    downloads::{self, Artifact, Checksum, ProgressFn},
    mojang,
    sources::sha1_hex,
};
use horizon_prepare::java::{self, Jdk};
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering::Relaxed},
};

const JAVA_RUNTIMES: &str = "https://launchermeta.mojang.com/v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";
const MAX_JSON: u64 = 16 * 1024 * 1024;
const JOBS: usize = 16;
/// The Microsoft Store launcher keeps its runtimes here, under `%LOCALAPPDATA%`.
const STORE_RUNTIME: &str = r"Packages\Microsoft.4297127D64EC6_8wekyb3d8bbwe\LocalCache\Local\runtime";

pub(super) enum Java {
    Found(Jdk),
    Download {
        /// Where the runtime goes: `<component>/<platform>/<component>`.
        home: PathBuf,
        /// What is still to fetch.
        files: Vec<Artifact>,
        major: i64,
        compiler: bool,
    },
}

/// Mojang's name for this system in its Java index.
// ponytail: Windows only. macOS and Linux runtimes need executable bits and symlinks (upstream's
// `java_runtime_with` sets them); add them there when those desktops get a launcher.
fn platform(os: &str, arch: &str) -> Option<&'static str> {
    Some(match (os, arch) {
        ("windows", "x86_64") => "windows-x64",
        ("windows", "aarch64") => "windows-arm64",
        ("windows", "x86") => "windows-x86",
        _ => return None,
    })
}

/// The files of one runtime manifest, placed under `home`.
fn files(manifest: &Value, home: &Path) -> Result<Vec<Artifact>, String> {
    let list = manifest["files"]
        .as_object()
        .ok_or("Mojang's Java manifest lists no files")?;
    let mut out = Vec::new();
    for (name, file) in list {
        match file["type"].as_str() {
            Some("file") => {
                let raw = &file["downloads"]["raw"];
                let field = |key: &str| {
                    raw[key]
                        .as_str()
                        .map(String::from)
                        .ok_or_else(|| format!("Mojang's Java manifest has no {key} for {name}"))
                };
                out.push(Artifact {
                    url: field("url")?,
                    checksum: Checksum::Sha1(field("sha1")?),
                    size: raw["size"].as_u64(),
                    path: home.join(mojang::relative(name)?),
                    allow_redirects: true,
                });
            }
            Some("link") => return Err(format!("{name} is a link, which Meridian can't lay out")),
            _ => {}
        }
    }
    Ok(out)
}

fn find(major: i64, compiler: bool, homes: &[PathBuf]) -> Result<Jdk, String> {
    if compiler {
        java::find(major, homes)
    } else {
        java::find_runtime(major, homes)
    }
}

/// The Java runtimes the official launchers keep (Minecraft's own: whole JDKs).
fn official_runtimes() -> Vec<PathBuf> {
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
    var("APPDATA")
        .map(|dir| dir.join(".minecraft").join("runtime"))
        .into_iter()
        .chain(var("LOCALAPPDATA").map(|dir| dir.join(STORE_RUNTIME)))
        .flat_map(|dir| java::minecraft_runtimes(&dir))
        .collect()
}

/// The runtimes downloaded for the main version, when `home` is Meridian's folder.
fn launchers_runtimes(home: Option<std::ffi::OsString>) -> Vec<PathBuf> {
    home.map_or_else(Vec::new, |home| {
        java::minecraft_runtimes(&Path::new(&home).join(".local/launcher-downloads/runtime"))
    })
}

/// Finds a Java for preparing `version` (needing `major`), or plans downloading Mojang's.
pub(super) fn plan(
    root: &Path,
    game: &Path,
    version: &str,
    major: i64,
    cancel: &AtomicBool,
) -> Result<Java, String> {
    // Without a shipped exporter bundle preparing compiles its exporters, which needs javac.
    let compiler = !horizon_prepare::exporters::available(root);
    let runtime = game.join("runtime");
    let mut homes = java::minecraft_runtimes(&runtime);
    // A second program preparing for the launcher: the launcher's own runtime, so it isn't
    // downloaded again. The folder is the one the launcher named, never one from a saved file.
    homes.extend(launchers_runtimes(std::env::var_os("MERIDIAN_ENGINE_HOME")));
    homes.extend(official_runtimes());
    let missing = match find(major, compiler, &homes) {
        Ok(jdk) => return Ok(Java::Found(jdk)),
        Err(error) => error,
    };
    let download = || -> Result<Java, String> {
        let manifest = std::fs::read_to_string(
            game.join("versions")
                .join(version)
                .join(format!("{version}.json")),
        )
        .map_err(|e| e.to_string())?;
        let component = serde_json::from_str::<Value>(&manifest)
            .map_err(|e| e.to_string())?["javaVersion"]["component"]
            .as_str()
            .map(String::from)
            .ok_or("The version file names no Java")?;
        let platform = platform(std::env::consts::OS, std::env::consts::ARCH)
            .ok_or("Mojang has no Java for this system")?;
        let downloader = downloads::shared()?;
        let index: Value = serde_json::from_slice(&downloads::run(downloader.metadata(
            JAVA_RUNTIMES,
            MAX_JSON,
            cancel,
        ))?)
        .map_err(|e| format!("Mojang's Java index: {e}"))?;
        let entry = &index[platform][&component][0]["manifest"];
        let (Some(url), Some(sha1)) = (entry["url"].as_str(), entry["sha1"].as_str()) else {
            return Err(format!("Mojang has no {component} for {platform}"));
        };
        let body = downloads::run(downloader.metadata(url, MAX_JSON, cancel))?;
        if !sha1_hex(&body).eq_ignore_ascii_case(sha1) {
            return Err(format!(
                "Mojang's {component} manifest is not the one it lists"
            ));
        }
        let manifest: Value = serde_json::from_slice(&body)
            .map_err(|e| format!("Mojang's {component} manifest: {e}"))?;
        let home = runtime.join(&component).join(platform).join(&component);
        let mut files = files(&manifest, &home)?;
        mojang::pending(&mut files);
        Ok(Java::Download {
            home,
            files,
            major,
            compiler,
        })
    };
    download().map_err(|error| {
        if cancel.load(Relaxed) {
            error
        } else {
            format!(
                "{missing}\n  - Meridian also tried to download Minecraft's own Java from Mojang, but: {error}"
            )
        }
    })
}

impl Java {
    /// The bytes still to download.
    pub(super) fn bytes(&self) -> u64 {
        match self {
            Self::Found(_) => 0,
            Self::Download { files, .. } => files.iter().filter_map(|f| f.size).sum(),
        }
    }

    /// The Java to prepare with, downloading it first when it isn't on the PC yet.
    pub(super) fn jdk(self, cancel: &AtomicBool, on_bytes: ProgressFn) -> Result<Jdk, String> {
        match self {
            Self::Found(jdk) => Ok(jdk),
            Self::Download {
                home,
                files,
                major,
                compiler,
            } => {
                if !files.is_empty() {
                    let downloader = downloads::shared()?;
                    downloads::run(downloader.batch(
                        &files,
                        JOBS,
                        cancel,
                        true,
                        Some(on_bytes),
                        None,
                    ))?;
                }
                let home = java::runtime_home(&home).unwrap_or(home);
                find(major, compiler, &[home])
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_program_finds_the_runtime_in_the_launchers_folder() {
        let temp = crate::launch::NamedVanillaTestRoot::new();
        let home = temp.path().join(
            ".local/launcher-downloads/runtime/java-runtime-epsilon/windows-x64/java-runtime-epsilon",
        );
        std::fs::create_dir_all(home.join("bin")).unwrap();
        std::fs::write(home.join("bin/java"), []).unwrap();
        std::fs::write(home.join("bin/java.exe"), []).unwrap();
        assert_eq!(launchers_runtimes(Some(temp.path().into())), [home]);
        assert!(launchers_runtimes(None).is_empty());
    }

    #[test]
    fn a_runtime_manifest_becomes_files_under_its_home() {
        assert_eq!(platform("windows", "x86_64"), Some("windows-x64"));
        assert_eq!(platform("linux", "x86_64"), None);
        let file = |sha1: &str| {
            serde_json::json!({"type": "file", "downloads": {"raw": {
                "url": format!("https://example.test/{sha1}"), "sha1": sha1, "size": 7}}})
        };
        let manifest = serde_json::json!({"files": {
            "bin": {"type": "directory"},
            "bin/java.exe": file(&"a".repeat(40)),
            "lib/modules": file(&"b".repeat(40)),
        }});
        let home = Path::new("runtime/java-runtime-epsilon");
        let out = files(&manifest, home).unwrap();
        let paths: Vec<_> = out.iter().map(|f| f.path.clone()).collect();
        assert_eq!(paths, [home.join("bin/java.exe"), home.join("lib/modules")]);
        assert_eq!(out[0].checksum, Checksum::Sha1("a".repeat(40)));
        assert_eq!(out[1].size, Some(7));
        // A path that leaves the runtime, or a link, is refused.
        let escape = serde_json::json!({"files": {"../x": file(&"c".repeat(40))}});
        assert!(files(&escape, home).is_err());
        let link = serde_json::json!({"files": {"a": {"type": "link", "target": "b"}}});
        assert!(files(&link, home).is_err());
    }
}
