// Scratch (test7): links OpenJDK Zero (libjvm.a and the JDK's static libraries) into the iOS app.
// `rustc-link-lib` from a dependency reaches the final binary; `rustc-link-arg` would not.
fn main() {
    println!("cargo:rerun-if-env-changed=MERIDIAN_ZERO_LIBS");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("ios") {
        return;
    }
    let dir = std::env::var("MERIDIAN_ZERO_LIBS")
        .expect("MERIDIAN_ZERO_LIBS: the folder with libjvm.a, the JDK .a files and libffi.a");
    println!("cargo:rustc-link-search=native={dir}");
    // Whole archive (-force_load): the VM finds the JDK's natives (Java_*, JNI_OnLoad_*) with dlsym, so
    // nothing refers to them and an ordinary link would drop them.
    for lib in [
        "jvm", "java", "nio", "net", "zip", "jimage", "verify", "management", "management_ext",
        "extnet", "syslookup", "fallbackLinker", "ffi",
    ] {
        println!("cargo:rustc-link-lib=static:+whole-archive,-bundle={lib}");
    }
    println!("cargo:rustc-link-lib=dylib=z");
    println!("cargo:rustc-link-lib=dylib=c++");
}
