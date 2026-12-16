//! Pre-normalized, immutable search snapshot. Querying never touches the file
//! system, converts pinyin, or copies the complete application catalogue.

use super::model::AppItem;
use super::normalize::{han, normalize, pronunciation, word};
use super::phrase_pinyin::PHRASES;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

const MAX_ADDED_PINYIN_KEYS: usize = 32;
const MAX_ADDED_PINYIN_CHARACTERS: usize = 64;

struct Entry {
    item: Arc<AppItem>,
    name: String,
    terms: Box<[String]>,
    aliases: Box<[String]>,
    priority: f64,
}

#[derive(Clone, Debug)]
pub struct SearchResult {
    pub item: Arc<AppItem>,
    pub score: f64,
}

pub struct Index {
    entries: Vec<Entry>,
    manual_aliases: ManualAliases,
}

pub(super) type ManualAliases = HashMap<String, Vec<Arc<AppItem>>>;

#[derive(Clone, Copy)]
enum PhraseScope {
    Disabled,
    Name,
    NameAndKeywords,
}

impl Index {
    /// Build off the UI thread when the catalogue changes.
    pub fn new(items: impl IntoIterator<Item = Arc<AppItem>>) -> Self {
        Self::build(items, PhraseScope::Disabled, ManualAliases::new())
    }

    pub(super) fn for_groups(items: impl IntoIterator<Item = Arc<AppItem>>) -> Self {
        // Group keywords are explicit aliases. Only the display name gains phrase readings.
        Self::build(items, PhraseScope::Name, ManualAliases::new())
    }

    /// Build the application index with the frozen v0.14 phrase readings.
    pub fn for_applications(
        items: impl IntoIterator<Item = Arc<AppItem>>,
        manual_aliases: &BTreeMap<String, Vec<String>>,
    ) -> Self {
        let mut index = Self::with_aliases(items, ManualAliases::new());
        if !manual_aliases.is_empty() {
            for entry in &index.entries {
                for alias in manual_aliases.get(&entry.item.id).into_iter().flatten() {
                    index
                        .manual_aliases
                        .entry(normalize(alias))
                        .or_default()
                        .push(entry.item.clone());
                }
            }
        }
        index
    }

    pub(super) fn with_aliases(
        items: impl IntoIterator<Item = Arc<AppItem>>,
        aliases: ManualAliases,
    ) -> Self {
        Self::build(items, PhraseScope::NameAndKeywords, aliases)
    }

    fn build(
        items: impl IntoIterator<Item = Arc<AppItem>>,
        phrases: PhraseScope,
        manual_aliases: ManualAliases,
    ) -> Self {
        Self {
            manual_aliases,
            entries: items
                .into_iter()
                .map(|item| {
                    let name = normalize(&item.name);
                    let mut terms: Vec<_> = name
                        .split(|c| !word(c))
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                        .collect();
                    let initials: String = terms.iter().filter_map(|s| s.chars().next()).collect();
                    terms.push(initials);
                    let mut aliases = Vec::new();
                    let mut phrase_aliases = Vec::new();
                    add_pinyin_aliases(
                        &name,
                        !matches!(phrases, PhraseScope::Disabled),
                        &mut aliases,
                        &mut phrase_aliases,
                    );
                    for keyword in item.keywords.iter().flatten() {
                        let keyword = normalize(keyword);
                        add_pinyin_aliases(
                            &keyword,
                            matches!(phrases, PhraseScope::NameAndKeywords),
                            &mut aliases,
                            &mut phrase_aliases,
                        );
                        if !keyword.is_empty() {
                            aliases.push(keyword.clone());
                        }
                        terms.push(keyword);
                    }
                    if name.contains("wechat") || name.contains("微信") {
                        terms.extend(["wx", "weixin", "微信"].map(str::to_owned));
                        aliases.extend(["wx", "weixin", "wechat", "微信"].map(str::to_owned));
                    }
                    if name.contains("腾讯会议") {
                        aliases.extend(["wemeet", "tencent meeting"].map(str::to_owned));
                    }
                    if name == "visual studio code" {
                        aliases.extend(["vscode", "code"].map(str::to_owned));
                    }
                    phrase_aliases.retain(|alias| !aliases.contains(alias));
                    aliases.extend(phrase_aliases);
                    let priority = normalized_priority(&item, &name);
                    Entry {
                        item,
                        name,
                        terms: terms.into_boxed_slice(),
                        aliases: aliases.into_boxed_slice(),
                        priority,
                    }
                })
                .collect(),
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub(super) fn items(&self) -> impl Iterator<Item = &Arc<AppItem>> {
        self.entries.iter().map(|entry| &entry.item)
    }

    /// Home sorts by history first, then the empty-query search order.
    /// Keep only the displayed prefix, even for a catalogue of thousands.
    pub(super) fn frequent(
        &self,
        limit: usize,
        include: impl Fn(&AppItem) -> bool,
        weight: impl Fn(&str) -> f64,
    ) -> Vec<Arc<AppItem>> {
        if limit == 0 {
            return Vec::new();
        }
        let mut top: Vec<(&Entry, f64)> = Vec::with_capacity(limit.min(self.len()));
        for entry in self.entries.iter().filter(|entry| include(&entry.item)) {
            let score = weight(&entry.item.id);
            let ahead = |&(other, other_score): &(&Entry, f64)| {
                other_score
                    .total_cmp(&score)
                    .then_with(|| other.priority.total_cmp(&entry.priority))
                    .then_with(|| entry.name.cmp(&other.name))
                    .then_with(|| entry.item.id.cmp(&other.item.id))
                    .is_ge()
            };
            if top.len() == limit {
                if top.last().is_some_and(ahead) {
                    continue;
                }
                top.pop();
            }
            let at = top.partition_point(ahead);
            top.insert(at, (entry, score));
        }
        top.into_iter()
            .map(|(entry, _)| entry.item.clone())
            .collect()
    }

    pub fn query(
        &self,
        query: &str,
        limit: usize,
        fuzzy: bool,
        weights: &BTreeMap<String, f64>,
        weight: f64,
    ) -> Vec<SearchResult> {
        self.query_matching(query, limit, fuzzy, weights, weight, |_| true)
    }

    pub(super) fn query_matching(
        &self,
        query: &str,
        limit: usize,
        fuzzy: bool,
        weights: &BTreeMap<String, f64>,
        weight: f64,
        include: impl Fn(&AppItem) -> bool,
    ) -> Vec<SearchResult> {
        if limit == 0 {
            return Vec::new();
        }
        let query = normalize(query);
        let query_chars: Vec<_> = if fuzzy {
            query.chars().collect()
        } else {
            Vec::new()
        };
        let mut term_chars = Vec::new();
        let manual_matches = if query.is_empty() {
            None
        } else {
            self.manual_aliases.get(&query)
        };
        let mut top: Vec<(&Entry, f64)> = Vec::with_capacity(limit.min(self.len()));
        for entry in self.entries.iter().filter(|entry| include(&entry.item)) {
            let mut score = if !query.is_empty() && entry.name == query {
                2000
            } else if manual_matches
                .is_some_and(|items| items.iter().any(|item| Arc::ptr_eq(item, &entry.item)))
            {
                1500
            } else {
                matching(
                    &query,
                    &query_chars,
                    &entry.name,
                    &entry.terms,
                    &mut term_chars,
                )
            };
            if !query.is_empty() && score < 800 {
                for alias in &entry.aliases {
                    if alias.starts_with(&query) {
                        score = 800;
                        break;
                    }
                    if score < 500 && alias.contains(&query) {
                        score = 500;
                    }
                }
            }
            if score < 0 {
                continue;
            }
            let mut boost =
                entry.priority + weights.get(&entry.item.id).copied().unwrap_or(0.0) * weight;
            if !query.is_empty() {
                boost = boost.clamp(-180.0, 180.0);
            }
            let score = score as f64 + boost;
            let position = top.partition_point(|(other, other_score)| {
                *other_score > score
                    || (*other_score == score
                        && (&other.name, &other.item.id) <= (&entry.name, &entry.item.id))
            });
            if position < limit {
                if top.len() == limit {
                    top.pop();
                }
                top.insert(position, (entry, score));
            }
        }
        top.into_iter()
            .map(|(entry, score)| SearchResult {
                item: Arc::clone(&entry.item),
                score,
            })
            .collect()
    }
}

fn add_pinyin_aliases(
    text: &str,
    phrase_pinyin: bool,
    aliases: &mut Vec<String>,
    phrase_aliases: &mut Vec<String>,
) {
    let Some(first_han) = text.find(han) else {
        return;
    };
    let (prefix, suffix) = text.split_at(first_han);
    let readings: Vec<_> = suffix
        .char_indices()
        .map(|(index, character)| {
            pronunciation(character).unwrap_or(&suffix[index..][..character.len_utf8()])
        })
        .collect();
    let initials = pinyin_initials(&readings);
    for (index, character) in suffix.chars().enumerate() {
        if han(character) {
            aliases.extend([readings[index..].concat(), initials[index..].concat()]);
        }
    }
    if !phrase_pinyin
        || phrase_aliases.len() >= MAX_ADDED_PINYIN_KEYS
        || !PHRASES.iter().any(|phrase| suffix.contains(phrase.text))
        || text.chars().nth(MAX_ADDED_PINYIN_CHARACTERS).is_some()
    {
        return;
    }

    let (enhanced, first_phrase) = phrase_readings(suffix, &readings);
    let mut add = |alias| {
        if phrase_aliases.len() < MAX_ADDED_PINYIN_KEYS
            && !aliases.contains(&alias)
            && !phrase_aliases.contains(&alias)
        {
            phrase_aliases.push(alias);
        }
    };
    let enhanced_initials = pinyin_initials(&enhanced);
    // One split at the first phrase covers 网易云 + 音乐 (wyy + yinyue)
    // without generating every combination of initials and full syllables.
    if first_phrase > 0 && suffix.chars().take(first_phrase).all(han) {
        add(initials[..first_phrase].concat() + &enhanced[first_phrase..].concat());
    }
    if !prefix.is_empty()
        && prefix
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b' ')
    {
        let prefix = prefix.replace(' ', "");
        for parts in [&enhanced, &enhanced_initials, &readings, &initials] {
            add(prefix.clone() + &parts.concat());
        }
    }
    if enhanced != readings {
        for (index, character) in suffix.chars().enumerate() {
            if han(character) {
                add(enhanced[index..].concat());
                add(enhanced_initials[index..].concat());
            }
        }
    }
}

fn phrase_readings<'a>(mut suffix: &'a str, readings: &[&'a str]) -> (Vec<&'a str>, usize) {
    let mut enhanced = Vec::with_capacity(readings.len());
    let mut first_phrase = readings.len();
    while let Some(character) = suffix.chars().next() {
        if let Some(phrase) = PHRASES
            .iter()
            .filter(|phrase| suffix.starts_with(phrase.text))
            .max_by_key(|phrase| phrase.syllables.len())
        {
            first_phrase = first_phrase.min(enhanced.len());
            enhanced.extend_from_slice(phrase.syllables);
            suffix = &suffix[phrase.text.len()..];
        } else {
            enhanced.push(readings[enhanced.len()]);
            suffix = &suffix[character.len_utf8()..];
        }
    }
    (enhanced, first_phrase)
}

fn pinyin_initials<'a>(readings: &[&'a str]) -> Vec<&'a str> {
    readings
        .iter()
        .map(|reading| {
            let end = reading.chars().next().map_or(0, char::len_utf8);
            &reading[..end]
        })
        .collect()
}

pub fn priority(item: &AppItem) -> f64 {
    normalized_priority(item, &normalize(&item.name))
}

fn normalized_priority(item: &AppItem, name: &str) -> f64 {
    let mut score = match item.source.as_str() {
        "Desktop" => 75.0,
        "Start Menu" => 55.0,
        "Windows Apps" => 40.0,
        "Manual" => 85.0,
        _ => 0.0,
    };
    for common in [
        "wechat",
        "weixin",
        "微信",
        "qq",
        "wegame",
        "watt toolkit",
        "visual studio code",
        "chrome",
        "google chrome",
        "edge",
        "microsoft edge",
        "firefox",
        "steam",
        "discord",
        "telegram",
        "excel",
        "word",
        "powerpoint",
        "网易云音乐",
        "腾讯会议",
        "wemeet",
        "windows terminal",
    ] {
        if name == common
            || name
                .strip_prefix(common)
                .is_some_and(|s| s.starts_with(' '))
        {
            score += 65.0;
            break;
        }
    }
    if name == "wab"
        || name == "wabmig"
        || name.ends_with("svc")
        || name.ends_with("service")
        || ["updater", "crashpad", "crashreport", "app cert kit"]
            .iter()
            .any(|part| name.contains(part))
    {
        score -= 160.0;
    }
    if item.pinned {
        score += 100.0;
    }
    score
}

fn matching(
    query: &str,
    query_chars: &[char],
    name: &str,
    terms: &[String],
    term_chars: &mut Vec<char>,
) -> i32 {
    if query.is_empty() {
        return 0;
    }
    if name.starts_with(query) || terms.iter().any(|t| t.starts_with(query)) {
        return 800;
    }
    if name.contains(query) || terms.iter().any(|t| t.contains(query)) {
        return 500;
    }
    if query_chars.len() < 2 {
        return -1;
    }
    if query.contains(' ') && query.split_whitespace().all(|p| name.contains(p)) {
        return 450;
    }
    let query = query_chars;
    let mut matched = 0;
    let mut gaps = 0;
    for c in name.chars() {
        if matched < query.len() && c == query[matched] {
            matched += 1;
        } else if matched > 0 && matched < query.len() {
            gaps += 1;
        }
    }
    if matched == query.len() {
        return 350 - gaps.min(100);
    }
    if query.len() >= 3
        && terms.iter().map(String::as_str).chain([name]).any(|term| {
            if query.len().abs_diff(term.chars().count()) > 1 {
                return false;
            }
            term_chars.clear();
            term_chars.extend(term.chars());
            one_edit(query, term_chars)
        })
    {
        return 250;
    }
    -1
}

fn one_edit(a: &[char], b: &[char]) -> bool {
    let (mut i, mut j, mut edits) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            i += 1;
            j += 1;
            continue;
        }
        edits += 1;
        if edits > 1 {
            return false;
        }
        match a.len().cmp(&b.len()) {
            std::cmp::Ordering::Equal => {
                if i + 1 < a.len() && a[i] == b[j + 1] && a[i + 1] == b[j] {
                    i += 2;
                    j += 2;
                } else {
                    i += 1;
                    j += 1;
                }
            }
            std::cmp::Ordering::Greater => i += 1,
            std::cmp::Ordering::Less => j += 1,
        }
    }
    if i < a.len() || j < b.len() {
        edits += 1;
    }
    edits <= 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phrase_table_has_only_the_frozen_five_complete_readings() {
        assert_eq!(
            PHRASES.iter().map(|phrase| phrase.text).collect::<Vec<_>>(),
            ["音乐", "重庆", "银行", "长安", "长江"]
        );
        for phrase in PHRASES {
            assert_eq!(phrase.text.chars().count(), phrase.syllables.len());
            assert!(phrase.syllables.iter().all(|syllable| !syllable.is_empty()));
        }
    }

    #[test]
    fn phrase_readings_preserve_old_readings_and_limit_mixed_prefixes_to_hits() {
        let music = Arc::new(AppItem {
            id: "qq-music".into(),
            name: "QQ 音乐".into(),
            ..AppItem::default()
        });
        let ordinary = Arc::new(AppItem {
            id: "qq-happy".into(),
            name: "QQ 快乐".into(),
            ..AppItem::default()
        });
        let index = Index::for_applications([Arc::clone(&music), ordinary], &BTreeMap::new());
        for query in ["qqyinyue", "qqyy", "qqyinle", "qqyl"] {
            assert_eq!(
                index.query(query, 2, false, &BTreeMap::new(), 0.0)[0]
                    .item
                    .id,
                music.id
            );
        }
        assert!(
            index
                .query("qqkuaile", 2, false, &BTreeMap::new(), 0.0)
                .is_empty()
        );

        let old = Index::new([music]);
        assert!(
            old.query("qqyinyue", 2, false, &BTreeMap::new(), 0.0)
                .is_empty()
        );
    }

    #[test]
    fn exact_name_alias_and_prefix_keep_distinct_scores_at_boost_limits() {
        let named = Arc::new(AppItem {
            id: "named".into(),
            name: "Dy".into(),
            ..AppItem::default()
        });
        let alias = Arc::new(AppItem {
            id: "target".into(),
            name: "Video Editor".into(),
            ..AppItem::default()
        });
        let prefix = Arc::new(AppItem {
            id: "prefix".into(),
            name: "Dynamic Video".into(),
            ..AppItem::default()
        });
        let manual = BTreeMap::from([(alias.id.clone(), vec!["DY".to_owned()])]);
        let index = Index::for_applications(
            [Arc::clone(&named), Arc::clone(&alias), Arc::clone(&prefix)],
            &manual,
        );
        let weights = BTreeMap::from([
            (named.id.clone(), -500.0),
            (alias.id.clone(), 500.0),
            (prefix.id.clone(), 500.0),
        ]);
        let first = index.query("  DY  ", 1, false, &weights, 1.0);
        assert_eq!(first[0].item.id, named.id);
        assert_eq!(first[0].score, 1820.0);
        let all = index.query("dy", 3, true, &weights, 1.0);
        assert_eq!(
            all.iter()
                .map(|result| (result.item.id.as_str(), result.score))
                .collect::<Vec<_>>(),
            [("named", 1820.0), ("target", 1680.0), ("prefix", 980.0)],
        );

        let original =
            Index::for_applications([Arc::clone(&alias), Arc::clone(&prefix)], &BTreeMap::new());
        let index = Index::for_applications([alias, prefix], &manual);
        let mut weights = weights;
        weights.insert("target".into(), -500.0);
        let first = index.query("dy", 1, false, &weights, 1.0);
        assert_eq!(first[0].item.id, "target");
        assert_eq!(first[0].score, 1320.0);
        for query in ["d", "dx", "　 "] {
            let hits = index.query(query, 3, true, &weights, 1.0);
            let baseline = original.query(query, 3, true, &weights, 1.0);
            assert!(
                hits.iter()
                    .map(|hit| (&hit.item.id, hit.score))
                    .eq(baseline.iter().map(|hit| (&hit.item.id, hit.score))),
                "{query:?}"
            );
        }
    }
}
