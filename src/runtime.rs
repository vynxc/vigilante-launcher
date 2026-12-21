use std::collections::{HashMap, HashSet};
use std::time::Instant;

use parking_lot::Mutex;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SourceStats {
    pub app_unlocks: u64,
    pub depot_keys: u64,
    pub manifest_pins: u64,
    pub pics_tokens: u64,
    pub total: u64,
    pub last_push: Option<Instant>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct SourceContribution {
    order: u64,
    app_unlocks: HashSet<u32>,
    depot_keys: HashMap<u32, Vec<u8>>,
    manifest_pins: HashMap<u32, u64>,
    manifest_sizes: HashMap<u32, u64>,
    pics_tokens: HashMap<u32, u64>,
    stats: SourceStats,
}

#[derive(Debug, Default)]
struct State {
    configured_apps: HashSet<u32>,
    sources: HashMap<String, SourceContribution>,
    next_order: u64,
}

#[derive(Debug, Default)]
pub struct RuntimeIndex {
    state: Mutex<State>,
}

impl RuntimeIndex {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_configured_apps<I>(&self, apps: I)
    where
        I: IntoIterator<Item = u32>,
    {
        let mut state = self.state.lock();
        state.configured_apps = apps.into_iter().collect();
    }

    pub fn replace_source(&self, source: impl Into<String>, update: RuntimeUpdate) {
        let source = source.into();
        let mut contribution = SourceContribution::default();

        for app_id in update.app_unlocks {
            contribution.app_unlocks.insert(app_id);
            contribution.stats.app_unlocks += 1;
        }
        for (depot_id, key) in update.depot_keys {
            contribution.depot_keys.insert(depot_id, key);
            contribution.stats.depot_keys += 1;
        }
        for pin in update.manifest_pins {
            contribution.manifest_pins.insert(pin.depot_id, pin.gid);
            if let Some(size) = pin.size.filter(|size| *size > 0) {
                contribution.manifest_sizes.insert(pin.depot_id, size);
            }
            contribution.stats.manifest_pins += 1;
        }
        for (app_id, token) in update.pics_tokens {
            contribution.pics_tokens.insert(app_id, token);
            contribution.stats.pics_tokens += 1;
        }
        contribution.stats.total = contribution.stats.app_unlocks
            + contribution.stats.depot_keys
            + contribution.stats.manifest_pins
            + contribution.stats.pics_tokens;
        if contribution.stats.total > 0 {
            contribution.stats.last_push = Some(Instant::now());
        }

        let mut state = self.state.lock();
        if contribution.stats.total == 0 {
            state.sources.remove(&source);
        } else {
            contribution.order = state.next_order;
            state.next_order = state.next_order.saturating_add(1);
            state.sources.insert(source, contribution);
        }
    }

    pub fn remove_source(&self, source: &str) {
        self.state.lock().sources.remove(source);
    }

    pub fn clear_sources(&self) {
        self.state.lock().sources.clear();
    }

    pub fn is_app_unlocked(&self, app_id: u32) -> bool {
        let state = self.state.lock();
        state.configured_apps.contains(&app_id)
            || state
                .sources
                .values()
                .any(|source| source.app_unlocks.contains(&app_id))
    }

    pub fn managed_app_ids(&self) -> Vec<u32> {
        let state = self.state.lock();
        let mut out = state.configured_apps.clone();
        for source in state.sources.values() {
            out.extend(source.app_unlocks.iter().copied());
            out.extend(source.pics_tokens.keys().copied());
        }
        let mut out: Vec<u32> = out.into_iter().collect();
        out.sort_unstable();
        out
    }

    pub fn depot_key(&self, depot_id: u32) -> Option<Vec<u8>> {
        let state = self.state.lock();
        state
            .sources
            .values()
            .filter_map(|source| {
                source
                    .depot_keys
                    .get(&depot_id)
                    .map(|key| (source.order, key))
            })
            .max_by_key(|(order, _)| *order)
            .map(|(_, key)| key.clone())
    }

    pub fn manifest_pin(&self, depot_id: u32) -> Option<u64> {
        let state = self.state.lock();
        state
            .sources
            .values()
            .filter_map(|source| {
                source
                    .manifest_pins
                    .get(&depot_id)
                    .map(|gid| (source.order, *gid))
            })
            .max_by_key(|(order, _)| *order)
            .map(|(_, gid)| gid)
    }

    pub fn manifest_size(&self, depot_id: u32) -> Option<u64> {
        let state = self.state.lock();
        state
            .sources
            .values()
            .filter_map(|source| {
                source
                    .manifest_sizes
                    .get(&depot_id)
                    .map(|size| (source.order, *size))
            })
            .max_by_key(|(order, _)| *order)
            .map(|(_, size)| size)
    }

    pub fn pics_token(&self, app_id: u32) -> Option<u64> {
        let state = self.state.lock();
        state
            .sources
            .values()
            .filter_map(|source| {
                source
                    .pics_tokens
                    .get(&app_id)
                    .map(|token| (source.order, *token))
            })
            .max_by_key(|(order, _)| *order)
            .map(|(_, token)| token)
    }

    pub fn should_intercept(&self, app_id: u32, depot_id: u32) -> bool {
        self.is_app_unlocked(app_id)
            || self.depot_key(depot_id).is_some()
            || self.manifest_pin(depot_id).is_some()
    }

    pub fn snapshot_manifest_sizes(&self) -> HashMap<u32, u64> {
        let state = self.state.lock();
        let mut out = HashMap::new();
        let mut sources: Vec<_> = state.sources.values().collect();
        sources.sort_by_key(|source| source.order);
        for source in sources {
            out.extend(source.manifest_sizes.iter().map(|(k, v)| (*k, *v)));
        }
        out
    }

    pub fn snapshot_depot_keys(&self) -> HashMap<u32, Vec<u8>> {
        let state = self.state.lock();
        let mut out = HashMap::new();
        let mut sources: Vec<_> = state.sources.values().collect();
        sources.sort_by_key(|source| source.order);
        for source in sources {
            out.extend(
                source
                    .depot_keys
                    .iter()
                    .map(|(depot_id, key)| (*depot_id, key.clone())),
            );
        }
        out
    }

    pub fn snapshot_source_stats(&self) -> HashMap<String, SourceStats> {
        let state = self.state.lock();
        state
            .sources
            .iter()
            .map(|(name, source)| (name.clone(), source.stats.clone()))
            .collect()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuntimeUpdate {
    pub app_unlocks: Vec<u32>,
    pub depot_keys: Vec<(u32, Vec<u8>)>,
    pub manifest_pins: Vec<ManifestPin>,
    pub pics_tokens: Vec<(u32, u64)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ManifestPin {
    pub depot_id: u32,
    pub gid: u64,
    pub size: Option<u64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_replacement_removes_deleted_lua_contributions() {
        let idx = RuntimeIndex::new();
        idx.replace_source(
            "a.lua",
            RuntimeUpdate {
                app_unlocks: vec![10],
                manifest_pins: vec![ManifestPin {
                    depot_id: 20,
                    gid: 30,
                    size: Some(40),
                }],
                ..RuntimeUpdate::default()
            },
        );
        idx.replace_source(
            "b.lua",
            RuntimeUpdate {
                app_unlocks: vec![10, 11],
                ..RuntimeUpdate::default()
            },
        );

        idx.remove_source("a.lua");

        assert!(idx.is_app_unlocked(10));
        assert!(idx.is_app_unlocked(11));
        assert_eq!(idx.manifest_pin(20), None);
        assert_eq!(idx.manifest_size(20), None);
    }

    #[test]
    fn snapshot_depot_keys_uses_last_source_update() {
        let idx = RuntimeIndex::new();
        idx.replace_source(
            "a.lua",
            RuntimeUpdate {
                depot_keys: vec![(10, vec![1; 32])],
                ..RuntimeUpdate::default()
            },
        );
        idx.replace_source(
            "b.lua",
            RuntimeUpdate {
                depot_keys: vec![(10, vec![2; 32]), (11, vec![3; 32])],
                ..RuntimeUpdate::default()
            },
        );

        let keys = idx.snapshot_depot_keys();

        assert_eq!(keys.get(&10), Some(&vec![2; 32]));
        assert_eq!(keys.get(&11), Some(&vec![3; 32]));
    }

    #[test]
    fn intercept_checks_app_and_matching_depot_only() {
        let idx = RuntimeIndex::new();
        idx.replace_source(
            "a.lua",
            RuntimeUpdate {
                app_unlocks: vec![1000],
                manifest_pins: vec![ManifestPin {
                    depot_id: 2000,
                    gid: 3000,
                    size: None,
                }],
                ..RuntimeUpdate::default()
            },
        );

        assert!(idx.should_intercept(1000, 1));
        assert!(idx.should_intercept(1, 2000));
        assert!(!idx.should_intercept(2, 3));
    }

    #[test]
    fn duplicate_runtime_values_are_last_source_update_wins() {
        let idx = RuntimeIndex::new();
        idx.replace_source(
            "a.lua",
            RuntimeUpdate {
                depot_keys: vec![(200, vec![1; 32])],
                manifest_pins: vec![ManifestPin {
                    depot_id: 200,
                    gid: 300,
                    size: Some(400),
                }],
                pics_tokens: vec![(100, 500)],
                ..RuntimeUpdate::default()
            },
        );
        idx.replace_source(
            "b.lua",
            RuntimeUpdate {
                depot_keys: vec![(200, vec![2; 32])],
                manifest_pins: vec![ManifestPin {
                    depot_id: 200,
                    gid: 301,
                    size: Some(401),
                }],
                pics_tokens: vec![(100, 501)],
                ..RuntimeUpdate::default()
            },
        );

        assert_eq!(idx.depot_key(200), Some(vec![2; 32]));
        assert_eq!(idx.manifest_pin(200), Some(301));
        assert_eq!(idx.manifest_size(200), Some(401));
        assert_eq!(idx.pics_token(100), Some(501));

        idx.replace_source(
            "a.lua",
            RuntimeUpdate {
                depot_keys: vec![(200, vec![3; 32])],
                manifest_pins: vec![ManifestPin {
                    depot_id: 200,
                    gid: 302,
                    size: Some(402),
                }],
                pics_tokens: vec![(100, 502)],
                ..RuntimeUpdate::default()
            },
        );

        assert_eq!(idx.depot_key(200), Some(vec![3; 32]));
        assert_eq!(idx.manifest_pin(200), Some(302));
        assert_eq!(idx.manifest_size(200), Some(402));
        assert_eq!(idx.pics_token(100), Some(502));
    }
}
