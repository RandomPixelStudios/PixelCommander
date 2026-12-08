//! Update check against the latest GitHub release.
pub const GITHUB_URL: &str = "https://github.com/RandomPixelStudios/PixelCommander";

/// (version, release page url)
pub fn latest() -> Result<(String, String), String> {
    let r = ureq::get("https://api.github.com/repos/RandomPixelStudios/PixelCommander/releases/latest")
        .set("User-Agent", "PixelCommander").set("Accept", "application/vnd.github+json")
        .timeout(std::time::Duration::from_secs(10)).call().map_err(|e| e.to_string())?;
    let v: serde_json::Value = serde_json::from_reader(r.into_reader()).map_err(|e| e.to_string())?;
    let tag = v.get("tag_name").and_then(|t| t.as_str()).ok_or("no release")?.trim_start_matches('v').to_string();
    let url = v.get("html_url").and_then(|t| t.as_str()).unwrap_or(GITHUB_URL).to_string();
    Ok((tag, url))
}

fn parts(v: &str) -> Vec<u64> { v.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty()).map(|s| s.parse().unwrap_or(0)).collect() }

pub fn newer(remote: &str, local: &str) -> bool { parts(remote) > parts(local) }
