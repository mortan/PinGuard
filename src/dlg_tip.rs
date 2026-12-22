//! Tooltips in den Dialogen, mit demselben Tooltip-Fenster wie im
//! Hauptfenster (`tip.rs`). Ein Dialog meldet Bereiche in Dialogeinheiten an
//! (`add`) und liefert zu jeder Kennung den Text, wenn er gebraucht wird.
//!
//! Die Maus wird über `WM_SETCURSOR` verfolgt: Diese Nachricht reichen auch
//! die Steuerelemente an den Dialog weiter, und über gesperrten Elementen bekommt
//! er es direkt. Ein Timer läuft nur, solange die Maus auf einem Bereich steht.

use crate::tip::{Tip, DELAY_MS};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::*;

const TIMER: usize = 0x7150;
/// Abstand, in dem geprüft wird, ob die Maus den Bereich verlassen hat.
const WATCH_MS: u32 = 100;

/// Bereich eines Tooltips: Rechteck in Dialogeinheiten und Kennung.
type Area = (RECT, i32);

pub struct DlgTips {
    areas: Vec<Area>,
    /// Größe des Dialogs in Dialogeinheiten
    size: (i32, i32),
    text: unsafe fn(HWND, i32) -> Option<String>,
    tip: Option<Tip>,
    /// Bereich unter der Maus
    cur: Option<i32>,
    /// Wartet noch auf das Erscheinen
    pending: bool,
}

/// Punkt in Pixeln → Kennung des Bereichs. Gerechnet wird über die
/// Fenstergröße, damit es nach einem DPI-Wechsel weiter stimmt.
fn area_at(areas: &[Area], size: (i32, i32), client: (i32, i32), pt: (i32, i32)) -> Option<i32> {
    if client.0 <= 0 || client.1 <= 0 {
        return None;
    }
    let (x, y) = (pt.0 * size.0 / client.0, pt.1 * size.1 / client.1);
    areas.iter().find(|(r, _)| (r.left..r.right).contains(&x) && (r.top..r.bottom).contains(&y)).map(|a| a.1)
}

impl DlgTips {
    /// `text` liefert den Text zu einer Kennung.
    pub fn new(text: unsafe fn(HWND, i32) -> Option<String>) -> DlgTips {
        DlgTips { areas: Vec::new(), size: (0, 0), text, tip: None, cur: None, pending: false }
    }

    pub fn set_size(&mut self, w: i32, h: i32) {
        self.size = (w, h);
    }

    pub fn add(&mut self, x: i32, y: i32, cx: i32, cy: i32, id: i32) {
        self.areas.push((RECT { left: x, top: y, right: x + cx, bottom: y + cy }, id));
    }

    /// Am Anfang der Dialogprozedur aufrufen; verbraucht keine Nachricht.
    pub unsafe fn handle(&mut self, dlg: HWND, msg: u32, wp: WPARAM, lp: LPARAM) {
        match msg {
            WM_SETCURSOR => match (lp.0 as u32) >> 16 {
                // Klick: weg damit, bis die Maus einen anderen Bereich erreicht
                WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
                    self.pending = false;
                    self.hide();
                }
                _ => self.track(dlg),
            },
            WM_TIMER if wp.0 == TIMER => {
                let (due, before) = (self.pending, self.cur);
                self.track(dlg);
                // Bereich gerade erst gewechselt: Verzögerung läuft neu
                if due && self.pending && self.cur == before {
                    self.pending = false;
                    self.show(dlg);
                    SetTimer(dlg, TIMER, WATCH_MS, None);
                }
            }
            _ => {}
        }
    }

    unsafe fn under_mouse(&self, dlg: HWND) -> Option<i32> {
        let mut pt = POINT::default();
        GetCursorPos(&mut pt).ok()?;
        let w = WindowFromPoint(pt);
        if w != dlg && !IsChild(dlg, w).as_bool() {
            return None;
        }
        let mut rc = RECT::default();
        GetClientRect(dlg, &mut rc).ok()?;
        let _ = ScreenToClient(dlg, &mut pt);
        area_at(&self.areas, self.size, (rc.right, rc.bottom), (pt.x, pt.y))
    }

    /// Wechsel des Bereichs: Ist schon ein Tooltip zu sehen, erscheint der
    /// neue sofort, sonst nach der üblichen Verzögerung.
    unsafe fn track(&mut self, dlg: HWND) {
        let now = self.under_mouse(dlg);
        if now == self.cur {
            return;
        }
        self.cur = now;
        self.pending = false;
        if now.is_none() {
            let _ = KillTimer(dlg, TIMER);
            self.hide();
        } else if self.tip.as_ref().is_some_and(|t| t.visible) {
            self.show(dlg);
        } else {
            self.pending = true;
            SetTimer(dlg, TIMER, DELAY_MS, None);
        }
    }

    unsafe fn show(&mut self, dlg: HWND) {
        let mut pt = POINT::default();
        let text = self.cur.and_then(|id| (self.text)(dlg, id));
        match text {
            Some(s) if GetCursorPos(&mut pt).is_ok() => {
                let tip = self.tip.get_or_insert_with(|| Tip::new(GetModuleHandleW(None).map(|m| HINSTANCE(m.0)).unwrap_or_default(), dlg));
                tip.show(&s, pt, GetDpiForWindow(dlg));
            }
            _ => self.hide(),
        }
    }

    fn hide(&mut self) {
        if let Some(t) = &mut self.tip {
            t.hide();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe fn none(_: HWND, _: i32) -> Option<String> {
        None
    }

    #[test]
    fn areas_scale_with_the_dialog() {
        let mut d = DlgTips::new(none);
        d.set_size(200, 100);
        d.add(10, 10, 50, 10, 1);
        d.add(10, 20, 50, 10, 2);
        let at = |client, pt| area_at(&d.areas, d.size, client, pt);
        assert_eq!(at((400, 200), (20, 20)), Some(1));
        assert_eq!(at((400, 200), (20, 40)), Some(2));
        assert_eq!(at((400, 200), (19, 20)), None);
        assert_eq!(at((400, 200), (120, 20)), None);
        // dieselbe Stelle bei doppelter Skalierung
        assert_eq!(at((800, 400), (40, 80)), Some(2));
        assert_eq!(at((0, 0), (0, 0)), None);
    }
}
