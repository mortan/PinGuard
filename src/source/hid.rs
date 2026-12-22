//! Direkter Zugriff auf das Netzteil per USB-HID (ohne Afterburner).
//!
//! Protokoll und Messungen: `docs/plan-data-sources.md`. Gesendet werden
//! ausschließlich die Lesebefehle aus `Cmd` (Whitelist); es gibt keine
//! Funktion, die einen frei gewählten Report schickt.
//!
//! Aufbau: Protokoll und Abfragelogik (`HidSource`) arbeiten gegen das Trait
//! `Bus` und sind damit ohne Gerät testbar; `WinBus` ist die Windows-Schicht.

use super::{PsuSource, Reading};
use crate::model::{idx, PsuSnapshot, CONNECTORS, PINS};

const TYPE_READ: u8 = 0x51;
const TYPE_HANDSHAKE: u8 = 0xFA;
/// READ_ALL: alle Messwerte in einem Block
const REG_ALL: u8 = 0xE0;
/// OCP12V2x6_STATE: Abschaltstatus je Stecker
const REG_OCP: u8 = 0xC1;
/// Register, die PinGuard lesen darf: nur die, die es braucht und die
/// Afterburner selbst liest.
const READ_REGS: [u8; 2] = [REG_ALL, REG_OCP];

/// Ein Befehl ans Netzteil. Andere als diese lassen sich nicht bilden.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    Handshake,
    Read(u8),
}

impl Cmd {
    /// Typ- und Registerbyte; `None` für alles außerhalb der Whitelist.
    pub fn bytes(self) -> Option<(u8, u8)> {
        match self {
            Cmd::Handshake => Some((TYPE_HANDSHAKE, TYPE_READ)),
            Cmd::Read(r) if READ_REGS.contains(&r) => Some((TYPE_READ, r)),
            Cmd::Read(_) => None,
        }
    }

    /// Output-Report (Report-ID 0, Typ, Register, Rest 0). Die einzige
    /// Stelle, an der ein Report entsteht.
    pub fn report(self) -> Option<[u8; 65]> {
        let (ty, reg) = self.bytes()?;
        let mut out = [0u8; 65];
        out[1] = ty;
        out[2] = reg;
        Some(out)
    }
}

/// Antwort ohne Report-ID: Echo in [0] und [1], Daten ab [2].
pub type Frame = [u8; 64];

/// PMBus LINEAR11; Messwerte sind nie negativ.
pub fn linear11(w: u16) -> f32 {
    let exp = (w as i16) >> 11;
    let mant = ((w << 5) as i16) >> 5;
    (mant as f32 * (exp as f32).exp2()).max(0.0)
}

fn word(f: &Frame, i: usize) -> f32 {
    linear11(u16::from_le_bytes([f[2 + 2 * i], f[3 + 2 * i]]))
}

/// Abschaltstatus beider Stecker aus der Antwort auf `REG_OCP`
/// (0 normal, 1 Pin-Überstrom, 2 Schieflast, 3 über 18 A).
pub fn parse_ocp(f: &Frame) -> [u8; CONNECTORS] {
    [f[2], f[2 + 21]]
}

/// Messblock (`REG_ALL`) und Abschaltstatus als Snapshot. Die GPU-Leistung
/// kennt das Netzteil nicht; sie bleibt leer. `trip = None`: der Status ist
/// unbekannt, die Alarmwerte bleiben leer (nicht „kein Alarm“).
pub fn decode(all: &Frame, trip: Option<[u8; CONNECTORS]>) -> PsuSnapshot {
    let mut s = PsuSnapshot::default();
    for p in 0..CONNECTORS * PINS {
        s.vals[idx::PIN0 + p] = Some(word(all, 3 + p));
    }
    if let Some(trip) = trip {
        for (c, t) in trip.iter().enumerate() {
            s.vals[idx::ALARM0 + c] = Some(if *t != 0 { 1.0 } else { 0.0 });
        }
        s.trip = trip;
    }
    for (i, w) in [(idx::A12, 0), (idx::A5, 1), (idx::A33, 2), (idx::PSU_W, 15), (idx::EFF, 16), (idx::TEMP, 17), (idx::FAN, 18), (idx::V12, 19), (idx::V5, 20), (idx::V33, 21)] {
        s.vals[i] = Some(word(all, w));
    }
    s
}

/// Warum eine Abfrage scheiterte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fail {
    /// Gerät ist weg (abgezogen, Handle ungültig).
    Gone,
    /// Keine passende Antwort in der Frist (auch: Mutex belegt).
    Quiet,
}

/// Verbindung zum Netzteil.
pub trait Bus {
    /// Sucht und öffnet das Gerät.
    fn open(&mut self) -> bool;
    fn close(&mut self);
    /// Eine Abfrage: Befehl senden, Antwort mit passendem Echo liefern.
    fn exchange(&mut self, cmd: Cmd) -> Result<Frame, Fail>;
}

/// So viele Abfragen in Folge dürfen ausfallen, bevor die Werte als
/// veraltet gelten; bis dahin bleibt der letzte Stand stehen.
const MISS_LIMIT: u8 = 3;
/// Pause vor dem nächsten Versuch, das Gerät zu öffnen.
const REOPEN_MS: u64 = 2_000;

pub struct HidSource<B: Bus = WinBus> {
    bus: B,
    open: bool,
    interval_ms: u64,
    next_due: u64,
    next_open: u64,
    last: Reading,
    misses: u8,
    /// Zuletzt gelesener Abschaltstatus; `None`, solange er noch nie oder
    /// zu lange nicht gelesen wurde.
    trip: Option<[u8; CONNECTORS]>,
    /// Statusabfragen in Folge ohne Antwort
    trip_misses: u8,
    /// Antwortet der Status dauerhaft nicht: nächster Versuch erst dann
    /// (jede vergebliche Abfrage blockiert den Fenster-Thread bis `READ_MS`).
    trip_retry: u64,
}

/// Abfragen pro Sekunde, die die Einstellung zulässt.
pub const RATES: [u8; 3] = [1, 2, 5];
pub const DEFAULT_RATE: u8 = 2;

impl HidSource<WinBus> {
    pub fn new(rate: u8) -> Self {
        Self::with_bus(WinBus::default(), rate)
    }
}

impl<B: Bus> HidSource<B> {
    pub fn with_bus(bus: B, rate: u8) -> Self {
        let rate = if RATES.contains(&rate) { rate } else { DEFAULT_RATE };
        HidSource { bus, open: false, interval_ms: 1000 / rate as u64, next_due: 0, next_open: 0, last: Reading::NoDevice, misses: 0, trip: None, trip_misses: 0, trip_retry: 0 }
    }

    /// Abfrage zur Zeit `now` (ms, monoton). Zwischen zwei fälligen Abfragen
    /// kommt der letzte Stand zurück, ohne das Gerät anzusprechen.
    pub fn poll_at(&mut self, now: u64) -> Reading {
        if now >= self.next_due {
            self.next_due = now + self.interval_ms;
            self.last = self.query(now);
        }
        self.last
    }

    fn query(&mut self, now: u64) -> Reading {
        if !self.open {
            if now < self.next_open {
                return self.last;
            }
            if !self.bus.open() {
                return self.drop_link(now, Reading::NoDevice);
            }
            self.open = true;
            self.misses = 0;
            // Antwortet das Gerät überhaupt auf dieses Protokoll?
            if let Err(f) = self.bus.exchange(Cmd::Handshake) {
                return self.failed(now, f);
            }
        }
        let all = match self.bus.exchange(Cmd::Read(REG_ALL)) {
            Ok(f) => f,
            Err(f) => return self.failed(now, f),
        };
        self.misses = 0;
        // Fällt nur der Status aus, gilt der zuletzt gelesene noch ein paar
        // Abfragen weiter; danach ist er unbekannt (kein „kein Alarm“ aus
        // einem alten Stand) und wird nur noch alle `REOPEN_MS` versucht.
        if now >= self.trip_retry {
            match self.bus.exchange(Cmd::Read(REG_OCP)) {
                Ok(f) => {
                    self.trip = Some(parse_ocp(&f));
                    self.trip_misses = 0;
                }
                Err(_) => {
                    self.trip_misses = self.trip_misses.saturating_add(1);
                    if self.trip_misses >= MISS_LIMIT {
                        self.trip = None;
                        self.trip_retry = now + REOPEN_MS;
                    }
                }
            }
        }
        Reading::Data(decode(&all, self.trip))
    }

    /// Abschaltstatus vergessen (Verbindung getrennt): der nächste Stand
    /// darf keinen alten Alarm wieder aufleben lassen.
    fn forget_trip(&mut self) {
        self.trip = None;
        self.trip_misses = 0;
        self.trip_retry = 0;
    }

    fn failed(&mut self, now: u64, f: Fail) -> Reading {
        match f {
            Fail::Gone => self.drop_link(now, Reading::NoDevice),
            Fail::Quiet => {
                self.misses += 1;
                if self.misses >= MISS_LIMIT || !matches!(self.last, Reading::Data(_)) {
                    self.drop_link(now, Reading::NoAnswer)
                } else {
                    self.last
                }
            }
        }
    }

    /// Gerät schließen und nach einer Pause neu suchen.
    fn drop_link(&mut self, now: u64, r: Reading) -> Reading {
        self.bus.close();
        self.open = false;
        self.next_open = now + REOPEN_MS;
        self.forget_trip();
        r
    }

    /// Gerät freigeben, solange eine andere Quelle die Werte liefert.
    fn release(&mut self) {
        self.bus.close();
        self.open = false;
        self.next_due = 0;
        self.next_open = 0;
        self.last = Reading::NoDevice;
        self.forget_trip();
    }
}

impl<B: Bus> PsuSource for HidSource<B> {
    fn poll(&mut self) -> Reading {
        self.poll_at(unsafe { GetTickCount64() })
    }

    fn period_ms(&self) -> u32 {
        self.interval_ms.min(250) as u32
    }

    fn name(&self) -> &'static str {
        "USB"
    }

    fn suspend(&mut self) {
        self.release();
    }
}

// ---------------------------------------------------------------------------
// Windows-Teil: Gerät suchen, öffnen, eine Abfrage mit Fristen
// ---------------------------------------------------------------------------

use windows::core::{w, GUID, PCWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_Device_Interface_ListW, CM_Get_Device_Interface_List_SizeW, CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CR_SUCCESS,
};
use windows::Win32::Devices::HumanInterfaceDevice::HidD_FlushQueue;
use windows::Win32::Foundation::{CloseHandle, ERROR_IO_PENDING, GENERIC_READ, GENERIC_WRITE, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{CreateFileW, ReadFile, WriteFile, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::{CreateEventW, CreateMutexW, ReleaseMutex, WaitForSingleObject};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

const HID_GUID: GUID = GUID::from_u128(0x4d1e55b2_f16f_11cf_88cb_001111000030);
/// Unterstützte Modelle (gleiches Protokoll und Layout): Kennung im
/// Gerätepfad und Name für die Anzeige.
const MODELS: [(&str, &str); 2] = [("vid_0db0&pid_aa6f", "MPG Ai1300TS"), ("vid_0db0&pid_808c", "MPG Ai1600TS")];

/// Fristen einer Abfrage. Sie läuft im Fenster-Thread; im Normalfall
/// antwortet das Netzteil nach 2 bis 3 ms.
const MUTEX_MS: u32 = 30;
const WRITE_MS: u32 = 50;
const READ_MS: u64 = 60;

/// Pfad und Modellname des ersten passenden HID-Geräts.
fn find_device() -> Option<(Vec<u16>, &'static str)> {
    unsafe {
        let mut len = 0u32;
        let flags = CM_GET_DEVICE_INTERFACE_LIST_PRESENT;
        if CM_Get_Device_Interface_List_SizeW(&mut len, &HID_GUID, PCWSTR::null(), flags) != CR_SUCCESS {
            return None;
        }
        let mut buf = vec![0u16; len as usize];
        if CM_Get_Device_Interface_ListW(&HID_GUID, PCWSTR::null(), &mut buf, flags) != CR_SUCCESS {
            return None;
        }
        buf.split(|&c| c == 0).filter(|p| !p.is_empty()).find_map(|p| {
            let s = String::from_utf16_lossy(p).to_lowercase();
            let (_, model) = MODELS.iter().find(|(id, _)| s.contains(id))?;
            let mut v = p.to_vec();
            v.push(0);
            Some((v, *model))
        })
    }
}

/// Modellname, falls ein unterstütztes Netzteil am USB hängt (sendet nichts).
pub fn find_model() -> Option<&'static str> {
    find_device().map(|(_, m)| m)
}

#[derive(Default)]
pub struct WinBus {
    dev: Option<HANDLE>,
    event: Option<HANDLE>,
    /// `Global\MSI_PSU_Mutex`: MSI Center sperrt damit jede seiner Abfragen.
    mutex: Option<HANDLE>,
}

impl WinBus {
    /// Wartet auf eine überlappte Operation; `false` nach Ablauf der Frist
    /// (die Operation ist dann abgebrochen).
    unsafe fn wait(&self, dev: HANDLE, ev: HANDLE, ov: &OVERLAPPED, ms: u32) -> bool {
        if WaitForSingleObject(ev, ms) == WAIT_OBJECT_0 {
            return true;
        }
        let mut n = 0u32;
        let _ = CancelIoEx(dev, Some(ov));
        // Abbruch abwarten, bevor Puffer und OVERLAPPED vom Stack verschwinden
        let _ = GetOverlappedResult(dev, ov, &mut n, true);
        false
    }

    unsafe fn write(&self, dev: HANDLE, ev: HANDLE, out: &[u8; 65]) -> Result<(), Fail> {
        let mut ov = OVERLAPPED { hEvent: ev, ..Default::default() };
        let mut n = 0u32;
        match WriteFile(dev, Some(out), None, Some(&mut ov)) {
            Ok(()) => {}
            Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
                if !self.wait(dev, ev, &ov, WRITE_MS) {
                    return Err(Fail::Quiet);
                }
            }
            Err(_) => return Err(Fail::Gone),
        }
        GetOverlappedResult(dev, &ov, &mut n, false).map_err(|_| Fail::Gone)
    }

    unsafe fn read(&self, dev: HANDLE, ev: HANDLE, ms: u32) -> Result<[u8; 65], Fail> {
        let mut buf = [0u8; 65];
        let mut ov = OVERLAPPED { hEvent: ev, ..Default::default() };
        let mut n = 0u32;
        match ReadFile(dev, Some(&mut buf), None, Some(&mut ov)) {
            Ok(()) => {}
            Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
                if !self.wait(dev, ev, &ov, ms) {
                    return Err(Fail::Quiet);
                }
            }
            Err(_) => return Err(Fail::Gone),
        }
        GetOverlappedResult(dev, &ov, &mut n, false).map_err(|_| Fail::Gone)?;
        if n == 65 {
            Ok(buf)
        } else {
            Err(Fail::Quiet)
        }
    }

    unsafe fn transact(&self, dev: HANDLE, ev: HANDLE, out: &[u8; 65]) -> Result<Frame, Fail> {
        let _ = HidD_FlushQueue(dev);
        self.write(dev, ev, out)?;
        // Windows stellt jede Antwort allen Lesern zu: Antworten auf fremde
        // Anfragen überspringen, bis die Frist abgelaufen ist.
        let end = GetTickCount64() + READ_MS;
        loop {
            let left = end.saturating_sub(GetTickCount64());
            if left == 0 {
                return Err(Fail::Quiet);
            }
            let inp = self.read(dev, ev, left as u32)?;
            if inp[1] == out[1] && inp[2] == out[2] {
                let mut f = [0u8; 64];
                f.copy_from_slice(&inp[1..]);
                return Ok(f);
            }
        }
    }
}

impl Bus for WinBus {
    fn open(&mut self) -> bool {
        self.close();
        let Some((path, _)) = find_device() else { return false };
        unsafe {
            if self.event.is_none() {
                self.event = CreateEventW(None, true, false, PCWSTR::null()).ok();
            }
            if self.mutex.is_none() {
                self.mutex = CreateMutexW(None, false, w!("Global\\MSI_PSU_Mutex")).ok();
            }
            if self.event.is_none() {
                return false;
            }
            let access = (GENERIC_READ | GENERIC_WRITE).0;
            self.dev = CreateFileW(PCWSTR(path.as_ptr()), access, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAG_OVERLAPPED, HANDLE::default()).ok();
        }
        self.dev.is_some()
    }

    fn close(&mut self) {
        if let Some(h) = self.dev.take() {
            unsafe {
                let _ = CloseHandle(h);
            }
        }
    }

    fn exchange(&mut self, cmd: Cmd) -> Result<Frame, Fail> {
        let (Some(dev), Some(ev)) = (self.dev, self.event) else { return Err(Fail::Gone) };
        let out = cmd.report().ok_or(Fail::Quiet)?;
        unsafe {
            if let Some(m) = self.mutex {
                let r = WaitForSingleObject(m, MUTEX_MS);
                if r != WAIT_OBJECT_0 && r != WAIT_ABANDONED {
                    return Err(Fail::Quiet);
                }
            }
            let res = self.transact(dev, ev, &out);
            if let Some(m) = self.mutex {
                let _ = ReleaseMutex(m);
            }
            res
        }
    }
}

impl Drop for WinBus {
    fn drop(&mut self) {
        self.close();
        for h in [self.event.take(), self.mutex.take()].into_iter().flatten() {
            unsafe {
                let _ = CloseHandle(h);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    const E0_LOAD: &[u8; 64] = include_bytes!("../../tests/fixtures/e0_ai1300ts_320w.bin");
    const C1_NORMAL: &[u8; 64] = include_bytes!("../../tests/fixtures/c1_ai1300ts_normal.bin");

    /// Über alle Register: nur die Whitelist ergibt einen Report, und der
    /// ist ein Lesebefehl mit lauter Nullen dahinter.
    #[test]
    fn only_whitelisted_reports() {
        let mut allowed = 0;
        for r in 0..=255u8 {
            match Cmd::Read(r).report() {
                Some(rep) => {
                    allowed += 1;
                    assert!(r == REG_ALL || r == REG_OCP);
                    assert_eq!(rep[..3], [0, 0x51, r]);
                    assert!(rep[3..].iter().all(|&b| b == 0));
                }
                None => assert!(r != REG_ALL && r != REG_OCP),
            }
        }
        assert_eq!(allowed, 2);
        let h = Cmd::Handshake.report().unwrap();
        assert_eq!(h[..3], [0, 0xFA, 0x51]);
        assert!(h[3..].iter().all(|&b| b == 0));
        // Das Typ-Byte 0x50 (Schreiben) kommt in keinem Report vor.
        const { assert!(TYPE_READ != 0x50 && TYPE_HANDSHAKE != 0x50) };
    }

    #[test]
    fn linear11_vectors() {
        assert_eq!(linear11(0xE069), 6.5625);
        assert!((linear11(0xD305) - 12.078).abs() < 0.001);
        assert_eq!(linear11(0x0947), 654.0);
        assert_eq!(linear11(0x1000), 0.0);
        // negative Mantisse: auf 0 begrenzt
        assert_eq!(linear11(0xE7FF), 0.0);
    }

    /// Aufgezeichneter Messblock des Ai1300TS (320 W, Stecker 2 unbenutzt).
    #[test]
    fn decodes_recorded_block() {
        let s = decode(E0_LOAD, Some(parse_ocp(C1_NORMAL)));
        assert_eq!(s.pin(0, 0), Some(2.4375));
        assert_eq!(s.pin(0, 5), Some(2.4375));
        assert_eq!(s.pin(1, 0), Some(0.0));
        assert_eq!(s.get(idx::A12), Some(23.0));
        assert_eq!(s.get(idx::PSU_W), Some(320.0));
        assert_eq!(s.get(idx::EFF), Some(92.5));
        assert_eq!(s.get(idx::TEMP), Some(34.0));
        assert_eq!(s.get(idx::FAN), Some(0.0));
        assert!((s.get(idx::V12).unwrap() - 12.094).abs() < 0.001);
        assert!((s.get(idx::V5).unwrap() - 5.031).abs() < 0.001);
        assert!((s.get(idx::V33).unwrap() - 3.320).abs() < 0.001);
        assert_eq!(s.get(idx::GPU_W), None);
        assert_eq!((s.alarm(0), s.alarm(1)), (Some(false), Some(false)));
        assert_eq!(s.trip, [0, 0]);
        assert!(s.has_psu());
    }

    #[test]
    fn ocp_status_per_connector() {
        let mut f = *C1_NORMAL;
        f[2] = 2;
        f[23] = 3;
        assert_eq!(parse_ocp(&f), [2, 3]);
        let s = decode(E0_LOAD, Some(parse_ocp(&f)));
        assert_eq!((s.alarm(0), s.alarm(1)), (Some(true), Some(true)));
        assert_eq!(s.trip, [2, 3]);
    }

    /// Netzteil-Attrappe: `present` = am USB, `answers` = antwortet;
    /// `script` überschreibt einzelne Abfragen der Reihe nach.
    struct Fake {
        present: bool,
        answers: bool,
        ocp: Frame,
        script: VecDeque<Result<(), Fail>>,
        sent: Vec<Cmd>,
        opens: u32,
    }

    impl Fake {
        fn new() -> Self {
            Fake { present: true, answers: true, ocp: *C1_NORMAL, script: VecDeque::new(), sent: Vec::new(), opens: 0 }
        }
    }

    impl Bus for Fake {
        fn open(&mut self) -> bool {
            self.opens += 1;
            self.present
        }
        fn close(&mut self) {}
        fn exchange(&mut self, cmd: Cmd) -> Result<Frame, Fail> {
            self.sent.push(cmd);
            if let Some(Err(f)) = self.script.pop_front() {
                return Err(f);
            }
            if !self.present {
                return Err(Fail::Gone);
            }
            if !self.answers {
                return Err(Fail::Quiet);
            }
            Ok(match cmd {
                Cmd::Read(REG_ALL) => *E0_LOAD,
                Cmd::Read(_) => self.ocp,
                Cmd::Handshake => [0; 64],
            })
        }
    }

    fn data(r: Reading) -> PsuSnapshot {
        match r {
            Reading::Data(s) => s,
            other => panic!("keine Daten: {other:?}"),
        }
    }

    #[test]
    fn polls_at_the_configured_rate() {
        let mut src = HidSource::with_bus(Fake::new(), 2);
        assert_eq!(src.period_ms(), 250);
        assert_eq!(data(src.poll_at(1000)).get(idx::PSU_W), Some(320.0));
        // Handshake nur einmal, dann je Abfrage Messblock und Status
        assert_eq!(src.bus.sent, [Cmd::Handshake, Cmd::Read(REG_ALL), Cmd::Read(REG_OCP)]);
        // Zwischen zwei fälligen Abfragen: letzter Stand, nichts gesendet
        src.poll_at(1250);
        assert_eq!(src.bus.sent.len(), 3);
        src.poll_at(1500);
        assert_eq!(src.bus.sent.len(), 5);
        assert_eq!(HidSource::with_bus(Fake::new(), 5).period_ms(), 200);
        // unbekannte Rate → Standard
        assert_eq!(HidSource::with_bus(Fake::new(), 9).interval_ms, 500);
    }

    #[test]
    fn missing_device_is_retried() {
        let mut bus = Fake::new();
        bus.present = false;
        let mut src = HidSource::with_bus(bus, 2);
        assert_eq!(src.poll_at(0), Reading::NoDevice);
        assert_eq!(src.poll_at(500), Reading::NoDevice);
        // erst nach der Pause wird neu gesucht
        assert_eq!(src.bus.opens, 1);
        src.bus.present = true;
        assert_eq!(src.poll_at(1500), Reading::NoDevice);
        assert!(matches!(src.poll_at(2000), Reading::Data(_)));
        assert_eq!(src.bus.opens, 2);
    }

    #[test]
    fn single_misses_keep_the_last_values() {
        let mut src = HidSource::with_bus(Fake::new(), 2);
        let first = src.poll_at(0);
        src.bus.script = VecDeque::from([Err(Fail::Quiet), Err(Fail::Quiet)]);
        assert_eq!(src.poll_at(500), first);
        assert_eq!(src.poll_at(1000), first);
        assert!(matches!(src.poll_at(1500), Reading::Data(_)));
        // der Zähler beginnt nach einer guten Abfrage neu
        src.bus.script = VecDeque::from([Err(Fail::Quiet), Err(Fail::Quiet)]);
        assert_eq!(src.poll_at(2000), first);
        assert_eq!(src.poll_at(2500), first);
        assert!(matches!(src.poll_at(3000), Reading::Data(_)));
    }

    #[test]
    fn silent_psu_is_reported_and_recovers() {
        let mut src = HidSource::with_bus(Fake::new(), 2);
        src.poll_at(0);
        src.bus.answers = false;
        assert!(matches!(src.poll_at(500), Reading::Data(_)));
        assert!(matches!(src.poll_at(1000), Reading::Data(_)));
        assert_eq!(src.poll_at(1500), Reading::NoAnswer);
        // Pause, dann neuer Versuch samt Handshake
        assert_eq!(src.poll_at(2000), Reading::NoAnswer);
        assert_eq!(src.poll_at(3500), Reading::NoAnswer);
        src.bus.answers = true;
        assert!(matches!(src.poll_at(5500), Reading::Data(_)));
    }

    #[test]
    fn unplugged_psu_is_gone_at_once() {
        let mut src = HidSource::with_bus(Fake::new(), 2);
        src.poll_at(0);
        src.bus.present = false;
        assert_eq!(src.poll_at(500), Reading::NoDevice);
        src.bus.present = true;
        assert!(matches!(src.poll_at(2500), Reading::Data(_)));
    }

    #[test]
    fn failed_status_query_keeps_the_last_status() {
        let mut src = HidSource::with_bus(Fake::new(), 2);
        src.bus.ocp[2] = 1;
        assert_eq!(data(src.poll_at(0)).trip, [1, 0]);
        // Messblock kommt, Status fällt aus
        src.bus.ocp[2] = 0;
        src.bus.script = VecDeque::from([Ok(()), Err(Fail::Quiet)]);
        assert_eq!(data(src.poll_at(500)).trip, [1, 0]);
        assert_eq!(data(src.poll_at(1000)).trip, [0, 0]);
    }

    /// Antwortet der Status nie, steht kein „kein Alarm“ da, sondern gar
    /// kein Alarmwert; und er wird nur noch selten versucht.
    #[test]
    fn unread_status_is_unknown_not_ok() {
        let mut src = HidSource::with_bus(Fake::new(), 2);
        // Handshake und Messblock kommen, der Status nie
        src.bus.script = VecDeque::from([Ok(()), Ok(()), Err(Fail::Quiet)]);
        let s = data(src.poll_at(0));
        assert_eq!((s.alarm(0), s.alarm(1)), (None, None));
        assert!(s.pins_complete());
        // ein gelesener Status gilt zwei Ausfälle lang weiter, dann nicht mehr
        assert_eq!(data(src.poll_at(500)).alarm(0), Some(false));
        for t in [1000, 1500] {
            src.bus.script = VecDeque::from([Ok(()), Err(Fail::Quiet)]);
            assert_eq!(data(src.poll_at(t)).alarm(0), Some(false));
        }
        src.bus.script = VecDeque::from([Ok(()), Err(Fail::Quiet)]);
        assert_eq!(data(src.poll_at(2000)).alarm(0), None);
        // Pause: bis dahin wird der Status nicht abgefragt
        let n = src.bus.sent.len();
        assert_eq!(data(src.poll_at(2500)).alarm(0), None);
        assert_eq!(src.bus.sent[n..], [Cmd::Read(REG_ALL)]);
        assert_eq!(data(src.poll_at(4000)).alarm(0), Some(false));
    }

    /// Ein alter Abschaltstatus überlebt das Trennen nicht.
    #[test]
    fn status_is_forgotten_with_the_link() {
        let mut src = HidSource::with_bus(Fake::new(), 2);
        src.bus.ocp[2] = 1;
        assert_eq!(data(src.poll_at(0)).alarm(0), Some(true));
        src.suspend();
        src.bus.ocp[2] = 0;
        // Handshake und Messblock kommen, der Status fällt aus
        src.bus.script = VecDeque::from([Ok(()), Ok(()), Err(Fail::Quiet)]);
        assert_eq!(data(src.poll_at(10)).alarm(0), None);
    }

    #[test]
    fn suspend_releases_and_resumes() {
        let mut src = HidSource::with_bus(Fake::new(), 1);
        src.poll_at(0);
        src.suspend();
        // danach sofort wieder abfragbar, mit neuem Handshake
        let n = src.bus.sent.len();
        assert!(matches!(src.poll_at(10), Reading::Data(_)));
        assert_eq!(src.bus.sent[n], Cmd::Handshake);
    }
}
