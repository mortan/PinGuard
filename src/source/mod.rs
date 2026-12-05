//! Datenquellen. Die App kennt nur das Trait; v1 liest MSI Afterburners Shared
//! Memory, eine spätere Version kann das Netzteil direkt per HID abfragen.

pub mod mahm;
pub mod mock;
#[cfg(any(test, feature = "sim"))]
pub mod sim;

use crate::model::PsuSnapshot;

/// Ergebnis einer Abfrage.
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
}
