//! What GitHub has for each app. It gives the details of a release 60 times an
//! hour without signing in, for all computers behind one internet connection.
//! Its web pages aren't limited like that, and name an app's newest version. So
//! a check asks for that first, and for the details only if the version is new.

use crate::catalog::{self, fits, Computer, LAUNCHER, OWNER};
use serde::{Deserialize, Serialize};
use std::{
    cmp::Ordering,
    collections::{HashMap, HashSet},
    fs,
    path::Path,
    sync::LazyLock,
    time::Duration,
};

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
    /// Apps that GitHub was asked about since the launcher was opened, and that
    /// it answered for the last time. Any other list may be old. Never kept on
    /// disk, so that every start begins with none.
    #[serde(skip)]
    pub fresh: HashSet<String>,
    /// Why the last check of an app failed. What was found before is kept.
    #[serde(skip)]
    pub failed: HashMap<String, String>,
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
        .user_agent(concat!("nexashelf/", env!("CARGO_PKG_VERSION")))
        .tls_config(ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls).root_certs(ureq::tls::RootCerts::PlatformVerifier).build())
        .build()
        .into()
}

/// A folder with releases of the launcher that aren't published, to try its update of
/// itself. Not in release builds.
fn pretended(repo: &str) -> Option<std::path::PathBuf> {
    if cfg!(debug_assertions) && repo == LAUNCHER.repo {
        return std::env::var_os("LAUNCHER_RELEASES").map(Into::into);
    }
    None
}

/// Starts a download.
pub fn open(url: &str) -> Result<Box<dyn std::io::Read>, ureq::Error> {
    if let Some((folder, (_, file))) = pretended(&LAUNCHER.repo).filter(|_| url.contains(&format!("/{}/", LAUNCHER.repo))).zip(url.rsplit_once('/')) {
        return Ok(Box::new(fs::File::open(folder.join(file))?));
    }
    let config = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_recv_body(Some(Duration::from_secs(3600)));
    Ok(Box::new(agent(config).get(url).call()?.into_body().into_reader()))
}

fn reason(e: ureq::Error) -> String {
    match e {
        ureq::Error::StatusCode(403 | 429) => "GitHub's hourly limit was reached. Try again in an hour.".into(),
        ureq::Error::StatusCode(404) => "not found".into(),
        _ => "GitHub couldn't be reached. Check your internet connection.".into(),
    }
}

/// The newest version, from where GitHub's page for it leads. None if there is none.
fn latest(repo: &str) -> Result<Option<String>, String> {
    if let Some(folder) = pretended(repo) {
        return Ok(fs::read_to_string(folder.join("latest")).ok().map(|v| v.trim().into()));
    }
    static LOOK: LazyLock<ureq::Agent> = LazyLock::new(|| agent(ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).max_redirects(0)));
    let mut url = format!("https://github.com/{}/{repo}/releases/latest", OWNER);
    for _ in 0..4 {
        let answer = LOOK.head(&url).call().map_err(reason)?;
        let Some(next) = answer.headers().get("location").and_then(|l| l.to_str().ok()) else { break };
        if let Some((_, tag)) = next.split_once("/releases/tag/") {
            return Ok(Some(tag.trim_start_matches('v').into()));
        }
        url = next.into(); // a repository that was renamed
    }
    Ok(None)
}

/// A small file, read whole.
pub fn small_file(url: &str, most: u64) -> Result<Vec<u8>, String> {
    AGENT.get(url).call().map_err(reason)?.body_mut().with_config().limit(most).read_to_vec().map_err(reason)
}

/// Every release with its files. This is what GitHub limits.
fn get(repo: &str) -> Result<Vec<Release>, String> {
    if let Some(folder) = pretended(repo) {
        return serde_json::from_slice(&fs::read(folder.join("releases.json")).map_err(|e| e.to_string())?).map_err(|e| e.to_string());
    }
    let url = format!("https://api.github.com/repos/{}/{repo}/releases?per_page=50", OWNER);
    let ask = AGENT.get(&url).header("Accept", "application/vnd.github+json");
    // Test machines share an address, and with it GitHub's hourly limit. Not in release builds.
    #[cfg(debug_assertions)]
    let ask = match std::env::var("LAUNCHER_GITHUB_TOKEN") {
        Ok(token) => ask.header("Authorization", format!("Bearer {token}")),
        Err(_) => ask,
    };
    let mut answer = ask.call().map_err(reason)?;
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

type Answer = Result<Vec<Version>, String>;

/// One app's versions as they are now. With `full` it reads the details again even
/// if the version isn't new, in case a file was replaced.
fn ask(file: &str, known: &[Version], full: bool, latest: impl Fn() -> Result<Option<String>, String>, get: impl Fn() -> Result<Vec<Release>, String>) -> Answer {
    let nothing_new = || known.first().is_some_and(|v| latest().is_ok_and(|now| now.as_ref() == Some(&v.version)));
    if !full && nothing_new() {
        return Ok(known.to_vec());
    }
    match get() {
        Ok(releases) => Ok(versions(releases, file)),
        Err(_) if full && nothing_new() => Ok(known.to_vec()),
        Err(why) => Err(why),
    }
}

/// Asks GitHub about every app that runs here and the launcher, or only one of them.
pub fn check(computer: Computer, known: &Found, only: Option<&str>, full: bool) -> Vec<(String, Answer)> {
    let apps = catalog::now().apps.iter().chain([&*LAUNCHER]).filter(|a| only.is_none_or(|id| a.id == id));
    std::thread::scope(|scope| {
        let tasks: Vec<_> = apps
            .filter_map(|app| {
                let (file, had) = (app.file(computer)?, known.apps.get(&app.id).map_or(&[][..], |l| l));
                Some((app, scope.spawn(move || ask(file, had, full, || latest(&app.repo), || get(&app.repo)))))
            })
            .collect();
        tasks.into_iter().map(|(app, t)| (app.id.clone(), t.join().unwrap_or_else(|_| Err("The check stopped unexpectedly.".into())))).collect()
    })
}

impl Found {
    pub fn take(&mut self, answers: Vec<(String, Answer)>, everything: bool) {
        if everything && answers.iter().any(|(_, a)| a.is_ok()) {
            self.when = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        }
        for (id, answer) in answers {
            match answer {
                Ok(list) => {
                    self.failed.remove(&id);
                    self.fresh.insert(id.clone());
                    self.apps.insert(id, list);
                }
                Err(why) => {
                    self.fresh.remove(&id);
                    self.failed.insert(id, why);
                }
            }
        }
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

    fn list(n: &str) -> Vec<Version> {
        vec![Version { version: n.into(), date: String::new(), size: 0, file: String::new(), digest: None, page: String::new(), url: String::new() }]
    }

    fn release(tag: &str) -> Vec<Release> {
        let json = format!(r#"[{{"tag_name":"v{tag}","html_url":"p","draft":false,"prerelease":false,"published_at":null,"assets":[{{"name":"A-{tag}.dmg","size":1,"browser_download_url":"u","digest":null}}]}}]"#);
        serde_json::from_str(&json).unwrap()
    }

    /// On Dec 29, 2026 a list kept since the afternoon brought eight apps an old version.
    #[test]
    fn an_old_list_gives_way_to_a_new_version() {
        let now = ask("A-*.dmg", &list("1.2.0"), false, || Ok(Some("1.2.1".into())), || Ok(release("1.2.1"))).unwrap();
        assert_eq!(now[0].version, "1.2.1");
    }

    #[test]
    fn a_kept_list_is_not_fresh() {
        let mut found = Found::default();
        found.take(vec![("a".into(), Ok(list("1.0")))], true);
        assert!(found.fresh.contains("a"));
        let again: Found = serde_json::from_slice(&serde_json::to_vec(&found).unwrap()).unwrap();
        assert!(again.fresh.is_empty() && again.apps.contains_key("a"));
        // As 0.2.0 and older kept it.
        assert!(serde_json::from_str::<Found>(r#"{"when":5,"apps":{},"failed":["a"]}"#).unwrap().failed.is_empty());
    }

    #[test]
    fn details_are_only_asked_for_when_needed() {
        let never = || -> Result<Vec<Release>, String> { panic!("asked for the details") };
        assert_eq!(ask("A-*.dmg", &list("1.0"), false, || Ok(Some("1.0".into())), never).unwrap(), list("1.0"));
        // Out of requests: the known list will do if it's still the newest, and only then.
        let limit = || Err("limit".to_string());
        assert_eq!(ask("A-*.dmg", &list("1.0"), true, || Ok(Some("1.0".into())), limit).unwrap(), list("1.0"));
        assert_eq!(ask("A-*.dmg", &list("1.0"), true, || Ok(Some("1.1".into())), limit), Err("limit".into()));
        assert_eq!(ask("A-*.dmg", &list("1.0"), false, || Err("offline".into()), limit), Err("limit".into()));
        assert_eq!(ask("A-*.dmg", &[], false, || Ok(None), || Ok(release("1.0"))).unwrap()[0].version, "1.0");
    }

    #[test]
    fn a_failure_keeps_what_was_known_but_not_as_fresh() {
        let mut found = Found { when: 5, ..Default::default() };
        found.take(vec![("a".into(), Ok(list("1.0"))), ("b".into(), Ok(list("1.0")))], true);
        found.take(vec![("a".into(), Ok(list("2.0"))), ("b".into(), Err("x".into()))], true);
        assert_eq!((found.apps["a"][0].version.as_str(), found.apps["b"][0].version.as_str()), ("2.0", "1.0"));
        assert!(found.fresh.contains("a") && !found.fresh.contains("b"));
        assert_eq!(found.failed["b"], "x");
        found.when = 5;
        found.take(vec![("a".into(), Err("x".into())), ("b".into(), Err("x".into()))], true);
        assert!(found.when == 5 && found.fresh.is_empty());
        found.take(vec![("a".into(), Ok(list("2.0")))], false);
        assert_eq!(found.when, 5);
    }
}
