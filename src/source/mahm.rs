//! Leser für MSI Afterburners Hardware-Monitoring-Shared-Memory
//! (`MAHMSharedMemory`, Layout v2.0).
//!
//! Das Parsing arbeitet auf `&[u8]` und ist damit gegen Byte-Puffer testbar;
//! `MahmSource` kümmert sich nur um Mapping, Wiederverbindung und Stale-Erkennung.

use super::{PsuSource, Reading};
use crate::model::{idx, PsuSnapshot, SOURCE_NAMES};

pub const SIGNATURE: u32 = 0x4D41_484D; // 'MAHM'
pub const HEADER_MIN: usize = 24;
const NAME_LEN: usize = 260;
const OFF_UNITS: usize = 260;
const OFF_DATA: usize = 1300;
const OFF_GPU: usize = 1316;
const ENTRY_MIN: usize = 1324;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub signature: u32,
    pub version: u32,
    pub header_size: u32,
    pub num_entries: u32,
    pub entry_size: u32,
    pub time: i32,
}

impl Header {
    pub fn total_size(&self) -> usize {
        self.header_size as usize + self.num_entries as usize * self.entry_size as usize
    }
    pub fn plausible(&self) -> bool {
        self.signature == SIGNATURE
            && self.version >= 0x0002_0000
            && self.header_size as usize >= HEADER_MIN
            && self.entry_size as usize >= ENTRY_MIN
            && self.num_entries < 4096
    }
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}

pub fn parse_header(b: &[u8]) -> Option<Header> {
    if b.len() < HEADER_MIN {
        return None;
    }
    Some(Header {
        signature: u32_at(b, 0),
        version: u32_at(b, 4),
        header_size: u32_at(b, 8),
        num_entries: u32_at(b, 12),
        entry_size: u32_at(b, 16),
        time: u32_at(b, 20) as i32,
    })
}

/// Vergleicht einen nullterminierten char[260]-Eintrag mit `s`.
fn cstr_eq(field: &[u8], s: &str) -> bool {
    let s = s.as_bytes();
    field.len() > s.len() && &field[..s.len()] == s && field[s.len()] == 0
}

/// Position der gesuchten Quellen (Eintragsindex) für ein bestimmtes Layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Index {
    pub slots: [Option<u32>; idx::COUNT],
    num_entries: u32,
    entry_size: u32,
    header_size: u32,
}

impl Index {
    fn matches_layout(&self, h: &Header) -> bool {
        self.num_entries == h.num_entries
            && self.entry_size == h.entry_size
            && self.header_size == h.header_size
    }
}

fn entry<'a>(b: &'a [u8], h: &Header, i: u32) -> Option<&'a [u8]> {
    let o = h.header_size as usize + i as usize * h.entry_size as usize;
    b.get(o..o + h.entry_size as usize)
}

fn slot_matches(e: &[u8], field: usize) -> bool {
    if !cstr_eq(&e[..NAME_LEN], SOURCE_NAMES[field]) {
        return false;
    }
    if field == idx::GPU_W {
        // "Power" kann je nach Karte auch in % geliefert werden; nur Watt
        // der ersten GPU übernehmen.
        return cstr_eq(&e[OFF_UNITS..OFF_UNITS + NAME_LEN], "W") && u32_at(e, OFF_GPU) == 0;
    }
    true
}

/// Sucht alle bekannten Quellen per Name.
pub fn build_index(b: &[u8], h: &Header) -> Index {
    let mut slots = [None; idx::COUNT];
    for i in 0..h.num_entries {
        let Some(e) = entry(b, h, i) else { break };
        for (f, slot) in slots.iter_mut().enumerate() {
            if slot.is_none() && slot_matches(e, f) {
                *slot = Some(i);
                break;
            }
        }
    }
    Index { slots, num_entries: h.num_entries, entry_size: h.entry_size, header_size: h.header_size }
}

fn valid(v: f32) -> Option<f32> {
    // Afterburner meldet nicht verfügbare Werte als FLT_MAX.
    (v.is_finite() && v.abs() < 1.0e30).then_some(v)
}

/// Liest die Werte über einen Index. `None`, wenn der Index nicht mehr zum
/// Speicher passt (Quellen in Afterburner umkonfiguriert) – dann neu bauen.
pub fn read_values(b: &[u8], h: &Header, ix: &Index) -> Option<PsuSnapshot> {
    if !ix.matches_layout(h) {
        return None;
    }
    let mut s = PsuSnapshot::default();
    for (f, slot) in ix.slots.iter().enumerate() {
        if let Some(i) = *slot {
            let e = entry(b, h, i)?;
            if !slot_matches(e, f) {
                return None;
            }
            s.vals[f] = valid(f32::from_le_bytes(e[OFF_DATA..OFF_DATA + 4].try_into().unwrap()));
        }
    }
    Some(s)
}

// ---------------------------------------------------------------------------
// Windows-Teil: Mapping und Verbindungsverwaltung
// ---------------------------------------------------------------------------

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Memory::{
    MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, FILE_MAP_READ, MEMORY_MAPPED_VIEW_ADDRESS,
};
use windows::Win32::System::SystemInformation::GetTickCount64;

/// Nach so vielen ms ohne Änderung des Zeitstempels gilt Afterburner als hängend
/// bzw. beendet (Mapping wird geschlossen und neu geöffnet).
const STALE_MS: u64 = 10_000;
const RETRY_MS: u64 = 2_000;
/// Fragt Afterburner seltener ab als üblich, wächst die Frist auf so viele
/// seiner Intervalle (sonst gälte er zwischen zwei Abfragen als hängend).
const STALE_INTERVALS: u64 = 3;
/// Abstände zwischen zwei Zeitstempeln über diesem Wert (s) sind kein
/// Abfrageintervall, sondern eine Pause (Standby, Afterburner hing).
const MAX_INTERVAL_S: i64 = 60;
/// Liegt zwischen zwei eigenen Abfragen mehr als das (Standby, angehaltener
/// Prozess), beginnt die Frist neu: der Zeitstempel ist dann nur deshalb
/// alt, weil Afterburner seit dem Aufwachen noch nicht wieder abgefragt hat.
const GAP_MS: u64 = 3_000;

struct Mapping {
    handle: HANDLE,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
    len: usize,
}

impl Mapping {
    fn bytes(&self) -> &[u8] {
        // SAFETY: Die View ist `len` Bytes groß und lebt so lange wie `self`.
        // Afterburner schreibt parallel; wir lesen nur einfache Zahlen/Strings
        // und prüfen alles, was wir lesen.
        unsafe { std::slice::from_raw_parts(self.view.Value as *const u8, self.len) }
    }

    fn open(name: &[u16]) -> Option<Mapping> {
        unsafe {
            let handle = OpenFileMappingW(FILE_MAP_READ.0, false, PCWSTR(name.as_ptr())).ok()?;
            let map = |len: usize| {
                let v = MapViewOfFile(handle, FILE_MAP_READ, 0, 0, len);
                (!v.Value.is_null()).then_some(v)
            };
            let Some(v) = map(HEADER_MIN) else {
                let _ = CloseHandle(handle);
                return None;
            };
            let hdr = parse_header(std::slice::from_raw_parts(v.Value as *const u8, HEADER_MIN));
            let _ = UnmapViewOfFile(v);
            let hdr = match hdr {
                Some(h) if h.plausible() => h,
                _ => {
                    let _ = CloseHandle(handle);
                    return None;
                }
            };
            let len = hdr.total_size();
            match map(len) {
                Some(view) => Some(Mapping { handle, view, len }),
                None => {
                    let _ = CloseHandle(handle);
                    None
                }
            }
        }
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        unsafe {
            let _ = UnmapViewOfFile(self.view);
            let _ = CloseHandle(self.handle);
        }
    }
}

pub struct MahmSource {
    name: Vec<u16>,
    map: Option<Mapping>,
    index: Option<Index>,
    next_retry: u64,
    last_time: i32,
    last_change: u64,
    /// Zeitstempel, bei dem die Quelle als hängend erkannt wurde. Solange die
    /// Section noch genau diesen Stand zeigt, gilt sie weiter als hängend –
    /// sonst würden die eingefrorenen Werte nach jedem Neuverbinden wieder
    /// 10 s lang als aktuell angezeigt.
    stalled_at: Option<i32>,
    /// Zeitpunkt der letzten eigenen Abfrage (für `GAP_MS`)
    last_poll: u64,
    /// Zuletzt beobachtetes Abfrageintervall von Afterburner in s (Abstand
    /// zweier Zeitstempel), 0 = noch unbekannt. Bleibt über ein
    /// Neuverbinden hinweg erhalten.
    interval_s: u32,
}

impl MahmSource {
    pub const DEFAULT_NAME: &'static str = "MAHMSharedMemory";

    /// `name`: Name der Section (Standard `MAHMSharedMemory`; anderer Name nur
    /// zum Testen der Wiederverbindung mit einer simulierten Section).
    pub fn new(name: &str) -> Self {
        let name = name.encode_utf16().chain(Some(0)).collect();
        MahmSource { name, map: None, index: None, next_retry: 0, last_time: 0, last_change: 0, stalled_at: None, last_poll: 0, interval_s: 0 }
    }

    /// Frist ohne neuen Zeitstempel, nach der die Quelle als hängend gilt:
    /// `STALE_MS`, bei langsamem Afterburner `STALE_INTERVALS` Intervalle.
    fn stale_ms(&self) -> u64 {
        (STALE_INTERVALS * self.interval_s as u64 * 1000).max(STALE_MS)
    }

    fn disconnect(&mut self, now: u64, retry_in: u64) -> Reading {
        self.map = None;
        self.index = None;
        self.next_retry = now + retry_in;
        self.down()
    }

    /// Meldung ohne Verbindung: hängend, solange der eingefrorene Stand gemerkt ist.
    fn down(&self) -> Reading {
        if self.stalled_at.is_some() {
            Reading::Stalled
        } else {
            Reading::Offline
        }
    }

    /// Die Quelle ist wirklich weg (keine Section / ungültiger Header).
    fn gone(&mut self, now: u64) -> Reading {
        self.stalled_at = None;
        self.disconnect(now, RETRY_MS)
    }

    /// Abfrage zur Zeit `now` (ms, monoton); `depth` begrenzt das erneute
    /// Mappen im selben Aufruf. Eigene Funktion, damit Tests die Zeit vorgeben.
    pub(crate) fn poll_at(&mut self, now: u64, depth: u8) -> Reading {
        if depth == 0 {
            // Nach einer langen Abfragelücke (die Tick-Zeit läuft im Standby
            // weiter) nicht sofort "hängt" melden, sondern neu abwarten.
            if now.saturating_sub(self.last_poll) > GAP_MS {
                self.last_change = now;
            }
            self.last_poll = now;
        }
        if self.map.is_none() {
            if now < self.next_retry {
                return self.down();
            }
            match Mapping::open(&self.name) {
                Some(m) => {
                    self.map = Some(m);
                    self.last_time = i32::MIN;
                    self.last_change = now;
                }
                None => return self.gone(now),
            }
        }
        let m = self.map.as_ref().unwrap();
        let b = m.bytes();
        let Some(h) = parse_header(b) else { return self.gone(now) };
        if !h.plausible() {
            // 0xDEAD: Afterburner beendet sich gerade.
            return self.gone(now);
        }
        if h.total_size() != m.len {
            // Anzahl der Quellen geändert: neu mappen.
            self.map = None;
            self.index = None;
            return if depth == 0 { self.poll_at(now, 1) } else { self.disconnect(now, RETRY_MS) };
        }
        if self.stalled_at == Some(h.time) {
            // Nach dem Neuverbinden immer noch derselbe eingefrorene Stand.
            return self.disconnect(now, RETRY_MS);
        }
        // Vorheriger Zeitstempel: der zuletzt gesehene, direkt nach dem
        // Neuverbinden der eingefrorene.
        let prev = if self.last_time != i32::MIN { Some(self.last_time) } else { self.stalled_at };
        self.stalled_at = None;
        let ticked = h.time != self.last_time;
        if ticked {
            if let Some(d) = prev.map(|p| h.time as i64 - p as i64).filter(|d| (1..=MAX_INTERVAL_S).contains(d)) {
                self.interval_s = d as u32;
            }
            self.last_time = h.time;
            self.last_change = now;
        } else if now.saturating_sub(self.last_change) > self.stale_ms() {
            // Zeitstempel steht: Afterburner wurde hart beendet oder hängt.
            // Mapping freigeben, damit die Section verschwinden kann.
            self.stalled_at = Some(h.time);
            return self.disconnect(now, RETRY_MS);
        }

        // Fehlt eine Quelle, bei jedem neuen Stand von Afterburner neu suchen.
        // `read_values` merkt nur, wenn ein gefundener Eintrag wandert; wird
        // ein Pin erst später eingeschaltet und bleibt die Zahl der Einträge
        // gleich (ein anderer wurde abgeschaltet), bliebe er sonst für immer
        // leer und damit unüberwacht.
        if ticked && self.index.as_ref().is_some_and(|ix| ix.slots.iter().any(|s| s.is_none())) {
            self.index = None;
        }
        let snap = match self.index.as_ref().and_then(|ix| read_values(b, &h, ix)) {
            Some(s) => s,
            None => {
                let ix = build_index(b, &h);
                let s = read_values(b, &h, &ix).unwrap_or_default();
                self.index = Some(ix);
                s
            }
        };
        if snap.has_psu() {
            Reading::Data(snap)
        } else if self.index.as_ref().is_some_and(|ix| ix.slots[..idx::GPU_W].iter().any(|s| s.is_some())) {
            // Einträge da, aber alle Werte ungültig (FLT_MAX)
            Reading::NoValues
        } else {
            Reading::NoPsu
        }
    }
}

impl PsuSource for MahmSource {
    fn poll(&mut self) -> Reading {
        let now = unsafe { GetTickCount64() };
        self.poll_at(now, 0)
    }

    fn period_ms(&self) -> u32 {
        250
    }

    fn name(&self) -> &'static str {
        "Afterburner"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::sim::{build, Section, ES, HS};

    #[test]
    fn parse_and_lookup_by_name() {
        let b = build(&[
            ("GPU usage", "%", 1.0, 0),
            ("Power", "%", 55.0, 0), // falsche Einheit -> ignorieren
            ("Power", "W", 480.5, 0),
            ("PSU 12VHPWR1_1 current", "A", 7.5, 0),
            ("PSU 12VHPWR1_10 current", "A", 99.0, 0), // Präfix darf nicht matchen
            ("PSU 12VHPWR1_6 current", "A", 7.25, 0),
            ("PSU temperature", "\u{b0}C", 41.0, 0),
            ("PSU fan speed", "RPM", f32::MAX, 0), // nicht verfügbar
            ("PSU 12VHPWR1 alarm", "", 1.0, 0),
        ]);
        let h = parse_header(&b).unwrap();
        assert!(h.plausible());
        assert_eq!(h.num_entries, 9);
        assert_eq!(h.total_size(), b.len());
        let ix = build_index(&b, &h);
        let s = read_values(&b, &h, &ix).unwrap();
        assert_eq!(s.pin(0, 0), Some(7.5));
        assert_eq!(s.pin(0, 5), Some(7.25));
        assert_eq!(s.pin(0, 1), None);
        assert_eq!(s.get(idx::GPU_W), Some(480.5));
        assert_eq!(s.get(idx::TEMP), Some(41.0));
        assert_eq!(s.get(idx::FAN), None);
        assert_eq!(s.alarm(0), Some(true));
        assert!(s.has_psu());
    }

    #[test]
    fn index_invalidated_on_reorder() {
        let b1 = build(&[("PSU power", "W", 600.0, 0), ("PSU efficiency", "%", 92.0, 0)]);
        let h = parse_header(&b1).unwrap();
        let ix = build_index(&b1, &h);
        let b2 = build(&[("PSU efficiency", "%", 92.0, 0), ("PSU power", "W", 600.0, 0)]);
        assert!(read_values(&b2, &parse_header(&b2).unwrap(), &ix).is_none());
        let b3 = build(&[("PSU power", "W", 600.0, 0)]);
        assert!(read_values(&b3, &parse_header(&b3).unwrap(), &ix).is_none());
    }

    #[test]
    fn dead_signature() {
        let mut b = build(&[]);
        b[0..4].copy_from_slice(&0xDEADu32.to_le_bytes());
        assert!(!parse_header(&b).unwrap().plausible());
        assert!(parse_header(&b[..10]).is_none());
    }

    /// Unbrauchbare Köpfe: nie lesen, was nicht zum Layout v2.0 passt.
    #[test]
    fn implausible_headers() {
        let good = build(&[("PSU power", "W", 600.0, 0)]);
        assert!(parse_header(&good).unwrap().plausible());
        // (Offset, Wert): Version 1.0, Kopf zu klein, Eintrag zu klein, absurde Anzahl
        for (o, v) in [(4, 0x0001_0000u32), (8, 8), (16, 100), (12, 4096)] {
            let mut b = good.clone();
            b[o..o + 4].copy_from_slice(&v.to_le_bytes());
            assert!(!parse_header(&b).unwrap().plausible(), "Offset {o}");
            let sec = Section::new(&format!("bad{o}"), &b);
            assert_eq!(MahmSource::new(&sec.name).poll_at(0, 0), Reading::Offline, "Offset {o}");
        }
        // Kopf verspricht mehr Einträge, als die Section groß ist
        let mut b = good.clone();
        b[12..16].copy_from_slice(&500u32.to_le_bytes());
        let sec = Section::new("short", &b);
        assert_eq!(MahmSource::new(&sec.name).poll_at(0, 0), Reading::Offline);
        // Einträge hinter dem Ende des Puffers werden nicht gelesen
        let h = parse_header(&b).unwrap();
        assert_eq!(read_values(&b, &h, &build_index(&b, &h)).unwrap().get(idx::PSU_W), Some(600.0));
    }

    /// Takt des Timers in der App.
    const TICK: u64 = 250;

    /// Fragt wie der Timer alle `TICK` ms ab, von `from` bis einschließlich
    /// `to`; liefert die Ergebnisse in dieser Reihenfolge.
    fn run(src: &mut MahmSource, from: u64, to: u64) -> Vec<Reading> {
        (from..=to).step_by(TICK as usize).map(|t| src.poll_at(t, 0)).collect()
    }

    fn all_data(r: &[Reading]) -> bool {
        r.iter().all(|x| matches!(x, Reading::Data(_)))
    }

    #[test]
    fn frozen_timestamp_stays_stalled_across_reconnects() {
        let sec = Section::new("stall", &build(&[("PSU power", "W", 600.0, 0)]));
        let mut src = MahmSource::new(&sec.name);
        assert!(all_data(&run(&mut src, 0, STALE_MS)));
        // Zeitstempel steht länger als 10 s: hängend, nicht "läuft nicht".
        // Neuverbinden (alle 2 s) findet denselben Stand: die alten Werte
        // gelten nicht wieder als frisch.
        let t = STALE_MS + TICK;
        let end = t + 20 * RETRY_MS;
        assert!(run(&mut src, t, end).iter().all(|r| *r == Reading::Stalled));
        // Zeitstempel läuft wieder: Daten beim nächsten Verbindungsversuch
        sec.put_u32(20, 1235);
        let r = run(&mut src, end + TICK, end + RETRY_MS);
        assert!(matches!(r.last(), Some(Reading::Data(_))), "{r:?}");
        // Afterburner beendet sich (0xDEAD), danach ist die Section weg
        sec.put_u32(0, 0xDEAD);
        assert_eq!(src.poll_at(end + RETRY_MS + TICK, 0), Reading::Offline);
        drop(sec);
        assert!(run(&mut src, end + RETRY_MS + 2 * TICK, end + 3 * RETRY_MS).iter().all(|r| *r == Reading::Offline));
    }

    /// Eine Quelle, die erst später eingeschaltet wird, während die Zahl
    /// der Einträge gleich bleibt (dafür wurde eine andere abgeschaltet):
    /// die gefundenen Einträge liegen noch an ihrem Platz, also muss nach
    /// den fehlenden neu gesucht werden. Sonst bliebe der Pin für immer
    /// leer und sein Überstrom unbemerkt.
    #[test]
    fn missing_source_is_found_later() {
        let sec = Section::new("later", &build(&[("PSU 12VHPWR1_1 current", "A", 7.0, 0), ("GPU usage", "%", 50.0, 0)]));
        let mut src = MahmSource::new(&sec.name);
        let Reading::Data(s) = src.poll_at(0, 0) else { panic!("keine Daten") };
        assert_eq!((s.pin(0, 0), s.pin(0, 1)), (Some(7.0), None));
        // Afterburner tauscht den zweiten Eintrag aus und schreibt den
        // nächsten Stand (neuer Zeitstempel)
        let mut b = build(&[("PSU 12VHPWR1_1 current", "A", 7.0, 0), ("PSU 12VHPWR1_2 current", "A", 11.0, 0)]);
        b[20..24].copy_from_slice(&(crate::source::sim::TIME0 + 1).to_le_bytes());
        sec.write(0, &b);
        let Reading::Data(s) = src.poll_at(TICK, 0) else { panic!("keine Daten") };
        assert_eq!((s.pin(0, 0), s.pin(0, 1)), (Some(7.0), Some(11.0)));
        // ohne neuen Stand wird nicht bei jeder Abfrage neu gesucht
        let before = src.index.clone();
        src.poll_at(2 * TICK, 0);
        assert_eq!(src.index, before);
    }

    #[test]
    fn stalled_source_that_disappears_is_offline() {
        let sec = Section::new("gone", &build(&[("PSU power", "W", 600.0, 0)]));
        let mut src = MahmSource::new(&sec.name);
        assert!(all_data(&run(&mut src, 0, STALE_MS)));
        assert_eq!(src.poll_at(STALE_MS + TICK, 0), Reading::Stalled);
        drop(sec);
        let r = run(&mut src, STALE_MS + 2 * TICK, STALE_MS + TICK + RETRY_MS);
        assert_eq!(r.last(), Some(&Reading::Offline), "{r:?}");
    }

    /// Standby: die Tick-Zeit springt um die Schlafdauer, der Zeitstempel
    /// ist noch der alte. Das ist kein hängender Afterburner.
    #[test]
    fn long_poll_gap_restarts_the_stale_window() {
        let sec = Section::new("gap", &build(&[("PSU power", "W", 600.0, 0)]));
        let mut src = MahmSource::new(&sec.name);
        assert!(all_data(&run(&mut src, 0, 5_000)));
        // eine Stunde später aufgewacht, Afterburner hat noch nicht abgefragt
        let wake = 3_600_000;
        assert!(all_data(&run(&mut src, wake, wake + STALE_MS)));
        // bleibt der Zeitstempel danach weiter stehen, hängt er wirklich
        assert_eq!(src.poll_at(wake + STALE_MS + TICK, 0), Reading::Stalled);
        // auch im hängenden Zustand ändert eine Lücke nichts
        assert_eq!(src.poll_at(2 * wake, 0), Reading::Stalled);
        // nach dem Aufwachen fragt Afterburner wieder ab: der Abstand der
        // Zeitstempel (Schlafdauer) zählt nicht als Abfrageintervall
        sec.put_u32(20, 1234 + 3600);
        assert!(matches!(src.poll_at(2 * wake + RETRY_MS, 0), Reading::Data(_)));
        assert_eq!(src.stale_ms(), STALE_MS);
    }

    /// Afterburner mit 15 s Abfrageintervall: zwischen zwei Abfragen steht
    /// der Zeitstempel länger als `STALE_MS`.
    #[test]
    fn slow_polling_interval_extends_the_stale_window() {
        let sec = Section::new("slow", &build(&[("PSU power", "W", 600.0, 0)]));
        let mut src = MahmSource::new(&sec.name);
        // Das Intervall ist noch unbekannt: einmalig "hängt" nach 10 s
        assert!(all_data(&run(&mut src, 0, STALE_MS)));
        assert!(run(&mut src, STALE_MS + TICK, 14_750).iter().all(|r| *r == Reading::Stalled));
        // nächste Abfrage von Afterburner nach 15 s: Intervall gelernt
        sec.put_u32(20, 1234 + 15);
        let r = run(&mut src, 15_000, 15_000 + RETRY_MS);
        assert!(matches!(r.last(), Some(Reading::Data(_))), "{r:?}");
        assert_eq!(src.stale_ms(), 45_000);
        let t0 = 15_000 + RETRY_MS + TICK;
        // ab jetzt bleiben 15-s-Abstände unauffällig
        for k in 2..6u64 {
            assert!(all_data(&run(&mut src, t0.max((k - 1) * 15_000), k * 15_000 - TICK)), "{k}");
            sec.put_u32(20, 1234 + 15 * k as u32);
        }
        // und ein wirklich hängender Afterburner fällt nach drei Intervallen auf
        assert!(all_data(&run(&mut src, 75_000, 75_000 + 45_000)));
        assert_eq!(src.poll_at(75_000 + 45_000 + TICK, 0), Reading::Stalled);
        // wieder schnell (1 s): die Frist geht auf 10 s zurück
        sec.put_u32(20, 1234 + 200);
        let t1 = 75_000 + 45_000 + TICK + RETRY_MS;
        assert!(matches!(src.poll_at(t1, 0), Reading::Data(_)));
        assert_eq!(src.stale_ms(), 45_000); // 110 s Abstand: Pause, kein Intervall
        sec.put_u32(20, 1234 + 201);
        assert!(matches!(src.poll_at(t1 + TICK, 0), Reading::Data(_)));
        assert_eq!(src.stale_ms(), STALE_MS);
    }

    /// PSU-Einträge vorhanden, aber ohne gültige Werte: nicht dasselbe wie
    /// ein abgeschaltetes Plugin.
    #[test]
    fn invalid_values_are_not_a_missing_plugin() {
        let invalid = build(&[("Power", "W", 30.0, 0), ("PSU power", "W", f32::MAX, 0), ("PSU 12VHPWR1_1 current", "A", f32::NAN, 0)]);
        let sec = Section::new("novalues", &invalid);
        let mut src = MahmSource::new(&sec.name);
        assert_eq!(src.poll_at(0, 0), Reading::NoValues);
        // ein gültiger Wert genügt für Daten
        sec.put_u32(HS + ES + 1300, 250.0f32.to_bits());
        let Reading::Data(s) = src.poll_at(TICK, 0) else { panic!() };
        assert_eq!((s.get(idx::PSU_W), s.pin(0, 0)), (Some(250.0), None));
        // gar keine PSU-Einträge: Plugin nicht aktiviert
        let sec = Section::new("nopsu", &build(&[("GPU usage", "%", 1.0, 0), ("Power", "W", 30.0, 0)]));
        assert_eq!(MahmSource::new(&sec.name).poll_at(0, 0), Reading::NoPsu);
    }

    #[test]
    fn no_psu_entries() {
        let b = build(&[("GPU usage", "%", 1.0, 0), ("Power", "W", 30.0, 0)]);
        let h = parse_header(&b).unwrap();
        let s = read_values(&b, &h, &build_index(&b, &h)).unwrap();
        assert!(!s.has_psu());
    }
}
