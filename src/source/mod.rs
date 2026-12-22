//! Datenquellen. Die App kennt nur das Trait: MSI Afterburners Shared Memory
//! (`mahm`), das Netzteil direkt per USB-HID (`hid`) oder beides mit
//! automatischer Umschaltung (`auto`).

pub mod auto;
pub mod hid;
pub mod mahm;
pub mod mock;
#[cfg(any(test, feature = "sim"))]
pub mod sim;

use crate::model::PsuSnapshot;

/// Welche Quelle die App benutzt (INI-Schlüssel `source`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SourceMode {
    /// Afterburner, solange es PSU-Werte liefert, sonst direkt
    #[default]
    Auto,
    /// Immer direkt vom Netzteil (USB-HID)
    Hid,
    /// Nur Afterburner; PinGuard fragt das Netzteil nie selbst ab
    Mahm,
}

/// Reihenfolge wie im Dialog „Datenquelle“ (`Texts::src_modes`).
pub const SOURCE_MODES: [SourceMode; 3] = [SourceMode::Auto, SourceMode::Hid, SourceMode::Mahm];

impl SourceMode {
    pub fn key(self) -> &'static str {
        ["auto", "hid", "mahm"][self as usize]
    }
    pub fn from_key(k: &str) -> Option<Self> {
        SOURCE_MODES.into_iter().find(|m| m.key() == k)
    }
}

/// Ergebnis einer Abfrage. Wird als Wert herumgereicht und verglichen; der
/// Snapshot bleibt deshalb direkt in der Variante statt in einer Box.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reading {
    /// Aktuelle PSU-Werte.
    Data(PsuSnapshot),
    /// Quelle erreichbar (Afterburner läuft), aber keine PSU-Einträge
    /// vorhanden (Plugin nicht aktiviert).
    NoPsu,
    /// PSU-Einträge sind vorhanden, aber keiner hat einen gültigen Wert (das
    /// Plugin erreicht das Netzteil nicht).
    NoValues,
    /// Quelle nicht erreichbar (Afterburner läuft nicht).
    Offline,
    /// Quelle ist da, liefert aber keine neuen Werte mehr (Afterburner hängt:
    /// Section vorhanden, Zeitstempel steht).
    Stalled,
    /// Direkter Zugriff: kein unterstütztes Netzteil am USB gefunden.
    NoDevice,
    /// Direkter Zugriff: Netzteil gefunden, antwortet aber nicht.
    NoAnswer,
}

impl Reading {
    /// Ursache fürs Ereignis-Log, wenn keine PSU-Daten kommen (`None` bei
    /// Daten). Unabhängig von der Sprache der Oberfläche.
    pub fn cause_key(&self) -> Option<&'static str> {
        match self {
            Reading::Data(_) => None,
            Reading::NoPsu => Some("nopsu"),
            Reading::NoValues => Some("novalues"),
            Reading::Offline => Some("offline"),
            Reading::Stalled => Some("stalled"),
            Reading::NoDevice => Some("nodevice"),
            Reading::NoAnswer => Some("noanswer"),
        }
    }
}

pub trait PsuSource {
    /// Fragt den aktuellen Stand ab. Muss billig sein (wird im Timer-Takt
    /// aufgerufen) und kümmert sich selbst um (Wieder-)Verbindung.
    fn poll(&mut self) -> Reading;
    /// Sinnvolles Abfrageintervall in Millisekunden.
    fn period_ms(&self) -> u32;
    /// Kurzer Name für Hinweise in der UI.
    fn name(&self) -> &'static str;
    /// Ressourcen freigeben, solange eine andere Quelle die Werte liefert
    /// (die nächste Abfrage verbindet neu).
    fn suspend(&mut self) {}
}
