//! The scanner supplies visible applications; RS-10 owns discovery and noise
//! filtering. This snapshot merges explicit user entries, pins and system tools.

use super::config::Config;
use super::data::{ApplicationLibrary, History};
use super::launch_groups::Collection;
use super::model::AppItem;
use super::normalize::normalize;
use super::search::{Index, SearchResult};
use super::storage::Store;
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
}

impl Catalog {
    /// Build on a bounded background worker before publishing the snapshot.
    /// Input must already have the scanner's deduplication/filtering applied.
    pub fn new(visible: &[AppItem], library: &ApplicationLibrary, tools: &[AppItem]) -> Self {
        Self::with_groups(visible, library, tools, &Collection::default())
    }

    pub(super) fn with_groups(
        visible: &[AppItem],
        library: &ApplicationLibrary,
        tools: &[AppItem],
        groups: &Collection,
    ) -> Self {
        let mut visible = visible.to_vec();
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
        let group_index = Index::new(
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
        Self {
            index: Index::new(items.values().cloned()),
            tool_index: Index::new(tools.iter().cloned()),
            group_index,
            application_count: items.values().filter(|item| !item.is_folder()).count(),
            items,
            tools,
            pinned,
            frequent_dismissals: library.frequent_dismissals.clone(),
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
        let mut frequent = self
            .index
            .query("", self.index.len(), false, &BTreeMap::new(), 0.0)
            .into_iter()
            .map(|result| result.item)
            .collect::<Vec<_>>();
        frequent.extend(
            self.group_index
                .items()
                .filter(|item| history.launch_count(&item.id) > 0)
                .cloned(),
        );
        // Personal history precedes cold-start priority, independently of the
        // search history setting; stable ties retain the search baseline order.
        frequent.retain(|item| {
            !ids.contains(item.id.as_str())
                && !self
                    .frequent_dismissals
                    .get(&item.id)
                    .is_some_and(|&count| count == history.launch_count(&item.id))
        });
        frequent.sort_by(|a, b| weight(&b.id).total_cmp(&weight(&a.id)));
        frequent.truncate(frequent_limit);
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
            pins.retain(|item| item.id != id);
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
