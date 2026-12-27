// Windows: embed the program icon and version information into PixelCommander.exe.
/// Day of the release: that of the commit it is built from, without git the day of the build.
fn release_date() -> String {
    for p in [".git/HEAD", ".git/logs/HEAD"] { if std::path::Path::new(p).exists() { println!("cargo:rerun-if-changed={p}"); } }
    println!("cargo:rerun-if-env-changed=PC_RELEASE_DATE");
    if let Ok(d) = std::env::var("PC_RELEASE_DATE") { return d; }
    // only our own repository, not one the sources were unpacked into
    let git = std::path::Path::new(".git").exists().then(|| std::process::Command::new("git").args(["log", "-1", "--format=%cs"]).output().ok()).flatten();
    if let Some(d) = git.filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|d| d.len() == 10) { return d; }
    let secs = std::env::var("SOURCE_DATE_EPOCH").ok().and_then(|s| s.parse().ok())
        .unwrap_or_else(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64));
    // days since 1970 to a date (Howard Hinnant's civil_from_days)
    let z = secs.div_euclid(86400) + 719468;
    let (era, doe) = (z.div_euclid(146097), z.rem_euclid(146097));
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:04}-{m:02}-{:02}", yoe + era * 400 + i64::from(m <= 2), doy - (153 * mp + 2) / 5 + 1)
}

fn main() {
    println!("cargo:rustc-env=PC_RELEASE_DATE={}", release_date());
    println!("cargo:rerun-if-changed=packaging/windows/pixelcommander.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        let ico = "packaging/windows/pixelcommander.ico";
        if std::path::Path::new(ico).exists() { res.set_icon(ico); }
        res.set("ProductName", "PixelCommander")
            .set("FileDescription", "PixelCommander file manager")
            .set("CompanyName", "Random Pixel Studios")
            .set("LegalCopyright", "Copyright (c) 2026 Random Pixel Studios")
            .set("OriginalFilename", "PixelCommander.exe");
        if let Err(e) = res.compile() { println!("cargo:warning=no Windows resources: {e}"); }
    }
}
