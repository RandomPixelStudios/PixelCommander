// Windows: embed the program icon and version information into PixelCommander.exe.
fn main() {
    println!("cargo:rerun-if-changed=../packaging/windows/pixelcommander.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        let ico = "../packaging/windows/pixelcommander.ico";
        if std::path::Path::new(ico).exists() { res.set_icon(ico); }
        res.set("ProductName", "PixelCommander")
            .set("FileDescription", "PixelCommander file manager")
            .set("CompanyName", "Random Pixel Studios")
            .set("LegalCopyright", "Copyright (c) 2026 Random Pixel Studios")
            .set("OriginalFilename", "PixelCommander.exe");
        if let Err(e) = res.compile() { println!("cargo:warning=no Windows resources: {e}"); }
    }
}
