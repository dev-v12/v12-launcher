//! On Windows, puts the icon and the product name into launcher.exe, so Explorer, the
//! taskbar and Task Manager show them. The icon is drawn by scripts/make-icon.py.

fn main() {
    println!("cargo:rerun-if-changed=../../assets/icon/icon.ico");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let manifest_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let icon = manifest_dir
            .ancestors()
            .nth(2)
            .expect("apps/launcher is two folders below the workspace")
            .join("assets")
            .join("icon")
            .join("icon.ico");
        let mut resource = winresource::WindowsResource::new();
        resource
            .set_icon(&icon.to_string_lossy())
            // Keep these the same as PRODUCT_NAME in src/config.rs.
            .set("ProductName", "V12 Launcher")
            .set("FileDescription", "V12 Launcher");
        if let Err(e) = resource.compile() {
            println!("cargo:warning=launcher.exe was built without its icon: {e}");
        }
    }
}
