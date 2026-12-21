use crate::runtime::RuntimeIndex;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnershipDecision {
    pub owned: bool,
    pub released: bool,
}

pub fn check_app_ownership(
    index: &RuntimeIndex,
    app_id: u32,
    steam_owned: bool,
) -> OwnershipDecision {
    let owned = steam_owned || index.is_app_unlocked(app_id);
    OwnershipDecision {
        owned,
        released: owned,
    }
}

#[cfg(test)]
mod tests {
    use crate::runtime::{RuntimeIndex, RuntimeUpdate};

    use super::*;

    #[test]
    fn configured_app_is_owned_even_when_steam_says_no() {
        let index = RuntimeIndex::new();
        index.replace_source(
            "config",
            RuntimeUpdate {
                app_unlocks: vec![480],
                ..RuntimeUpdate::default()
            },
        );

        assert_eq!(
            check_app_ownership(&index, 480, false),
            OwnershipDecision {
                owned: true,
                released: true
            }
        );
    }

    #[test]
    fn unconfigured_app_preserves_steam_answer() {
        let index = RuntimeIndex::new();

        assert!(!check_app_ownership(&index, 480, false).owned);
        assert!(check_app_ownership(&index, 480, true).owned);
    }
}
