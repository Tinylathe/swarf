//! Everything the window draws. Drawing also notes where each button is, for clicks and the Tab key.

use super::gfx::{Align, Font, Rect};
use super::*;
use swarf::kinds::KINDS;
use swarf::map::{AGES, COLORS, INK, OFF};

pub const ROW: f32 = 46.0;
const TOP: f32 = 56.0;
const BOTTOM: f32 = 60.0;
const PAD: f32 = 16.0;
const LIME: u32 = 0xBDF52D;
const PAPER: u32 = 0xF5F7F2;
const CHALK: u32 = 0xC3CBC6;

#[derive(Clone, Copy)]
pub struct Theme {
    pub back: u32,
    side: u32,
    fore: u32,
    soft: u32,
    line: u32,
    edge: u32,
    over: u32,
}

const DARK: Theme = Theme { back: INK, side: 0x1C2223, fore: PAPER, soft: 0xAAB4B1, line: 0x3A4445, edge: 0x7D8987, over: 0x2A3132 };
const LIGHT: Theme = Theme { back: PAPER, side: 0xE8ECE4, fore: INK, soft: 0x4D5557, line: 0xC5CCC2, edge: 0x6D7876, over: 0xD7DDD2 };

/// The scroll bar's handle.
pub fn thumb(height: f32, view: Rect, scroll: f32) -> Rect {
    let h = (view.h * view.h / height).max(28.0);
    Rect::new(view.right() - 6.0, view.y + (view.h - h) * scroll / (height - view.h).max(1.0), 6.0, h)
}

#[derive(Clone, Copy, PartialEq)]
enum Look {
    Lime,
    Line,
    Quiet,
}

impl App {
    pub fn theme(&self) -> Theme {
        if self.light { LIGHT } else { DARK }
    }

    /// Size of one square with its gap, in pixels.
    pub fn cell(&self) -> usize {
        ((8.0 * self.scale).round() as usize).max(6)
    }

    pub fn draw(&mut self) {
        let theme = self.theme();
        if self.size.0 == 0 || self.gfx.begin(self.window, self.size, self.scale, theme.back).is_err() {
            return;
        }
        self.hits.clear();
        let (w, h) = (self.size.0 as f32 / self.scale, self.size.1 as f32 / self.scale);
        if self.scan.is_some() { self.draw_map_screen(w, h) } else { self.draw_start(w, h) }
        self.draw_toast(w, h);
        self.draw_dialog(w, h);
        if self.keys
            && let Some(hit) = self.focus.as_ref().and_then(|f| self.hits.iter().find(|h| h.action == *f))
        {
            self.gfx.outline(hit.rect.grow(3.0), 5.0, 2.0, theme.fore);
        }
        if !self.gfx.end() {
            self.map_old = true;
            self.redraw();
        }
    }

    fn over(&self, r: Rect) -> bool {
        r.has(self.mouse.0, self.mouse.1)
    }

    fn hit(&mut self, rect: Rect, action: Action) {
        self.hits.push(Hit { rect, action });
    }

    fn button(&mut self, r: Rect, label: &str, look: Look, on: bool, action: Action) {
        let t = self.theme();
        let over = self.over(r);
        let text = match look {
            Look::Lime => {
                self.gfx.round(r, 3.0, if over { 0xCBFF45 } else { LIME });
                INK
            }
            _ if on => {
                self.gfx.round(r, 3.0, t.fore);
                t.back
            }
            _ => {
                if over {
                    self.gfx.round(r, 3.0, t.over);
                }
                if look == Look::Line {
                    self.gfx.outline(r, 3.0, 1.0, t.edge);
                }
                t.fore
            }
        };
        self.gfx.text(label, Font::Strong, r, text, Align::Center);
        self.hit(r, action);
    }

    fn button_width(&self, label: &str) -> f32 {
        self.gfx.width(label, Font::Strong) + 28.0
    }

    /// The sign of Swarf: a sheet of squares, and two that came off.
    fn draw_sign(&self, x: f32, y: f32, s: f32) {
        self.gfx.round(Rect::new(x, y, s, s), s * 0.18, INK);
        // Whole pixels keep the squares even.
        let snap = |v: f32| (v * self.scale).round() / self.scale;
        let u = snap(s / 8.0);
        let (x, y) = (snap(x + (s - 6.0 * u) / 2.0), snap(y + s - 5.0 * u));
        let square = |cx: f32, cy: f32, c| self.gfx.fill(Rect::new(x + snap(u * cx), y + snap(u * cy), u - 1.0 / self.scale, u - 1.0 / self.scale), c);
        for (row, n) in [3, 4, 5, 6].into_iter().enumerate() {
            for col in 0..n {
                square(col as f32, row as f32, LIME);
            }
        }
        square(3.7, -2.0, LIME);
        square(5.0, -0.7, 0x8DB924);
    }

    /// A bar of squares, filled up to `part` (0 to 1), column by column.
    fn squares(&self, r: Rect, rows: usize, part: f64, on: u32, off: u32) {
        let pitch = r.h / rows as f32;
        let cols = (r.w / pitch).floor() as usize;
        let all = cols * rows;
        let lit = ((part * all as f64).round() as usize).clamp(usize::from(part > 0.0), all.saturating_sub(usize::from(part < 1.0)));
        // Whole pixels keep the squares sharp.
        let snap = |v: f32| (v * self.scale).round() / self.scale;
        let gap = (pitch / 8.0).max(1.0 / self.scale);
        for i in 0..all {
            let (x, y) = (snap(r.x + (i / rows) as f32 * pitch), snap(r.y + (i % rows) as f32 * pitch));
            self.gfx.fill(Rect::new(x, y, snap(pitch - gap), snap(pitch - gap)), if i < lit { on } else { off });
        }
    }

    // ---------------------------------------------------------------- start

    fn draw_start(&mut self, w: f32, h: f32) {
        let t = self.theme();
        self.draw_sign(PAD + 4.0, 12.0, 34.0);
        self.gfx.text("Swarf", Font::Brand, Rect::new(PAD + 48.0, 12.0, 200.0, 34.0), t.fore, Align::Left);

        let width = (w - 2.0 * PAD - 16.0).min(880.0);
        let x = PAD + 4.0 + ((w - width - 2.0 * PAD) / 2.0).clamp(0.0, 90.0);
        // Many drives get smaller rows. What still does not fit can be reached with the button.
        let room = h - TOP - 240.0;
        let pitch = (room / self.drives.len().max(1) as f32).clamp(46.0, 92.0);
        let small = pitch < 92.0;
        let shown = self.drives.len().min((room / pitch).max(1.0) as usize);
        let tall = 170.0 + shown as f32 * pitch;
        let mut y = ((h - TOP - tall) / 2.6).max(12.0) + TOP;
        self.gfx.text("What fills this PC?", Font::Headline, Rect::new(x - 2.0, y, width, 66.0), t.fore, Align::Left);
        y += 76.0;
        y += self.gfx.paragraph("Pick a drive or a folder to see it as squares. Swarf only reads names, sizes and dates, and nothing leaves this PC.", Font::Body, Rect::new(x, y, width.min(560.0), 60.0), t.soft);
        y += 26.0;
        let drives: Vec<_> = self.drives.iter().take(shown).map(|d| (d.root.clone(), d.name.clone(), d.total, d.free)).collect();
        for (root, name, total, free) in drives {
            let bar = whole(width, 9.0);
            let r = Rect::new(x - 14.0, y, bar + 28.0, if small { 44.0 } else { 80.0 });
            let top = if small { 2.0 } else { 10.0 };
            if self.over(r) {
                self.gfx.round(r, 4.0, t.side);
            }
            let used = total.saturating_sub(free);
            self.gfx.text(&name, Font::Strong, Rect::new(x, y + top, width * 0.5, 22.0), t.fore, Align::Left);
            let text = format!("{} used of {}, {} free", fmt::size(used), fmt::size(total), fmt::size(free));
            self.gfx.text(&text, Font::Body, Rect::new(x + bar * 0.4, y + top, bar * 0.6, 22.0), t.soft, Align::Right);
            let (on, off) = if self.light { (INK, 0xCBD2C7) } else { (LIME, OFF) };
            let (down, lines) = if small { (27.0, 1) } else { (40.0, 3) };
            self.squares(Rect::new(x, y + down, bar, 9.0 * lines as f32), lines, used as f64 / total as f64, on, off);
            self.hit(r, Action::Scan(root));
            y += pitch;
        }
        y += 8.0;
        let label = "Choose a folder";
        let hidden = self.drives.len() - shown;
        let hint = if hidden > 0 { format!("or drop one here. It also opens {}.", fmt::plural(hidden as u64, "more drive", "more drives")) } else { "or drop one here".into() };
        let r = Rect::new(x, y, self.button_width(label) + 16.0, 44.0);
        self.button(r, label, Look::Lime, false, Action::PickFolder);
        self.gfx.text(&hint, Font::Body, Rect::new(r.right() + 16.0, y, width - r.w - 16.0, 44.0), t.soft, Align::Left);
        let version = concat!("Swarf ", env!("CARGO_PKG_VERSION"), ", free and open source, by Tinylathe");
        self.gfx.text(version, Font::Small, Rect::new(x, h - 40.0, width, 20.0), t.soft, Align::Left);
    }

    // ---------------------------------------------------------------- map

    fn draw_map_screen(&mut self, w: f32, h: f32) {
        let side = (w * 0.3).clamp(292.0, 372.0);
        self.draw_top(w);
        self.draw_map(Rect::new(PAD, TOP, w - side - 2.0 * PAD, h - TOP - BOTTOM));
        self.draw_side(Rect::new(w - side, TOP, side, h - TOP - BOTTOM));
        self.draw_bottom(Rect::new(0.0, h - BOTTOM, w, BOTTOM));
    }

    fn draw_top(&mut self, w: f32) {
        let t = self.theme();
        let home = Rect::new(PAD - 4.0, 10.0, 36.0, 36.0);
        if self.over(home) {
            self.gfx.round(home.grow(2.0), 6.0, t.over);
        }
        self.draw_sign(PAD - 2.0, 12.0, 32.0);
        self.hit(home, Action::Home);

        // Buttons, from the right.
        let mut right = w - PAD;
        let y = 11.0;
        if self.scanning() {
            let r = Rect::new(right - self.button_width("Stop"), y, self.button_width("Stop"), 34.0);
            self.button(r, "Stop", Look::Line, false, Action::Stop);
            right = r.x - 14.0;
            let files = self.read(|t| t.node(ROOT).files);
            let text = format!("Reading… {}", fmt::plural(files.into(), "file", "files"));
            let tw = self.gfx.width(&text, Font::Body);
            self.gfx.text(&text, Font::Body, Rect::new(right - tw - 2.0, y, tw + 2.0, 34.0), t.soft, Align::Right);
            right -= tw + 16.0;
        } else {
            for (label, action, on) in [
                ("Scan again", Action::Rescan, false),
                ("Colour by age", Action::Age, matches!(self.paint, Paint::Age(_))),
            ] {
                let bw = self.button_width(label);
                self.button(Rect::new(right - bw, y, bw, 34.0), label, if on { Look::Line } else { Look::Quiet }, on, action);
                right -= bw + 6.0;
            }
            right -= 10.0;
        }

        // Where we are. The last parts matter most, so the first ones go when space runs out.
        let mut trail = Vec::new();
        let mut at = self.folder;
        self.read(|t| {
            loop {
                trail.push((at, if at == ROOT { t.root_path().display().to_string() } else { t.name(at) }));
                if at == ROOT {
                    break;
                }
                at = t.node(at).parent;
            }
        });
        let start = home.right() + 12.0;
        let mut room = right - start;
        let mut shown = Vec::new();
        for (i, (id, name)) in trail.iter().enumerate() {
            let need = self.gfx.width(name, Font::Strong).min(220.0) + 20.0;
            if i > 0 && need + 30.0 > room {
                shown.push((*id, "…".to_string(), 28.0));
                break;
            }
            let need = need.min(room);
            shown.push((*id, name.clone(), need));
            room -= need + 12.0;
        }
        let mut x = start;
        for (i, (id, name, width)) in shown.into_iter().rev().enumerate() {
            if i > 0 {
                self.gfx.text("›", Font::Body, Rect::new(x, y, 12.0, 34.0), t.soft, Align::Center);
                x += 12.0;
            }
            let r = Rect::new(x, y, width, 34.0);
            let here = id == self.folder;
            if !here {
                if self.over(r) {
                    self.gfx.round(r, 3.0, t.over);
                }
                self.hit(r, Action::Open(id));
            }
            self.gfx.text(&name, Font::Strong, r, if here { t.fore } else { t.soft }, Align::Center);
            x += width;
        }
    }

    fn draw_map(&mut self, area: Rect) {
        let cell = self.cell();
        // Whole pixels, so every square is equally sharp.
        let px = |v: f32| (v * self.scale).round();
        let (cols, rows) = ((px(area.w) as usize / cell).min(1000) as u16, (px(area.h) as usize / cell).min(1000) as u16);
        let (w, h) = (cols as usize * cell, rows as usize * cell);
        self.map_at = Rect::new(px(area.x) / self.scale, px(area.y) / self.scale, w as f32 / self.scale, h as f32 / self.scale);
        if self.map_old || !self.gfx.has_bitmap() {
            if let Some(tree) = self.tree() {
                let tree = tree.read().unwrap();
                self.map = Map::build(&tree, self.folder, cols, rows);
                let mut pixels = Vec::new();
                self.map.draw(&tree, self.paint, cell, &mut pixels);
                self.gfx.set_bitmap(&pixels, w as u32, h as u32);
            }
            self.map_old = false;
        }
        self.gfx.fill(self.map_at, INK);
        self.gfx.draw_bitmap(self.map_at);
        if self.map.used == 0 && !self.scanning() {
            let empty = if self.read(|t| t.node(self.folder).flags & swarf::tree::DENIED != 0) {
                "Windows does not let Swarf look in here."
            } else {
                "Nothing here takes any space."
            };
            self.gfx.text(empty, Font::Title, self.map_at, CHALK, Align::Center);
            return;
        }
        self.draw_labels();
        if self.hover != self.select {
            self.mark(self.hover, 1.5, PAPER);
        }
        self.mark(self.select, 2.5, PAPER);
    }

    fn cells(&self, x: u16, y: u16, w: u16, h: u16) -> Rect {
        let c = self.cell() as f32 / self.scale;
        Rect::new(self.map_at.x + f32::from(x) * c, self.map_at.y + f32::from(y) * c, f32::from(w) * c, f32::from(h) * c)
    }

    fn draw_labels(&self) {
        let Some(scan) = &self.scan else { return };
        let tree = scan.tree.read().unwrap();
        for head in &self.map.heads {
            let r = self.cells(head.x, head.y, head.w, 2);
            let mut name = tree.name(head.node);
            if head.last != head.node {
                let mut at = head.last;
                let mut inner = Vec::new();
                while at != head.node {
                    inner.push(tree.name(at));
                    at = tree.node(at).parent;
                }
                for part in inner.iter().rev() {
                    name = format!("{name} › {part}");
                }
            }
            let size = fmt::size(tree.node(head.node).size);
            let sw = self.gfx.width(&size, Font::Small);
            let font = if head.depth == 1 { Font::SmallStrong } else { Font::Small };
            let room = r.w - 8.0;
            let with_size = room > sw + 60.0;
            let ink = if head.depth == 1 { PAPER } else { CHALK };
            self.gfx.text(&name, font, Rect::new(r.x + 2.0, r.y, if with_size { room - sw - 8.0 } else { room }, r.h), ink, Align::Left);
            if with_size {
                self.gfx.text(&size, Font::Small, Rect::new(r.right() - sw - 6.0, r.y, sw + 4.0, r.h), CHALK, Align::Right);
            }
        }
        // Names on the largest files, on a plain strip in the colour of the block.
        for tile in self.map.tiles.iter().filter(|t| t.w >= 11 && t.h >= 4) {
            let r = self.cells(tile.x, tile.y, tile.w, tile.h);
            let name = match (tile.rest, tile.node == self.folder) {
                (true, true) => "Many small files".to_string(),
                (true, false) => format!("Small files in {}", tree.name(tile.node)),
                _ => tree.name(tile.node),
            };
            let colour = self.map.color(&tree, tile, self.paint);
            let cell = self.cell() as f32 / self.scale;
            let cols = ((self.gfx.width(&name, Font::Small) + 8.0) / cell).ceil().min(f32::from(tile.w));
            let strip = Rect::new(r.x, r.y, cols * cell - 1.0 / self.scale, 2.0 * cell - 1.0 / self.scale);
            let (ink, back) = ink_on(colour);
            self.gfx.fill(strip, back);
            self.gfx.text(&name, Font::Small, Rect::new(strip.x + 3.0, strip.y, strip.w - 4.0, strip.h), ink, Align::Left);
        }
    }

    /// The part of the map that shows `id`, or the block it is hidden in.
    fn place_of(&self, id: Id) -> Option<Rect> {
        self.read(|t| {
            let mut at = id;
            loop {
                if let Some(h) = self.map.heads.iter().find(|h| h.node == at || h.last == at) {
                    return Some(self.cells(h.x, h.y, h.w, h.h));
                }
                if let Some(b) = self.map.tiles.iter().find(|b| b.node == at) {
                    return Some(self.cells(b.x, b.y, b.w, b.h));
                }
                if at == self.folder || at == ROOT {
                    return None;
                }
                at = t.node(at).parent;
            }
        })
    }

    /// The next block or folder name in this direction, for the arrow keys.
    pub fn neighbour(&self, (dx, dy): (f32, f32)) -> Option<Id> {
        let names = self.map.heads.iter().map(|h| (h.node, self.cells(h.x, h.y, h.w, 2)));
        let blocks = self.map.tiles.iter().filter(|t| !t.rest).map(|t| (t.node, self.cells(t.x, t.y, t.w, t.h)));
        let all: Vec<_> = names.chain(blocks).collect();
        let Some(now) = self.select.and_then(|id| self.place_of(id).map(|r| (id, r))) else {
            return all.first().map(|a| a.0);
        };
        // From a folder, the way down starts at its name and not below its last file.
        let from = all.iter().find(|a| a.0 == now.0).map_or(now.1, |a| a.1);
        let away = |a0: f32, a1: f32, b0: f32, b1: f32| (b0 - a1).max(a0 - b1).max(0.0);
        all.iter()
            .filter(|(id, r)| {
                *id != now.0
                    && match (dx, dy) {
                        (d, _) if d > 0.0 => r.x >= from.right() - 1.0,
                        (d, _) if d < 0.0 => r.right() <= from.x + 1.0,
                        (_, d) if d > 0.0 => r.y >= from.bottom() - 1.0,
                        _ => r.bottom() <= from.y + 1.0,
                    }
            })
            .min_by(|a, b| {
                let far = |r: &Rect| {
                    let (h, v) = (away(from.x, from.right(), r.x, r.right()), away(from.y, from.bottom(), r.y, r.bottom()));
                    let edge = (r.x - from.x).abs().min(40.0) * dy.abs() + (r.y - from.y).abs().min(40.0) * dx.abs();
                    (h + v) + 3.0 * (h * dy.abs() + v * dx.abs()) + edge * 0.1
                };
                far(&a.1).total_cmp(&far(&b.1))
            })
            .map(|a| a.0)
    }

    fn mark(&self, id: Option<Id>, thick: f32, colour: u32) {
        if let Some(r) = id.and_then(|id| self.place_of(id)) {
            // On the seam around the block, so that its name stays readable.
            self.gfx.outline(r.grow(thick - 0.5), 1.0, thick + 1.5, INK);
            self.gfx.outline(r.grow(thick - 1.0), 1.0, thick, colour);
        }
    }

    // ---------------------------------------------------------------- side

    fn draw_side(&mut self, r: Rect) {
        let t = self.theme();
        let (x, w) = (r.x + 4.0, r.w - PAD - 4.0);
        let folder = self.folder;
        let (name, size, files) = self.read(|t| {
            let n = t.node(folder);
            (if folder == ROOT { t.root_path().display().to_string() } else { t.name(folder) }, n.size, n.files)
        });
        self.gfx.text(&fmt::size(size), Font::Title, Rect::new(x, r.y - 4.0, w, 36.0), t.fore, Align::Left);
        let below = format!("{} in {name}", fmt::plural(files.into(), "file", "files"));
        self.gfx.text(&below, Font::Body, Rect::new(x, r.y + 30.0, w, 22.0), t.soft, Align::Left);

        let mut tx = x;
        let y = r.y + 62.0;
        let first = if matches!(self.paint, Paint::Age(_)) { "Age" } else { "Types" };
        for (label, tab) in [(first, Tab::Kinds), ("Largest", Tab::Largest), ("Copies", Tab::Copies)] {
            let tw = self.gfx.width(label, Font::Strong) + 20.0;
            let tr = Rect::new(tx, y, tw, 32.0);
            let on = self.tab == tab;
            if !on && self.over(tr) {
                self.gfx.round(tr, 3.0, t.over);
            }
            self.gfx.text(label, Font::Strong, tr, if on { t.fore } else { t.soft }, Align::Center);
            if on {
                self.gfx.fill(Rect::new(tx + 10.0, y + 29.0, tw - 20.0, 3.0), if self.light { INK } else { LIME });
            }
            self.hit(tr, Action::Show(tab));
            tx += tw;
        }
        self.gfx.fill(Rect::new(x, y + 32.0, w, 1.0), t.line);
        let mut view = Rect::new(x, y + 41.0, w, r.bottom() - y - 45.0);
        if self.tab == Tab::Copies {
            view = self.draw_copies_head(view);
        }
        let max = (self.list.0 - view.h).max(0.0);
        let i = self.tab as usize;
        self.scroll[i] = self.scroll[i].clamp(0.0, max);
        let inner = Rect { w: whole(view.w - 12.0, 9.0), ..view };
        let first_hit = self.hits.len();
        self.gfx.clip(view);
        let top = view.y - self.scroll[i];
        let end = match self.tab {
            Tab::Kinds => self.draw_kinds(inner, top),
            Tab::Largest => self.draw_largest(inner, top),
            Tab::Copies => self.draw_copies(inner, top),
        };
        self.gfx.unclip();
        // Only what can be seen can be clicked.
        for hit in &mut self.hits[first_hit..] {
            let (a, b) = (hit.rect.y.max(view.y), hit.rect.bottom().min(view.bottom()));
            hit.rect.y = a;
            hit.rect.h = (b - a).max(0.0);
        }
        self.list = (end - top, view);
        if self.list.0 > view.h + 1.0 {
            let bar = thumb(self.list.0, view, self.scroll[i]);
            self.gfx.round(bar, 3.0, if self.over(bar.grow(4.0)) || self.drag.is_some() { t.soft } else { t.edge });
        }
    }

    fn total_row(&mut self, r: Rect, y: f32, colour: u32, name: &str, size: u64, all: u64, on: Option<bool>) {
        let t = self.theme();
        let row = Rect::new(r.x - 4.0, y, r.w + 8.0, ROW - 2.0);
        if on == Some(true) || on.is_some() && self.over(row) && self.over(self.list.1) {
            self.gfx.round(row, 3.0, if on == Some(true) { t.over } else { t.side });
        }
        let quiet = size == 0;
        let sw = 76.0;
        self.gfx.text(name, Font::Body, Rect::new(r.x, y + 3.0, r.w - sw, 22.0), if quiet { t.soft } else { t.fore }, Align::Left);
        self.gfx.text(&fmt::size(size), Font::Strong, Rect::new(r.right() - sw, y + 3.0, sw, 22.0), if quiet { t.soft } else { t.fore }, Align::Right);
        let off = if self.light { 0xD0D7CB } else { OFF };
        self.squares(Rect::new(r.x, y + 28.0, r.w, 9.0), 1, if all > 0 { size as f64 / all as f64 } else { 0.0 }, colour, off);
    }

    fn draw_kinds(&mut self, r: Rect, mut y: f32) -> f32 {
        let t = self.theme();
        let Some(summary) = self.summary.take() else {
            self.gfx.paragraph("The totals appear when everything is read. You can already open folders in the map.", Font::Body, Rect::new(r.x, y + 6.0, r.w, 60.0), t.soft);
            return y + 60.0;
        };
        let all: u64 = summary.kinds.iter().map(|k| k.size).sum();
        if matches!(self.paint, Paint::Age(_)) {
            for (i, age) in summary.ages.iter().enumerate() {
                self.total_row(r, y, AGES[i].1, AGES[i].2, age.size, all, None);
                y += ROW;
            }
        } else {
            let mut kinds: Vec<_> = KINDS.iter().map(|&k| (k, summary.kinds[k as usize].clone())).collect();
            kinds.sort_by_key(|k| (k.0 == Kind::Other, std::cmp::Reverse(k.1.size)));
            for (kind, total) in kinds {
                self.total_row(r, y, COLORS[kind as usize], kind.name(), total.size, all, Some(self.paint == Paint::Only(kind)));
                self.hit(Rect::new(r.x - 4.0, y, r.w + 8.0, ROW - 2.0), Action::Light(kind));
                y += ROW;
            }
        }
        if let (Some(used), true) = (self.in_use, self.folder == ROOT) {
            let found = self.read(|t| t.node(ROOT).size);
            if used > found + (used / 50).max(1 << 30) {
                let text = format!("{} more is in use where Swarf can’t look, such as restore points and other people’s files.", fmt::size(used - found));
                y += self.gfx.paragraph(&text, Font::Small, Rect::new(r.x, y + 4.0, r.w, 60.0), t.soft) + 14.0;
            }
        }
        if !matches!(self.paint, Paint::Age(_)) {
            let lit = match self.paint {
                Paint::Only(kind) => Some(kind),
                Paint::OnlyExt(ext) => Some(self.read(|t| Some(t.ext(ext).1)).unwrap_or(Kind::Other)),
                _ => None,
            };
            y += 8.0;
            let title = lit.map_or("By extension".to_string(), |k| format!("{}, by extension", k.name()));
            self.gfx.text(&title, Font::Strong, Rect::new(r.x, y, r.w, 26.0), t.fore, Align::Left);
            y += 28.0;
            let exts = self.read(|t| {
                summary.exts.iter().map(|&(e, size, files)| (e, t.ext(e).0.to_string(), t.ext(e).1, size, files))
                    .filter(|e| lit.is_none_or(|k| e.2 == k)).take(60).collect::<Vec<_>>()
            });
            for (ext, name, kind, size, files) in exts {
                let row = Rect::new(r.x - 4.0, y, r.w + 8.0, 28.0);
                let on = self.paint == Paint::OnlyExt(ext);
                if on || self.over(row) && self.over(self.list.1) {
                    self.gfx.round(row, 3.0, if on { t.over } else { t.side });
                }
                self.gfx.fill(Rect::new(r.x, y + 9.0, 10.0, 10.0), COLORS[kind as usize]);
                let name = if name.is_empty() { "no extension".into() } else { format!(".{name}") };
                self.gfx.text(&name, Font::Body, Rect::new(r.x + 20.0, y, r.w - 190.0, 28.0), t.fore, Align::Left);
                self.gfx.text(&fmt::plural(files, "file", "files"), Font::Small, Rect::new(r.right() - 170.0, y, 90.0, 28.0), t.soft, Align::Right);
                self.gfx.text(&fmt::size(size), Font::Body, Rect::new(r.right() - 76.0, y, 76.0, 28.0), t.fore, Align::Right);
                self.hit(row, Action::LightExt(ext));
                y += 28.0;
            }
        }
        self.summary = Some(summary);
        y + 8.0
    }

    /// A file with the folder it is in. `mark` is the colour of its square, or a tick box.
    fn file_row(&mut self, r: Rect, y: f32, id: Id, action: Action, tick: Option<bool>, right: &str) {
        let t = self.theme();
        let row = Rect::new(r.x - 4.0, y, r.w + 8.0, ROW - 2.0);
        if row.bottom() < self.list.1.y || row.y > self.list.1.bottom() {
            // Out of sight: it still counts for the Tab key and the height.
            self.hit(row, action);
            return;
        }
        let on = self.select == Some(id);
        if on || self.over(row) && self.over(self.list.1) {
            self.gfx.round(row, 3.0, if on { t.over } else { t.side });
        }
        let folder = self.folder;
        let (name, place, kind) = self.read(|t| {
            let up = t.node(id).parent;
            let place = if up == folder { "in this folder".to_string() } else {
                let (all, base) = (t.path(up), t.path(folder));
                all.strip_prefix(&base).map_or(all.display().to_string(), |p| p.display().to_string())
            };
            (t.name(id), place, t.kind(id) as usize)
        });
        match tick {
            None => self.gfx.fill(Rect::new(r.x, y + 9.0, 10.0, 10.0), COLORS[kind]),
            Some(on) => {
                let b = Rect::new(r.x, y + 13.0, 18.0, 18.0);
                if on {
                    self.gfx.round(b, 3.0, LIME);
                    // A tick made of squares, like every sign of Tinylathe.
                    for (i, k) in [(2, 8), (4, 10), (6, 12), (8, 10), (10, 8), (12, 6)] {
                        self.gfx.fill(Rect::new(b.x + i as f32 + 1.0, b.y + k as f32 - 1.0, 3.0, 3.0), INK);
                    }
                } else {
                    self.gfx.outline(b, 3.0, 1.5, t.edge);
                }
            }
        }
        let x = r.x + if tick.is_some() { 28.0 } else { 20.0 };
        let rw = if right.is_empty() { 0.0 } else { 78.0 };
        self.gfx.text(&name, Font::Body, Rect::new(x, y + 2.0, r.right() - x - rw, 22.0), t.fore, Align::Left);
        let place = fmt::middle(&place, |s| self.gfx.width(s, Font::Small) <= r.right() - x);
        self.gfx.text(&place, Font::Small, Rect::new(x, y + 22.0, r.right() - x, 18.0), t.soft, Align::Left);
        self.gfx.text(right, Font::Strong, Rect::new(r.right() - rw, y + 2.0, rw, 22.0), t.fore, Align::Right);
        self.hit(row, action);
    }

    fn draw_largest(&mut self, r: Rect, mut y: f32) -> f32 {
        let t = self.theme();
        let list = self.summary.as_ref().map(|s| s.largest.clone());
        let text = match &list {
            None => "The list appears when everything is read.",
            Some(l) if l.is_empty() => "There are no files here.",
            _ => "",
        };
        if !text.is_empty() {
            self.gfx.paragraph(text, Font::Body, Rect::new(r.x, y + 6.0, r.w, 60.0), t.soft);
            return y + 40.0;
        }
        for id in list.unwrap_or_default() {
            let size = self.read(|t| fmt::size(t.node(id).size));
            self.file_row(r, y, id, Action::Select(id), None, &size);
            y += ROW;
        }
        y
    }

    /// The part of the copies list that does not scroll. Returns the space that is left.
    fn draw_copies_head(&mut self, v: Rect) -> Rect {
        let t = self.theme();
        let mut y = v.y + 2.0;
        let bar = |y: f32| Rect::new(v.x, y, v.w, v.bottom() - y);
        match &self.copies {
            Copies::Idle => {
                let text = "Find files with the same contents, from 1 MB, in this folder. Folders that belong to Windows and to apps are left out, because apps need their copies.";
                y += self.gfx.paragraph(text, Font::Body, Rect::new(v.x, y, v.w, 90.0), t.soft) + 14.0;
                if self.scanning() {
                    return bar(y);
                }
                self.button(Rect::new(v.x, y, self.button_width("Find copies") + 8.0, 40.0), "Find copies", Look::Lime, false, Action::FindCopies);
                bar(y + 48.0)
            }
            Copies::Running(progress, _) => {
                let (done, total) = (progress.done.load(Relaxed), progress.total.load(Relaxed));
                let text = if total == 0 { "Looking for files of the same length…".into() } else { format!("Comparing… {} of {}", fmt::size(done), fmt::size(total)) };
                self.gfx.text(&text, Font::Body, Rect::new(v.x, y, v.w, 24.0), t.fore, Align::Left);
                let part = if total > 0 { done as f64 / total as f64 } else { 0.0 };
                let on = if self.light { INK } else { LIME };
                self.squares(Rect::new(v.x, y + 32.0, v.w, 27.0), 3, part, on, if self.light { 0xD0D7CB } else { OFF });
                self.button(Rect::new(v.x, y + 74.0, self.button_width("Stop"), 36.0), "Stop", Look::Line, false, Action::StopCopies);
                bar(y + 120.0)
            }
            Copies::Done(groups) if groups.is_empty() => {
                y += self.gfx.paragraph("No copies found. Every file from 1 MB is different.", Font::Body, Rect::new(v.x, y, v.w, 60.0), t.fore) + 14.0;
                self.button(Rect::new(v.x, y, self.button_width("Look again"), 36.0), "Look again", Look::Line, false, Action::FindCopies);
                bar(y + 44.0)
            }
            Copies::Done(groups) => {
                let extra: u64 = groups.iter().map(Group::extra).sum();
                let picked: u64 = groups.iter().map(|g| g.len * g.files.iter().filter(|f| self.ticked.contains(f)).count() as u64).sum();
                let n = self.ticked.len() as u64;
                self.gfx.text(&format!("{} in extra copies", fmt::size(extra)), Font::Strong, Rect::new(v.x, y, v.w, 24.0), t.fore, Align::Left);
                y += 30.0;
                let label = if n == 0 { "Tick all but the oldest" } else { "Untick all" };
                self.button(Rect::new(v.x, y, self.button_width(label), 34.0), label, Look::Line, false, Action::TickExtras);
                y += 44.0;
                if n > 0 {
                    let label = format!("Move {} ({}) to the bin…", fmt::plural(n, "copy", "copies"), fmt::size(picked));
                    self.button(Rect::new(v.x, v.bottom() - 42.0, v.w, 40.0), &label, Look::Lime, false, Action::DeleteTicked);
                }
                Rect::new(v.x, y, v.w, v.bottom() - y - if n > 0 { 52.0 } else { 0.0 })
            }
        }
    }

    fn draw_copies(&mut self, r: Rect, mut y: f32) -> f32 {
        let t = self.theme();
        if !matches!(self.copies, Copies::Done(_)) {
            return y;
        }
        let Copies::Done(groups) = std::mem::replace(&mut self.copies, Copies::Idle) else { return y };
        // Drawing thousands of rows is quick, but there is no reason to list more than anyone reads.
        for g in groups.iter().take(LISTED) {
            let text = format!("{} copies, {} each", g.files.len(), fmt::size(g.len));
            self.gfx.text(&text, Font::SmallStrong, Rect::new(r.x, y, r.w, 24.0), t.soft, Align::Left);
            y += 24.0;
            for &id in &g.files {
                let on = self.ticked.contains(&id);
                self.file_row(r, y, id, Action::Tick(id), Some(on), "");
                y += ROW;
            }
            y += 10.0;
        }
        if groups.len() > LISTED {
            let text = format!("These are the {} largest groups. Look again after deleting to see the next ones.", fmt::count(LISTED as u64));
            y += self.gfx.paragraph(&text, Font::Small, Rect::new(r.x, y, r.w, 40.0), t.soft) + 10.0;
        }
        self.copies = Copies::Done(groups);
        y
    }

    // ---------------------------------------------------------------- bottom

    fn draw_bottom(&mut self, r: Rect) {
        let t = self.theme();
        let mut right = r.right() - PAD;
        if let Some(id) = self.select {
            let refused = !self.scanning() && self.read(|t| self.guard.refuses_node(t, id).is_some());
            if !refused {
                let label = "Move to the Recycle Bin…";
                let bw = self.button_width(label);
                self.button(Rect::new(right - bw, r.y + 12.0, bw, 36.0), label, Look::Line, false, Action::Delete);
                right -= bw + 8.0;
            }
            let bw = self.button_width("Show in Explorer");
            self.button(Rect::new(right - bw, r.y + 12.0, bw, 36.0), "Show in Explorer", Look::Line, false, Action::Reveal);
            right -= bw + 16.0;
        }
        let area = Rect::new(PAD, r.y + 10.0, right - PAD, 20.0);
        let below = Rect { y: r.y + 30.0, ..area };
        match self.hover.or(self.select) {
            Some(id) => {
                let (what, path) = self.about(id);
                self.gfx.text(&what, Font::Strong, area, t.fore, Align::Left);
                let why = self.read(|tr| (self.select == Some(id) && self.hover.is_none_or(|h| h == id)).then(|| self.guard.refuses_node(tr, id)).flatten());
                let path = why.map_or(path.clone(), |w| format!("{path}   {w}"));
                self.gfx.text(&path, Font::Small, below, t.soft, Align::Left);
            }
            None => {
                let size = self.map.bytes_per_square();
                if size > 0 {
                    self.gfx.text(&format!("One square is about {}", fmt::size(size)), Font::Strong, area, t.fore, Align::Left);
                }
                let (denied, partial) = (self.read(|t| t.denied), self.scan.as_ref().is_some_and(Scan::is_partial));
                let text = match () {
                    _ if partial => "You stopped the scan, so some files are missing here.".to_string(),
                    _ if denied > 0 && !self.scanning() => format!("Windows kept {} closed. Double-click a folder to open it, scroll out to go back.", fmt::plural(denied.into(), "folder", "folders")),
                    _ => "Double-click a folder to open it, scroll out to go back.".to_string(),
                };
                self.gfx.text(&text, Font::Small, below, t.soft, Align::Left);
            }
        }
    }

    fn draw_toast(&mut self, w: f32, h: f32) {
        let Some((text, bin)) = self.toast.as_ref().map(|t| (t.text.clone(), t.bin)) else { return };
        let label = "Open the bin";
        let bw = if bin { self.button_width(label) } else { 0.0 };
        let width = (self.gfx.width(&text, Font::Body) + bw + 40.0).min(w - 40.0);
        let r = Rect::new((w - width) / 2.0, h - BOTTOM - 62.0, width, 48.0);
        let (back, ink) = if self.light { (INK, PAPER) } else { (PAPER, INK) };
        self.gfx.round(r, 4.0, back);
        self.gfx.text(&text, Font::Body, Rect::new(r.x + 18.0, r.y, width - bw - 34.0, r.h), ink, Align::Left);
        if bin {
            self.button(Rect::new(r.right() - bw - 7.0, r.y + 7.0, bw, 34.0), label, Look::Lime, false, Action::OpenBin);
        }
    }

    fn draw_dialog(&mut self, w: f32, h: f32) {
        let t = self.theme();
        let (title, lines, note, buttons): (String, Vec<(String, String)>, String, &[(&str, Look, Action)]) = match &self.dialog {
            None => return,
            Some(Dialog::Ask { title, lines, note, .. }) => (title.clone(), lines.clone(), note.clone(),
                &[("Move to the Recycle Bin", Look::Lime, Action::Yes), ("Keep", Look::Line, Action::No)]),
            Some(Dialog::Busy(..)) => ("Moving to the Recycle Bin…".into(), vec![], "Windows is moving the files. Large folders take a while.".into(), &[]),
            Some(Dialog::Report { title, lines }) => (title.clone(), lines.clone(), String::new(), &[("OK", Look::Lime, Action::No)]),
        };
        // Nothing behind a question can be clicked.
        self.hits.clear();
        self.gfx.veil(Rect::new(0.0, 0.0, w, h), if self.light { 0x3A4445 } else { 0x000000 }, 0.6);
        const SHOWN: usize = 6;
        let width = (w - 80.0).min(580.0);
        let inner = width - 56.0;
        let title_h = self.gfx.paragraph_height(&title, Font::Title, inner);
        let note_h = if note.is_empty() { 0.0 } else { self.gfx.paragraph_height(&note, Font::Body, inner) + 14.0 };
        let more = lines.len().saturating_sub(SHOWN);
        let report = matches!(self.dialog, Some(Dialog::Report { .. }));
        let row = if report { 44.0 } else { 26.0 };
        self.first = self.first.min(more);
        let first = self.first;
        let list_h = lines.len().min(SHOWN) as f32 * row + if more > 0 { 26.0 } else { 0.0 };
        let list_gap = if list_h > 0.0 { 14.0 } else { 0.0 };
        let height = 26.0 + title_h + list_gap + list_h + note_h + if buttons.is_empty() { 26.0 } else { 26.0 + 42.0 + 24.0 };
        let r = Rect::new((w - width) / 2.0, ((h - height) / 2.2).max(10.0), width, height);
        self.gfx.round(r, 5.0, if self.light { PAPER } else { t.side });
        self.gfx.outline(r, 5.0, 1.0, t.line);
        let x = r.x + 28.0;
        let mut y = r.y + 26.0;
        self.gfx.paragraph(&title, Font::Title, Rect::new(x, y, inner, title_h), t.fore);
        y += title_h + list_gap;
        for (left, right) in lines.iter().skip(first).take(SHOWN) {
            let (font, room) = if report { (Font::Strong, inner) } else { (Font::Body, inner - 86.0) };
            let left = &fmt::middle(left, |s| self.gfx.width(s, font) <= room);
            if report {
                self.gfx.text(left, Font::Strong, Rect::new(x, y, inner, 22.0), t.fore, Align::Left);
                self.gfx.text(right, Font::Small, Rect::new(x, y + 20.0, inner, 20.0), t.soft, Align::Left);
            } else {
                self.gfx.text(left, Font::Body, Rect::new(x, y, inner - 86.0, row), t.soft, Align::Left);
                self.gfx.text(right, Font::Strong, Rect::new(x + inner - 80.0, y, 80.0, row), t.fore, Align::Right);
            }
            y += row;
        }
        if more > 0 {
            let text = format!("{} to {} of {}. Scroll to see the rest.", fmt::count(first as u64 + 1), fmt::count((first + SHOWN) as u64), fmt::count(lines.len() as u64));
            self.gfx.text(&text, Font::Small, Rect::new(x, y + 2.0, inner, 24.0), t.soft, Align::Left);
            y += 26.0;
        }
        if note_h > 0.0 {
            self.gfx.paragraph(&note, Font::Body, Rect::new(x, y + 14.0, inner, note_h), t.soft);
            y += note_h;
        }
        y += 26.0;
        let mut right = r.right() - 28.0;
        for (label, look, action) in buttons {
            let bw = self.button_width(label) + 10.0;
            self.button(Rect::new(right - bw, y, bw, 42.0), label, *look, false, action.clone());
            right -= bw + 10.0;
        }
    }
}

/// The widest bar that fits and ends with a whole square.
fn whole(width: f32, pitch: f32) -> f32 {
    (width / pitch).floor() * pitch
}

/// Text that reads well on this colour, and what goes behind it. Some middle tones are too close
/// to both black and white, so those names get a darker strip of the same colour.
fn ink_on(colour: u32) -> (u32, u32) {
    let channel = |shift: u32| f64::from(colour >> shift & 255);
    let light = |part: f64| {
        let linear = |c: f64| {
            let v = c * part / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * linear(channel(16)) + 0.7152 * linear(channel(8)) + 0.0722 * linear(channel(0))
    };
    // The limits are 4.5 to 1 against INK and against PAPER.
    if light(1.0) >= 0.2123 {
        return (INK, colour);
    }
    let part = (0..10).map(|i| 1.0 - f64::from(i) * 0.05).find(|&p| light(p) <= 0.166).unwrap_or(0.5);
    let dark = |shift: u32| ((channel(shift) * part) as u32) << shift;
    (PAPER, dark(16) | dark(8) | dark(0))
}
