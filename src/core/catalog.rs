//! The scanner supplies visible applications; RS-10 owns discovery and noise
//! filtering. This snapshot merges explicit user entries, pins and system tools.

use super::config::Config;
use super::data::{ApplicationLibrary, History};
use super::launch_groups::{Collection, Member};
use super::model::AppItem;
use super::normalize::normalize;
use super::search::{Index, ManualAliases, SearchResult};
use super::search_aliases::SearchAliases;
use super::storage::Store;
use super::system_tools;
use super::{DataError, Result};
use chrono::{DateTime, Utc};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

pub struct Home {
    pub pinned: Vec<Arc<AppItem>>,
    pub frequent: Vec<Arc<AppItem>>,
    pub tools: Vec<Arc<AppItem>>,
}

pub struct Catalog {
    index: Index,
    tool_index: Index,
    group_index: Index,
    items: BTreeMap<String, Arc<AppItem>>,
    application_count: usize,
    tools: Vec<Arc<AppItem>>,
    pinned: Vec<Arc<AppItem>>,
    frequent_dismissals: BTreeMap<String, i64>,
    suspended_aliases: BTreeSet<String>,
}

impl Catalog {
    /// Build on a bounded background worker before publishing the snapshot.
    /// Input must already have the scanner's deduplication/filtering applied.
    pub fn new(visible: &[AppItem], library: &ApplicationLibrary, tools: &[AppItem]) -> Self {
        Self::with_groups(visible.to_vec(), library, tools, &Collection::default())
    }

    pub(super) fn with_groups(
        mut visible: Vec<AppItem>,
        library: &ApplicationLibrary,
        tools: &[AppItem],
        groups: &Collection,
    ) -> Self {
        for item in library.applications.iter().flatten() {
            visible.retain(|current| current.id != item.id);
            let mut item = item.clone();
            item.pinned = false;
            visible.push(item);
        }
        for item in library
            .pinned
            .iter()
            .flatten()
            .filter(|i| i.source != "System")
        {
            let mut item = visible
                .iter()
                .find(|i| i.id == item.id)
                .unwrap_or(item)
                .clone();
            visible.retain(|current| current.id != item.id);
            item.pinned = true;
            visible.push(item);
        }
        let items: BTreeMap<_, _> = visible
            .into_iter()
            .map(|item| (item.id.clone(), Arc::new(item)))
            .collect();
        let tools: Vec<_> = tools
            .iter()
            .map(|item| {
                let mut item = item.clone();
                item.pinned = library.has_pin(&item.id);
                Arc::new(item)
            })
            .collect();
        let group_index = Index::for_groups(
            groups
                .groups
                .iter()
                .map(|group| Arc::new(group.catalog_item(groups.is_pinned(&group.id)))),
        );
        let mut pinned: Vec<_> = library
            .pinned
            .iter()
            .flatten()
            .map(|item| {
                items.get(&item.id).cloned().unwrap_or_else(|| {
                    let mut item = item.clone();
                    item.pinned = true;
                    Arc::new(item)
                })
            })
            .collect();
        pinned.extend(
            groups
                .pinned_ids()
                .filter_map(|id| group_index.items().find(|item| item.id == id).cloned()),
        );
        if !library.pin_order.is_empty() {
            let ranks: BTreeMap<_, _> = library
                .pin_order
                .iter()
                .enumerate()
                .map(|(rank, id)| (id.as_str(), rank))
                .collect();
            // Keep the existing relative order of pins added since the last drag.
            pinned.sort_by_key(|item| ranks.get(item.id.as_str()).copied().unwrap_or(usize::MAX));
        }
        let (active_aliases, suspended_aliases) =
            active_aliases(library, &items, &tools, &group_index);
        Self {
            index: Index::with_aliases(items.values().cloned(), active_aliases),
            tool_index: Index::new(tools.iter().cloned()),
            group_index,
            application_count: items.values().filter(|item| !item.is_folder()).count(),
            items,
            tools,
            pinned,
            frequent_dismissals: library.frequent_dismissals.clone(),
            suspended_aliases,
        }
    }

    pub fn len(&self) -> usize {
        self.application_count
    }
    pub fn is_empty(&self) -> bool {
        self.application_count == 0
    }

    pub fn item(&self, id: &str) -> Option<&Arc<AppItem>> {
        self.items
            .get(id)
            .or_else(|| self.tools.iter().find(|item| item.id == id))
            .or_else(|| self.group_index.items().find(|item| item.id == id))
    }

    pub fn applications(&self) -> impl Iterator<Item = &Arc<AppItem>> {
        self.items.values().filter(|item| !item.is_folder())
    }

    pub fn folders(&self) -> impl Iterator<Item = &Arc<AppItem>> {
        self.items.values().filter(|item| item.is_folder())
    }

    pub fn alias_eligible(&self, id: &str) -> bool {
        self.items.get(id).is_some_and(|item| alias_eligible(item))
    }

    pub fn alias_suspended(&self, id: &str) -> bool {
        self.suspended_aliases.contains(id)
    }

    pub fn reserved_alias_owner(&self, normalized: &str) -> Option<&str> {
        system_tools::reserved_alias_owner(normalized).or_else(|| {
            catalogue_alias_terms(&self.items, &self.tools, &self.group_index)
                .find_map(|(term, name)| (term == normalized).then_some(name))
        })
    }

    pub fn group_candidate(&self, id: &str) -> Option<&Arc<AppItem>> {
        self.items.get(id).filter(|item| Member::is_eligible(item))
    }

    pub fn search_group_candidates(
        &self,
        query: &str,
        config: &Config,
        history: &History,
        now: DateTime<Utc>,
    ) -> Result<Vec<SearchResult>> {
        let query = normalize(query);
        let weights = history.scores(&query, now)?;
        let limit = usize::try_from(config.max_results).unwrap_or(0);
        Ok(self.index.query_matching(
            &query,
            limit,
            config.search.fuzzy,
            &weights,
            config.search.history_weight,
            Member::is_eligible,
        ))
    }

    pub fn search(
        &self,
        query: &str,
        config: &Config,
        history: &History,
        now: DateTime<Utc>,
    ) -> Result<Vec<SearchResult>> {
        self.search_matching(query, config, history, now, |_| true)
    }

    pub fn search_applications(
        &self,
        query: &str,
        config: &Config,
        history: &History,
        now: DateTime<Utc>,
    ) -> Result<Vec<SearchResult>> {
        self.search_matching(query, config, history, now, |item| {
            !item.is_folder() && !item.is_launch_group()
        })
    }

    fn search_matching(
        &self,
        query: &str,
        config: &Config,
        history: &History,
        now: DateTime<Utc>,
        include: impl Fn(&AppItem) -> bool,
    ) -> Result<Vec<SearchResult>> {
        let query = normalize(query);
        let weights = history.scores(&query, now)?;
        let limit = usize::try_from(config.max_results).unwrap_or(0);
        let mut results = self.index.query_matching(
            &query,
            limit,
            config.search.fuzzy,
            &weights,
            config.search.history_weight,
            &include,
        );
        if !query.is_empty() {
            results.extend(self.tool_index.query(
                &query,
                limit,
                config.search.fuzzy,
                &weights,
                config.search.history_weight,
            ));
            results.extend(self.group_index.query_matching(
                &query,
                limit,
                config.search.fuzzy,
                &weights,
                config.search.history_weight,
                include,
            ));
            // Preserve the app/tool order on score ties and prefer an app
            // when its exact name also belongs to a group.
            results.sort_by(|a, b| {
                let a_group = a.item.is_launch_group();
                let b_group = b.item.is_launch_group();
                if a_group != b_group
                    && normalize(&a.item.name) == query
                    && normalize(&b.item.name) == query
                {
                    a_group.cmp(&b_group)
                } else {
                    b.score.total_cmp(&a.score)
                }
            });
            results.truncate(limit);
        }
        for result in &mut results {
            let pinned = self.pinned.iter().any(|item| item.id == result.item.id);
            if result.item.pinned != pinned {
                let mut item = result.item.as_ref().clone();
                item.pinned = pinned;
                result.item = Arc::new(item);
            }
        }
        Ok(results)
    }

    pub fn home(&self, history: &History, now: DateTime<Utc>) -> Result<Home> {
        self.home_with_frequent_limit(history, now, 12)
    }

    pub fn home_with_frequent_limit(
        &self,
        history: &History,
        now: DateTime<Utc>,
        frequent_limit: usize,
    ) -> Result<Home> {
        let mut pinned = Vec::new();
        for item in &self.pinned {
            if item.source == "System" {
                if let Some(tool) = self.tools.iter().find(|tool| tool.id == item.id) {
                    pinned.push(Arc::clone(tool));
                }
            } else {
                pinned.push(Arc::clone(item));
            }
        }
        let ids: BTreeSet<_> = pinned.iter().map(|item| item.id.as_str()).collect();
        let weights = history.scores("", now)?;
        let weight = |id: &str| weights.get(id).copied().unwrap_or(0.0);
        let eligible = |item: &AppItem| {
            !ids.contains(item.id.as_str())
                && !self
                    .frequent_dismissals
                    .get(&item.id)
                    .is_some_and(|&count| count == history.launch_count(&item.id))
        };
        let mut frequent = self.index.frequent(frequent_limit, eligible, weight);
        // Groups follow applications on equal history scores, in library order.
        for group in self.group_index.items() {
            if history.launch_count(&group.id) > 0 && eligible(group) {
                let score = weight(&group.id);
                let at =
                    frequent.partition_point(|item| weight(&item.id).total_cmp(&score).is_ge());
                if at < frequent_limit {
                    if frequent.len() == frequent_limit {
                        frequent.pop();
                    }
                    frequent.insert(at, group.clone());
                }
            }
        }
        let mut tools: Vec<_> = self
            .tools
            .iter()
            .filter(|item| !ids.contains(item.id.as_str()))
            .cloned()
            .collect();
        tools.sort_by(|a, b| weight(&b.id).total_cmp(&weight(&a.id)));
        Ok(Home {
            pinned,
            frequent,
            tools,
        })
    }

    pub fn with_pin(
        &self,
        library: &ApplicationLibrary,
        id: &str,
        pinned: bool,
    ) -> Result<ApplicationLibrary> {
        if pinned && !library.has_pin(id) {
            let item = self
                .item(id)
                .filter(|item| !item.is_launch_group())
                .ok_or_else(|| DataError::new("pin application", "item no longer available"))?;
            return library.with_new_pin(item);
        }
        let mut next = library.clone();
        if !pinned && let Some(pins) = &mut next.pinned {
            let remove_aliases = pins.iter().any(|item| item.id == id && item.is_folder())
                && !library.has_custom_app(id);
            pins.retain(|item| item.id != id);
            if remove_aliases {
                SearchAliases::remove_id(&mut next, id)?;
            }
        }
        Ok(next)
    }

    pub(super) fn pin_order_after_move(&self, id: &str, target: &str) -> Result<Vec<String>> {
        let mut order: Vec<_> = self.pinned.iter().map(|item| item.id.clone()).collect();
        let (Some(from), Some(to)) = (
            order.iter().position(|pin| pin == id),
            order.iter().position(|pin| pin == target),
        ) else {
            return Err(DataError::new(
                "reorder home pins",
                "pin no longer available",
            ));
        };
        let pin = order.remove(from);
        order.insert(to, pin);
        Ok(order)
    }
}

impl Store<ApplicationLibrary> {
    /// Resolve against the committed library inside the writer transaction, so
    /// concurrent pins cannot overwrite each other. Rebuild after success only.
    pub fn set_pinned(
        &self,
        visible: &[AppItem],
        tools: &[AppItem],
        id: &str,
        pinned: bool,
    ) -> Result<Arc<ApplicationLibrary>> {
        self.update(|library| Catalog::new(visible, library, tools).with_pin(library, id, pinned))
    }
}

fn alias_eligible(item: &AppItem) -> bool {
    !item.id.is_empty() && item.source != "System" && !item.is_launch_group()
}

fn catalogue_alias_terms<'a>(
    apps: &'a BTreeMap<String, Arc<AppItem>>,
    tools: &'a [Arc<AppItem>],
    groups: &'a Index,
) -> impl Iterator<Item = (String, &'a str)> {
    let names = apps
        .values()
        .map(|item| (normalize(&item.name), item.name.as_str()));
    let explicit = tools.iter().chain(groups.items()).flat_map(|item| {
        std::iter::once(&item.name)
            .chain(item.keywords.iter().flatten())
            .map(move |term| (normalize(term), item.name.as_str()))
    });
    names.chain(explicit)
}

fn active_aliases(
    library: &ApplicationLibrary,
    apps: &BTreeMap<String, Arc<AppItem>>,
    tools: &[Arc<AppItem>],
    groups: &Index,
) -> (ManualAliases, BTreeSet<String>) {
    let Ok(rows) = SearchAliases::index_keys(library) else {
        return Default::default();
    };
    if rows.is_empty() {
        return Default::default();
    }

    let mut active = ManualAliases::with_capacity(rows.iter().map(|(_, keys)| keys.len()).sum());
    let mut suspended = BTreeSet::new();
    for (id, keys) in rows {
        let owner = apps.get(id).filter(|item| alias_eligible(item));
        for key in keys {
            // Missing owners still reserve their keys. Keep an empty entry
            // until all owners have been seen, including a third duplicate.
            match active.entry(key) {
                std::collections::hash_map::Entry::Vacant(slot) => {
                    slot.insert(owner.cloned().into_iter().collect());
                }
                std::collections::hash_map::Entry::Occupied(mut slot) => {
                    if let Some(previous) = slot.get_mut().pop() {
                        suspended.insert(previous.id.clone());
                    }
                    if let Some(item) = owner {
                        suspended.insert(item.id.clone());
                    }
                }
            }
        }
    }
    active.retain(|_, owners| !owners.is_empty());
    let mut reserve = |key: &str| {
        if let Some(owners) = active.remove(key) {
            suspended.extend(owners.iter().map(|item| item.id.clone()));
        }
    };
    for key in system_tools::reserved_aliases().keys() {
        reserve(key);
    }
    for (key, _) in catalogue_alias_terms(apps, tools, groups) {
        reserve(&key);
    }
    (active, suspended)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::launch_groups::Group;

    #[test]
    fn limited_home_preserves_history_ties_and_filters_before_ranking() {
        let apps = [
            ("pinned", "Pinned", "Manual"),
            ("dismissed", "Dismissed", "Desktop"),
            ("recent", "Tool", "Start Menu"),
            ("other", "Z", "Manual"),
            ("tie-b", "alpha", "Desktop"),
            ("tie-a", "Alpha", "Desktop"),
            ("last", "Beta", "Desktop"),
        ]
        .map(|(id, name, source)| AppItem {
            id: id.into(),
            name: name.into(),
            source: source.into(),
            ..AppItem::default()
        });
        let mut library = ApplicationLibrary::empty().with_new_pin(&apps[0]).unwrap();
        library.frequent_dismissals.insert("dismissed".into(), 2);
        let mut groups = Collection::default();
        for id in ["group:z", "group:a", "group:unused"] {
            groups.groups.push(Group {
                id: id.into(),
                name: id.into(),
                ..Group::default()
            });
        }
        let catalog = Catalog::with_groups(apps.into(), &library, &[], &groups);
        let now = DateTime::UNIX_EPOCH;
        let mut history = History::default();
        for id in [
            "dismissed",
            "pinned",
            "recent",
            "group:z",
            "group:a",
            "dismissed",
        ] {
            history = history.record(id, "", now.fixed_offset()).unwrap();
        }
        let expected = [
            "recent", "group:z", "group:a", "other", "tie-a", "tie-b", "last",
        ];
        for limit in 0..=expected.len() + 1 {
            let home = catalog
                .home_with_frequent_limit(&history, now, limit)
                .unwrap();
            assert_eq!(
                home.frequent
                    .iter()
                    .map(|i| i.id.as_str())
                    .collect::<Vec<_>>(),
                &expected[..limit.min(expected.len())]
            );
        }
    }

    #[test]
    fn repeated_or_missing_owners_suspend_only_the_conflicting_keys() {
        let apps = ["one", "two", "three"].map(|id| AppItem {
            id: id.into(),
            name: id.into(),
            ..AppItem::default()
        });
        let mut library = ApplicationLibrary::empty();
        library.unknown.insert(
            crate::core::search_aliases::KEY.into(),
            serde_json::json!({
                "version": 1,
                "by_id": {
                    "one": ["x-one", "shared", "lost"],
                    "two": ["SHARED"],
                    "three": ["Shared"],
                    "missing": ["LOST"]
                }
            }),
        );
        let catalog = Catalog::new(&apps, &library, &[]);
        for app in &apps {
            assert!(catalog.alias_suspended(&app.id));
        }
        assert!(!catalog.alias_suspended("missing"));
        let hits = |q| catalog.index.query(q, 3, false, &BTreeMap::new(), 0.0);
        assert!(hits("shared").is_empty());
        assert!(hits("lost").is_empty());
        assert_eq!(hits("X-ONE")[0].item.id, "one");
    }

    #[test]
    fn exact_alias_ranks_before_application_limit_for_both_searches() {
        let target = AppItem {
            id: "target".into(),
            name: "Video Editor".into(),
            path: r"C:\SyntheticApps\editor.exe".into(),
            ..AppItem::default()
        };
        let prefix = AppItem {
            id: "prefix".into(),
            name: "Dynamic Video".into(),
            path: r"C:\SyntheticApps\dynamic.exe".into(),
            ..AppItem::default()
        };
        let apps = [target, prefix];
        let mut library = ApplicationLibrary::empty().with_new_pin(&apps[1]).unwrap();
        let mut aliases = SearchAliases::default();
        aliases.by_id.insert("target".into(), vec!["DY".into()]);
        aliases.write(&mut library).unwrap();
        let catalog = Catalog::new(&apps, &library, &[]);
        let config = Config {
            max_results: 1,
            ..Config::default()
        };
        let history = History::default();
        let now = DateTime::UNIX_EPOCH;
        for hits in [
            catalog.search("dy", &config, &history, now).unwrap(),
            catalog
                .search_group_candidates("dy", &config, &history, now)
                .unwrap(),
        ] {
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].item.id, "target");
            assert_eq!(hits[0].score, 1500.0);
        }
    }

    #[test]
    fn changed_catalogue_suspends_only_conflicting_aliases() {
        let app = |id: &str, name: &str| AppItem {
            id: id.into(),
            name: name.into(),
            ..AppItem::default()
        };
        let apps = [app("target", "Video Editor"), app("exact", "DY")];
        let mut library = ApplicationLibrary::empty();
        let mut aliases = SearchAliases::default();
        aliases.by_id.insert(
            "target".into(),
            ["dy", "free-alias", "group-label", "fixture-tool"]
                .map(str::to_owned)
                .to_vec(),
        );
        aliases.write(&mut library).unwrap();
        let mut groups = Collection::default();
        groups.groups.push(Group {
            id: "group:one".into(),
            name: "Our group".into(),
            aliases: vec!["group-label".into()],
            ..Group::default()
        });
        let tool = AppItem {
            source: "System".into(),
            keywords: Some(vec!["fixture-tool".into()]),
            ..app("system:fixture", "Fixture menu")
        };
        let catalog = Catalog::with_groups(apps.to_vec(), &library, &[tool], &groups);
        let config = Config::default();
        let history = History::default();
        let now = DateTime::UNIX_EPOCH;
        let search =
            |catalog: &Catalog, query| catalog.search(query, &config, &history, now).unwrap();
        assert!(catalog.alias_suspended("target"));
        assert!(catalog.alias_eligible("target"));
        assert!(!catalog.alias_eligible("system:fixture"));
        assert!(!catalog.alias_eligible("group:one"));
        assert_eq!(
            catalog.reserved_alias_owner("fixture-tool"),
            Some("Fixture menu")
        );
        for (query, owner) in [
            ("dy", "exact"),
            ("group-label", "group:one"),
            ("fixture-tool", "system:fixture"),
        ] {
            let hits = search(&catalog, query);
            assert_eq!(hits[0].item.id, owner);
            assert!(hits.iter().all(|hit| hit.item.id != "target"));
        }
        assert_eq!(search(&catalog, "free-alias")[0].item.id, "target");
        assert_eq!(SearchAliases::read(&library).unwrap().by_id, aliases.by_id);
        let rebuilt = Catalog::new(&apps[..1], &library, &[]);
        assert!(!rebuilt.alias_suspended("target"));
        assert_eq!(search(&rebuilt, "dy")[0].item.id, "target");
    }

    #[test]
    fn phrase_search_merges_stable_scores_without_expanding_tools_or_group_aliases() {
        let plain = AppItem {
            id: "plain".into(),
            name: "重庆工具".into(),
            ..AppItem::default()
        };
        let used = AppItem {
            id: "used".into(),
            ..plain.clone()
        };
        let pinned = AppItem {
            id: "pinned".into(),
            ..plain.clone()
        };
        let exact = AppItem {
            id: "exact".into(),
            name: "Chongqing".into(),
            ..AppItem::default()
        };
        let tool = AppItem {
            id: "tool".into(),
            source: "System".into(),
            ..plain.clone()
        };
        let mut groups = Collection::default();
        groups.groups.push(Group {
            id: "group:one".into(),
            name: "Chongqing".into(),
            aliases: vec!["重庆工具".into()],
            ..Group::default()
        });
        groups.groups.push(Group {
            id: "group:alias".into(),
            name: "工作".into(),
            aliases: vec!["重庆".into()],
            ..Group::default()
        });
        let library = ApplicationLibrary::empty().with_new_pin(&pinned).unwrap();
        let apps = [used, pinned, exact, plain];
        let catalog = Catalog::with_groups(apps.to_vec(), &library, &[tool], &groups);
        let now = DateTime::UNIX_EPOCH;
        let history = History::default()
            .record("used", "chongqing", now.fixed_offset())
            .unwrap();
        let mut config = Config::default();
        config.search.fuzzy = false;
        let ids = |query| {
            catalog
                .search(query, &config, &history, now)
                .unwrap()
                .into_iter()
                .map(|result| result.item.id.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            ids("chongqing"),
            ["exact", "group:one", "pinned", "used", "plain"]
        );
        assert_eq!(
            ids("zhongqing"),
            [
                "pinned",
                "used",
                "plain",
                "tool",
                "group:one",
                "group:alias"
            ]
        );
    }

    #[test]
    fn phrase_search_finds_saved_group_names_and_mixed_application_readings() {
        let music = AppItem {
            id: "music".into(),
            name: "网易云音乐".into(),
            ..AppItem::default()
        };
        let mut groups = Collection::default();
        for (id, name) in [
            ("group:city", "长安"),
            ("group:bank", "银行"),
            ("group:broker", "长江证券"),
        ] {
            groups.groups.push(Group {
                id: id.into(),
                name: name.into(),
                ..Group::default()
            });
        }
        let catalog = Catalog::with_groups(vec![music], &ApplicationLibrary::empty(), &[], &groups);
        let history = History::default();
        let mut config = Config::default();
        for fuzzy in [false, true] {
            config.search.fuzzy = fuzzy;
            for (query, expected) in [
                ("changan", "group:city"),
                ("zhangan", "group:city"),
                ("yinhang", "group:bank"),
                ("yinxing", "group:bank"),
                ("cjzq", "group:broker"),
                ("changjiangzhengquan", "group:broker"),
                ("wyyyinyue", "music"),
            ] {
                let hits = catalog
                    .search(query, &config, &history, DateTime::UNIX_EPOCH)
                    .unwrap();
                assert_eq!(
                    hits.iter()
                        .map(|hit| hit.item.id.as_str())
                        .collect::<Vec<_>>(),
                    [expected],
                    "{query} fuzzy={fuzzy}"
                );
            }
        }
    }

    #[test]
    fn group_candidate_search_filters_before_taking_the_top_result() {
        let compatible = AppItem {
            id: "studio-app".into(),
            name: "Studio Painter".into(),
            path: r"C:\SyntheticApps\StudioPainter.exe".into(),
            ..AppItem::default()
        };
        let document = AppItem {
            id: "studio-document".into(),
            name: "Studio".into(),
            path: r"C:\SyntheticApps\studio.txt".into(),
            ..AppItem::default()
        };
        let system = AppItem {
            id: "studio-system".into(),
            name: "Studio".into(),
            source: "System".into(),
            ..AppItem::default()
        };
        let config = Config {
            max_results: 1,
            ..Config::default()
        };
        let history = History::default();
        let now = DateTime::UNIX_EPOCH;
        let library = ApplicationLibrary::default();

        for (applications, tools, winner) in [
            (
                vec![compatible.clone(), document.clone()],
                vec![],
                &document,
            ),
            (vec![compatible.clone()], vec![system.clone()], &system),
        ] {
            let catalog = Catalog::new(&applications, &library, &tools);
            let main = catalog.search("Studio", &config, &history, now).unwrap();
            assert_eq!(main[0].item.id, winner.id);

            let candidates = catalog
                .search_group_candidates("Studio", &config, &history, now)
                .unwrap();
            assert_eq!(candidates.len(), 1);
            assert_eq!(candidates[0].item.id, compatible.id);
            assert!(catalog.group_candidate(&winner.id).is_none());
        }
    }
}
