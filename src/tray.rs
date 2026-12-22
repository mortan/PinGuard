//! Symbol im Infobereich (Tray). Farbe und Form zeigen den Gesamtzustand
//! (`model::Status`): grüne Scheibe, gelbes Dreieck, rotes Quadrat, grauer
//! Ring. Die Form trägt den Zustand mit, damit er nicht allein an Rot und
//! Grün hängt. Die Symbole werden zur Laufzeit
//! als 32-Bit-Bitmaps mit Alpha erzeugt (kein Ressourcen-Compiler nötig) und
//! erst beim ersten Bedarf angelegt. Neu gesetzt wird nur bei Änderungen.
//!
//! Klassisches Callback-Verhalten (ohne `NIM_SETVERSION`): `lParam` der
//! Callback-Nachricht ist die Mausnachricht (`WM_LBUTTONUP`, …).

use crate::model::Status;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Callback-Nachricht des Symbols an das Hauptfenster.
pub const WM_TRAY: u32 = WM_APP + 1;
const ICON_ID: u32 = 1;

/// Farben je `Status` (RGB), wie die Ampel im Fenster.
fn color(s: Status) -> u32 {
    match s {
        Status::NoData => 0x8A909C,
        Status::Ok => 0x3CDC78,
        Status::Warn => 0xFFC400,
        Status::Alarm => 0xFF3B3B,
    }
}

fn index(s: Status) -> usize {
    match s {
        Status::NoData => 0,
        Status::Ok => 1,
        Status::Warn => 2,
        Status::Alarm => 3,
    }
}

/// Abstand eines Punkts zum Rand der Form des Status, nach innen positiv.
/// `x`, `y` relativ zur Mitte, `s` = Kantenlänge des Symbols.
fn inside(status: Status, x: f32, y: f32, s: f32) -> f32 {
    let r = s * 0.46;
    let d = (x * x + y * y).sqrt();
    match status {
        Status::Ok => r - d,
        // Ring: außen wie die Scheibe, innen ein Loch
        Status::NoData => (r - d).min(d - r * 0.42),
        Status::Alarm => {
            let h = s * 0.41;
            (h - x.abs()).min(h - y.abs())
        }
        // Dreieck mit der Spitze oben: Abstand zur Grundseite und zu den
        // beiden Schenkeln (spiegelbildlich, daher |x|)
        Status::Warn => {
            let (top, base, half) = (-s * 0.44, s * 0.40, s * 0.47);
            let len = (half * half + (base - top) * (base - top)).sqrt();
            let side = (half * (y - top) - (base - top) * x.abs()) / len;
            (base - y).min(side)
        }
    }
}

/// Pixel (BGRA, nicht vorgemultipliziert, Zeile für Zeile von oben) des
/// Symbols eines Status: seine Form in seiner Farbe mit dunklem Rand, damit
/// es auf hellen und dunklen Taskleisten erkennbar bleibt. Kanten geglättet.
pub fn icon_pixels(size: usize, status: Status) -> Vec<u32> {
    let rgb = color(status);
    let c = size as f32 / 2.0;
    let ring = (size as f32 / 16.0).max(1.0);
    let mut px = vec![0u32; size * size];
    for y in 0..size {
        for x in 0..size {
            let d = inside(status, x as f32 + 0.5 - c, y as f32 + 0.5 - c, size as f32);
            let a = (d + 0.5).clamp(0.0, 1.0);
            if a <= 0.0 {
                continue;
            }
            // innen Farbe, am Rand dunkel (weich übergeblendet)
            let t = (d - ring + 0.5).clamp(0.0, 1.0);
            let mix = |sh: u32| {
                let f = ((rgb >> sh) & 0xFF) as f32;
                let b = 0x18 as f32;
                (f * t + b * (1.0 - t)).round() as u32
            };
            let alpha = (a * 255.0).round() as u32;
            px[y * size + x] = alpha << 24 | mix(16) << 16 | mix(8) << 8 | mix(0);
        }
    }
    px
}

unsafe fn make_icon(size: i32, status: Status) -> HICON {
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size,
            biHeight: -size, // von oben nach unten
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    let Ok(color) = CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else { return HICON::default() };
    if !bits.is_null() {
        let px = icon_pixels(size as usize, status);
        std::ptr::copy_nonoverlapping(px.as_ptr(), bits as *mut u32, px.len());
    }
    // Maske: alles 0 (deckend), die Transparenz kommt aus dem Alphakanal.
    let stride = (size as usize).div_ceil(16) * 2;
    let zeros = vec![0u8; stride * size as usize];
    let mask = CreateBitmap(size, size, 1, 1, Some(zeros.as_ptr() as *const _));
    let ii = ICONINFO { fIcon: TRUE, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
    let icon = CreateIconIndirect(&ii).unwrap_or_default();
    let _ = DeleteObject(color);
    let _ = DeleteObject(mask);
    icon
}

pub struct Tray {
    hwnd: HWND,
    /// Symbole je Status, bei Bedarf erzeugt
    icons: [HICON; 4],
    /// Im Infobereich eingetragen
    added: bool,
    shown: Option<Status>,
    tip: String,
    /// Zeitpunkt, zu dem der Text zuletzt gesetzt wurde (ms, monoton)
    tip_at: u64,
    /// Ein neuerer Text wartet auf `TIP_MS` (siehe `due`).
    pending: bool,
}

/// Ändern sich nur die Messwerte im Text, wird er höchstens so oft neu
/// gesetzt. Jeder Aufruf weckt den Explorer, und die Werte ändern sich mit
/// fast jeder Abfrage; lesen kann sie nur, wer gerade auf das Symbol zeigt.
const TIP_MS: u64 = 3_000;

/// Zeilen des Tooltips nach Titel und Messwerten: die Alarme.
fn alarm_lines(tip: &str) -> impl Iterator<Item = &str> {
    tip.lines().skip(2)
}

impl Tray {
    pub fn new(hwnd: HWND) -> Tray {
        Tray { hwnd, icons: Default::default(), added: false, shown: None, tip: String::new(), tip_at: 0, pending: false }
    }

    fn icon(&mut self, s: Status) -> HICON {
        let i = index(s);
        if self.icons[i].is_invalid() {
            let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16);
            self.icons[i] = unsafe { make_icon(size, s) };
        }
        self.icons[i]
    }

    fn data(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW { cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: self.hwnd, uID: ICON_ID, ..Default::default() }
    }

    /// Symbol eintragen bzw. aktualisieren; ändert nur, was sich geändert
    /// hat. Zustand und Alarmzeilen wirken sofort, neue Messwerte allein
    /// höchstens alle `TIP_MS` (`now`: ms, monoton).
    pub fn set(&mut self, status: Status, tip: &str, now: u64) {
        let same_icon = self.added && self.shown == Some(status);
        if same_icon && self.tip == tip {
            self.pending = false;
            return;
        }
        if same_icon && alarm_lines(tip).eq(alarm_lines(&self.tip)) && now.saturating_sub(self.tip_at) < TIP_MS {
            self.pending = true;
            return;
        }
        let mut d = self.data();
        d.uFlags = NIF_TIP | NIF_MESSAGE;
        d.uCallbackMessage = WM_TRAY;
        if !same_icon {
            d.uFlags |= NIF_ICON;
            d.hIcon = self.icon(status);
        }
        // Tooltip auf 127 Zeichen begrenzen (Puffer mit Nullabschluss)
        for (dst, src) in d.szTip.iter_mut().zip(tip.encode_utf16().take(127)) {
            *dst = src;
        }
        let ok = unsafe { Shell_NotifyIconW(if self.added { NIM_MODIFY } else { NIM_ADD }, &d) }.as_bool();
        if ok {
            self.added = true;
            self.shown = Some(status);
            self.tip = tip.to_string();
            self.tip_at = now;
            self.pending = false;
        }
    }

    /// Wartet ein zurückgestellter Text, dessen Frist um ist? Dann setzt
    /// ihn der nächste `set`; ohne das bliebe der letzte Wert vor einer
    /// Ruhephase unbegrenzt alt.
    pub fn due(&self, now: u64) -> bool {
        self.pending && now.saturating_sub(self.tip_at) >= TIP_MS
    }

    /// Ist das Symbol im Infobereich eingetragen?
    pub fn is_added(&self) -> bool {
        self.added
    }

    /// Nach einem Explorer-Neustart (`TaskbarCreated`) neu eintragen.
    pub fn recreate(&mut self) {
        self.added = false;
        self.shown = None;
    }

    pub fn remove(&mut self) {
        if self.added {
            let d = self.data();
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &d);
            }
            self.added = false;
            self.shown = None;
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.remove();
        for i in &mut self.icons {
            if !i.is_invalid() {
                unsafe {
                    let _ = DestroyIcon(*i);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_shape() {
        let px = icon_pixels(16, Status::Ok);
        assert_eq!(px.len(), 256);
        // Ecken durchsichtig, Mitte deckend in der Statusfarbe (BGRA)
        assert_eq!(px[0] >> 24, 0);
        assert_eq!(px[255] >> 24, 0);
        assert_eq!(px[8 * 16 + 8], 0xFF3CDC78);
        // Rand dunkel, aber sichtbar
        let edge = px[8 * 16];
        assert!(edge >> 24 > 0 && (edge >> 8 & 0xFF) < 0x80, "{edge:08X}");
        // alle vier Farben verschieden
        let cols: Vec<u32> = [Status::NoData, Status::Ok, Status::Warn, Status::Alarm].iter().map(|s| color(*s)).collect();
        assert!(cols.iter().enumerate().all(|(i, c)| !cols[..i].contains(c)));
    }

    /// Die Formen unterscheiden sich auch ohne Farbe.
    #[test]
    fn icon_shapes_differ() {
        let alpha = |s: Status, x: usize, y: usize| icon_pixels(16, s)[y * 16 + x] >> 24;
        // Quadrat: Ecke gefüllt, wo die Scheibe durchsichtig ist
        assert_eq!(alpha(Status::Alarm, 2, 2), 255);
        assert!(alpha(Status::Ok, 2, 2) < 64);
        // Dreieck: oben schmal, unten breit
        assert_eq!(alpha(Status::Warn, 2, 4), 0);
        assert_eq!(alpha(Status::Warn, 8, 4), 255);
        assert_eq!(alpha(Status::Warn, 2, 13), 255);
        // Ring: Mitte durchsichtig, Band gefüllt
        assert_eq!(alpha(Status::NoData, 8, 8), 0);
        assert_eq!(alpha(Status::NoData, 2, 8), 255);
        // alle bleiben im Bild: am äußersten Rand höchstens die Glättung
        for s in [Status::NoData, Status::Ok, Status::Warn, Status::Alarm] {
            let px = icon_pixels(16, s);
            assert!((0..16).all(|i| px[i] >> 24 < 128 && px[i * 16] >> 24 < 128), "{s:?}");
        }
    }

    #[test]
    fn only_alarm_lines_count_as_urgent() {
        let a = "PinGuard\nStecker 320 W · Max 5,1 A (P3)";
        let b = "PinGuard\nStecker 322 W · Max 5,2 A (P3)";
        assert!(alarm_lines(a).eq(alarm_lines(b)));
        assert!(!alarm_lines(a).eq(alarm_lines(&format!("{b}\nÜBERSTROM"))));
    }
}
