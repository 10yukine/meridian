//! HORIZON_PREPARE_SOURCES_SHA256: a digest of this crate's sources, which the launcher compares
//! with a version folder's copy to know whether it may prepare that version in-process. Keep the
//! algorithm the same as `horizon_prepare::sources_sha256`.

use sha2::Digest;
use std::fs;
use std::path::Path;

fn main() {
    // Cargo can reuse this executable in another worktree sharing the target directory.
    let manifest_dir = std::env::var_os("CARGO_MANIFEST_DIR").expect("Cargo manifest directory");
    let dir = Path::new(&manifest_dir);
    let mut files = Vec::new();
    for name in ["Cargo.toml", "build.rs"] {
        println!("cargo:rerun-if-changed={name}");
        files.push((name.to_string(), fs::read(dir.join(name)).unwrap()));
    }
    println!("cargo:rerun-if-changed=src");
    let mut sources: Vec<String> = fs::read_dir(dir.join("src"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".rs"))
        .collect();
    sources.sort();
    for name in sources {
        println!("cargo:rerun-if-changed=src/{name}");
        files.push((
            format!("src/{name}"),
            fs::read(dir.join("src").join(&name)).unwrap(),
        ));
    }
    let mut hash = sha2::Sha256::new();
    for (name, data) in files {
        let data: Vec<u8> = data.into_iter().filter(|b| *b != b'\r').collect();
        hash.update(format!("{name}\0{}\0", data.len()));
        hash.update(&data);
    }
    let hex: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    println!("cargo:rustc-env=HORIZON_PREPARE_SOURCES_SHA256={hex}");
    in_process_java();
}

/// `cfg(in_process_java)`: the in-process Java backend (src/inproc.rs) is built, on iOS always and
/// elsewhere with the `in-process-java` feature. On Linux the feature links the JDK's libjvm.so.
fn in_process_java() {
    println!("cargo:rustc-check-cfg=cfg(in_process_java)");
    println!("cargo:rerun-if-env-changed=JAVA_HOME");
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if os != "ios" && std::env::var_os("CARGO_FEATURE_IN_PROCESS_JAVA").is_none() {
        return;
    }
    println!("cargo:rustc-cfg=in_process_java");
    if os == "linux" {
        let home =
            std::env::var("JAVA_HOME").expect("in-process-java on Linux needs JAVA_HOME (a JDK)");
        let server = format!("{home}/lib/server");
        println!("cargo:rustc-link-search=native={server}");
        println!("cargo:rustc-link-lib=dylib=jvm");
        // The binaries and tests find libjvm.so without LD_LIBRARY_PATH.
        println!("cargo:rustc-link-arg=-Wl,-rpath,{server}");
    }
    if os == "ios" {
        link_zero();
    }
}

/// iOS: OpenJDK Zero (`libjvm.a`, the JDK's static libraries and libffi) linked into the app.
/// `rustc-link-lib` from a dependency reaches the final binary; `rustc-link-arg` would not.
fn link_zero() {
    println!("cargo:rerun-if-env-changed=MERIDIAN_ZERO_LIBS");
    let dir = std::env::var("MERIDIAN_ZERO_LIBS")
        .expect("MERIDIAN_ZERO_LIBS: the folder with libjvm.a, the JDK .a files and libffi.a");
    println!("cargo:rustc-link-search=native={dir}");
    // Whole archive (-force_load): the VM finds the JDK's natives (Java_*, JNI_OnLoad_*) with
    // dlsym, so nothing refers to them and an ordinary link would drop them.
    for lib in [
        "jvm", "java", "nio", "net", "zip", "jimage", "verify", "management", "management_ext",
        "extnet", "syslookup", "fallbackLinker", "ffi",
    ] {
        println!("cargo:rustc-link-lib=static:+whole-archive,-bundle={lib}");
    }
    println!("cargo:rustc-link-lib=dylib=z");
    println!("cargo:rustc-link-lib=dylib=c++");
}
