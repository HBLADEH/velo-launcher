//! The optional application-library extension stores aliases by persistent ID.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::data::ApplicationLibrary;
use super::normalize::lower;
use super::{DataError, Result, UnknownFields, decode_fields, defaults};

pub const KEY: &str = "search_aliases";
const VERSION: u64 = 1;
const MAX_ALIASES: usize = 8;
const MAX_LENGTH: usize = 32;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AliasError {
    Corrupt,
    FutureVersion,
    Count,
    Length,
    ControlCharacter,
    Whitespace,
    Separator,
    Duplicate,
}

impl fmt::Display for AliasError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Corrupt => "应用库中的搜索别名数据损坏。请恢复有效的应用库文件后再编辑。",
            Self::FutureVersion => "应用库中的搜索别名来自较新版本。请使用支持该版本的 Velo 编辑。",
            Self::Count => "每个项目最多可以设置 8 个搜索别名。",
            Self::Length => "每个搜索别名须包含 1–32 个字符。",
            Self::ControlCharacter => "搜索别名不能包含控制字符。",
            Self::Whitespace => "搜索别名中间不能有空白。",
            Self::Separator => "搜索别名不能包含分隔用的逗号。",
            Self::Duplicate => "同一项目中不能包含重复的搜索别名。",
        })
    }
}

impl std::error::Error for AliasError {}

#[derive(Debug, Deserialize, Serialize)]
pub struct SearchAliases {
    version: u64,
    pub by_id: BTreeMap<String, Vec<String>>,
    #[serde(flatten)]
    unknown: UnknownFields,
}

impl Default for SearchAliases {
    fn default() -> Self {
        Self {
            version: VERSION,
            by_id: BTreeMap::new(),
            unknown: UnknownFields::new(),
        }
    }
}

impl SearchAliases {
    pub fn read(library: &ApplicationLibrary) -> std::result::Result<Self, AliasError> {
        let Some(raw) = library.unknown.get(KEY) else {
            return Ok(Self::default());
        };
        check_version(raw)?;
        let aliases: Self = decode_fields(raw).map_err(|_| AliasError::Corrupt)?;
        aliases.validate().map_err(|_| AliasError::Corrupt)?;
        Ok(aliases)
    }

    // The index only needs normalized keys. Read the already decoded snapshot
    // without serializing unknown fields or cloning the original strings.
    pub(super) fn index_keys(
        library: &ApplicationLibrary,
    ) -> std::result::Result<Vec<(&str, Vec<String>)>, AliasError> {
        let Some(raw) = library.unknown.get(KEY) else {
            return Ok(Vec::new());
        };
        check_version(raw)?;
        let rows = raw
            .get("by_id")
            .and_then(Value::as_object)
            .ok_or(AliasError::Corrupt)?;
        let mut keys = Vec::with_capacity(rows.len());
        for (id, values) in rows {
            validate_id(id)?;
            let values = values.as_array().ok_or(AliasError::Corrupt)?;
            let aliases = validate_aliases(values.iter().map(Value::as_str))
                .map_err(|_| AliasError::Corrupt)?;
            keys.push((id.as_str(), aliases));
        }
        Ok(keys)
    }

    pub fn parse(text: &str) -> std::result::Result<Vec<String>, AliasError> {
        if text.chars().any(char::is_control) {
            return Err(AliasError::ControlCharacter);
        }
        if text.trim().is_empty() {
            return Ok(Vec::new());
        }
        let parts = text.split([',', '，']).map(str::trim);
        validate_aliases(parts.clone().map(Some))?;
        Ok(parts.map(str::to_owned).collect())
    }

    pub fn write(&self, library: &mut ApplicationLibrary) -> Result<()> {
        let mut current =
            Self::read(library).map_err(|error| DataError::new("read search aliases", error))?;
        self.validate()
            .map_err(|error| DataError::new("validate search aliases", error))?;
        current.by_id = self.by_id.clone();
        current.store(library)
    }

    pub fn remove_id(library: &mut ApplicationLibrary, id: &str) -> Result<()> {
        // Ordinary library changes can proceed with a disabled alias document.
        if let Ok(mut aliases) = Self::read(library)
            && aliases.by_id.remove(id).is_some()
        {
            aliases.store(library)?;
        }
        Ok(())
    }

    fn store(&self, library: &mut ApplicationLibrary) -> Result<()> {
        if self.by_id.is_empty() && self.unknown.is_empty() {
            library.unknown.remove(KEY);
        } else {
            library.unknown.insert(KEY.into(), defaults(self)?);
        }
        Ok(())
    }

    fn validate(&self) -> std::result::Result<(), AliasError> {
        for (id, aliases) in &self.by_id {
            validate_id(id)?;
            validate_aliases(aliases.iter().map(|value| Some(value.as_str())))?;
        }
        Ok(())
    }
}

fn check_version(raw: &Value) -> std::result::Result<(), AliasError> {
    match raw.get("version").and_then(Value::as_u64) {
        Some(VERSION) => Ok(()),
        Some(version) if version > VERSION => Err(AliasError::FutureVersion),
        _ => Err(AliasError::Corrupt),
    }
}

fn validate_id(id: &str) -> std::result::Result<(), AliasError> {
    if id.trim().is_empty() || id.chars().any(char::is_control) {
        return Err(AliasError::Corrupt);
    }
    Ok(())
}

fn validate_aliases<'a>(
    aliases: impl Iterator<Item = Option<&'a str>>,
) -> std::result::Result<Vec<String>, AliasError> {
    let mut seen = Vec::with_capacity(aliases.size_hint().0.min(MAX_ALIASES));
    for (index, alias) in aliases.enumerate() {
        if index == MAX_ALIASES {
            return Err(AliasError::Count);
        }
        let alias = alias.ok_or(AliasError::Corrupt)?;
        if alias.is_empty() || alias.len() > MAX_LENGTH * 4 {
            return Err(AliasError::Length);
        }
        // Valid aliases have no whitespace, so normalization is just the
        // frozen lowercase mapping. Keep validation error precedence intact.
        let mut key = String::with_capacity(alias.len());
        let (mut control, mut whitespace, mut separator) = (false, false, false);
        for (position, c) in alias.chars().enumerate() {
            if position == MAX_LENGTH {
                return Err(AliasError::Length);
            }
            control |= c.is_control();
            whitespace |= c.is_whitespace();
            separator |= matches!(c, ',' | '，');
            key.push(lower(c));
        }
        if control {
            return Err(AliasError::ControlCharacter);
        }
        if whitespace {
            return Err(AliasError::Whitespace);
        }
        if separator {
            return Err(AliasError::Separator);
        }
        if seen.contains(&key) {
            return Err(AliasError::Duplicate);
        }
        seen.push(key);
    }
    Ok(seen)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn index_and_editor_reject_the_same_invalid_documents_without_partial_keys() {
        let mut library = ApplicationLibrary::empty();
        for raw in [
            json!({"version": 2, "by_id": {}}),
            json!({"version": 1}),
            json!({"version": 1, "by_id": {" ": ["x"]}}),
            json!({"version": 1, "by_id": {"a": ["ok"], "b": false}}),
            json!({"version": 1, "by_id": {"a": ["ok"], "b": [null]}}),
            json!({"version": 1, "by_id": {"a": ["ok"], "b": ["I", "i"]}}),
        ] {
            library.unknown.insert(KEY.into(), raw);
            assert_eq!(
                SearchAliases::index_keys(&library).unwrap_err(),
                SearchAliases::read(&library).unwrap_err()
            );
        }
        let raw = json!({"version": 1, "by_id": {"a": ["DY", "缩写Σ"]}, "extra": [1]});
        library.unknown.insert(KEY.into(), raw.clone());
        let keys = SearchAliases::index_keys(&library).unwrap();
        assert_eq!(keys[0].1, ["dy", "缩写σ"]);
        assert_eq!(library.unknown[KEY], raw);
    }

    #[test]
    fn alias_input_enforces_count_unicode_length_and_normalized_uniqueness() {
        assert_eq!(SearchAliases::parse("　 ").unwrap(), Vec::<String>::new());
        assert_eq!(
            SearchAliases::parse(" DY ，短视频, dd ").unwrap(),
            ["DY", "短视频", "dd"]
        );
        assert_eq!(SearchAliases::parse("a,b,c,d,e,f,g,h").unwrap().len(), 8);
        assert_eq!(
            SearchAliases::parse("应".repeat(32).as_str())
                .unwrap()
                .len(),
            1
        );
        for (input, error) in [
            ("a,b,c,d,e,f,g,h,i", AliasError::Count),
            ("dy，DY", AliasError::Duplicate),
            ("a,,b", AliasError::Length),
            ("hello　app", AliasError::Whitespace),
            ("dy\n", AliasError::ControlCharacter),
        ] {
            assert_eq!(SearchAliases::parse(input), Err(error), "{input:?}");
        }
        assert_eq!(
            SearchAliases::parse(&"应".repeat(33)),
            Err(AliasError::Length)
        );
    }
}
