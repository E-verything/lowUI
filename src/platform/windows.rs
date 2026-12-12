use crate::render::{Cache, Target, dirty_regions, paint_region};
use crate::ui::{Cursor, DialogKind, Item, Key, Ui, WindowCmd};
use crate::{App, Backdrop, WindowOptions};
use std::cell::{Cell, RefCell};
use std::ptr::null_mut;
use std::time::Instant;
use windows_sys::Win32::Foundation::{
    CloseHandle, GENERIC_READ, HWND, INVALID_HANDLE_VALUE, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows_sys::Win32::Graphics::Dwm::{
    DWMSBT_MAINWINDOW, DWMSBT_NONE, DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE,
    DWMWA_USE_IMMERSIVE_DARK_MODE, DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, BeginPaint, BitBlt, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteObject, EndPaint, GetDC, GetMonitorInfoW, HBITMAP, HDC, InvalidateRect,
    MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, PAINTSTRUCT, ReleaseDC, SRCCOPY,
    ScreenToClient, SelectObject,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, GetFileSizeEx, OPEN_EXISTING,
};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_READ, GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock,
    MapViewOfFile, PAGE_READONLY,
};
use windows_sys::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows_sys::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow,
    GetSystemMetricsForDpi, SetProcessDpiAwarenessContext,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_A,
    VK_BACK, VK_C, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_HOME, VK_LEFT, VK_RETURN, VK_RIGHT,
    VK_SHIFT, VK_UP, VK_V, VK_X,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, CS_DBLCLKS, CW_USEDEFAULT, CreateWindowExW, DefWindowProcW,
    DispatchMessageW, GWLP_USERDATA, GetMessageW, GetWindowLongPtrW, HTBOTTOM, HTBOTTOMLEFT,
    HTBOTTOMRIGHT, HTCAPTION, HTCLIENT, HTLEFT, HTNOWHERE, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT,
    IDC_ARROW, IDC_CROSS, IDC_HAND, IDC_IBEAM, IDC_NO, IDC_SIZEALL, IDC_SIZENESW, IDC_SIZENWSE,
    IsZoomed, KillTimer, LoadCursorW, MINMAXINFO, MSG, NCCALCSIZE_PARAMS, PostMessageW,
    PostQuitMessage, RegisterClassW, SM_CXFRAME, SM_CXPADDEDBORDER, SW_MAXIMIZE, SW_MINIMIZE,
    SW_RESTORE, SW_SHOW, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SetCursor,
    SetTimer, SetWindowLongPtrW, SetWindowPos, SetWindowTextW, ShowWindow, TranslateMessage,
    WM_APP, WM_CHAR, WM_CLOSE, WM_DESTROY, WM_DPICHANGED, WM_DROPFILES, WM_ERASEBKGND,
    WM_GETMINMAXINFO, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_NCCALCSIZE, WM_NCHITTEST, WM_PAINT, WM_SETCURSOR, WM_SIZE, WM_TIMER,
    WNDCLASSW, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_OVERLAPPEDWINDOW, WS_POPUP, WS_SYSMENU,
    WS_THICKFRAME,
};

const CF_UNICODETEXT: u32 = 13;
/// Posted by [`crate::Waker`] from other threads to run a frame.
pub(crate) const WM_APP_WAKE: u32 = WM_APP + 1;
const WM_APP_DIALOG: u32 = WM_APP + 2;
/// Posted by the dialog thread with a boxed (key, paths) in LPARAM.
const WM_APP_DIALOG_DONE: u32 = WM_APP + 3;
/// Argument that makes the process show one file dialog, print the chosen paths and exit.
const DIALOG_FLAG: &str = "--lowui-dialog";
const FRAME_TIMER: usize = 1;
/// Shortest timer Windows honours reliably; ~60 fps.
const MIN_FRAME_MS: u32 = 15;

#[expect(
    clippy::struct_excessive_bools,
    reason = "independent window flags, not a state machine"
)]
struct State {
    hwnd: HWND,
    scale: f32,
    w: i32,
    h: i32,
    ui: Ui,
    app: Box<dyn App>,
    prev: Vec<Item>,
    full: bool,
    tracking: bool,
    start: Instant,
    memdc: HDC,
    dib: HBITMAP,
    bits: *mut u8,
    stats: Option<Stats>,
    cache: Cache,
    decorations: bool,
    min_size: (f32, f32),
    dialog_open: bool,
    /// Window rect from `WM_DPICHANGED`, applied in `after_message` because `SetWindowPos` re-enters wndproc.
    pending_pos: Option<RECT>,
}

/// What `GWLP_USERDATA` points to. Win32 re-enters wndproc from inside calls like `SetWindowPos`,
/// so `State` sits in a `RefCell` and is never mutably borrowed twice.
struct Window {
    state: RefCell<State>,
    /// A `WM_SIZE` that arrived while `state` was borrowed; applied when the borrow ends.
    pending_size: Cell<Option<(i32, i32)>>,
}

/// Per-second frame cost shown in the title bar when `LOWUI_STATS=1`.
#[derive(Default)]
struct Stats {
    since: Option<Instant>,
    frames: u32,
    pixels: u64,
    view_us: u128,
    paint_us: u128,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

impl State {
    unsafe fn frame(&mut self) {
        // SAFETY: `bits` is the live DIB of `w * h * 4` bytes made in `resize` (null-checked first);
        // every handle used belongs to this window, on its UI thread.
        unsafe {
            if self.bits.is_null() {
                return;
            }
            let t0 = Instant::now();
            let size = (self.w as f32 / self.scale, self.h as f32 / self.scale);
            self.ui.maximized = IsZoomed(self.hwnd) != 0;
            self.ui
                .begin_frame(size, self.scale, self.start.elapsed().as_secs_f32());
            self.app.view(&mut self.ui);
            self.ui.end_frame();
            let items = std::mem::take(&mut self.ui.items);
            let regions = if self.full {
                vec![crate::Rect::new(0.0, 0.0, size.0, size.1)]
            } else {
                dirty_regions(&self.prev, &items)
            };
            let t1 = Instant::now();
            let mut pixels = 0u64;
            let dib = std::slice::from_raw_parts_mut(self.bits, (self.w * self.h * 4) as usize);
            let mut target = Target {
                dib,
                w: self.w,
                h: self.h,
            };
            let base = self.ui.theme().base;
            for area in regions {
                if let Some((l, t, r, b)) = paint_region(
                    &items,
                    &mut self.ui.fonts,
                    &self.ui.images,
                    &mut self.cache,
                    self.scale,
                    area,
                    base,
                    &mut target,
                ) {
                    InvalidateRect(
                        self.hwnd,
                        &RECT {
                            left: l,
                            top: t,
                            right: r,
                            bottom: b,
                        },
                        0,
                    );
                    pixels += ((r - l) * (b - t)) as u64;
                }
            }
            if let Some(st) = &mut self.stats {
                st.frames += 1;
                st.pixels += pixels;
                st.view_us += (t1 - t0).as_micros();
                st.paint_us += t1.elapsed().as_micros();
                let since = *st.since.get_or_insert(t0);
                if since.elapsed().as_secs_f32() >= 1.0 {
                    let n = st.frames.max(1) as u128;
                    let kinds =
                        crate::render::PROFILE.with(|p| std::mem::take(&mut *p.borrow_mut()));
                    let per: Vec<String> = kinds.iter().map(|v| (v / n).to_string()).collect();
                    let title = format!(
                        "frames/s={} px/frame={} view={}us paint={}us [lowres,fill,stroke,circle,text,image,shadow,backdrop,copy]us={}",
                        st.frames,
                        st.pixels / n as u64,
                        st.view_us / n,
                        st.paint_us / n,
                        per.join(",")
                    );
                    SetWindowTextW(self.hwnd, wide(&title).as_ptr());
                    *st = Stats::default();
                }
            }
            self.prev = items;
            self.full = false;
            if let Some(s) = self.ui.clipboard_out.take() {
                set_clipboard(self.hwnd, &s);
            }
            // The dialog's modal loop re-enters wndproc, so it runs from its own message, never inside a frame.
            if self.ui.dialog_req.is_some() {
                PostMessageW(self.hwnd, WM_APP_DIALOG, 0, 0);
            }
            // `self.ui.window_cmds` run in `after_message`, outside this borrow: ShowWindow re-enters wndproc.
            match self.ui.wake {
                Some(secs) => {
                    SetTimer(
                        self.hwnd,
                        FRAME_TIMER,
                        ((secs * 1000.0) as u32).max(MIN_FRAME_MS),
                        None,
                    );
                }
                None => {
                    KillTimer(self.hwnd, FRAME_TIMER);
                }
            }
        }
    }

    unsafe fn resize(&mut self, w: i32, h: i32) {
        // SAFETY: GDI calls on this window's own DC and bitmap; `bi` and `bits` outlive the calls that
        // take their address, and the old DIB is deleted before `bits` is replaced.
        unsafe {
            if w <= 0 || h <= 0 {
                return;
            }
            self.w = w;
            self.h = h;
            if !self.dib.is_null() {
                DeleteObject(self.dib);
            }
            let mut bi: BITMAPINFO = std::mem::zeroed();
            bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bi.bmiHeader.biWidth = w;
            bi.bmiHeader.biHeight = -h;
            bi.bmiHeader.biPlanes = 1;
            bi.bmiHeader.biBitCount = 32;
            let dc = GetDC(self.hwnd);
            let mut bits = null_mut();
            self.dib = CreateDIBSection(
                dc,
                &raw const bi,
                DIB_RGB_COLORS,
                &raw mut bits,
                null_mut(),
                0,
            );
            self.bits = bits.cast::<u8>();
            if self.memdc.is_null() {
                self.memdc = CreateCompatibleDC(dc);
            }
            SelectObject(self.memdc, self.dib);
            ReleaseDC(self.hwnd, dc);
            self.full = true;
            self.frame();
        }
    }
}

unsafe fn get_clipboard(hwnd: HWND) -> Option<String> {
    // SAFETY: the clipboard is closed on every path after opening; CF_UNICODETEXT data is
    // NUL-terminated by format and is read only while locked.
    unsafe {
        if OpenClipboard(hwnd) == 0 {
            return None;
        }
        let mut out = None;
        let hmem = GetClipboardData(CF_UNICODETEXT);
        if !hmem.is_null() {
            let p = GlobalLock(hmem) as *const u16;
            if !p.is_null() {
                let mut n = 0;
                while *p.add(n) != 0 {
                    n += 1;
                }
                out = Some(String::from_utf16_lossy(std::slice::from_raw_parts(p, n)));
                GlobalUnlock(hmem);
            }
        }
        CloseClipboard();
        out
    }
}

unsafe fn set_clipboard(hwnd: HWND, s: &str) {
    // SAFETY: `p` is a fresh allocation of `w.len() * 2` bytes (null-checked), so the copy is in
    // bounds; ownership of `hmem` passes to the clipboard.
    unsafe {
        let w = wide(s);
        if OpenClipboard(hwnd) == 0 {
            return;
        }
        EmptyClipboard();
        let hmem = GlobalAlloc(GMEM_MOVEABLE, w.len() * 2);
        let p = GlobalLock(hmem).cast::<u16>();
        if !p.is_null() {
            std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
            GlobalUnlock(hmem);
            SetClipboardData(CF_UNICODETEXT, hmem);
        }
        CloseClipboard();
    }
}

/// Maps a file read-only for the life of the process; mapped pages are shared, not private RAM.
pub(crate) fn map_file(path: &str) -> Option<&'static [u8]> {
    // SAFETY: the read-only view covers `size` bytes and is never unmapped, so the slice lives for
    // 'static; the file is opened without write sharing, so no other process can change it meanwhile.
    unsafe {
        let f = CreateFileW(
            wide(path).as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            null_mut(),
        );
        if f == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut size: i64 = 0;
        GetFileSizeEx(f, &raw mut size);
        let m = CreateFileMappingW(f, std::ptr::null(), PAGE_READONLY, 0, 0, std::ptr::null());
        CloseHandle(f);
        if m.is_null() || size <= 0 {
            return None;
        }
        let v = MapViewOfFile(m, FILE_MAP_READ, 0, 0, 0);
        CloseHandle(m);
        if v.Value.is_null() {
            return None;
        }
        Some(std::slice::from_raw_parts(
            v.Value as *const u8,
            size as usize,
        ))
    }
}

/// Shows `req` from a short-lived copy of this exe: the shell DLLs a file dialog loads (~25MB private, ~55MB working set) leave with that process instead of staying in this one.
fn spawn_dialog(hwnd: HWND, req: crate::ui::DialogReq) {
    use std::process::{Command, Stdio};
    let owner = hwnd as isize;
    std::thread::spawn(move || {
        let kind = match req.kind {
            DialogKind::Open => "open",
            DialogKind::OpenMany => "many",
            DialogKind::Save => "save",
            DialogKind::Folder => "folder",
            DialogKind::Color => "color",
        };
        let child = std::env::current_exe().ok().and_then(|exe| {
            Command::new(exe)
                .args([
                    DIALOG_FLAG,
                    kind,
                    &req.filter.0,
                    &req.filter.1.join(","),
                    &req.default_path,
                    &owner.to_string(),
                ])
                .stdout(Stdio::piped())
                .spawn()
                .ok()
        });
        let paths = child
            .and_then(|c| {
                // Let the child's dialog come to the front over this window.
                // SAFETY: takes only a process id.
                unsafe { AllowSetForegroundWindow(c.id()) };
                c.wait_with_output().ok()
            })
            .map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .filter(|l| !l.is_empty())
                    .map(String::from)
                    .collect()
            })
            .unwrap_or_default();
        let msg: Box<(String, Vec<String>)> = Box::new((req.key, paths));
        // SAFETY: the boxed reply is reclaimed exactly once by `WM_APP_DIALOG_DONE` in `wndproc`;
        // if the window is already gone the box only leaks.
        unsafe {
            PostMessageW(
                owner as HWND,
                WM_APP_DIALOG_DONE,
                0,
                Box::into_raw(msg) as LPARAM,
            )
        };
    });
}

/// The child side of [`spawn_dialog`]: when started with [`DIALOG_FLAG`], shows the dialog, prints one path per line and exits.
fn run_dialog_child() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) != Some(DIALOG_FLAG) || args.len() < 7 {
        return;
    }
    let kind = match args[2].as_str() {
        "many" => DialogKind::OpenMany,
        "save" => DialogKind::Save,
        "folder" => DialogKind::Folder,
        "color" => DialogKind::Color,
        _ => DialogKind::Open,
    };
    let exts = args[4]
        .split(',')
        .filter(|e| !e.is_empty())
        .map(String::from)
        .collect();
    let req = crate::ui::DialogReq {
        key: String::new(),
        kind,
        filter: (args[3].clone(), exts),
        default_path: args[5].clone(),
    };
    let owner = args[6].parse::<isize>().unwrap_or(0) as HWND;
    // SAFETY: runs on the helper process's main thread; a null or stale `owner` is accepted by the dialogs.
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        for p in dialog(owner, &req) {
            #[expect(
                clippy::print_stdout,
                reason = "stdout is the reply channel of this dialog helper process"
            )]
            {
                println!("{p}");
            }
        }
    }
    std::process::exit(0);
}

/// Modal system dialog for `req`; returns the chosen paths (empty when cancelled).
unsafe fn dialog(hwnd: HWND, req: &crate::ui::DialogReq) -> Vec<String> {
    // SAFETY: forwards the caller's window handle and request unchanged.
    unsafe {
        match req.kind {
            DialogKind::Folder => folder_dialog(hwnd).into_iter().collect(),
            DialogKind::Color => color_dialog(hwnd, &req.default_path).into_iter().collect(),
            _ => file_dialog(hwnd, req),
        }
    }
}

/// The system `ChooseColor` dialog, full (custom colour) view; `initial` and the result are "#rrggbb".
unsafe fn color_dialog(hwnd: HWND, initial: &str) -> Option<String> {
    // SAFETY: `cc` is zero-initialised with its size set, and `custom` holds the 16 entries
    // ChooseColor requires and outlives the call.
    unsafe {
        use windows_sys::Win32::UI::Controls::Dialogs::{
            CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW, ChooseColorW,
        };
        let hex = u32::from_str_radix(initial.trim_start_matches('#'), 16).unwrap_or(0x00ff_ffff);
        // COLORREF is 0x00BBGGRR.
        let rgb = ((hex & 0xff) << 16) | (hex & 0xff00) | ((hex >> 16) & 0xff);
        let mut custom = [0x00ff_ffffu32; 16];
        let mut cc: CHOOSECOLORW = std::mem::zeroed();
        cc.lStructSize = std::mem::size_of::<CHOOSECOLORW>() as u32;
        cc.hwndOwner = hwnd;
        cc.rgbResult = rgb;
        cc.lpCustColors = custom.as_mut_ptr();
        cc.Flags = CC_FULLOPEN | CC_RGBINIT;
        if ChooseColorW(&raw mut cc) == 0 {
            return None;
        }
        let c = cc.rgbResult;
        Some(format!(
            "#{:02x}{:02x}{:02x}",
            c & 0xff,
            (c >> 8) & 0xff,
            (c >> 16) & 0xff
        ))
    }
}

/// The Vista+ folder picker (`IFileOpenDialog` with `FOS_PICKFOLDERS`), called through its raw COM vtable.
unsafe fn folder_dialog(hwnd: HWND) -> Option<String> {
    // SAFETY: vtable slots follow the IFileOpenDialog / IShellItem declaration order in
    // ShObjIdl_core.h; each interface pointer is null-checked and released once, and `name` is
    // freed with CoTaskMemFree as GetDisplayName requires.
    unsafe {
        use windows_sys::Win32::System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
            CoCreateInstance, CoInitializeEx, CoTaskMemFree,
        };
        use windows_sys::core::GUID;
        const CLSID_FILE_OPEN_DIALOG: GUID =
            GUID::from_u128(0xdc1c5a9c_e88a_4dde_a5a1_60f82a20aef7);
        const IID_IFILE_OPEN_DIALOG: GUID = GUID::from_u128(0xd57c7288_d4ad_4768_be02_9d969532d960);
        const FOS_PICKFOLDERS: u32 = 0x20;
        const FOS_FORCEFILESYSTEM: u32 = 0x40;
        const SIGDN_FILESYSPATH: u32 = 0x8005_8000;
        // Vtable slots: IUnknown 0-2, Show 3, SetOptions 9, GetOptions 10, GetResult 20; IShellItem::GetDisplayName 5.
        type Vt = *const *const usize;
        let slot = |obj: *mut core::ffi::c_void, i: usize| *(*(obj as Vt)).add(i);
        let release = |obj: *mut core::ffi::c_void| {
            std::mem::transmute::<usize, unsafe extern "system" fn(*mut core::ffi::c_void) -> u32>(
                slot(obj, 2),
            )(obj)
        };

        CoInitializeEx(
            std::ptr::null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        );
        let mut dlg: *mut core::ffi::c_void = null_mut();
        if CoCreateInstance(
            &CLSID_FILE_OPEN_DIALOG,
            null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_IFILE_OPEN_DIALOG,
            &raw mut dlg,
        ) < 0
            || dlg.is_null()
        {
            return None;
        }
        let mut opts = 0u32;
        std::mem::transmute::<
            usize,
            unsafe extern "system" fn(*mut core::ffi::c_void, *mut u32) -> i32,
        >(slot(dlg, 10))(dlg, &raw mut opts);
        std::mem::transmute::<usize, unsafe extern "system" fn(*mut core::ffi::c_void, u32) -> i32>(
            slot(dlg, 9),
        )(dlg, opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM);
        let mut out = None;
        if std::mem::transmute::<
            usize,
            unsafe extern "system" fn(*mut core::ffi::c_void, HWND) -> i32,
        >(slot(dlg, 3))(dlg, hwnd)
            >= 0
        {
            let mut item: *mut core::ffi::c_void = null_mut();
            if std::mem::transmute::<
                usize,
                unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                ) -> i32,
            >(slot(dlg, 20))(dlg, &raw mut item)
                >= 0
                && !item.is_null()
            {
                let mut name: *mut u16 = null_mut();
                if std::mem::transmute::<
                    usize,
                    unsafe extern "system" fn(*mut core::ffi::c_void, u32, *mut *mut u16) -> i32,
                >(slot(item, 5))(item, SIGDN_FILESYSPATH, &raw mut name)
                    >= 0
                    && !name.is_null()
                {
                    let mut n = 0;
                    while *name.add(n) != 0 {
                        n += 1;
                    }
                    out = Some(String::from_utf16_lossy(std::slice::from_raw_parts(
                        name, n,
                    )));
                    CoTaskMemFree(name as _);
                }
                release(item);
            }
        }
        release(dlg);
        out
    }
}

/// Modal system Open / Save As dialog; returns the chosen paths.
unsafe fn file_dialog(hwnd: HWND, req: &crate::ui::DialogReq) -> Vec<String> {
    // SAFETY: `ofn` points into `filter`, `buf` and `def_ext`, which all outlive the call, and
    // `nMaxFile` is `buf`'s real length.
    unsafe {
        use windows_sys::Win32::UI::Controls::Dialogs::{
            GetOpenFileNameW, GetSaveFileNameW, OFN_ALLOWMULTISELECT, OFN_EXPLORER,
            OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST,
            OPENFILENAMEW,
        };
        let (name, exts) = &req.filter;
        let pattern = exts
            .iter()
            .map(|e| format!("*.{e}"))
            .collect::<Vec<_>>()
            .join(";");
        // Filter list: name NUL pattern NUL NUL.
        let mut filter: Vec<u16> = name.encode_utf16().collect();
        filter.push(0);
        filter.extend(pattern.encode_utf16());
        filter.extend([0, 0]);
        let mut buf = vec![0u16; 32768];
        let init: Vec<u16> = req
            .default_path
            .encode_utf16()
            .take(buf.len() - 1)
            .collect();
        buf[..init.len()].copy_from_slice(&init);
        let def_ext: Vec<u16> = wide(exts.first().map_or("", |s| s.as_str()));
        let mut ofn: OPENFILENAMEW = std::mem::zeroed();
        ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        ofn.hwndOwner = hwnd;
        ofn.lpstrFilter = filter.as_ptr();
        ofn.lpstrFile = buf.as_mut_ptr();
        ofn.nMaxFile = buf.len() as u32;
        ofn.lpstrDefExt = def_ext.as_ptr();
        let save = req.kind == DialogKind::Save;
        ofn.Flags = OFN_EXPLORER
            | OFN_NOCHANGEDIR
            | match req.kind {
                DialogKind::Save => OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST,
                DialogKind::OpenMany => {
                    OFN_ALLOWMULTISELECT | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST
                }
                _ => OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST,
            };
        let ok = if save {
            GetSaveFileNameW(&raw mut ofn)
        } else {
            GetOpenFileNameW(&raw mut ofn)
        };
        if ok == 0 {
            return Vec::new();
        }
        // Multi-select returns "dir\0name\0name\0\0"; a single pick is one full path.
        let parts: Vec<String> = buf
            .split(|&c| c == 0)
            .take_while(|s| !s.is_empty())
            .map(String::from_utf16_lossy)
            .collect();
        match parts.split_first() {
            Some((dir, names)) if !names.is_empty() => names
                .iter()
                .map(|n| {
                    std::path::Path::new(dir)
                        .join(n)
                        .to_string_lossy()
                        .into_owned()
                })
                .collect(),
            _ => parts,
        }
    }
}

/// Paths of the files in an Explorer drop.
unsafe fn dropped_files(drop: windows_sys::Win32::UI::Shell::HDROP) -> Vec<String> {
    // SAFETY: `drop` is the HDROP from WM_DROPFILES; each buffer is the reported length plus the
    // NUL, and the handle is freed once by DragFinish.
    unsafe {
        use windows_sys::Win32::UI::Shell::{DragFinish, DragQueryFileW};
        let count = DragQueryFileW(drop, u32::MAX, null_mut(), 0);
        let paths = (0..count)
            .map(|i| {
                let len = DragQueryFileW(drop, i, null_mut(), 0) as usize;
                let mut buf = vec![0u16; len + 1];
                DragQueryFileW(drop, i, buf.as_mut_ptr(), buf.len() as u32);
                String::from_utf16_lossy(&buf[..len])
            })
            .collect();
        DragFinish(drop);
        paths
    }
}

pub(crate) fn post_wake(hwnd: isize) {
    // SAFETY: passes no pointers; posting to a stale handle just fails.
    unsafe {
        PostMessageW(hwnd as HWND, WM_APP_WAKE, 0, 0);
    }
}

/// Resize border thickness of a standard window at this DPI.
unsafe fn frame_px(dpi: u32) -> i32 {
    // SAFETY: metric queries with no pointers.
    unsafe {
        GetSystemMetricsForDpi(SM_CXFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
    }
}

unsafe fn window(hwnd: HWND) -> Option<&'static Window> {
    // SAFETY: GWLP_USERDATA is null or the leaked `Box<Window>` set in `run`, never freed while the
    // process runs; only shared references are made, and mutation goes through its cells.
    unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Window).as_ref() }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: called by Windows on the UI thread with this window's own message parameters.
    unsafe {
        let Some(win) = window(hwnd) else {
            return DefWindowProcW(hwnd, msg, wp, lp);
        };
        // Re-entered from inside a handler (e.g. SetWindowTextW, EmptyClipboard): let Windows
        // handle it, but keep a resize so the bitmap still follows the window size.
        let Ok(mut st) = win.state.try_borrow_mut() else {
            if msg == WM_SIZE {
                win.pending_size
                    .set(Some(((lp & 0xffff) as i32, ((lp >> 16) & 0xffff) as i32)));
                return 0;
            }
            return DefWindowProcW(hwnd, msg, wp, lp);
        };
        let result = handle(&mut st, hwnd, msg, wp, lp);
        drop(st);
        after_message(hwnd, win);
        result
    }
}

/// Runs the work that re-enters wndproc, with no borrow of the state held.
unsafe fn after_message(hwnd: HWND, win: &Window) {
    // SAFETY: Win32 calls on this window from its UI thread; the state borrow is released before
    // each call that can re-enter wndproc.
    unsafe {
        // Nested messages run their own pass; the bound stops an app that queues a command every frame.
        for _ in 0..4 {
            let Ok(mut st) = win.state.try_borrow_mut() else {
                return;
            };
            let cmds = std::mem::take(&mut st.ui.window_cmds);
            let pos = st.pending_pos.take();
            drop(st);
            let size = win.pending_size.take();
            if cmds.is_empty() && pos.is_none() && size.is_none() {
                return;
            }
            if let Some(r) = pos {
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            for cmd in cmds {
                match cmd {
                    WindowCmd::Minimize => ShowWindow(hwnd, SW_MINIMIZE),
                    WindowCmd::ToggleMaximize => ShowWindow(
                        hwnd,
                        if IsZoomed(hwnd) != 0 {
                            SW_RESTORE
                        } else {
                            SW_MAXIMIZE
                        },
                    ),
                    WindowCmd::Close => PostMessageW(hwnd, WM_CLOSE, 0, 0),
                };
            }
            // A resize that came in while the state was borrowed; a newer WM_SIZE may have replaced it.
            if let Some((w, h)) = size.or_else(|| win.pending_size.take())
                && let Ok(mut st) = win.state.try_borrow_mut()
            {
                st.resize(w, h);
            }
        }
    }
}

/// One message with exclusive access to the state.
unsafe fn handle(st: &mut State, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: `lp` is dereferenced only for messages whose documented LPARAM is that pointer
    // (RECT, NCCALCSIZE_PARAMS, MINMAXINFO, our boxed reply).
    unsafe {
        let pointer = (
            (lp & 0xffff) as i16 as f32 / st.scale,
            ((lp >> 16) & 0xffff) as i16 as f32 / st.scale,
        );
        match msg {
            WM_SIZE => st.resize((lp & 0xffff) as i32, ((lp >> 16) & 0xffff) as i32),
            WM_DPICHANGED => {
                st.scale = ((wp >> 16) & 0xffff) as f32 / 96.0;
                st.pending_pos = Some(*(lp as *const RECT));
            }
            WM_NCCALCSIZE if !st.decorations && wp != 0 => {
                // Whole window is client area; a maximized window overhangs the screen by its frame, so trim it.
                if IsZoomed(hwnd) != 0 {
                    let mut mi: MONITORINFO = std::mem::zeroed();
                    mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
                    if GetMonitorInfoW(
                        MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST),
                        &raw mut mi,
                    ) != 0
                    {
                        let p = &mut *(lp as *mut NCCALCSIZE_PARAMS);
                        p.rgrc[0] = mi.rcWork;
                        // A window covering the whole monitor is treated as fullscreen and hides the taskbar; stay 1px short.
                        if mi.rcWork.bottom == mi.rcMonitor.bottom
                            && mi.rcWork.top == mi.rcMonitor.top
                        {
                            p.rgrc[0].bottom -= 1;
                        }
                    }
                }
                return 0;
            }
            WM_NCHITTEST if !st.decorations => {
                let mut pt = POINT {
                    x: (lp & 0xffff) as i16 as i32,
                    y: ((lp >> 16) & 0xffff) as i16 as i32,
                };
                ScreenToClient(hwnd, &raw mut pt);
                if IsZoomed(hwnd) == 0 {
                    let b = frame_px(GetDpiForWindow(hwnd));
                    let (l, t, r, btm) = (pt.x < b, pt.y < b, pt.x >= st.w - b, pt.y >= st.h - b);
                    let edge = match (l, t, r, btm) {
                        (true, true, _, _) => HTTOPLEFT,
                        (_, true, true, _) => HTTOPRIGHT,
                        (true, _, _, true) => HTBOTTOMLEFT,
                        (_, _, true, true) => HTBOTTOMRIGHT,
                        (true, _, _, _) => HTLEFT,
                        (_, _, true, _) => HTRIGHT,
                        (_, true, _, _) => HTTOP,
                        (_, _, _, true) => HTBOTTOM,
                        _ => HTNOWHERE,
                    };
                    if edge != HTNOWHERE {
                        return edge as LRESULT;
                    }
                }
                let p = (pt.x as f32 / st.scale, pt.y as f32 / st.scale);
                if !st.ui.hot.iter().any(|r| r.contains(p))
                    && st.ui.drag.iter().any(|r| r.contains(p))
                {
                    return HTCAPTION as LRESULT;
                }
                return HTCLIENT as LRESULT;
            }
            WM_GETMINMAXINFO => {
                let mmi = &mut *(lp as *mut MINMAXINFO);
                mmi.ptMinTrackSize = POINT {
                    x: (st.min_size.0 * st.scale) as i32,
                    y: (st.min_size.1 * st.scale) as i32,
                };
            }
            WM_ERASEBKGND => return 1,
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let dc = BeginPaint(hwnd, &raw mut ps);
                let r = ps.rcPaint;
                BitBlt(
                    dc,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    st.memdc,
                    r.left,
                    r.top,
                    SRCCOPY,
                );
                EndPaint(hwnd, &raw const ps);
            }
            WM_SETCURSOR if (lp & 0xffff) as u32 == HTCLIENT => {
                let c = match st.ui.cursor {
                    Cursor::Text => IDC_IBEAM,
                    Cursor::Hand => IDC_HAND,
                    Cursor::NotAllowed => IDC_NO,
                    Cursor::Crosshair => IDC_CROSS,
                    Cursor::Move => IDC_SIZEALL,
                    Cursor::ResizeNwse => IDC_SIZENWSE,
                    Cursor::ResizeNesw => IDC_SIZENESW,
                    Cursor::Arrow => IDC_ARROW,
                };
                SetCursor(LoadCursorW(null_mut(), c));
                return 1;
            }
            WM_MOUSEMOVE => {
                if !st.tracking {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    TrackMouseEvent(&raw mut tme);
                    st.tracking = true;
                }
                st.ui.input.pointer = pointer;
                st.frame();
            }
            WM_MOUSELEAVE => {
                st.tracking = false;
                st.ui.input.pointer = (-1.0, -1.0);
                st.frame();
            }
            WM_MOUSEWHEEL => {
                // 120 units per notch; browsers scroll 100 px per notch at 100% zoom.
                st.ui.input.wheel -= ((wp >> 16) & 0xffff) as i16 as f32 / 120.0 * 100.0;
                st.frame();
            }
            WM_APP_WAKE => st.frame(),
            WM_APP_DIALOG => {
                if let Some(req) = st.ui.dialog_req.take() {
                    // One dialog at a time, like a modal one.
                    if !st.dialog_open {
                        st.dialog_open = true;
                        spawn_dialog(hwnd, req);
                    }
                    // The press that opened the dialog never sees its release; drop the stale button state.
                    st.ui.input.down = false;
                    st.ui.active = None;
                }
            }
            WM_APP_DIALOG_DONE => {
                let (key, paths) = *Box::from_raw(lp as *mut (String, Vec<String>));
                st.dialog_open = false;
                st.ui.dialog_done.insert(key, paths);
                st.frame();
            }
            WM_DROPFILES => {
                st.ui.dropped.extend(dropped_files(wp as _));
                st.frame();
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                st.ui.input.double = msg == WM_LBUTTONDBLCLK;
                st.ui.input.shift = GetKeyState(VK_SHIFT as i32) < 0;
                SetCapture(hwnd);
                st.ui.input.pointer = pointer;
                st.ui.input.down = true;
                st.ui.input.pressed = true;
                st.frame();
            }
            WM_LBUTTONUP => {
                ReleaseCapture();
                st.ui.input.pointer = pointer;
                st.ui.input.down = false;
                st.ui.input.released = true;
                st.frame();
            }
            WM_CHAR => {
                if let Some(c) = char::from_u32(wp as u32).filter(|c| !c.is_control()) {
                    st.ui.input.chars.push(c);
                    st.frame();
                }
            }
            WM_KEYDOWN => {
                let ctrl = GetKeyState(VK_CONTROL as i32) < 0;
                let key = match wp as u16 {
                    VK_LEFT => Key::Left,
                    VK_RIGHT => Key::Right,
                    VK_UP => Key::Up,
                    VK_DOWN => Key::Down,
                    VK_HOME => Key::Home,
                    VK_END => Key::End,
                    VK_RETURN => Key::Enter,
                    VK_BACK => Key::Backspace,
                    VK_DELETE => Key::Delete,
                    VK_A if ctrl => Key::SelectAll,
                    VK_C if ctrl => Key::Copy,
                    VK_X if ctrl => Key::Cut,
                    VK_V if ctrl => match get_clipboard(hwnd) {
                        Some(s) => Key::Paste(s),
                        None => return 0,
                    },
                    _ => return DefWindowProcW(hwnd, msg, wp, lp),
                };
                st.ui.input.shift = GetKeyState(VK_SHIFT as i32) < 0;
                st.ui.input.keys.push(key);
                st.frame();
            }
            WM_TIMER if wp == FRAME_TIMER => {
                KillTimer(hwnd, FRAME_TIMER);
                st.frame();
            }
            WM_DESTROY => PostQuitMessage(0),
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        0
    }
}

pub(crate) fn run(opts: &WindowOptions, app: Box<dyn App>) {
    run_dialog_child();
    // SAFETY: window creation and the message loop run on this thread, and every pointer passed
    // (class name, title, attribute values, `msg`) outlives its call.
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let inst = GetModuleHandleW(null_mut());
        let class = wide("lowui");
        let wc = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: inst,
            hIcon: null_mut(),
            hCursor: null_mut(),
            hbrBackground: null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class.as_ptr(),
        };
        RegisterClassW(&raw const wc);
        // Without WS_CAPTION, DWM draws no caption buttons into the glass; WS_THICKFRAME keeps resize, snap and the shadow.
        let style = if opts.decorations {
            WS_OVERLAPPEDWINDOW
        } else {
            WS_POPUP | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_SYSMENU
        };
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            wide(&opts.title).as_ptr(),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            800,
            600,
            null_mut(),
            null_mut(),
            inst,
            std::ptr::null(),
        );

        let dark: i32 = 1;
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE as _,
            (&raw const dark).cast(),
            4,
        );
        let backdrop = match opts.backdrop {
            Backdrop::None => DWMSBT_NONE,
            Backdrop::Mica => DWMSBT_MAINWINDOW,
            Backdrop::Acrylic => DWMSBT_TRANSIENTWINDOW,
        };
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE as _,
            (&raw const backdrop).cast(),
            4,
        );
        let m = MARGINS {
            cxLeftWidth: -1,
            cxRightWidth: -1,
            cyTopHeight: -1,
            cyBottomHeight: -1,
        };
        DwmExtendFrameIntoClientArea(hwnd, &raw const m);
        windows_sys::Win32::UI::Shell::DragAcceptFiles(hwnd, 1);

        // LOWUI_DPI simulates another display scale (e.g. 144 = 150%) for memory measurements.
        let dpi = std::env::var("LOWUI_DPI")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or_else(|| GetDpiForWindow(hwnd));
        crate::ui::set_window_handle(hwnd as isize);
        let st = State {
            hwnd,
            scale: dpi as f32 / 96.0,
            w: 0,
            h: 0,
            ui: Ui::new(),
            app,
            prev: Vec::new(),
            full: true,
            tracking: false,
            start: Instant::now(),
            memdc: null_mut(),
            dib: null_mut(),
            bits: null_mut(),
            stats: std::env::var("LOWUI_STATS").is_ok().then(Stats::default),
            cache: Cache::default(),
            decorations: opts.decorations,
            min_size: (opts.min_width, opts.min_height),
            dialog_open: false,
            pending_pos: None,
        };
        let win = Box::new(Window {
            state: RefCell::new(st),
            pending_size: Cell::new(None),
        });
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(win) as isize);
        let mut rc = RECT {
            left: 0,
            top: 0,
            right: (opts.width * dpi as f32 / 96.0) as i32,
            bottom: (opts.height * dpi as f32 / 96.0) as i32,
        };
        if opts.decorations {
            AdjustWindowRectExForDpi(&raw mut rc, WS_OVERLAPPEDWINDOW, 0, 0, dpi);
        }
        SetWindowPos(
            hwnd,
            null_mut(),
            0,
            0,
            rc.right - rc.left,
            rc.bottom - rc.top,
            SWP_NOZORDER | SWP_NOMOVE | SWP_FRAMECHANGED,
        );
        ShowWindow(hwnd, SW_SHOW);
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&raw mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&raw const msg);
            DispatchMessageW(&raw const msg);
        }
    }
}
