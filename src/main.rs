//! PinGuard – kompakter 12V-2x6-/PSU-Monitor für das MSI MPG Ai1300TS.
//!
//! Win32-Fenster ohne Rahmen, GDI/GDI+-Zeichnen nur bei neuen Daten.
//! Aufruf: `pinguard.exe [--mock] [--topmost] [--minimized] [--source M]`
//!   --mock       Fake-Daten statt Afterburner (--mock2: beide Stecker belegt)
//!   --topmost    immer im Vordergrund (wird auch über das Kontextmenü gemerkt)
//!   --minimized  minimiert starten (Autostart mit „Minimiert starten“)
//!   --source M   Datenquelle für diesen Lauf: auto, hid oder mahm (sonst aus der INI)

// Mit dem Feature `sim` (Test-Simulator, nicht im Release-Build) als
// Konsolenprogramm, damit der Simulator ausgeben und Eingaben lesen kann.
#![cfg_attr(not(feature = "sim"), windows_subsystem = "windows")]

mod autostart;
mod dlg_theme;
mod dlg_tip;
mod events;
mod i18n;
mod model;
mod render;
mod settings;
mod settings_dlg;
mod sound;
mod source;
mod source_dlg;
mod tip;
mod tray;

use i18n::{Lang, LangPref};
use model::Monitor;
use render::{Renderer, Skin, View};
use settings::Settings;
use source::{auto::AutoSource, hid::HidSource, mahm::MahmSource, mock::MockSource, PsuSource, Reading, SourceMode};

use windows::core::{w, Result, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{IsWindowEnabled, TrackMouseEvent, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::*;

const TIMER_ID: usize = 1;
const TIMER_TIP: usize = 2;
// Werte aus WinUser.h
const WM_NCMOUSELEAVE: u32 = 0x02A2;
const WM_MOUSELEAVE: u32 = 0x02A3;
const CMD_RESET_PEAKS: usize = 1;
const CMD_RESET_FAULTS: usize = 2;
const CMD_TOPMOST: usize = 3;
const CMD_EXIT: usize = 4;
const CMD_SETTINGS: usize = 5;
/// Sprache: Auto, Deutsch, English (zusammenhängend, für `CheckMenuRadioItem`)
const CMD_LANG0: usize = 6;
const LANG_PREFS: [LangPref; 3] = [LangPref::Auto, LangPref::De, LangPref::En];
const CMD_LOG_RECORD: usize = 10;
const CMD_LOG_OPEN: usize = 11;
const CMD_TRAY: usize = 12;
const CMD_AUTOSTART: usize = 13;
const CMD_MINIMAL: usize = 14;
const CMD_AUTOSTART_MIN: usize = 15;
const CMD_CLOSE_TRAY: usize = 16;
const CMD_SOURCE: usize = 17;
/// Dialog des ersten Starts; gepostet, damit er erst erscheint, wenn das
/// Fenster steht und die Nachrichtenschleife läuft.
const WM_WELCOME: u32 = WM_APP + 3;
/// Wirklich beenden (Menü „Beenden“), unabhängig von „Schließen in den
/// Infobereich“. Gepostet, damit das Fenster nicht mitten in `show_menu`
/// zerstört wird (`App` wird in WM_DESTROY freigegeben).
const WM_EXIT: u32 = WM_APP + 2;
/// Skins in der Reihenfolge von `render::SKINS` (zusammenhängend, für
/// `CheckMenuRadioItem`)
const CMD_SKIN0: usize = 20;
const CLASS: PCWSTR = w!("PinGuardWindow");
/// Solange ein Alarm mit Ton aktiv ist, wiederholt sich der Ton in diesem
/// Abstand, bis ein Klick auf den Status ihn quittiert.
const SOUND_REPEAT_MS: u64 = 30_000;

struct App {
    source: Box<dyn PsuSource>,
    reading: Reading,
    monitor: Monitor,
    renderer: Renderer,
    settings: Settings,
    minimized: bool,
    tip: tip::Tip,
    /// Bereich (`Hint::id`) unter der Maus und die Stelle in Basiskoordinaten.
    tip_region: Option<u32>,
    tip_base: (f32, f32),
    tray: tray::Tray,
    /// Registrierte Nachricht `TaskbarCreated` (Explorer neu gestartet)
    taskbar_msg: u32,
    /// Skin oder Ansicht wurden gewechselt, während das Fenster minimiert
    /// war: beim Wiederherstellen die Größe aus `settings.rect` übernehmen.
    resize_on_restore: bool,
    /// Name der Afterburner-Section (abweichend nur in Testinstanzen)
    mahm_name: String,
    /// Die Quelle steht durch die Aufrufparameter fest (`--mock`,
    /// `--source`, `--mahm-name`) und lässt sich nicht umstellen.
    source_locked: bool,
    /// Simulierte Daten (`--mock`): nichts davon gehört ins Ereignis-Log.
    mock: bool,
    /// Zeitpunkt des letzten Alarmtons (für die Wiederholung)
    beep_at: u64,
    /// Der laufende Alarm ist quittiert: kein Ton mehr bis zum nächsten
    /// neuen Alarm.
    beep_acked: bool,
}

/// Baut die Datenquelle für eine Betriebsart.
fn build_source(mode: SourceMode, rate: u8, mahm_name: &str) -> Box<dyn PsuSource> {
    match mode {
        SourceMode::Auto => Box::new(AutoSource::new(MahmSource::new(mahm_name), HidSource::new(rate))),
        SourceMode::Hid => Box::new(HidSource::new(rate)),
        SourceMode::Mahm => Box::new(MahmSource::new(mahm_name)),
    }
}

impl App {
    /// Quelle und Rate übernehmen, speichern und sofort damit abfragen.
    fn set_source(&mut self, hwnd: HWND, mode: SourceMode, rate: u8) {
        self.settings.source = mode;
        self.settings.hid_rate = rate;
        self.save_rect(hwnd);
        self.settings.save();
        self.source = build_source(mode, rate, &self.mahm_name);
        unsafe {
            SetTimer(hwnd, TIMER_ID, self.source.period_ms(), None);
        }
        self.tick(hwnd);
    }

    fn tick(&mut self, hwnd: HWND) {
        let r = self.source.poll();
        let changed = r != self.reading;
        if changed {
            self.reading = r;
            let raised = self.update_monitor();
            self.log_events(raised);
            self.signal(hwnd, raised);
        }
        self.repeat_sound();
        // Verlauf je Sekunde aufnehmen, auch wenn sich nichts ändert (die
        // Kurve wandert weiter); neu zeichnen nur, wenn sie zu sehen ist.
        let snap = match &self.reading {
            Reading::Data(s) => Some(s),
            _ => None,
        };
        let moved = self.monitor.record_power(now_ms() / 1000, snap) && self.settings.config.shows(model::Metric::History);
        if changed || moved {
            self.invalidate(hwnd);
        }
        // Zurückgestellten Text des Tray-Symbols nachholen.
        if self.tray.due(now_ms()) {
            self.sync_tray();
        }
        // Sichtbaren Tooltip auch ohne neue Daten nachführen (Dauer eines
        // aktiven Alarms läuft weiter); ohne Tooltip kostet das nichts.
        self.tip_refresh(hwnd);
    }

    fn hint_at(&self, bx: f32, by: f32) -> Option<render::Hint> {
        if let Some(b) = self.button_at(bx, by) {
            let tx = i18n::t();
            let text = match b {
                render::WinButton::Minimize if self.settings.tray => tx.btn_minimize_tray,
                render::WinButton::Minimize => tx.btn_minimize,
                render::WinButton::Close if self.closes_to_tray() => tx.btn_close_tray,
                render::WinButton::Close => tx.btn_close,
                render::WinButton::View if self.settings.minimal => tx.btn_full,
                render::WinButton::View => tx.btn_minimal,
            };
            return Some(render::Hint { id: 400 + b as u32, text: text.to_string() });
        }
        let view = View { reading: &self.reading, monitor: &self.monitor, config: &self.settings.config, source_name: self.source.name(), now_ms: now_ms(), mean_legend: self.renderer.mean_legend, minimal: self.renderer.minimal, skin: self.renderer.skin };
        render::hint_at(bx, by, &view)
    }

    /// Fensterknopf an dieser Stelle, falls die Knöpfe gerade zu sehen sind.
    fn button_at(&self, bx: f32, by: f32) -> Option<render::WinButton> {
        if self.renderer.chrome.shown {
            render::button_at(bx, by, self.renderer.skin, self.renderer.minimal)
        } else {
            None
        }
    }

    /// Fensterknöpfe ein-/ausblenden und den Knopf unter der Maus
    /// hervorheben; zeichnet nur bei einer Änderung neu.
    fn update_chrome(&mut self, hwnd: HWND) {
        let chrome = match self.cursor(hwnd) {
            Some((_, (bx, by))) => render::Chrome { shown: true, hot: render::button_at(bx, by, self.renderer.skin, self.renderer.minimal) },
            None => render::Chrome::default(),
        };
        if chrome != self.renderer.chrome {
            self.renderer.chrome = chrome;
            if !self.minimized {
                unsafe {
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
        }
    }

    /// Mauszeiger (Bildschirm- und Basiskoordinaten), falls er über dem
    /// sichtbaren Teil des Fensters steht.
    fn cursor(&self, hwnd: HWND) -> Option<(POINT, (f32, f32))> {
        unsafe {
            let mut pt = POINT::default();
            GetCursorPos(&mut pt).ok()?;
            if WindowFromPoint(pt) != hwnd {
                return None;
            }
            let mut c = pt;
            let _ = ScreenToClient(hwnd, &mut c);
            Some((pt, self.renderer.to_base(c.x, c.y)))
        }
    }

    /// Mausbewegung: Tooltip nach kurzer Verzögerung; ist schon einer zu
    /// sehen, wechselt er sofort zum neuen Bereich.
    fn tip_move(&mut self, hwnd: HWND, nonclient: bool) {
        unsafe {
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: if nonclient { TME_LEAVE | TME_NONCLIENT } else { TME_LEAVE },
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            let _ = TrackMouseEvent(&mut tme);
            let Some((screen, (bx, by))) = self.cursor(hwnd) else { return self.tip_leave(hwnd) };
            let hint = self.hint_at(bx, by);
            let id = hint.as_ref().map(|h| h.id);
            if id == self.tip_region {
                return;
            }
            self.tip_region = id;
            self.tip_base = (bx, by);
            match hint {
                Some(h) if self.tip.visible => self.tip.show(&h.text, screen, GetDpiForWindow(hwnd)),
                Some(_) => {
                    SetTimer(hwnd, TIMER_TIP, tip::DELAY_MS, None);
                }
                None => self.tip_cancel(hwnd),
            }
        }
    }

    fn tip_timer(&mut self, hwnd: HWND) {
        unsafe {
            let _ = KillTimer(hwnd, TIMER_TIP);
            let Some((screen, (bx, by))) = self.cursor(hwnd) else { return };
            if let Some(h) = self.hint_at(bx, by).filter(|h| Some(h.id) == self.tip_region) {
                self.tip_base = (bx, by);
                self.tip.show(&h.text, screen, GetDpiForWindow(hwnd));
            }
        }
    }

    /// Text eines sichtbaren Tooltips an neue Daten anpassen.
    fn tip_refresh(&mut self, hwnd: HWND) {
        if !self.tip.visible {
            return;
        }
        match self.hint_at(self.tip_base.0, self.tip_base.1) {
            Some(h) if Some(h.id) == self.tip_region => self.tip.update(&h.text, unsafe { GetDpiForWindow(hwnd) }),
            _ => self.tip_cancel(hwnd),
        }
    }

    /// Tooltip ausblenden; der Bereich bleibt gemerkt, damit er erst nach
    /// einem Bereichswechsel wieder erscheint (z. B. nach einem Klick).
    fn tip_cancel(&mut self, hwnd: HWND) {
        unsafe {
            let _ = KillTimer(hwnd, TIMER_TIP);
        }
        self.tip.hide();
    }

    /// Maus hat das Fenster verlassen.
    fn tip_leave(&mut self, hwnd: HWND) {
        self.tip_region = None;
        self.tip_cancel(hwnd);
    }

    /// Wertet den aktuellen Stand mit der aktuellen Konfiguration aus.
    fn update_monitor(&mut self) -> [bool; model::FAULT_COUNT] {
        let snap = match &self.reading {
            Reading::Data(s) => Some(s),
            _ => None,
        };
        self.monitor.update_at(snap, &self.settings.config, now())
    }

    /// Neu aufgetretene Alarme ins Ereignis-Log (falls eingeschaltet).
    fn log_events(&self, raised: [bool; model::FAULT_COUNT]) {
        if self.mock || !self.settings.event_log || !raised.iter().any(|r| *r) {
            return;
        }
        let snap = match &self.reading {
            Reading::Data(s) => Some(s),
            _ => None,
        };
        let at = now().local;
        let cause = self.reading.cause_key();
        let lines: Vec<String> = model::FAULTS.iter().filter(|f| raised[**f as usize]).map(|f| events::line(&at, *f, cause, snap)).collect();
        events::log(&lines);
    }

    /// Ton bzw. Fenster nach vorne für neu aufgetretene Alarme.
    fn signal(&mut self, hwnd: HWND, raised: [bool; model::FAULT_COUNT]) {
        let cfg = &self.settings.config;
        let any = |pick: fn(&model::AlarmCfg) -> bool| raised.iter().zip(&cfg.alarms).any(|(r, a)| *r && pick(a));
        unsafe {
            if any(|a| a.sound) {
                sound::play();
                self.beep_at = now_ms();
                self.beep_acked = false;
            }
            if any(|a| a.show) {
                // Auch aus dem Infobereich: dort ist das Fenster minimiert
                // und zusätzlich ausgeblendet.
                if IsIconic(hwnd).as_bool() || !IsWindowVisible(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                }
                // Nach vorne, ohne dem Spiel den Fokus zu nehmen.
                if !self.settings.topmost {
                    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
                    let _ = SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, flags);
                    let _ = SetWindowPos(hwnd, HWND_NOTOPMOST, 0, 0, 0, 0, flags);
                }
                let fi = FLASHWINFO {
                    cbSize: std::mem::size_of::<FLASHWINFO>() as u32,
                    hwnd,
                    dwFlags: FLASHW_ALL | FLASHW_TIMERNOFG,
                    uCount: 0,
                    dwTimeout: 0,
                };
                let _ = FlashWindowEx(&fi);
            }
        }
    }

    /// Ton wiederholen, solange ein Alarm mit Ton ansteht und nicht
    /// quittiert ist: ein einzelner Ton geht im Spiel leicht unter.
    fn repeat_sound(&mut self) {
        if self.beep_acked || !self.monitor.sounding(&self.settings.config) {
            return;
        }
        let now = now_ms();
        if now.saturating_sub(self.beep_at) >= SOUND_REPEAT_MS {
            sound::play();
            self.beep_at = now;
        }
    }

    /// Klick auf den Status bzw. Menü: gehaltene Alarme zurücksetzen und
    /// den Ton eines noch aktiven Alarms quittieren.
    fn acknowledge(&mut self, hwnd: HWND) {
        self.monitor.clear_faults();
        self.beep_acked = true;
        self.invalidate(hwnd);
    }

    /// Tray-Symbol an Zustand und Option anpassen (setzt nur bei Änderung).
    fn sync_tray(&mut self) {
        if !self.settings.tray {
            self.tray.remove();
            return;
        }
        let snap = match &self.reading {
            Reading::Data(s) => Some(s),
            _ => None,
        };
        let status = self.monitor.status(snap, &self.settings.config);
        let view = View { reading: &self.reading, monitor: &self.monitor, config: &self.settings.config, source_name: self.source.name(), now_ms: now_ms(), mean_legend: self.renderer.mean_legend, minimal: self.renderer.minimal, skin: self.renderer.skin };
        let tip = render::tray_tip(&view);
        self.tray.set(status, &tip, now_ms());
    }

    /// Schließt das Fenster nur in den Infobereich (Option an und das
    /// Tray-Symbol ist eingeschaltet)?
    fn closes_to_tray(&self) -> bool {
        self.settings.tray && self.settings.close_to_tray
    }

    /// Minimieren; mit Tray-Option blendet WM_SIZE das Fenster zusätzlich
    /// aus der Taskleiste aus (nur wenn das Symbol eingetragen ist).
    fn minimize(&mut self, hwnd: HWND) {
        // Knöpfe ausblenden: beim Minimieren kommt kein Verlassen-Ereignis mehr.
        self.renderer.chrome = render::Chrome::default();
        self.tip_leave(hwnd);
        unsafe {
            let _ = ShowWindow(hwnd, SW_MINIMIZE);
        }
    }

    /// Wirklich beenden: Position sichern, Fenster zerstören.
    fn exit(&mut self, hwnd: HWND) {
        self.save_rect(hwnd);
        self.settings.save();
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }

    /// Fenster aus Taskleiste/Infobereich wiederherstellen und nach vorne holen.
    fn restore(&mut self, hwnd: HWND) {
        unsafe {
            if IsIconic(hwnd).as_bool() || !IsWindowVisible(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(hwnd);
        }
    }

    /// Nach einer Zustandsänderung: neu zeichnen (falls sichtbar) und das
    /// Tray-Symbol nachführen.
    fn invalidate(&mut self, hwnd: HWND) {
        self.sync_tray();
        if !self.minimized {
            unsafe {
                let _ = InvalidateRect(hwnd, None, false);
            }
        }
    }

    /// Zwischen voller und Minimalansicht umschalten.
    fn set_minimal(&mut self, hwnd: HWND, minimal: bool) {
        self.set_view(hwnd, self.settings.skin, minimal);
    }

    /// Skin und Ansicht einstellen. Die Ecke oben links und der Maßstab
    /// (Pixel je Basiseinheit) bleiben, Breite und Höhe folgen dem
    /// Basisraster der neuen Ansicht; bei gleicher Basishöhe bleibt also die
    /// Höhe.
    fn set_view(&mut self, hwnd: HWND, skin: Skin, minimal: bool) {
        let (_, old_h) = render::base_size(self.settings.skin, self.settings.minimal);
        let (bw, bh) = render::base_size(skin, minimal);
        self.settings.skin = skin;
        self.settings.minimal = minimal;
        self.renderer.skin = skin;
        self.renderer.minimal = minimal;
        self.tip_leave(hwnd);
        let size = |h: i32| {
            let k = h as f32 / old_h;
            ((k * bw).round() as i32, (k * bh).round() as i32)
        };
        unsafe {
            let mut r = RECT::default();
            if IsIconic(hwnd).as_bool() {
                // Minimiert: nur die gemerkte Größe umrechnen, das Fenster
                // folgt beim Wiederherstellen (WM_SIZE).
                if let Some((x, y, _, h)) = self.settings.rect {
                    let (w, h) = size(h);
                    self.settings.rect = Some((x, y, w, h));
                    self.resize_on_restore = true;
                }
            } else if GetWindowRect(hwnd, &mut r).is_ok() {
                let (w, h) = size(r.bottom - r.top);
                let _ = SetWindowPos(hwnd, None, r.left, r.top, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            apply_shape(hwnd, skin, minimal, true);
            let _ = InvalidateRect(hwnd, None, false);
        }
        self.save_rect(hwnd);
        self.settings.save();
    }

    fn save_rect(&mut self, hwnd: HWND) {
        unsafe {
            if IsIconic(hwnd).as_bool() {
                return;
            }
            let mut r = RECT::default();
            if GetWindowRect(hwnd, &mut r).is_ok() {
                self.settings.rect = Some((r.left, r.top, r.right - r.left, r.bottom - r.top));
            }
        }
    }
}

/// Monotone Zeit in Millisekunden (Zeitquelle für das Modell).
fn now_ms() -> u64 {
    unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }
}

/// Zeitpunkt für das Modell: monotone Zeit und lokale Uhrzeit.
fn now() -> model::Now {
    let st = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    let local = model::LocalTime {
        year: st.wYear,
        month: st.wMonth as u8,
        day: st.wDay as u8,
        hour: st.wHour as u8,
        minute: st.wMinute as u8,
        second: st.wSecond as u8,
    };
    model::Now { ms: now_ms(), local }
}

fn client_size(hwnd: HWND) -> (u32, u32) {
    let mut r = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut r);
    }
    ((r.right - r.left).max(0) as u32, (r.bottom - r.top).max(0) as u32)
}

fn lparam_point(lp: LPARAM) -> POINT {
    POINT { x: (lp.0 & 0xFFFF) as i16 as i32, y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32 }
}

unsafe fn app<'a>(hwnd: HWND) -> Option<&'a mut App> {
    let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut App;
    p.as_mut()
}

fn in_status(app: &App, x: i32, y: i32) -> bool {
    let (bx, by) = app.renderer.to_base(x, y);
    if app.button_at(bx, by).is_some() {
        return true;
    }
    let view = View { reading: &app.reading, monitor: &app.monitor, config: &app.settings.config, source_name: app.source.name(), now_ms: now_ms(), mean_legend: app.renderer.mean_legend, minimal: app.renderer.minimal, skin: app.renderer.skin };
    render::clears_at(bx, by, &view)
}

/// Fensterform des Skins: Skins mit schrägen Ecken bekommen eine Region
/// (damit entfallen Rundung, Rahmen und Schatten von Windows), die übrigen
/// die abgerundeten Ecken von Windows 11. `corners`: auch die Eckenvorgabe
/// setzen (beim Start und beim Wechsel), sonst nur die Region an die
/// aktuelle Fenstergröße anpassen.
unsafe fn apply_shape(hwnd: HWND, skin: Skin, minimal: bool, corners: bool) {
    let shape = render::window_shape(skin, minimal);
    if corners {
        let pref = if shape.is_empty() { DWMWCP_ROUND } else { DWMWCP_DONOTROUND };
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &pref as *const _ as _, 4);
        if shape.is_empty() {
            SetWindowRgn(hwnd, None, true);
        }
    }
    let mut r = RECT::default();
    if shape.is_empty() || IsIconic(hwnd).as_bool() || GetWindowRect(hwnd, &mut r).is_err() {
        return;
    }
    // Die ganze Fensterfläche ist Client (WM_NCCALCSIZE): Region in
    // Fensterkoordinaten, skaliert wie das Layout.
    let (bw, bh) = render::base_size(skin, minimal);
    let (kx, ky) = ((r.right - r.left) as f32 / bw, (r.bottom - r.top) as f32 / bh);
    let pts: Vec<POINT> = shape.iter().map(|(x, y)| POINT { x: (x * kx).round() as i32, y: (y * ky).round() as i32 }).collect();
    // Das Fenster übernimmt die Region und gibt sie selbst frei.
    SetWindowRgn(hwnd, CreatePolygonRgn(&pts, WINDING), true);
}

/// Sprache der Oberfläche nach Windows-Anzeigesprache.
fn system_lang() -> Lang {
    Lang::from_langid(unsafe { GetUserDefaultUILanguage() })
}

/// Stellt die Sprache der Oberfläche nach der Nutzerwahl ein.
fn apply_lang(pref: LangPref) {
    i18n::set_lang(pref.resolve(system_lang()));
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe fn append(menu: HMENU, flags: MENU_ITEM_FLAGS, id: usize, text: &str) {
    let t = wide(text);
    let _ = AppendMenuW(menu, flags, id, PCWSTR(t.as_ptr()));
}

fn checked(on: bool) -> MENU_ITEM_FLAGS {
    if on {
        MF_CHECKED
    } else {
        MF_UNCHECKED
    }
}

/// Kontextmenü zeigen und den gewählten Befehl ausführen. Menü und Dialoge
/// pumpen Nachrichten (Timer, Schließen): währenddessen wird `App` nicht
/// festgehalten, sondern danach neu geholt. Das Fenster kann inzwischen
/// zerstört und `App` freigegeben sein.
unsafe fn show_menu(hwnd: HWND, mut pt: POINT) {
    if pt.x == -1 && pt.y == -1 {
        let _ = GetCursorPos(&mut pt);
    }
    let Some(menu) = app(hwnd).and_then(|a| {
        a.tip_cancel(hwnd);
        build_menu(a)
    }) else {
        return;
    };
    let _ = SetForegroundWindow(hwnd);
    let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, None);
    let _ = DestroyMenu(menu);
    // Sonst schließt sich ein Menü aus dem Infobereich beim nächsten Mal
    // nicht zuverlässig (bekanntes Verhalten von TrackPopupMenu).
    let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
    run_command(hwnd, cmd.0 as usize);
}

unsafe fn build_menu(app: &App) -> Option<HMENU> {
    let menu = CreatePopupMenu().ok()?;
    let tx = i18n::t();
    append(menu, MF_STRING, CMD_RESET_PEAKS, tx.menu_reset_peaks);
    append(menu, MF_STRING, CMD_RESET_FAULTS, tx.menu_reset_faults);
    append(menu, MF_STRING, CMD_SETTINGS, tx.menu_settings);
    let src_flags = if app.source_locked { MF_GRAYED } else { MF_ENABLED };
    append(menu, MF_STRING | src_flags, CMD_SOURCE, tx.menu_source);
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
    append(menu, MF_STRING | checked(app.settings.minimal), CMD_MINIMAL, tx.menu_minimal);
    append(menu, MF_STRING | checked(app.settings.topmost), CMD_TOPMOST, tx.menu_topmost);
    append(menu, MF_STRING | checked(app.settings.tray), CMD_TRAY, tx.menu_tray);
    // Nur mit Tray-Symbol wählbar (sonst wäre das Fenster nicht erreichbar)
    let close_flags = checked(app.settings.close_to_tray) | if app.settings.tray { MF_ENABLED } else { MF_GRAYED };
    append(menu, MF_STRING | close_flags, CMD_CLOSE_TRAY, tx.menu_close_tray);
    // Zustand aus der Registry, nicht aus der INI
    let auto = autostart::state();
    append(menu, MF_STRING | checked(auto.is_some()), CMD_AUTOSTART, tx.menu_autostart);
    // Nur bei aktivem Autostart wählbar
    let min_flags = match auto {
        Some(true) => MF_CHECKED,
        Some(false) => MF_UNCHECKED,
        None => MF_UNCHECKED | MF_GRAYED,
    };
    append(menu, MF_STRING | min_flags, CMD_AUTOSTART_MIN, tx.menu_autostart_min);
    // Untermenü Skin; wird mit dem Hauptmenü zerstört.
    if let Ok(sub) = CreatePopupMenu() {
        for (i, skin) in render::SKINS.iter().enumerate() {
            append(sub, MF_STRING, CMD_SKIN0 + i, skin.title());
        }
        let last = CMD_SKIN0 + render::SKIN_COUNT - 1;
        let _ = CheckMenuRadioItem(sub, CMD_SKIN0 as u32, last as u32, (CMD_SKIN0 + app.settings.skin as usize) as u32, MF_BYCOMMAND.0);
        append(menu, MF_POPUP, sub.0 as usize, tx.menu_skin);
    }
    // Untermenü Sprache; wird mit dem Hauptmenü zerstört.
    if let Ok(sub) = CreatePopupMenu() {
        for (i, name) in [tx.menu_lang_auto, i18n::NAME_DE, i18n::NAME_EN].iter().enumerate() {
            append(sub, MF_STRING, CMD_LANG0 + i, name);
        }
        let cur = LANG_PREFS.iter().position(|p| *p == app.settings.lang).unwrap_or(0);
        let last = CMD_LANG0 + LANG_PREFS.len() - 1;
        let _ = CheckMenuRadioItem(sub, CMD_LANG0 as u32, last as u32, (CMD_LANG0 + cur) as u32, MF_BYCOMMAND.0);
        append(menu, MF_POPUP, sub.0 as usize, tx.menu_language);
    }
    // Untermenü Ereignis-Log
    if let Ok(sub) = CreatePopupMenu() {
        append(sub, MF_STRING | checked(app.settings.event_log), CMD_LOG_RECORD, tx.menu_log_record);
        append(sub, MF_STRING, CMD_LOG_OPEN, tx.menu_log_open);
        append(menu, MF_POPUP, sub.0 as usize, tx.menu_event_log);
    }
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
    // Versionszeile, nur zur Anzeige (aus Cargo.toml)
    append(menu, MF_STRING | MF_GRAYED, 0, concat!("PinGuard ", env!("CARGO_PKG_VERSION")));
    append(menu, MF_STRING, CMD_EXIT, tx.menu_exit);
    Some(menu)
}

/// Führt einen Menübefehl aus.
unsafe fn run_command(hwnd: HWND, cmd: usize) {
    // Die Dialoge zuerst: sie laufen ohne Zugriff auf `App`.
    match cmd {
        CMD_SETTINGS => {
            let Some(cfg) = app(hwnd).map(|a| a.settings.config) else { return };
            let new = settings_dlg::edit(hwnd, cfg);
            if let (Some(c), Some(app)) = (new, app(hwnd)) {
                app.settings.config = c;
                app.settings.save();
                // Neu auswerten (z. B. abgeschaltete Alarme verschwinden sofort),
                // aber keinen Ton für bereits bestehende Zustände: die
                // Wiederholung beginnt erst nach ihrer Frist.
                let raised = app.update_monitor();
                app.beep_at = now_ms();
                // Ein durch die neue Grenze entstandener Alarm ist nicht
                // der, der quittiert wurde.
                if raised.iter().zip(&c.alarms).any(|(r, a)| *r && a.sound) {
                    app.beep_acked = false;
                }
                app.invalidate(hwnd);
            }
            return;
        }
        CMD_SOURCE => {
            let Some((mode, rate, name)) = app(hwnd).map(|a| (a.settings.source, a.settings.hid_rate, a.mahm_name.clone())) else { return };
            let new = source_dlg::edit(hwnd, mode, rate, &name);
            if let (Some((mode, rate)), Some(app)) = (new, app(hwnd)) {
                app.set_source(hwnd, mode, rate);
            }
            return;
        }
        _ => {}
    }
    let Some(app) = app(hwnd) else { return };
    match cmd {
        CMD_RESET_PEAKS => {
            app.monitor.clear_peaks();
            app.invalidate(hwnd);
        }
        CMD_RESET_FAULTS => app.acknowledge(hwnd),
        CMD_TOPMOST => {
            app.settings.topmost = !app.settings.topmost;
            let after = if app.settings.topmost { HWND_TOPMOST } else { HWND_NOTOPMOST };
            let _ = SetWindowPos(hwnd, after, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            app.settings.save();
        }
        CMD_MINIMAL => app.set_minimal(hwnd, !app.settings.minimal),
        CMD_EXIT => {
            let _ = PostMessageW(hwnd, WM_EXIT, WPARAM(0), LPARAM(0));
        }
        CMD_CLOSE_TRAY => {
            app.settings.close_to_tray = !app.settings.close_to_tray;
            app.settings.save();
        }
        CMD_TRAY => {
            app.settings.tray = !app.settings.tray;
            app.settings.save();
            if !app.settings.tray {
                // Ohne Symbol darf das Fenster nicht unsichtbar bleiben.
                app.restore(hwnd);
            }
            app.sync_tray();
        }
        CMD_AUTOSTART => {
            let _ = autostart::set(if autostart::state().is_some() { None } else { Some(false) });
        }
        CMD_AUTOSTART_MIN => {
            if let Some(min) = autostart::state() {
                let _ = autostart::set(Some(!min));
            }
        }
        CMD_LOG_RECORD => {
            app.settings.event_log = !app.settings.event_log;
            app.settings.save();
        }
        CMD_LOG_OPEN => {
            // Ordner im Explorer; gibt es die Datei schon, ist sie markiert.
            if let Some(dir) = events::dir() {
                let _ = std::fs::create_dir_all(&dir);
                let file = dir.join(events::FILE_NAME);
                let (exe, args) = if file.exists() {
                    ("explorer.exe".to_string(), format!("/select,\"{}\"", file.display()))
                } else {
                    (dir.display().to_string(), String::new())
                };
                let (exe, args) = (wide(&exe), wide(&args));
                let _ = windows::Win32::UI::Shell::ShellExecuteW(hwnd, w!("open"), PCWSTR(exe.as_ptr()), PCWSTR(args.as_ptr()), None, SW_SHOWNORMAL);
            }
        }
        c if (CMD_SKIN0..CMD_SKIN0 + render::SKIN_COUNT).contains(&c) => {
            app.set_view(hwnd, render::SKINS[c - CMD_SKIN0], app.settings.minimal);
            app.update_chrome(hwnd);
        }
        c if (CMD_LANG0..CMD_LANG0 + LANG_PREFS.len()).contains(&c) => {
            // Wirkt sofort: Fenster, Menü, Tooltips und Dialog lesen die
            // Texte bei jeder Verwendung neu.
            app.settings.lang = LANG_PREFS[c - CMD_LANG0];
            apply_lang(app.settings.lang);
            app.settings.save();
            app.invalidate(hwnd);
        }
        _ => {}
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        let Some(app) = app(hwnd) else { return DefWindowProcW(hwnd, msg, wp, lp) };
        if msg != 0 && msg == app.taskbar_msg {
            // Explorer neu gestartet: Symbol neu eintragen
            app.tray.recreate();
            app.sync_tray();
            return LRESULT(0);
        }
        match msg {
            tray::WM_TRAY => {
                match (lp.0 & 0xFFFF) as u32 {
                    // Ein Dialog ist offen (das Fenster ist gesperrt): ihn
                    // nach vorne holen statt ein zweites Menü samt zweitem
                    // Dialog darüber zu öffnen.
                    WM_LBUTTONUP | WM_RBUTTONUP if !IsWindowEnabled(hwnd).as_bool() => {
                        let _ = SetForegroundWindow(GetLastActivePopup(hwnd));
                    }
                    WM_LBUTTONUP => app.restore(hwnd),
                    WM_RBUTTONUP => show_menu(hwnd, POINT { x: -1, y: -1 }),
                    _ => {}
                }
                LRESULT(0)
            }
            WM_TIMER if wp.0 == TIMER_ID => {
                app.tick(hwnd);
                LRESULT(0)
            }
            WM_TIMER if wp.0 == TIMER_TIP => {
                app.tip_timer(hwnd);
                LRESULT(0)
            }
            WM_NCMOUSEMOVE | WM_MOUSEMOVE => {
                app.update_chrome(hwnd);
                app.tip_move(hwnd, msg == WM_NCMOUSEMOVE);
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_NCMOUSELEAVE | WM_MOUSELEAVE => {
                // Beim Wechsel zwischen Statuszeile (Client) und Rest
                // (Titelleiste) steht die Maus weiter über dem Fenster.
                if app.cursor(hwnd).is_none() {
                    app.tip_leave(hwnd);
                }
                app.update_chrome(hwnd);
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_NCLBUTTONDOWN | WM_NCRBUTTONDOWN | WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
                app.tip_cancel(hwnd);
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                let (w, h) = client_size(hwnd);
                let view = View { reading: &app.reading, monitor: &app.monitor, config: &app.settings.config, source_name: app.source.name(), now_ms: now_ms(), mean_legend: app.renderer.mean_legend, minimal: app.renderer.minimal, skin: app.renderer.skin };
                app.renderer.render(dc, w, h, &view);
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            // Ohne Titelleiste zeichnet Windows beim Aktivieren sonst den
            // klassischen Größenrahmen über die Fensterfläche (die ganze
            // Fläche ist Client). lParam −1 unterdrückt dieses Zeichnen.
            WM_NCACTIVATE => DefWindowProcW(hwnd, msg, wp, LPARAM(-1)),
            WM_NCCALCSIZE if wp.0 != 0 => LRESULT(0), // ganze Fensterfläche ist Client
            WM_NCHITTEST => {
                let mut pt = lparam_point(lp);
                let _ = ScreenToClient(hwnd, &mut pt);
                let (w, h) = client_size(hwnd);
                let b = (6 * GetDpiForWindow(hwnd) / 96) as i32;
                let (l, r, t, bo) = (pt.x < b, pt.x >= w as i32 - b, pt.y < b, pt.y >= h as i32 - b);
                let ht = match (l, r, t, bo) {
                    (true, _, true, _) => HTTOPLEFT,
                    (_, true, true, _) => HTTOPRIGHT,
                    (true, _, _, true) => HTBOTTOMLEFT,
                    (_, true, _, true) => HTBOTTOMRIGHT,
                    (true, _, _, _) => HTLEFT,
                    (_, true, _, _) => HTRIGHT,
                    (_, _, true, _) => HTTOP,
                    (_, _, _, true) => HTBOTTOM,
                    _ if in_status(app, pt.x, pt.y) => HTCLIENT,
                    _ => HTCAPTION, // überall sonst: Fenster ziehen
                };
                LRESULT(ht as isize)
            }
            WM_LBUTTONUP => {
                let pt = lparam_point(lp);
                let (bx, by) = app.renderer.to_base(pt.x, pt.y);
                match app.button_at(bx, by) {
                    Some(render::WinButton::Minimize) => app.minimize(hwnd),
                    Some(render::WinButton::View) => {
                        app.set_minimal(hwnd, !app.settings.minimal);
                        // Knöpfe sitzen jetzt woanders
                        app.update_chrome(hwnd);
                    }
                    Some(render::WinButton::Close) => {
                        let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                    None if in_status(app, pt.x, pt.y) => app.acknowledge(hwnd),
                    None => {}
                }
                LRESULT(0)
            }
            // Taste M schaltet die Ansicht um (ohne Tastenwiederholung)
            WM_KEYDOWN if wp.0 == 'M' as usize && lp.0 & (1 << 30) == 0 => {
                app.set_minimal(hwnd, !app.settings.minimal);
                app.update_chrome(hwnd);
                LRESULT(0)
            }
            // Taste S wechselt zum nächsten Skin
            WM_KEYDOWN if wp.0 == 'S' as usize && lp.0 & (1 << 30) == 0 => {
                let next = render::SKINS[(app.settings.skin as usize + 1) % render::SKIN_COUNT];
                app.set_view(hwnd, next, app.settings.minimal);
                app.update_chrome(hwnd);
                LRESULT(0)
            }
            WM_NCLBUTTONDBLCLK if wp.0 == HTCAPTION as usize => {
                app.monitor.clear_peaks();
                app.invalidate(hwnd);
                LRESULT(0)
            }
            WM_NCRBUTTONUP if wp.0 == HTCAPTION as usize => {
                show_menu(hwnd, lparam_point(lp));
                LRESULT(0)
            }
            WM_CONTEXTMENU => {
                show_menu(hwnd, lparam_point(lp));
                LRESULT(0)
            }
            WM_SIZE => {
                let minimized = wp.0 == SIZE_MINIMIZED as usize;
                if minimized {
                    // Schriften freigeben, solange nichts zu sehen ist.
                    app.renderer.discard();
                    app.tip_leave(hwnd);
                    // Mit Tray-Symbol: aus der Taskleiste ausblenden. Nur wenn
                    // das Symbol wirklich eingetragen ist, sonst wäre das
                    // Fenster nicht mehr erreichbar.
                    if app.settings.tray {
                        app.sync_tray();
                        if app.tray.is_added() {
                            let _ = ShowWindow(hwnd, SW_HIDE);
                        }
                    }
                } else {
                    if std::mem::take(&mut app.resize_on_restore) {
                        if let Some((_, _, w, h)) = app.settings.rect {
                            let _ = SetWindowPos(hwnd, None, 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
                        }
                    }
                    apply_shape(hwnd, app.renderer.skin, app.renderer.minimal, false);
                    let _ = InvalidateRect(hwnd, None, false);
                }
                app.minimized = minimized;
                LRESULT(0)
            }
            WM_DPICHANGED => {
                app.renderer.set_dpi((wp.0 & 0xFFFF) as u32);
                let r = &*(lp.0 as *const RECT);
                let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                LRESULT(0)
            }
            WM_SIZING => {
                // Seitenverhältnis des Layouts beibehalten (keine leeren Ränder).
                let r = &mut *(lp.0 as *mut RECT);
                let (bw, bh) = render::base_size(app.renderer.skin, app.renderer.minimal);
                let ratio = bw / bh;
                let edge = wp.0 as u32;
                if edge == WMSZ_TOP || edge == WMSZ_BOTTOM {
                    r.right = r.left + ((r.bottom - r.top) as f32 * ratio).round() as i32;
                } else {
                    let h = ((r.right - r.left) as f32 / ratio).round() as i32;
                    if edge == WMSZ_TOPLEFT || edge == WMSZ_TOPRIGHT {
                        r.top = r.bottom - h;
                    } else {
                        r.bottom = r.top + h;
                    }
                }
                LRESULT(1)
            }
            WM_GETMINMAXINFO => {
                let mmi = &mut *(lp.0 as *mut MINMAXINFO);
                let dpi = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
                let (bw, bh) = render::base_size(app.renderer.skin, app.renderer.minimal);
                mmi.ptMinTrackSize = POINT { x: (bw * 0.5 * dpi) as i32, y: (bh * 0.5 * dpi) as i32 };
                LRESULT(0)
            }
            WM_EXITSIZEMOVE => {
                app.save_rect(hwnd);
                app.settings.save();
                LRESULT(0)
            }
            // Schließknopf, Alt+F4 und „Fenster schließen“ in der Taskleiste.
            // Mit „Schließen in den Infobereich“ nur ausblenden; ein bereits
            // ausgeblendetes Fenster beendet trotzdem (z. B. `taskkill` ohne
            // /F), sonst ließe sich PinGuard von außen nicht beenden.
            WM_CLOSE => {
                if app.closes_to_tray() && IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() {
                    app.minimize(hwnd);
                } else {
                    app.exit(hwnd);
                }
                LRESULT(0)
            }
            WM_EXIT => {
                app.exit(hwnd);
                LRESULT(0)
            }
            WM_WELCOME => {
                let name = app.mahm_name.clone();
                let mode = source_dlg::welcome(hwnd, &name);
                // Der Dialog pumpt Nachrichten: das Fenster kann inzwischen
                // geschlossen und `App` freigegeben sein, also neu holen.
                // Speichert auch bei „automatisch“: die INI gibt es danach,
                // der Dialog erscheint kein zweites Mal.
                if let Some(app) = self::app(hwnd) {
                    let rate = app.settings.hid_rate;
                    app.set_source(hwnd, mode, rate);
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                let _ = KillTimer(hwnd, TIMER_ID);
                app.tray.remove();
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Box::from_raw(app as *mut App));
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

/// Liegt das Rechteck (zumindest teilweise) auf einem vorhandenen Monitor?
fn on_screen(x: i32, y: i32, w: i32, h: i32) -> bool {
    let r = RECT { left: x, top: y, right: x + w, bottom: y + h };
    unsafe { !MonitorFromRect(&r, MONITOR_DEFAULTTONULL).is_invalid() }
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |a: &str| args.iter().any(|x| x == a);

    // Simulierter Afterburner statt der App (nur mit Feature `sim`)
    #[cfg(feature = "sim")]
    if has("--sim") {
        std::process::exit(source::sim::run(&args));
    }
    // Andere Section (nur zum Testen): eigene Instanz neben der normalen,
    // damit ein Testlauf die laufende Überwachung nicht verdrängt.
    let mahm_name = args.iter().position(|a| a == "--mahm-name").and_then(|i| args.get(i + 1));
    let mutex_name = wide(&mahm_name.map_or("Local\\PinGuard_SingleInstance".to_string(), |n| format!("Local\\PinGuard_SingleInstance_{n}")));

    unsafe {
        // Vor dem ersten Fenster: ohne Eingabemethoden lädt Windows das
        // Text-Eingabe-Framework nicht in den Prozess (rund 4 MB Working
        // Set). Die Dialoge nehmen nur Zahlen entgegen.
        let _ = windows::Win32::UI::Input::Ime::ImmDisableIME(u32::MAX);
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        // Nur eine Instanz: vorhandenes Fenster nach vorne holen.
        let _mutex = CreateMutexW(None, true, PCWSTR(mutex_name.as_ptr()))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            // Ein minimierter Start (Autostart) holt das Fenster nicht nach
            // vorne; eine zweite Testinstanz auch nicht (das gefundene
            // Fenster könnte das der normalen Instanz sein).
            if has(autostart::ARG_MINIMIZED) || mahm_name.is_some() {
                return Ok(());
            }
            if let Ok(h) = FindWindowW(CLASS, None) {
                let _ = ShowWindow(h, SW_RESTORE);
                let _ = SetForegroundWindow(h);
            }
            return Ok(());
        }

        let first_start = Settings::first_start();
        let mut settings = Settings::load();
        apply_lang(settings.lang);
        if has("--topmost") {
            settings.topmost = true;
        }
        // Quelle: `--source` vor der INI; eine Testinstanz (`--mahm-name`)
        // liest ohne ausdrückliche Angabe nur ihre simulierte Section und
        // fragt nie das echte Netzteil ab.
        let mock = has("--mock") || has("--mock2");
        // Ein Probelauf mit simulierten Daten legt keine INI an: sonst
        // bliebe beim ersten echten Start die Frage nach der Quelle aus.
        settings.persist = !(mock && first_start);
        let arg_mode = args.iter().position(|a| a == "--source").and_then(|i| args.get(i + 1)).and_then(|m| SourceMode::from_key(m));
        let mode = arg_mode.unwrap_or(if mahm_name.is_some() { SourceMode::Mahm } else { settings.source });
        let source_locked = mock || arg_mode.is_some() || mahm_name.is_some();
        let mahm_name = mahm_name.map_or(MahmSource::DEFAULT_NAME, |s| s.as_str()).to_string();
        let source: Box<dyn PsuSource> = if mock { Box::new(MockSource::new(has("--mock2"))) } else { build_source(mode, settings.hid_rate, &mahm_name) };
        let period = source.period_ms();
        let Some(mut renderer) = Renderer::new() else { return Ok(()) };
        renderer.minimal = settings.minimal;
        renderer.skin = settings.skin;

        let hinst: HINSTANCE = GetModuleHandleW(None)?.into();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfnWndProc: Some(wndproc),
            hInstance: hinst,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hIcon: LoadIconW(hinst, PCWSTR(1 as _)).unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassExW(&wc);

        let dpi = GetDpiForSystem().max(96) as f32 / 96.0;
        let (bw, bh) = render::base_size(settings.skin, settings.minimal);
        let (dw, dh) = ((bw * 1.25 * dpi) as i32, (bh * 1.25 * dpi) as i32);
        let (x, y, w, h) = match settings.rect {
            // Breite aus der Höhe ableiten, falls Ansicht oder Skin z. B. von
            // Hand in der INI umgestellt wurden.
            Some((x, y, w, h)) if on_screen(x, y, w, 10) => (x, y, (h as f32 * bw / bh).round() as i32, h),
            _ => (CW_USEDEFAULT, CW_USEDEFAULT, dw, dh),
        };
        let ex = if settings.topmost { WS_EX_TOPMOST } else { WINDOW_EX_STYLE(0) };
        let hwnd = CreateWindowExW(
            ex,
            CLASS,
            w!("PinGuard"),
            WS_POPUP | WS_THICKFRAME | WS_MINIMIZEBOX | WS_SYSMENU,
            x,
            y,
            w,
            h,
            None,
            None,
            hinst,
            None,
        )?;

        let mut app = Box::new(App {
            source,
            reading: Reading::Offline,
            monitor: Monitor::default(),
            renderer,
            settings,
            minimized: false,
            tip: tip::Tip::new(hinst, hwnd),
            tray: tray::Tray::new(hwnd),
            taskbar_msg: RegisterWindowMessageW(w!("TaskbarCreated")),
            tip_region: None,
            tip_base: (0.0, 0.0),
            resize_on_restore: false,
            mahm_name,
            source_locked,
            mock,
            beep_at: 0,
            beep_acked: false,
        });
        app.renderer.set_dpi(GetDpiForWindow(hwnd));
        app.update_monitor();
        app.tick(hwnd);
        app.sync_tray();
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(app) as isize);

        dlg_theme::dark_menus();
        // Dunkler Rahmen (Windows 11); die Ecken folgen dem Skin, siehe unten.
        let dark: BOOL = TRUE;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as _, 4);
        let border: u32 = 0x00302A26; // COLORREF (BGR)
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &border as *const _ as _, 4);
        // Rahmen neu berechnen lassen (WM_NCCALCSIZE greift jetzt)
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER);
        if let Some(app) = self::app(hwnd) {
            apply_shape(hwnd, app.renderer.skin, app.renderer.minimal, true);
        }

        SetTimer(hwnd, TIMER_ID, period, None);
        // Minimiert: WM_SIZE blendet das Fenster mit Tray-Symbol zusätzlich
        // aus der Taskleiste aus.
        let show = if has(autostart::ARG_MINIMIZED) { SW_SHOWMINNOACTIVE } else { SW_SHOWNOACTIVATE };
        let _ = ShowWindow(hwnd, show);
        // Erster Start (noch keine INI): einmal nach der Datenquelle fragen.
        if first_start && !source_locked && !has(autostart::ARG_MINIMIZED) {
            let _ = PostMessageW(hwnd, WM_WELCOME, WPARAM(0), LPARAM(0));
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}
