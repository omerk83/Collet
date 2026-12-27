//! Embeds the Collet icon and version information into `collet.exe` on Windows, so Explorer,
//! the taskbar and a pinned shortcut show the app's icon. Other platforms need nothing.

fn main() {
    println!("cargo:rerun-if-changed=../../assets/branding/collet.ico");
    #[cfg(windows)]
    {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("../../assets/branding/collet.ico");
        resource.set("ProductName", "Collet");
        resource.set("FileDescription", "Collet");
        resource.compile().expect("embeds the icon into collet.exe");
    }
}
