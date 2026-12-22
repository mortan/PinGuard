//! Simulierter Afterburner zum Testen der Fehlerfälle.
//!
//! Legt eine benannte Section im Format von `MAHMSharedMemory` an und spielt
//! Szenarien ab (Überstrom, Schieflast, hängender oder beendeter Afterburner
//! usw.). PinGuard liest sie über `--mahm-name` auf dem echten Produktionsweg.
//!
//! Nur in Tests und mit dem Cargo-Feature `sim` übersetzt; der Release-Build
//! enthält davon nichts. Aufruf und Checkliste: `docs/test-protocol.md`.
//!
//! Die Szenarien sind Daten: `cargo test` spielt jedes in virtueller Zeit
//! gegen `MahmSource` und `Monitor` ab und prüft die bei jedem Szenario
//! hinterlegte Erwartung. Texte für den Tester sind englisch wie die Doku.

// Teile werden nur von den Tests bzw. nur vom Abspieler (`run`) genutzt.
#![allow(dead_code)]

use super::mahm::SIGNATURE;
use crate::model::{idx, Fault, PINS, SOURCE_NAMES};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::System::Memory::{
    CreateFileMappingW, MapViewOfFile, UnmapViewOfFile, FILE_MAP_WRITE, MEMORY_MAPPED_VIEW_ADDRESS, PAGE_READWRITE,
};

/// Größe eines Eintrags und des Kopfs im erzeugten Abbild.
pub const ES: usize = 1324;
pub const HS: usize = 32;
/// Zeitstempel im Kopf eines mit `build` erzeugten Abbilds.
pub const TIME0: i32 = 1234;
/// Platz in der Section des Abspielers (Einträge); wie bei Afterburner
/// bleibt die Section gleich groß, wenn sich die Anzahl der Quellen ändert.
const CAPACITY: usize = 40;

/// Ein Eintrag: Name, Einheit, Wert, GPU-Index.
pub type Entry<'a> = (&'a str, &'a str, f32, u32);

fn put_str(buf: &mut [u8], o: usize, s: &str) {
    buf[o..o + s.len()].copy_from_slice(s.as_bytes());
}

/// Baut ein Abbild (Kopf v2.0 und Einträge) mit dem Zeitstempel `TIME0`.
pub fn build(entries: &[Entry]) -> Vec<u8> {
    let mut b = vec![0u8; HS + entries.len() * ES];
    b[0..4].copy_from_slice(&SIGNATURE.to_le_bytes());
    b[4..8].copy_from_slice(&0x0002_0000u32.to_le_bytes());
    b[8..12].copy_from_slice(&(HS as u32).to_le_bytes());
    b[12..16].copy_from_slice(&(entries.len() as u32).to_le_bytes());
    b[16..20].copy_from_slice(&(ES as u32).to_le_bytes());
    b[20..24].copy_from_slice(&TIME0.to_le_bytes());
    for (i, (name, unit, v, gpu)) in entries.iter().enumerate() {
        let o = HS + i * ES;
        put_str(&mut b, o, name);
        put_str(&mut b, o + 260, unit);
        b[o + 1300..o + 1304].copy_from_slice(&v.to_le_bytes());
        b[o + 1316..o + 1320].copy_from_slice(&gpu.to_le_bytes());
        b[o + 1320..o + 1324].copy_from_slice(&0xF6u32.to_le_bytes());
    }
    b
}

/// Echte benannte Section mit simuliertem Afterburner-Inhalt.
pub struct Section {
    handle: HANDLE,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
    len: usize,
    pub name: String,
}

impl Section {
    /// Legt die Section `name` mit `len` Bytes an. Gibt es sie noch (ein
    /// Leser hält sie offen), wird die vorhandene geöffnet.
    pub fn create(name: &str, len: usize) -> Option<Section> {
        let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        unsafe {
            let handle = CreateFileMappingW(INVALID_HANDLE_VALUE, None, PAGE_READWRITE, 0, len as u32, PCWSTR(wide.as_ptr())).ok()?;
            let view = MapViewOfFile(handle, FILE_MAP_WRITE, 0, 0, len);
            if view.Value.is_null() {
                let _ = CloseHandle(handle);
                return None;
            }
            Some(Section { handle, view, len, name: name.to_string() })
        }
    }

    /// Section mit eindeutigem Namen für einen Unit-Test, gefüllt mit `content`.
    pub fn new(tag: &str, content: &[u8]) -> Section {
        let sec = Section::create(&test_name(tag), content.len()).expect("Section anlegen");
        sec.write(0, content);
        sec
    }

    pub fn write(&self, o: usize, bytes: &[u8]) {
        assert!(o + bytes.len() <= self.len);
        // SAFETY: Die View ist `len` Bytes groß und beschreibbar.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), (self.view.Value as *mut u8).add(o), bytes.len()) }
    }

    pub fn put_u32(&self, o: usize, v: u32) {
        self.write(o, &v.to_le_bytes());
    }
}

impl Drop for Section {
    fn drop(&mut self) {
        unsafe {
            let _ = UnmapViewOfFile(self.view);
            let _ = CloseHandle(self.handle);
        }
    }
}

/// Name einer Test-Section: je Prozess und Test eindeutig.
pub fn test_name(tag: &str) -> String {
    format!("PinGuardTest_{}_{}", std::process::id(), tag)
}

// ---------------------------------------------------------------------------
// Szenarien
// ---------------------------------------------------------------------------

/// Zustand des simulierten Afterburner in einer Phase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    /// Fragt ab: Werte und Zeitstempel werden alle `period_s` geschrieben.
    Running,
    /// Hängt: die Section bleibt, nichts wird mehr geschrieben.
    Frozen,
    /// Beendet sich sauber: Signatur `0xDEAD`.
    Dead,
    /// Läuft nicht: der Simulator schließt seine Section. Hält PinGuard sie
    /// noch offen, bleibt sie mit dem letzten Stand bestehen (wie nach einem
    /// hart beendeten Afterburner).
    Gone,
    /// Unbrauchbarer Kopf (Eintragsgröße zu klein).
    Corrupt,
}

/// Welche Einträge die Section enthält.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// Alle PSU-Quellen, dazu ein paar fremde Einträge.
    Full,
    /// Dieselben Einträge in anderer Reihenfolge.
    Reordered,
    /// Ohne die Quelle von Stecker 1, Pin 2.
    MissingPin,
    /// Ohne PSU-Quellen (Plugin nicht aktiviert).
    NoPsu,
    /// PSU-Quellen vorhanden, alle Werte `FLT_MAX`.
    Invalid,
}

/// Ein Abschnitt eines Szenarios mit gleichbleibendem Zustand.
#[derive(Clone, Copy, Debug)]
pub struct Phase {
    pub secs: u32,
    pub link: Link,
    pub layout: Layout,
    /// Pin-Ströme je Stecker in A
    pub pins: [[f32; PINS]; 2],
    /// Alarm-Flags des Netzteils je Stecker
    pub alarm: [bool; 2],
    /// Abfrageintervall des simulierten Afterburner
    pub period_s: u32,
    /// Was PinGuard in dieser Phase zeigen soll.
    pub expect: &'static str,
}

/// Normalbetrieb: 7,5 A je Pin auf Stecker 1 (540 W), Stecker 2 unbelegt.
const BASE: [f32; PINS] = [7.5; PINS];
const OFF: [f32; PINS] = [0.0; PINS];

impl Phase {
    const fn ok(secs: u32) -> Phase {
        Phase { secs, link: Link::Running, layout: Layout::Full, pins: [BASE, OFF], alarm: [false; 2], period_s: 1, expect: "normal: all pins green at 7.5 A, no alarm active" }
    }
    const fn c1(mut self, pins: [f32; PINS]) -> Phase {
        self.pins[0] = pins;
        self
    }
    const fn c2(mut self, pins: [f32; PINS]) -> Phase {
        self.pins[1] = pins;
        self
    }
    const fn alarm(mut self, c1: bool, c2: bool) -> Phase {
        self.alarm = [c1, c2];
        self
    }
    const fn link(mut self, link: Link) -> Phase {
        self.link = link;
        self
    }
    const fn layout(mut self, layout: Layout) -> Phase {
        self.layout = layout;
        self
    }
    const fn period(mut self, s: u32) -> Phase {
        self.period_s = s;
        self
    }
    const fn expect(mut self, text: &'static str) -> Phase {
        self.expect = text;
        self
    }
    /// Stecker 1 mit Pin 3 auf `a` A, die übrigen im Normalbetrieb.
    const fn pin3(secs: u32, a: f32) -> Phase {
        Phase::ok(secs).c1([7.5, 7.5, a, 7.5, 7.5, 7.5])
    }
}

/// Ein Testfall: Ablauf und Erwartung mit Standardeinstellungen.
pub struct Scenario {
    pub name: &'static str,
    /// Kurzbeschreibung mit den Nummern aus dem Fehlerkatalog
    pub about: &'static str,
    pub phases: &'static [Phase],
    /// Wie oft welcher Alarm neu auslöst (steigende Flanken)
    pub raises: &'static [(Fault, u32)],
    /// Abfolge der Zustände der Quelle ohne Wiederholungen: `data` oder der
    /// Schlüssel aus `Reading::cause_key`
    pub readings: &'static [&'static str],
}

impl Scenario {
    pub fn total_secs(&self) -> u32 {
        self.phases.iter().map(|p| p.secs).sum()
    }

    /// Phase zur Zeit `t_ms` nach dem Start; nach dem Ende bleibt die letzte.
    pub fn phase_at(&self, t_ms: u64) -> usize {
        let mut end = 0u64;
        for (i, p) in self.phases.iter().enumerate() {
            end += p.secs as u64 * 1000;
            if t_ms < end {
                return i;
            }
        }
        self.phases.len() - 1
    }
}

pub fn scenario(name: &str) -> Option<&'static Scenario> {
    SCENARIOS.iter().find(|s| s.name == name)
}

/// Alle Szenarien. Jedes endet im Normalbetrieb; der Abspieler hält diesen
/// Stand, bis das nächste gewählt wird.
pub const SCENARIOS: &[Scenario] = &[
    Scenario { name: "ok", about: "baseline, steady 540 W (resource measurement)", phases: &[Phase::ok(10)], raises: &[], readings: &["data"] },
    Scenario {
        name: "warn",
        about: "B2: one pin in the yellow range",
        phases: &[Phase::ok(5), Phase::pin3(8, 8.8).expect("pin 3 yellow at 8.80 A, highest-pin figure yellow, tray icon yellow, no alarm"), Phase::ok(5)],
        raises: &[],
        readings: &["data"],
    },
    Scenario {
        name: "overcurrent",
        about: "B1: one pin above the red limit",
        phases: &[
            Phase::ok(5),
            Phase::pin3(8, 9.6).expect("pin 3 red at 9.60 A, OVERCURRENT red, one beep, tray icon red, imbalance figure yellow (22 %)"),
            Phase::ok(5).expect("pins green again, OVERCURRENT orange outline (latched); tooltip: time, pin 3: 9.6 A, duration 8 s"),
        ],
        raises: &[(Fault::OverCurrent, 1)],
        readings: &["data"],
    },
    Scenario {
        name: "spike",
        about: "B8: overcurrent for one second only",
        phases: &[
            Phase::ok(5),
            Phase::pin3(1, 9.6).expect("short red flash on pin 3, one beep"),
            Phase::ok(8).expect("OVERCURRENT stays latched (orange), peak line of pin 3 at 9.6 A, tooltip shows the spike"),
        ],
        raises: &[(Fault::OverCurrent, 1)],
        readings: &["data"],
    },
    Scenario {
        name: "flutter",
        about: "B9: pin hovering around the red limit (9.25 / 9.15 A every second)",
        phases: &[
            Phase::ok(5),
            Phase::pin3(1, 9.25).expect("OVERCURRENT red, exactly one beep for the whole hovering period (8 s)"),
            Phase::pin3(1, 9.15).expect("pin 3 yellow, OVERCURRENT stays red (clears only below 8.9 A)"),
            Phase::pin3(1, 9.25).expect("no second beep"),
            Phase::pin3(1, 9.15).expect("still active"),
            Phase::pin3(1, 9.25).expect("still active, no beep"),
            Phase::pin3(1, 9.15).expect("still active"),
            Phase::pin3(1, 9.25).expect("still active, no beep"),
            Phase::pin3(1, 9.15).expect("still active"),
            Phase::ok(6).expect("OVERCURRENT latched; event log has ONE overcurrent line; tooltip duration 8 s"),
        ],
        raises: &[(Fault::OverCurrent, 1)],
        readings: &["data"],
    },
    Scenario {
        name: "imbalance",
        about: "B3: imbalance in percent mode, minimum load, hysteresis",
        phases: &[
            Phase::ok(4),
            Phase::ok(6).c1([2.0, 0.0, 1.9, 1.9, 1.9, 1.9]).expect("low load (9.6 A total), pin 2 at 0 A: NO alarm, imbalance figure stays white (below the 20 A minimum load)"),
            Phase::ok(8).c1([8.0, 5.6, 5.6, 5.6, 5.6, 5.6]).expect("IMBALANCE red (33 %), imbalance figure red, pin 1 red (the outlier), one beep with default settings"),
            Phase::ok(5).c1([7.68, 5.664, 5.664, 5.664, 5.664, 5.664]).expect("28 %: IMBALANCE stays red (clears only below 27 %), figure yellow"),
            Phase::ok(5).expect("IMBALANCE latched; tooltip: peak 33 %, duration 13 s"),
        ],
        raises: &[(Fault::Imbalance, 1)],
        readings: &["data"],
    },
    Scenario {
        name: "dead-pin",
        about: "B5: one pin carries nothing, the other five take over",
        phases: &[
            Phase::ok(4),
            Phase::ok(8).c1([9.0, 0.0, 9.0, 9.0, 9.0, 9.0]).expect("pin 2 empty at 0.00 A, the others yellow at 9.00 A, IMBALANCE red (100 %), no OVERCURRENT"),
            Phase::ok(5).expect("IMBALANCE latched"),
        ],
        raises: &[(Fault::Imbalance, 1)],
        readings: &["data"],
    },
    Scenario {
        name: "psu-alarm",
        about: "B6: alarm flag reported by the PSU, connector 1 then connector 2",
        phases: &[
            Phase::ok(4),
            Phase::ok(4).alarm(true, false).expect("ALARM C1 red, one beep"),
            Phase::ok(3).expect("ALARM C1 latched"),
            Phase::ok(4).alarm(false, true).expect("an ALARM C2 field appears (connector 2 is unused) and is red, one beep"),
            Phase::ok(5).expect("both latched; after a click on the status line ALARM C2 disappears again"),
        ],
        raises: &[(Fault::Alarm1, 1), (Fault::Alarm2, 1)],
        readings: &["data"],
    },
    Scenario {
        name: "multi",
        about: "B7: three alarms in the same moment",
        phases: &[
            Phase::ok(4),
            Phase::ok(6).c1([9.6, 0.0, 9.0, 9.0, 9.0, 9.0]).alarm(true, false).expect("ALARM C1, OVERCURRENT and IMBALANCE red at once, ONE beep, three event log lines with the same time"),
            Phase::ok(5).expect("all three latched; minimal view shows the first alarm and \"+2\""),
        ],
        raises: &[(Fault::Alarm1, 1), (Fault::OverCurrent, 1), (Fault::Imbalance, 1)],
        readings: &["data"],
    },
    Scenario {
        name: "dual",
        about: "B1/B11: connector 2 comes into use, overcurrent on connector 2",
        phases: &[
            Phase::ok(4),
            Phase::ok(6).c2([8.0; PINS]).expect("layout switches to two connectors (12 bars), power is the sum of both (about 1120 W)"),
            Phase::ok(6).c2([8.0, 8.0, 8.0, 8.0, 9.5, 8.0]).expect("OVERCURRENT red, highest pin shown as 9.5 A 2.5, one beep"),
            Phase::ok(5).expect("back to one connector; ALARM C2 field stays visible (connector 2 was used); tooltip: connector 2, pin 5: 9.5 A"),
        ],
        raises: &[(Fault::OverCurrent, 1)],
        readings: &["data"],
    },
    Scenario {
        name: "late-start",
        about: "A1/A2: Afterburner is started after PinGuard (restart PinGuard, then start the simulator with this scenario)",
        phases: &[
            Phase::ok(8).link(Link::Gone).expect("notice \"Afterburner not running / waiting for data\", tray icon grey, NO latched alarm, no beep, no log line"),
            Phase::ok(8).expect("values appear within 2 s, connection dot green"),
        ],
        raises: &[],
        readings: &["offline", "data"],
    },
    Scenario {
        name: "quit",
        about: "A3: Afterburner is closed normally and started again",
        phases: &[
            Phase::ok(5),
            Phase::ok(1).link(Link::Dead).expect("at once: notice \"Afterburner not running\", connection dot solid orange with \"no data\", frame orange (not red), tray icon grey"),
            Phase::ok(7).link(Link::Gone).expect("still not running; history chart shows a gap"),
            Phase::ok(8).expect("values back within 2 s, connection dot with orange ring (latched); event log: offline"),
        ],
        raises: &[(Fault::NoData, 1)],
        readings: &["data", "offline", "data"],
    },
    Scenario {
        name: "kill",
        about: "A4: Afterburner is killed or crashes",
        phases: &[
            Phase::ok(5),
            Phase::ok(16).link(Link::Gone).expect("values freeze for about 10 s, then \"Afterburner not responding\", about 2 s later \"Afterburner not running\""),
            Phase::ok(8).expect("values back within 2 s; event log: stalled"),
        ],
        raises: &[(Fault::NoData, 1)],
        readings: &["data", "stalled", "offline", "data"],
    },
    Scenario {
        name: "stall",
        about: "A5: Afterburner hangs for 20 s and recovers",
        phases: &[
            Phase::ok(5),
            Phase::ok(20).link(Link::Frozen).expect("values freeze for about 10 s, then \"Afterburner not responding / values frozen\"; it stays that way, the old values never count as fresh"),
            Phase::ok(8).expect("values back within 2 s; event log: stalled"),
        ],
        raises: &[(Fault::NoData, 1)],
        readings: &["data", "stalled", "data"],
    },
    Scenario {
        name: "slow",
        about: "A12: Afterburner polls only every 15 s",
        phases: &[
            Phase::ok(5),
            Phase::ok(50).period(15).expect("ONE \"not responding\" notice after about 10 s (period not known yet), values back after the next update, then no further notice"),
            Phase::ok(8).expect("normal again"),
        ],
        raises: &[(Fault::NoData, 1)],
        readings: &["data", "stalled", "data"],
    },
    Scenario {
        name: "no-plugin",
        about: "A6: the PSU sources disappear from Afterburner",
        phases: &[
            Phase::ok(5),
            Phase::ok(8).layout(Layout::NoPsu).expect("notice \"No PSU data / Enable PSU plugin in Afterburner\""),
            Phase::ok(6).expect("values back at once; event log: nopsu"),
        ],
        raises: &[(Fault::NoData, 1)],
        readings: &["data", "nopsu", "data"],
    },
    Scenario {
        name: "invalid",
        about: "A9: PSU sources exist but carry no valid values",
        phases: &[
            Phase::ok(5),
            Phase::ok(8).layout(Layout::Invalid).expect("notice \"No values from the PSU / Check the USB link to the PSU\""),
            Phase::ok(6).expect("values back at once; event log: novalues"),
        ],
        raises: &[(Fault::NoData, 1)],
        readings: &["data", "novalues", "data"],
    },
    Scenario {
        name: "missing-pin",
        about: "A10: the source of connector 1, pin 2 is unticked in Afterburner",
        phases: &[
            Phase::ok(4),
            Phase::ok(8).layout(Layout::MissingPin).c1([9.0, 0.0, 9.0, 9.0, 9.0, 9.0]).expect("pin 2 shows \"-\" and no bar, the others yellow at 9.00 A, imbalance figure \"-\", NO IMBALANCE alarm"),
            Phase::ok(5).expect("all six pins back, nothing latched"),
        ],
        raises: &[],
        readings: &["data"],
    },
    Scenario {
        name: "reindex",
        about: "A7: sources are reordered and removed while PinGuard runs",
        phases: &[
            Phase::ok(5).c1([6.1, 6.2, 6.3, 6.4, 6.5, 6.6]).expect("pin n shows 6.n0 A"),
            Phase::ok(6).c1([6.1, 6.2, 6.3, 6.4, 6.5, 6.6]).layout(Layout::Reordered).expect("nothing changes: every pin keeps its value, no flicker, no notice"),
            Phase::ok(6).c1([6.1, 6.2, 6.3, 6.4, 6.5, 6.6]).layout(Layout::MissingPin).expect("only pin 2 turns to \"-\", all other values stay"),
            Phase::ok(5).expect("normal again, nothing latched"),
        ],
        raises: &[],
        readings: &["data"],
    },
    Scenario {
        name: "corrupt",
        about: "A8: unusable header in the shared memory",
        phases: &[
            Phase::ok(5),
            Phase::ok(6).link(Link::Corrupt).expect("notice \"Afterburner not running\", no crash"),
            Phase::ok(8).expect("values back within 2 s"),
        ],
        raises: &[(Fault::NoData, 1)],
        readings: &["data", "offline", "data"],
    },
    Scenario {
        name: "extreme",
        about: "B10: implausible values (negative, far above full scale)",
        phases: &[
            Phase::ok(4),
            Phase::ok(6).c1([-1.0, 15.0, 0.0, 7.5, 7.5, 7.5]).expect("pin 1 empty at -1.00 A, pin 2 full red bar at 15.00 A, OVERCURRENT and IMBALANCE red, layout intact"),
            Phase::ok(4).c1([999.0, 7.5, 7.5, 7.5, 7.5, 7.5]).expect("pin 1 full red bar, numbers may be cut off but nothing overlaps or crashes"),
            Phase::ok(5).expect("normal again; double-click resets the absurd peaks"),
        ],
        raises: &[(Fault::OverCurrent, 1), (Fault::Imbalance, 1)],
        readings: &["data"],
    },
];

// ---------------------------------------------------------------------------
// Abspieler
// ---------------------------------------------------------------------------

/// Einheit einer PSU-Quelle (Index wie `SOURCE_NAMES`).
fn unit(i: usize) -> &'static str {
    match i {
        idx::ALARM0..idx::V12 => "",
        idx::V12 | idx::V5 | idx::V33 => "V",
        idx::PSU_W => "W",
        idx::EFF => "%",
        idx::TEMP => "\u{b0}C",
        idx::FAN => "RPM",
        _ => "A",
    }
}

/// Einträge der Section für eine Phase.
fn entries(ph: &Phase) -> Vec<Entry<'static>> {
    let sum: f32 = ph.pins.iter().flatten().sum();
    let a12 = sum + 4.0;
    let value = |i: usize| match i {
        idx::PIN0..idx::ALARM0 => ph.pins[(i - idx::PIN0) / PINS][(i - idx::PIN0) % PINS],
        idx::ALARM0..idx::V12 => ph.alarm[i - idx::ALARM0] as u8 as f32,
        idx::V12 => 12.05,
        idx::V5 => 5.05,
        idx::V33 => 3.33,
        idx::A12 => a12,
        idx::A5 => 1.2,
        idx::A33 => 0.8,
        idx::PSU_W => a12 * 12.05 + 9.0,
        idx::EFF => 91.0,
        idx::TEMP => 45.0,
        _ => 800.0,
    };
    // Fremde Einträge, darunter ein "Power" in % (darf nicht als GPU-Leistung zählen)
    let front: [Entry; 3] = [("GPU temperature", "\u{b0}C", 55.0, 0), ("GPU usage", "%", 97.0, 0), ("Power", "%", 80.0, 0)];
    let back: [Entry; 2] = [(SOURCE_NAMES[idx::GPU_W], "W", sum * 12.0 * 0.97, 0), ("Framerate", "FPS", 120.0, 0)];
    let invalid = ph.layout == Layout::Invalid;
    let psu = (0..idx::GPU_W)
        .filter(|i| !(ph.layout == Layout::MissingPin && *i == idx::PIN0 + 1))
        .map(|i| (SOURCE_NAMES[i], unit(i), if invalid { f32::MAX } else { value(i) }, 0));
    match ph.layout {
        Layout::NoPsu => front.into_iter().chain(back).collect(),
        Layout::Reordered => back.into_iter().chain(psu.rev()).chain(front).collect(),
        _ => front.into_iter().chain(psu).chain(back).collect(),
    }
}

/// Führt die Section eines Szenarios nach. Die Zeit kommt von außen
/// (Millisekunden seit dem Start des Szenarios), damit Tests es in
/// virtueller Zeit abspielen können.
pub struct Player {
    name: String,
    section: Option<Section>,
    scenario: &'static Scenario,
    phase: Option<usize>,
    /// Sekunde der letzten simulierten Abfrage
    polled_s: u64,
    /// Zeitstempel beim Start des Szenarios; läuft über Szenarien hinweg weiter.
    time_base: i32,
}

impl Player {
    pub fn new(section_name: &str, scenario: &'static Scenario) -> Player {
        Player { name: section_name.to_string(), section: None, scenario, phase: None, polled_s: 0, time_base: TIME0 }
    }

    /// Wechselt das Szenario; die Section bleibt bestehen.
    pub fn start(&mut self, scenario: &'static Scenario, elapsed_ms: u64) {
        self.time_base += (elapsed_ms / 1000) as i32 + 1;
        self.scenario = scenario;
        self.phase = None;
    }

    pub fn scenario(&self) -> &'static Scenario {
        self.scenario
    }

    fn open(&mut self) -> Option<&Section> {
        if self.section.is_none() {
            self.section = Section::create(&self.name, HS + CAPACITY * ES);
        }
        self.section.as_ref()
    }

    /// Bringt die Section auf den Stand zur Zeit `t_ms`. Liefert die Phase,
    /// wenn sie gerade begonnen hat; `Err`, wenn die Section nicht angelegt
    /// werden kann.
    pub fn advance(&mut self, t_ms: u64) -> Result<Option<usize>, ()> {
        let i = self.scenario.phase_at(t_ms);
        let ph = self.scenario.phases[i];
        let started = self.phase != Some(i);
        self.phase = Some(i);
        let sec = t_ms / 1000;
        match ph.link {
            Link::Gone => self.section = None,
            Link::Frozen => {}
            Link::Dead if started => self.open().ok_or(())?.put_u32(0, 0xDEAD),
            Link::Corrupt if started => self.open().ok_or(())?.put_u32(16, 100),
            Link::Dead | Link::Corrupt => {}
            Link::Running => {
                if started || sec >= self.polled_s + ph.period_s as u64 {
                    self.polled_s = sec;
                    let mut img = build(&entries(&ph));
                    img[20..24].copy_from_slice(&(self.time_base + sec as i32).to_le_bytes());
                    self.open().ok_or(())?.write(0, &img);
                }
            }
        }
        Ok(started.then_some(i))
    }

    /// Sauberes Ende wie beim Beenden von Afterburner.
    pub fn quit(&mut self) {
        if let Some(s) = &self.section {
            s.put_u32(0, 0xDEAD);
        }
        self.section = None;
    }
}

/// Name der Section, wenn `--mahm-name` fehlt.
pub const DEFAULT_SECTION: &str = "PinGuardSim";

fn print_list() {
    println!("Scenarios:");
    for s in SCENARIOS {
        println!("  {:<12} {:>3} s  {}", s.name, s.total_secs(), s.about);
    }
}

/// Abspieler auf der Konsole: `pinguard --sim [SZENARIO] [--mahm-name NAME]`.
/// Hält nach jedem Szenario den Normalbetrieb und wartet auf das nächste.
#[cfg(feature = "sim")]
pub fn run(args: &[String]) -> i32 {
    use std::time::{Duration, Instant};
    let after = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).filter(|a| !a.starts_with("--"));
    let section = after("--mahm-name").map_or(DEFAULT_SECTION, |s| s.as_str());
    let first = match after("--sim") {
        Some(n) if n == "list" => {
            print_list();
            return 0;
        }
        Some(n) => match scenario(n) {
            Some(s) => s,
            None => {
                eprintln!("Unknown scenario \"{n}\".");
                print_list();
                return 2;
            }
        },
        None => &SCENARIOS[0],
    };
    println!("PinGuard MAHM simulator, section \"{section}\"");
    println!("Start the instance under test with:  pinguard.exe --mahm-name {section}");
    println!("Type a scenario name and Enter to play it, \"list\" for all scenarios, \"q\" to quit.\n");

    // Eingaben in einem eigenen Thread lesen, damit die Section im Takt bleibt
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in std::io::stdin().lines().map_while(|l| l.ok()) {
            if tx.send(line.trim().to_string()).is_err() {
                break;
            }
        }
    });

    let mut player = Player::new(section, first);
    let mut started = Instant::now();
    let mut finished = false;
    let begin = |s: &Scenario| println!("=== {} ({} s): {}", s.name, s.total_secs(), s.about);
    begin(first);
    loop {
        let t = started.elapsed().as_millis() as u64;
        match player.advance(t) {
            Ok(Some(i)) => {
                let sc = player.scenario();
                println!("[{:>3} s] phase {}/{} ({} s): {}", t / 1000, i + 1, sc.phases.len(), sc.phases[i].secs, sc.phases[i].expect);
            }
            Ok(None) => {}
            Err(()) => {
                eprintln!("Cannot create the section \"{section}\".");
                return 1;
            }
        }
        if !finished && t >= player.scenario().total_secs() as u64 * 1000 {
            finished = true;
            println!("--- done, holding normal operation. Next scenario, \"list\" or \"q\":");
        }
        while let Ok(cmd) = rx.try_recv() {
            match cmd.as_str() {
                "" => {}
                "q" | "quit" | "exit" => {
                    player.quit();
                    return 0;
                }
                "list" => print_list(),
                name => match scenario(name) {
                    Some(s) => {
                        player.start(s, started.elapsed().as_millis() as u64);
                        started = Instant::now();
                        finished = false;
                        begin(s);
                    }
                    None => println!("Unknown scenario \"{name}\" (\"list\" shows all)."),
                },
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Config, Monitor, Now, FAULTS, FAULT_COUNT};
    use crate::source::mahm::MahmSource;
    use crate::source::Reading;

    /// Spielt ein Szenario in virtueller Zeit ab, so wie die App abfragt
    /// (alle 250 ms, Auswertung nur bei Änderung). Liefert die Anzahl der
    /// neu ausgelösten Alarme je Fehlerart und die Abfolge der Zustände.
    fn replay(sc: &'static Scenario) -> ([u32; FAULT_COUNT], Vec<&'static str>) {
        let name = test_name(&format!("scenario_{}", sc.name));
        let mut player = Player::new(&name, sc);
        let mut src = MahmSource::new(&name);
        let cfg = Config::default();
        let mut mon = Monitor::default();
        let mut reading = Reading::Offline;
        mon.update_at(None, &cfg, Now::default());
        let mut raised = [0u32; FAULT_COUNT];
        let mut kinds: Vec<&'static str> = Vec::new();
        for t in (0..sc.total_secs() as u64 * 1000).step_by(250) {
            player.advance(t).expect("Section anlegen");
            let r = src.poll_at(t, 0);
            let kind = r.cause_key().unwrap_or("data");
            if kinds.last() != Some(&kind) {
                kinds.push(kind);
            }
            // Solange der simulierte Afterburner abfragt, sind gelesene
            // Pin-Werte genau die der Phase (kein Vertauschen beim Umsortieren).
            let ph = &sc.phases[sc.phase_at(t)];
            if let (Reading::Data(s), Link::Running) = (&r, ph.link) {
                for c in 0..2 {
                    for p in 0..PINS {
                        if let Some(v) = s.pin(c, p) {
                            assert_eq!(v, ph.pins[c][p], "{} bei {t} ms: Stecker {c} Pin {p}", sc.name);
                        }
                    }
                }
            }
            if r != reading {
                reading = r;
                let snap = match &reading {
                    Reading::Data(s) => Some(s),
                    _ => None,
                };
                let now = Now { ms: t, ..Now::default() };
                for (n, up) in raised.iter_mut().zip(mon.update_at(snap, &cfg, now)) {
                    *n += up as u32;
                }
            }
        }
        // Am Ende läuft wieder alles: nichts mehr aktiv
        assert!(matches!(reading, Reading::Data(_)), "{} endet nicht im Normalbetrieb", sc.name);
        assert!(FAULTS.iter().all(|f| !mon.fault(*f).active), "{}: am Ende noch ein Alarm aktiv", sc.name);
        (raised, kinds)
    }

    #[test]
    fn scenarios_behave_as_documented() {
        for sc in SCENARIOS {
            let (raised, kinds) = replay(sc);
            let mut want = [0u32; FAULT_COUNT];
            for (f, n) in sc.raises {
                want[*f as usize] = *n;
            }
            assert_eq!(raised, want, "{}: ausgelöste Alarme (Reihenfolge wie FAULTS)", sc.name);
            assert_eq!(kinds, sc.readings, "{}: Zustände der Quelle", sc.name);
        }
    }

    #[test]
    fn scenario_table_is_consistent() {
        for (i, sc) in SCENARIOS.iter().enumerate() {
            assert!(SCENARIOS[..i].iter().all(|o| o.name != sc.name), "{} doppelt", sc.name);
            assert!(!sc.phases.is_empty() && sc.phases.iter().all(|p| p.secs > 0 && p.period_s > 0), "{}", sc.name);
            // endet im Normalbetrieb, den der Abspieler danach hält
            let last = sc.phases.last().unwrap();
            assert!(last.link == Link::Running && last.layout == Layout::Full && last.pins == [BASE, OFF] && last.alarm == [false; 2], "{}", sc.name);
            assert_eq!(scenario(sc.name).map(|s| s.name), Some(sc.name));
        }
        assert!(scenario("nope").is_none());
        // jede Anordnung passt in die Section des Abspielers
        for layout in [Layout::Full, Layout::Reordered, Layout::MissingPin, Layout::NoPsu, Layout::Invalid] {
            assert!(entries(&Phase::ok(1).layout(layout)).len() <= CAPACITY);
        }
        let sc = scenario("overcurrent").unwrap();
        assert_eq!((sc.phase_at(0), sc.phase_at(4_999), sc.phase_at(5_000), sc.phase_at(13_000), sc.phase_at(999_000)), (0, 0, 1, 2, 2));
    }
}
