//! Pure validation for explicit targets. File system checks belong to the worker.
use url::Url;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Classification {
    Url,
    FolderCandidate,
    Search,
    Unsupported,
    Bypass,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetKind {
    Url,
    Folder,
}

pub fn classify_apps(text: &str) -> Classification {
    if text.starts_with('=') {
        return Classification::Search;
    }
    if web_address(text).is_some() {
        return Classification::Url;
    }
    if folder_path(text).is_some() {
        return Classification::FolderCandidate;
    }
    let prefix = text
        .trim_start()
        .strip_prefix('"')
        .unwrap_or(text.trim_start());
    if text.contains("://")
        || prefix.starts_with(['\\', '/'])
        || matches!(
            prefix.as_bytes(),
            [b'a'..=b'z' | b'A'..=b'Z', b':', b'/' | b'\\', ..]
        )
        || prefix.split_once(':').is_some_and(|(scheme, _)| {
            scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
        })
    {
        Classification::Unsupported
    } else {
        Classification::Search
    }
}

fn valid_text(text: &str) -> bool {
    text.chars().count() <= 2048 && !text.chars().any(char::is_control)
}

pub fn web_address(text: &str) -> Option<String> {
    let (scheme, rest) = text.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    if !valid_text(text)
        || !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
        || authority.is_empty()
        || authority.contains('@')
        || authority.ends_with(':')
        || text.contains('\\')
        || text.chars().any(char::is_whitespace)
    {
        return None;
    }
    let url = Url::parse(text).ok()?;
    let host = url.host_str()?;
    if host.trim_matches('.').is_empty()
        || host.starts_with('.')
        || host.contains("..")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    Some(url.into())
}

pub fn folder_path(text: &str) -> Option<String> {
    if !valid_text(text) {
        return None;
    }
    let path = text
        .strip_prefix('"')
        .and_then(|p| p.strip_suffix('"'))
        .unwrap_or(text);
    if !path.as_bytes().first()?.is_ascii_alphabetic()
        || !matches!(path.as_bytes().get(1..3), Some(b":\\" | b":/"))
        || path[3..].contains(['"', '*', '?', '<', '>', '|', ':'])
    {
        return None;
    }
    let mut result = format!("{}:\\", path[..1].to_ascii_uppercase());
    for part in path[3..].split(['\\', '/']).filter(|p| !p.is_empty()) {
        // Win32 strips trailing spaces/dots and recognizes device names even with extensions.
        let stem = part.split('.').next()?.trim_end().to_ascii_uppercase();
        if part.ends_with([' ', '.'])
            || matches!(
                stem.as_str(),
                "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
            )
            || stem
                .strip_prefix("COM")
                .or_else(|| stem.strip_prefix("LPT"))
                .is_some_and(|n| {
                    n.chars().count() == 1
                        && n.starts_with([
                            '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', '¹', '²', '³',
                        ])
                })
        {
            return None;
        }
        if result.len() > 3 {
            result.push('\\');
        }
        result.push_str(part);
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct Cases {
        cases: Vec<Case>,
    }
    #[derive(Deserialize)]
    struct Case {
        id: String,
        context: String,
        input: String,
        classification: String,
        probe: String,
        dispatch: String,
    }
    #[test]
    fn malformed_explicit_targets_never_fall_back_to_search() {
        for input in [
            r"C:\bad*",
            r#""C:\dir" --flag"#,
            r#""\\server\share""#,
            "http:/broken",
            "HTTPS:",
        ] {
            assert_eq!(classify_apps(input), Classification::Unsupported, "{input}");
        }
        let quoted = format!(r#""D:\{}""#, "数".repeat(2043));
        assert_eq!(classify_apps(&quoted), Classification::FolderCandidate);
        assert_eq!(
            classify_apps(&quoted.replacen('数', "数字", 1)),
            Classification::Unsupported
        );
        assert_eq!(classify_apps("project:readme"), Classification::Search);
    }
    #[test]
    fn explicit_targets_preserve_distinct_components() {
        assert_eq!(
            folder_path(r#""d:/开发 目录/Foo/""#).unwrap(),
            r"D:\开发 目录\Foo"
        );
        assert_eq!(folder_path("d:/").unwrap(), "D:\\");
        for bad in [
            r"\\server\share",
            r"\\?\D:\dir",
            "C:foo",
            "C:/a:*",
            "C:/a\nb",
            "D:/../b",
            "D:/nul.txt",
            r#""D:\ok" -arg"#,
        ] {
            assert!(folder_path(bad).is_none());
        }
        for bad in [
            "https:///host",
            "file:///C:/x",
            "http://@host",
            "http://a:b@host",
            "http://a..b",
            "http://a:",
            "http://a\\b",
            "https://a/x y",
            "https://a/\n",
        ] {
            assert!(web_address(bad).is_none());
        }
        assert_eq!(
            web_address("HTTPS://EXAMPLE.ORG:443/A?q=1#x").unwrap(),
            "https://example.org/A?q=1#x"
        );
        let s = format!("http://a/{}", "x".repeat(2039));
        assert!(web_address(&s).is_some());
        assert!(web_address(&(s + "x")).is_none());
    }

    #[test]
    fn imported_direct_open_cases_keep_original_classification_contract() {
        use crate::core::{indexer::Generation, service::DirectTarget};
        let cases: Cases = serde_json::from_str(include_str!(
            "../../docs/plans/velo-v0.15/direct-open-cases.json"
        ))
        .unwrap();
        assert_eq!(cases.cases.len(), 26);
        let mut passed = 0;
        for case in cases.cases {
            let actual = if ["file_mode", "group_picker", "ime", "dialog"]
                .contains(&case.context.as_str())
            {
                "bypass"
            } else {
                match classify_apps(&case.input) {
                    Classification::Url => "url",
                    Classification::FolderCandidate => "folder_candidate",
                    Classification::Search => "search",
                    Classification::Unsupported => "unsupported",
                    Classification::Bypass => "bypass",
                }
            };
            assert_eq!(actual, case.classification, "{}", case.id);
            let target = match actual {
                "url" => Some(DirectTarget::Url(web_address(&case.input).unwrap())),
                "folder_candidate" => Some(DirectTarget::Folder(folder_path(&case.input).unwrap())),
                _ => None,
            };
            let mut probes = 0;
            let mut calls = Vec::new();
            if let Some(target) = target {
                let result = target.dispatch(
                    &Generation::default().ticket(),
                    |_| {
                        probes += 1;
                        match case.probe.as_str() {
                            "local_directory" => true,
                            "file" | "mapped_network_drive" | "reparse_point" | "missing" => false,
                            other => panic!("unexpected probe for {}: {other}", case.id),
                        }
                    },
                    |target| {
                        calls.push(match target {
                            DirectTarget::Url(_) => "browser",
                            DirectTarget::Folder(_) => "folder",
                        });
                        Ok(())
                    },
                );
                assert_eq!(result.is_ok(), case.dispatch != "none", "{}", case.id);
            }
            assert_eq!(probes, usize::from(case.probe != "none"), "{}", case.id);
            assert_eq!(
                calls.len(),
                usize::from(case.dispatch != "none"),
                "{}",
                case.id
            );
            assert_eq!(
                calls.first().copied().unwrap_or("none"),
                case.dispatch,
                "{}",
                case.id
            );
            passed += 1;
        }
        assert_eq!(passed, 26);
    }
}
