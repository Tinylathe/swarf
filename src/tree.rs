//! Every file and folder of one scan, in one block of memory (40 bytes each, plus the name).
//!
//! A folder is read in one go, so its children always sit next to each other: a folder only
//! needs to know where they start and how many there are.

use crate::kinds::{self, Kind};
use std::collections::{HashMap, hash_map};
use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

pub type Id = u32;
pub const ROOT: Id = 0;

pub const DIR: u8 = 1;
/// A second name for a file that was already counted (a hard link). Its size here is 0.
pub const LINK: u8 = 2;
/// Moved to the Recycle Bin, or gone.
pub const REMOVED: u8 = 4;
/// Windows did not let us look inside.
pub const DENIED: u8 = 8;
/// A shortcut to another folder or drive (junction or symbolic link). It is never followed.
pub const SHORTCUT: u8 = 16;
/// Only in the cloud: reading it would download it.
pub const CLOUD: u8 = 32;
/// Marked by Windows as a system file.
pub const SYSTEM: u8 = 64;

#[derive(Clone, Copy)]
pub struct Node {
    /// Space it really takes on the disk, with everything inside it.
    pub size: u64,
    pub parent: Id,
    /// Folders: the first child. Files: the low half of the length in bytes.
    a: u32,
    /// Folders: the number of children. Files: the high half of the length.
    b: u32,
    name: u32,
    /// Folders: files inside, at any depth. Files: 1.
    pub files: u32,
    /// Last change, in days since 1970.
    pub day: u16,
    name_len: u16,
    pub ext: u16,
    pub flags: u8,
}

/// What a scanner found in one folder.
pub struct Entry {
    pub name: OsString,
    pub size: u64,
    pub len: u64,
    pub day: u16,
    pub flags: u8,
    /// The file's number on its disk, when hard links are possible. 0 when unknown.
    pub file_id: u64,
}

pub struct Tree {
    nodes: Vec<Node>,
    names: Vec<u8>,
    exts: Vec<(Box<str>, Kind)>,
    ext_ids: HashMap<Box<str>, u16>,
    seen: HashMap<u64, Id>,
    /// The name that a file is counted under, and another name of the same file.
    links: Vec<(Id, Id)>,
    root: PathBuf,
    pub denied: u32,
}

#[derive(Clone, Default)]
pub struct KindTotal {
    pub size: u64,
    pub files: u64,
}

pub struct Summary {
    pub kinds: [KindTotal; 7],
    /// The same totals by age, in the steps of `map::AGES`.
    pub ages: [KindTotal; 5],
    /// Extension number, size, files. Largest first.
    pub exts: Vec<(u16, u64, u64)>,
    /// The largest files. Largest first.
    pub largest: Vec<Id>,
}

impl Tree {
    pub fn new(root: PathBuf) -> Tree {
        let mut tree = Tree {
            nodes: Vec::new(),
            names: Vec::new(),
            exts: vec![("".into(), Kind::Other)],
            ext_ids: HashMap::from([("".into(), 0)]),
            seen: HashMap::new(),
            links: Vec::new(),
            root,
            denied: 0,
        };
        tree.nodes.push(Node { size: 0, parent: ROOT, a: 0, b: 0, name: 0, files: 0, day: 0, name_len: 0, ext: 0, flags: DIR });
        tree
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.len() <= 1
    }

    /// Bytes of memory used by the tree itself.
    pub fn memory(&self) -> usize {
        self.nodes.capacity() * size_of::<Node>() + self.names.capacity() + self.links.capacity() * size_of::<(Id, Id)>()
    }

    pub fn node(&self, id: Id) -> &Node {
        &self.nodes[id as usize]
    }

    pub fn is_dir(&self, id: Id) -> bool {
        self.node(id).flags & DIR != 0
    }

    pub fn root_path(&self) -> &PathBuf {
        &self.root
    }

    /// The length of a file in bytes. 0 for folders.
    pub fn length(&self, id: Id) -> u64 {
        let n = self.node(id);
        if n.flags & DIR != 0 { 0 } else { u64::from(n.a) | u64::from(n.b) << 32 }
    }

    pub fn ext(&self, ext: u16) -> (&str, Kind) {
        let (name, kind) = &self.exts[ext as usize];
        (name, *kind)
    }

    pub fn kind(&self, id: Id) -> Kind {
        self.exts[self.node(id).ext as usize].1
    }

    pub fn os_name(&self, id: Id) -> &OsStr {
        if id == ROOT {
            return self.root.as_os_str();
        }
        let n = self.node(id);
        let bytes = &self.names[n.name as usize..n.name as usize + n.name_len as usize];
        // Safe: `add` stored exactly the bytes that `as_encoded_bytes` gave for this name.
        unsafe { OsStr::from_encoded_bytes_unchecked(bytes) }
    }

    pub fn name(&self, id: Id) -> String {
        self.os_name(id).to_string_lossy().into_owned()
    }

    pub fn path(&self, id: Id) -> PathBuf {
        let mut parts = Vec::new();
        let mut at = id;
        while at != ROOT {
            parts.push(at);
            at = self.node(at).parent;
        }
        let mut path = self.root.clone();
        for part in parts.into_iter().rev() {
            path.push(self.os_name(part));
        }
        path
    }

    /// The children that still exist, in the order they were read.
    pub fn children(&self, id: Id) -> impl Iterator<Item = Id> + '_ {
        let n = self.node(id);
        let range = if n.flags & DIR != 0 { n.a..n.a + n.b } else { 0..0 };
        range.filter(|&c| self.nodes[c as usize].flags & REMOVED == 0)
    }

    /// True when `id` is `folder` or anything inside it.
    pub fn is_inside(&self, mut id: Id, folder: Id) -> bool {
        loop {
            if id == folder {
                return true;
            }
            if id == ROOT {
                return false;
            }
            id = self.node(id).parent;
        }
    }

    /// Adds everything found in one folder. Returns the folders inside it, to be read next.
    /// `None` when there are more names than the tree can hold.
    pub fn add(&mut self, dir: Id, entries: Vec<Entry>) -> Option<Vec<(Id, OsString)>> {
        let first = u32::try_from(self.nodes.len()).ok()?;
        first.checked_add(u32::try_from(entries.len()).ok()?)?;
        let (mut size, mut files, mut dirs) = (0u64, 0u32, Vec::new());
        let count = entries.len() as u32;
        self.nodes.reserve(entries.len());
        for mut e in entries {
            let bytes = e.name.as_encoded_bytes();
            let name = u32::try_from(self.names.len()).ok()?;
            self.names.extend_from_slice(bytes);
            let name_len = bytes.len().min(u16::MAX as usize) as u16;
            let is_dir = e.flags & DIR != 0;
            let ext = if is_dir { 0 } else { self.ext_id(kinds::extension(bytes)) };
            let id = self.nodes.len() as Id;
            if !is_dir
                && e.file_id != 0
                && let Some(first) = self.counted_as(e.file_id, id)
            {
                self.correct(first, e.size, e.len);
                self.links.push((first, id));
                e.flags |= LINK;
                e.size = 0;
            }
            let (a, b, inside) = if is_dir { (0, 0, 0) } else { (e.len as u32, (e.len >> 32) as u32, 1) };
            self.nodes.push(Node { size: e.size, parent: dir, a, b, name, files: inside, day: e.day, name_len, ext, flags: e.flags });
            size += e.size;
            files += inside;
            if is_dir && e.flags & SHORTCUT == 0 {
                dirs.push((id, e.name));
            }
        }
        let n = &mut self.nodes[dir as usize];
        n.a = first;
        n.b = count;
        self.change(dir, size as i64, i64::from(files));
        Some(dirs)
    }

    /// The item that already stands for this file, if it has another name.
    fn counted_as(&mut self, file_id: u64, id: Id) -> Option<Id> {
        match self.seen.entry(file_id) {
            hash_map::Entry::Occupied(first) => Some(*first.get()),
            hash_map::Entry::Vacant(free) => {
                free.insert(id);
                None
            }
        }
    }

    /// Windows only updates the size next to the name that was used to change the file. The other
    /// names can still show an old size, often 0, so the largest one is the best answer.
    fn correct(&mut self, first: Id, size: u64, len: u64) {
        let n = &mut self.nodes[first as usize];
        if size > n.size {
            let more = size - n.size;
            (n.size, n.a, n.b) = (size, len as u32, (len >> 32) as u32);
            let parent = n.parent;
            self.change(parent, more as i64, 0);
        }
    }

    pub fn deny(&mut self, dir: Id) {
        self.nodes[dir as usize].flags |= DENIED;
        self.denied += 1;
    }

    /// Hard links only have to be remembered while the scan runs.
    pub fn finish(&mut self) {
        self.seen = HashMap::new();
        self.nodes.shrink_to_fit();
        self.names.shrink_to_fit();
        self.links.shrink_to_fit();
    }

    /// Takes files and folders out of the tree, after they left the disk.
    pub fn remove(&mut self, ids: &[Id]) {
        for &id in ids {
            if id != ROOT && self.exists(id) {
                let n = *self.node(id);
                self.change(n.parent, -(n.size as i64), -i64::from(n.files));
                self.nodes[id as usize].flags |= REMOVED;
            }
        }
        self.pass_on();
    }

    /// A file that lost the name it was counted under still takes its space under another name.
    fn pass_on(&mut self) {
        let mut links = std::mem::take(&mut self.links);
        let mut moved = HashMap::new();
        for pair in &mut links {
            pair.0 = *moved.get(&pair.0).unwrap_or(&pair.0);
            let (first, other) = *pair;
            if first == other || self.exists(first) || !self.exists(other) {
                continue;
            }
            let from = *self.node(first);
            let to = &mut self.nodes[other as usize];
            (to.size, to.a, to.b) = (from.size, from.a, from.b);
            to.flags &= !LINK;
            let parent = to.parent;
            self.change(parent, from.size as i64, 0);
            moved.insert(first, other);
            pair.0 = other;
        }
        self.links = links;
    }

    /// True when the same file has another name in this tree, so deleting this one frees nothing.
    pub fn has_other_name(&self, id: Id) -> bool {
        self.links.iter().any(|&(a, b)| a != b && (a == id && self.exists(b) || b == id && self.exists(a)))
    }

    fn change(&mut self, mut dir: Id, size: i64, files: i64) {
        loop {
            let n = &mut self.nodes[dir as usize];
            n.size = n.size.saturating_add_signed(size);
            n.files = (i64::from(n.files) + files).clamp(0, i64::from(u32::MAX)) as u32;
            if dir == ROOT {
                return;
            }
            dir = n.parent;
        }
    }

    fn ext_id(&mut self, ext: String) -> u16 {
        if let Some(&id) = self.ext_ids.get(ext.as_str()) {
            return id;
        }
        if self.exts.len() > u16::MAX as usize {
            return 0;
        }
        let id = self.exts.len() as u16;
        let kind = Kind::of(&ext);
        let ext: Box<str> = ext.into();
        self.exts.push((ext.clone(), kind));
        self.ext_ids.insert(ext, id);
        id
    }

    /// False once it, or a folder it was in, has left the disk.
    pub fn exists(&self, mut id: Id) -> bool {
        while id != ROOT {
            let n = self.node(id);
            if n.flags & REMOVED != 0 {
                return false;
            }
            id = n.parent;
        }
        true
    }

    /// Calls `f` for every file inside `dir`, at any depth.
    pub fn each_file(&self, dir: Id, mut f: impl FnMut(Id, &Node)) {
        let mut stack = vec![dir];
        while let Some(d) = stack.pop() {
            for c in self.children(d) {
                let n = self.node(c);
                if n.flags & DIR != 0 { stack.push(c) } else { f(c, n) }
            }
        }
    }

    /// Totals by kind, extension and age, and the `top` largest files, for one folder.
    pub fn summary(&self, dir: Id, top: usize, today: u16) -> Summary {
        let mut ages: [KindTotal; 5] = Default::default();
        let mut by_ext = vec![(0u64, 0u64); self.exts.len()];
        let mut heap = std::collections::BinaryHeap::with_capacity(top + 1);
        self.each_file(dir, |id, n| {
            let e = &mut by_ext[n.ext as usize];
            e.0 += n.size;
            e.1 += 1;
            let age = &mut ages[crate::map::age(today, n.day)];
            age.size += n.size;
            age.files += 1;
            if n.size > 0 && (heap.len() < top || heap.peek().is_some_and(|std::cmp::Reverse((s, _))| n.size > *s)) {
                heap.push(std::cmp::Reverse((n.size, id)));
                if heap.len() > top {
                    heap.pop();
                }
            }
        });
        let mut kinds: [KindTotal; 7] = Default::default();
        let mut exts = Vec::new();
        for (i, (size, files)) in by_ext.into_iter().enumerate() {
            if files > 0 {
                let k = &mut kinds[self.exts[i].1 as usize];
                k.size += size;
                k.files += files;
                exts.push((i as u16, size, files));
            }
        }
        exts.sort_by(|x, y| y.1.cmp(&x.1).then(x.0.cmp(&y.0)));
        let mut largest: Vec<_> = heap.into_iter().map(|r| r.0).collect();
        largest.sort_by(|x, y| y.0.cmp(&x.0).then(x.1.cmp(&y.1)));
        Summary { kinds, ages, exts, largest: largest.into_iter().map(|x| x.1).collect() }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn file(name: &str, size: u64) -> Entry {
        Entry { name: name.into(), size, len: size, day: 20_000, flags: 0, file_id: 0 }
    }
    pub fn dir(name: &str) -> Entry {
        Entry { flags: DIR, ..file(name, 0) }
    }

    #[test]
    fn node_stays_small() {
        assert_eq!(size_of::<Node>(), 40);
    }

    #[test]
    fn sizes_add_up_and_come_off_again() {
        let mut t = Tree::new("/r".into());
        let subs = t.add(ROOT, vec![file("a.mp4", 100), dir("sub"), file("b.txt", 5)]).unwrap();
        assert_eq!(subs.len(), 1);
        t.add(subs[0].0, vec![file("c.mp4", 50), file("d", 1)]).unwrap();
        assert_eq!((t.node(ROOT).size, t.node(ROOT).files), (156, 4));
        assert_eq!(t.path(4).to_string_lossy().replace('\\', "/"), "/r/sub/c.mp4");
        let s = t.summary(ROOT, 2, 20_010);
        assert_eq!((s.ages[0].files, s.ages[4].files), (4, 0));
        assert_eq!(s.kinds[Kind::Video as usize].size, 150);
        assert_eq!(s.largest, vec![1, 4]);
        assert_eq!(t.ext(s.exts[0].0).0, "mp4");
        t.remove(&[4]);
        t.remove(&[4]);
        assert_eq!((t.node(ROOT).size, t.node(ROOT).files), (106, 3));
        assert_eq!(t.children(2).count(), 1);
        t.remove(&[2]);
        assert_eq!((t.node(ROOT).size, t.node(ROOT).files), (105, 2));
        assert!(!t.exists(4) && t.exists(1));
        assert!(t.is_inside(4, 2) && !t.is_inside(1, 2));
    }

    #[test]
    fn hard_links_count_once() {
        let mut t = Tree::new("/r".into());
        let link = |n: &str| Entry { file_id: 7, ..file(n, 100) };
        t.add(ROOT, vec![link("one"), link("two")]).unwrap();
        assert_eq!(t.node(ROOT).size, 100);
        assert!(t.node(2).flags & LINK != 0);
    }

    #[test]
    fn an_old_size_next_to_another_name_is_corrected() {
        for sizes in [[0, 300], [300, 0]] {
            let mut t = Tree::new("/r".into());
            let link = |n: &str, size| Entry { file_id: 7, ..file(n, size) };
            t.add(ROOT, vec![dir("a"), dir("b"), file("c", 5)]).unwrap();
            t.add(1, vec![link("one", sizes[0])]).unwrap();
            t.add(2, vec![link("two", sizes[1])]).unwrap();
            assert_eq!((t.node(ROOT).size, t.node(1).size, t.node(2).size), (305, 300, 0));
            assert_eq!(t.length(4), 300);
        }
    }

    #[test]
    fn a_file_with_another_name_keeps_its_space() {
        let mut t = Tree::new("/r".into());
        let link = |n: &str| Entry { file_id: 7, ..file(n, 100) };
        t.add(ROOT, vec![dir("a"), dir("b"), file("c", 5)]).unwrap();
        t.add(1, vec![link("one"), link("two")]).unwrap();
        t.add(2, vec![link("three")]).unwrap();
        t.finish();
        assert!(t.has_other_name(4) && t.has_other_name(6) && !t.has_other_name(3));
        t.remove(&[4]);
        assert_eq!((t.node(ROOT).size, t.node(5).size, t.node(ROOT).files), (105, 100, 3));
        t.remove(&[1]);
        assert_eq!((t.node(ROOT).size, t.node(2).size, t.node(6).size), (105, 100, 100));
        assert!(!t.has_other_name(6));
        t.remove(&[6]);
        assert_eq!((t.node(ROOT).size, t.node(ROOT).files), (5, 1));
    }

    #[test]
    fn long_files_keep_their_length() {
        let mut t = Tree::new("/r".into());
        t.add(ROOT, vec![Entry { len: 5 << 32 | 9, ..file("big", 1) }]).unwrap();
        assert_eq!(t.length(1), 5 << 32 | 9);
    }
}
