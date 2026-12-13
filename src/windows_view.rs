//! A host-owned Win32 parent embeds a child canvas and standard accessible
//! track bars/buttons. Subclassing preserves the system accessibility providers
//! while Direct2D paints the shared scene. All callbacks are on the UI thread.
#![allow(unsafe_op_in_unsafe_fn, clippy::missing_safety_doc)]
use crate::{
    editor::{BOXES, LFDraw},
    engine::LFDisplay,
    view_bridge::*,
};
use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
    panic::{AssertUnwindSafe, catch_unwind},
    ptr::null,
};
use windows::{
    Win32::{
        Foundation::*,
        Globalization::GetUserDefaultUILanguage,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Gdi::*,
        },
        UI::{
            Controls::*,
            Input::KeyboardAndMouse::*,
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
    core::{PCWSTR, Result, w},
};
use windows_numerics::Vector2;
// CommCtrl.h defines this as WM_USER. The binding omits the alias.
const TBM_GETPOS: u32 = WM_USER;
type Poll = extern "C" fn(*mut c_void);
struct Panel {
    poisoned: Cell<bool>,
    hwnd: HWND,
    model: *mut c_void,
    context: *mut c_void,
    poll: Cell<Option<Poll>>,
    scale: Cell<f64>,
    scroll: Cell<[i32; 2]>,
    children: Cell<[HWND; 11]>,
    last: RefCell<[String; 11]>,
    pressed: Cell<i32>,
    target: RefCell<Option<ID2D1HwndRenderTarget>>,
    d2d: ID2D1Factory,
    write: IDWriteFactory,
    ja: bool,
}
fn point(x: f64, y: f64) -> Vector2 {
    Vector2 {
        X: x as f32,
        Y: y as f32,
    }
}
fn color(c: u32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((c >> 16) & 255) as f32 / 255.,
        g: ((c >> 8) & 255) as f32 / 255.,
        b: (c & 255) as f32 / 255.,
        a: 1.,
    }
}
fn text(bytes: &[u8]) -> &str {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    std::str::from_utf8(&bytes[..end]).unwrap_or("")
}
impl Panel {
    unsafe fn paint(&self) -> Result<()> {
        let Ok(mut target) = self.target.try_borrow_mut() else {
            return Ok(());
        };
        if target.is_none() {
            let mut rect = RECT::default();
            GetClientRect(self.hwnd, &mut rect)?;
            let props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                hwnd: self.hwnd,
                pixelSize: D2D_SIZE_U {
                    width: rect.right.max(1) as u32,
                    height: rect.bottom.max(1) as u32,
                },
                ..Default::default()
            };
            *target = Some(
                self.d2d
                    .CreateHwndRenderTarget(&Default::default(), &props)?,
            );
        }
        let Some(canvas) = target.as_ref() else {
            return Ok(());
        };
        let scale = self.scale.get();
        let [dx, dy] = self.scroll.get();
        let mut raw = null();
        let n = lf_model_scene(self.model, &mut raw);
        if n <= 0 {
            return Ok(());
        }
        // Copy before any platform call that might request a nested paint.
        let scene = std::slice::from_raw_parts(raw, n as usize).to_vec();
        let brush = canvas.CreateSolidColorBrush(&color(0), None)?;
        canvas.SetDpi(96. * scale as f32, 96. * scale as f32);
        canvas.BeginDraw();
        for LFDraw {
            kind,
            color: c,
            end_color,
            style,
            x,
            y,
            w,
            h,
            r,
            size,
            text: bytes,
        } in scene
        {
            brush.SetColor(&color(c));
            let x = x - dx as f64 / scale;
            let y = y - dy as f64 / scale;
            let rect = D2D_RECT_F {
                left: x as f32,
                top: y as f32,
                right: (x + w) as f32,
                bottom: (y + h) as f32,
            };
            let rr = D2D1_ROUNDED_RECT {
                rect,
                radiusX: r as f32,
                radiusY: r as f32,
            };
            match kind {
                0 => {
                    if c != end_color {
                        let stops = [
                            D2D1_GRADIENT_STOP {
                                position: 0.,
                                color: color(c),
                            },
                            D2D1_GRADIENT_STOP {
                                position: 1.,
                                color: color(end_color),
                            },
                        ];
                        let grad = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                            startPoint: point(x, y),
                            endPoint: point(x, y + h),
                        };
                        if let Ok(s) = canvas.CreateGradientStopCollection(
                            &stops,
                            D2D1_GAMMA_2_2,
                            D2D1_EXTEND_MODE_CLAMP,
                        ) && let Ok(g) = canvas.CreateLinearGradientBrush(&grad, None, &s)
                        {
                            canvas.FillRoundedRectangle(&rr, &g);
                            continue;
                        }
                    }
                    canvas.FillRoundedRectangle(&rr, &brush)
                }
                1 => canvas.DrawLine(
                    point(x, y),
                    point(w - dx as f64 / scale, h - dy as f64 / scale),
                    &brush,
                    size as f32,
                    None,
                ),
                2 => {
                    let s: Vec<_> = text(&bytes).encode_utf16().collect();
                    let family = if style & 4 != 0 {
                        w!("Consolas")
                    } else if self.ja {
                        w!("Meiryo")
                    } else {
                        w!("Segoe UI")
                    };
                    let weight = if style & 8 != 0 {
                        DWRITE_FONT_WEIGHT_SEMI_BOLD
                    } else {
                        DWRITE_FONT_WEIGHT_NORMAL
                    };
                    let locale = if self.ja { w!("ja-JP") } else { w!("en-US") };
                    if let Ok(format) = self.write.CreateTextFormat(
                        family,
                        None,
                        weight,
                        DWRITE_FONT_STYLE_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        size as f32,
                        locale,
                    ) {
                        let (left, alignment) = match style & 3 {
                            1 => (x - 300., DWRITE_TEXT_ALIGNMENT_CENTER),
                            2 => (x - 600., DWRITE_TEXT_ALIGNMENT_TRAILING),
                            _ => (x, DWRITE_TEXT_ALIGNMENT_LEADING),
                        };
                        let _ = format.SetTextAlignment(alignment);
                        let _ = format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                        let bounds = D2D_RECT_F {
                            left: left as f32,
                            right: (left + 600.) as f32,
                            top: (y - 24.) as f32,
                            bottom: (y + 24.) as f32,
                        };
                        canvas.DrawText(
                            &s,
                            &format,
                            &bounds,
                            &brush,
                            D2D1_DRAW_TEXT_OPTIONS_NONE,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }
                3 => canvas.DrawRoundedRectangle(&rr, &brush, size as f32, None),
                4 => {
                    for i in 0..=12 {
                        let t = i as f64 / 12.;
                        canvas.DrawLine(
                            point(x - w * t, y + h * t),
                            point(x + w * t, y + h * t),
                            &brush,
                            1.3,
                            None,
                        )
                    }
                }
                _ => {}
            }
        }
        if let Err(e) = canvas.EndDraw(None, None) {
            *target = None;
            return Err(e);
        }
        Ok(())
    }
    unsafe fn action(&self, kind: u32, index: i32, x: f64, y: f64) {
        let fine = GetKeyState(VK_SHIFT.0 as i32) < 0;
        lf_model_input(self.model, kind, index, x, y, fine);
        let _ = InvalidateRect(Some(self.hwnd), None, false);
    }
    unsafe fn names(&self) {
        for (i, child) in self.children.get().into_iter().enumerate() {
            let mut access = std::mem::MaybeUninit::uninit();
            if lf_model_access(self.model, i as u32, access.as_mut_ptr()) != 0 {
                continue;
            }
            let a = access.assume_init();
            let name = format!("{} {}", text(&a.name), text(&a.description));
            if self.last.borrow()[i] == name {
                continue;
            }
            let wide: Vec<_> = name.encode_utf16().chain([0]).collect();
            self.last.borrow_mut()[i] = name;
            let _ = SetWindowTextW(child, PCWSTR(wide.as_ptr()));
            if i == 0 {
                SendMessageW(child, BM_SETCHECK, Some(WPARAM(a.value as usize)), None);
            } else if i < 9 && i % 2 == 1 {
                for (msg, v) in [
                    (TBM_SETRANGEMIN, a.minimum),
                    (TBM_SETRANGEMAX, a.maximum),
                    (TBM_SETPOS, a.value),
                ] {
                    SendMessageW(child, msg, None, Some(LPARAM((100. * v).round() as isize)));
                }
            }
        }
    }
    unsafe fn layout(&self, mut scroll: [i32; 2]) {
        let s = self.scale.get();
        for _ in 0..2 {
            let mut r = RECT::default();
            let _ = GetClientRect(self.hwnd, &mut r);
            for (axis, bar, span, total) in
                [(0, SB_HORZ, r.right, 760.), (1, SB_VERT, r.bottom, 488.)]
            {
                let extent = (total * s).round() as i32;
                scroll[axis] = scroll[axis].clamp(0, (extent - span).max(0));
                let info = SCROLLINFO {
                    cbSize: size_of::<SCROLLINFO>() as u32,
                    fMask: SIF_RANGE | SIF_PAGE | SIF_POS,
                    nMin: 0,
                    nMax: extent - 1,
                    nPage: span as u32,
                    nPos: scroll[axis],
                    ..Default::default()
                };
                SetScrollInfo(self.hwnd, bar, &info, true);
            }
        }
        self.scroll.set(scroll);
        for (i, h) in self.children.get().into_iter().enumerate() {
            let [x, y, w, hgt] = BOXES[i];
            let _ = MoveWindow(
                h,
                (x * s).round() as i32 - scroll[0],
                (y * s).round() as i32 - scroll[1],
                (w * s).round() as i32,
                (hgt * s).round() as i32,
                false,
            );
        }
        if let Ok(mut t) = self.target.try_borrow_mut() {
            *t = None
        }
        let _ = InvalidateRect(Some(self.hwnd), None, false);
    }
    unsafe fn reveal(&self, i: usize) {
        let [x, y, w, h] = BOXES[i];
        let mut r = RECT::default();
        let _ = GetClientRect(self.hwnd, &mut r);
        let mut pos = self.scroll.get();
        let s = self.scale.get();
        for (j, a, b, len) in [(0, x, w, r.right), (1, y, h, r.bottom)] {
            pos[j] = pos[j]
                .max(((a + b) * s).ceil() as i32 - len)
                .min((a * s) as i32);
        }
        if pos != self.scroll.get() {
            self.layout(pos)
        }
    }
}
// SAFETY: SetWindowSubclass binds the stable Box address for each native
// child. DestroyWindow releases the subclasses before the Box is reclaimed.
unsafe extern "system" fn window(
    h: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    catch_unwind(AssertUnwindSafe(|| unsafe {
        let p = &*(data as *const Panel);
        if p.poisoned.get() && msg != WM_NCDESTROY {
            return DefSubclassProc(h, msg, w, l);
        }
        let index = id as i32;
        let done = LRESULT(0);
        match msg {
            WM_NCDESTROY => {
                let _ = RemoveWindowSubclass(h, Some(window), id);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let _ = BeginPaint(h, &mut ps);
                if h == p.hwnd {
                    let _ = p.paint();
                }
                let _ = EndPaint(h, &ps);
                return done;
            }
            WM_TIMER if h == p.hwnd => {
                if let Some(f) = p.poll.get() {
                    f(p.context)
                }
                p.names();
                let _ = InvalidateRect(Some(h), None, false);
                return done;
            }
            WM_HSCROLL | WM_VSCROLL if h == p.hwnd => {
                if l.0 == 0 {
                    let mut v = p.scroll.get();
                    let i = usize::from(msg == WM_VSCROLL);
                    let step = match w.0 & 65535 {
                        0 => -20,
                        1 => 20,
                        2 => -120,
                        3 => 120,
                        4 | 5 => (w.0 >> 16) as i32 - v[i],
                        _ => 0,
                    };
                    v[i] += step;
                    p.layout(v)
                } else if let Some(i) = p
                    .children
                    .get()
                    .iter()
                    .position(|child| child.0 as isize == l.0)
                {
                    let x = SendMessageW(HWND(l.0 as *mut c_void), TBM_GETPOS, None, None).0 as i32;
                    p.action(12, i as i32, x as f64 / 100., 0.);
                    p.action(4, i as i32, 0., 0.)
                }
                return done;
            }
            WM_SETFOCUS if id < 9 => {
                p.action(0, index, 0., 0.);
                p.reveal(id);
            }
            WM_KILLFOCUS | WM_CAPTURECHANGED | WM_CANCELMODE if id < 9 => {
                p.pressed.set(-1);
                p.action(if msg == WM_KILLFOCUS { 0 } else { 4 }, -1, 0., 0.);
            }
            WM_GETDLGCODE if id < 9 => return LRESULT((DLGC_WANTARROWS | DLGC_WANTTAB) as isize),
            BM_CLICK if id < 9 => {
                p.action(3, index, 0., 0.);
                return done;
            }
            WM_LBUTTONDOWN | WM_MOUSEMOVE | WM_LBUTTONUP if id < 9 => {
                let px = l.0 as i16 as i32;
                let py = (l.0 >> 16) as i16 as i32;
                let [a, b, width, height] = BOXES[id];
                let s = p.scale.get();
                let x = px as f64 / s;
                let y = py as f64 / s;
                if msg == WM_LBUTTONDOWN {
                    let _ = SetFocus(Some(h));
                    let _ = SetCapture(h);
                    p.pressed.set(index);
                    p.action(1, index, x + a, y + b)
                } else if p.pressed.get() == index {
                    if msg == WM_MOUSEMOVE {
                        p.action(2, index, x + a, y + b)
                    } else {
                        if x >= 0. && x < width && y >= 0. && y < height {
                            p.action(3, index, 0., 0.)
                        }
                        p.action(4, index, 0., 0.);
                        p.pressed.set(-1);
                        let _ = ReleaseCapture();
                    }
                }
                return done;
            }
            WM_KEYDOWN | WM_KEYUP
                if id < 9
                    && GetKeyState(VK_CONTROL.0 as i32) >= 0
                    && GetKeyState(VK_MENU.0 as i32) >= 0 =>
            {
                let key = VIRTUAL_KEY(w.0 as u16);
                if key == VK_TAB {
                    if msg == WM_KEYDOWN {
                        let back = GetKeyState(VK_SHIFT.0 as i32) < 0;
                        let target = if (back && id == 0) || (!back && id == 8) {
                            GetParent(p.hwnd)
                                .and_then(|parent| GetNextDlgTabItem(parent, Some(h), back))
                                .ok()
                        } else {
                            Some(p.children.get()[if back { id - 1 } else { id + 1 }])
                        };
                        if let Some(next) = target {
                            let _ = SetFocus(Some(next));
                        }
                    }
                    return done;
                }
                let action = match key {
                    VK_ESCAPE if p.pressed.get() == index => 5,
                    VK_SPACE | VK_RETURN if id.is_multiple_of(2) => 3,
                    VK_RIGHT | VK_UP => 6,
                    VK_LEFT | VK_DOWN => 7,
                    VK_PRIOR => 8,
                    VK_NEXT => 9,
                    VK_HOME => 10,
                    VK_END => 11,
                    _ => 0,
                };
                if action != 0 {
                    if action == 5 {
                        p.action(5, index, 0., 0.);
                        p.pressed.set(-1);
                        let _ = ReleaseCapture();
                    } else if msg == WM_KEYUP {
                        if action == 3 && p.pressed.get() == index {
                            p.action(3, index, 0., 0.)
                        }
                        p.action(4, index, 0., 0.);
                        p.pressed.set(-1);
                    } else if action == 3 {
                        p.pressed.set(index)
                    } else {
                        p.action(action, index, 0., 0.)
                    }
                    return done;
                }
            }
            _ => {}
        }
        DefSubclassProc(h, msg, w, l)
    }))
    .unwrap_or_else(|_| {
        (*(data as *const Panel)).poisoned.set(true);
        LRESULT(0)
    })
}
unsafe fn mount(parent: HWND, s: f64, locale: u32, sink: *const LFSink) -> Result<*mut c_void> {
    let d2d = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
    let write = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
    InitCommonControlsEx(&INITCOMMONCONTROLSEX {
        dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_BAR_CLASSES,
    })
    .ok()?;
    let hwnd = CreateWindowExW(
        WS_EX_CONTROLPARENT,
        w!("STATIC"),
        w!("Live Formant"),
        WS_CHILD | WS_VISIBLE,
        0,
        0,
        (760. * s).round() as i32,
        (488. * s).round() as i32,
        Some(parent),
        None,
        None,
        None,
    )?;
    let model = lf_model_create(locale, sink);
    if model.is_null() {
        let _ = DestroyWindow(hwnd);
        return Err(windows::core::Error::from_thread());
    }
    let p = Box::new(Panel {
        poisoned: Cell::new(false),
        hwnd,
        model,
        context: (*sink).context,
        poll: Cell::new(None),
        scale: Cell::new(s),
        scroll: Cell::new([0, 0]),
        children: Cell::new([HWND::default(); 11]),
        last: RefCell::new(Default::default()),
        pressed: Cell::new(-1),
        target: RefCell::new(None),
        d2d,
        write,
        ja: locale == 1,
    });
    let addr = (&*p as *const Panel) as usize;
    let create = || -> Result<()> {
        SetWindowSubclass(hwnd, Some(window), 11, addr).ok()?;
        let mut children = p.children.get();
        for (i, child) in children.iter_mut().enumerate() {
            let class = if i >= 9 {
                w!("STATIC")
            } else if i % 2 == 1 {
                TRACKBAR_CLASSW
            } else {
                w!("BUTTON")
            };
            let mut style = WS_CHILD | WS_VISIBLE;
            if i < 9 {
                style |= WS_TABSTOP
            }
            if i == 0 {
                style |= WINDOW_STYLE(BS_AUTOCHECKBOX as u32)
            }
            *child = CreateWindowExW(
                WS_EX_TRANSPARENT,
                class,
                w!(""),
                style,
                0,
                0,
                0,
                0,
                Some(hwnd),
                None,
                None,
                None,
            )?;
            SetWindowSubclass(*child, Some(window), i, addr).ok()?;
        }
        p.children.set(children);
        p.layout([0, 0]);
        p.names();
        let mut animate = 1i32;
        let _ = SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut animate).cast()),
            Default::default(),
        );
        if SetTimer(Some(hwnd), 1, if animate == 0 { 100 } else { 34 }, None) == 0 {
            return Err(windows::core::Error::from_thread());
        }
        Ok(())
    };
    if let Err(e) = create() {
        let _ = DestroyWindow(hwnd);
        lf_model_destroy(model);
        return Err(e);
    }
    Ok(Box::into_raw(p).cast())
}
unsafe fn guard_view<T>(view: *mut c_void, failure: T, f: impl FnOnce() -> T) -> T {
    let Some(p) = view.cast::<Panel>().as_ref() else {
        return failure;
    };
    if !p.poisoned.get() {
        if let Ok(v) = catch_unwind(AssertUnwindSafe(f)) {
            return v;
        }
        p.poisoned.set(true);
    }
    failure
}
#[unsafe(no_mangle)]
pub extern "C" fn lf_locale() -> u32 {
    unsafe { u32::from(GetUserDefaultUILanguage() & 1023 == 17) }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lf_view_create(
    parent: *mut c_void,
    scale: f64,
    locale: u32,
    sink: *const LFSink,
    out: *mut *mut c_void,
) -> i32 {
    crate::boundary(-6, || {
        if parent.is_null() || sink.is_null() || out.is_null() || !(0.5..=8.).contains(&scale) {
            return -1;
        }
        match mount(HWND(parent), scale, locale, sink) {
            Ok(p) => {
                out.write(p);
                0
            }
            Err(_) => -5,
        }
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lf_view_destroy(view: *mut c_void) -> i32 {
    crate::boundary(-6, || {
        if view.is_null() {
            return -1;
        }
        let panel = Box::from_raw(view.cast::<Panel>());
        let _ = KillTimer(Some(panel.hwnd), 1);
        panel.poll.set(None);
        let _ = DestroyWindow(panel.hwnd);
        lf_model_destroy(panel.model);
        0
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lf_view_resize(view: *mut c_void, w: u32, h: u32, scale: f64) -> i32 {
    guard_view(view, -6, || {
        let Some(p) = view.cast::<Panel>().as_ref() else {
            return -1;
        };
        if !(1..=32768).contains(&w) || !(1..=32768).contains(&h) || !(0.5..=8.).contains(&scale) {
            return -1;
        }
        if MoveWindow(p.hwnd, 0, 0, w as i32, h as i32, false).is_err() {
            return -1;
        }
        p.scale.set(scale);
        p.layout([0, 0]);
        0
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lf_view_visible(view: *mut c_void, visible: bool) -> i32 {
    guard_view(view, -6, || {
        let Some(p) = view.cast::<Panel>().as_ref() else {
            return -1;
        };
        let _ = ShowWindow(p.hwnd, if visible { SW_SHOWNA } else { SW_HIDE });
        0
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lf_view_sync(
    view: *mut c_void,
    v: *const f64,
    d: *const LFDisplay,
) -> i32 {
    guard_view(view, -6, || {
        let Some(p) = view.cast::<Panel>().as_ref() else {
            return -1;
        };
        lf_model_sync(p.model, v, d)
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lf_view_stream(view: *mut c_void, state: u32) -> i32 {
    guard_view(view, -6, || {
        let Some(p) = view.cast::<Panel>().as_ref() else {
            return -1;
        };
        if state > 3 {
            return -1;
        }
        lf_model_stream(p.model, state)
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lf_view_watch(view: *mut c_void, f: Poll) {
    guard_view(view, (), || {
        if let Some(p) = view.cast::<Panel>().as_ref() {
            p.poll.set(Some(f))
        }
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lf_view_rejected(view: *mut c_void) {
    guard_view(view, (), || {
        if let Some(p) = view.cast::<Panel>().as_ref() {
            lf_model_stream(p.model, 4);
        }
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lf_view_recall(view: *mut c_void) {
    guard_view(view, (), || {
        if let Some(p) = view.cast::<Panel>().as_ref() {
            p.action(4, -1, 0., 0.)
        }
    })
}
