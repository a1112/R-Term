fn main() {
    #[cfg(feature = "macos-high-refresh")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-changed=src/macos_refresh.m");
        println!("cargo:rustc-link-lib=framework=QuartzCore");
        cc::Build::new()
            .file("src/macos_refresh.m")
            .flag("-fobjc-arc")
            .compile("rterm_macos_refresh");
    }
    let functional = std::env::var_os("CARGO_FEATURE_FUNCTIONAL_TEST_OBSERVER").is_some();
    let (capabilities, permissions) = if functional {
        (
            "./capabilities/functional/*.json",
            "./permissions/functional/*.toml",
        )
    } else {
        (
            "./capabilities/production/*.json",
            "./permissions/production/*.toml",
        )
    };
    println!("cargo:rerun-if-changed={capabilities}");
    println!("cargo:rerun-if-changed={permissions}");

    let attributes = tauri_build::Attributes::new()
        .capabilities_path_pattern(capabilities)
        .app_manifest(tauri_build::AppManifest::new().permissions_path_pattern(permissions));
    tauri_build::try_build(attributes).expect("failed to build the R-Term Tauri application");
}
