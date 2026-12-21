fn main() {
    // hid.def is a Windows module-definition file; only pass it to Windows
    // linkers. Host builds (cargo test --workspace on Linux) should not see
    // it as a linker input.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let def = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("hid.def");
    println!("cargo:rerun-if-changed=hid.def");
    println!("cargo:rustc-link-arg={}", def.display());
}
