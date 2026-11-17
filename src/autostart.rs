//! „Mit Windows starten“ über `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`,
//! Wert `PinGuard` = Pfad der laufenden EXE in Anführungszeichen, optional
//! gefolgt von `--minimized` („Minimiert starten“). Der Zustand wird bei Bedarf
//! aus der Registry gelesen und nicht in der INI gespeichert.
//!
//! Tests prüfen nur die reinen Funktionen (`command`, `parse`); die
//! Registry wird in Tests weder gelesen noch geschrieben.

use std::path::Path;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::*;

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const VALUE: PCWSTR = w!("PinGuard");

/// Argument für den minimierten Start.
pub const ARG_MINIMIZED: &str = "--minimized";

/// Kommandozeile für den Run-Schlüssel: Pfad in Anführungszeichen (Pfade mit
/// Leerzeichen), bei Bedarf gefolgt von `--minimized`.
pub fn command(exe: &Path, minimized: bool) -> String {
    let arg = if minimized { format!(" {ARG_MINIMIZED}") } else { String::new() };
    format!("\"{}\"{arg}", exe.display())
}

/// Zeigt der eingetragene Wert auf diese EXE? Liefert dann, ob minimiert
/// gestartet wird. Groß-/Kleinschreibung und fehlende Anführungszeichen
/// spielen keine Rolle.
pub fn parse(value: &str, exe: &Path) -> Option<bool> {
    let v = value.trim();
    let (path, args) = match v.strip_prefix('"') {
        Some(q) => q.split_once('"')?,
        // Ohne Anführungszeichen: Argument am Ende abtrennen
        None => match v.strip_suffix(ARG_MINIMIZED) {
            Some(p) if p.ends_with(' ') => (p, ARG_MINIMIZED),
            _ => (v, ""),
        },
    };
    if !path.trim().eq_ignore_ascii_case(&exe.display().to_string()) {
        return None;
    }
    Some(args.split_whitespace().any(|a| a.eq_ignore_ascii_case(ARG_MINIMIZED)))
}

/// Aktueller Wert `PinGuard` im Run-Schlüssel, falls vorhanden.
fn read() -> Option<String> {
    unsafe {
        let mut buf = [0u16; 1024];
        let mut len = std::mem::size_of_val(&buf) as u32;
        let r = RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, VALUE, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut len));
        if r != ERROR_SUCCESS {
            return None;
        }
        let n = (len as usize / 2).min(buf.len());
        let s = String::from_utf16_lossy(&buf[..n]);
        Some(s.trim_end_matches('\0').to_string())
    }
}

/// Autostart-Zustand: `None` = aus (oder zeigt nicht auf die laufende EXE),
/// sonst `Some(minimiert)`.
pub fn state() -> Option<bool> {
    match (read(), std::env::current_exe()) {
        (Some(v), Ok(exe)) => parse(&v, &exe),
        _ => None,
    }
}

/// Eintrag setzen (auf die laufende EXE, `Some(minimiert)`) bzw. entfernen
/// (`None`). Liefert Erfolg.
pub fn set(state: Option<bool>) -> bool {
    unsafe {
        if let Some(minimized) = state {
            let Ok(exe) = std::env::current_exe() else { return false };
            let data: Vec<u16> = command(&exe, minimized).encode_utf16().chain(std::iter::once(0)).collect();
            let bytes = (data.len() * 2) as u32;
            RegSetKeyValueW(HKEY_CURRENT_USER, RUN_KEY, VALUE, REG_SZ.0, Some(data.as_ptr() as *const _), bytes) == ERROR_SUCCESS
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, VALUE) == ERROR_SUCCESS
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn command_line() {
        let exe = PathBuf::from(r"C:\Program Files\PinGuard\pinguard.exe");
        assert_eq!(command(&exe, false), r#""C:\Program Files\PinGuard\pinguard.exe""#);
        assert_eq!(command(&exe, true), r#""C:\Program Files\PinGuard\pinguard.exe" --minimized"#);
        assert_eq!(parse(&command(&exe, false), &exe), Some(false));
        assert_eq!(parse(&command(&exe, true), &exe), Some(true));
        assert_eq!(parse(r#""c:\program files\pinguard\PINGUARD.EXE""#, &exe), Some(false));
        assert_eq!(parse(r"C:\Program Files\PinGuard\pinguard.exe ", &exe), Some(false));
        assert_eq!(parse(r"C:\Program Files\PinGuard\pinguard.exe --minimized", &exe), Some(true));
        assert_eq!(parse(r#""C:\Tools\pinguard.exe""#, &exe), None);
        assert_eq!(parse(r#""C:\Tools\pinguard.exe" --minimized"#, &exe), None);
        assert_eq!(parse("", &exe), None);
    }
}
