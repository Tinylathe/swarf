//! The map: a treemap cut from one sheet of equal squares.
//!
//! Every block starts and ends on a whole square, so its size can be read by counting squares.

use crate::kinds::Kind;
use crate::tree::{Id, Tree};

pub const NONE: u32 = u32::MAX;
/// Rows of squares that a folder's name takes.
const HEAD: u16 = 2;

pub struct Tile {
    pub node: Id,
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
    pub kind: Kind,
    /// 0, 1 or 2: neighbours get another shade, so they can be told apart.
    pub shade: u8,
    /// Too small to open here: a whole folder, or the small files of `node` together.
    pub rest: bool,
}

/// A folder's name strip. When a folder only holds one other folder, both share a strip.
pub struct Head {
    pub node: Id,
    pub last: Id,
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
    pub depth: u8,
}

pub struct Map {
    pub cols: u16,
    pub rows: u16,
    pub tiles: Vec<Tile>,
    pub heads: Vec<Head>,
    /// For every square: which tile owns it, or NONE.
    pub owner: Vec<u32>,
    /// For every square: the folder directly inside the shown one. Used to cut wider gaps.
    region: Vec<Id>,
    pub bytes: u64,
    /// Squares that show files.
    pub used: u32,
}

#[derive(Clone, Copy)]
struct Area {
    x: u16,
    y: u16,
    w: u16,
    h: u16,
}

impl Map {
    pub fn build(tree: &Tree, dir: Id, cols: u16, rows: u16) -> Map {
        let squares = cols as usize * rows as usize;
        let mut map = Map {
            cols, rows, tiles: Vec::new(), heads: Vec::new(),
            owner: vec![NONE; squares], region: vec![NONE; squares], bytes: tree.node(dir).size, used: 0,
        };
        if squares > 0 && map.bytes > 0 {
            map.place(tree, dir, Area { x: 0, y: 0, w: cols, h: rows }, 0, NONE);
        }
        map.used = map.owner.iter().filter(|&&o| o != NONE).count() as u32;
        map
    }

    /// About how many bytes one square stands for.
    pub fn bytes_per_square(&self) -> u64 {
        self.bytes.checked_div(u64::from(self.used)).unwrap_or(0)
    }

    pub fn at(&self, col: u16, row: u16) -> Option<&Tile> {
        if col >= self.cols || row >= self.rows {
            return None;
        }
        self.tiles.get(self.owner[row as usize * self.cols as usize + col as usize] as usize)
    }

    pub fn head_at(&self, col: u16, row: u16) -> Option<&Head> {
        self.heads.iter().rev().find(|h| col >= h.x && col < h.x + h.w && row >= h.y && row < h.y + HEAD)
    }

    fn place(&mut self, tree: &Tree, top: Id, mut area: Area, depth: u8, region: Id) {
        let mut dir = top;
        let mut items: Vec<(u64, Id)>;
        loop {
            items = tree.children(dir).map(|c| (tree.node(c).size, c)).filter(|c| c.0 > 0).collect();
            match items[..] {
                [(_, only)] if depth > 0 && tree.is_dir(only) => dir = only,
                _ => break,
            }
        }
        if items.is_empty() || area.w == 0 || area.h == 0 {
            return;
        }
        items.sort_unstable_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        if depth > 0 && depth <= 2 && area.w >= 9 && area.h >= HEAD + 3 {
            self.heads.push(Head { node: top, last: dir, x: area.x, y: area.y, w: area.w, h: area.h, depth });
            for row in area.y..area.y + HEAD {
                for col in area.x..area.x + area.w {
                    self.region[row as usize * self.cols as usize + col as usize] = region;
                }
            }
            area.y += HEAD;
            area.h -= HEAD;
        }
        // Squarified layout (Bruls, Huizing, van Wijk), on exact numbers. Edges snap to squares at the end.
        let total: f64 = items.iter().map(|i| i.0 as f64).sum();
        let scale = f64::from(area.w) * f64::from(area.h) / total;
        let (mut x, mut y, mut w, mut h) = (f64::from(area.x), f64::from(area.y), f64::from(area.w), f64::from(area.h));
        let (mut i, mut left) = (0, total * scale);
        while i < items.len() {
            let snapped = snap(x, y, w, h);
            // What is left would not fill half a square each: show it as one block.
            if items[i].0 as f64 * scale < 0.5 || left < 0.5 {
                self.fill(Tile { node: dir, x: snapped.x, y: snapped.y, w: snapped.w, h: snapped.h, kind: biggest_kind(tree, items[i].1), shade: 2, rest: true }, region);
                return;
            }
            let short = w.min(h);
            let (mut row, mut end) = (items[i].0 as f64 * scale, i + 1);
            let first = row;
            let worst = |sum: f64, small: f64| (short * short * first / (sum * sum)).max(sum * sum / (short * short * small));
            while end < items.len() {
                let area = items[end].0 as f64 * scale;
                if worst(row + area, area) > worst(row, items[end - 1].0 as f64 * scale) {
                    break;
                }
                row += area;
                end += 1;
            }
            let thick = row / short;
            let mut along = 0.0;
            for (k, &(size, id)) in items[i..end].iter().enumerate() {
                let long = size as f64 * scale / thick;
                let a = if w >= h { snap(x, y + along, thick, long) } else { snap(x + along, y, long, thick) };
                along += long;
                if a.w == 0 || a.h == 0 {
                    continue;
                }
                let region = if depth == 0 { id } else { region };
                if tree.is_dir(id) && a.w >= 2 && a.h >= 2 && u32::from(a.w) * u32::from(a.h) >= 6 {
                    self.place(tree, id, a, depth + 1, region);
                } else {
                    let shade = ((i + k) % 3) as u8;
                    self.fill(Tile { node: id, x: a.x, y: a.y, w: a.w, h: a.h, kind: biggest_kind(tree, id), shade, rest: tree.is_dir(id) }, region);
                }
            }
            if w >= h { x += thick; w -= thick } else { y += thick; h -= thick }
            left -= row;
            i = end;
        }
    }

    fn fill(&mut self, tile: Tile, region: Id) {
        if tile.w == 0 || tile.h == 0 {
            return;
        }
        let index = self.tiles.len() as u32;
        for row in tile.y..tile.y + tile.h {
            let start = row as usize * self.cols as usize + tile.x as usize;
            self.owner[start..start + tile.w as usize].fill(index);
            self.region[start..start + tile.w as usize].fill(region);
        }
        self.tiles.push(tile);
    }
}

fn snap(x: f64, y: f64, w: f64, h: f64) -> Area {
    let edge = |v: f64| (v + 0.5).floor().max(0.0) as u16;
    let (left, top) = (edge(x), edge(y));
    Area { x: left, y: top, w: edge(x + w).saturating_sub(left), h: edge(y + h).saturating_sub(top) }
}

/// The kind of the largest file, following the largest folder down.
fn biggest_kind(tree: &Tree, mut id: Id) -> Kind {
    while tree.is_dir(id) {
        match tree.children(id).max_by_key(|&c| tree.node(c).size) {
            Some(c) => id = c,
            None => return Kind::Other,
        }
    }
    tree.kind(id)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Paint {
    Kinds,
    /// Light up one kind and turn the others off.
    Only(Kind),
    /// Light up one extension.
    OnlyExt(u16),
    /// Bright is new, dark is old. Holds today, in days since 1970.
    Age(u16),
}

pub const INK: u32 = 0x141718;
/// A square that is not lit.
pub const OFF: u32 = 0x2A3132;
pub const COLORS: [u32; 7] = [0xBDF52D, 0x119BD6, 0xFE39A1, 0xFEB6A9, 0x9F6923, 0x7E34FB, 0x5C6866];
/// One hue, from this month to more than three years ago.
pub const AGES: [(u16, u32, &str); 5] = [
    (31, 0xEDFFC2, "Changed in the last month"),
    (183, 0xBDF52D, "In the last six months"),
    (365, 0x8DB924, "In the last year"),
    (1096, 0x60801F, "In the last three years"),
    (u16::MAX, 0x3E521F, "Older than three years"),
];

fn shade(color: u32, percent: u32) -> u32 {
    let c = |s: u32| ((color >> s & 255) * percent / 100) << s;
    c(16) | c(8) | c(0)
}

/// Which step of `AGES` a day falls in.
pub fn age(today: u16, day: u16) -> usize {
    let days = today.saturating_sub(day);
    AGES.iter().position(|a| days <= a.0).unwrap_or(AGES.len() - 1)
}

impl Map {
    pub fn color(&self, tree: &Tree, tile: &Tile, paint: Paint) -> u32 {
        let base = match paint {
            Paint::Kinds => COLORS[tile.kind as usize],
            Paint::Only(kind) if tile.kind == kind => COLORS[kind as usize],
            Paint::OnlyExt(ext) if !tile.rest && tree.node(tile.node).ext == ext => COLORS[tile.kind as usize],
            Paint::Age(today) => AGES[age(today, tree.node(tile.node).day)].1,
            _ => return OFF,
        };
        shade(base, [100, 88, 76][tile.shade as usize])
    }

    /// Draws the squares into 32-bit pixels (0xFFRRGGBB). `cell` is the size of a square with its gap.
    pub fn draw(&self, tree: &Tree, paint: Paint, cell: usize, pixels: &mut Vec<u32>) {
        let (cols, rows) = (self.cols as usize, self.rows as usize);
        let width = cols * cell;
        pixels.clear();
        pixels.resize(width * rows * cell, 0xFF00_0000 | INK);
        let colors: Vec<u32> = self.tiles.iter().map(|t| 0xFF00_0000 | self.color(tree, t, paint)).collect();
        let gap = (cell / 8).max(1);
        for row in 0..rows {
            for col in 0..cols {
                let at = row * cols + col;
                let owner = self.owner[at];
                if owner == NONE {
                    continue;
                }
                // Folders are kept apart by a wider cut.
                let other = |next: usize| self.region[next] != self.region[at];
                let edge = |next: usize| if other(next) { gap } else if self.owner[next] != owner { gap.div_ceil(2) } else { 0 };
                let right = gap + if col + 1 < cols { edge(at + 1) } else { 0 };
                let bottom = gap + if row + 1 < rows { edge(at + cols) } else { 0 };
                let left = if col > 0 && other(at - 1) { gap } else { 0 };
                let top = if row > 0 && other(at - cols) { gap } else { 0 };
                for y in top..cell - bottom {
                    let start = (row * cell + y) * width + col * cell;
                    pixels[start + left..start + cell - right].fill(colors[owner as usize]);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::{ROOT, tests::{dir, file}};

    fn sample() -> Tree {
        let mut t = Tree::new("/r".into());
        let mut top = vec![file("film.mkv", 4000), dir("photos"), dir("empty"), file("song.mp3", 900)];
        top.extend((0..500).map(|i| file(&format!("s{i}.txt"), 1)));
        let subs = t.add(ROOT, top).unwrap();
        t.add(subs[0].0, (0..40).map(|i| file(&format!("p{i}.jpg"), 60 + i)).collect()).unwrap();
        t
    }

    #[test]
    fn every_square_belongs_to_someone() {
        let t = sample();
        for (cols, rows) in [(1, 1), (3, 50), (50, 3), (40, 30), (107, 80)] {
            let m = Map::build(&t, ROOT, cols, rows);
            let names: u32 = m.heads.iter().map(|h| u32::from(h.w) * u32::from(HEAD)).sum();
            assert_eq!(m.used + names, u32::from(cols) * u32::from(rows), "{cols}x{rows}");
            for (i, tile) in m.tiles.iter().enumerate() {
                assert!(tile.x + tile.w <= cols && tile.y + tile.h <= rows);
                assert_eq!(m.owner[tile.y as usize * cols as usize + tile.x as usize], i as u32, "tiles never overlap");
            }
        }
    }

    #[test]
    fn blocks_match_sizes() {
        let t = sample();
        let m = Map::build(&t, ROOT, 107, 80);
        let film = m.tiles.iter().find(|x| x.node == 1).unwrap();
        let share = f64::from(film.w * film.h) / f64::from(107 * 80);
        let real = 4000.0 / t.node(ROOT).size as f64;
        assert!((share - real).abs() < 0.02, "{share} is not close to {real}");
        assert_eq!(film.kind, Kind::Video);
        assert_eq!(m.at(film.x, film.y).unwrap().node, 1);
        assert!(m.at(107, 0).is_none());
        assert_eq!(m.head_at(m.heads[0].x, m.heads[0].y).unwrap().node, 2);
    }

    #[test]
    fn empty_folder_gives_an_empty_map() {
        let m = Map::build(&Tree::new("/r".into()), ROOT, 10, 10);
        assert_eq!((m.used, m.bytes_per_square()), (0, 0));
        assert_eq!(Map::build(&sample(), ROOT, 0, 10).tiles.len(), 0);
    }

    #[test]
    fn drawing_fills_the_right_pixels() {
        let t = sample();
        let m = Map::build(&t, ROOT, 40, 30);
        let mut px = Vec::new();
        m.draw(&t, Paint::Only(Kind::Video), 8, &mut px);
        assert_eq!(px.len(), 40 * 8 * 30 * 8);
        let film = m.tiles.iter().find(|x| x.node == 1).unwrap();
        let at = |col: u16, row: u16| px[(row as usize * 8 + 3) * 320 + col as usize * 8 + 3];
        assert_eq!(at(film.x, film.y), 0xFFBDF52D);
        let song = m.tiles.iter().find(|x| x.node == 4).unwrap();
        assert_eq!(at(song.x, song.y), 0xFF00_0000 | OFF);
    }
}
