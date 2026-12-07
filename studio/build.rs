// Embeds the app icon in aipcb-studio.exe (Explorer, Start menu, taskbar). This needs the Windows SDK's
// resource compiler; without it the build still works, just without the icon.
fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("FileDescription", "aipcb Studio");
        res.set("ProductName", "aipcb Studio");
        if let Err(e) = res.compile() {
            println!("cargo:warning=App icon not embedded ({e}). Install the Windows SDK to get it.");
        }
    }
}
