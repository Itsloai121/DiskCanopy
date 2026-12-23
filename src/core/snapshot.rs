//! Saved scans (`.dcscan`).
//!
//! Layout, all numbers little-endian: 8 bytes `DCSCAN02`, a 48-byte header, compressed blocks, and
//! the SHA-256 of everything before it. The tree is stored level by level, so where the children
//! and names of each node are follows from the counts: a file cannot point to a wrong place.
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;

use sha2::{Digest, Sha256};

use super::report::write_file;
use super::scan::{Options, Scan};
use super::store::{NewNode, Store, Totals, flag};

const MAGIC: &[u8; 8] = b"DCSCAN02";
const OLD_MAGIC: &[u8; 8] = b"DCSCAN01";
const HEAD: usize = 8 + 48;
const BLOCK: usize = 4 << 20;
/// Bytes per node: size 8, alloc 8, mtime 4, files 4, dirs 4, children 4, name length 2, flags 2.
const PER_NODE: usize = 36;
const COLUMNS: [usize; 8] = [8, 8, 4, 4, 4, 4, 2, 2];

const BAD: &str = "This is not a valid DiskCanopy scan file.";

pub fn save(scan: &Scan, file: &Path) -> Result<(), String> {
    let s = scan.store();
    // Level by level; this also leaves out removed and replaced branches.
    let mut order = vec![0u32];
    let mut children = Vec::new();
    let mut at = 0;
    while at < order.len() {
        let before = order.len();
        order.extend(s.children(order[at]));
        children.push((order.len() - before) as u32);
        at += 1;
    }
    let data = columns(s, &order, &children);
    let mut head = Vec::with_capacity(HEAD);
    head.extend(MAGIC);
    head.extend((order.len() as u32).to_le_bytes());
    head.extend(scan.finished_at().to_le_bytes());
    head.extend((data.len() as u64).to_le_bytes());
    head.extend(((scan.seconds() * 1000.0) as u64).to_le_bytes());
    for n in [&scan.denied, &scan.hard_links] {
        head.extend(n.load(Relaxed).to_le_bytes());
    }
    head.extend((scan.excluded.load(Relaxed) as u32).to_le_bytes());
    head.extend(u32::from(s.sep()).to_le_bytes());

    write_file(file, |w| {
        compress(&data, &mut head);
        w.write_all(&head)?;
        w.write_all(&Sha256::digest(&head))
    })
}

fn compress(data: &[u8], out: &mut Vec<u8>) {
    for part in data.chunks(BLOCK) {
        let packed = lz4_flex::block::compress(part);
        out.extend((packed.len() as u32).to_le_bytes());
        out.extend(packed);
    }
}

fn columns(s: &Store, order: &[u32], children: &[u32]) -> Vec<u8> {
    let mut data = Vec::with_capacity(order.len() * (PER_NODE + 16));
    // Column by column, because similar numbers next to each other compress much better.
    order.iter().for_each(|i| data.extend(s.size(*i).to_le_bytes()));
    order.iter().for_each(|i| data.extend(s.alloc(*i).to_le_bytes()));
    order.iter().for_each(|i| data.extend(s.mtime(*i).to_le_bytes()));
    order.iter().for_each(|i| data.extend(s.files(*i).to_le_bytes()));
    order.iter().for_each(|i| data.extend(s.dirs(*i).to_le_bytes()));
    children.iter().for_each(|n| data.extend(n.to_le_bytes()));
    order.iter().for_each(|i| data.extend((s.name(*i).len() as u16).to_le_bytes()));
    order.iter().for_each(|i| data.extend(s.flags(*i).to_le_bytes()));
    order.iter().for_each(|i| data.extend(s.name(*i)));
    data
}

/// Reads little-endian numbers and never goes past the end.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }
    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
}

/// The error is meant for the user.
pub fn load(file: &Path) -> Result<Arc<Scan>, String> {
    let bytes = std::fs::read(file).map_err(|e| format!("Could not open {}. {e}", file.display()))?;
    if bytes.starts_with(OLD_MAGIC) {
        return Err("This scan was saved by DiskCanopy 1, which version 2 cannot open.".into());
    }
    let body = bytes.strip_suffix(bytes.last_chunk::<32>().ok_or(BAD)?).ok_or(BAD)?;
    if !body.starts_with(MAGIC) || Sha256::digest(body)[..] != bytes[body.len()..] {
        return Err(BAD.into());
    }
    decode(body).map(Arc::new).ok_or_else(|| BAD.into())
}

/// `body` has the right checksum, but that alone does not make it a tree.
fn decode(body: &[u8]) -> Option<Scan> {
    let mut r = Reader(body);
    r.take(MAGIC.len())?;
    let nodes = r.u32()? as usize;
    let when = r.u32()?;
    let len = usize::try_from(r.u64()?).ok()?;
    let millis = r.u64()?;
    let (denied, hard_links) = (r.u64()?, r.u64()?);
    let excluded = r.u32()?;
    let sep = u8::try_from(r.u32()?).ok().filter(|s| matches!(s, b'/' | b'\\'))?;
    // LZ4 cannot shrink anything by more than 255 times: refuse before asking for the memory.
    if nodes == 0 || len < nodes.checked_mul(PER_NODE)? || len > body.len().checked_mul(256)? {
        return None;
    }
    let mut data = Vec::new();
    data.try_reserve_exact(len).ok()?;
    data.resize(len, 0u8);
    for part in data.chunks_mut(BLOCK) {
        let n = r.u32()? as usize;
        let got = lz4_flex::block::decompress_into(r.take(n)?, part).ok()?;
        if got != part.len() {
            return None;
        }
    }

    let mut rest = Reader(&data);
    let mut column = |width: usize| rest.take(nodes * width).map(Reader);
    let mut col: Vec<Reader> = COLUMNS.iter().map(|w| column(*w)).collect::<Option<_>>()?;
    let names = rest.0;
    let mut list = Vec::new();
    list.try_reserve_exact(nodes).ok()?;
    let mut child_counts = Vec::with_capacity(nodes);
    let mut name_at = 0usize;
    for _ in 0..nodes {
        let [size, alloc, mtime, files, dirs, kids, name_len, flags] = &mut col[..] else { return None };
        let n = NewNode {
            size: size.u64()?,
            alloc: alloc.u64()?,
            mtime: mtime.u32()?,
            files: files.u32()?,
            dirs: dirs.u32()?,
            name_start: u32::try_from(name_at).ok()?,
            name_len: name_len.u16()?,
            flags: flags.u16()?,
        };
        let kids = kids.u32()?;
        if kids > 0 && n.flags & flag::DIR == 0 {
            return None;
        }
        let name = names.get(name_at..name_at + usize::from(n.name_len))?;
        // Joined to a path, such a name would point to something outside its folder.
        if !list.is_empty() && (matches!(name, b"" | b"." | b"..") || name.iter().any(|c| *c == sep || *c == 0)) {
            return None;
        }
        child_counts.push(kids);
        name_at += usize::from(n.name_len);
        list.push(n);
    }
    let all_children: u64 = child_counts.iter().map(|n| u64::from(*n)).sum();
    if name_at != names.len() || all_children + 1 != nodes as u64 || list[0].flags & flag::DIR == 0 {
        return None;
    }
    // Folder totals must be the sums of what is inside, so later sums can never overflow either.
    let mut end = nodes;
    for i in (0..nodes).rev() {
        let start = end - child_counts[i] as usize;
        let mut t = Totals::default();
        for k in &list[start..end] {
            let dir = k.flags & flag::DIR != 0;
            t.size = t.size.checked_add(k.size)?;
            t.alloc = t.alloc.checked_add(k.alloc)?;
            t.files = t.files.checked_add(if dir { k.files } else { 1 })?;
            t.dirs = t.dirs.checked_add(k.dirs)?.checked_add(dir.into())?;
        }
        end = start;
        let n = &list[i];
        if n.flags & flag::DIR != 0 && t != (Totals { size: n.size, alloc: n.alloc, files: n.files, dirs: n.dirs }) {
            return None;
        }
    }

    let scan = Scan::empty(&names[..usize::from(list[0].name_len)], sep, Options::default());
    let s = scan.store();
    let block = s.add_names(names.into()).ok()?;
    let first = s.reserve(nodes - 1).ok()?; // node 0 already exists
    s.fill(0, super::store::NONE, block, &list[0]);
    let mut next = 1usize;
    for (i, count) in child_counts.iter().enumerate() {
        if *count == 0 {
            continue;
        }
        if next <= i {
            return None; // a node cannot come before its parent
        }
        for k in 0..*count as usize {
            s.fill(first + (next + k - 1) as u32, i as u32, block, &list[next + k]);
        }
        s.publish(i as u32, next as u32, *count);
        next += *count as usize;
    }
    scan.denied.store(denied, Relaxed);
    scan.hard_links.store(hard_links, Relaxed);
    scan.excluded.store(excluded.into(), Relaxed);
    scan.mark_loaded("saved scan", when, millis);
    Some(scan)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two folders and two files, stored level by level.
    fn sample() -> (Vec<u8>, usize) {
        let s = Store::new(b"C:\\x", b'\\');
        let named = |name_start, name_len, flags| NewNode { name_start, name_len, flags, ..NewNode::default() };
        let dir = s.add(0, &[named(0, 3, flag::DIR), named(3, 5, 0)], b"sub1.txt".as_slice().into()).unwrap();
        s.add(dir, &[NewNode { size: 7, alloc: 8, ..named(0, 5, 0) }], b"2.txt".as_slice().into()).unwrap();
        s.add_totals(dir, Totals { size: 7, alloc: 8, files: 1, dirs: 0 }, 5);
        s.add_totals(0, Totals { size: 0, alloc: 0, files: 1, dirs: 1 }, 5);
        (columns(&s, &[0, 1, 2, 3], &[2, 1, 0, 0]), 4)
    }

    fn body(data: &[u8], nodes: usize) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        out.extend((nodes as u32).to_le_bytes());
        out.extend([0; 4]);
        out.extend((data.len() as u64).to_le_bytes());
        out.extend([0; 28]);
        out.extend(u32::from(b'\\').to_le_bytes());
        compress(data, &mut out);
        out
    }

    #[test]
    fn a_good_tree_opens() {
        let (data, n) = sample();
        let scan = decode(&body(&data, n)).unwrap();
        let s = scan.store();
        assert_eq!(s.show_path(3), r"C:\x\sub\2.txt");
        assert_eq!(s.totals(0), Totals { size: 7, alloc: 8, files: 2, dirs: 1 });
        assert_eq!(s.find_path(br"c:\X\1.TXT"), Some(2));
    }

    #[test]
    fn names_that_leave_their_folder_are_refused() {
        let (data, n) = sample();
        let names = data.len() - 18; // C:\x, sub, 1.txt, 2.txt
        for (at, bad) in [(names + 4, "..\\"), (names + 7, "a\\b.x"), (names + 12, "a\0b.x")] {
            let mut d = data.clone();
            d[at..at + bad.len()].copy_from_slice(bad.as_bytes());
            assert!(decode(&body(&d, n)).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn damage_with_a_matching_checksum_never_panics() {
        let (data, n) = sample();
        let mut opened = 0;
        for at in 0..data.len() {
            for with in [1u8, 0x80, 0xFF] {
                let mut d = data.clone();
                d[at] ^= with;
                if let Some(scan) = decode(&body(&d, n)) {
                    opened += 1;
                    let s = scan.store();
                    s.walk(0, |i| s.path(i).len() < 1000);
                }
            }
        }
        assert!(opened > 0); // changed dates and letters are still a tree
        let whole = body(&data, n);
        for at in 0..whole.len() {
            decode(&whole[..at]);
            let mut b = whole.clone();
            b[at] ^= 0xFF;
            decode(&b);
        }
        for wrong in [0, 1, 3, 5, 1 << 27] {
            assert!(decode(&body(&data, wrong)).is_none());
        }
    }
}
