use std::path::Path;

pub fn depotcache_manifest_size_at_path(
    steam_dir: &Path,
    depot_id: u32,
    manifest_gid: u64,
) -> Option<u64> {
    if manifest_gid == 0 {
        return None;
    }
    let path = steam_dir
        .join("depotcache")
        .join(format!("{depot_id}_{manifest_gid}.manifest"));
    std::fs::read(path)
        .ok()
        .and_then(|bytes| parse_manifest_total_size(&bytes))
}

pub fn parse_manifest_total_size(bytes: &[u8]) -> Option<u64> {
    let payload = bytes.get(8..)?;
    let mut cursor = ProtoCursor::new(payload);
    let mut total = 0u64;
    let mut seen = false;

    while !cursor.is_done() {
        let key = match cursor.read_varint() {
            Ok(key) => key,
            Err(()) if seen => return Some(total),
            Err(()) => return None,
        };
        let field = key >> 3;
        let wire = (key & 7) as u8;
        if field == 1 && wire == 2 {
            let len = match cursor.read_varint() {
                Ok(len) => len as usize,
                Err(()) if seen => return Some(total),
                Err(()) => return None,
            };
            let Some(record) = cursor.read_bytes(len) else {
                return seen.then_some(total);
            };
            if let Some(size) = parse_mapping_size(record) {
                total = total.saturating_add(size);
                seen = true;
            }
        } else if cursor.skip_field(wire).is_err() {
            return seen.then_some(total);
        }
    }

    seen.then_some(total)
}

fn parse_mapping_size(bytes: &[u8]) -> Option<u64> {
    let mut cursor = ProtoCursor::new(bytes);
    let mut size = None;
    while !cursor.is_done() {
        let key = match cursor.read_varint() {
            Ok(key) => key,
            Err(()) => return size,
        };
        let field = key >> 3;
        let wire = (key & 7) as u8;
        if field == 2 && wire == 0 {
            size = Some(cursor.read_varint().ok()?);
        } else if cursor.skip_field(wire).is_err() {
            return size;
        }
    }
    size
}

struct ProtoCursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> ProtoCursor<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    fn is_done(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    fn read_varint(&mut self) -> Result<u64, ()> {
        let mut out = 0u64;
        for shift in (0..64).step_by(7) {
            let Some(byte) = self.bytes.get(self.pos).copied() else {
                return Err(());
            };
            self.pos += 1;
            out |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(out);
            }
        }
        Err(())
    }

    fn read_bytes(&mut self, len: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(len)?;
        let out = self.bytes.get(self.pos..end)?;
        self.pos = end;
        Some(out)
    }

    fn skip_field(&mut self, wire: u8) -> Result<(), ()> {
        match wire {
            0 => self.read_varint().map(|_| ()),
            1 => {
                self.pos = self.pos.checked_add(8).ok_or(())?;
                (self.pos <= self.bytes.len()).then_some(()).ok_or(())
            }
            2 => {
                let len = self.read_varint()? as usize;
                self.pos = self.pos.checked_add(len).ok_or(())?;
                (self.pos <= self.bytes.len()).then_some(()).ok_or(())
            }
            5 => {
                self.pos = self.pos.checked_add(4).ok_or(())?;
                (self.pos <= self.bytes.len()).then_some(()).ok_or(())
            }
            _ => Err(()),
        }
    }
}

pub fn synthetic_manifest_with_mapping_sizes(sizes: &[u64]) -> Vec<u8> {
    let mut manifest = vec![0u8; 8];
    for (idx, size) in sizes.iter().enumerate() {
        let mut mapping = field_bytes(1, format!("file{idx}.bin").as_bytes());
        mapping.extend(field_varint(2, *size));
        manifest.extend(field_bytes(1, &mapping));
    }
    manifest
}

fn field_varint(field: u64, value: u64) -> Vec<u8> {
    let mut out = varint(field << 3);
    out.extend(varint(value));
    out
}

fn field_bytes(field: u64, bytes: &[u8]) -> Vec<u8> {
    let mut out = varint((field << 3) | 2);
    out.extend(varint(bytes.len() as u64));
    out.extend(bytes);
    out
}

fn varint(mut value: u64) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let mut byte = (value & 0x7f) as u8;
        value >>= 7;
        if value != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if value == 0 {
            return out;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_manifest_mapping_sizes_after_header() {
        let manifest = synthetic_manifest_with_mapping_sizes(&[40, 2]);

        assert_eq!(parse_manifest_total_size(&manifest), Some(42));
    }

    #[test]
    fn tolerates_trailer_after_mapping_records() {
        let mut manifest = synthetic_manifest_with_mapping_sizes(&[7]);
        manifest.extend([0xff, 0xff]);

        assert_eq!(parse_manifest_total_size(&manifest), Some(7));
    }
}
