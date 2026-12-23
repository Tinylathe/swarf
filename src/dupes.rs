//! Finds files with the same contents.
//!
//! Three steps, each on what the one before left over: same length, same samples (start, middle
//! and end), then the whole contents compared byte for byte. No checksum decides that two files are equal.

use crate::tree::{CLOUD, Id, LINK, ROOT, SHORTCUT, SYSTEM, Tree};
use std::collections::HashMap;
use std::fs::File;
use std::hash::{BuildHasher, RandomState};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, RwLock};

#[derive(Default)]
pub struct Progress {
    pub stop: AtomicBool,
    /// Bytes of candidates finished and in total. Both grow only as an estimate.
    pub done: AtomicU64,
    pub total: AtomicU64,
}

pub struct Group {
    /// Length of each copy in bytes.
    pub len: u64,
    /// The copy that changed first comes first. That one is kept by default.
    pub files: Vec<Id>,
}

impl Group {
    /// Space that comes free when one copy stays.
    pub fn extra(&self) -> u64 {
        self.len * (self.files.len() as u64 - 1)
    }
}

type Item = (Id, PathBuf);

/// Looks at every file of at least `min` bytes inside `dir`. `skip` leaves out folders where copies are normal.
pub fn find(tree: &RwLock<Tree>, dir: Id, min: u64, skip: &(dyn Fn(&Path) -> bool + Sync), progress: &Progress) -> Vec<Group> {
    let groups = candidates(&tree.read().unwrap(), dir, min, skip);
    progress.total.store(groups.iter().map(|(len, files)| len * files.len() as u64).sum(), Relaxed);
    let (next, found) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get()).clamp(1, 4);
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                let mut buffers = (vec![0u8; CHUNK], vec![0u8; CHUNK]);
                while let Some((len, files)) = groups.get(next.fetch_add(1, Relaxed)) {
                    if progress.stop.load(Relaxed) {
                        return;
                    }
                    let same = same_contents(*len, files, &mut buffers, &progress.stop);
                    progress.done.fetch_add(len * files.len() as u64, Relaxed);
                    found.lock().unwrap().extend(same.into_iter().map(|files| Group { len: *len, files }));
                }
            });
        }
    });
    let mut found = found.into_inner().unwrap();
    let tree = tree.read().unwrap();
    for g in &mut found {
        g.files.sort_by_key(|&id| (tree.node(id).day, tree.path(id).as_os_str().len(), id));
    }
    found.sort_by(|a, b| b.extra().cmp(&a.extra()).then(a.files.cmp(&b.files)));
    found
}

/// Files that share their length with another one, largest first.
fn candidates(tree: &Tree, dir: Id, min: u64, skip: &dyn Fn(&Path) -> bool) -> Vec<(u64, Vec<Item>)> {
    let mut all = Vec::new();
    let mut stack = vec![dir];
    while let Some(d) = stack.pop() {
        if d != ROOT && skip(&tree.path(d)) {
            continue;
        }
        for c in tree.children(d) {
            let n = tree.node(c);
            if tree.is_dir(c) {
                stack.push(c);
            } else if n.flags & (LINK | CLOUD | SHORTCUT | SYSTEM) == 0 && tree.length(c) >= min.max(1) {
                all.push((tree.length(c), c));
            }
        }
    }
    all.sort_unstable_by(|a, b| b.cmp(a));
    all.chunk_by(|a, b| a.0 == b.0)
        .filter(|g| g.len() > 1)
        .map(|g| (g[0].0, g.iter().map(|&(_, id)| (id, tree.path(id))).collect()))
        .collect()
}

const CHUNK: usize = 256 * 1024;
const SAMPLE: usize = 4096;

fn same_contents(len: u64, files: &[Item], buffers: &mut (Vec<u8>, Vec<u8>), stop: &AtomicBool) -> Vec<Vec<Id>> {
    let mut by_sample: HashMap<u64, Vec<&Item>> = HashMap::new();
    let hasher = RandomState::new();
    for f in files {
        // A file that is locked, gone or changed since the scan is left out.
        if let Ok(sample) = sample(&f.1, len) {
            by_sample.entry(hasher.hash_one(&sample)).or_default().push(f);
        }
    }
    let mut out = Vec::new();
    for files in by_sample.into_values().filter(|f| f.len() > 1) {
        let mut sets: Vec<(&Path, Vec<Id>)> = Vec::new();
        for (id, path) in files {
            if stop.load(Relaxed) {
                return Vec::new();
            }
            match sets.iter_mut().find(|(first, _)| equal(first, path, buffers, stop).unwrap_or(false)) {
                Some((_, set)) => set.push(*id),
                None => sets.push((path, vec![*id])),
            }
        }
        out.extend(sets.into_iter().map(|s| s.1).filter(|s| s.len() > 1));
    }
    out
}

fn open(path: &Path, len: u64) -> std::io::Result<File> {
    let file = File::open(path)?;
    if file.metadata()?.len() == len { Ok(file) } else { Err(std::io::ErrorKind::InvalidData.into()) }
}

fn sample(path: &Path, len: u64) -> std::io::Result<Vec<u8>> {
    let mut file = open(path, len)?;
    let mut out = Vec::with_capacity(SAMPLE * 3);
    let part = SAMPLE as u64;
    let starts = if len <= part * 3 { vec![0, part, part * 2] } else { vec![0, len / 2, len - part] };
    for start in starts {
        file.seek(SeekFrom::Start(start))?;
        (&mut file).take(part).read_to_end(&mut out)?;
    }
    Ok(out)
}

fn fill(file: &mut File, buffer: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buffer.len() {
        match file.read(&mut buffer[n..])? {
            0 => break,
            read => n += read,
        }
    }
    Ok(n)
}

fn equal(a: &Path, b: &Path, (x, y): &mut (Vec<u8>, Vec<u8>), stop: &AtomicBool) -> std::io::Result<bool> {
    let (mut a, mut b) = (File::open(a)?, File::open(b)?);
    loop {
        let (n, m) = (fill(&mut a, x)?, fill(&mut b, y)?);
        if n != m || x[..n] != y[..m] || stop.load(Relaxed) {
            return Ok(false);
        }
        if n < x.len() {
            return Ok(true);
        }
    }
}

/// Checks two files again, right before `a` is deleted because `b` stays.
pub fn still_equal(a: &Path, b: &Path) -> bool {
    // If `b` became a link to `a` since the scan, it holds nothing of its own.
    let real = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_file()).then(|| std::fs::canonicalize(p).ok()).flatten();
    let (Some(real_a), Some(real_b)) = (real(a), real(b)) else { return false };
    real_a != real_b && equal(a, b, &mut (vec![0; CHUNK], vec![0; CHUNK]), &AtomicBool::new(false)).unwrap_or(false)
}
