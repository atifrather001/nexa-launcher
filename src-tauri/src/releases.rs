//! What GitHub has for each app. GitHub allows 60 of these requests an hour
//! without signing in, so answers are kept and only asked for again on a check.

use crate::catalog::{fits, App, Computer, CATALOG};
use serde::{Deserialize, Serialize};
use std::{cmp::Ordering, collections::HashMap, fs, path::Path, sync::LazyLock, time::Duration};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Version {
    pub version: String,
    pub date: String,
    pub size: u64,
    pub file: String,
    /// "sha256:…", as GitHub worked it out when the file was uploaded.
    pub digest: Option<String>,
    pub page: String,
    /// Where to download it.
    #[serde(default)]
    pub url: String,
}

/// By app id. `when` is in seconds since 1970, or 0 if it was never checked.
#[derive(Serialize, Deserialize, Default, Clone)]
pub struct Found {
    pub when: u64,
    pub apps: HashMap<String, Vec<Version>>,
    /// Apps whose last check failed. What was found before is kept.
    #[serde(default)]
    pub failed: Vec<String>,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    html_url: String,
    draft: bool,
    prerelease: bool,
    published_at: Option<String>,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
    browser_download_url: String,
}

static AGENT: LazyLock<ureq::Agent> = LazyLock::new(|| agent(ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20)))));

fn agent(config: ureq::config::ConfigBuilder<ureq::typestate::AgentScope>) -> ureq::Agent {
    config
        .https_only(true)
        .user_agent(concat!("nexa-launcher/", env!("CARGO_PKG_VERSION")))
        .tls_config(ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls).root_certs(ureq::tls::RootCerts::PlatformVerifier).build())
        .build()
        .into()
}

/// Starts a download.
pub fn open(url: &str) -> Result<impl std::io::Read, ureq::Error> {
    let config = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_recv_body(Some(Duration::from_secs(3600)));
    Ok(agent(config).get(url).call()?.into_body().into_reader())
}

fn get(repo: &str) -> Result<Vec<Release>, String> {
    let url = format!("https://api.github.com/repos/{}/{repo}/releases?per_page=50", CATALOG.owner);
    let ask = AGENT.get(&url).header("Accept", "application/vnd.github+json");
    // Test machines share an address, and with it GitHub's hourly limit. Not in release builds.
    #[cfg(debug_assertions)]
    let ask = match std::env::var("LAUNCHER_GITHUB_TOKEN") {
        Ok(token) => ask.header("Authorization", format!("Bearer {token}")),
        Err(_) => ask,
    };
    let mut answer = ask.call().map_err(|e| match e {
        ureq::Error::StatusCode(403 | 429) => "GitHub's hourly limit was reached. Try again in an hour.".to_string(),
        ureq::Error::StatusCode(404) => "not found".to_string(),
        _ => "GitHub couldn't be reached. Check your internet connection.".to_string(),
    })?;
    answer.body_mut().read_json().map_err(|_| "GitHub's answer couldn't be read.".to_string())
}

fn versions(releases: Vec<Release>, file: &str) -> Vec<Version> {
    let mut found: Vec<Version> = releases
        .into_iter()
        .filter(|r| !r.draft && !r.prerelease)
        .filter_map(|r| {
            let asset = r.assets.into_iter().find(|a| fits(file, &a.name))?;
            Some(Version {
                version: r.tag_name.trim_start_matches('v').to_string(),
                date: r.published_at.unwrap_or_default(),
                size: asset.size,
                file: asset.name,
                digest: asset.digest,
                page: r.html_url,
                url: asset.browser_download_url,
            })
        })
        .collect();
    found.sort_by(|a, b| compare(&b.version, &a.version));
    found
}

/// Asks GitHub about every app that runs here. Err only if nothing was reached.
pub fn check(computer: Computer, before: Found) -> Result<Found, String> {
    let apps: Vec<(&App, &str)> = CATALOG.apps.iter().filter_map(|a| Some((a, a.file(computer)?))).collect();
    let answers: Vec<_> = std::thread::scope(|scope| {
        let tasks: Vec<_> = apps.iter().map(|(app, file)| scope.spawn(move || get(&app.repo).map(|r| versions(r, file)))).collect();
        tasks.into_iter().map(|t| t.join().unwrap_or_else(|_| Err("The check stopped unexpectedly.".into()))).collect()
    });
    merge(before, apps.iter().map(|(a, _)| a.id.clone()).zip(answers).collect())
}

fn merge(before: Found, answers: Vec<(String, Result<Vec<Version>, String>)>) -> Result<Found, String> {
    if let Some(Err(why)) = answers.iter().map(|(_, a)| a).find(|a| a.is_err()).filter(|_| answers.iter().all(|(_, a)| a.is_err())) {
        return Err(why.clone());
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let mut found = Found { when: now, ..before };
    found.failed.clear();
    for (id, answer) in answers {
        match answer {
            Ok(list) => drop(found.apps.insert(id, list)),
            Err(_) => found.failed.push(id),
        }
    }
    Ok(found)
}

/// The launcher's own newest version, if one has been published.
pub fn newest_launcher(repo: &str) -> Result<Option<(String, String)>, String> {
    match get(repo) {
        Ok(list) => Ok(list
            .into_iter()
            .filter(|r| !r.draft && !r.prerelease)
            .map(|r| (r.tag_name.trim_start_matches('v').to_string(), r.html_url))
            .max_by(|a, b| compare(&a.0, &b.0))),
        Err(why) if why == "not found" => Ok(None),
        Err(why) => Err(why),
    }
}

pub fn load(file: &Path) -> Found {
    fs::read(file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn save(file: &Path, found: &Found) {
    // Only a copy of what GitHub said, so failing to keep it is fine.
    let _ = file.parent().map(fs::create_dir_all);
    let _ = serde_json::to_vec(found).map(|b| fs::write(file, b));
}

/// Compares versions number by number, so 1.10 is newer than 1.9.
pub fn compare(a: &str, b: &str) -> Ordering {
    let parts = |v: &str| {
        let mut n: Vec<u64> = v.split(|c: char| !c.is_ascii_digit()).filter_map(|p| p.parse().ok()).collect();
        while n.last() == Some(&0) {
            n.pop();
        }
        n
    };
    parts(a).cmp(&parts(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_number() {
        assert_eq!(compare("1.10.0", "1.9.3"), Ordering::Greater);
        assert_eq!(compare("1.2", "1.2.0"), Ordering::Equal);
        assert_eq!(compare("0.42.0", "0.5.0"), Ordering::Greater);
    }

    #[test]
    fn keeps_only_what_fits_this_computer() {
        let json = r#"[
          {"tag_name":"v1.9.0","html_url":"p1","draft":false,"prerelease":false,"published_at":"2026-12-01T00:00:00Z","assets":[{"name":"Snapshot-1.9.0-arm64.dmg","size":1,"browser_download_url":"u","digest":null}]},
          {"tag_name":"v1.11.0","html_url":"p2","draft":false,"prerelease":false,"published_at":"2026-12-20T00:00:00Z","assets":[{"name":"NexaShot-1.11.0-x64.dmg","size":2,"browser_download_url":"u","digest":null},{"name":"NexaShot-1.11.0-arm64.dmg","size":3,"browser_download_url":"u","digest":"sha256:ab"}]},
          {"tag_name":"v1.12.0","html_url":"p3","draft":false,"prerelease":true,"published_at":null,"assets":[{"name":"NexaShot-1.12.0-arm64.dmg","size":4,"browser_download_url":"u","digest":null}]},
          {"tag_name":"v1.11.1","html_url":"p4","draft":false,"prerelease":false,"published_at":"2026-12-25T00:00:00Z","assets":[{"name":"NexaShot-1.11.1-arm64.dmg","size":5,"browser_download_url":"u","digest":null}]}]"#;
        let list = versions(serde_json::from_str(json).unwrap(), "NexaShot-*-arm64.dmg");
        assert_eq!(list.iter().map(|v| v.version.as_str()).collect::<Vec<_>>(), ["1.11.1", "1.11.0"]);
        assert_eq!(list[1].digest.as_deref(), Some("sha256:ab"));
    }

    #[test]
    fn one_failure_keeps_what_was_known() {
        let v = |n: &str| vec![Version { version: n.into(), date: String::new(), size: 0, file: String::new(), digest: None, page: String::new(), url: String::new() }];
        let before = Found { when: 5, apps: HashMap::from([("a".into(), v("1.0")), ("b".into(), v("1.0"))]), failed: vec![] };
        let now = merge(before.clone(), vec![("a".into(), Ok(v("2.0"))), ("b".into(), Err("x".into()))]).unwrap();
        assert_eq!((now.apps["a"][0].version.as_str(), now.apps["b"][0].version.as_str()), ("2.0", "1.0"));
        assert_eq!(now.failed, ["b"]);
        assert!(merge(before, vec![("a".into(), Err("x".into()))]).is_err());
    }
}
