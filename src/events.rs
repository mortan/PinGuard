//! Ereignis-Log: bei jedem neu auftretenden Alarm eine Zeile in
//! `%APPDATA%\PinGuard\events.csv`. Trennzeichen Semikolon, Dezimalpunkt,
//! unabhängig von der Sprache der Oberfläche, damit die Datei
//! maschinenlesbar bleibt. Bei einem Schreibfehler (Datei gesperrt) bleiben
//! die Zeilen liegen und kommen mit dem nächsten Alarm nach.
//!
//! Spalte `alarm`: `Fault::key`; bei „keine Daten“ steht stattdessen die
//! Ursache (`offline`, `stalled`, `nopsu`, `novalues`, `nodevice`, `noanswer`).
//!
//! Größe: Überschreitet die Datei `MAX_BYTES`, wird sie einmal in
//! `events.old.csv` umbenannt (eine ältere wird dabei ersetzt) und neu
//! begonnen. Zusammen belegen beide höchstens gut 2 MB.

use crate::model::{idx, summary, Fault, LocalTime, PsuSnapshot, CONNECTORS, PINS};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const FILE_NAME: &str = "events.csv";
pub const OLD_NAME: &str = "events.old.csv";
pub const MAX_BYTES: u64 = 1_000_000;

/// Ordner der Einstellungen und des Logs (`%APPDATA%\PinGuard`).
pub fn dir() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("PinGuard"))
}

/// Kopfzeile: Zeit, Alarm, 12 Pin-Ströme, 12-V-Spannung, Steckerleistung.
pub fn header() -> String {
    let mut h = String::from("time;alarm");
    for c in 0..CONNECTORS {
        for p in 0..PINS {
            h += &format!(";c{}_pin{}_a", c + 1, p + 1);
        }
    }
    h += ";v12_v;connector_w";
    h
}

/// Eine Zeile für einen neu aufgetretenen Alarm. Fehlende Werte bleiben leer.
/// `cause`: bei „keine Daten“ die Ursache (`Reading::cause_key`), die dann
/// statt `nodata` in der Spalte `alarm` steht.
pub fn line(at: &LocalTime, fault: Fault, cause: Option<&str>, snap: Option<&PsuSnapshot>) -> String {
    let num = |v: Option<f32>, d: usize| v.filter(|v| v.is_finite()).map_or(String::new(), |v| format!("{v:.d$}"));
    let kind = cause.filter(|_| fault == Fault::NoData).unwrap_or(fault.key());
    let mut l = format!("{};{}", at.iso(), kind);
    for c in 0..CONNECTORS {
        for p in 0..PINS {
            l.push(';');
            l += &num(snap.and_then(|s| s.pin(c, p)), 2);
        }
    }
    l.push(';');
    l += &num(snap.and_then(|s| s.get(idx::V12)), 2);
    l.push(';');
    l += &num(snap.filter(|s| s.has_psu()).and_then(summary).map(|s| s.watts), 1);
    l
}

/// Hängt Zeilen an die Datei `path` an; legt sie samt Kopfzeile an und
/// benennt sie oberhalb von `max` Byte einmal in `OLD_NAME` um.
pub fn append(path: &Path, lines: &[String], max: u64) -> std::io::Result<()> {
    if lines.is_empty() {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let size = std::fs::metadata(path).map(|m| m.len()).ok();
    // Lässt sich die volle Datei nicht umbenennen (die ältere ist woanders
    // geöffnet), weiter anhängen: sonst gingen alle späteren Alarme verloren.
    let renamed = size.is_some_and(|s| s > max) && std::fs::rename(path, path.with_file_name(OLD_NAME)).is_ok();
    let fresh = size.is_none() || renamed;
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    let mut out = String::new();
    if fresh {
        out += &header();
        out += "\r\n";
    }
    for l in lines {
        out += l;
        out += "\r\n";
    }
    f.write_all(out.as_bytes())
}

/// So viele Zeilen bleiben höchstens liegen, wenn die Datei gesperrt ist.
const PENDING_MAX: usize = 200;

/// Zeilen, die sich nicht schreiben ließen (Datei z. B. in Excel geöffnet);
/// sie kommen mit dem nächsten Alarm nach.
static PENDING: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Schreibt die Zeilen ins Log unter `%APPDATA%\PinGuard`. Schlägt das
/// fehl, bleiben sie (begrenzt) liegen und werden beim nächsten Mal
/// nachgetragen; eine Meldung gibt es nicht.
pub fn log(lines: &[String]) {
    let Some(d) = dir() else { return };
    let Ok(mut pending) = PENDING.lock() else { return };
    pending.extend_from_slice(lines);
    if append(&d.join(FILE_NAME), &pending, MAX_BYTES).is_ok() {
        pending.clear();
    } else if pending.len() > PENDING_MAX {
        let drop = pending.len() - PENDING_MAX;
        pending.drain(..drop);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_line_and_header() {
        let h = header();
        assert!(h.starts_with("time;alarm;c1_pin1_a;") && h.ends_with(";c2_pin6_a;v12_v;connector_w"));
        assert_eq!(h.split(';').count(), 2 + 12 + 2);
        let mut s = PsuSnapshot::default();
        for p in 0..PINS {
            s.vals[idx::PIN0 + p] = Some(7.5);
        }
        s.vals[idx::PIN0 + 2] = Some(9.25);
        s.vals[idx::V12] = Some(12.05);
        let at = LocalTime { year: 2026, month: 11, day: 12, hour: 14, minute: 32, second: 5 };
        // Sprache spielt keine Rolle: immer Dezimalpunkt
        crate::i18n::set_lang(crate::i18n::Lang::De);
        let l = line(&at, Fault::OverCurrent, None, Some(&s));
        assert_eq!(l, "2026-11-12T14:32:05;overcurrent;7.50;7.50;9.25;7.50;7.50;7.50;;;;;;;12.05;563.3");
        assert_eq!(l.split(';').count(), h.split(';').count());
        // ohne Daten: nur Zeit und Ursache
        use crate::source::Reading;
        for (r, key) in [(Reading::Offline, "offline"), (Reading::Stalled, "stalled"), (Reading::NoPsu, "nopsu"), (Reading::NoValues, "novalues"), (Reading::NoDevice, "nodevice"), (Reading::NoAnswer, "noanswer")] {
            assert_eq!(line(&at, Fault::NoData, r.cause_key(), None), format!("2026-11-12T14:32:05;{key}{}", ";".repeat(14)));
        }
        // Ursache unbekannt (Quelle liefert Daten ohne PSU-Werte)
        assert_eq!(line(&at, Fault::NoData, Reading::Data(s).cause_key(), None), format!("2026-11-12T14:32:05;nodata{}", ";".repeat(14)));
        // die Ursache gehört nur zu „keine Daten“
        assert!(line(&at, Fault::Alarm1, Some("offline"), None).starts_with("2026-11-12T14:32:05;alarm1;"));
    }

    /// Datei von einem anderen Programm gesperrt (z. B. in Excel geöffnet):
    /// ein Fehler, kein Absturz; danach geht es normal weiter.
    #[test]
    fn locked_file_is_an_error() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = std::env::temp_dir().join(format!("pinguard-test-lock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let p = dir.join(FILE_NAME);
        append(&p, &["a".into()], 200).unwrap();
        let lock = std::fs::OpenOptions::new().read(true).share_mode(0).open(&p).unwrap();
        assert!(append(&p, &["b".into()], 200).is_err());
        // auch das Umbenennen beim Rotieren scheitert sauber
        assert!(append(&p, &["c".into()], 1).is_err());
        drop(lock);
        append(&p, &["d".into()], 200).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), format!("{}\r\na\r\nd\r\n", header()));
        // Ist nur die ältere Datei gesperrt, wird ohne Rotieren weiter
        // angehängt statt gar nicht mehr geschrieben.
        let old = dir.join(OLD_NAME);
        std::fs::write(&old, "alt").unwrap();
        let lock = std::fs::OpenOptions::new().read(true).share_mode(0).open(&old).unwrap();
        append(&p, &["e".into()], 1).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), format!("{}\r\na\r\nd\r\ne\r\n", header()));
        drop(lock);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn append_creates_and_rotates() {
        let dir = std::env::temp_dir().join(format!("pinguard-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let p = dir.join(FILE_NAME);
        append(&p, &["a".into()], 200).unwrap();
        append(&p, &["b".into(), "c".into()], 200).unwrap();
        let t = std::fs::read_to_string(&p).unwrap();
        assert_eq!(t, format!("{}\r\na\r\nb\r\nc\r\n", header()));
        // über der Grenze: alte Datei umbenennen, neue mit Kopfzeile
        append(&p, &["d".into()], 10).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), format!("{}\r\nd\r\n", header()));
        assert_eq!(std::fs::read_to_string(dir.join(OLD_NAME)).unwrap(), t);
        // ein zweites Mal: die ältere wird ersetzt
        append(&p, &["e".into()], 10).unwrap();
        assert!(std::fs::read_to_string(dir.join(OLD_NAME)).unwrap().ends_with("d\r\n"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
