//! Release selection, bounded downloads and update scripts can be exercised
//! offline. Windows transport and process creation live in platform/windows.
use super::{DataError, Result};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::time::{Duration, Instant};

mod notes;

pub const REPOSITORY: &str = "HBLADEH/velo-launcher";
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
const PORTABLE_ARCHIVE: &str = "velo-rust-x64-portable.zip";
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    numbers: [i64; 3],
    pre: Vec<String>,
}
impl Version {
    pub fn parse(text: &str) -> Result<Self> {
        let text = text
            .trim()
            .strip_prefix('v')
            .or_else(|| text.trim().strip_prefix('V'))
            .unwrap_or(text.trim());
        let text = text.split('+').next().unwrap_or("");
        let (core, pre) = text
            .split_once('-')
            .map_or((text, None), |(a, b)| (a, Some(b)));
        let parts: Vec<_> = core.split('.').collect();
        if parts.is_empty() || parts.len() > 3 || pre.is_some_and(str::is_empty) {
            return Err(fail("parse update version"));
        }
        let mut numbers = [0; 3];
        for (i, part) in parts.iter().enumerate() {
            numbers[i] = part
                .parse::<i64>()
                .ok()
                .filter(|v| *v >= 0)
                .ok_or_else(|| fail("parse update version"))?;
        }
        let pre: Vec<_> = pre.map_or_else(Vec::new, |p| p.split('.').map(str::to_owned).collect());
        if pre.iter().any(String::is_empty) {
            return Err(fail("parse update version"));
        }
        Ok(Self { numbers, pre })
    }
    pub fn compare(&self, other: &Self) -> Ordering {
        let core = self.numbers.cmp(&other.numbers);
        if core != Ordering::Equal {
            return core;
        }
        match (self.pre.is_empty(), other.pre.is_empty()) {
            (true, false) => return Ordering::Greater,
            (false, true) => return Ordering::Less,
            _ => {}
        }
        for (a, b) in self.pre.iter().zip(&other.pre) {
            let order = match (a.parse::<i64>(), b.parse::<i64>()) {
                (Ok(a), Ok(b)) => a.cmp(&b),
                (Ok(_), Err(_)) => Ordering::Less,
                (Err(_), Ok(_)) => Ordering::Greater,
                _ => a.cmp(b),
            };
            if order != Ordering::Equal {
                return order;
            }
        }
        self.pre.len().cmp(&other.pre.len())
    }
}
#[derive(Default, Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Asset {
    pub name: String,
    #[serde(rename = "browser_download_url")]
    pub url: String,
    pub size: u64,
}
#[derive(Default, Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Release {
    pub tag_name: String,
    pub body: String,
    pub draft: bool,
    pub published_at: String,
    pub assets: Vec<Asset>,
}
#[derive(Default, Clone)]
pub struct Info {
    pub release: Option<Release>,
    pub portable: Option<Asset>,
    pub installer: Option<Asset>,
    pub manual_update: Option<String>,
    pub checksum: Option<Asset>,
}
pub struct Response<R> {
    pub status: u32,
    pub headers: BTreeMap<String, String>,
    pub body: R,
}
pub trait Transport {
    type Body: Read;
    fn get(&mut self, url: &str, cancelled: &AtomicBool) -> Result<Response<Self::Body>>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadProgress {
    Transfer {
        received: u64,
        total: Option<NonZeroU64>,
    },
    Verifying,
}

pub struct Client<T> {
    pub transport: T,
    pub api: String,
    pub web: String,
    pub portable: String,
    pub installer: String,
    manual_portable: bool,
    retry: Option<Instant>,
}
impl<T: Transport> Client<T> {
    pub fn prototype(transport: T) -> Self {
        Self {
            transport,
            api: "https://api.github.com".into(),
            web: "https://github.com".into(),
            portable: "velo-slint.exe".into(),
            installer: "velo-slint-x64-installer.exe".into(),
            manual_portable: false,
            retry: None,
        }
    }
    pub fn for_build(transport: T) -> Self {
        let mut client = Self::prototype(transport);
        if cfg!(feature = "product") {
            let suffix = if cfg!(feature = "renderer-femtovg") {
                "-femtovg"
            } else {
                ""
            };
            client.portable = format!("velo-rust{suffix}.exe");
            client.installer = format!("velo-rust{suffix}-x64-installer.exe");
        }
        client
    }
    pub fn for_portable(transport: T) -> Self {
        let mut client = Self::for_build(transport);
        client.manual_portable = true;
        client
    }
    fn bytes(&mut self, url: &str, limit: usize, cancel: &AtomicBool) -> Result<Vec<u8>> {
        let response = self.transport.get(url, cancel)?;
        if response.status != 200 {
            return Err(fail("read update server response"));
        }
        bounded(response.body, limit, cancel)
    }
    pub fn check(&mut self, current: &str, cancel: &AtomicBool) -> Result<Info> {
        let mut feed = self.retry.is_some_and(|at| Instant::now() < at);
        let mut releases = Vec::new();
        if !feed {
            let response = self.transport.get(
                &format!("{}/repos/{REPOSITORY}/releases?per_page=20", self.api),
                cancel,
            )?;
            if response.status == 429 || response.status == 403 {
                let body = bounded(response.body, 65536, cancel)?;
                if response.status == 429
                    || response
                        .headers
                        .get("x-ratelimit-remaining")
                        .is_some_and(|v| v == "0")
                    || String::from_utf8_lossy(&body)
                        .to_lowercase()
                        .contains("rate limit")
                {
                    let delay = response
                        .headers
                        .get("retry-after")
                        .and_then(|v| v.parse::<u64>().ok())
                        .filter(|d| *d <= 86400)
                        .unwrap_or(300);
                    self.retry = Some(Instant::now() + Duration::from_secs(delay));
                    feed = true;
                } else {
                    return Err(fail("check update permissions"));
                }
            } else if response.status != 200 {
                return Err(fail("check update server"));
            } else {
                releases = serde_json::from_slice(&bounded(response.body, 4 << 20, cancel)?)
                    .map_err(|e| DataError::new("parse update releases", e))?;
            }
        }
        if feed {
            releases = public_releases(
                &self.bytes(
                    &format!("{}/{REPOSITORY}/releases.atom", self.web),
                    4 << 20,
                    cancel,
                )?,
                &self.web,
            )?;
        }
        let current = Version::parse(current)?;
        let mut candidates = Vec::new();
        for release in releases {
            let Ok(version) = Version::parse(&release.tag_name) else {
                continue;
            };
            if !release.draft && version.compare(&current) == Ordering::Greater {
                candidates.push((version, release));
            }
        }
        candidates.sort_by(|(a, _), (b, _)| b.compare(a));
        for (_, mut release) in candidates {
            if feed {
                let tag = &release.tag_name;
                if !safe_segment(tag) {
                    return Err(fail("read release tag"));
                }
                release.assets = public_assets(
                    &self.bytes(
                        &format!("{}/{REPOSITORY}/releases/expanded_assets/{tag}", self.web),
                        4 << 20,
                        cancel,
                    )?,
                    &self.web,
                    tag,
                );
            }
            let find = |name: &str| release.assets.iter().find(|a| a.name == name).cloned();
            let (portable, installer, manual_update) = if self.manual_portable {
                if !safe_segment(&release.tag_name) || find(PORTABLE_ARCHIVE).is_none() {
                    continue;
                }
                let page = format!(
                    "{}/{REPOSITORY}/releases/tag/{}",
                    self.web, release.tag_name
                );
                (None, None, Some(page))
            } else {
                let portable = find(&self.portable);
                let installer = find(&self.installer);
                // Older Go releases can have higher versions than early Rust builds.
                if portable.is_none() && installer.is_none() {
                    continue;
                }
                (portable, installer, None)
            };
            if !feed {
                release.body = notes::markdown(&release.body);
            }
            return Ok(Info {
                portable,
                installer,
                manual_update,
                checksum: find("SHA256SUMS.txt"),
                release: Some(release),
            });
        }
        Ok(Info::default())
    }
    pub fn download(
        &mut self,
        info: &Info,
        directory: &Path,
        portable: bool,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(DownloadProgress),
    ) -> Result<(PathBuf, String)> {
        let checksum = info
            .checksum
            .as_ref()
            .ok_or_else(|| fail("require update checksum"))?;
        let asset = (if portable {
            &info.portable
        } else {
            &info.installer
        })
        .as_ref()
        .ok_or_else(|| fail("require matching Rust update artifact"))?;
        if !safe_segment(&asset.name) {
            return Err(fail("validate update filename"));
        }
        let sums = checksums(&self.bytes(&checksum.url, 1 << 20, cancel)?);
        let expected = sums
            .get(&asset.name)
            .ok_or_else(|| fail("find update checksum"))?;
        std::fs::create_dir_all(directory)
            .map_err(|e| DataError::new("create update directory", e))?;
        let mut file = tempfile::Builder::new()
            .prefix(".update-")
            .tempfile_in(directory)
            .map_err(|e| DataError::new("create update download", e))?;
        let response = self.transport.get(&asset.url, cancel)?;
        if response.status != 200 {
            return Err(fail("download update"));
        }
        let total = response
            .headers
            .get("content-length")
            .and_then(|v| v.parse::<u64>().ok())
            .and_then(NonZeroU64::new)
            .or_else(|| NonZeroU64::new(asset.size));
        let mut reader = response.body;
        let mut hash = Sha256::new();
        let mut buffer = [0u8; 65536];
        let mut done = 0u64;
        let mut last_report = None;
        progress(DownloadProgress::Transfer {
            received: done,
            total,
        });
        loop {
            check_cancel(cancel)?;
            let count = reader
                .read(&mut buffer)
                .map_err(|e| DataError::new("read update download", e))?;
            if count == 0 {
                break;
            }
            done += count as u64;
            if done > 256 << 20 {
                return Err(fail("limit update download"));
            }
            file.write_all(&buffer[..count])
                .map_err(|e| DataError::new("write update download", e))?;
            hash.update(&buffer[..count]);
            if last_report.is_none_or(|time: Instant| time.elapsed() >= Duration::from_millis(100))
            {
                progress(DownloadProgress::Transfer {
                    received: done,
                    total,
                });
                last_report = Some(Instant::now());
            }
        }
        progress(DownloadProgress::Verifying);
        let actual: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if &actual != expected || total.is_some_and(|total| done != total.get()) {
            return Err(fail("verify update SHA-256"));
        }
        check_cancel(cancel)?;
        file.as_file()
            .sync_all()
            .map_err(|e| DataError::new("flush update download", e))?;
        let temporary = file.into_temp_path();
        let destination = directory.join(&asset.name);
        crate::atomic_file::move_file(&temporary, &destination, true)
            .map_err(|e| DataError::new("commit verified update", e))?;
        Ok((destination, actual))
    }
}
fn fail(operation: &'static str) -> DataError {
    DataError::new(operation, "update unavailable or invalid")
}
pub fn check_cancel(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(AtomicOrdering::Acquire) {
        Err(fail("cancel update"))
    } else {
        Ok(())
    }
}
fn bounded(reader: impl Read, limit: usize, cancel: &AtomicBool) -> Result<Vec<u8>> {
    check_cancel(cancel)?;
    let mut bytes = Vec::new();
    reader
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| DataError::new("read update response", e))?;
    check_cancel(cancel)?;
    if bytes.len() > limit {
        return Err(fail("limit update response"));
    }
    Ok(bytes)
}
fn safe_segment(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', '\0', '?', '#', ':', '"', '<', '>', '|'])
}
pub fn checksums(bytes: &[u8]) -> BTreeMap<String, String> {
    String::from_utf8_lossy(bytes)
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let hash = parts.next()?;
            if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            let name = parts
                .next()?
                .trim_start_matches('*')
                .trim_start_matches("./");
            let name = name.rsplit(['/', '\\']).next()?;
            safe_segment(name).then(|| (name.to_owned(), hash.to_lowercase()))
        })
        .collect()
}
fn public_releases(bytes: &[u8], web: &str) -> Result<Vec<Release>> {
    #[derive(Deserialize)]
    struct Feed {
        #[serde(default)]
        entry: Vec<Entry>,
    }
    #[derive(Deserialize)]
    struct Entry {
        #[serde(default)]
        link: Vec<Link>,
        #[serde(default)]
        updated: String,
        #[serde(default)]
        content: String,
    }
    #[derive(Deserialize)]
    struct Link {
        #[serde(rename = "@href")]
        href: String,
    }
    let feed: Feed = quick_xml::de::from_reader(bytes)
        .map_err(|e| DataError::new("parse public release feed", e))?;
    let prefix = format!("{web}/{REPOSITORY}/releases/tag/");
    Ok(feed
        .entry
        .into_iter()
        .filter_map(|entry| {
            let tag = entry
                .link
                .iter()
                .find_map(|link| link.href.strip_prefix(&prefix))?;
            if !safe_segment(tag) {
                return None;
            }
            Some(Release {
                tag_name: tag.into(),
                body: notes::html(&entry.content),
                published_at: entry.updated,
                ..Release::default()
            })
        })
        .collect())
}
fn public_assets(bytes: &[u8], web: &str, tag: &str) -> Vec<Asset> {
    let mut reader = quick_xml::Reader::from_reader(bytes);
    reader.config_mut().check_end_names = false;
    let prefix = format!("/{REPOSITORY}/releases/download/{tag}/");
    let mut assets = Vec::new();
    loop {
        match reader.read_event() {
            Ok(quick_xml::events::Event::Start(e) | quick_xml::events::Event::Empty(e))
                if e.name().as_ref() == b"a" =>
            {
                for attr in e
                    .attributes()
                    .flatten()
                    .filter(|a| a.key.as_ref() == b"href")
                {
                    if let Ok(url) = attr.decoded_and_normalized_value(
                        quick_xml::XmlVersion::Implicit1_0,
                        reader.decoder(),
                    ) {
                        let relative = url.strip_prefix(web).unwrap_or(&url);
                        if let Some(name) =
                            relative.strip_prefix(&prefix).filter(|n| safe_segment(n))
                        {
                            assets.push(Asset {
                                name: name.into(),
                                url: format!("{web}{relative}"),
                                size: 0,
                            });
                        }
                    }
                }
            }
            Ok(quick_xml::events::Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    assets
}

fn literal(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

pub(crate) fn install_failure_file(target: &Path) -> String {
    let path = target.as_os_str().to_ascii_lowercase();
    let key = Sha256::digest(path.as_encoded_bytes());
    format!("install-failure-{key:x}.txt")
}

pub(crate) fn install_failure_message(status: &str) -> Option<String> {
    let detail = install_failure_detail(status)?;
    Some(match status.trim() {
        "cancelled" | "restart" => detail,
        _ => format!("上一轮更新未完成，{detail}"),
    })
}

pub fn install_failure_detail(status: &str) -> Option<String> {
    let message = match status.trim() {
        "cancelled" => "已取消管理员授权，当前版本未更改。",
        "wait-for-exit" => "Velo 未能退出。请从托盘退出后重试。",
        "verify-download" => "安装前无法校验更新文件。请重新下载。",
        "replace-executable" => "无法替换程序文件。请检查目录权限和文件占用。",
        "start-installer" => "无法启动安装器。请确认 Windows 管理员提示，或手动运行官方安装包。",
        "missing-installer-exit-code" => "无法确认安装结果。请检查版本，或手动运行官方安装包。",
        "restart" => "安装完成后未能自动打开 Velo。请从开始菜单手动打开并检查版本。",
        status => {
            let code = status
                .strip_prefix("installer-exit:")?
                .parse::<i32>()
                .ok()?;
            let hint = match code {
                32 => "安装需要恢复，请退出 Velo 并手动运行官方安装包。",
                33 => "另一个安装器正在运行，请等它退出后重试。",
                34 => "请使用本地 NTFS 或 ReFS 的普通安装目录。",
                35 => {
                    "安装目录或其上级目录的所有权、权限或路径不符合要求。请运行官方安装包并选择受保护的安装位置，例如 Program Files 下的目录。"
                }
                36 => "程序文件仍被占用，请从托盘退出 Velo 后重试。",
                _ => "请手动运行官方安装包查看详细提示。",
            };
            return Some(format!("安装器错误 {code}。{hint}"));
        }
    };
    Some(message.into())
}

pub fn script(
    target: &Path,
    source: &Path,
    portable: bool,
    sha256: &str,
    pid: u32,
    arguments: &[String],
) -> String {
    let args = arguments
        .iter()
        .map(|s| literal(s))
        .collect::<Vec<_>>()
        .join(", ");
    let install_args = if portable {
        "$null".into()
    } else {
        let directory = target.parent().unwrap_or(Path::new("")).display();
        literal(&format!("/S /D={directory}"))
    };
    let mut lines = vec![
        "param([int]$ProgressPid = 0)".into(),
        "$ErrorActionPreference = 'Stop'".into(),
        format!("$veloTarget = {}", literal(&target.to_string_lossy())),
        format!("$veloSource = {}", literal(&source.to_string_lossy())),
        format!("$veloArguments = @({args})"),
        format!("$veloFailureName = '{}'", install_failure_file(target)),
        format!("$veloParentPid = {pid}"),
        format!("$veloExpected = {}", literal(sha256)),
        format!("$veloInstallArgs = {install_args}"),
    ];
    lines.extend(
        include_str!("../../windows/app-update.ps1")
            .lines()
            .map(str::to_owned),
    );
    lines.join("\r\n") + "\r\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::io::Cursor;
    struct Fake {
        responses: VecDeque<(u32, Vec<u8>, BTreeMap<String, String>)>,
        urls: Vec<String>,
    }
    impl Transport for Fake {
        type Body = Cursor<Vec<u8>>;
        fn get(&mut self, url: &str, cancel: &AtomicBool) -> Result<Response<Self::Body>> {
            check_cancel(cancel)?;
            self.urls.push(url.into());
            let (status, body, headers) = self
                .responses
                .pop_front()
                .ok_or_else(|| fail("unexpected HTTP request"))?;
            Ok(Response {
                status,
                body: Cursor::new(body),
                headers,
            })
        }
    }
    fn client(responses: Vec<(u32, Vec<u8>, BTreeMap<String, String>)>) -> Client<Fake> {
        Client::prototype(Fake {
            responses: responses.into(),
            urls: Vec::new(),
        })
    }
    fn response(status: u32, body: &[u8]) -> (u32, Vec<u8>, BTreeMap<String, String>) {
        (status, body.to_vec(), BTreeMap::new())
    }
    #[test]
    fn release_selection_includes_prereleases_and_rate_limit_feed_stays_on_its_repo() {
        let cancel = AtomicBool::new(false);
        let data = br#"[{"tag_name":"v9.0.0","draft":true},{"tag_name":"v0.10.0-beta.11","assets":[{"name":"velo-slint.exe","browser_download_url":"https://example.test/new"}]},{"tag_name":"0.9.99"}]"#;
        let info = client(vec![response(200, data)])
            .check("0.9.11", &cancel)
            .unwrap();
        assert_eq!(info.release.unwrap().tag_name, "v0.10.0-beta.11");
        assert!(info.portable.is_some());
        let feed = br#"<feed xmlns="http://www.w3.org/2005/Atom"><entry><link href="https://github.com/HBLADEH/velo-launcher/releases/tag/v0.10.0"/><updated>2026-11-03</updated><content type="html">&lt;p&gt;Changes&lt;/p&gt;</content></entry><entry><link href="https://evil.test/HBLADEH/velo-launcher/releases/tag/v99"/></entry></feed>"#;
        let assets = br#"<div><a href="/HBLADEH/velo-launcher/releases/download/v0.10.0/velo-slint.exe">binary</a><a href="https://evil.test/HBLADEH/velo-launcher/releases/download/v0.10.0/SHA256SUMS.txt">bad</a><a href="/other/repo/releases/download/v0.10.0/SHA256SUMS.txt">bad</a></div>"#;
        let mut c = client(vec![
            response(429, b"rate limit"),
            response(200, feed),
            response(200, assets),
            response(200, feed),
            response(200, assets),
        ]);
        for _ in 0..2 {
            let info = c.check("0.9.11", &cancel).unwrap();
            assert_eq!(info.release.unwrap().tag_name, "v0.10.0");
            assert!(info.portable.is_some());
            assert!(info.checksum.is_none());
        }
        assert_eq!(
            c.transport
                .urls
                .iter()
                .filter(|url| url.contains("api.github"))
                .count(),
            1
        );
    }
    #[test]
    fn rust_versions_ignore_legacy_go_and_keep_the_matching_renderer() {
        let cancel = AtomicBool::new(false);
        let data = br#"[
            {"tag_name":"v0.9.11","assets":[{"name":"velo-launcher.exe"},{"name":"velo-launcher-amd64-installer.exe"}]},
            {"tag_name":"0.3.0","assets":[{"name":"velo-rust-femtovg-x64-installer.exe"}]},
            {"tag_name":"0.2.0","assets":[{"name":"velo-rust-x64-installer.exe"},{"name":"SHA256SUMS.txt"}]},
            {"tag_name":"0.1.0","assets":[{"name":"velo-rust-x64-installer.exe"}]}
        ]"#;
        let mut software = client(vec![response(200, data), response(200, data)]);
        software.portable = "velo-rust.exe".into();
        software.installer = "velo-rust-x64-installer.exe".into();
        let info = software.check("0.1.0", &cancel).unwrap();
        assert_eq!(info.release.unwrap().tag_name, "0.2.0");
        assert!(info.checksum.is_some());
        assert!(software.check("0.2.0", &cancel).unwrap().release.is_none());

        let mut alternate = client(vec![response(200, data)]);
        alternate.portable = "velo-rust-femtovg.exe".into();
        alternate.installer = "velo-rust-femtovg-x64-installer.exe".into();
        assert_eq!(
            alternate
                .check("0.1.0", &cancel)
                .unwrap()
                .release
                .unwrap()
                .tag_name,
            "0.3.0"
        );
        if cfg!(feature = "product") {
            let actual = Client::for_build(alternate.transport);
            assert_eq!(
                actual.installer,
                if cfg!(feature = "renderer-femtovg") {
                    "velo-rust-femtovg-x64-installer.exe"
                } else {
                    "velo-rust-x64-installer.exe"
                }
            );
        }
    }
    #[test]
    fn prefixed_rust_release_keeps_renderer_when_legacy_alias_is_first() {
        let cancel = AtomicBool::new(false);
        let data = br#"[{"tag_name":"v0.10.0","assets":[
            {"name":"velo-launcher-amd64-installer.exe"},
            {"name":"velo-rust-x64-installer.exe"},
            {"name":"velo-rust-femtovg-x64-installer.exe"},
            {"name":"SHA256SUMS.txt"}
        ]}]"#;
        for installer in [
            "velo-rust-x64-installer.exe",
            "velo-rust-femtovg-x64-installer.exe",
        ] {
            let mut client = client(vec![response(200, data)]);
            client.installer = installer.into();
            let info = client.check("0.1.0", &cancel).unwrap();
            assert_eq!(info.release.unwrap().tag_name, "v0.10.0");
            assert_eq!(info.installer.unwrap().name, installer);
            assert!(info.checksum.is_some());
            assert!(info.portable.is_none());
        }
    }
    #[test]
    fn portable_archive_offers_only_the_versioned_release_page() {
        let cancel = AtomicBool::new(false);
        let data = br#"[
            {"tag_name":"v0.14.1","assets":[{"name":"velo-rust-x64-installer.exe"}]},
            {"tag_name":"v0.14.0","assets":[{"name":"velo-rust-x64-portable.zip"},
                {"name":"velo-rust-x64-installer.exe"},{"name":"SHA256SUMS.txt"}]}
        ]"#;
        let mut client = Client::for_portable(client(vec![response(200, data)]).transport);
        let info = client.check("v0.13.3", &cancel).unwrap();
        assert_eq!(info.release.as_ref().unwrap().tag_name, "v0.14.0");
        assert_eq!(
            info.manual_update.as_deref(),
            Some("https://github.com/HBLADEH/velo-launcher/releases/tag/v0.14.0")
        );
        assert!(info.installer.is_none() && info.portable.is_none());
        let directory = tempfile::tempdir().unwrap();
        for portable in [false, true] {
            assert!(
                client
                    .download(&info, directory.path(), portable, &cancel, &mut |_| {})
                    .is_err()
            );
        }
    }

    #[test]
    fn rust_feed_fallback_continues_past_higher_legacy_versions() {
        let cancel = AtomicBool::new(false);
        let feed = br#"<feed xmlns="http://www.w3.org/2005/Atom"><entry><link href="https://github.com/HBLADEH/velo-launcher/releases/tag/v0.9.11"/></entry><entry><link href="https://github.com/HBLADEH/velo-launcher/releases/tag/0.2.0"/></entry></feed>"#;
        let legacy = br#"<a href="/HBLADEH/velo-launcher/releases/download/v0.9.11/velo-launcher.exe">Go</a>"#;
        let rust = br#"<a href="/HBLADEH/velo-launcher/releases/download/0.2.0/velo-rust-x64-installer.exe">Rust</a><a href="/HBLADEH/velo-launcher/releases/download/0.2.0/SHA256SUMS.txt">SHA256</a>"#;
        let mut client = client(vec![
            response(429, b"rate limit"),
            response(200, feed),
            response(200, legacy),
            response(200, rust),
        ]);
        client.portable = "velo-rust.exe".into();
        client.installer = "velo-rust-x64-installer.exe".into();
        let info = client.check("0.1.0", &cancel).unwrap();
        assert_eq!(info.release.unwrap().tag_name, "0.2.0");
        assert!(info.installer.is_some());
        assert!(info.checksum.is_some());
        assert_eq!(client.transport.urls.len(), 4);
    }
    fn info() -> Info {
        Info {
            portable: Some(Asset {
                name: "velo-slint.exe".into(),
                url: "https://example.test/exe".into(),
                size: 3,
            }),
            checksum: Some(Asset {
                name: "SHA256SUMS.txt".into(),
                url: "https://example.test/sums".into(),
                ..Asset::default()
            }),
            ..Info::default()
        }
    }
    #[test]
    fn downloads_require_checksums_discard_partial_and_wrong_hash_and_preserve_existing_executable()
    {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("velo-slint.exe");
        std::fs::write(&path, b"old valid executable").unwrap();
        let cancel = AtomicBool::new(false);
        let hash: String = Sha256::digest(b"new")
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        for payload in [b"bad".as_slice(), b"n", b"new"] {
            let sums = format!("{hash}  velo-slint.exe\n");
            let mut c = client(vec![response(200, sums.as_bytes()), response(200, payload)]);
            let result = c.download(&info(), directory.path(), true, &cancel, &mut |_| {});
            if payload == b"new" {
                assert!(result.is_ok());
                assert_eq!(std::fs::read(&path).unwrap(), b"new");
            } else {
                assert!(result.is_err());
                assert_eq!(std::fs::read(&path).unwrap(), b"old valid executable");
            }
            assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
        }
        let mut no_checksum = info();
        no_checksum.checksum = None;
        assert!(
            client(vec![])
                .download(&no_checksum, directory.path(), true, &cancel, &mut |_| {})
                .is_err()
        );
        let mut no_asset = info();
        no_asset.portable = None;
        assert!(
            client(vec![])
                .download(&no_asset, directory.path(), true, &cancel, &mut |_| {})
                .is_err()
        );
        cancel.store(true, AtomicOrdering::Release);
        assert!(
            client(vec![])
                .download(&info(), directory.path(), true, &cancel, &mut |_| {})
                .is_err()
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
    }
    #[test]
    fn download_reports_transferred_bytes_with_and_without_total_size() {
        let directory = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        let payload = vec![b'a'; 200_000];
        let sums = format!("{:x}  velo-slint.exe\n", Sha256::digest(&payload));
        for (header_size, asset_size, expected_total) in [
            (Some("200000"), 1, NonZeroU64::new(200_000)),
            (None, 200_000, NonZeroU64::new(200_000)),
            (None, 0, None),
        ] {
            let mut info = info();
            info.portable.as_mut().unwrap().size = asset_size;
            let mut download = response(200, &payload);
            if let Some(value) = header_size {
                download.2.insert("content-length".into(), value.into());
            }
            let mut events = Vec::new();
            client(vec![response(200, sums.as_bytes()), download])
                .download(&info, directory.path(), true, &cancel, &mut |event| {
                    events.push(event)
                })
                .unwrap();
            assert_eq!(
                events[0],
                DownloadProgress::Transfer {
                    received: 0,
                    total: expected_total
                }
            );
            assert!(
                matches!(events[1], DownloadProgress::Transfer { received, total }
                if received > 0 && received < payload.len() as u64 && total == expected_total)
            );
            assert_eq!(events.last(), Some(&DownloadProgress::Verifying));
        }
    }

    #[test]
    fn scripts_quote_literal_paths_wait_for_exit_verify_again_and_keep_failure_recovery() {
        for portable in [true, false] {
            let script = script(
                Path::new(r"D:\中文 O'Brien\velo-slint.exe"),
                Path::new(r"D:\下载 $(invalid)\new.exe"),
                portable,
                &"a".repeat(64),
                12345,
                &["--data-dir=\"D:\\中文\"".into()],
            );
            assert!(script.contains("O''Brien"));
            assert!(script.contains("'D:\\下载 $(invalid)\\new.exe'"));
            assert!(script.contains("WaitForExit(180000)"));
            assert!(script.contains("SHA256]::Create()"));
            assert!(script.contains("-Destination $veloFailureFile"));
            if !portable {
                assert!(script.contains("-Verb RunAs -Wait"));
                assert!(script.contains("/S /D=D:\\中文 O''Brien"));
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn installer_reports_consent_result_and_restart_in_order() {
        use std::{fs, process::Command};
        let powershell = crate::platform::windows::preferences::windows_directory()
            .unwrap()
            .join("System32/WindowsPowerShell/v1.0/powershell.exe");
        for (result, stages) in [
            ("success", "authorize install restart"),
            ("busy", "authorize install failed:installer-exit:36"),
            ("cancelled", "authorize failed:cancelled"),
            ("bad-hash", "failed:verify-download"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let installer = dir.path().join("fake.bin");
            let target = dir.path().join("Velo.exe");
            let file = dir.path().join("velo-update-fixture.ps1");
            fs::write(&installer, b"fixture").unwrap();
            let hash = format!("{:x}", Sha256::digest(b"fixture"));
            let mut code = script(
                &target,
                &installer,
                false,
                if result == "bad-hash" { "wrong" } else { &hash },
                2_147_483_647,
                &[],
            );
            // Replace only the process boundary. No executable, elevation or
            // installation is needed to exercise the generated Windows PS 5 script.
            let start = "[Diagnostics.Process]::Start($start)";
            assert!(code.contains(start));
            code = code.replace(start, "(Start-Fixture $start)");
            let wrapper = r#"
function Start-Fixture($info) {
    if ($info.Verb -ne 'RunAs' -or !$info.UseShellExecute -or $info.Arguments -notlike '/S /D=*') { throw 'arguments' }
    if ($env:TEST_RESULT -eq 'cancelled') { throw [ComponentModel.Win32Exception]::new(1223) }
    $child = [PSCustomObject]@{ ExitCode = $null }
    $child | Add-Member ScriptMethod WaitForExit { $this.ExitCode = if ($env:TEST_RESULT -eq 'busy') { 36 } else { 0 } }
    return $child
}
function Start-Process($FilePath, $ArgumentList, $ErrorAction) {
    if ($ArgumentList -notcontains '--update-frame=velo-update-fixture') { throw 'frame' }
    [Console]::Out.WriteLine('launched')
}
"#;
            code = code.replace(
                "$ErrorActionPreference = 'Stop'",
                &format!("$ErrorActionPreference = 'Stop'\r\n{wrapper}"),
            );
            fs::write(&file, format!("\u{feff}{code}")).unwrap();
            let output = Command::new(&powershell)
                .env_remove("PSModulePath")
                .env("TEST_RESULT", result)
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-ExecutionPolicy",
                    "Bypass",
                    "-File",
                ])
                .arg(file)
                .args(["-ProgressPid", "2147483647"])
                .output()
                .unwrap();
            assert_eq!(
                String::from_utf8_lossy(&output.stdout)
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" "),
                format!("{stages} launched"),
                "{result}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(output.status.success(), result == "success");
            assert_eq!(installer.exists(), result != "success");
        }
    }

    #[cfg(windows)]
    #[test]
    fn powershell_records_installer_exit_code_before_restarting() {
        use std::fs;
        use std::process::Command;

        let fixture = tempfile::tempdir().unwrap();
        let target = fixture.path().join("Velo.exe");
        let installer = fixture.path().join("installer.exe");
        let update_script = fixture.path().join("update.ps1");
        let wrapper = fixture.path().join("wrapper.ps1");
        let restart = fixture.path().join("restarted.txt");
        let payload = b"verified installer fixture";
        fs::write(&installer, payload).unwrap();
        fs::write(&target, b"old executable").unwrap();
        let hash = format!("{:x}", Sha256::digest(payload));
        let content = script(&target, &installer, false, &hash, 2_147_483_647, &[]);
        fs::write(&update_script, format!("\u{feff}{content}")).unwrap();
        // Run the generated script in Windows PowerShell with no active parent,
        // a failing installer, and a restart that records the published result.
        let content = r#"
param($UpdateScript, $Restart)
function Get-Process($Id, $ErrorAction) { }
function Start-Process($FilePath, $ArgumentList, $Verb, [switch]$Wait, [switch]$PassThru, $ErrorAction) {
    if ($Verb -eq 'RunAs') { return @{ ExitCode = 35 } }
    $status = Get-ChildItem -LiteralPath $PSScriptRoot -Filter 'install-failure-*.txt'
    Get-Content -LiteralPath $status.FullName | Set-Content -LiteralPath $Restart -Encoding ASCII
}
& $UpdateScript
exit $LASTEXITCODE
"#;
        fs::write(&wrapper, content).unwrap();
        let powershell = crate::platform::windows::preferences::windows_directory()
            .unwrap()
            .join("System32/WindowsPowerShell/v1.0/powershell.exe");
        let output = Command::new(powershell)
            .env_remove("PSModulePath")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ])
            .args([&wrapper, &update_script, &restart])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        for file in [restart, fixture.path().join("update.ps1.log")] {
            assert_eq!(
                fs::read_to_string(file).unwrap().trim(),
                "installer-exit:35"
            );
        }
        assert_eq!(fs::read(target).unwrap(), b"old executable");
        assert!(installer.exists());
    }
}
