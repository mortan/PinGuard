//! Dunkles Aussehen der Dialoge, passend zum Hauptfenster. Texte, Eingabe-
//! und Listenfelder bekommen ihre Farben über `WM_CTLCOLOR*`; Knöpfe,
//! Kästchen, Auswahlknöpfe, Gruppenrahmen und das Auswahlfeld zeichnen sich
//! nicht in fremden Farben, deshalb übernimmt hier eine eigene
//! Fensterprozedur ihr `WM_PAINT`. Verhalten (Tastatur, Standardknopf,
//! Gruppen) bleibt das der Standard-Steuerelemente.
//!
//! Benutzung: `apply` am Ende von `WM_INITDIALOG`, `handle` am Anfang der
//! Dialogprozedur. `dark_menus` stellt einmal beim Start die Menüs um.

use crate::render::Backbuffer;
use std::sync::OnceLock;
use windows::core::{w, PCSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::GdiPlus::*;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, IsWindowEnabled};
use windows::Win32::UI::WindowsAndMessaging::*;

// Farben als RGB, abgestimmt auf `render.rs`.
const BG: u32 = 0x1A1D23;
const FIELD: u32 = 0x272B33;
const HOT: u32 = 0x343943;
const PRESSED: u32 = 0x1F2329;
const BORDER: u32 = 0x4A505C;
const BORDER_OFF: u32 = 0x343841;
const TEXT: u32 = 0xF0F0F0;
const MUTED: u32 = 0x8A909C;
const DISABLED: u32 = 0x6A7080;
const ACCENT: u32 = 0x4FC3F7;
/// Fensterrahmen wie beim Hauptfenster (COLORREF)
const FRAME: u32 = 0x00302A26;

// Werte aus WinUser.h / CommCtrl.h
const BS_TYPEMASK: u32 = 0xF;
const BST_CHECKED: u32 = 0x1;
const BST_PUSHED: u32 = 0x4;
const BST_HOT: u32 = 0x200;
const UISF_HIDEFOCUS: isize = 0x1;
const WM_MOUSELEAVE: u32 = 0x02A3;

type Proc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

fn cr(c: u32) -> COLORREF {
    COLORREF((c >> 16) & 0xFF | c & 0xFF00 | (c & 0xFF) << 16)
}

/// Pinsel für `WM_CTLCOLOR*` (0 = Dialog, 1 = Feld). Sie müssen die Antwort
/// überleben und bleiben deshalb bis zum Programmende bestehen.
fn brush(i: usize) -> isize {
    static B: OnceLock<[isize; 2]> = OnceLock::new();
    B.get_or_init(|| unsafe { [CreateSolidBrush(cr(BG)).0 as isize, CreateSolidBrush(cr(FIELD)).0 as isize] })[i]
}

unsafe fn fill(dc: HDC, r: RECT, c: u32) {
    SetDCBrushColor(dc, cr(c));
    FillRect(dc, &r, HBRUSH(GetStockObject(DC_BRUSH).0));
}

/// Rahmen der Stärke `w` innen an `r`; liefert das Innere.
unsafe fn frame(dc: HDC, r: RECT, w: i32, c: u32) -> RECT {
    let i = RECT { left: r.left + w, top: r.top + w, right: r.right - w, bottom: r.bottom - w };
    fill(dc, RECT { bottom: i.top, ..r }, c);
    fill(dc, RECT { top: i.bottom, ..r }, c);
    fill(dc, RECT { right: i.left, top: i.top, bottom: i.bottom, ..r }, c);
    fill(dc, RECT { left: i.right, top: i.top, bottom: i.bottom, ..r }, c);
    i
}

/// Geglättete Formen (Haken, Kreise, Pfeil) über GDI+, das der Renderer des
/// Hauptfensters bereits gestartet hat. Läuft es nicht, fehlen nur sie.
struct Shapes(*mut GpGraphics);

impl Shapes {
    unsafe fn new(dc: HDC) -> Option<Shapes> {
        // Im Speicherbild müssen die GDI-Flächen fertig sein, bevor GDI+ darüber zeichnet.
        let _ = GdiFlush();
        let mut g: *mut GpGraphics = std::ptr::null_mut();
        if GdipCreateFromHDC(dc, &mut g).0 != 0 {
            return None;
        }
        GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
        GdipSetPixelOffsetMode(g, PixelOffsetModeHalf);
        Some(Shapes(g))
    }

    unsafe fn disc(&self, cx: f32, cy: f32, r: f32, c: u32) {
        let mut b: *mut GpSolidFill = std::ptr::null_mut();
        GdipCreateSolidFill(0xFF00_0000 | c, &mut b);
        GdipFillEllipse(self.0, b as *mut GpBrush, cx - r, cy - r, 2.0 * r, 2.0 * r);
        GdipDeleteBrush(b as *mut GpBrush);
    }

    unsafe fn lines(&self, pts: &[(f32, f32)], width: f32, c: u32) {
        let p: Vec<PointF> = pts.iter().map(|(x, y)| PointF { X: *x, Y: *y }).collect();
        let mut pen: *mut GpPen = std::ptr::null_mut();
        GdipCreatePen1(0xFF00_0000 | c, width, UnitPixel, &mut pen);
        GdipDrawLines(self.0, pen, p.as_ptr(), p.len() as i32);
        GdipDeletePen(pen);
    }
}

impl Drop for Shapes {
    fn drop(&mut self) {
        unsafe {
            GdipDeleteGraphics(self.0);
        }
    }
}

/// Was die Zeichenroutinen von einem Steuerelement brauchen.
struct Ctl {
    dc: HDC,
    rc: RECT,
    /// Pixel je 96-dpi-Pixel, in 1/96
    dpi: i32,
    enabled: bool,
    text: Vec<u16>,
    old_font: HGDIOBJ,
}

impl Ctl {
    unsafe fn new(h: HWND, dc: HDC) -> Ctl {
        let mut rc = RECT::default();
        let _ = GetClientRect(h, &mut rc);
        let mut buf = [0u16; 160];
        let n = GetWindowTextW(h, &mut buf) as usize;
        let font = HFONT(SendMessageW(h, WM_GETFONT, WPARAM(0), LPARAM(0)).0 as _);
        let old_font = SelectObject(dc, font);
        SetBkMode(dc, TRANSPARENT);
        Ctl { dc, rc, dpi: GetDpiForWindow(h) as i32, enabled: IsWindowEnabled(h).as_bool(), text: buf[..n].to_vec(), old_font }
    }

    fn px(&self, v: i32) -> i32 {
        ((v * self.dpi + 48) / 96).max(1)
    }

    unsafe fn text(&mut self, text: &[u16], mut r: RECT, format: DRAW_TEXT_FORMAT, c: u32) {
        SetTextColor(self.dc, cr(c));
        let mut t = text.to_vec();
        DrawTextW(self.dc, &mut t, &mut r, format | DT_SINGLELINE | DT_NOPREFIX);
    }

    unsafe fn text_width(&self, text: &[u16]) -> i32 {
        let mut s = SIZE::default();
        let _ = GetTextExtentPoint32W(self.dc, text, &mut s);
        s.cx
    }
}

impl Drop for Ctl {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old_font);
        }
    }
}

/// Tastaturfokus sichtbar? Windows blendet ihn aus, bis die Tastatur benutzt wird.
unsafe fn shows_focus(h: HWND) -> bool {
    GetFocus() == h && SendMessageW(h, WM_QUERYUISTATE, WPARAM(0), LPARAM(0)).0 & UISF_HIDEFOCUS == 0
}

unsafe fn paint_button(h: HWND, dc: HDC) {
    let mut c = Ctl::new(h, dc);
    let kind = GetWindowLongW(h, GWL_STYLE) as u32 & BS_TYPEMASK;
    let state = SendMessageW(h, BM_GETSTATE, WPARAM(0), LPARAM(0)).0 as u32;
    let hot = c.enabled && state & BST_HOT != 0;
    let focus = shows_focus(h);
    let label = if c.enabled { TEXT } else { DISABLED };
    let text = std::mem::take(&mut c.text);
    match kind {
        // Druckknopf (1 = Standardknopf)
        0 | 1 => {
            let face = match (c.enabled, state & BST_PUSHED != 0, hot) {
                (false, ..) => BG,
                (_, true, _) => PRESSED,
                (_, _, true) => HOT,
                _ => FIELD,
            };
            let edge = match c.enabled {
                false => BORDER_OFF,
                true if kind == 1 || focus => ACCENT,
                true => BORDER,
            };
            let inner = frame(dc, c.rc, c.px(1), edge);
            fill(dc, inner, face);
            c.text(&text, inner, DT_CENTER | DT_VCENTER, label);
        }
        // Gruppenrahmen: Linie auf halber Texthöhe, Titel links darüber
        7 => {
            let mut s = SIZE::default();
            let _ = GetTextExtentPoint32W(dc, &text, &mut s);
            frame(dc, RECT { top: s.cy / 2, ..c.rc }, c.px(1), BORDER_OFF);
            let x = c.px(9);
            let cap = RECT { left: x - c.px(3), top: 0, right: x + s.cx + c.px(3), bottom: s.cy };
            fill(dc, cap, BG);
            c.text(&text, RECT { left: x, ..cap }, DT_LEFT | DT_TOP, MUTED);
        }
        // Kästchen (2, 3) und Auswahlknopf (4, 9)
        _ => {
            let round = kind == 4 || kind == 9;
            let checked = state & BST_CHECKED != 0;
            let s = c.px(13).min(c.rc.bottom);
            let top = (c.rc.bottom - s) / 2;
            let mark = RECT { left: 0, top, right: s, bottom: top + s };
            fill(dc, c.rc, BG);
            let (edge, face) = match (c.enabled, checked) {
                (true, true) => (ACCENT, ACCENT),
                (true, false) => (if hot { MUTED } else { BORDER }, if state & BST_PUSHED != 0 { PRESSED } else { FIELD }),
                (false, true) => (BORDER, BORDER),
                (false, false) => (BORDER_OFF, BG),
            };
            let (sf, tf) = (s as f32, top as f32);
            let shapes = Shapes::new(dc);
            if round {
                if let Some(g) = &shapes {
                    g.disc(sf / 2.0, tf + sf / 2.0, sf / 2.0, edge);
                    g.disc(sf / 2.0, tf + sf / 2.0, sf / 2.0 - c.px(1) as f32, face);
                    if checked {
                        g.disc(sf / 2.0, tf + sf / 2.0, sf * 0.2, BG);
                    }
                }
            } else {
                fill(dc, frame(dc, mark, c.px(1), edge), face);
                if let (true, Some(g)) = (checked, &shapes) {
                    let p = |x: f32, y: f32| (x * sf, tf + y * sf);
                    g.lines(&[p(0.24, 0.52), p(0.43, 0.70), p(0.77, 0.30)], sf * 0.13, BG);
                }
            }
            drop(shapes);
            let mut focus_rc = c.rc;
            // Ein Feld, das kaum breiter ist als sein Kästchen, hat keine
            // sichtbare Beschriftung (sein Text ist nur der Name für
            // Bildschirmleser); der Fokusrahmen umschließt dann das Feld.
            if !text.is_empty() && s + c.px(12) <= c.rc.right {
                let left = s + c.px(4);
                let w = c.text_width(&text);
                c.text(&text, RECT { left, ..c.rc }, DT_LEFT | DT_VCENTER, label);
                focus_rc = RECT { left: left - c.px(1), right: (left + w + c.px(1)).min(c.rc.right), ..c.rc };
            }
            if focus {
                SetTextColor(dc, cr(0xFFFFFF));
                SetBkColor(dc, cr(0));
                let _ = DrawFocusRect(dc, &focus_rc);
            }
        }
    }
}

/// Auswahlfeld (`CBS_DROPDOWNLIST`): Feld mit dem gewählten Eintrag und Pfeil.
unsafe fn paint_combo(h: HWND, dc: HDC) {
    let mut c = Ctl::new(h, dc);
    let edge = match c.enabled {
        false => BORDER_OFF,
        true if GetFocus() == h => ACCENT,
        true => BORDER,
    };
    let inner = frame(dc, c.rc, c.px(1), edge);
    fill(dc, inner, if c.enabled { FIELD } else { BG });
    let sel = SendMessageW(h, CB_GETCURSEL, WPARAM(0), LPARAM(0)).0;
    let mut buf = [0u16; 160];
    if sel >= 0 && (SendMessageW(h, CB_GETLBTEXTLEN, WPARAM(sel as usize), LPARAM(0)).0 as usize) < buf.len() {
        let n = SendMessageW(h, CB_GETLBTEXT, WPARAM(sel as usize), LPARAM(buf.as_mut_ptr() as isize)).0.max(0) as usize;
        let r = RECT { left: inner.left + c.px(5), right: inner.right - c.px(18), ..inner };
        c.text(&buf[..n], r, DT_LEFT | DT_VCENTER, if c.enabled { TEXT } else { DISABLED });
    }
    if let Some(g) = Shapes::new(dc) {
        let k = c.dpi as f32 / 96.0;
        let (x, y) = (c.rc.right as f32 - 10.0 * k, c.rc.bottom as f32 / 2.0);
        g.lines(&[(x - 3.5 * k, y - 1.75 * k), (x, y + 1.75 * k), (x + 3.5 * k, y - 1.75 * k)], 1.2 * k, MUTED);
    }
}

/// Rand eines Eingabefelds (der Bereich von `WS_EX_CLIENTEDGE`): außen eine
/// Linie, der Rest in der Farbe des Felds.
unsafe fn paint_edit_frame(h: HWND) {
    let (mut wr, mut cl) = (RECT::default(), RECT::default());
    let _ = GetWindowRect(h, &mut wr);
    let _ = GetClientRect(h, &mut cl);
    let r = RECT { left: 0, top: 0, right: wr.right - wr.left, bottom: wr.bottom - wr.top };
    let edge = (r.right - cl.right) / 2;
    let line = ((GetDpiForWindow(h) as i32 + 48) / 96).clamp(1, edge.max(1));
    let enabled = IsWindowEnabled(h).as_bool();
    let color = match enabled {
        false => BORDER_OFF,
        true if GetFocus() == h => ACCENT,
        true => BORDER,
    };
    let dc = GetWindowDC(h);
    let inner = frame(dc, r, line, color);
    if edge > line {
        frame(dc, inner, edge - line, if enabled { FIELD } else { BG });
    }
    ReleaseDC(h, dc);
}

/// Ursprüngliche Fensterprozedur; `hook` legt sie in `GWLP_USERDATA` ab.
unsafe fn base(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let old: WNDPROC = std::mem::transmute(GetWindowLongPtrW(h, GWLP_USERDATA));
    CallWindowProcW(old, h, msg, wp, lp)
}

unsafe fn hook(h: HWND, proc: Proc) {
    let old = SetWindowLongPtrW(h, GWLP_WNDPROC, proc as usize as isize);
    SetWindowLongPtrW(h, GWLP_USERDATA, old);
}

/// Erst im Speicher zeichnen, dann in einem Zug kopieren: Direkt gezeichnet
/// wäre beim Überfahren kurz der leere Hintergrund zu sehen (Flackern).
unsafe fn paint_buffered(h: HWND, dc: HDC, paint: unsafe fn(HWND, HDC)) {
    // Ein Gruppenrahmen füllt seine Fläche nicht; eine Kopie würde die
    // Elemente darin überdecken. (Auswahlfelder haben hier Werte bis 3.)
    let group = GetWindowLongW(h, GWL_STYLE) as u32 & BS_TYPEMASK == 7;
    let mut rc = RECT::default();
    let _ = GetClientRect(h, &mut rc);
    let buffer = if group { None } else { Backbuffer::new(dc, rc.right, rc.bottom) };
    match buffer {
        Some(b) => {
            paint(h, b.dc);
            let _ = BitBlt(dc, 0, 0, rc.right, rc.bottom, b.dc, 0, 0, SRCCOPY);
        }
        None => paint(h, dc),
    }
}

/// `WM_PAINT` und Verwandte durch `paint` ersetzen. `None`: nicht behandelt.
unsafe fn paint_msg(h: HWND, msg: u32, wp: WPARAM, paint: unsafe fn(HWND, HDC)) -> Option<LRESULT> {
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            paint_buffered(h, dc, paint);
            let _ = EndPaint(h, &ps);
            Some(LRESULT(0))
        }
        WM_PRINTCLIENT => {
            paint(h, HDC(wp.0 as _));
            Some(LRESULT(0))
        }
        WM_ERASEBKGND => Some(LRESULT(1)),
        _ => None,
    }
}

/// Nach der Standardbehandlung neu zeichnen lassen: Zustandswechsel, bei
/// denen das Steuerelement sonst selbst (hell) zeichnen würde.
unsafe fn then_redraw(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let r = base(h, msg, wp, lp);
    let _ = InvalidateRect(h, None, false);
    r
}

unsafe extern "system" fn button_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(r) = paint_msg(h, msg, wp, paint_button) {
        return r;
    }
    match msg {
        BM_SETSTATE | BM_SETCHECK | BM_SETSTYLE | WM_SETFOCUS | WM_KILLFOCUS | WM_ENABLE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_KEYDOWN | WM_KEYUP | WM_UPDATEUISTATE
        | WM_SETTEXT => then_redraw(h, msg, wp, lp),
        // Die Maus bewegt sich oft: nur zeichnen, wenn sie den Knopf betritt oder verlässt.
        WM_MOUSEMOVE | WM_MOUSELEAVE => {
            let hot = |h| base(h, BM_GETSTATE, WPARAM(0), LPARAM(0)).0 as u32 & BST_HOT;
            let before = hot(h);
            let r = base(h, msg, wp, lp);
            if hot(h) != before {
                let _ = InvalidateRect(h, None, false);
            }
            r
        }
        _ => base(h, msg, wp, lp),
    }
}

unsafe extern "system" fn combo_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(r) = paint_msg(h, msg, wp, paint_combo) {
        return r;
    }
    match msg {
        CB_SETCURSEL | WM_SETFOCUS | WM_KILLFOCUS | WM_ENABLE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_KEYDOWN | WM_MOUSEWHEEL => then_redraw(h, msg, wp, lp),
        _ => base(h, msg, wp, lp),
    }
}

unsafe extern "system" fn edit_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NCPAINT => {
            paint_edit_frame(h);
            LRESULT(0)
        }
        WM_SETFOCUS | WM_KILLFOCUS | WM_ENABLE => {
            let r = base(h, msg, wp, lp);
            paint_edit_frame(h);
            r
        }
        _ => base(h, msg, wp, lp),
    }
}

/// Dunkle Titelleiste und eigene Zeichnung für alle Steuerelemente, die der
/// Dialog bis hierhin angelegt hat.
pub unsafe fn apply(dlg: HWND) {
    let dark: BOOL = TRUE;
    let _ = DwmSetWindowAttribute(dlg, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as _, 4);
    let _ = DwmSetWindowAttribute(dlg, DWMWA_BORDER_COLOR, &FRAME as *const _ as _, 4);
    let mut next = GetWindow(dlg, GW_CHILD);
    while let Result::Ok(h) = next {
        if h.is_invalid() {
            break;
        }
        let mut name = [0u16; 16];
        let n = GetClassNameW(h, &mut name) as usize;
        match String::from_utf16_lossy(&name[..n]).to_ascii_lowercase().as_str() {
            "button" => hook(h, button_proc),
            "combobox" => hook(h, combo_proc),
            "edit" => hook(h, edit_proc),
            _ => {}
        }
        next = GetWindow(h, GW_HWNDNEXT);
    }
}

/// Kontextmenü und Systemmenü dunkel, unabhängig vom Farbmodus von Windows.
/// Menüs zeichnet Windows selbst; dafür gibt es nur zwei nicht dokumentierte
/// Funktionen in uxtheme.dll (Ordinal 135 `SetPreferredAppMode`, 136
/// `FlushMenuThemes`), die es in dieser Form ab Windows 10 1903 gibt. Davor
/// und wenn sie fehlen, bleiben die Menüs hell.
pub unsafe fn dark_menus() {
    #[link(name = "ntdll")]
    extern "system" {
        fn RtlGetVersion(info: *mut OSVERSIONINFOW) -> i32;
    }
    const FORCE_DARK: i32 = 2;
    // `GetVersionExW` meldet ohne passendes Manifest Windows 8.
    let mut v = OSVERSIONINFOW { dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32, ..Default::default() };
    if RtlGetVersion(&mut v) != 0 || v.dwMajorVersion < 10 || v.dwBuildNumber < 18362 {
        return;
    }
    let Result::Ok(ux) = LoadLibraryExW(w!("uxtheme.dll"), HANDLE::default(), LOAD_LIBRARY_SEARCH_SYSTEM32) else { return };
    let ordinal = |n: usize| GetProcAddress(ux, PCSTR(n as *const u8));
    if let (Some(set_mode), Some(flush)) = (ordinal(135), ordinal(136)) {
        let set_mode: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(set_mode);
        let flush: unsafe extern "system" fn() = std::mem::transmute(flush);
        set_mode(FORCE_DARK);
        flush();
    }
}

/// Farben für den Dialog und seine Steuerelemente. Liefert den Rückgabewert
/// der Dialogprozedur, wenn die Nachricht hier erledigt ist.
pub unsafe fn handle(msg: u32, wp: WPARAM, lp: LPARAM) -> Option<isize> {
    let dc = HDC(wp.0 as _);
    match msg {
        WM_CTLCOLORDLG => Some(brush(0)),
        // auch gesperrte Eingabefelder; deren Schrift graut Windows selbst aus
        WM_CTLCOLORSTATIC => {
            SetTextColor(dc, cr(TEXT));
            SetBkColor(dc, cr(BG));
            Some(brush(0))
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            SetTextColor(dc, cr(TEXT));
            SetBkColor(dc, cr(FIELD));
            Some(brush(1))
        }
        // Meldung eines Steuerelements (Auswahl, Klick): Zustand kann sich
        // geändert haben, ohne dass es eine der Nachrichten oben bekam.
        WM_COMMAND if lp.0 != 0 => {
            let _ = InvalidateRect(HWND(lp.0 as _), None, false);
            None
        }
        _ => None,
    }
}
