//! Dialog „Datenquelle“ und der einmalige Dialog beim ersten Start. Beide
//! zeigen, was gefunden wurde (Netzteil am USB, Afterburner), und lassen die
//! Quelle wählen. Gebaut wie der Einstellungsdialog (Speichervorlage,
//! Steuerelemente in `WM_INITDIALOG`).

use crate::dlg_theme;
use crate::dlg_tip::DlgTips;
use crate::i18n::t;
use crate::settings_dlg::{ctl, get_check, place, set_check, template, wide, BS_DEFPUSHBUTTON, BS_PUSHBUTTON, CBS_DROPDOWNLIST, CB_ADDSTRING, CB_GETCURSEL, CB_SETCURSEL, SS_LEFT};
use crate::source::{hid, mahm::MahmSource, PsuSource, Reading, SourceMode, SOURCE_MODES};
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::HFONT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

const BS_AUTORADIOBUTTON: u32 = 0x9;

const ID_MODE0: i32 = 100; // drei Auswahlknöpfe in der Reihenfolge von `SOURCE_MODES`
const ID_RATE: i32 = 110;
const ID_WARN: i32 = 111;
const ID_RETRY: i32 = 112;
const TIP_AB: i32 = 120; // nur Tooltip

const DLG_W: i16 = 280;
/// Ergebnis von `EndDialog`
const R_OK: isize = 1;
const R_RETRY: isize = 2;

/// Was beim Öffnen des Dialogs gefunden wurde.
#[derive(Clone, Copy, PartialEq)]
pub struct Found {
    /// Modellname des Netzteils am USB
    pub psu: Option<&'static str>,
    /// Afterburner: 0 = liefert PSU-Werte, 1 = läuft ohne, 2 = läuft nicht
    /// (Index in `Texts::src_ab_states`)
    pub ab: usize,
}

impl Found {
    /// Sieht nach, ohne etwas ans Netzteil zu senden. `mahm_name`: Name der
    /// Afterburner-Section (abweichend nur in Testinstanzen).
    pub fn detect(mahm_name: &str) -> Found {
        let ab = match MahmSource::new(mahm_name).poll() {
            Reading::Data(_) => 0,
            Reading::NoPsu | Reading::NoValues | Reading::Stalled => 1,
            _ => 2,
        };
        Found { psu: hid::find_model(), ab }
    }

    fn nothing(&self) -> bool {
        self.psu.is_none() && self.ab != 0
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// Aus dem Menü: Quelle und Rate ändern
    Edit,
    /// Erster Start mit mindestens einer Quelle
    Welcome,
    /// Erster Start, nichts gefunden: Hinweise statt Auswahl
    NotFound,
}

struct Ctx {
    kind: Kind,
    found: Found,
    mode: SourceMode,
    rate: u8,
    tips: DlgTips,
}

unsafe fn tip_text(_dlg: HWND, id: i32) -> Option<String> {
    match id {
        ID_RATE => Some(t().src_rate_tip.into()),
        TIP_AB => Some(t().src_ab_tip.into()),
        _ => None,
    }
}

unsafe fn selected_mode(dlg: HWND) -> SourceMode {
    SOURCE_MODES.into_iter().enumerate().find(|(i, _)| get_check(dlg, ID_MODE0 + *i as i32)).map_or(SourceMode::Auto, |(_, m)| m)
}

/// Die Warnung gilt nur für „immer direkt“, während Afterburner mitliest.
unsafe fn update_warning(dlg: HWND, found: &Found) {
    let on = found.ab == 0 && selected_mode(dlg) == SourceMode::Hid;
    if let Ok(h) = GetDlgItem(dlg, ID_WARN) {
        let _ = ShowWindow(h, if on { SW_SHOW } else { SW_HIDE });
    }
}

/// Legt die Steuerelemente an und liefert die Höhe (Dialogeinheiten).
unsafe fn init(dlg: HWND, f: HFONT, ctx: &mut Ctx) -> i32 {
    let tx = t();
    let st = w!("STATIC");
    let bt = w!("BUTTON");
    let inner = DLG_W as i32 - 14;
    let mut y = 7;
    if ctx.kind == Kind::Welcome {
        ctl(dlg, f, st, tx.src_welcome_intro, SS_LEFT, 7, y, inner, 9, -1);
        y += 15;
    }
    // Was gefunden wurde
    let psu = ctx.found.psu.unwrap_or(tx.src_not_found);
    for (label, state) in [(tx.src_psu, psu), (tx.src_ab, tx.src_ab_states[ctx.found.ab])] {
        ctl(dlg, f, st, label, SS_LEFT, 7, y, 70, 9, -1);
        ctl(dlg, f, st, state, SS_LEFT, 80, y, inner - 73, 9, -1);
        y += 12;
    }
    if ctx.found.ab == 1 {
        ctx.tips.add(7, y - 13, inner, 12, TIP_AB);
    }
    y += 5;

    if ctx.kind == Kind::NotFound {
        ctl(dlg, f, st, tx.src_check, SS_LEFT, 7, y, inner, 9, -1);
        y += 12;
        ctl(dlg, f, st, tx.src_checks, SS_LEFT, 13, y, inner - 6, 34, -1);
        y += 38;
        ctl(dlg, f, st, tx.src_searching, SS_LEFT, 7, y, inner, 17, -1);
        y += 24;
        ctl(dlg, f, bt, tx.src_retry, BS_PUSHBUTTON | WS_TABSTOP.0, DLG_W as i32 - 137, y, 64, 14, ID_RETRY);
        ctl(dlg, f, bt, tx.src_close, BS_DEFPUSHBUTTON | WS_TABSTOP.0, DLG_W as i32 - 67, y, 60, 14, IDOK.0);
        return y + 21;
    }

    // Die drei Betriebsarten mit je einer Erläuterung
    for (i, (name, note)) in tx.src_modes.iter().zip(tx.src_mode_notes).enumerate() {
        let style = BS_AUTORADIOBUTTON | if i == 0 { WS_GROUP.0 | WS_TABSTOP.0 } else { 0 };
        ctl(dlg, f, bt, name, style, 7, y, inner, 10, ID_MODE0 + i as i32);
        y += 11;
        ctl(dlg, f, st, note, SS_LEFT, 19, y, inner - 12, 17, -1);
        y += 21;
    }
    let cur = SOURCE_MODES.iter().position(|m| *m == ctx.mode).unwrap_or(0);
    set_check(dlg, ID_MODE0 + cur as i32, true);
    y += 2;

    if ctx.kind == Kind::Edit {
        ctl(dlg, f, st, tx.src_rate, SS_LEFT | WS_GROUP.0, 7, y + 2, 130, 9, -1);
        ctx.tips.add(7, y, 169, 14, ID_RATE);
        // Höhe inkl. aufgeklappter Liste
        let cb = ctl(dlg, f, w!("COMBOBOX"), "", CBS_DROPDOWNLIST | WS_TABSTOP.0, 140, y, 36, 60, ID_RATE);
        for r in hid::RATES {
            let s = wide(&r.to_string());
            SendMessageW(cb, CB_ADDSTRING, WPARAM(0), LPARAM(s.as_ptr() as isize));
        }
        let sel = hid::RATES.iter().position(|r| *r == ctx.rate).unwrap_or(1);
        SendMessageW(cb, CB_SETCURSEL, WPARAM(sel), LPARAM(0));
        y += 19;
    }
    ctl(dlg, f, st, tx.src_readonly, SS_LEFT, 7, y, inner, 17, -1);
    y += 21;
    if ctx.kind == Kind::Edit {
        ctl(dlg, f, st, tx.src_warn, SS_LEFT, 7, y, inner, 26, ID_WARN);
        y += 30;
        update_warning(dlg, &ctx.found);
        ctl(dlg, f, bt, "OK", BS_DEFPUSHBUTTON | WS_GROUP.0 | WS_TABSTOP.0, DLG_W as i32 - 117, y, 52, 14, IDOK.0);
        ctl(dlg, f, bt, tx.btn_cancel, BS_PUSHBUTTON | WS_TABSTOP.0, DLG_W as i32 - 59, y, 52, 14, IDCANCEL.0);
    } else {
        ctl(dlg, f, st, tx.src_later, SS_LEFT, 7, y, inner, 9, -1);
        y += 16;
        ctl(dlg, f, bt, tx.src_start, BS_DEFPUSHBUTTON | WS_GROUP.0 | WS_TABSTOP.0, DLG_W as i32 - 67, y, 60, 14, IDOK.0);
    }
    y + 21
}

/// Dialog auf die Höhe seines Inhalts bringen und neu platzieren.
unsafe fn fit(dlg: HWND, height: i32) {
    let mut r = RECT { left: 0, top: 0, right: DLG_W as i32, bottom: height };
    let _ = MapDialogRect(dlg, &mut r);
    let style = WINDOW_STYLE(GetWindowLongW(dlg, GWL_STYLE) as u32);
    let ex = WINDOW_EX_STYLE(GetWindowLongW(dlg, GWL_EXSTYLE) as u32);
    let _ = AdjustWindowRectEx(&mut r, style, false, ex);
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    place(dlg, w, h);
}

unsafe extern "system" fn dlg_proc(dlg: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    if let Some(r) = dlg_theme::handle(msg, wp, lp) {
        return r;
    }
    let ctx = GetWindowLongPtrW(dlg, GWLP_USERDATA) as *mut Ctx;
    if !ctx.is_null() {
        (*ctx).tips.handle(dlg, msg, wp, lp);
    }
    match msg {
        WM_INITDIALOG => {
            let ctx = &mut *(lp.0 as *mut Ctx);
            SetWindowLongPtrW(dlg, GWLP_USERDATA, lp.0);
            let font = HFONT(SendMessageW(dlg, WM_GETFONT, WPARAM(0), LPARAM(0)).0 as _);
            let h = init(dlg, font, ctx);
            ctx.tips.set_size(DLG_W as i32, h);
            fit(dlg, h);
            dlg_theme::apply(dlg);
            1 // Fokus auf das erste Element mit Tabstopp
        }
        WM_COMMAND => {
            let ctx = &mut *(GetWindowLongPtrW(dlg, GWLP_USERDATA) as *mut Ctx);
            let id = (wp.0 & 0xFFFF) as i32;
            match id {
                x if x == IDOK.0 => {
                    if ctx.kind != Kind::NotFound {
                        ctx.mode = selected_mode(dlg);
                    }
                    if ctx.kind == Kind::Edit {
                        let i = SendDlgItemMessageW(dlg, ID_RATE, CB_GETCURSEL, WPARAM(0), LPARAM(0)).0;
                        ctx.rate = hid::RATES.get(i as usize).copied().unwrap_or(hid::DEFAULT_RATE);
                    }
                    let _ = EndDialog(dlg, R_OK);
                }
                x if x == IDCANCEL.0 => {
                    let _ = EndDialog(dlg, 0);
                }
                ID_RETRY => {
                    let _ = EndDialog(dlg, R_RETRY);
                }
                x if (ID_MODE0..ID_MODE0 + 3).contains(&x) => update_warning(dlg, &ctx.found),
                _ => return 0,
            }
            1
        }
        _ => 0,
    }
}

unsafe fn run(owner: HWND, ctx: &mut Ctx) -> isize {
    let title = if ctx.kind == Kind::Edit { t().src_title } else { t().src_welcome_title };
    // Die Höhe setzt `fit`, sobald der Inhalt angelegt ist.
    let tpl = template(title, DLG_W, 100);
    DialogBoxIndirectParamW(
        GetModuleHandleW(None).map(|m| HINSTANCE(m.0)).unwrap_or_default(),
        tpl.as_ptr() as *const DLGTEMPLATE,
        owner,
        Some(dlg_proc),
        LPARAM(ctx as *mut Ctx as isize),
    )
}

/// Dialog aus dem Menü. Liefert Quelle und Rate bei OK.
pub fn edit(owner: HWND, mode: SourceMode, rate: u8, mahm_name: &str) -> Option<(SourceMode, u8)> {
    let mut ctx = Ctx { kind: Kind::Edit, found: Found::detect(mahm_name), mode, rate, tips: DlgTips::new(tip_text) };
    (unsafe { run(owner, &mut ctx) } == R_OK).then_some((ctx.mode, ctx.rate))
}

/// Dialog beim ersten Start. Liefert die gewählte Quelle; ohne Auswahl
/// (nichts gefunden, Dialog geschlossen) bleibt es bei „automatisch“.
pub fn welcome(owner: HWND, mahm_name: &str) -> SourceMode {
    loop {
        let found = Found::detect(mahm_name);
        let kind = if found.nothing() { Kind::NotFound } else { Kind::Welcome };
        let mut ctx = Ctx { kind, found, mode: SourceMode::Auto, rate: hid::DEFAULT_RATE, tips: DlgTips::new(tip_text) };
        match unsafe { run(owner, &mut ctx) } {
            R_RETRY => continue,
            R_OK => return ctx.mode,
            _ => return SourceMode::Auto,
        }
    }
}
