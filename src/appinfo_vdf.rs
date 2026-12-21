//! Minimal parser for the binary KeyValues blob returned by
//! `IClientApps::GetAppDataSection(app_id, k_EAppInfoSectionDepots)`.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepotInfo {
    pub depot_id: u32,
    pub from_app: Option<u32>,
    pub manifest_gid: u64,
    pub manifest_size: u64,
}

#[derive(Debug)]
enum Val {
    Table(Vec<(String, Val)>),
    Str(String),
    Int(i64),
    UInt(u64),
    Float,
}

impl Val {
    fn as_u64(&self) -> Option<u64> {
        match self {
            Val::Str(s) => s.trim().parse().ok(),
            Val::Int(v) => (*v >= 0).then_some(*v as u64),
            Val::UInt(v) => Some(*v),
            _ => None,
        }
    }
    fn as_u32(&self) -> Option<u32> {
        self.as_u64().and_then(|v| u32::try_from(v).ok())
    }
    fn as_table(&self) -> Option<&[(String, Val)]> {
        match self {
            Val::Table(t) => Some(t),
            _ => None,
        }
    }
}

fn get<'a>(items: &'a [(String, Val)], name: &str) -> Option<&'a Val> {
    items
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v)
}

struct Parser<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn u8(&mut self) -> Option<u8> {
        let b = *self.data.get(self.pos)?;
        self.pos += 1;
        Some(b)
    }
    fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(n)?;
        let s = self.data.get(self.pos..end)?;
        self.pos = end;
        Some(s)
    }
    fn cstr(&mut self) -> Option<String> {
        let start = self.pos;
        while self.pos < self.data.len() && self.data[self.pos] != 0 {
            self.pos += 1;
        }
        if self.pos >= self.data.len() {
            return None;
        }
        let s = String::from_utf8_lossy(&self.data[start..self.pos]).to_string();
        self.pos += 1;
        Some(s)
    }
    fn value(&mut self, ty: u8, depth: usize) -> Option<Val> {
        if depth > 16 {
            return None;
        }
        match ty {
            0 => Some(Val::Table(self.table(depth + 1)?)),
            1 => Some(Val::Str(self.cstr()?)),
            2 => {
                let b = self.bytes(4)?;
                Some(Val::Int(i32::from_le_bytes(b.try_into().ok()?) as i64))
            }
            3 => {
                self.bytes(4)?;
                Some(Val::Float)
            }
            4 | 6 => {
                let b = self.bytes(4)?;
                Some(Val::UInt(u32::from_le_bytes(b.try_into().ok()?) as u64))
            }
            7 => {
                let b = self.bytes(8)?;
                Some(Val::UInt(u64::from_le_bytes(b.try_into().ok()?)))
            }
            10 => {
                let b = self.bytes(8)?;
                Some(Val::Int(i64::from_le_bytes(b.try_into().ok()?)))
            }
            _ => None,
        }
    }
    fn table(&mut self, depth: usize) -> Option<Vec<(String, Val)>> {
        if depth > 16 {
            return None;
        }
        let mut items = Vec::new();
        loop {
            let ty = self.u8()?;
            if ty == 8 || ty == 11 {
                break;
            }
            let name = self.cstr()?;
            let val = self.value(ty, depth + 1)?;
            items.push((name, val));
        }
        Some(items)
    }
}

/// Parse the depots section blob and return the depot entries it defines.
pub fn parse_depots(data: &[u8]) -> Option<Vec<DepotInfo>> {
    let mut p = Parser { data, pos: 0 };
    let ty = p.u8()?;
    if ty != 0 {
        return None;
    }
    let root_name = p.cstr()?;
    let root_val = p.value(0, 1)?;
    let root_table = root_val.as_table()?;
    let depots = if root_name.eq_ignore_ascii_case("depots") {
        root_table
    } else {
        get(root_table, "depots")?.as_table()?
    };
    let mut out = Vec::new();
    for (name, val) in depots {
        let Ok(depot_id) = name.parse::<u32>() else {
            continue;
        };
        let Some(table) = val.as_table() else {
            continue;
        };
        let from_app = get(table, "depotfromapp").and_then(Val::as_u32);
        let public = get(table, "manifests")
            .and_then(Val::as_table)
            .and_then(|m| get(m, "public"))
            .and_then(Val::as_table);
        let manifest_gid = public
            .and_then(|p| get(p, "gid"))
            .and_then(Val::as_u64)
            .unwrap_or(0);
        let manifest_size = public
            .and_then(|p| get(p, "size"))
            .and_then(Val::as_u64)
            .unwrap_or(0);
        out.push(DepotInfo {
            depot_id,
            from_app,
            manifest_gid,
            manifest_size,
        });
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prop(ty: u8, name: &str) -> Vec<u8> {
        let mut v = vec![ty];
        v.extend_from_slice(name.as_bytes());
        v.push(0);
        v
    }

    #[test]
    fn parses_depot_gid_size_and_from_app() {
        let mut blob = Vec::new();
        blob.extend(prop(0, "depots"));
        blob.extend(prop(0, "4704691"));
        blob.extend(prop(0, "manifests"));
        blob.extend(prop(0, "public"));
        blob.extend(prop(1, "gid"));
        blob.extend_from_slice(b"8714149574355886388\0");
        blob.extend(prop(1, "size"));
        blob.extend_from_slice(b"3892452173\0");
        blob.push(8);
        blob.push(8);
        blob.push(8);
        blob.extend(prop(0, "228989"));
        blob.extend(prop(2, "depotfromapp"));
        blob.extend_from_slice(&228980i32.to_le_bytes());
        blob.push(8);
        blob.push(8);
        blob.push(8);

        let depots = parse_depots(&blob).unwrap();
        assert_eq!(
            depots,
            vec![
                DepotInfo {
                    depot_id: 4704691,
                    from_app: None,
                    manifest_gid: 8714149574355886388,
                    manifest_size: 3892452173,
                },
                DepotInfo {
                    depot_id: 228989,
                    from_app: Some(228980),
                    manifest_gid: 0,
                    manifest_size: 0,
                },
            ]
        );
    }

    #[test]
    fn rejects_truncated_blob() {
        assert!(parse_depots(&[0, b'd', b'e', b'p']).is_none());
    }
}
