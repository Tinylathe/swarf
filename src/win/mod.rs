//! The window: what it shows, and what happens on a click or a key.

mod gfx;
mod shell;
mod view;

use gfx::{Gfx, Rect};
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};
use swarf::dupes::{self, Group};
use swarf::fmt;
use swarf::guard::{self, Guard};
use swarf::kinds::Kind;
use swarf::map::{Map, Paint};
use swarf::recycle::{Outcome, Seen, Wish, recycle};
use swarf::scan::{self, Scan};
use swarf::tree::{Id, LINK, ROOT, Summary, Tree};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, PCWSTR, w};

/// Copies smaller than this are not worth anyone's time.
const MIN_COPY: u64 = 1024 * 1024;
/// Groups of copies in the list. Only these can be ticked, so nothing goes that was never shown.
const LISTED: usize = 500;
const TICK: usize = 1;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Tab {
    Kinds,
    Largest,
    Copies,
}

#[derive(Clone, PartialEq, Debug)]
enum Action {
    Home,
    Scan(PathBuf),
    PickFolder,
    Open(Id),
    Stop,
    Rescan,
    Age,
    Show(Tab),
    Light(Kind),
    LightExt(u16),
    Select(Id),
    FindCopies,
    StopCopies,
    Tick(Id),
    TickExtras,
    DeleteTicked,
    Reveal,
    Delete,
    OpenBin,
    Yes,
    No,
}

/// What must run outside the window's own code, because it shows a menu or window of Windows.
enum Later {
    PickFolder,
    Menu(Id, POINT),
    Close,
}

enum Reply {
    Default,
    Done,
    Later(Later),
}

struct Hit {
    rect: Rect,
    action: Action,
}

enum Dialog {
    Ask { title: String, lines: Vec<(String, String)>, note: String, wishes: Vec<(Id, Wish)> },
    Busy(Receiver<Vec<Outcome>>, Vec<Id>),
    Report { title: String, lines: Vec<(String, String)> },
}

enum Copies {
    Idle,
    Running(Arc<dupes::Progress>, JoinHandle<Vec<Group>>),
    Done(Vec<Group>),
}

struct Toast {
    text: String,
    until: Instant,
    bin: bool,
}

struct App {
    window: HWND,
    gfx: Gfx,
    scale: f32,
    size: (u32, u32),
    light: bool,
    today: u16,
    guard: Arc<Guard>,

    drives: Vec<shell::Drive>,
    scan: Option<Scan>,
    /// Space in use on the drive, when a whole drive was scanned.
    in_use: Option<u64>,
    folder: Id,
    map: Map,
    map_at: Rect,
    map_old: bool,
    summary: Option<Summary>,
    paint: Paint,
    select: Option<Id>,
    hover: Option<Id>,

    tab: Tab,
    scroll: [f32; 3],
    /// Height of the list and of the space it has, from the last time it was drawn.
    list: (f32, Rect),
    drag: Option<f32>,
    copies: Copies,
    ticked: HashSet<Id>,

    hits: Vec<Hit>,
    mouse: (f32, f32),
    focus: Option<Action>,
    keys: bool,
    wheel: Instant,
    dialog: Option<Dialog>,
    /// When the question appeared, and the first line of its list that shows.
    asked: Instant,
    first: usize,
    toast: Option<Toast>,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

pub fn run() {
    unsafe {
        // The manifest says the same. This covers a build without resources.
        _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let gfx = match Gfx::new() {
            Ok(gfx) => gfx,
            Err(e) => {
                let text = HSTRING::from(format!("Swarf could not start drawing: {}", e.message()));
                MessageBoxW(None, &text, w!("Swarf"), MB_ICONERROR);
                return;
            }
        };
        let instance = GetModuleHandleW(None).map(|m| HINSTANCE(m.0)).unwrap_or_default();
        let icon = |size| LoadImageW(Some(instance), PCWSTR(1 as _), IMAGE_ICON, size, size, LR_SHARED).map(|h| HICON(h.0)).unwrap_or_default();
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS | CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            hIcon: icon(GetSystemMetrics(SM_CXICON)),
            hIconSm: icon(GetSystemMetrics(SM_CXSMICON)),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: w!("Swarf"),
            ..Default::default()
        };
        RegisterClassExW(&class);
        let scale = GetDpiForSystem() as f32 / 96.0;
        let px = |v: f32| (v * scale) as i32;
        let (screen_w, screen_h) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        let (width, height) = (px(1220.0).min(screen_w * 95 / 100), px(780.0).min(screen_h * 88 / 100));
        let Ok(window) = CreateWindowExW(
            WS_EX_ACCEPTFILES,
            w!("Swarf"),
            w!("Swarf"),
            WS_OVERLAPPEDWINDOW,
            (screen_w - width) / 2,
            (screen_h - height) / 3,
            width,
            height,
            None,
            None,
            Some(instance),
            None,
        ) else {
            return;
        };
        let mut app = App::new(window, gfx);
        app.colour_title();
        if let Some(path) = std::env::args_os().nth(1) {
            app.start(&scan::from_argument(&path));
        }
        APP.set(Some(app));
        _ = ShowWindow(window, SW_SHOWDEFAULT);
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        // Dropping the app stops every thread that is still reading.
        APP.set(None);
    }
}

extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if message == WM_DESTROY {
        unsafe { PostQuitMessage(0) };
        return LRESULT(0);
    }
    // Windows can call this again from inside itself. Those calls get the default answer.
    let reply = APP.with(|app| match app.try_borrow_mut() {
        Ok(mut app) => app.as_mut().map_or(Reply::Default, |app| app.message(message, w, l)),
        Err(_) => Reply::Default,
    });
    match reply {
        Reply::Default => return unsafe { DefWindowProcW(window, message, w, l) },
        Reply::Done => {}
        Reply::Later(later) => outside(window, later),
    }
    LRESULT(0)
}

fn with_app(f: impl FnOnce(&mut App)) {
    APP.with(|app| {
        if let Ok(mut app) = app.try_borrow_mut()
            && let Some(app) = app.as_mut()
        {
            f(app);
        }
    });
}

fn outside(window: HWND, later: Later) {
    match later {
        Later::PickFolder => {
            if let Some(path) = shell::pick_folder(window) {
                with_app(|app| app.start(&path));
            }
        }
        Later::Menu(id, at) => unsafe {
            let (mut state, mut tree) = ((false, None), None);
            with_app(|app| {
                tree = app.tree();
                state = app.read(|t| (t.is_dir(id), app.guard.refuses_node(t, id)));
            });
            let Ok(menu) = CreatePopupMenu() else { return };
            if state.0 {
                _ = AppendMenuW(menu, MF_STRING, 1, w!("Open this folder here"));
            }
            _ = AppendMenuW(menu, MF_STRING, 2, w!("Show in Explorer"));
            _ = AppendMenuW(menu, MF_STRING, 3, w!("Copy path"));
            _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            let off = if state.1.is_some() { MF_GRAYED } else { MF_ENABLED };
            _ = AppendMenuW(menu, MF_STRING | off, 4, w!("Move to the Recycle Bin…"));
            let pick = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, at.x, at.y, None, window, None);
            _ = DestroyMenu(menu);
            with_app(|app| {
                // The number only means this file in the scan it came from.
                let same = matches!((&tree, app.tree()), (Some(a), Some(b)) if Arc::ptr_eq(a, &b));
                if !same || app.dialog.is_some() {
                    return;
                }
                if pick.0 != 0 {
                    app.select = Some(id);
                }
                match pick.0 {
                    1 => _ = app.act(Action::Open(id)),
                    2 => _ = app.act(Action::Reveal),
                    3 => app.copy_path(id),
                    4 => _ = app.act(Action::Delete),
                    _ => {}
                }
                app.redraw();
            });
        },
        Later::Close => unsafe { _ = DestroyWindow(window) },
    }
}

impl App {
    fn new(window: HWND, gfx: Gfx) -> App {
        let today = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| (d.as_secs() / 86_400) as u16);
        let empty = Tree::new(PathBuf::new());
        let mut app = App {
            window,
            gfx,
            scale: unsafe { GetDpiForWindow(window) } as f32 / 96.0,
            size: (0, 0),
            light: shell::prefers_light(),
            today,
            guard: Arc::new(shell::guard()),
            drives: shell::drives(),
            scan: None,
            in_use: None,
            folder: ROOT,
            map: Map::build(&empty, ROOT, 0, 0),
            map_at: Rect::default(),
            map_old: true,
            summary: None,
            paint: Paint::Kinds,
            select: None,
            hover: None,
            tab: Tab::Kinds,
            scroll: [0.0; 3],
            list: (0.0, Rect::default()),
            drag: None,
            copies: Copies::Idle,
            ticked: HashSet::new(),
            hits: Vec::new(),
            mouse: (-1.0, -1.0),
            focus: None,
            keys: false,
            wheel: Instant::now(),
            dialog: None,
            asked: Instant::now(),
            first: 0,
            toast: None,
        };
        app.measure();
        app
    }

    fn measure(&mut self) {
        let mut r = RECT::default();
        if unsafe { GetClientRect(self.window, &mut r) }.is_ok() {
            self.size = ((r.right - r.left).max(0) as u32, (r.bottom - r.top).max(0) as u32);
        }
    }

    fn redraw(&self) {
        unsafe { _ = InvalidateRect(Some(self.window), None, false) };
    }

    /// The title bar gets the colour of the window (Windows 11), or at least dark or light (Windows 10).
    fn colour_title(&self) {
        let dark = BOOL::from(!self.light);
        let c = self.theme().back;
        let colour = COLORREF((c & 255) << 16 | (c & 0xFF00) | c >> 16 & 255);
        unsafe {
            _ = DwmSetWindowAttribute(self.window, DWMWA_USE_IMMERSIVE_DARK_MODE, (&raw const dark).cast(), 4);
            _ = DwmSetWindowAttribute(self.window, DWMWA_CAPTION_COLOR, (&raw const colour).cast(), 4);
        }
    }

    fn tree(&self) -> Option<Arc<RwLock<Tree>>> {
        self.scan.as_ref().map(|s| s.tree.clone())
    }

    /// Asks the tree something. Only call it while a scan is open.
    fn read<T: Default>(&self, f: impl FnOnce(&Tree) -> T) -> T {
        self.scan.as_ref().map_or_else(T::default, |s| f(&s.tree.read().unwrap()))
    }

    fn scanning(&self) -> bool {
        self.scan.as_ref().is_some_and(|s| !s.is_done())
    }

    fn message(&mut self, message: u32, w: WPARAM, l: LPARAM) -> Reply {
        let (lx, ly) = ((l.0 & 0xFFFF) as i16, (l.0 >> 16 & 0xFFFF) as i16);
        let at = (f32::from(lx) / self.scale, f32::from(ly) / self.scale);
        match message {
            WM_PAINT => {
                let mut p = PAINTSTRUCT::default();
                unsafe { BeginPaint(self.window, &mut p) };
                self.draw();
                unsafe { _ = EndPaint(self.window, &p) };
            }
            WM_ERASEBKGND => return Reply::Done,
            WM_SIZE => {
                self.measure();
                self.map_old = true;
                self.redraw();
            }
            WM_DPICHANGED => {
                self.scale = (w.0 & 0xFFFF) as f32 / 96.0;
                self.map_old = true;
                // Safe: for this message, Windows passes a pointer to the new place of the window.
                let r = unsafe { *(l.0 as *const RECT) };
                unsafe { _ = SetWindowPos(self.window, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE) };
                self.measure();
                self.redraw();
            }
            WM_GETMINMAXINFO => {
                let px = |v: f32| (v * self.scale) as i32;
                // Safe: for this message, Windows passes a pointer to this structure.
                unsafe { (*(l.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: px(780.0), y: px(560.0) } };
            }
            WM_SETTINGCHANGE => {
                let light = shell::prefers_light();
                if light != self.light {
                    self.light = light;
                    self.colour_title();
                    self.redraw();
                }
                return Reply::Default;
            }
            WM_TIMER => self.tick(),
            WM_MOUSEMOVE => self.mouse_move(at),
            windows::Win32::UI::Controls::WM_MOUSELEAVE => {
                self.mouse = (-1.0, -1.0);
                self.hover = None;
                self.redraw();
            }
            WM_LBUTTONDOWN => {
                self.keys = false;
                return self.press(at);
            }
            WM_LBUTTONUP => {
                self.drag = None;
                unsafe { _ = ReleaseCapture() };
            }
            WM_LBUTTONDBLCLK => return self.double(at),
            WM_RBUTTONUP => {
                if self.dialog.is_none()
                    && let Some(id) = self.under(at)
                {
                    self.select = Some(id);
                    self.redraw();
                    let mut p = POINT { x: lx.into(), y: ly.into() };
                    unsafe { _ = ClientToScreen(self.window, &mut p) };
                    return Reply::Later(Later::Menu(id, p));
                }
            }
            WM_MOUSEWHEEL => {
                let turns = f32::from((w.0 >> 16) as u16 as i16) / 120.0;
                self.turn_wheel(turns);
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => return self.key(VIRTUAL_KEY(w.0 as u16), message == WM_SYSKEYDOWN),
            WM_DROPFILES => {
                let drop = HDROP(w.0 as _);
                let mut name = vec![0u16; 32_768];
                let n = unsafe { DragQueryFileW(drop, 0, Some(&mut name)) } as usize;
                unsafe { DragFinish(drop) };
                let path = PathBuf::from(String::from_utf16_lossy(&name[..n]));
                if self.dialog.is_none() {
                    self.start(if path.is_dir() { &path } else { path.parent().unwrap_or(&path) });
                }
            }
            WM_CLOSE => {
                // Closing in the middle of a move would leave it half done.
                return if matches!(self.dialog, Some(Dialog::Busy(..))) { Reply::Done } else { Reply::Later(Later::Close) };
            }
            _ => return Reply::Default,
        }
        Reply::Done
    }

    fn say(&mut self, text: impl Into<String>, bin: bool) {
        self.toast = Some(Toast { text: text.into(), until: Instant::now() + Duration::from_secs(if bin { 12 } else { 6 }), bin });
        self.wake();
        self.redraw();
    }

    fn wake(&self) {
        unsafe { SetTimer(Some(self.window), TICK, 160, None) };
    }

    /// Opens a folder or drive and starts reading it.
    fn start(&mut self, path: &Path) {
        let (root, links) = match scan::prepare(path) {
            Ok(ready) => ready,
            Err(e) => {
                let why = match e.kind() {
                    std::io::ErrorKind::PermissionDenied => "Windows does not let Swarf open it",
                    std::io::ErrorKind::NotADirectory => "it is not a folder",
                    _ => "it is not there, or the drive is not ready",
                };
                self.say(format!("Can’t scan {}: {why}.", path.display()), false);
                return;
            }
        };
        self.stop_copies();
        self.in_use = root.parent().is_none().then(|| shell::space(&root)).flatten().map(|(total, free)| total.saturating_sub(free));
        self.scan = Some(Scan::start(root, links));
        self.forget();
        self.folder = ROOT;
        self.select = None;
        self.hover = None;
        self.summary = None;
        self.scroll = [0.0; 3];
        self.tab = Tab::Kinds;
        self.map_old = true;
        if matches!(self.paint, Paint::Only(_) | Paint::OnlyExt(_)) {
            self.paint = Paint::Kinds;
        }
        self.toast = None;
        self.wake();
        self.redraw();
    }

    /// Drops everything that was drawn from the last scan: its numbers mean nothing in another one.
    fn forget(&mut self) {
        self.map = Map::build(&Tree::new(PathBuf::new()), ROOT, 0, 0);
        self.map_at = Rect::default();
        self.map_old = true;
        self.hits.clear();
        self.focus = None;
        self.hover = None;
        self.select = None;
        self.drag = None;
    }

    fn stop_copies(&mut self) {
        if let Copies::Running(progress, _) = &self.copies {
            progress.stop.store(true, Relaxed);
        }
        self.copies = Copies::Idle;
        self.ticked.clear();
    }

    /// Runs a few times each second, but only while something is going on.
    fn tick(&mut self) {
        let mut busy = false;
        if let Some(scan) = &self.scan
            && self.summary.is_none()
        {
            // Look at `done` first: the last change to the tree comes before it.
            let done = scan.is_done();
            self.map_old = true;
            if done {
                self.summarise();
                if self.scan.as_ref().is_some_and(Scan::is_full) {
                    self.say("There are too many files here to show them all. Scan a smaller folder.", false);
                }
            }
            busy |= !done;
        }
        if matches!(&self.copies, Copies::Running(_, thread) if thread.is_finished()) {
            if let Copies::Running(progress, thread) = std::mem::replace(&mut self.copies, Copies::Idle)
                && !progress.stop.load(Relaxed)
            {
                self.copies = Copies::Done(thread.join().unwrap_or_default());
                self.scroll[Tab::Copies as usize] = 0.0;
            }
        }
        busy |= matches!(self.copies, Copies::Running(..));
        if let Some(Dialog::Busy(result, _)) = &self.dialog {
            match result.try_recv() {
                Ok(outcomes) => self.moved(outcomes),
                Err(std::sync::mpsc::TryRecvError::Empty) => busy = true,
                Err(_) => self.dialog = None,
            }
        }
        if self.toast.as_ref().is_some_and(|t| t.until < Instant::now()) {
            self.toast = None;
        }
        busy |= self.toast.is_some();
        if !busy {
            unsafe { _ = KillTimer(Some(self.window), TICK) };
        }
        self.redraw();
    }

    fn summarise(&mut self) {
        let (folder, today) = (self.folder, self.today);
        self.summary = self.tree().map(|t| t.read().unwrap().summary(folder, 200, today));
        self.map_old = true;
    }

    fn open(&mut self, id: Id) {
        if self.read(|t| t.is_dir(id) && t.exists(id)) {
            self.folder = id;
            self.select = None;
            self.hover = None;
            self.scroll[Tab::Kinds as usize] = 0.0;
            self.scroll[Tab::Largest as usize] = 0.0;
            self.map_old = true;
            if !self.scanning() {
                self.summarise();
            }
        }
    }

    fn up(&mut self) {
        let from = self.folder;
        if from == ROOT {
            return;
        }
        self.open(self.read(|t| t.node(from).parent));
        self.select = Some(from);
    }

    /// The file or folder under a point of the map.
    fn under(&self, (x, y): (f32, f32)) -> Option<Id> {
        let cell = self.cell() as f32 / self.scale;
        if self.scan.is_none() || !self.map_at.has(x, y) {
            return None;
        }
        let (col, row) = (((x - self.map_at.x) / cell) as u16, ((y - self.map_at.y) / cell) as u16);
        let id = self.map.head_at(col, row).map(|h| h.node).or_else(|| self.map.at(col, row).map(|t| t.node))?;
        (id != self.folder).then_some(id)
    }

    /// The folder directly inside the shown one that holds `id`.
    fn step_towards(&self, id: Id) -> Option<Id> {
        self.read(|t| {
            let mut at = id;
            while at != ROOT && t.node(at).parent != self.folder {
                at = t.node(at).parent;
            }
            (at != ROOT && t.is_dir(at)).then_some(at)
        })
    }

    fn mouse_move(&mut self, at: (f32, f32)) {
        // Asked every time, because a menu or a message ends it without a word.
        let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: self.window, dwHoverTime: 0 };
        unsafe { _ = TrackMouseEvent(&mut track) };
        let before = self.hits.iter().position(|h| h.rect.has(self.mouse.0, self.mouse.1));
        self.mouse = at;
        if let Some(grab) = self.drag {
            let (height, view) = self.list;
            self.scroll[self.tab as usize] = (at.1 - grab - view.y) * height / view.h;
            self.redraw();
            return;
        }
        let hover = if self.dialog.is_none() { self.under(at) } else { None };
        let now = self.hits.iter().position(|h| h.rect.has(at.0, at.1));
        if hover != self.hover || now != before {
            self.hover = hover;
            self.redraw();
        }
    }

    fn press(&mut self, at: (f32, f32)) -> Reply {
        if let Some(hit) = self.hits.iter().rev().find(|h| h.rect.has(at.0, at.1)) {
            let action = hit.action.clone();
            self.focus = Some(action.clone());
            let reply = self.act(action);
            self.redraw();
            return reply;
        }
        if self.dialog.is_some() {
            return Reply::Done;
        }
        let (height, view) = self.list;
        if height > view.h && at.0 >= view.right() - 14.0 && at.0 < view.right() + 4.0 && at.1 >= view.y && at.1 < view.bottom() {
            let thumb = view::thumb(height, view, self.scroll[self.tab as usize]);
            let grab = if thumb.grow(4.0).has(at.0.min(thumb.x), at.1) { at.1 - thumb.y } else { thumb.h / 2.0 };
            self.drag = Some(grab);
            unsafe { SetCapture(self.window) };
            self.mouse_move(at);
            return Reply::Done;
        }
        if self.map_at.has(at.0, at.1) {
            self.select = self.under(at);
            self.focus = None;
            self.redraw();
        }
        Reply::Done
    }

    fn double(&mut self, at: (f32, f32)) -> Reply {
        // A fast second click on a button counts as a click too.
        if self.dialog.is_some() || self.hits.iter().any(|h| h.rect.has(at.0, at.1)) {
            if let Some(Action::Select(_)) = self.hits.iter().rev().find(|h| h.rect.has(at.0, at.1)).map(|h| &h.action) {
                return self.act(Action::Reveal);
            }
            return self.press(at);
        }
        if let Some(id) = self.under(at) {
            let to = if self.map_heads(id) { Some(id) } else { self.step_towards(id) };
            if let Some(to) = to {
                self.open(to);
                self.redraw();
            }
        }
        Reply::Done
    }

    fn map_heads(&self, id: Id) -> bool {
        self.map.heads.iter().any(|h| h.node == id)
    }

    fn turn_wheel(&mut self, turns: f32) {
        if self.dialog.is_some() {
            self.turn_list(if turns < 0.0 { 3 } else { -3 });
            return;
        }
        if self.scan.is_none() {
            return;
        }
        if self.map_at.has(self.mouse.0, self.mouse.1) {
            // One folder per turn, also on a touchpad that sends many small turns.
            if self.wheel.elapsed() < Duration::from_millis(260) || turns.abs() < 0.1 {
                return;
            }
            self.wheel = Instant::now();
            if turns < 0.0 {
                self.up();
            } else if let Some(to) = self.under(self.mouse).and_then(|id| self.step_towards(id)) {
                self.open(to);
            }
            self.hover = self.under(self.mouse);
        } else {
            self.scroll[self.tab as usize] -= turns * 72.0;
        }
        self.redraw();
    }

    /// Moves through the list of a question.
    fn turn_list(&mut self, lines: isize) {
        // Drawing keeps it inside the list.
        self.first = self.first.saturating_add_signed(lines);
        self.redraw();
    }

    fn key(&mut self, key: VIRTUAL_KEY, alt: bool) -> Reply {
        let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(i32::from(k.0)) } < 0;
        let (ctrl, shift) = (down(VK_CONTROL), down(VK_SHIFT));
        self.keys = true;
        let asking = self.dialog.is_some();
        let mut reply = Reply::Done;
        match key {
            VK_LEFT if alt && !asking => self.up(),
            VK_F4 if alt => return Reply::Default,
            _ if alt => return Reply::Default,
            VK_TAB => {
                let now = self.focus.as_ref().and_then(|f| self.hits.iter().position(|h| h.action == *f));
                let n = self.hits.len();
                if n > 0 {
                    let next = match (now, shift) {
                        (None, false) => 0,
                        (None, true) => n - 1,
                        (Some(i), false) => (i + 1) % n,
                        (Some(i), true) => (i + n - 1) % n,
                    };
                    self.focus = Some(self.hits[next].action.clone());
                }
            }
            VK_RETURN | VK_SPACE => {
                let action = self.focus.clone().filter(|f| self.hits.iter().any(|h| h.action == *f));
                match (action, self.select) {
                    (Some(action), _) if self.keys => reply = self.act(action),
                    (_, Some(id)) if !asking => self.open(id),
                    _ => {}
                }
            }
            VK_ESCAPE => match () {
                _ if asking => reply = self.act(Action::No),
                _ if self.scanning() => reply = self.act(Action::Stop),
                _ if matches!(self.paint, Paint::Only(_) | Paint::OnlyExt(_)) => {
                    self.paint = Paint::Kinds;
                    self.map_old = true;
                }
                _ if self.select.is_some() => self.select = None,
                _ => self.up(),
            },
            VK_UP | VK_DOWN if asking => self.turn_list(if key == VK_DOWN { 1 } else { -1 }),
            VK_PRIOR | VK_NEXT if asking => self.turn_list(if key == VK_NEXT { 6 } else { -6 }),
            _ if asking => {}
            VK_BACK => self.up(),
            VK_DELETE => reply = self.act(Action::Delete),
            VK_F5 => reply = self.act(Action::Rescan),
            VK_O if ctrl => reply = self.act(Action::PickFolder),
            VK_C if ctrl => {
                if let Some(id) = self.select {
                    self.copy_path(id);
                }
            }
            VK_UP | VK_DOWN if self.tab == Tab::Largest => {
                if let Some(s) = &self.summary
                    && !s.largest.is_empty()
                {
                    let now = self.select.and_then(|id| s.largest.iter().position(|&x| x == id));
                    let last = s.largest.len() - 1;
                    let i = match (now, key == VK_DOWN) {
                        (None, _) => 0,
                        (Some(i), true) => (i + 1).min(last),
                        (Some(i), false) => i.saturating_sub(1),
                    };
                    self.select = Some(s.largest[i]);
                    // Keep the row in sight.
                    let (top, view) = (i as f32 * view::ROW, self.list.1.h);
                    let scroll = &mut self.scroll[Tab::Largest as usize];
                    *scroll = scroll.clamp((top + view::ROW - view).max(0.0), top);
                }
            }
            VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN if self.scan.is_some() => {
                let step = match key {
                    VK_LEFT => (-1.0, 0.0),
                    VK_RIGHT => (1.0, 0.0),
                    VK_UP => (0.0, -1.0),
                    _ => (0.0, 1.0),
                };
                // Enter now means the block, not the button that had the focus.
                self.focus = None;
                self.hover = None;
                if let Some(next) = self.neighbour(step) {
                    self.select = Some(next);
                }
            }
            VK_PRIOR | VK_NEXT => {
                let page = self.list.1.h * 0.9;
                self.scroll[self.tab as usize] += if key == VK_NEXT { page } else { -page };
            }
            _ => return Reply::Default,
        }
        self.redraw();
        reply
    }

    fn copy_path(&mut self, id: Id) {
        let path = self.read(|t| t.path(id));
        let ok = shell::copy_text(self.window, &path.to_string_lossy());
        self.say(if ok { "Path copied." } else { "Another program is using the clipboard. Try again." }, false);
    }

    fn act(&mut self, action: Action) -> Reply {
        match action {
            Action::Home => {
                self.stop_copies();
                self.scan = None;
                self.summary = None;
                self.forget();
                self.drives = shell::drives();
            }
            Action::Scan(path) => self.start(&path),
            Action::PickFolder => return Reply::Later(Later::PickFolder),
            Action::Open(id) => self.open(id),
            Action::Stop => {
                if let Some(scan) = &self.scan {
                    scan.stop();
                }
            }
            Action::Rescan => {
                if !self.scanning() && self.scan.is_some() {
                    let root = self.read(|t| t.root_path().clone());
                    self.start(&root);
                }
            }
            Action::Age => {
                self.paint = if matches!(self.paint, Paint::Age(_)) { Paint::Kinds } else { Paint::Age(self.today) };
                self.map_old = true;
                self.scroll[Tab::Kinds as usize] = 0.0;
            }
            Action::Show(tab) => self.tab = tab,
            Action::Light(kind) => {
                self.paint = if self.paint == Paint::Only(kind) { Paint::Kinds } else { Paint::Only(kind) };
                self.map_old = true;
            }
            Action::LightExt(ext) => {
                self.paint = if self.paint == Paint::OnlyExt(ext) { Paint::Kinds } else { Paint::OnlyExt(ext) };
                self.map_old = true;
            }
            Action::Select(id) => self.select = Some(id),
            Action::FindCopies => self.find_copies(),
            Action::StopCopies => self.stop_copies(),
            Action::Tick(id) => self.tick_copy(id),
            Action::TickExtras => {
                if let Copies::Done(groups) = &self.copies {
                    let all: HashSet<Id> = groups.iter().take(LISTED).flat_map(|g| g.files[1..].iter().copied()).collect();
                    self.ticked = if self.ticked.is_empty() { all } else { HashSet::new() };
                }
            }
            Action::DeleteTicked => self.ask_copies(),
            Action::Reveal => {
                if let Some(id) = self.select {
                    let path = self.read(|t| t.path(id));
                    if !shell::reveal(&path) {
                        self.say("It is not there any more. Scan again to see what changed.", false);
                    }
                }
            }
            Action::Delete => self.ask_selected(),
            Action::OpenBin => {
                self.toast = None;
                shell::open_recycle_bin(self.window);
            }
            Action::Yes => self.go(),
            Action::No => {
                if !matches!(self.dialog, Some(Dialog::Busy(..))) {
                    self.dialog = None;
                    self.focus = None;
                }
            }
        }
        Reply::Done
    }

    fn find_copies(&mut self) {
        let Some(tree) = self.tree() else { return };
        self.stop_copies();
        let progress = Arc::new(dupes::Progress::default());
        let (folder, shared, closed) = (self.folder, progress.clone(), shell::app_folders());
        // Someone who opens such a folder on purpose does want to see its copies.
        let here = self.read(|t| t.path(folder));
        let closed: Vec<PathBuf> = closed.into_iter().filter(|c| !here.starts_with(c)).collect();
        let thread = std::thread::spawn(move || {
            let skip = |p: &Path| {
                closed.iter().any(|c| guard::same_place(p, c)) || guard::in_the_bin(p) || p.file_name().is_some_and(|n| n == ".git" || n == "node_modules")
            };
            dupes::find(&tree, folder, MIN_COPY, &skip, &shared)
        });
        self.copies = Copies::Running(progress, thread);
        self.scroll[Tab::Copies as usize] = 0.0;
        self.wake();
    }

    fn tick_copy(&mut self, id: Id) {
        self.select = Some(id);
        if self.ticked.remove(&id) {
            return;
        }
        if let Copies::Done(groups) = &self.copies
            && let Some(g) = groups.iter().find(|g| g.files.contains(&id))
        {
            if g.files.iter().filter(|f| !self.ticked.contains(f)).count() > 1 {
                self.ticked.insert(id);
            } else {
                self.say("One copy has to stay.", false);
            }
        }
    }

    fn ask(&mut self, title: String, wishes: Vec<(Id, Wish)>, lines: Vec<(String, String)>) {
        let copies = wishes.iter().any(|w| w.1.kept.is_some());
        let named = wishes.len() == 1 && self.read(|t| t.has_other_name(wishes[0].0));
        let note = format!(
            "{}You can put {} back from the Recycle Bin. {}",
            if copies { "At least one copy of each file stays. " } else { "" },
            if wishes.len() == 1 { "it" } else { "them" },
            if named { "It frees no space, because the same file is also here under another name." } else { "The space comes free when you empty the bin." },
        );
        self.asked = Instant::now();
        self.first = 0;
        self.dialog = Some(Dialog::Ask {
            title,
            lines,
            note,
            wishes,
        });
        // Enter must never delete by surprise.
        self.focus = Some(Action::No);
    }

    fn ask_selected(&mut self) {
        let Some(id) = self.select else { return };
        if self.scanning() {
            self.say("Wait until the scan is finished, or stop it first.", false);
            return;
        }
        let guard = self.guard.clone();
        if let Some(why) = self.read(|t| guard.refuses_node(t, id)) {
            self.say(why, false);
            return;
        }
        let Some(scan) = &self.scan else { return };
        let (scanned, partial) = (scan.started, scan.is_partial());
        if partial && self.read(|t| t.is_dir(id)) {
            self.say("The scan stopped early, so Swarf doesn’t know all that is in this folder. Scan again first.", false);
            return;
        }
        let Some((title, wish, line)) = self.read(|t| {
            let (name, n) = (t.name(id), t.node(id));
            let (title, seen) = if t.is_dir(id) {
                let inside = fmt::plural(n.files.into(), "file", "files");
                (format!("Move “{name}” and the {inside} in it to the Recycle Bin?"), Seen::Folder { files: n.files })
            } else {
                (format!("Move “{name}” to the Recycle Bin?"), Seen::File { len: t.length(id), day: n.day, scanned })
            };
            let path = t.path(id);
            let line = (path.display().to_string(), fmt::size(n.size));
            Some((title, Wish { path, kept: None, seen }, line))
        }) else {
            return;
        };
        self.ask(title, vec![(id, wish)], vec![line]);
    }

    fn ask_copies(&mut self) {
        let Copies::Done(groups) = &self.copies else { return };
        let (mut wishes, mut lines, mut total, mut refused) = (Vec::new(), Vec::new(), 0, 0);
        let (guard, scanned) = (&self.guard, self.scan.as_ref().map_or(SystemTime::UNIX_EPOCH, |s| s.started));
        self.read(|t| {
            for g in groups {
                let Some(kept) = g.files.iter().find(|f| !self.ticked.contains(f)) else { continue };
                for &id in g.files.iter().filter(|f| self.ticked.contains(f)) {
                    if guard.refuses_node(t, id).is_some() {
                        refused += 1;
                        continue;
                    }
                    let path = t.path(id);
                    lines.push((path.display().to_string(), fmt::size(g.len)));
                    wishes.push((id, Wish { path, kept: Some(t.path(*kept)), seen: Seen::File { len: g.len, day: t.node(id).day, scanned } }));
                    total += g.len;
                }
            }
        });
        if wishes.is_empty() {
            self.say(if refused > 0 { "Windows or an app needs these copies, so they stay." } else { "Tick the copies you want to delete first." }, false);
            return;
        }
        let n = fmt::plural(wishes.len() as u64, "copy", "copies");
        self.ask(format!("Move {n} ({}) to the Recycle Bin?", fmt::size(total)), wishes, lines);
    }

    /// The answer was yes.
    fn go(&mut self) {
        // The second click of a double click must not answer a question that nobody has read.
        let quick = Duration::from_millis(unsafe { GetDoubleClickTime() }.max(500).into());
        if !matches!(self.dialog, Some(Dialog::Ask { .. })) || self.asked.elapsed() < quick {
            return;
        }
        let Some(Dialog::Ask { wishes, .. }) = self.dialog.take() else { return };
        let (ids, wishes): (Vec<Id>, Vec<Wish>) = wishes.into_iter().unzip();
        let (send, result) = channel();
        let (guard, owner) = (self.guard.clone(), self.window.0 as usize);
        std::thread::spawn(move || _ = send.send(recycle(&wishes, &guard, Some(HWND(owner as _)))));
        self.dialog = Some(Dialog::Busy(result, ids));
        self.focus = None;
        self.wake();
    }

    fn moved(&mut self, outcomes: Vec<Outcome>) {
        let Some(Dialog::Busy(_, ids)) = self.dialog.take() else { return };
        let (mut gone, mut size, mut stayed, mut lost) = (Vec::new(), 0, Vec::new(), 0u64);
        if let Some(tree) = self.tree() {
            let mut tree = tree.write().unwrap();
            for (id, outcome) in ids.into_iter().zip(outcomes) {
                match outcome {
                    Outcome::Moved => gone.push(id),
                    Outcome::Refused(why) => stayed.push((tree.name(id), why)),
                    Outcome::Lost => {
                        lost += 1;
                        gone.push(id);
                        stayed.push((tree.name(id), "Windows deleted it for good, although Swarf asked for the bin.".into()));
                    }
                }
            }
            let before = tree.node(ROOT).size;
            tree.remove(&gone);
            size = before - tree.node(ROOT).size;
            self.ticked.retain(|&id| tree.exists(id));
            if let Copies::Done(groups) = &mut self.copies {
                for g in groups.iter_mut() {
                    g.files.retain(|&id| tree.exists(id));
                }
                groups.retain(|g| g.files.len() > 1);
            }
            if self.select.is_some_and(|id| !tree.exists(id)) {
                self.select = None;
            }
        }
        self.hover = None;
        self.summarise();
        let moved = gone.len() as u64 - lost;
        if moved > 0 {
            let space = if size > 0 && lost == 0 { format!(" ({})", fmt::size(size)) } else { String::new() };
            self.say(format!("Moved {}{space} to the Recycle Bin.", fmt::plural(moved, "item", "items")), true);
        }
        if !stayed.is_empty() {
            let title = if lost > 0 { "Not everything went as planned".to_string() } else { format!("{} stayed where {}", fmt::plural(stayed.len() as u64, "item", "items"), if stayed.len() == 1 { "it was" } else { "they were" }) };
            self.first = 0;
            self.dialog = Some(Dialog::Report { title, lines: stayed });
            self.focus = Some(Action::No);
        }
    }

    /// One line about a file or folder, for the bar at the bottom.
    fn about(&self, id: Id) -> (String, String) {
        self.read(|t| {
            let n = t.node(id);
            let what = if t.is_dir(id) {
                format!("{} in {}", fmt::size(n.size), fmt::plural(n.files.into(), "file", "files"))
            } else if n.flags & LINK != 0 {
                "Already counted under another name".into()
            } else {
                format!("{}, changed {}", fmt::size(n.size), fmt::date(n.day.into()))
            };
            (what, t.path(id).display().to_string())
        })
    }
}
