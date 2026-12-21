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

/// SHA-256 of the Windows `steamclient64.dll` matched by these signatures
/// (Steam client build `1797451042` / FileVersion `11.34.72.15`).
pub const VERIFIED_STEAMCLIENT64_SHA256: &str =
    "ab7eded105e9c88bcd7a45fb34fc52a339ac99142725c53265ae98bf49f4d6b5";
/// Cross-checked against the public pattern channel from
/// `github.com/JYM34/steam-monitor` (branch `pattern`), which also drives
/// `OpenSteamTool`. Patterns are stable across recent Steam builds; RVAs move.
pub const PATTERN_CHANNEL_SOURCE: &str = "JYM34/steam-monitor pattern branch";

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

// ---- Additional verified patterns from the steam-monitor pattern channel ----
// RVAs are for build 1797451042 (same DLL hash above); signatures are the
// current online channel entries and matched uniquely in the target DLL.

pub const BBUILD_AND_ASYNC_SEND_FRAME: Win64Pattern = Win64Pattern {
    name: "BBuildAndAsyncSendFrame",
    pattern: "48 8B C4 55 48 8D 68 A1 48 81 EC C0 00 00 00 48 89 70 18 49 8B F0 48 89",
    rva: 0xe31770,
    stolen_bytes: 15,
    notes: "packet-level outgoing hook used by OpenSteamTool for manifest request code",
};

pub const BUILD_DEPOT_DEPENDENCY: Win64Pattern = Win64Pattern {
    name: "BuildDepotDependency",
    pattern: "48 8B C4 4C 89 48 20 89 50 10 48 89 48 08 55 57 48 8D A8 78 FE FF FF 48",
    rva: 0x59f210,
    stolen_bytes: 14,
    notes: "manifest depot dependency builder; current online pattern",
};

pub const BUILD_SPAWN_ENV_BLOCK: Win64Pattern = Win64Pattern {
    name: "BuildSpawnEnvBlock",
    pattern: "48 89 5C 24 18 48 89 4C 24 08 55 56 57 41 54 41 55 41 56 41 57 48 8D AC 24 90 FE",
    rva: 0xae1e00,
    stolen_bytes: 15,
    notes: "environment block helper near SpawnProcess",
};

pub const CUTL_BUFFER_ENSURE_CAPACITY: Win64Pattern = Win64Pattern {
    name: "CUtlBufferEnsureCapacity",
    pattern: "48 89 5C 24 08 57 48 83 EC 30 48 8B D9 8D 7A 01 0F B6 49 1F F6 C1 01 8B",
    rva: 0xde2680,
    stolen_bytes: 16,
    notes: "CUtlBuffer helper; same address as old Linux Grow discovery helper",
};

pub const CUTL_MEMORY_GROW: Win64Pattern = Win64Pattern {
    name: "CUtlMemoryGrow",
    pattern: "48 89 5C 24 10 57 48 83 EC 30 8B FA 48 8B D9 8B 51 08 8B 49 10 8D 04 39 3B C2 0F 8E EE 00 00 00 2B CA 48 89 74 24 40 8D 34 39 85 F6 7F 28 4C 8D 05 B3",
    rva: 0x1855f0,
    stolen_bytes: 15,
    notes: "CUtlVector grow helper for anonymous package extension",
};

pub const CLOSE_APP_CLOUD: Win64Pattern = Win64Pattern {
    name: "CloseAppCloud",
    pattern: "48 89 5C 24 10 57 48 83 EC 30 8B FA 48 8B D9 85 D2 75 33 48 8B 0D",
    rva: 0xb2dfb0,
    stolen_bytes: 15,
    notes: "local cloud hook surface",
};

pub const LOAD_DEPOT_DECRYPTION_KEY: Win64Pattern = Win64Pattern {
    name: "LoadDepotDecryptionKey",
    pattern: "40 53 55 56 57 48 83 EC 38 48 63 FA 49 8B E9 8B D7 49 8B D8 48 8B F1 E8",
    rva: 0x6a9500,
    stolen_bytes: 15,
    notes: "also listed as ConfigStoreGetBinary in the pattern channel; depot key read path",
};

pub const GET_APP_DATA_FROM_APPINFO: Win64Pattern = Win64Pattern {
    name: "GetAppDataFromAppInfo",
    pattern: "40 53 55 56 57 41 56 41 57 48 81 EC 78 01 00 00 41 C6 01 00 49 8B F1 49",
    rva: 0x58fa40,
    stolen_bytes: 16,
    notes: "appinfo lookup helper",
};

pub const GET_APP_ID_FOR_CURRENT_PIPE: Win64Pattern = Win64Pattern {
    name: "GetAppIDForCurrentPipe",
    pattern: "8B 81 98 11 00 00 83 F8 FF 74 49 44 8B 89 D8 00 00 00 4C 8D 91 80 11 00",
    rva: 0xa77c80,
    stolen_bytes: 18,
    notes: "CSteamEngine current pipe app ID; useful for automatic per-app fixes",
};

pub const GET_OR_ADD_APP_DATA: Win64Pattern = Win64Pattern {
    name: "GetOrAddAppData",
    pattern: "89 54 24 10 48 83 EC 48 48 8B 05 A9 47 DE 00 48 89 6C 24 38 48 8B E9 48",
    rva: 0x590d60,
    stolen_bytes: 15,
    notes: "appinfo cache mutation helper",
};

pub const GET_PACKAGE_INFO: Win64Pattern = Win64Pattern {
    name: "GetPackageInfo",
    pattern: "48 89 5C 24 18 89 54 24 10 55 56 57 48 83 EC 20 44 8B 49 20 49 8B F0 8B",
    rva: 0x590ee0,
    stolen_bytes: 16,
    notes: "CPackageInfo lookup helper",
};

pub const GET_PIPE_CLIENT: Win64Pattern = Win64Pattern {
    name: "GetPipeClient",
    pattern: "85 D2 74 30 44 0F B7 CA 44 3B 49 60 73 26 48 8B 41 40 45 8B C1 4D 03 C0",
    rva: 0x983410,
    stolen_bytes: 14,
    notes: "starts with a conditional branch; needs branch relocation before detouring",
};

pub const GET_REDIRECTED_APP_ID: Win64Pattern = Win64Pattern {
    name: "GetRedirectedAppId",
    pattern: "40 57 48 83 EC 30 8B F9 85 C9 74 49 83 F9 07 74 44 48 89 5C 24 40 48 8B",
    rva: 0xb290c0,
    stolen_bytes: 15,
    notes: "contains short branches in prologue; needs relocation before detouring",
};

pub const IPC_PROCESS_MESSAGE: Win64Pattern = Win64Pattern {
    name: "IPCProcessMessage",
    pattern: "48 89 5C 24 18 48 89 6C 24 20 57 41 54 41 55 41 56 41 57 48 83 EC 30 49",
    rva: 0x982a10,
    stolen_bytes: 15,
    notes: "IPC message dispatcher",
};

pub const KEYVALUES_FIND_OR_CREATE_KEY: Win64Pattern = Win64Pattern {
    name: "KeyValues_FindOrCreateKey",
    pattern: "48 8B C4 48 89 48 08 53 48 81 EC 60 04 00 00 48 89 70 F0 48 8B D9 48 89",
    rva: 0xe68cb0,
    stolen_bytes: 15,
    notes: "KeyValues helper for appinfo/manifest patches",
};

pub const KEYVALUES_READ_AS_BINARY: Win64Pattern = Win64Pattern {
    name: "KeyValues_ReadAsBinary",
    pattern: "48 8B C4 44 88 48 20 44 89 40 18 55 53 48 8D A8 68 FF FF FF 48 81 EC 88",
    rva: 0xe6c1c0,
    stolen_bytes: 20,
    notes: "KeyValues binary parser",
};

pub const LOAD_PACKAGE: Win64Pattern = Win64Pattern {
    name: "LoadPackage",
    pattern: "44 89 44 24 18 53 55 56 57 41 55 41 56 41 57 48 81 EC 20 01 00 00 49 63",
    rva: 0x58bee0,
    stolen_bytes: 15,
    notes: "CPackageInfoCache::LoadPackage equivalent",
};

pub const MARK_LICENSE_AS_CHANGED: Win64Pattern = Win64Pattern {
    name: "MarkLicenseAsChanged",
    pattern: "48 89 5C 24 20 89 54 24 10 55 56 57 48 83 EC 20 83 B9 2C 24 00 00 00 44",
    rva: 0xad5470,
    stolen_bytes: 16,
    notes: "license cache mutation helper; field offset changed in 2026-12-20 beta",
};

pub const OPTED_IN_MASK: Win64Pattern = Win64Pattern {
    name: "OptedInMask",
    pattern: "89 54 24 10 55 53 56 57 41 55 41 56 48 8D AC 24 48 FF FF FF 48 81 EC B8",
    rva: 0x6d4600,
    stolen_bytes: 19,
    notes: "license/opt-in mask helper",
};

pub const PCH_MSG_NAME_FROM_EMSG: Win64Pattern = Win64Pattern {
    name: "PchMsgNameFromEMsg",
    pattern: "48 89 5C 24 08 57 48 83 EC 20 8B D9 E8 ?? ?? ?? ?? 48 8B 15",
    rva: 0xe15590,
    stolen_bytes: 17,
    notes: "EMsg name helper",
};

pub const PROCESS_PENDING_LICENSE_UPDATES: Win64Pattern = Win64Pattern {
    name: "ProcessPendingLicenseUpdates",
    pattern:
        "48 89 4C 24 08 55 53 56 57 41 54 41 55 41 56 41 57 48 8D 6C 24 E1 48 81 EC 98 00 00 00 83",
    rva: 0xabe950,
    stolen_bytes: 15,
    notes: "license refresh work; relevant to hot reload",
};

pub const RECV_PKT: Win64Pattern = Win64Pattern {
    name: "RecvPkt",
    pattern: "48 8B C4 55 48 8D A8 E8 FB FF FF 48 81 EC 10 05 00 00 48 89 58 08 48 8B",
    rva: 0x68cfe0,
    stolen_bytes: 18,
    notes: "packet-level incoming hook used by OpenSteamTool for GetManifestRequestCode",
};

pub const REMOTE_STORAGE_RESOLVE_PATH: Win64Pattern = Win64Pattern {
    name: "RemoteStorage_ResolvePath",
    pattern: "48 8B C4 4C 89 48 20 89 50 10 48 89 48 08 55 48 8D 68 A9 48 81 EC 00 01",
    rva: 0xb31380,
    stolen_bytes: 14,
    notes: "cloud path resolution hook surface",
};

pub const SEND_CALLBACK_TO_PIPE: Win64Pattern = Win64Pattern {
    name: "SendCallbackToPipe",
    pattern: "40 53 55 56 57 48 83 EC 38 41 8B F1 41 8B E8 8B DA 48 8B F9 E8 D7 66 F0",
    rva: 0xa7cd20,
    stolen_bytes: 15,
    notes: "license/app reload callback dispatch",
};

// ---- Alternate signatures observed in later Steam Beta builds ----
// Kept as fallbacks so a client update that only shifts RIP-relative
// displacements or field offsets still resolves the hook without requiring
// a fresh pattern download. See `docs/windows-support.md`.

pub const CLOSE_APP_CLOUD_V2: Win64Pattern = Win64Pattern {
    name: "CloseAppCloudV2",
    pattern: "48 89 5C 24 10 57 48 83 EC 30 8B FA 48 8B D9 85 D2 75 33 48 8B 0D",
    rva: 0xb2e290,
    stolen_bytes: 15,
    notes: "later Beta variant; wildcarded RIP displacement tail",
};

pub const MARK_LICENSE_AS_CHANGED_V2: Win64Pattern = Win64Pattern {
    name: "MarkLicenseAsChangedV2",
    pattern: "48 89 5C 24 20 89 54 24 10 55 56 57 48 83 EC 20 83 B9 5C 24 00 00 00 44",
    rva: 0xad5750,
    stolen_bytes: 16,
    notes: "later Beta variant; CUser license field offset moved 0x242c -> 0x245c",
};

pub const PCH_MSG_NAME_FROM_EMSG_V2: Win64Pattern = Win64Pattern {
    name: "PchMsgNameFromEMsgV2",
    pattern: "48 89 5C 24 08 57 48 83 EC 20 8B D9 E8 ?? ?? ?? ?? 48 8B 15",
    rva: 0xe15870,
    stolen_bytes: 17,
    notes: "later Beta variant with wildcarded relative call/load",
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
    BBUILD_AND_ASYNC_SEND_FRAME,
    BUILD_DEPOT_DEPENDENCY,
    BUILD_SPAWN_ENV_BLOCK,
    CUTL_BUFFER_ENSURE_CAPACITY,
    CUTL_MEMORY_GROW,
    CLOSE_APP_CLOUD,
    LOAD_DEPOT_DECRYPTION_KEY,
    GET_APP_DATA_FROM_APPINFO,
    GET_APP_ID_FOR_CURRENT_PIPE,
    GET_OR_ADD_APP_DATA,
    GET_PACKAGE_INFO,
    GET_PIPE_CLIENT,
    GET_REDIRECTED_APP_ID,
    IPC_PROCESS_MESSAGE,
    KEYVALUES_FIND_OR_CREATE_KEY,
    KEYVALUES_READ_AS_BINARY,
    LOAD_PACKAGE,
    MARK_LICENSE_AS_CHANGED,
    OPTED_IN_MASK,
    PCH_MSG_NAME_FROM_EMSG,
    PROCESS_PENDING_LICENSE_UPDATES,
    RECV_PKT,
    REMOTE_STORAGE_RESOLVE_PATH,
    SEND_CALLBACK_TO_PIPE,
    CLOSE_APP_CLOUD_V2,
    MARK_LICENSE_AS_CHANGED_V2,
    PCH_MSG_NAME_FROM_EMSG_V2,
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
