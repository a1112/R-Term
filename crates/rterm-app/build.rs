fn main() {
    // Cross builds without a Windows resource compiler retain the runtime icon.
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=windows/rterm.rc");
        println!("cargo:rerun-if-changed=windows/rterm.ico");
        let version = format!(
            "RTERM_VERSION={},{},{},0",
            env!("CARGO_PKG_VERSION_MAJOR"),
            env!("CARGO_PKG_VERSION_MINOR"),
            env!("CARGO_PKG_VERSION_PATCH")
        );
        embed_resource::compile_for("windows/rterm.rc", ["rterm"], [&version])
            .manifest_optional()
            .expect("compile the R-Term icon and version resource");
    }
}
