fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-changed=src/workspace_appkit.m");
        println!("cargo:rerun-if-changed=src/macos_display_link.m");
        println!("cargo:rerun-if-changed=src/workspace_popover.h");
        println!("cargo:rerun-if-changed=src/workspace_popover.m");
        cc::Build::new()
            .file("src/workspace_appkit.m")
            .file("src/macos_display_link.m")
            .file("src/workspace_popover.m")
            .flag("-fobjc-arc")
            .compile("rterm_workspace");
        println!("cargo:rustc-link-lib=framework=AppKit");
        println!("cargo:rustc-link-lib=framework=QuartzCore");
    }
}
