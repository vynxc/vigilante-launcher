//! Runtime hook resolution for `steamclient.so`.
//!
//! Steam updates recompile the client, shifting every RVA, changing stack
//! frame sizes, and occasionally reordering virtual tables. Hard-coding
//! prologues or raw offsets therefore breaks every update. This module resolves
//! hooks with three independent layers, in order:
//!
//! 1. Itanium RTTI / vtable discovery + wrapper method-name decoding for
//!    virtual `IClient*Map` / `CUser` / `CUserAppInfo` / `CPackageInfoCache`
//!    surfaces (no hard-coded RVAs or slot indices).
//! 2. Short structural byte signatures with wildcarded stack frames, or
//!    call-site anchors followed through `E8 rel32` (`FollowMode::Relative`).
//! 3. The legacy long prologue signatures as a last resort.
//!
//! All matching is done against executable mappings only. A non-relative
//! signature must match exactly once; ambiguous matches are rejected instead of
//! hooking an arbitrary function. The full research/verification record lives
//! in `docs/signature-research.md`.

#[cfg(target_arch = "x86_64")]
use std::collections::HashMap;
use std::fs;
use std::slice;

/// A readable or executable virtual-address range of the loaded module.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModuleRange {
    pub start: usize,
    pub end: usize,
}

/// Live mapping geometry for one ELF module (`steamclient.so`).
#[derive(Debug, Clone)]
pub struct ModuleMaps {
    pub path: String,
    pub base: usize,
    pub end: usize,
    /// Every readable mapping, including the anonymous `.bss` continuation.
    pub readable: Vec<ModuleRange>,
    /// Readable non-executable mappings (rodata, data.rel.ro, data, bss).
    pub data: Vec<ModuleRange>,
    /// Executable mappings.
    pub executable: Vec<ModuleRange>,
    /// Writable mappings (data, bss).
    pub writable: Vec<ModuleRange>,
}

#[derive(Debug, Clone)]
struct ProcMap {
    start: usize,
    end: usize,
    offset: usize,
    perms: String,
    path: String,
}

fn parse_proc_maps() -> Option<Vec<ProcMap>> {
    let text = fs::read_to_string("/proc/self/maps").ok()?;
    let mut out = Vec::new();
    for line in text.lines() {
        let mut fields = line.split_ascii_whitespace();
        let range = fields.next()?;
        let perms = fields.next()?.to_string();
        let offset = fields.next()?;
        let _dev = fields.next()?;
        let _inode = fields.next()?;
        let path = fields.collect::<Vec<_>>().join(" ");
        let (start_s, end_s) = range.split_once('-')?;
        let start = usize::from_str_radix(start_s, 16).ok()?;
        let end = usize::from_str_radix(end_s, 16).ok()?;
        let offset = usize::from_str_radix(offset, 16).ok()?;
        out.push(ProcMap {
            start,
            end,
            offset,
            perms,
            path,
        });
    }
    Some(out)
}

fn merge_ranges(mut ranges: Vec<ModuleRange>) -> Vec<ModuleRange> {
    ranges.sort_by_key(|r| r.start);
    let mut merged: Vec<ModuleRange> = Vec::new();
    for range in ranges {
        if range.start >= range.end {
            continue;
        }
        if let Some(last) = merged.last_mut() {
            if range.start <= last.end {
                last.end = last.end.max(range.end);
                continue;
            }
        }
        merged.push(range);
    }
    merged
}

fn map_basename(path: &str) -> &str {
    let path = path.strip_suffix(" (deleted)").unwrap_or(path);
    path.rsplit('/').next().unwrap_or(path)
}

impl ModuleMaps {
    /// Parse `/proc/self/maps` for the named shared object. Adjacent anonymous
    /// writable mappings after the file-backed mapping are included as the
    /// ELF `.bss` continuation (Steam's engine/PackageInfoCache live there).
    pub fn from_proc_maps(basename: &str) -> Option<Self> {
        let maps = parse_proc_maps()?;
        let module: Vec<&ProcMap> = maps
            .iter()
            .filter(|m| map_basename(&m.path) == basename)
            .collect();
        if module.is_empty() {
            return None;
        }
        let base = module
            .iter()
            .map(|m| m.start.saturating_sub(m.offset))
            .min()?;
        let file_end = module.iter().map(|m| m.end).max()?;
        let path = module
            .iter()
            .map(|m| m.path.clone())
            .find(|p| !p.is_empty())
            .unwrap_or_else(|| basename.to_string());

        // Include the zero-filled ELF BSS that the kernel maps as an
        // anonymous mapping immediately after the last file-backed segment.
        let mut extra: Vec<&ProcMap> = Vec::new();
        let mut cursor = file_end;
        for m in &maps {
            if m.start == cursor
                && m.perms.starts_with('r')
                && (m.path.is_empty() || m.path == "[anon]")
            {
                extra.push(m);
                cursor = m.end;
            }
        }
        let end = cursor.max(file_end);

        let all = module.iter().chain(extra.iter());
        let readable = merge_ranges(
            all.clone()
                .filter(|m| m.perms.contains('r'))
                .map(|m| ModuleRange {
                    start: m.start,
                    end: m.end,
                })
                .collect(),
        );
        let executable = merge_ranges(
            all.clone()
                .filter(|m| m.perms.contains('x'))
                .map(|m| ModuleRange {
                    start: m.start,
                    end: m.end,
                })
                .collect(),
        );
        let writable = merge_ranges(
            all.clone()
                .filter(|m| m.perms.contains('w'))
                .map(|m| ModuleRange {
                    start: m.start,
                    end: m.end,
                })
                .collect(),
        );
        let data = merge_ranges(
            all.filter(|m| m.perms.contains('r') && !m.perms.contains('x'))
                .map(|m| ModuleRange {
                    start: m.start,
                    end: m.end,
                })
                .collect(),
        );
        Some(Self {
            path,
            base,
            end,
            readable,
            data,
            executable,
            writable,
        })
    }

    pub fn read_bytes(&self, addr: usize, len: usize) -> Option<&[u8]> {
        let end = addr.checked_add(len)?;
        for range in &self.readable {
            if addr >= range.start && end <= range.end {
                // SAFETY: the range came from our own readable process mapping.
                return Some(unsafe { slice::from_raw_parts(addr as *const u8, len) });
            }
        }
        None
    }

    pub fn read_bytes_in(ranges: &[ModuleRange], addr: usize, len: usize) -> Option<&[u8]> {
        let end = addr.checked_add(len)?;
        for range in ranges {
            if addr >= range.start && end <= range.end {
                // SAFETY: caller supplied readable module mappings.
                return Some(unsafe { slice::from_raw_parts(addr as *const u8, len) });
            }
        }
        None
    }

    pub fn read_u64(&self, addr: usize) -> Option<u64> {
        let bytes = self.read_bytes(addr, 8)?;
        Some(u64::from_ne_bytes(bytes.try_into().ok()?))
    }

    pub fn read_u32(&self, addr: usize) -> Option<u32> {
        let bytes = self.read_bytes(addr, 4)?;
        Some(u32::from_ne_bytes(bytes.try_into().ok()?))
    }

    pub fn read_cstr(&self, addr: usize, max: usize) -> Option<String> {
        let mut out = String::new();
        for i in 0..max {
            let byte = *self.read_bytes(addr.checked_add(i)?, 1)?.first()?;
            if byte == 0 {
                return Some(out);
            }
            if !(0x20..=0x7e).contains(&byte) {
                return None;
            }
            out.push(byte as char);
        }
        None
    }

    pub fn is_executable(&self, addr: usize) -> bool {
        self.executable
            .iter()
            .any(|r| addr >= r.start && addr < r.end)
    }

    pub fn is_module_addr(&self, addr: usize) -> bool {
        self.readable
            .iter()
            .any(|r| addr >= r.start && addr < r.end)
    }
}

/// How to post-process a raw signature hit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FollowMode {
    /// The hit is already the target address.
    None,
    /// The hit starts at `E8 rel32` (or `E9 rel32`); follow to the call target.
    Relative,
    /// Walk backwards up to 64 KiB looking for the supplied prologue bytes.
    PrologueUpwards(&'static [u8]),
}

#[derive(Debug, Clone, Copy)]
pub struct SignatureSpec {
    pub name: &'static str,
    pub pattern: &'static str,
    pub follow: FollowMode,
}

#[derive(Debug, Clone)]
pub struct SignatureResult {
    pub address: usize,
    pub strategy: String,
    pub raw_matches: usize,
}

/// Parse IDA-style `"48 89 ?? ..."` signatures.
pub fn parse_signature(signature: &str) -> Option<Vec<Option<u8>>> {
    signature
        .split_ascii_whitespace()
        .map(|token| {
            if token == "?" || token == "??" {
                Some(None)
            } else if token.len() == 2 {
                u8::from_str_radix(token, 16).ok().map(Some)
            } else {
                None
            }
        })
        .collect()
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    let first = needle[0];
    let mut from = 0usize;
    while from + needle.len() <= haystack.len() {
        let rel = haystack[from..].iter().position(|b| *b == first)?;
        let pos = from + rel;
        if pos + needle.len() > haystack.len() {
            return None;
        }
        if &haystack[pos..pos + needle.len()] == needle {
            return Some(pos);
        }
        from = pos + 1;
    }
    None
}

fn pattern_anchor(pattern: &[Option<u8>]) -> Option<(usize, Vec<u8>)> {
    let mut best_start = 0usize;
    let mut best_len = 0usize;
    let mut i = 0usize;
    while i < pattern.len() {
        if pattern[i].is_none() {
            i += 1;
            continue;
        }
        let start = i;
        while i < pattern.len() && pattern[i].is_some() {
            i += 1;
        }
        let run = &pattern[start..i];
        if run.len() > best_len {
            best_len = run.len();
            best_start = start;
        }
    }
    if best_len == 0 {
        return None;
    }
    let anchor = pattern[best_start..best_start + best_len]
        .iter()
        .map(|b| b.unwrap())
        .collect();
    Some((best_start, anchor))
}

fn matches_at(bytes: &[u8], start: usize, pattern: &[Option<u8>]) -> bool {
    if start + pattern.len() > bytes.len() {
        return false;
    }
    pattern
        .iter()
        .enumerate()
        .all(|(i, expected)| expected.map_or(true, |e| bytes[start + i] == e))
}

/// Find all pattern hits in a byte slice. The longest fixed byte run is used
/// as the search anchor so scanning 50+ MB `.text` mappings stays fast.
pub fn scan_pattern_bytes(bytes: &[u8], pattern: &[Option<u8>]) -> Vec<usize> {
    let Some((anchor_start, anchor)) = pattern_anchor(pattern) else {
        return Vec::new();
    };
    if pattern.len() > bytes.len() {
        return Vec::new();
    }
    let mut hits = Vec::new();
    let mut from = 0usize;
    while from + anchor.len() <= bytes.len() {
        let Some(rel) = find_subslice(&bytes[from..], &anchor) else {
            break;
        };
        let anchor_pos = from + rel;
        if anchor_pos >= anchor_start {
            let start = anchor_pos - anchor_start;
            if matches_at(bytes, start, pattern) {
                hits.push(start);
            }
        }
        from = anchor_pos + 1;
    }
    hits
}

/// Scan the supplied module ranges for a signature.
pub fn find_signature_matches(
    maps: &ModuleMaps,
    ranges: &[ModuleRange],
    signature: &str,
) -> Vec<usize> {
    let Some(pattern) = parse_signature(signature) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for range in ranges {
        let len = range.end.saturating_sub(range.start);
        if len < pattern.len() {
            continue;
        }
        let Some(bytes) = ModuleMaps::read_bytes_in(ranges, range.start, len) else {
            continue;
        };
        for offset in scan_pattern_bytes(bytes, &pattern) {
            out.push(range.start + offset);
            if out.len() >= 64 {
                return out;
            }
        }
    }
    // Keep the range reference explicit for callers passing `maps` slices.
    let _ = maps;
    out
}

fn resolve_match_address(maps: &ModuleMaps, raw: usize, follow: FollowMode) -> Option<usize> {
    match follow {
        FollowMode::None => Some(raw),
        FollowMode::Relative => {
            let opcode = *maps.read_bytes(raw, 1)?.first()?;
            if opcode != 0xe8 && opcode != 0xe9 {
                return None;
            }
            let rel_bytes: [u8; 4] = maps.read_bytes(raw + 1, 4)?.try_into().ok()?;
            let rel = i32::from_le_bytes(rel_bytes) as isize;
            let target = (raw as isize + 5 + rel) as usize;
            maps.is_executable(target).then_some(target)
        }
        FollowMode::PrologueUpwards(prologue) => {
            if prologue.is_empty() {
                return Some(raw);
            }
            let start_limit = maps
                .executable
                .iter()
                .find(|r| raw >= r.start && raw < r.end)
                .map(|r| r.start)
                .unwrap_or_else(|| raw.saturating_sub(0x10000));
            let search_start = raw.saturating_sub(0x10000).max(start_limit);
            let bytes = maps.read_bytes(search_start, raw - search_start + prologue.len())?;
            let hit = find_subslice(bytes, prologue)?;
            Some(search_start + hit)
        }
    }
}

fn resolve_signature_spec(maps: &ModuleMaps, spec: &SignatureSpec) -> Option<SignatureResult> {
    let raw = find_signature_matches(maps, &maps.executable, spec.pattern);
    if raw.is_empty() {
        return None;
    }
    let mut targets: Vec<usize> = Vec::new();
    for hit in &raw {
        if let Some(addr) = resolve_match_address(maps, *hit, spec.follow) {
            if !targets.contains(&addr) {
                targets.push(addr);
            }
        }
    }
    if targets.len() == 1 {
        Some(SignatureResult {
            address: targets[0],
            strategy: spec.name.to_string(),
            raw_matches: raw.len(),
        })
    } else {
        None
    }
}

fn resolve_signature_specs(maps: &ModuleMaps, specs: &[SignatureSpec]) -> Option<SignatureResult> {
    for spec in specs {
        if let Some(hit) = resolve_signature_spec(maps, spec) {
            return Some(hit);
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Itanium RTTI / vtable resolution (x86-64)
// ---------------------------------------------------------------------------

#[cfg(target_arch = "x86_64")]
mod rtti {
    use super::*;

    pub fn find_data_string(maps: &ModuleMaps, text: &str) -> Vec<usize> {
        let mut needle = text.as_bytes().to_vec();
        needle.push(0);
        let mut out = Vec::new();
        for range in &maps.data {
            let len = range.end.saturating_sub(range.start);
            if len < needle.len() {
                continue;
            }
            let Some(bytes) = ModuleMaps::read_bytes_in(&maps.data, range.start, len) else {
                continue;
            };
            let mut from = 0usize;
            while from + needle.len() <= bytes.len() {
                let Some(pos) = find_subslice(&bytes[from..], &needle) else {
                    break;
                };
                out.push(range.start + from + pos);
                from += pos + 1;
            }
        }
        out
    }

    pub fn find_u64_in_ranges(
        maps: &ModuleMaps,
        ranges: &[ModuleRange],
        value: usize,
    ) -> Vec<usize> {
        let needle = value as u64;
        let mut out = Vec::new();
        for range in ranges {
            let rel = range.start.saturating_sub(maps.base);
            let aligned_rel = (rel + 7) & !7usize;
            let start = maps.base.saturating_add(aligned_rel);
            if start >= range.end || range.end - start < 8 {
                continue;
            }
            let len = range.end - start;
            let Some(bytes) = ModuleMaps::read_bytes_in(ranges, start, len) else {
                continue;
            };
            for (i, chunk) in bytes.chunks_exact(8).enumerate() {
                if u64::from_ne_bytes(chunk.try_into().unwrap()) == needle {
                    out.push(start + i * 8);
                }
            }
        }
        out
    }

    pub fn find_typeinfo(maps: &ModuleMaps, mangled_name: &str) -> Option<usize> {
        for name_addr in find_data_string(maps, mangled_name) {
            for loc in find_u64_in_ranges(maps, &maps.data, name_addr) {
                let Some(ti) = loc.checked_sub(8) else {
                    continue;
                };
                if maps.read_u64(ti + 8) != Some(name_addr as u64) {
                    continue;
                }
                // A real Itanium typeinfo starts with a pointer to its
                // `__class_type_info` / `__vmi_class_type_info` vtable inside
                // the module. This rejects relocation-table addends and stray
                // pointers that merely happen to reference the name string.
                let Some(vptr) = maps.read_u64(ti).map(|v| v as usize) else {
                    continue;
                };
                if maps.is_module_addr(vptr) {
                    return Some(ti);
                }
            }
        }
        None
    }

    pub fn typeinfo_name(maps: &ModuleMaps, ti: usize) -> Option<String> {
        let ptr = maps.read_u64(ti + 8)? as usize;
        maps.read_cstr(ptr, 256)
    }

    pub fn vtable_address_points(maps: &ModuleMaps, ti: usize) -> Vec<usize> {
        let mut out = Vec::new();
        for loc in find_u64_in_ranges(maps, &maps.data, ti) {
            let Some(header) = loc.checked_sub(8) else {
                continue;
            };
            let ap = loc + 8;
            let Some(offset_to_top) = maps.read_u64(header) else {
                continue;
            };
            // offset-to-top is 0 for a primary vtable and a small negative
            // adjustment for a secondary base vtable.
            let signed = offset_to_top as i64;
            if !(-(1 << 20)..=0).contains(&signed) {
                continue;
            }
            let Some(slot0) = maps.read_u64(ap).map(|v| v as usize) else {
                continue;
            };
            if !maps.is_executable(slot0) {
                continue;
            }
            if !out.contains(&ap) {
                out.push(ap);
            }
        }
        out
    }

    pub fn vmi_base_offset(maps: &ModuleMaps, ti: usize, wanted_base_name: &str) -> Option<usize> {
        let base_count = maps.read_u32(ti + 20)? as usize;
        if base_count == 0 || base_count > 64 {
            return None;
        }
        for i in 0..base_count {
            let entry = ti + 24 + i * 16;
            let base_ti = maps.read_u64(entry)? as usize;
            let offset_flags = maps.read_u64(entry + 8)?;
            let base_name = typeinfo_name(maps, base_ti)?;
            if base_name == wanted_base_name {
                return Some((offset_flags >> 8) as usize);
            }
        }
        None
    }

    pub fn vtable_for_subobject(maps: &ModuleMaps, ti: usize, base_offset: usize) -> Option<usize> {
        let wanted = if base_offset == 0 {
            0u64
        } else {
            (-(base_offset as i64)) as u64
        };
        for ap in vtable_address_points(maps, ti) {
            let header = ap.checked_sub(16)?;
            if maps.read_u64(header) == Some(wanted) {
                return Some(ap);
            }
        }
        None
    }

    fn is_method_shape(s: &str) -> bool {
        if s.len() < 2 || s.len() > 96 || s.starts_with("IClient") {
            return false;
        }
        if s.chars().any(|c| c == '/' || c == '%' || c == ' ') {
            return false;
        }
        let first = s.as_bytes()[0];
        first.is_ascii_alphabetic() || first == b'_'
    }

    /// Decode the `"IClient...; MethodName"` string pair embedded by Steam's
    /// IPC wrapper template. This is the same build-stable technique used by
    /// SLSsteam-Plus and LuaTools-Arch: method names are stable even when vtable
    /// slot indices shift between client builds.
    pub fn decode_wrapper_method_name(maps: &ModuleMaps, func: usize) -> Option<String> {
        let bytes = maps.read_bytes(func, 0x600)?;
        let mut strings: Vec<String> = Vec::new();
        let mut i = 0usize;
        while i + 7 <= bytes.len() {
            let mut j = i;
            if (0x40..=0x4f).contains(&bytes[j]) {
                j += 1;
            }
            if j + 6 <= bytes.len() && bytes[j] == 0x8d && (bytes[j + 1] & 0xc7) == 0x05 {
                let disp = i32::from_le_bytes(bytes[j + 2..j + 6].try_into().ok()?) as isize;
                let instr_len = (j - i + 6) as isize;
                let target = (func as isize + i as isize + instr_len + disp) as usize;
                if let Some(s) = maps.read_cstr(target, 96) {
                    strings.push(s);
                }
                i += instr_len as usize;
                continue;
            }
            i += 1;
        }
        let mut seen_iface = false;
        for s in &strings {
            if !seen_iface {
                if s.starts_with("IClient") && s.len() > 7 {
                    seen_iface = true;
                }
                continue;
            }
            if s.starts_with("IClient") {
                continue;
            }
            if is_method_shape(s) {
                return Some(s.clone());
            }
        }
        None
    }

    pub fn decode_map_vtable_methods(
        maps: &ModuleMaps,
        map_typeinfo_name: &str,
    ) -> Option<HashMap<String, usize>> {
        let ti = find_typeinfo(maps, map_typeinfo_name)?;
        let mut best: HashMap<String, usize> = HashMap::new();
        for ap in vtable_address_points(maps, ti) {
            let mut methods = HashMap::new();
            for slot in 0..512usize {
                let addr = ap + slot * 8;
                let Some(func) = maps.read_u64(addr).map(|v| v as usize) else {
                    break;
                };
                if !maps.is_executable(func) {
                    break;
                }
                if let Some(name) = decode_wrapper_method_name(maps, func) {
                    methods.entry(name).or_insert(slot);
                }
            }
            if methods.len() > best.len() {
                best = methods;
            }
        }
        (!best.is_empty()).then_some(best)
    }

    fn follow_thunk(maps: &ModuleMaps, addr: usize) -> usize {
        let Some(bytes) = maps.read_bytes(addr, 16) else {
            return addr;
        };
        // sub rdi, imm32 ; jmp rel32
        if bytes.len() >= 12 && bytes[..3] == [0x48, 0x81, 0xef] && bytes[7] == 0xe9 {
            let rel = i32::from_le_bytes(bytes[8..12].try_into().unwrap()) as isize;
            let target = (addr as isize + 12 + rel) as usize;
            if maps.is_executable(target) {
                return target;
            }
        }
        // lea rdi, [rdi+imm32] ; jmp rel32
        if bytes.len() >= 12 && bytes[..3] == [0x48, 0x8d, 0xbf] && bytes[7] == 0xe9 {
            let rel = i32::from_le_bytes(bytes[8..12].try_into().unwrap()) as isize;
            let target = (addr as isize + 12 + rel) as usize;
            if maps.is_executable(target) {
                return target;
            }
        }
        // sub rdi, imm8 ; jmp rel32
        if bytes.len() >= 9 && bytes[..3] == [0x48, 0x83, 0xef] && bytes[4] == 0xe9 {
            let rel = i32::from_le_bytes(bytes[5..9].try_into().unwrap()) as isize;
            let target = (addr as isize + 9 + rel) as usize;
            if maps.is_executable(target) {
                return target;
            }
        }
        addr
    }

    pub struct CUserHooks {
        pub check_app_ownership: usize,
        pub get_subscribed_apps: usize,
    }

    pub fn resolve_cuser_hooks(maps: &ModuleMaps) -> Option<CUserHooks> {
        let map_methods = decode_map_vtable_methods(maps, "14IClientUserMap")?;
        let bisub_slot = *map_methods.get("BIsSubscribedApp")?;
        let sub_slot = *map_methods.get("GetSubscribedApps")?;
        let cuser_ti = find_typeinfo(maps, "5CUser")?;
        let base_offset = vmi_base_offset(maps, cuser_ti, "11IClientUser")?;
        let iface_vt = vtable_for_subobject(maps, cuser_ti, base_offset)?;
        let bisub_raw = maps.read_u64(iface_vt + bisub_slot * 8)? as usize;
        let sub_raw = maps.read_u64(iface_vt + sub_slot * 8)? as usize;
        let bisub_fn = follow_thunk(maps, bisub_raw);
        let get_subscribed_apps = follow_thunk(maps, sub_raw);

        // CUser::BIsSubscribedApp creates a local CAppOwnershipInfo, calls
        // CUser::CheckAppOwnership, and branches on AL. Find that call inside
        // the freshly-resolved BIsSubscribedApp function instead of scanning
        // the whole module with a build-specific prologue.
        let bisub_bytes = maps.read_bytes(bisub_fn, 0x200)?;
        let mut check_app_ownership = None;
        for i in 0..bisub_bytes.len().saturating_sub(8) {
            if bisub_bytes[i] != 0xe8 {
                continue;
            }
            let rel = i32::from_le_bytes(bisub_bytes[i + 1..i + 5].try_into().ok()?) as isize;
            let target = (bisub_fn as isize + i as isize + 5 + rel) as usize;
            if !maps.is_executable(target) {
                continue;
            }
            let after = &bisub_bytes[i + 5..];
            if after.starts_with(&[0x84, 0xc0]) {
                check_app_ownership = Some(target);
                break;
            }
        }
        Some(CUserHooks {
            check_app_ownership: check_app_ownership?,
            get_subscribed_apps,
        })
    }

    pub fn find_rip_relative_xrefs(maps: &ModuleMaps, target: usize) -> Vec<usize> {
        let mut out = Vec::new();
        for range in &maps.executable {
            let len = range.end.saturating_sub(range.start);
            if len < 7 {
                continue;
            }
            let Some(bytes) = ModuleMaps::read_bytes_in(&maps.executable, range.start, len) else {
                continue;
            };
            let mut i = 0usize;
            while i + 7 <= bytes.len() {
                let mut j = i;
                if (0x40..=0x4f).contains(&bytes[j]) {
                    j += 1;
                }
                if j + 6 <= bytes.len()
                    && matches!(bytes[j], 0x8d | 0x8b | 0x89)
                    && (bytes[j + 1] & 0xc7) == 0x05
                {
                    let disp = i32::from_le_bytes(bytes[j + 2..j + 6].try_into().unwrap()) as isize;
                    let instr_len = (j - i + 6) as isize;
                    let tgt = (range.start as isize + i as isize + instr_len + disp) as usize;
                    if tgt == target {
                        out.push(range.start + i);
                    }
                    i = j + 6;
                    continue;
                }
                i += 1;
            }
        }
        out
    }
}

// ---------------------------------------------------------------------------
// Signatures
// ---------------------------------------------------------------------------

#[cfg(target_arch = "x86_64")]
const CHECK_APP_OWNERSHIP_SPECS: &[SignatureSpec] = &[SignatureSpec {
    name: "sig:check.wild-x86_64",
    pattern: "41 57 41 56 41 55 41 54 55 48 89 D5 53 48 81 EC ? ? 00 00 48 ? 05 ? ? ? ? 48 89 7C 24 08 89 74 24 ? 64 48 8B 1C 25 28 00 00 00 48 89 9C 24 ? ? 00 00 31 DB",
    follow: FollowMode::None,
}];

#[cfg(target_arch = "x86_64")]
const GET_SUBSCRIBED_APPS_SPECS: &[SignatureSpec] = &[SignatureSpec {
    name: "sig:subscribed-x86_64",
    pattern: "41 57 41 56 41 55 41 54 55 53 48 83 EC 78 66 0F 6F 05 ? ? ? ? 48 89 74 24 10 89 54 24 0C 88 4C 24 0B 64 48 8B 04 25 28 00 00 00",
    follow: FollowMode::None,
}];

#[cfg(target_arch = "x86_64")]
const SPAWN_PROCESS_SPECS: &[SignatureSpec] = &[SignatureSpec {
    name: "sig:spawn-wild-x86_64",
    pattern: "55 48 89 E5 41 57 41 56 49 89 F6 41 55 41 54 53 4C 89 C3 48 81 EC ? ? 00 00 48 8B 45 30 48 89 BD 38 EF FF FF 48 89 95 30 EF FF FF",
    follow: FollowMode::None,
}];

#[cfg(target_arch = "x86_64")]
const BUILD_DEPOT_DEPENDENCY_SPECS: &[SignatureSpec] = &[SignatureSpec {
    name: "sig:build-depot-wild-x86_64",
    pattern: "41 57 41 56 49 89 FE 41 55 41 54 55 53 48 89 D3 48 81 EC ? ? 00 00 48 8B 84 24 ? ? 00 00 89 74 24 ? 48 89 4C 24 ? 4C 89 44 24 ?",
    follow: FollowMode::None,
}];

#[cfg(target_arch = "x86_64")]
const READ_DEPOT_KEY_SPECS: &[SignatureSpec] = &[SignatureSpec {
    name: "sig:read-depot-key-wild-x86_64",
    pattern:
        "41 54 48 89 D7 55 89 F5 BE 80 00 00 00 53 48 81 EC ? ? 00 00 64 48 8B 1C 25 28 00 00 00",
    follow: FollowMode::None,
}];

#[cfg(target_arch = "x86_64")]
const LOAD_PACKAGE_SPECS: &[SignatureSpec] = &[SignatureSpec {
    name: "sig:load-package-wild-x86_64",
    pattern: "41 57 41 56 49 89 F6 41 55 41 54 55 53 48 89 FB 48 81 EC ? ? 00 00 4C 8B 25 ? ? ? ? 89 54 24 14 48 63 69 10",
    follow: FollowMode::None,
}];

#[cfg(target_arch = "x86_64")]
const GET_MANIFEST_REQUEST_CODE_SPECS: &[SignatureSpec] = &[
    SignatureSpec {
        name: "sig:req-code-callsite-x86_64",
        pattern: "E8 ? ? ? ? 83 F8 01 0F 85 ? ? ? ? 31 F6 48 89 DF E8",
        follow: FollowMode::Relative,
    },
    SignatureSpec {
        name: "sig:req-code-prologue-x86_64",
        pattern: "41 57 41 56 41 89 D6 31 D2 41 55 41 89 F5 31 F6 41 54 49 89 FC 55 53 4C 89 C3 48 81 EC 58 01 00 00 48 89 0C 24",
        follow: FollowMode::None,
    },
];

#[cfg(target_arch = "x86_64")]
const SEND_CALLBACK_TO_PIPE_PATTERN: &str =
    "41 55 45 31 C9 41 89 CD 41 54 49 89 D4 55 89 F5 53 48 89 FB 48 83 EC 10 48 8D 05 ? ? ? ? 8B 77 48 48 8B 38 41 50";

#[cfg(target_arch = "x86")]
const CHECK_APP_OWNERSHIP_SPECS: &[SignatureSpec] = &[SignatureSpec {
    name: "sig:check-x86",
    pattern: "E8 ? ? ? ? 05 ? ? ? ? 55 89 E5 57 56 53 81 EC AC 00 00 00 89 45 80",
    follow: FollowMode::None,
}];

#[cfg(target_arch = "x86")]
const GET_SUBSCRIBED_APPS_SPECS: &[SignatureSpec] = &[SignatureSpec {
    name: "sig:subscribed-x86",
    pattern: "55 89 E5 57 56 E8 ? ? ? ? 81 C6 ? ? ? ? 53 83 C4 80 0F B6 45 14",
    follow: FollowMode::None,
}];

#[cfg(target_arch = "x86")]
const READ_DEPOT_KEY_SPECS: &[SignatureSpec] = &[SignatureSpec {
    name: "sig:read-depot-key-x86",
    pattern: "57 56 53 E8 ? ? ? ? 81 C3 ? ? ? ? 81 EC 18 01 00 00 65 A1 14 00 00 00 89 84 24 14 01 00 00 31 C0 8B B4 24 30 01 00 00 68 80 00 00 00 56 E8",
    follow: FollowMode::None,
}];

#[cfg(target_arch = "x86")]
const BUILD_DEPOT_DEPENDENCY_SPECS: &[SignatureSpec] = &[SignatureSpec {
    name: "sig:build-depot-x86",
    pattern: "55 89 E5 57 56 E8 ? ? ? ? 81 C6 ? ? ? ? 53 81 EC ? ? 00 00 8B 45 08 89 85 ? ? ? ? 8B 45 10 89 85 ? ? ? ? 8B 45 14 89 85 ? ? ? ? 8B 45 18 89 85 ? ? ? ? 8B 45 1C 89 85 ? ? ? ? 8B 45 20 89 85 ? ? ? ? 8B 45 24 89 85 ? ? ? ? 65 A1 14 00 00 00",
    follow: FollowMode::None,
}];

#[cfg(target_arch = "x86")]
const SPAWN_PROCESS_SPECS: &[SignatureSpec] = &[];
#[cfg(target_arch = "x86")]
const LOAD_PACKAGE_SPECS: &[SignatureSpec] = &[];
#[cfg(target_arch = "x86")]
const GET_MANIFEST_REQUEST_CODE_SPECS: &[SignatureSpec] = &[];

#[derive(Debug, Clone)]
pub struct ResolvedHook {
    pub addr: Option<usize>,
    pub strategy: String,
}

impl ResolvedHook {
    fn from_signature(sig: Option<SignatureResult>) -> Self {
        match sig {
            Some(hit) => Self {
                addr: Some(hit.address),
                strategy: format!("{} (matches={})", hit.strategy, hit.raw_matches),
            },
            None => Self {
                addr: None,
                strategy: "unresolved".to_string(),
            },
        }
    }

    #[cfg(target_arch = "x86_64")]
    fn from_rtti(result: Option<(usize, &str)>, fallback: Option<SignatureResult>) -> Self {
        if let Some((addr, strategy)) = result {
            return Self {
                addr: Some(addr),
                strategy: format!("rtti:{strategy}"),
            };
        }
        Self::from_signature(fallback)
    }
}

#[derive(Debug, Clone)]
pub struct AppHookResolution {
    pub module_base: usize,
    pub module_end: usize,
    pub check_app_ownership: ResolvedHook,
    pub get_subscribed_apps: ResolvedHook,
    pub spawn_process: ResolvedHook,
    pub build_depot_dependency: ResolvedHook,
    pub read_depot_key: ResolvedHook,
    pub load_package: ResolvedHook,
    pub get_manifest_request_code: ResolvedHook,
    pub send_callback_pipe_addrs: Vec<usize>,
    pub send_callback_strategy: String,
}

/// Resolve every app hook using dynamic RTTI first and signatures as fallback.
pub fn resolve_app_hooks(maps: &ModuleMaps) -> AppHookResolution {
    #[cfg(target_arch = "x86_64")]
    let cuser = rtti::resolve_cuser_hooks(maps);

    #[cfg(target_arch = "x86_64")]
    let check = ResolvedHook::from_rtti(
        cuser.as_ref().map(|c| {
            (
                c.check_app_ownership,
                "CUser::BIsSubscribedApp->CheckAppOwnership",
            )
        }),
        resolve_signature_specs(maps, CHECK_APP_OWNERSHIP_SPECS),
    );
    #[cfg(target_arch = "x86_64")]
    let subscribed = ResolvedHook::from_rtti(
        cuser
            .as_ref()
            .map(|c| (c.get_subscribed_apps, "CUser::GetSubscribedApps vtable")),
        resolve_signature_specs(maps, GET_SUBSCRIBED_APPS_SPECS),
    );
    #[cfg(target_arch = "x86")]
    let check =
        ResolvedHook::from_signature(resolve_signature_specs(maps, CHECK_APP_OWNERSHIP_SPECS));
    #[cfg(target_arch = "x86")]
    let subscribed =
        ResolvedHook::from_signature(resolve_signature_specs(maps, GET_SUBSCRIBED_APPS_SPECS));

    let spawn_process =
        ResolvedHook::from_signature(resolve_signature_specs(maps, SPAWN_PROCESS_SPECS));
    let build_depot_dependency =
        ResolvedHook::from_signature(resolve_signature_specs(maps, BUILD_DEPOT_DEPENDENCY_SPECS));
    let read_depot_key =
        ResolvedHook::from_signature(resolve_signature_specs(maps, READ_DEPOT_KEY_SPECS));
    let load_package =
        ResolvedHook::from_signature(resolve_signature_specs(maps, LOAD_PACKAGE_SPECS));
    let get_manifest_request_code = ResolvedHook::from_signature(resolve_signature_specs(
        maps,
        GET_MANIFEST_REQUEST_CODE_SPECS,
    ));

    #[cfg(target_arch = "x86_64")]
    let callback_hits =
        find_signature_matches(maps, &maps.executable, SEND_CALLBACK_TO_PIPE_PATTERN);
    #[cfg(target_arch = "x86")]
    let callback_hits: Vec<usize> = Vec::new();
    let mut send_callback_pipe_addrs: Vec<usize> = Vec::new();
    for hit in callback_hits {
        if maps.is_executable(hit) && !send_callback_pipe_addrs.contains(&hit) {
            send_callback_pipe_addrs.push(hit);
            if send_callback_pipe_addrs.len() >= 2 {
                break;
            }
        }
    }
    let send_callback_strategy = if send_callback_pipe_addrs.is_empty() {
        "unresolved".to_string()
    } else {
        format!(
            "sig:send-callback-to-pipe count={}",
            send_callback_pipe_addrs.len()
        )
    };

    AppHookResolution {
        module_base: maps.base,
        module_end: maps.end,
        check_app_ownership: check,
        get_subscribed_apps: subscribed,
        spawn_process,
        build_depot_dependency,
        read_depot_key,
        load_package,
        get_manifest_request_code,
        send_callback_pipe_addrs,
        send_callback_strategy,
    }
}

// ---------------------------------------------------------------------------
// RTTI-derived objects / slots
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct UserAppInfoResolution {
    pub typeinfo: usize,
    pub vtable: usize,
    pub get_app_data_section_slot: usize,
    pub request_app_info_update_slot: usize,
    pub slots_strategy: String,
}

#[cfg(target_arch = "x86_64")]
pub fn resolve_user_app_info(maps: &ModuleMaps) -> Option<UserAppInfoResolution> {
    let typeinfo = rtti::find_typeinfo(maps, "12CUserAppInfo")?;
    let vtable = rtti::vtable_address_points(maps, typeinfo)
        .into_iter()
        .find(|ap| {
            maps.read_u64(*ap)
                .map(|v| maps.is_executable(v as usize))
                .unwrap_or(false)
        })?;
    let mut get_slot = 5usize;
    let mut req_slot = 7usize;
    let mut strategy = "default-slots(5,7)".to_string();
    if let Some(methods) = rtti::decode_map_vtable_methods(maps, "14IClientAppsMap") {
        if let (Some(&g), Some(&r)) = (
            methods.get("GetAppDataSection"),
            methods.get("RequestAppInfoUpdate"),
        ) {
            get_slot = g;
            req_slot = r;
            strategy = "decoded-IClientAppsMap-names".to_string();
        }
    }
    let get_fn = maps.read_u64(vtable + get_slot * 8)? as usize;
    let req_fn = maps.read_u64(vtable + req_slot * 8)? as usize;
    if !maps.is_executable(get_fn) || !maps.is_executable(req_fn) {
        return None;
    }
    Some(UserAppInfoResolution {
        typeinfo,
        vtable,
        get_app_data_section_slot: get_slot,
        request_app_info_update_slot: req_slot,
        slots_strategy: strategy,
    })
}

#[cfg(target_arch = "x86")]
pub fn resolve_user_app_info(_maps: &ModuleMaps) -> Option<UserAppInfoResolution> {
    None
}

#[derive(Debug, Clone)]
pub struct PackageInfoCacheResolution {
    pub typeinfo: usize,
    pub vtable: usize,
    pub object: Option<usize>,
}

#[cfg(target_arch = "x86_64")]
pub fn resolve_package_info_cache(maps: &ModuleMaps) -> Option<PackageInfoCacheResolution> {
    let typeinfo = rtti::find_typeinfo(maps, "17CPackageInfoCache")?;
    let vtable = rtti::vtable_address_points(maps, typeinfo)
        .into_iter()
        .find(|ap| {
            maps.read_u64(*ap)
                .map(|v| maps.is_executable(v as usize))
                .unwrap_or(false)
        })?;
    let object = rtti::find_u64_in_ranges(maps, &maps.writable, vtable)
        .into_iter()
        .find(|loc| maps.read_u64(*loc) == Some(vtable as u64));
    Some(PackageInfoCacheResolution {
        typeinfo,
        vtable,
        object,
    })
}

#[cfg(target_arch = "x86")]
pub fn resolve_package_info_cache(_maps: &ModuleMaps) -> Option<PackageInfoCacheResolution> {
    None
}

#[derive(Debug, Clone)]
pub struct LicenseFlagResolution {
    pub wrapper: usize,
    pub flag_offset: usize,
    pub strategy: String,
}

/// Locate the boolean CUser flag consumed by `CUser::RunPendingLicensesCheck`.
/// That wrapper checks two CUser bytes and clears/writes the second one (at
/// offset 0x24f0 in the 2026-12 builds) before calling
/// `BCheckUserLicensesUpdate`. The old injector wrote a fixed offset 0x24b8,
/// which is an unrelated pointer field in these builds.
#[cfg(target_arch = "x86_64")]
pub fn resolve_license_flag(maps: &ModuleMaps) -> Option<LicenseFlagResolution> {
    const WRAPPER_WILD: &str =
        "53 48 83 EC 10 64 48 8B 04 25 28 00 00 00 48 89 44 24 08 31 C0 80 BF ? ? ? ? 00 75 ? 80 BF ? ? ? ? 00 48 89 FB 74 ?";
    let hits = find_signature_matches(maps, &maps.executable, WRAPPER_WILD);
    let mut wrapper = None;
    if hits.len() == 1 {
        wrapper = Some(hits[0]);
    }

    let scan_wrapper = |func: usize, strategy_prefix: &str| -> Option<LicenseFlagResolution> {
        let bytes = maps.read_bytes(func, 0x100)?;
        // Extract the displacement from the second `cmp byte [rdi+disp32], 0`
        // (the first is a guard flag) and verify the later `mov byte
        // [rbx+disp32], 0` uses the same field.
        let mut cmps = Vec::new();
        let mut i = 0usize;
        while i + 7 <= bytes.len() {
            if bytes[i] == 0x80 && bytes[i + 1] == 0xbf && bytes[i + 6] == 0 {
                let disp = u32::from_le_bytes(bytes[i + 2..i + 6].try_into().ok()?) as usize;
                cmps.push(disp);
            }
            i += 1;
        }
        if cmps.len() < 2 {
            return None;
        }
        let flag_offset = cmps[1];
        let mut verified = false;
        let mut j = 0usize;
        while j + 7 <= bytes.len() {
            if bytes[j] == 0xc6 && (bytes[j + 1] & 0xc0) == 0x80 {
                let disp = u32::from_le_bytes(bytes[j + 2..j + 6].try_into().ok()?) as usize;
                if disp == flag_offset && bytes[j + 6] == 0 {
                    verified = true;
                    break;
                }
            }
            j += 1;
        }
        if !verified {
            return None;
        }
        Some(LicenseFlagResolution {
            wrapper: func,
            flag_offset,
            strategy: strategy_prefix.to_string(),
        })
    };

    if let Some(func) = wrapper {
        if let Some(hit) = scan_wrapper(func, "sig:RunPendingLicensesCheck wrapper") {
            return Some(hit);
        }
    }

    // Fallback: follow the profiler string `CUser::RunPendingLicensesCheck`
    // referenced by the wrapper via a RIP-relative LEA.
    let needle = "CUser::RunPendingLicensesCheck";
    for str_addr in rtti::find_data_string(maps, needle) {
        for func_hit in rtti::find_rip_relative_xrefs(maps, str_addr) {
            // The LEA is inside the wrapper; walk backwards to the function
            // prologue (push rbx; sub rsp, 0x10) within a small window.
            let search_start = func_hit.saturating_sub(0x40);
            if let Some(bytes) = maps.read_bytes(search_start, func_hit - search_start + 1) {
                if let Some(rel) = find_subslice(bytes, &[0x53, 0x48, 0x83, 0xec, 0x10]) {
                    let func = search_start + rel;
                    if let Some(hit) = scan_wrapper(func, "string:CUser::RunPendingLicensesCheck") {
                        return Some(hit);
                    }
                }
            }
        }
    }
    None
}

#[cfg(target_arch = "x86")]
pub fn resolve_license_flag(_maps: &ModuleMaps) -> Option<LicenseFlagResolution> {
    None
}

// ---------------------------------------------------------------------------
// Offline ELF image loader (verification / tests / freebooterctl)
// ---------------------------------------------------------------------------

/// An ELF64 `steamclient.so` mapped into an in-process buffer with relative
/// relocations applied, so the exact same resolver code can be verified
/// offline against binaries on disk.
pub struct MappedElf {
    _data: Box<[u8]>,
    pub maps: ModuleMaps,
}

impl MappedElf {
    pub fn load(path: &std::path::Path) -> Result<Self, String> {
        let file = fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
        let data = Self::from_bytes(&file, path.display().to_string())?;
        Ok(data)
    }

    pub fn from_bytes(file: &[u8], path: String) -> Result<Self, String> {
        if file.len() < 64 || &file[..4] != b"\x7fELF" || file[4] != 2 || file[5] != 1 {
            return Err("not a little-endian ELF64 file".to_string());
        }
        let u16_at = |off: usize| -> Result<u16, String> {
            file.get(off..off + 2)
                .and_then(|b| b.try_into().ok())
                .map(u16::from_le_bytes)
                .ok_or_else(|| "truncated ELF header".to_string())
        };
        let u32_at = |off: usize| -> Result<u32, String> {
            file.get(off..off + 4)
                .and_then(|b| b.try_into().ok())
                .map(u32::from_le_bytes)
                .ok_or_else(|| "truncated ELF header".to_string())
        };
        let u64_at = |off: usize| -> Result<u64, String> {
            file.get(off..off + 8)
                .and_then(|b| b.try_into().ok())
                .map(u64::from_le_bytes)
                .ok_or_else(|| "truncated ELF header".to_string())
        };

        let e_shoff = u64_at(0x28)? as usize;
        let e_shentsize = u16_at(0x3a)? as usize;
        let e_shnum = u16_at(0x3c)? as usize;
        let e_shstrndx = u16_at(0x3e)? as usize;
        if e_shentsize < 64 || e_shoff == 0 || e_shnum == 0 {
            return Err("missing section header table".to_string());
        }

        #[derive(Clone)]
        struct Sh {
            name: String,
            typ: u32,
            flags: u64,
            addr: usize,
            offset: usize,
            size: usize,
        }
        let mut raw_sections = Vec::with_capacity(e_shnum);
        for i in 0..e_shnum {
            let base = e_shoff + i * e_shentsize;
            let name_off = u32_at(base)? as usize;
            let typ = u32_at(base + 4)?;
            let flags = u64_at(base + 8)?;
            let addr = u64_at(base + 16)? as usize;
            let offset = u64_at(base + 24)? as usize;
            let size = u64_at(base + 32)? as usize;
            raw_sections.push((name_off, typ, flags, addr, offset, size));
        }
        let name_sec = raw_sections
            .get(e_shstrndx)
            .ok_or_else(|| "bad section string table index".to_string())?;
        let strtab = file
            .get(name_sec.4..name_sec.4 + name_sec.5)
            .ok_or_else(|| "truncated section string table".to_string())?;
        let mut sections = Vec::with_capacity(e_shnum);
        for (name_off, typ, flags, addr, offset, size) in raw_sections {
            let end = strtab
                .get(name_off..)
                .and_then(|s| s.iter().position(|b| *b == 0).map(|p| name_off + p))
                .unwrap_or(strtab.len());
            let name = strtab
                .get(name_off..end)
                .map(|b| String::from_utf8_lossy(b).into_owned())
                .unwrap_or_default();
            sections.push(Sh {
                name,
                typ,
                flags,
                addr,
                offset,
                size,
            });
        }

        let max_addr = sections
            .iter()
            .filter(|s| s.flags & 0x2 != 0 && s.addr != 0)
            .map(|s| s.addr.saturating_add(s.size))
            .max()
            .unwrap_or(0);
        if max_addr == 0 || max_addr > 512 * 1024 * 1024 {
            return Err("invalid ELF image size".to_string());
        }
        let mut data = vec![0u8; max_addr].into_boxed_slice();
        for sec in &sections {
            if sec.flags & 0x2 == 0 || sec.addr == 0 || sec.typ == 8 || sec.size == 0 {
                continue;
            }
            let end = sec
                .addr
                .checked_add(sec.size)
                .ok_or_else(|| "section overflow".to_string())?;
            let src_end = sec
                .offset
                .checked_add(sec.size)
                .ok_or_else(|| "section offset overflow".to_string())?;
            if end > data.len() || src_end > file.len() {
                return Err(format!("section {} out of range", sec.name));
            }
            data[sec.addr..end].copy_from_slice(&file[sec.offset..src_end]);
        }

        let base = data.as_ptr() as usize;
        // Apply R_X86_64_RELATIVE relocations from .rela.dyn.
        for sec in &sections {
            if sec.typ != 4 || sec.name != ".rela.dyn" {
                continue;
            }
            let end = sec.offset + sec.size;
            if end > file.len() {
                continue;
            }
            let mut off = sec.offset;
            while off + 24 <= end {
                let r_offset = u64_at(off)? as usize;
                let r_info = u64_at(off + 8)?;
                let r_addend = u64_at(off + 16)? as i64;
                if (r_info & 0xffffffff) == 8 && r_offset + 8 <= data.len() {
                    let value = (base as i64).wrapping_add(r_addend) as u64;
                    data[r_offset..r_offset + 8].copy_from_slice(&value.to_le_bytes());
                }
                off += 24;
            }
        }

        let mut readable_sections = Vec::new();
        let mut exec_sections = Vec::new();
        let mut write_sections = Vec::new();
        let mut data_sections = Vec::new();
        for sec in &sections {
            if sec.flags & 0x2 == 0 || sec.addr == 0 || sec.size == 0 {
                continue;
            }
            let range = ModuleRange {
                start: base + sec.addr,
                end: base + sec.addr + sec.size,
            };
            readable_sections.push(range);
            if sec.flags & 0x4 != 0 {
                exec_sections.push(range);
            }
            if sec.flags & 0x1 != 0 {
                write_sections.push(range);
            }
            if sec.flags & 0x4 == 0 {
                data_sections.push(range);
            }
        }
        let maps = ModuleMaps {
            path,
            base,
            end: base + max_addr,
            readable: merge_ranges(readable_sections),
            data: merge_ranges(data_sections),
            executable: merge_ranges(exec_sections),
            writable: merge_ranges(write_sections),
        };
        Ok(Self { _data: data, maps })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signature_scanner_handles_wildcards_and_anchor() {
        let bytes = [
            0x00, 0x41, 0x57, 0x41, 0x56, 0x90, 0x41, 0x57, 0x41, 0x56, 0x00,
        ];
        let pattern = parse_signature("41 57 ? ?").unwrap();
        assert_eq!(parse_signature("41 57 ??").unwrap().len(), 3);
        assert!(parse_signature("zz").is_none());
        let hits = scan_pattern_bytes(&bytes, &pattern);
        assert_eq!(hits, vec![1, 6]);
    }

    #[test]
    fn relative_signature_follows_call_target() {
        // Tiny synthetic executable image with `call +0x100` at offset 0.
        let mut data = vec![0u8; 0x200];
        data[0..5].copy_from_slice(&[0xe8, 0xfb, 0x00, 0x00, 0x00]);
        let base = data.as_ptr() as usize;
        let maps = ModuleMaps {
            path: "synthetic".to_string(),
            base,
            end: base + data.len(),
            readable: vec![ModuleRange {
                start: base,
                end: base + data.len(),
            }],
            data: vec![ModuleRange {
                start: base,
                end: base + data.len(),
            }],
            executable: vec![ModuleRange {
                start: base,
                end: base + data.len(),
            }],
            writable: vec![ModuleRange {
                start: base,
                end: base + data.len(),
            }],
        };
        let target = resolve_match_address(&maps, base, FollowMode::Relative).unwrap();
        assert_eq!(target, base + 0x100);
        assert_eq!(
            resolve_match_address(&maps, base, FollowMode::None),
            Some(base)
        );
    }

    #[test]
    fn resolves_installed_steamclient_builds() {
        let home = match std::env::var_os("HOME") {
            Some(v) => std::path::PathBuf::from(v),
            None => return,
        };
        let candidates = [
            home.join(".local/share/Steam/steamrt64/steamclient.so"),
            home.join(".local/share/Steam/linux64/steamclient.so"),
        ];
        let mut checked = 0usize;
        for path in candidates {
            if !path.is_file() {
                continue;
            }
            checked += 1;
            let image = MappedElf::load(&path).expect("load steamclient.so");
            let hooks = resolve_app_hooks(&image.maps);
            let check = hooks.check_app_ownership.addr.unwrap_or(0);
            let sub = hooks.get_subscribed_apps.addr.unwrap_or(0);
            let spawn = hooks.spawn_process.addr.unwrap_or(0);
            let build = hooks.build_depot_dependency.addr.unwrap_or(0);
            let read_key = hooks.read_depot_key.addr.unwrap_or(0);
            let load_pkg = hooks.load_package.addr.unwrap_or(0);
            let req = hooks.get_manifest_request_code.addr.unwrap_or(0);
            eprintln!(
                "{}: check={check:#x} ({}) sub={sub:#x} ({}) spawn={spawn:#x} build={build:#x} key={read_key:#x} load={load_pkg:#x} req={req:#x} callbacks={}",
                path.display(),
                hooks.check_app_ownership.strategy,
                hooks.get_subscribed_apps.strategy,
                hooks.send_callback_pipe_addrs.len()
            );
            assert!(check != 0 && sub != 0 && spawn != 0 && build != 0);
            assert!(read_key != 0 && load_pkg != 0 && req != 0);
            assert_eq!(hooks.send_callback_pipe_addrs.len(), 2);
            assert!(hooks.check_app_ownership.strategy.starts_with("rtti:"));
            assert!(hooks.get_subscribed_apps.strategy.starts_with("rtti:"));
            // Every retained fallback signature must independently resolve the
            // same target on each build; this prevents stale/duplicate patterns
            // from silently rotting in the table.
            let check_sig = resolve_signature_specs(&image.maps, CHECK_APP_OWNERSHIP_SPECS)
                .expect("check fallback signature");
            assert_eq!(Some(check_sig.address), hooks.check_app_ownership.addr);
            let sub_sig = resolve_signature_specs(&image.maps, GET_SUBSCRIBED_APPS_SPECS)
                .expect("subscribed fallback signature");
            assert_eq!(Some(sub_sig.address), hooks.get_subscribed_apps.addr);
            for (specs, expected) in [
                (SPAWN_PROCESS_SPECS, Some(spawn)),
                (BUILD_DEPOT_DEPENDENCY_SPECS, Some(build)),
                (READ_DEPOT_KEY_SPECS, Some(read_key)),
                (LOAD_PACKAGE_SPECS, Some(load_pkg)),
            ] {
                let hit = resolve_signature_specs(&image.maps, specs).expect("signature fallback");
                assert_eq!(Some(hit.address), expected);
            }
            for spec in GET_MANIFEST_REQUEST_CODE_SPECS {
                let hit = resolve_signature_spec(&image.maps, spec).expect("request-code pattern");
                assert_eq!(hit.address, req);
            }
            let user_app = resolve_user_app_info(&image.maps).expect("CUserAppInfo RTTI");
            assert_eq!(user_app.get_app_data_section_slot, 5);
            assert_eq!(user_app.request_app_info_update_slot, 7);
            assert!(resolve_package_info_cache(&image.maps).is_some());
            let flag = resolve_license_flag(&image.maps).expect("license flag wrapper");
            assert_eq!(flag.flag_offset, 0x24f0);
            let marker = "CUser::RunPendingLicensesCheck";
            let string_addrs = rtti::find_data_string(&image.maps, marker);
            assert!(!string_addrs.is_empty());
            assert!(string_addrs
                .iter()
                .any(|addr| !rtti::find_rip_relative_xrefs(&image.maps, *addr).is_empty()));
        }
        if checked == 0 {
            eprintln!("no local Steam steamclient.so files; skipping live-binary check");
        }
    }
}
