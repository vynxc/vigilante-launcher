use std::path::Path;

use crate::manifest::depotcache_manifest_size_at_path;
use crate::runtime::RuntimeIndex;

pub const DEPOT_KEY_LEN: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnershipInputs {
    pub app_id: u32,
    pub steam_owned: bool,
    pub app_list_requested: bool,
    pub current_steam_id: u32,
    pub low_violence: bool,
    pub region_restricted: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SteamOwnershipDecision {
    pub owned: bool,
    pub released: bool,
    pub clear_low_violence: bool,
    pub clear_region_restriction: bool,
}

pub fn decide_check_app_ownership(
    index: &RuntimeIndex,
    input: OwnershipInputs,
) -> SteamOwnershipDecision {
    let mut decision = SteamOwnershipDecision {
        owned: input.steam_owned,
        released: input.steam_owned,
        clear_low_violence: input.low_violence,
        clear_region_restriction: input.region_restricted,
    };

    if !input.app_list_requested || input.current_steam_id == 0 {
        return decision;
    }

    if index.is_app_unlocked(input.app_id) {
        decision.owned = true;
        decision.released = true;
    }

    decision
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DepotEntry {
    pub depot_id: u32,
    pub app_id: u32,
    pub manifest_gid: u64,
    pub manifest_size: u64,
    pub depot_from_app: u32,
    pub reserved: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DepotPatchReport {
    pub entries_seen: usize,
    pub entries_patched: usize,
}

pub fn patch_depot_entries(
    index: &RuntimeIndex,
    entries: &mut [DepotEntry],
    steam_dir: Option<&Path>,
) -> DepotPatchReport {
    let mut report = DepotPatchReport {
        entries_seen: entries.len(),
        entries_patched: 0,
    };

    for entry in entries {
        if !index.should_intercept(entry.app_id, entry.depot_id) {
            continue;
        }

        let old = *entry;
        if let Some(gid) = index.manifest_pin(entry.depot_id).filter(|gid| *gid != 0) {
            entry.manifest_gid = gid;
        }

        let size = index.manifest_size(entry.depot_id).or_else(|| {
            steam_dir
                .filter(|_| entry.manifest_gid != 0)
                .and_then(|dir| {
                    depotcache_manifest_size_at_path(dir, entry.depot_id, entry.manifest_gid)
                })
        });
        if let Some(size) = size.filter(|size| *size > 0) {
            entry.manifest_size = size;
        }

        if *entry != old {
            report.entries_patched += 1;
        }
    }

    report
}

pub fn prepare_depot_key(index: &RuntimeIndex, depot_id: u32) -> Option<[u8; DEPOT_KEY_LEN]> {
    let key = index.depot_key(depot_id)?;
    key.as_slice().try_into().ok()
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyntheticUtlBuffer {
    pub data: Vec<u8>,
    pub get: i32,
    pub put: i32,
    pub max_put: i32,
}

pub fn inject_depot_key(buffer: &mut SyntheticUtlBuffer, key: &[u8]) -> Result<(), &'static str> {
    if key.len() != DEPOT_KEY_LEN {
        return Err("depot key wrong length");
    }
    if buffer.data.len() < DEPOT_KEY_LEN {
        return Err("buffer not allocated");
    }

    buffer.data[..DEPOT_KEY_LEN].copy_from_slice(key);
    buffer.get = 0;
    buffer.put = DEPOT_KEY_LEN as i32;
    buffer.max_put = DEPOT_KEY_LEN as i32;
    Ok(())
}

#[cfg(test)]
mod tests {
    use tempfile::tempdir;

    use crate::manifest::synthetic_manifest_with_mapping_sizes;
    use crate::runtime::{ManifestPin, RuntimeUpdate};

    use super::*;

    #[test]
    fn ownership_unlock_requires_app_list_and_steam_id() {
        let index = RuntimeIndex::new();
        index.replace_source(
            "lua",
            RuntimeUpdate {
                app_unlocks: vec![480],
                ..RuntimeUpdate::default()
            },
        );

        assert!(
            !decide_check_app_ownership(
                &index,
                OwnershipInputs {
                    app_id: 480,
                    steam_owned: false,
                    app_list_requested: false,
                    current_steam_id: 123,
                    low_violence: true,
                    region_restricted: true,
                }
            )
            .owned
        );
        assert!(
            decide_check_app_ownership(
                &index,
                OwnershipInputs {
                    app_id: 480,
                    steam_owned: false,
                    app_list_requested: true,
                    current_steam_id: 123,
                    low_violence: true,
                    region_restricted: true,
                }
            )
            .owned
        );
    }

    #[test]
    fn patch_depot_entries_applies_manifest_pin_and_size() {
        let index = RuntimeIndex::new();
        index.replace_source(
            "lua",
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
        let mut entries = [DepotEntry {
            app_id: 10,
            depot_id: 20,
            manifest_gid: 1,
            manifest_size: 2,
            ..DepotEntry::default()
        }];

        let report = patch_depot_entries(&index, &mut entries, None);

        assert_eq!(report.entries_patched, 1);
        assert_eq!(entries[0].manifest_gid, 30);
        assert_eq!(entries[0].manifest_size, 40);
    }

    #[test]
    fn patch_depot_entries_uses_depotcache_size_after_gid_patch() {
        let dir = tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("depotcache")).unwrap();
        std::fs::write(
            dir.path().join("depotcache").join("20_30.manifest"),
            synthetic_manifest_with_mapping_sizes(&[50, 7]),
        )
        .unwrap();
        let index = RuntimeIndex::new();
        index.replace_source(
            "lua",
            RuntimeUpdate {
                app_unlocks: vec![10],
                manifest_pins: vec![ManifestPin {
                    depot_id: 20,
                    gid: 30,
                    size: None,
                }],
                ..RuntimeUpdate::default()
            },
        );
        let mut entries = [DepotEntry {
            app_id: 10,
            depot_id: 20,
            manifest_gid: 1,
            manifest_size: 2,
            ..DepotEntry::default()
        }];

        patch_depot_entries(&index, &mut entries, Some(dir.path()));

        assert_eq!(entries[0].manifest_gid, 30);
        assert_eq!(entries[0].manifest_size, 57);
    }

    #[test]
    fn patch_depot_entries_ignores_unmanaged_depots() {
        let index = RuntimeIndex::new();
        let mut entries = [DepotEntry {
            app_id: 10,
            depot_id: 20,
            manifest_gid: 1,
            manifest_size: 2,
            ..DepotEntry::default()
        }];

        let report = patch_depot_entries(&index, &mut entries, None);

        assert_eq!(report.entries_patched, 0);
        assert_eq!(entries[0].manifest_gid, 1);
        assert_eq!(entries[0].manifest_size, 2);
    }

    #[test]
    fn depot_key_prepare_and_inject_require_exact_key_length() {
        let index = RuntimeIndex::new();
        index.replace_source(
            "bad",
            RuntimeUpdate {
                depot_keys: vec![(20, vec![1; 31])],
                ..RuntimeUpdate::default()
            },
        );
        assert_eq!(prepare_depot_key(&index, 20), None);

        index.replace_source(
            "good",
            RuntimeUpdate {
                depot_keys: vec![(20, vec![7; DEPOT_KEY_LEN])],
                ..RuntimeUpdate::default()
            },
        );
        let key = prepare_depot_key(&index, 20).unwrap();
        let mut buffer = SyntheticUtlBuffer {
            data: vec![0; DEPOT_KEY_LEN],
            get: 9,
            put: 9,
            max_put: 9,
        };

        inject_depot_key(&mut buffer, &key).unwrap();

        assert_eq!(buffer.data, vec![7; DEPOT_KEY_LEN]);
        assert_eq!(buffer.get, 0);
        assert_eq!(buffer.put, DEPOT_KEY_LEN as i32);
        assert_eq!(buffer.max_put, DEPOT_KEY_LEN as i32);
    }
}
