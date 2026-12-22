//! Messtest für den direkten HID-Zugriff auf das Netzteil
//! (docs/plan-data-sources.md, Abschnitt 6).
//!
//! Sendet ausschließlich Lesebefehle aus der Whitelist (Abschnitt 5.6) und
//! schreibt die Rohdaten in ein Protokoll. Aufruf:
//!
//! ```text
//! cargo run --example hid_probe -- AUSGABEORDNER [SEKUNDEN] [HZ]
//! ```
//!
//! Abbruch, sobald Afterburners Zeitstempel in `MAHMSharedMemory` länger als
//! 4 s stehen bleibt oder fünf Abfragen in Folge scheitern.

use std::fmt::Write as _;
use std::time::{Duration, Instant};
use std::{env, fs, thread};

use windows::core::{w, GUID, PCWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_Device_Interface_ListW, CM_Get_Device_Interface_List_SizeW,
    CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CR_SUCCESS,
};
use windows::Win32::Devices::HumanInterfaceDevice::HidD_FlushQueue;
use windows::Win32::Foundation::{
    ERROR_IO_PENDING, GENERIC_READ, GENERIC_WRITE, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE,
    OPEN_EXISTING,
};
use windows::Win32::System::Memory::{MapViewOfFile, OpenFileMappingW, FILE_MAP_READ};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, ReleaseMutex, WaitForSingleObject,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

const HID_GUID: GUID = GUID::from_u128(0x4d1e55b2_f16f_11cf_88cb_001111000030);
/// MPG Ai1300TS und MPG Ai1600TS (gleiches Layout).
const DEVICE_IDS: [&str; 2] = ["vid_0db0&pid_aa6f", "vid_0db0&pid_808c"];

const TYPE_READ: u8 = 0x51;
const TYPE_HANDSHAKE: u8 = 0xFA;
/// Register, die Afterburner oder MSI Center selbst lesen. Nichts anderes
/// darf gesendet werden.
/// 0x20 (VIN) stand ursprünglich mit darin; das Ai1300TS beantwortet es nicht.
const READ_REGS: [u8; 10] = [0xE0, 0xC1, 0xE1, 0xD0, 0xD1, 0x10, 0x11, 0x12, 0x13, 0x42];
const REG_SERIAL: u8 = 0x13;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Cmd {
    Handshake,
    Read(u8),
}

impl Cmd {
    /// Typ- und Registerbyte; `None` für alles außerhalb der Whitelist.
    fn bytes(self) -> Option<(u8, u8)> {
        match self {
            Cmd::Handshake => Some((TYPE_HANDSHAKE, 0x51)),
            Cmd::Read(r) if READ_REGS.contains(&r) => Some((TYPE_READ, r)),
            Cmd::Read(_) => None,
        }
    }

    /// Der einzige Ort, an dem ein Output-Report entsteht.
    fn report(self) -> Option<[u8; 65]> {
        let (ty, reg) = self.bytes()?;
        let mut out = [0u8; 65];
        out[1] = ty;
        out[2] = reg;
        Some(out)
    }
}

fn linear11(w: u16) -> f32 {
    let exp = (w as i16) >> 11;
    let mant = ((w << 5) as i16) >> 5;
    mant as f32 * (exp as f32).exp2()
}

fn hex(b: &[u8]) -> String {
    let mut s = String::with_capacity(b.len() * 3);
    for x in b {
        let _ = write!(s, "{x:02x} ");
    }
    s.pop();
    s
}

fn ascii(b: &[u8]) -> String {
    b.iter()
        .take_while(|&&c| c != 0)
        .map(|&c| if (0x20..0x7f).contains(&c) { c as char } else { '.' })
        .collect()
}

fn find_device() -> Option<Vec<u16>> {
    unsafe {
        let mut len = 0u32;
        let flags = CM_GET_DEVICE_INTERFACE_LIST_PRESENT;
        if CM_Get_Device_Interface_List_SizeW(&mut len, &HID_GUID, PCWSTR::null(), flags)
            != CR_SUCCESS
        {
            return None;
        }
        let mut buf = vec![0u16; len as usize];
        if CM_Get_Device_Interface_ListW(&HID_GUID, PCWSTR::null(), &mut buf, flags) != CR_SUCCESS {
            return None;
        }
        buf.split(|&c| c == 0).filter(|p| !p.is_empty()).find_map(|p| {
            let s = String::from_utf16_lossy(p).to_lowercase();
            DEVICE_IDS.iter().any(|id| s.contains(id)).then(|| {
                let mut v = p.to_vec();
                v.push(0);
                v
            })
        })
    }
}

#[derive(Default)]
struct Stats {
    ok: u32,
    timeouts: u32,
    foreign: u32,
    mutex_busy: u32,
    other: u32,
    sum_ms: f64,
    max_ms: f64,
}

struct Probe {
    dev: HANDLE,
    ev: HANDLE,
    mutex: Option<HANDLE>,
    stats: Stats,
}

impl Probe {
    unsafe fn write(&self, out: &[u8; 65]) -> Result<(), String> {
        let mut ov = OVERLAPPED { hEvent: self.ev, ..Default::default() };
        let mut n = 0u32;
        match WriteFile(self.dev, Some(out), None, Some(&mut ov)) {
            Ok(()) => {}
            Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
                if WaitForSingleObject(self.ev, 200) != WAIT_OBJECT_0 {
                    let _ = CancelIoEx(self.dev, Some(&ov));
                    let _ = GetOverlappedResult(self.dev, &ov, &mut n, true);
                    return Err("write timeout".into());
                }
            }
            Err(e) => return Err(format!("WriteFile: {e}")),
        }
        GetOverlappedResult(self.dev, &ov, &mut n, false).map_err(|e| format!("write: {e}"))
    }

    unsafe fn read(&self, timeout_ms: u32) -> Result<[u8; 65], String> {
        let mut buf = [0u8; 65];
        let mut ov = OVERLAPPED { hEvent: self.ev, ..Default::default() };
        let mut n = 0u32;
        match ReadFile(self.dev, Some(&mut buf), None, Some(&mut ov)) {
            Ok(()) => {}
            Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
                if WaitForSingleObject(self.ev, timeout_ms) != WAIT_OBJECT_0 {
                    let _ = CancelIoEx(self.dev, Some(&ov));
                    let _ = GetOverlappedResult(self.dev, &ov, &mut n, true);
                    return Err("read timeout".into());
                }
            }
            Err(e) => return Err(format!("ReadFile: {e}")),
        }
        GetOverlappedResult(self.dev, &ov, &mut n, false).map_err(|e| format!("read: {e}"))?;
        if n != 65 {
            return Err(format!("short read ({n} bytes)"));
        }
        Ok(buf)
    }

    /// Eine Abfrage. Liefert die 64 Nutzbytes ohne Report-ID (Sicht von hidapi:
    /// Echo in [0] und [1], Daten ab [2]).
    fn transact(&mut self, cmd: Cmd) -> Result<[u8; 64], String> {
        let out = cmd.report().ok_or("not whitelisted")?;
        let t0 = Instant::now();
        let res = unsafe {
            let mut locked = false;
            if let Some(m) = self.mutex {
                let w = WaitForSingleObject(m, 200);
                if w != WAIT_OBJECT_0 && w != WAIT_ABANDONED {
                    self.stats.mutex_busy += 1;
                    return Err("mutex busy".into());
                }
                locked = true;
            }
            let r = self.exchange(&out);
            if locked {
                let _ = ReleaseMutex(self.mutex.unwrap());
            }
            r
        };
        match &res {
            Ok(_) => {
                let ms = t0.elapsed().as_secs_f64() * 1000.0;
                self.stats.ok += 1;
                self.stats.sum_ms += ms;
                self.stats.max_ms = self.stats.max_ms.max(ms);
            }
            Err(e) if e.contains("timeout") => self.stats.timeouts += 1,
            Err(_) => self.stats.other += 1,
        }
        res
    }

    unsafe fn exchange(&mut self, out: &[u8; 65]) -> Result<[u8; 64], String> {
        let _ = HidD_FlushQueue(self.dev);
        self.write(out)?;
        // Antworten auf Anfragen anderer Programme verwerfen (höchstens zwei).
        for _ in 0..3 {
            let inp = self.read(200)?;
            if inp[1] == out[1] && inp[2] == out[2] {
                let mut p = [0u8; 64];
                p.copy_from_slice(&inp[1..]);
                return Ok(p);
            }
            self.stats.foreign += 1;
        }
        Err("echo mismatch".into())
    }
}

/// Afterburners Zeitstempel (Sekunden) als Lebenszeichen seines Abfrage-Threads.
struct Mahm(*const u8);

impl Mahm {
    fn open() -> Option<Self> {
        unsafe {
            let h = OpenFileMappingW(FILE_MAP_READ.0, false, w!("MAHMSharedMemory")).ok()?;
            let v = MapViewOfFile(h, FILE_MAP_READ, 0, 0, 0);
            (!v.Value.is_null()).then_some(Mahm(v.Value as *const u8))
        }
    }
    fn time(&self) -> Option<i32> {
        unsafe {
            let sig = std::ptr::read_unaligned(self.0 as *const u32);
            (sig == 0x4D41_484D).then(|| std::ptr::read_unaligned(self.0.add(20) as *const i32))
        }
    }
}

struct Watch {
    mahm: Option<Mahm>,
    last: Option<i32>,
    changed: Instant,
}

impl Watch {
    fn new() -> Self {
        let mahm = Mahm::open();
        let last = mahm.as_ref().and_then(Mahm::time);
        Watch { mahm, last, changed: Instant::now() }
    }
    /// `true`, wenn Afterburner läuft und sein Zeitstempel seit über 4 s steht.
    fn frozen(&mut self) -> bool {
        let Some(t) = self.mahm.as_ref().and_then(Mahm::time) else { return false };
        if Some(t) != self.last {
            self.last = Some(t);
            self.changed = Instant::now();
        }
        self.changed.elapsed() > Duration::from_secs(4)
    }
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let Some(dir) = args.get(1) else {
        eprintln!("usage: hid_probe OUTDIR [SECONDS] [HZ]");
        std::process::exit(2);
    };
    let secs: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(30).min(120);
    let hz: u64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(10).clamp(1, 20);
    fs::create_dir_all(dir).expect("output dir");

    let mut log = String::new();
    macro_rules! out {
        ($($a:tt)*) => {{ let l = format!($($a)*); println!("{l}"); log.push_str(&l); log.push('\n'); }};
    }
    let code = (|| -> Result<(), String> {
        let path = find_device().ok_or("PSU HID device not found")?;
        let (dev, ev, mutex) = unsafe {
            let dev = CreateFileW(
                PCWSTR(path.as_ptr()),
                (GENERIC_READ | GENERIC_WRITE).0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                HANDLE::default(),
            )
            .map_err(|e| format!("open device: {e}"))?;
            let ev = CreateEventW(None, true, false, PCWSTR::null()).map_err(|e| e.to_string())?;
            let mutex = CreateMutexW(None, false, w!("Global\\MSI_PSU_Mutex"));
            (dev, ev, mutex)
        };
        match &mutex {
            Ok(_) => out!("mutex: ok"),
            Err(e) => out!("mutex: unavailable ({e}), continuing without"),
        }
        let mut p = Probe { dev, ev, mutex: mutex.ok(), stats: Stats::default() };
        let mut watch = Watch::new();
        out!("afterburner (MAHM): {}", if watch.last.is_some() { "running" } else { "not found" });
        let start = Instant::now();

        // 1. Handshake und Stammdaten
        let h = p.transact(Cmd::Handshake)?;
        out!("handshake: \"{}\"  raw {}", ascii(&h[2..]), hex(&h));
        // Kollisionstest: `stress` fragt E0 ohne Pause (oder mit HZ), `mixed`
        // wechselt zwischen E0 und C1, damit Afterburner fremde Echos sieht.
        let mode = args.get(2).map(String::as_str).unwrap_or("");
        if mode == "stress" || mode == "mixed" {
            let secs: u64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(60).min(7200);
            let hz: u64 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(0).min(1000);
            out!("{mode}: {secs} s, {}", if hz == 0 { "no pause".to_string() } else { format!("{hz} Hz") });
            let t0 = Instant::now();
            let (mut n, mut fails_in_row, mut mark) = (0u64, 0u32, 1u64);
            while t0.elapsed() < Duration::from_secs(secs) {
                if let Some(us) = 1_000_000u64.checked_div(hz) {
                    let due = Duration::from_micros(us * n);
                    if let Some(d) = due.checked_sub(t0.elapsed()) {
                        thread::sleep(d);
                    }
                }
                let cmd = if mode == "mixed" && n % 2 == 1 { Cmd::Read(0xC1) } else { Cmd::Read(0xE0) };
                n += 1;
                match p.transact(cmd) {
                    Ok(_) => fails_in_row = 0,
                    Err(e) => {
                        fails_in_row += 1;
                        out!("{:7} {cmd:?} FAILED {e}", start.elapsed().as_millis());
                        if fails_in_row >= 20 {
                            return Err("ABORT: twenty failed queries in a row".into());
                        }
                    }
                }
                if watch.frozen() {
                    return Err(format!("ABORT after {n} queries: Afterburner timestamp frozen for more than 4 s"));
                }
                if t0.elapsed().as_secs() >= mark * 30 {
                    mark += 1;
                    let s = &p.stats;
                    out!(
                        "{:4} s: ok {}, timeouts {}, foreign {}, mutex busy {}, other {}, max {:.2} ms",
                        t0.elapsed().as_secs(), s.ok, s.timeouts, s.foreign, s.mutex_busy, s.other, s.max_ms
                    );
                }
            }
            let s = &p.stats;
            out!(
                "done: queries {n}, ok {}, timeouts {}, foreign responses {}, mutex busy {}, other errors {}, avg {:.2} ms, max {:.2} ms",
                s.ok, s.timeouts, s.foreign, s.mutex_busy, s.other,
                if s.ok > 0 { s.sum_ms / s.ok as f64 } else { 0.0 }, s.max_ms
            );
            for _ in 0..30 {
                thread::sleep(Duration::from_millis(200));
                if watch.frozen() {
                    return Err("ABORT: Afterburner timestamp frozen after the test".into());
                }
            }
            out!("afterburner timestamp still advancing: {}", watch.last.is_some());
            return Ok(());
        }

        for r in [0x10, 0x11, 0x12, 0x13] {
            match p.transact(Cmd::Read(r)) {
                Ok(d) if r == REG_SERIAL => out!("reg {r:02x}: (serial, {} chars, not logged)", ascii(&d[2..]).len()),
                Ok(d) => out!("reg {r:02x}: \"{}\"  raw {}", ascii(&d[2..]), hex(&d)),
                Err(e) => out!("reg {r:02x}: FAILED {e}"),
            }
            thread::sleep(Duration::from_millis(100));
        }

        // 2./3. Einzelregister, vor und nach dem Ratentest
        let singles = |p: &mut Probe, log: &mut String, tag: &str, start: Instant| {
            for r in [0xC1, 0xE1, 0xD0, 0xD1, 0x42] {
                let l = match p.transact(Cmd::Read(r)) {
                    Ok(d) => {
                        if r == 0xC1 {
                            let _ = fs::write(format!("{dir}/c1_{tag}.bin"), d);
                        }
                        format!("{:7} {tag} reg {r:02x}: {}", start.elapsed().as_millis(), hex(&d))
                    }
                    Err(e) => format!("{:7} {tag} reg {r:02x}: FAILED {e}", start.elapsed().as_millis()),
                };
                println!("{l}");
                log.push_str(&l);
                log.push('\n');
                thread::sleep(Duration::from_millis(100));
            }
        };
        singles(&mut p, &mut log, "before", start);

        // Ratentest: READ_ALL
        out!("rate test: {secs} s at {hz} Hz");
        let period = Duration::from_millis(1000 / hz);
        let total = secs * hz;
        let mut prev: Option<[u8; 64]> = None;
        let (mut changes, mut pin_changes, mut fails_in_row) = (0u32, 0u32, 0u32);
        let mut change_times: Vec<u128> = Vec::new();
        let t_rate = Instant::now();
        for i in 0..total {
            let due = period * i as u32;
            if let Some(d) = due.checked_sub(t_rate.elapsed()) {
                thread::sleep(d);
            }
            if watch.frozen() {
                return Err("ABORT: Afterburner timestamp frozen for more than 4 s".into());
            }
            let t = start.elapsed().as_millis();
            match p.transact(Cmd::Read(0xE0)) {
                Ok(d) => {
                    fails_in_row = 0;
                    if let Some(q) = prev {
                        if q[2..] != d[2..] {
                            changes += 1;
                            change_times.push(t);
                        }
                        if q[8..32] != d[8..32] {
                            pin_changes += 1;
                        }
                    } else {
                        let _ = fs::write(format!("{dir}/e0_first.bin"), d);
                    }
                    prev = Some(d);
                    let _ = writeln!(log, "{t:7} e0 {}", hex(&d));
                }
                Err(e) => {
                    fails_in_row += 1;
                    out!("{t:7} e0 FAILED {e}");
                    if fails_in_row >= 5 {
                        return Err("ABORT: five failed queries in a row".into());
                    }
                }
            }
        }
        if let Some(d) = prev {
            let _ = fs::write(format!("{dir}/e0_last.bin"), d);
            let words: Vec<String> = (0..31)
                .map(|i| {
                    let w = u16::from_le_bytes([d[2 + 2 * i], d[3 + 2 * i]]);
                    format!("{i}:{w:04x}={:.3}", linear11(w))
                })
                .collect();
            out!("last e0 words: {}", words.join("  "));
        }
        let gaps: Vec<u128> = change_times.windows(2).map(|w| w[1] - w[0]).collect();
        let mut sorted = gaps.clone();
        sorted.sort_unstable();
        out!(
            "samples {total}, block changes {changes}, pin changes {pin_changes}, gap between changes ms: min {:?} median {:?} max {:?}",
            sorted.first(),
            sorted.get(sorted.len() / 2),
            sorted.last()
        );

        thread::sleep(Duration::from_millis(200));
        singles(&mut p, &mut log, "after", start);

        let s = &p.stats;
        out!(
            "transactions ok {}, timeouts {}, foreign responses {}, mutex busy {}, other errors {}, avg {:.2} ms, max {:.2} ms",
            s.ok, s.timeouts, s.foreign, s.mutex_busy, s.other,
            if s.ok > 0 { s.sum_ms / s.ok as f64 } else { 0.0 }, s.max_ms
        );
        // Nachlauf: lebt Afterburners Abfrage noch?
        for _ in 0..25 {
            thread::sleep(Duration::from_millis(200));
            if watch.frozen() {
                return Err("ABORT: Afterburner timestamp frozen after the test".into());
            }
        }
        out!("afterburner timestamp still advancing: {}", watch.last.is_some());
        Ok(())
    })();
    if let Err(e) = &code {
        out!("{e}");
    }
    fs::write(format!("{dir}/hid_probe.log"), &log).expect("write log");
    std::process::exit(if code.is_ok() { 0 } else { 1 });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Über alle 65 536 Kombinationen: nur Whitelist-Befehle ergeben einen Report.
    #[test]
    fn only_whitelisted_reports() {
        let mut allowed = 0;
        for r in 0..=255u8 {
            match Cmd::Read(r).report() {
                Some(rep) => {
                    allowed += 1;
                    assert!(READ_REGS.contains(&r));
                    assert_eq!(rep[0], 0);
                    assert_eq!(rep[1], 0x51);
                    assert_eq!(rep[2], r);
                    assert!(rep[3..].iter().all(|&b| b == 0));
                }
                None => assert!(!READ_REGS.contains(&r)),
            }
        }
        assert_eq!(allowed, READ_REGS.len());
        let h = Cmd::Handshake.report().unwrap();
        assert_eq!(&h[..3], &[0, 0xFA, 0x51]);
        assert!(h[3..].iter().all(|&b| b == 0));
        // Schreiben (0x50) und Speichern (0xF1) sind nicht darstellbar.
        assert!(!READ_REGS.contains(&0xF1) && !READ_REGS.contains(&0xC0));
        const { assert!(TYPE_READ != 0x50 && TYPE_HANDSHAKE != 0x50) };
    }

    #[test]
    fn linear11_vectors() {
        assert_eq!(linear11(0xE069), 6.5625);
        // 773 × 2⁻⁶; 3092 × 2⁻⁸ aus der Analyse passt nicht in 11 Bit.
        assert!((linear11(0xD305) - 12.078).abs() < 0.001);
    }
}
