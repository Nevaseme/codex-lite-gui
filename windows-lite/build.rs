fn main() {
    // The same executable hosts headless helpers. Resolve Windows shell
    // libraries only if this session actually needs a notification icon.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-lib=delayimp");
        println!("cargo:rustc-link-arg-bin=codex-session=/DELAYLOAD:user32.dll");
        println!("cargo:rustc-link-arg-bin=codex-session=/DELAYLOAD:shell32.dll");
    }
}
