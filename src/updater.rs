//! Update check against the latest GitHub release.
pub const GITHUB_URL: &str = "https://github.com/RandomPixelStudios/PixelCommander";

/// (version, release page url)
pub fn latest() -> Result<(String, String), String> {
    // test hook: pretend this version is the latest release
    if let Ok(v) = std::env::var("PC_FAKE_UPDATE") { return Ok((v, GITHUB_URL.to_string())); }
    let r = ureq::get("https://api.github.com/repos/RandomPixelStudios/PixelCommander/releases/latest")
        .set("User-Agent", "PixelCommander").set("Accept", "application/vnd.github+json")
        .timeout(std::time::Duration::from_secs(10)).call().map_err(|e| e.to_string())?;
    let v: serde_json::Value = serde_json::from_reader(r.into_reader()).map_err(|e| e.to_string())?;
    let tag = v.get("tag_name").and_then(|t| t.as_str()).ok_or("no release")?.trim_start_matches('v').to_string();
    let url = v.get("html_url").and_then(|t| t.as_str()).unwrap_or(GITHUB_URL).to_string();
    Ok((tag, url))
}

/// Split "2.1.0-beta.2" into numeric parts [2,1,0] and a pre-release tag ("beta.2").
fn parts(v: &str) -> (Vec<u64>, Option<&str>) {
    let v = v.trim().trim_start_matches('v');
    let v = v.split('+').next().unwrap_or(v); // build metadata is ignored
    let (core, pre) = match v.split_once('-') { Some((c, p)) => (c, Some(p)), None => (v, None) };
    let mut n: Vec<u64> = core.split('.').map(|s| s.parse().unwrap_or(0)).collect();
    while n.len() > 1 && n.last() == Some(&0) { n.pop(); }
    (n, pre)
}

/// Compare pre-release tags by dot-separated identifiers (numeric ones numerically), as in SemVer.
fn cmp_pre(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut x, mut y) = (a.split('.'), b.split('.'));
    loop {
        match (x.next(), y.next()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (Some(p), Some(q)) => {
                let o = match (p.parse::<u64>(), q.parse::<u64>()) { (Ok(i), Ok(j)) => i.cmp(&j), (Ok(_), Err(_)) => std::cmp::Ordering::Less, (Err(_), Ok(_)) => std::cmp::Ordering::Greater, _ => p.cmp(q) };
                if o.is_ne() { return o; }
            }
        }
    }
}

/// Is `remote` a newer version than `local`? A release is newer than its own pre-releases.
pub fn newer(remote: &str, local: &str) -> bool {
    let (rn, rp) = parts(remote);
    let (ln, lp) = parts(local);
    match rn.cmp(&ln) {
        std::cmp::Ordering::Equal => match (rp, lp) {
            (None, Some(_)) => true,
            (Some(a), Some(b)) => cmp_pre(a, b).is_gt(),
            _ => false,
        },
        o => o.is_gt(),
    }
}

#[cfg(test)]
mod tests {
    use super::newer;
    #[test]
    fn versions() {
        assert!(newer("2.1.1", "2.1.0"));
        assert!(newer("v2.10.0", "2.9.9"));
        assert!(!newer("2.1.0", "2.1.0"));
        assert!(!newer("2.1", "2.1.0"));
        assert!(!newer("2.0.9", "2.1.0"));
        assert!(newer("2.1.0", "2.1.0-beta"));
        assert!(!newer("2.1.0-beta", "2.1.0"));
        assert!(newer("2.1.0-beta.10", "2.1.0-beta.2"));
        assert!(newer("2.1.0-rc.1", "2.1.0-beta.5"));
        assert!(!newer("2.1.0+build5", "2.1.0"));
    }
}
