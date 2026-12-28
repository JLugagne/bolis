// @implements(CLI-UPGRADE-001#e0f93f54)
use std::cmp::Ordering;
use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::cli::{OutputFormat, writeln_stdout};
use crate::error::{Result, io};
use crate::hash::sha256_hex;

const OWNER: &str = "JLugagne";
const REPO: &str = "bolis";
const API_BASE: &str = "https://api.github.com";
const CHECKSUMS_ASSET: &str = "SHA256SUMS";
const BINARY_NAME: &str = "bolis";
const MAX_API_BYTES: u64 = 4 * 1024 * 1024;
const MAX_CHECKSUM_BYTES: u64 = 1024 * 1024;
const MAX_DOWNLOAD_BYTES: u64 = 200 * 1024 * 1024;
const MAX_BINARY_BYTES: u64 = 200 * 1024 * 1024;
const MAX_ARCHIVE_UNCOMPRESSED_BYTES: u64 = 256 * 1024 * 1024;
const MAX_REDIRECTS: usize = 10;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(300);
const ALLOWED_HOSTS: &[&str] = &[
    "api.github.com",
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
    "codeload.github.com",
];

#[derive(Debug, Clone)]
pub struct UpgradeOptions {
    pub check: bool,
    pub version: Option<String>,
    pub force: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct UpgradeReport {
    pub current_version: String,
    pub target_version: String,
    pub update_available: bool,
    pub upgraded: bool,
    pub path: String,
}

#[derive(Debug, Clone)]
struct Release {
    tag_name: String,
    assets: Vec<ReleaseAsset>,
}

#[derive(Debug, Clone)]
struct ReleaseAsset {
    name: String,
    download_url: String,
}

trait ReleaseSource {
    fn fetch_release(&self, tag: Option<&str>) -> Result<Release>;
    fn download(&self, url: &str, limit: u64) -> Result<Vec<u8>>;
}

pub fn run(format: OutputFormat, check: bool, version: Option<&str>, force: bool) -> Result<i32> {
    if let Some(value) = version
        && value.trim().is_empty()
    {
        return Err(io("--version must not be empty"));
    }
    let target = target_triple()?;
    let current = env!("CARGO_PKG_VERSION");
    let executable = current_executable()?;
    let token = std::env::var("GITHUB_TOKEN").ok();
    let client = GitHubClient::new(token)?;
    let options = UpgradeOptions {
        check,
        version: version.map(str::to_string),
        force,
    };
    let report = perform_upgrade(&client, &options, current, &executable, target)?;
    render(format, &report)?;
    Ok(0)
}

fn target_triple() -> Result<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Ok("x86_64-unknown-linux-gnu"),
        ("linux", "aarch64") => Ok("aarch64-unknown-linux-gnu"),
        _ => Err(io(
            "bolis prebuilt binaries are available for Linux x86_64 or aarch64 only; build from source instead",
        )),
    }
}

fn current_executable() -> Result<PathBuf> {
    let exe = std::env::current_exe()
        .map_err(|e| io(format!("cannot locate the current executable: {e}")))?;
    match fs::canonicalize(&exe) {
        Ok(resolved) => Ok(resolved),
        Err(_) => Ok(exe),
    }
}

fn render(format: OutputFormat, report: &UpgradeReport) -> Result<()> {
    match format {
        OutputFormat::Json => {
            let encoded = serde_json::to_string(report).map_err(|e| io(e.to_string()))?;
            writeln_stdout(&encoded)?;
        }
        OutputFormat::Text | OutputFormat::Md => {
            let line = if report.upgraded {
                format!(
                    "upgraded bolis from {} to {} at {}",
                    report.current_version, report.target_version, report.path
                )
            } else if report.update_available {
                format!(
                    "update available: bolis {} -> {} (run `bolis upgrade`)",
                    report.current_version, report.target_version
                )
            } else {
                format!(
                    "bolis {} is up to date (latest {})",
                    report.current_version, report.target_version
                )
            };
            writeln_stdout(&line)?;
        }
    }
    Ok(())
}

fn perform_upgrade(
    source: &dyn ReleaseSource,
    options: &UpgradeOptions,
    current_version: &str,
    executable: &Path,
    target: &str,
) -> Result<UpgradeReport> {
    let requested_tag = options
        .version
        .as_deref()
        .map(str::trim)
        .map(normalize_tag)
        .filter(|tag| !tag.is_empty());
    let release = source.fetch_release(requested_tag.as_deref())?;
    let tag = release.tag_name.trim();
    if tag.is_empty() {
        return Err(io("github release tag is empty"));
    }
    let available = update_available(current_version, tag, requested_tag.is_some());
    let mut report = UpgradeReport {
        current_version: current_version.to_string(),
        target_version: tag.to_string(),
        update_available: available,
        upgraded: false,
        path: executable.to_string_lossy().to_string(),
    };
    if options.check || (!available && !options.force) {
        return Ok(report);
    }

    let archive_name = format!("bolis-{target}.tar.gz");
    let archive_asset = find_asset(&release, &archive_name).ok_or_else(|| {
        io(format!(
            "release {tag} has no asset {archive_name} for this platform"
        ))
    })?;
    let checksums_asset = find_asset(&release, CHECKSUMS_ASSET)
        .ok_or_else(|| io(format!("release {tag} lacks {CHECKSUMS_ASSET}")))?;
    let checksums = source.download(&checksums_asset.download_url, MAX_CHECKSUM_BYTES)?;
    let expected = parse_checksum(&checksums, &archive_name).ok_or_else(|| {
        io(format!(
            "{CHECKSUMS_ASSET} has no SHA-256 entry for {archive_name}"
        ))
    })?;
    let archive = source.download(&archive_asset.download_url, MAX_DOWNLOAD_BYTES)?;
    if archive.len() as u64 > MAX_DOWNLOAD_BYTES {
        return Err(io(format!(
            "release archive exceeds {MAX_DOWNLOAD_BYTES} byte limit"
        )));
    }
    let actual = sha256_hex(&archive).to_ascii_lowercase();
    if actual != expected {
        return Err(io(format!(
            "SHA-256 mismatch for {archive_name}: expected {expected}, got {actual}"
        )));
    }
    let binary = extract_binary(&archive, BINARY_NAME)?;
    replace_executable(executable, &binary)?;
    report.upgraded = true;
    Ok(report)
}

fn find_asset(release: &Release, name: &str) -> Option<ReleaseAsset> {
    release
        .assets
        .iter()
        .find(|asset| asset.name == name)
        .cloned()
}

fn normalize_tag(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('v') {
        trimmed.to_string()
    } else {
        format!("v{trimmed}")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Semver {
    major: u64,
    minor: u64,
    patch: u64,
    pre: Option<String>,
}

fn parse_semver(raw: &str) -> Option<Semver> {
    let trimmed = raw.trim();
    let without_v = trimmed.strip_prefix('v').unwrap_or(trimmed);
    let without_build = without_v.split('+').next()?;
    let (core, pre) = match without_build.split_once('-') {
        Some((core, pre)) => (core, Some(pre.to_string())),
        None => (without_build, None),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some(Semver {
        major,
        minor,
        patch,
        pre,
    })
}

fn compare_semver(a: &Semver, b: &Semver) -> Ordering {
    match (a.major, a.minor, a.patch).cmp(&(b.major, b.minor, b.patch)) {
        Ordering::Equal => match (&a.pre, &b.pre) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(left), Some(right)) => compare_prerelease(left, right),
        },
        other => other,
    }
}

fn compare_prerelease(a: &str, b: &str) -> Ordering {
    let mut left = a.split('.');
    let mut right = b.split('.');
    loop {
        match (left.next(), right.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(l), Some(r)) => {
                let ord = match (l.parse::<u64>(), r.parse::<u64>()) {
                    (Ok(ln), Ok(rn)) => ln.cmp(&rn),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    (Err(_), Err(_)) => l.cmp(r),
                };
                if ord != Ordering::Equal {
                    return ord;
                }
            }
        }
    }
}

fn update_available(current: &str, target: &str, explicit_target: bool) -> bool {
    let current_norm = normalize_tag(current);
    let target_norm = normalize_tag(target);
    if explicit_target {
        return current_norm != target_norm;
    }
    match (parse_semver(current), parse_semver(target)) {
        (Some(current_ver), Some(target_ver)) => {
            compare_semver(&target_ver, &current_ver) == Ordering::Greater
        }
        _ => current_norm != target_norm,
    }
}

fn parse_checksum(data: &[u8], filename: &str) -> Option<String> {
    let text = std::str::from_utf8(data).ok()?;
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        let digest = fields.next()?;
        let raw_name = fields.next()?;
        let name = raw_name.strip_prefix('*').unwrap_or(raw_name);
        let base_name = name.rsplit(['/', '\\']).next().unwrap_or(name);
        if base_name != filename {
            continue;
        }
        if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        return Some(digest.to_ascii_lowercase());
    }
    None
}

fn extract_binary(archive: &[u8], binary_name: &str) -> Result<Vec<u8>> {
    let decoder = GzDecoder::new(Cursor::new(archive));
    let limited = decoder.take(MAX_ARCHIVE_UNCOMPRESSED_BYTES);
    let mut archive = tar::Archive::new(limited);
    let entries = archive
        .entries()
        .map_err(|e| io(format!("cannot read release archive: {e}")))?;
    for entry in entries {
        let entry = entry.map_err(|e| io(format!("cannot read release archive: {e}")))?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let path = entry
            .path()
            .map_err(|e| io(format!("cannot read archive entry path: {e}")))?
            .into_owned();
        if !safe_archive_entry(&path, binary_name) {
            continue;
        }
        let mut data = Vec::new();
        let mut limited = entry.take(MAX_BINARY_BYTES + 1);
        limited.read_to_end(&mut data).map_err(|e| {
            io(format!(
                "cannot extract {binary_name} from release archive: {e}"
            ))
        })?;
        if data.len() as u64 > MAX_BINARY_BYTES {
            return Err(io(format!(
                "extracted binary exceeds {MAX_BINARY_BYTES} byte limit"
            )));
        }
        return Ok(data);
    }
    Err(io(format!(
        "release archive does not contain {binary_name}"
    )))
}

fn safe_archive_entry(path: &Path, binary_name: &str) -> bool {
    let mut has_normal = false;
    for component in path.components() {
        match component {
            Component::Normal(_) => has_normal = true,
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return false,
        }
    }
    has_normal && path.file_name().and_then(|name| name.to_str()) == Some(binary_name)
}

fn replace_executable(path: &Path, binary: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .ok_or_else(|| {
            io(format!(
                "executable has no parent directory: {}",
                path.display()
            ))
        })?;
    let existing = fs::metadata(path).ok();
    #[cfg(unix)]
    let permissions = {
        use std::os::unix::fs::PermissionsExt;
        let mut mode = existing
            .as_ref()
            .map(|meta| meta.permissions().mode() & 0o777)
            .unwrap_or(0o755);
        if mode & 0o100 == 0 {
            mode |= 0o755;
        }
        Some(fs::Permissions::from_mode(mode))
    };
    #[cfg(not(unix))]
    let permissions = existing.as_ref().map(|meta| meta.permissions());

    let mut temp = tempfile::Builder::new()
        .prefix(".bolis-upgrade-")
        .tempfile_in(parent)
        .map_err(|e| {
            io(format!(
                "cannot create temporary file in {}: {e}",
                parent.display()
            ))
        })?;
    temp.write_all(binary)
        .map_err(|e| io(format!("cannot write temporary executable: {e}")))?;
    temp.as_file_mut()
        .sync_all()
        .map_err(|e| io(format!("cannot sync temporary executable: {e}")))?;
    if let Some(permissions) = permissions {
        temp.as_file()
            .set_permissions(permissions)
            .map_err(|e| io(format!("cannot set executable permissions: {e}")))?;
    }
    temp.persist(path).map_err(|err| {
        io(format!(
            "cannot replace executable {}: {}",
            path.display(),
            err.error
        ))
    })?;
    Ok(())
}

struct GitHubClient {
    agent: ureq::Agent,
    token: Option<String>,
}

impl GitHubClient {
    fn new(token: Option<String>) -> Result<Self> {
        // The ring provider keeps the release build free of CMake and C++
        // toolchain requirements from the default aws-lc-rs backend.
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::Rustls)
            .unversioned_rustls_crypto_provider(provider)
            .build();
        let config = ureq::Agent::config_builder()
            .tls_config(tls)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(Some(REQUEST_TIMEOUT))
            .build();
        let agent: ureq::Agent = config.into();
        let token = token
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        Ok(Self { agent, token })
    }

    fn request(&self, url: &Url, limit: u64) -> Result<(u16, Vec<u8>)> {
        let mut current = url.clone();
        for hop in 0..=MAX_REDIRECTS {
            validate_url(&current)?;
            let mut request = self.agent.get(current.as_str());
            if let Some(token) = &self.token
                && current.host_str() == Some("api.github.com")
            {
                request = request.header("Authorization", format!("Bearer {token}"));
            }
            let mut response = request.call().map_err(|err| {
                io(format!(
                    "cannot request {}: {err}",
                    current.host_str().unwrap_or("remote host")
                ))
            })?;
            let status = response.status().as_u16();
            if matches!(status, 301 | 302 | 303 | 307 | 308) {
                if hop == MAX_REDIRECTS {
                    return Err(io("too many redirects"));
                }
                let location = response
                    .headers()
                    .get("location")
                    .and_then(|value| value.to_str().ok())
                    .ok_or_else(|| io("redirect response has no Location header"))?;
                current = current
                    .join(location)
                    .map_err(|err| io(format!("invalid redirect target: {err}")))?;
                continue;
            }
            if status == 200 {
                let body = response
                    .body_mut()
                    .with_config()
                    .limit(limit)
                    .read_to_vec()
                    .map_err(|err| io(format!("cannot read response body: {err}")))?;
                return Ok((status, body));
            }
            return Ok((status, Vec::new()));
        }
        Err(io("too many redirects"))
    }
}

impl ReleaseSource for GitHubClient {
    fn fetch_release(&self, tag: Option<&str>) -> Result<Release> {
        let mut url = Url::parse(API_BASE).map_err(|e| io(format!("invalid API base URL: {e}")))?;
        {
            let mut segments = url
                .path_segments_mut()
                .map_err(|_| io("cannot build GitHub API URL"))?;
            segments
                .pop_if_empty()
                .extend(["repos", OWNER, REPO, "releases"]);
            match tag {
                Some(tag) => {
                    segments.extend(["tags", tag]);
                }
                None => {
                    segments.push("latest");
                }
            }
        }
        let (status, body) = self.request(&url, MAX_API_BYTES)?;
        if status == 404 {
            return Err(io("github release not found (HTTP 404)"));
        }
        if status != 200 {
            return Err(io(format!("github releases API returned HTTP {status}")));
        }
        let payload: GhRelease = serde_json::from_slice(&body)
            .map_err(|err| io(format!("cannot decode github release response: {err}")))?;
        let assets = payload
            .assets
            .into_iter()
            .map(|asset| ReleaseAsset {
                name: asset.name,
                download_url: asset.browser_download_url,
            })
            .collect();
        Ok(Release {
            tag_name: payload.tag_name,
            assets,
        })
    }

    fn download(&self, raw_url: &str, limit: u64) -> Result<Vec<u8>> {
        let url = Url::parse(raw_url.trim())
            .map_err(|err| io(format!("invalid release asset URL: {err}")))?;
        let (status, body) = self.request(&url, limit)?;
        if status == 404 {
            return Err(io("release asset not found (HTTP 404)"));
        }
        if status != 200 {
            return Err(io(format!("asset download returned HTTP {status}")));
        }
        Ok(body)
    }
}

#[derive(Debug, Deserialize)]
struct GhRelease {
    #[serde(default)]
    tag_name: String,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Debug, Deserialize)]
struct GhAsset {
    #[serde(default)]
    name: String,
    #[serde(default)]
    browser_download_url: String,
}

fn validate_url(url: &Url) -> Result<()> {
    if url.scheme() != "https" {
        return Err(io(format!("refusing non-HTTPS URL {url}")));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(io(format!("refusing URL with credentials {url}")));
    }
    if url.port().is_some() {
        return Err(io(format!("refusing URL with explicit port {url}")));
    }
    let host = url
        .host_str()
        .map(str::to_ascii_lowercase)
        .ok_or_else(|| io(format!("refusing URL without host {url}")))?;
    if !ALLOWED_HOSTS.contains(&host.as_str()) {
        return Err(io(format!("refusing untrusted host {host:?}")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;

    const REPOSITORY: &str = "JLugagne/bolis";
    const TARGET: &str = "x86_64-unknown-linux-gnu";

    fn make_archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut tar_bytes = Vec::new();
        {
            let mut builder = tar::Builder::new(&mut tar_bytes);
            for (name, data) in entries {
                let mut header = tar::Header::new_gnu();
                header.set_size(data.len() as u64);
                header.set_mode(0o755);
                header.set_cksum();
                builder
                    .append_data(&mut header, name, Cursor::new(data))
                    .unwrap();
            }
            builder.finish().unwrap();
        }
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(&tar_bytes).unwrap();
        encoder.finish().unwrap()
    }

    struct MockSource {
        release: Release,
        files: HashMap<String, Vec<u8>>,
        requested_tags: RefCell<Vec<Option<String>>>,
        downloads: RefCell<Vec<String>>,
    }

    impl MockSource {
        fn new(tag: &str, binary: &[u8]) -> Self {
            let archive_name = format!("bolis-{TARGET}.tar.gz");
            let archive = make_archive(&[(BINARY_NAME, binary)]);
            let checksums = format!("{}  {archive_name}\n", sha256_hex(&archive));
            let checksum_url =
                format!("https://github.com/{REPOSITORY}/releases/download/{tag}/SHA256SUMS");
            let archive_url =
                format!("https://github.com/{REPOSITORY}/releases/download/{tag}/{archive_name}");
            let mut files = HashMap::new();
            files.insert(checksum_url.clone(), checksums.into_bytes());
            files.insert(archive_url.clone(), archive);
            Self {
                release: Release {
                    tag_name: tag.to_string(),
                    assets: vec![
                        ReleaseAsset {
                            name: "SHA256SUMS".to_string(),
                            download_url: checksum_url,
                        },
                        ReleaseAsset {
                            name: archive_name,
                            download_url: archive_url,
                        },
                    ],
                },
                files,
                requested_tags: RefCell::new(Vec::new()),
                downloads: RefCell::new(Vec::new()),
            }
        }

        fn checksum_url(&self) -> String {
            self.release.assets[0].download_url.clone()
        }

        fn archive_url(&self) -> String {
            self.release.assets[1].download_url.clone()
        }
    }

    impl ReleaseSource for MockSource {
        fn fetch_release(&self, tag: Option<&str>) -> Result<Release> {
            self.requested_tags
                .borrow_mut()
                .push(tag.map(str::to_string));
            Ok(self.release.clone())
        }

        fn download(&self, url: &str, limit: u64) -> Result<Vec<u8>> {
            self.downloads.borrow_mut().push(url.to_string());
            let bytes = self
                .files
                .get(url)
                .ok_or_else(|| io("missing mock download"))?;
            if bytes.len() as u64 > limit {
                return Err(io("mock download exceeds limit"));
            }
            Ok(bytes.clone())
        }
    }

    fn options(check: bool, version: Option<&str>, force: bool) -> UpgradeOptions {
        UpgradeOptions {
            check,
            version: version.map(str::to_string),
            force,
        }
    }

    // @test(CLI-UPGRADE-001.S1#8f1c51bd)
    #[test]
    fn upgrade_downloads_verifies_and_replaces_executable() {
        let temp = tempfile::TempDir::new().unwrap();
        let exe = temp.path().join("bolis");
        fs::write(&exe, b"old binary").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&exe, fs::Permissions::from_mode(0o750)).unwrap();
        }
        let source = MockSource::new("v0.1.3", b"new binary");
        let report =
            perform_upgrade(&source, &options(false, None, false), "0.1.2", &exe, TARGET).unwrap();
        assert_eq!(
            report,
            UpgradeReport {
                current_version: "0.1.2".to_string(),
                target_version: "v0.1.3".to_string(),
                update_available: true,
                upgraded: true,
                path: exe.to_string_lossy().to_string(),
            }
        );
        assert_eq!(fs::read(&exe).unwrap(), b"new binary");
        assert_eq!(source.downloads.borrow().len(), 2);
        assert_eq!(source.downloads.borrow()[0], source.checksum_url());
        assert_eq!(source.downloads.borrow()[1], source.archive_url());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&exe).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o750);
        }
    }

    // @test(CLI-UPGRADE-001.S2#78d205bb)
    #[test]
    fn up_to_date_without_force_skips_downloads_and_force_reinstalls() {
        let temp = tempfile::TempDir::new().unwrap();
        let exe = temp.path().join("bolis");
        fs::write(&exe, b"old binary").unwrap();
        let source = MockSource::new("v0.1.3", b"new binary");
        let report =
            perform_upgrade(&source, &options(false, None, false), "0.1.3", &exe, TARGET).unwrap();
        assert!(!report.update_available);
        assert!(!report.upgraded);
        assert!(source.downloads.borrow().is_empty());
        assert_eq!(fs::read(&exe).unwrap(), b"old binary");

        let report =
            perform_upgrade(&source, &options(false, None, true), "0.1.3", &exe, TARGET).unwrap();
        assert!(report.upgraded);
        assert_eq!(fs::read(&exe).unwrap(), b"new binary");
        assert_eq!(source.downloads.borrow().len(), 2);
    }

    // @test(CLI-UPGRADE-001.S3#d1ce75c9)
    #[test]
    fn check_reports_update_without_download_or_write() {
        let temp = tempfile::TempDir::new().unwrap();
        let exe = temp.path().join("bolis");
        fs::write(&exe, b"old binary").unwrap();
        let source = MockSource::new("v0.1.3", b"new binary");
        let report =
            perform_upgrade(&source, &options(true, None, false), "0.1.2", &exe, TARGET).unwrap();
        assert!(report.update_available);
        assert!(!report.upgraded);
        assert!(source.downloads.borrow().is_empty());
        assert_eq!(fs::read(&exe).unwrap(), b"old binary");
    }

    // @test(CLI-UPGRADE-001.S4#21acc47c)
    #[test]
    fn explicit_version_selects_tag_and_installs_it() {
        let temp = tempfile::TempDir::new().unwrap();
        let exe = temp.path().join("bolis");
        fs::write(&exe, b"old binary").unwrap();
        let source = MockSource::new("v0.1.1", b"older binary");
        let report = perform_upgrade(
            &source,
            &options(false, Some("0.1.1"), false),
            "0.1.2",
            &exe,
            TARGET,
        )
        .unwrap();
        assert_eq!(
            source.requested_tags.borrow().as_slice(),
            &[Some("v0.1.1".to_string())]
        );
        assert!(report.update_available);
        assert!(report.upgraded);
        assert_eq!(fs::read(&exe).unwrap(), b"older binary");
    }

    // @test(CLI-UPGRADE-001.E1#f826b284)
    #[test]
    fn checksum_mismatch_leaves_executable_unchanged() {
        let temp = tempfile::TempDir::new().unwrap();
        let exe = temp.path().join("bolis");
        fs::write(&exe, b"old binary").unwrap();
        let mut source = MockSource::new("v0.1.3", b"new binary");
        let archive_name = format!("bolis-{TARGET}.tar.gz");
        let checksum_url = source.checksum_url();
        source.files.insert(
            checksum_url,
            format!("{}  {archive_name}\n", "0".repeat(64)).into_bytes(),
        );
        let err = perform_upgrade(&source, &options(false, None, false), "0.1.2", &exe, TARGET)
            .unwrap_err();
        assert!(err.to_string().contains("SHA-256 mismatch"));
        assert_eq!(fs::read(&exe).unwrap(), b"old binary");
    }

    // @test(CLI-UPGRADE-001.E1#f826b284)
    #[test]
    fn missing_checksums_asset_or_entry_is_rejected() {
        let temp = tempfile::TempDir::new().unwrap();
        let exe = temp.path().join("bolis");
        fs::write(&exe, b"old binary").unwrap();

        let mut source = MockSource::new("v0.1.3", b"new binary");
        source
            .release
            .assets
            .retain(|asset| asset.name != "SHA256SUMS");
        let err = perform_upgrade(&source, &options(false, None, false), "0.1.2", &exe, TARGET)
            .unwrap_err();
        assert!(err.to_string().contains("lacks SHA256SUMS"));

        let mut source = MockSource::new("v0.1.3", b"new binary");
        let checksum_url = source.checksum_url();
        source.files.insert(checksum_url, b"".to_vec());
        let err = perform_upgrade(&source, &options(false, None, false), "0.1.2", &exe, TARGET)
            .unwrap_err();
        assert!(err.to_string().contains("no SHA-256 entry"));
        assert_eq!(fs::read(&exe).unwrap(), b"old binary");
    }

    #[test]
    fn parse_checksum_accepts_binary_marker_and_basename() {
        let digest = "a".repeat(64);
        let text = format!("{digest} *dist/bolis-x86_64-unknown-linux-gnu.tar.gz\n");
        assert_eq!(
            parse_checksum(text.as_bytes(), "bolis-x86_64-unknown-linux-gnu.tar.gz"),
            Some(digest)
        );
        let invalid = format!("not-a-digest  bolis-{TARGET}.tar.gz\n");
        assert_eq!(
            parse_checksum(invalid.as_bytes(), &format!("bolis-{TARGET}.tar.gz")),
            None
        );
    }

    #[test]
    fn extract_binary_reads_tar_gz_and_rejects_unsafe_paths() {
        let archive = make_archive(&[("dir/other", b"nope"), ("bolis", b"payload")]);
        assert_eq!(extract_binary(&archive, "bolis").unwrap(), b"payload");

        let missing = make_archive(&[("other", b"nope")]);
        let err = extract_binary(&missing, "bolis").unwrap_err();
        assert!(err.to_string().contains("does not contain bolis"));

        assert!(!safe_archive_entry(Path::new("../bolis"), "bolis"));
        assert!(!safe_archive_entry(Path::new("/bolis"), "bolis"));
        assert!(!safe_archive_entry(Path::new("other"), "bolis"));
        assert!(safe_archive_entry(Path::new("dir/bolis"), "bolis"));
    }

    #[test]
    fn semver_and_tag_handling() {
        assert_eq!(normalize_tag(" 0.2.0 "), "v0.2.0");
        assert_eq!(normalize_tag("v0.2.0"), "v0.2.0");
        assert!(update_available("0.1.2", "v0.1.3", false));
        assert!(!update_available("0.1.3", "v0.1.3", false));
        assert!(!update_available("0.1.3", "v0.1.2", false));
        assert!(!update_available("0.2.0-rc.1", "v0.2.0-rc.1", false));
        assert!(update_available("0.2.0-rc.1", "v0.2.0", false));
        assert!(!update_available("0.1.2", "v0.1.2", true));
        assert!(update_available("0.1.2", "v0.1.1", true));
    }

    // @test(CLI-UPGRADE-001.E2#60aa3839)
    #[test]
    fn url_validation_requires_https_and_trusted_host() {
        assert!(validate_url(&Url::parse("https://api.github.com/repos").unwrap()).is_ok());
        assert!(validate_url(&Url::parse("http://github.com/a").unwrap()).is_err());
        assert!(validate_url(&Url::parse("https://evil.example/a").unwrap()).is_err());
        assert!(validate_url(&Url::parse("https://api.github.com:444/a").unwrap()).is_err());
        assert!(validate_url(&Url::parse("https://user:pass@api.github.com/a").unwrap()).is_err());
    }
}
