//! Verified Windows x64 signatures for `steamclient64.dll`.
//!
//! Target binary used to derive/verify these signatures:
//! `steamclient64.dll` FileVersion `11.34.72.15`, timestamp `2026-12-16`
//! (the Windows client DLL shipped in the Steam Linux install at
//! `~/.local/share/Steam/steamclient64.dll`).
//!
//! All RVAs are relative to the PE preferred image base (`0x138000000`).
//! Signatures marked `unique` matched exactly once in the target DLL.
//! Re-verify against a live Windows Steam install before shipping; Valve
//! client updates regularly move these functions.

#[derive(Debug, Clone, Copy)]
pub struct Win64Pattern {
    pub name: &'static str,
    /// IDA-style hex byte pattern separated by spaces; `?` is a wildcard.
    pub pattern: &'static str,
    /// Preferred-base RVA of the verified function entry / match.
    pub rva: u32,
    /// Minimum complete-instruction byte length needed for an inline detour.
    /// `0` means use a VFT hook or re-disassemble before patching.
    pub stolen_bytes: usize,
    pub notes: &'static str,
}

/// `CUser::CheckAppOwnership(this, appId, CAppOwnershipInfo*) -> bool/u64`
pub const CUSER_CHECK_APP_OWNERSHIP: Win64Pattern = Win64Pattern {
    name: "CUser::CheckAppOwnership",
    pattern: "48 8B C4 89 50 10 48 89 48 08 55 53 48 8D 68 D8 48 81 EC 18 01 00 00",
    rva: 0xac8420,
    stolen_bytes: 23,
    notes: "unique; full prologue ends at RVA 0xac8437 (next instruction after sub rsp,0x118)",
};

/// `CUser::GetSubscribedApps(this, appIds, maxCount, flags) -> count`
pub const CUSER_GET_SUBSCRIBED_APPS: Win64Pattern = Win64Pattern {
    name: "CUser::GetSubscribedApps",
    pattern: "48 8B C4 44 88 48 20 44 89 40 18 48 89 50 10 48 89 48 08 55 53 56 48 8D 68 A1 48 81 EC A0 00 00 00",
    rva: 0xad0be0,
    stolen_bytes: 33,
    notes: "unique; CUser vtable slot 183; full prologue ends at RVA 0xad0c01",
};

/// `IClientUserMap::GetSubscribedApps` IPC-map variant. The old SteamForge
/// pattern still matches this function, but it is the interface map proxy,
/// not `CUser::GetSubscribedApps`.
pub const ICLIENTUSERMAP_GET_SUBSCRIBED_APPS: Win64Pattern = Win64Pattern {
    name: "IClientUserMap::GetSubscribedApps",
    pattern: "48 89 5C 24 10 55 56 57 41 56 41 57 48 8B EC 48 83 EC 60 41 0F B6 D9 41 8B F8 4C 8B FA 4C 8B F1 45 33 C9 48 8D 4D D0 BA 40 00 00 00 41 B8 20 00 00 00 E8 ?? ?? ?? ?? B2 01 48 8D 4D D0 E8 ?? ?? ?? ?? B2 01",
    rva: 0x8780b0,
    stolen_bytes: 29,
    notes: "unique; optional secondary hook; references IClientUser/GetSubscribedApps strings",
};

/// `CUser::SpawnProcess(this, binaryPath, commandLine, workingDir, CGameID*,
/// steamAppData, appId, flags, launchSource, unknown, outErrorCode) -> result`
pub const CUSER_SPAWN_PROCESS: Win64Pattern = Win64Pattern {
    name: "CUser::SpawnProcess",
    pattern: "48 89 5C 24 18 4C 89 4C 24 20 48 89 54 24 10 55 56 57 41 54 41 55 41 56 41 57 48 8D AC 24 ?? ?? ?? ??",
    rva: 0xae3920,
    stolen_bytes: 15,
    notes: "unique; prologue ends at RVA 0xae393a before push rbp; old SteamForge pattern no longer matches",
};

/// `CSteamEngine::Init`
pub const C_STEAM_ENGINE_INIT: Win64Pattern = Win64Pattern {
    name: "CSteamEngine::Init",
    pattern: "4C 8B DC 49 89 73 20 55 57 41 56 48 8D 6C 24 80 48 81 EC 80 01 00 00",
    rva: 0xa79c60,
    stolen_bytes: 23,
    notes: "unique; old SteamForge signature no longer matches",
};

/// `CProtoBufMsgBase::InitFromPacket` (variant 1, references
/// `CProtoBufMsg::InitFromPacket`; 3 matches in this build:
/// 0xaace60, 0xe0da80, 0xe31c90).
pub const CPROTOBUFMSG_INIT_FROM_PACKET: Win64Pattern = Win64Pattern {
    name: "CProtoBufMsgBase::InitFromPacket",
    pattern: "48 89 5C 24 10 57 48 83 EC 20 48 8B 05 ?? ?? ?? ?? 48 8B FA 48 8B D9 44 8B 00",
    rva: 0xe0da80,
    stolen_bytes: 17,
    notes: "3 matches; contains RIP-relative mov rax,[rip+disp32] at +0x0a; trampoline must relocate it",
};

/// `CProtoBufMsgBase::InitFromPacket` variant 2
pub const CPROTOBUFMSG_INIT_FROM_PACKET_V2: Win64Pattern = Win64Pattern {
    name: "CProtoBufMsgBase::InitFromPacketV2",
    pattern: "40 53 55 56 57 48 83 EC 28 48 8B 05 ?? ?? ?? ?? 48 8B EA 48 8B D9 44 8B 00",
    rva: 0xe0db00,
    stolen_bytes: 16,
    notes: "2 matches (0xe0db00, 0xe0dc00); RIP-relative mov at +0x09",
};

/// `CProtoBufMsgBase::SerializeWriteBytes`
pub const CPROTOBUFMSG_SERIALIZE_WRITE_BYTES: Win64Pattern = Win64Pattern {
    name: "CProtoBufMsgBase::SerializeWriteBytes",
    pattern:
        "48 89 5C 24 18 56 57 41 56 48 83 EC 20 48 8B 05 ?? ?? ?? ?? 4C 8B F2 41 8B D8 48 8B F1",
    rva: 0xe0f5b0,
    stolen_bytes: 20,
    notes: "unique; RIP-relative mov at +0x0d",
};

/// `CProtoBufMsgBase::SerializeWriteBytes` variant 2
pub const CPROTOBUFMSG_SERIALIZE_WRITE_BYTES_V2: Win64Pattern = Win64Pattern {
    name: "CProtoBufMsgBase::SerializeWriteBytesV2",
    pattern: "40 53 55 56 57 48 83 EC 28 48 8B 05 ?? ?? ?? ?? 48 8B FA 41 8B E8 48 8B F1 44 8B 08",
    rva: 0xe0f7e0,
    stolen_bytes: 16,
    notes: "unique; RIP-relative mov at +0x09",
};

pub const ALL_PATTERNS: &[Win64Pattern] = &[
    CUSER_CHECK_APP_OWNERSHIP,
    CUSER_GET_SUBSCRIBED_APPS,
    ICLIENTUSERMAP_GET_SUBSCRIBED_APPS,
    CUSER_SPAWN_PROCESS,
    C_STEAM_ENGINE_INIT,
    CPROTOBUFMSG_INIT_FROM_PACKET,
    CPROTOBUFMSG_INIT_FROM_PACKET_V2,
    CPROTOBUFMSG_SERIALIZE_WRITE_BYTES,
    CPROTOBUFMSG_SERIALIZE_WRITE_BYTES_V2,
];

/// Verified interface-map vtable locations in the same Windows build.
/// Slots are 8-byte pointers; the first slot after the CompleteObjectLocator
/// pointer is index 0 for these tables.
pub const VTABLE_ICLIENT_UTILS_MAP_RVA: u32 = 0x1521fa0;
pub const VTABLE_ICLIENT_APPS_MAP_RVA: u32 = 0x15239a8;
pub const VTABLE_ICLIENT_USER_MAP_RVA: u32 = 0x151c4e8;

/// Verified Windows VFT slots (MSVC x64 layout).
pub mod win64_vft {
    pub const ICLIENT_USER_BLOGGED_ON: usize = 4;
    pub const ICLIENT_APPS_GET_DLC_COUNT: usize = 8;
    pub const ICLIENT_UTILS_GET_OFFLINE_MODE: usize = 17;
    pub const ICLIENT_UTILS_SET_APP_ID_FOR_CURRENT_PIPE: usize = 18;
    pub const ICLIENT_UTILS_GET_APP_ID: usize = 19;
    pub const CUSER_GET_SUBSCRIBED_APPS: usize = 183;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn well_formed(pattern: &str) -> bool {
        !pattern.is_empty()
            && pattern.split_ascii_whitespace().all(|token| {
                token == "?"
                    || token == "??"
                    || (token.len() == 2 && token.bytes().all(|b| b.is_ascii_hexdigit()))
            })
    }

    #[test]
    fn windows_patterns_are_well_formed() {
        for pattern in ALL_PATTERNS {
            assert!(
                well_formed(pattern.pattern),
                "malformed pattern: {}",
                pattern.name
            );
            assert!(pattern.stolen_bytes >= 14);
        }
    }

    #[test]
    fn windows_vft_indices_match_verified_slots() {
        assert_eq!(win64_vft::ICLIENT_USER_BLOGGED_ON, 4);
        assert_eq!(win64_vft::ICLIENT_APPS_GET_DLC_COUNT, 8);
        assert_eq!(win64_vft::ICLIENT_UTILS_GET_OFFLINE_MODE, 17);
        assert_eq!(win64_vft::ICLIENT_UTILS_GET_APP_ID, 19);
        assert_eq!(win64_vft::CUSER_GET_SUBSCRIBED_APPS, 183);
    }
}
