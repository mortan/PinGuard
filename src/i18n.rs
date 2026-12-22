//! Lokalisierung: Deutsch und Englisch. Alle sichtbaren Texte der Oberfläche
//! stehen hier, feste Texte in einer `Texts`-Tabelle je Sprache, Texte mit
//! Platzhaltern als Funktionen. Keine Windows-Abhängigkeit: die
//! Systemsprache ermittelt `main.rs` und übergibt sie als LANGID.
//!
//! Die aktuelle Sprache ist threadlokal. Die App zeichnet und bedient alles
//! im UI-Thread, und Tests (je eigener Thread) können ihre Sprache setzen,
//! ohne sich gegenseitig zu stören.

use crate::model::{FAULT_COUNT, METRIC_COUNT};
use std::cell::Cell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    De,
    En,
}

/// Vom Nutzer gewählte Sprache (INI `lang`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LangPref {
    /// Nach der Windows-Anzeigesprache
    #[default]
    Auto,
    De,
    En,
}

impl LangPref {
    pub fn key(self) -> &'static str {
        match self {
            LangPref::Auto => "auto",
            LangPref::De => "de",
            LangPref::En => "en",
        }
    }
    pub fn from_key(k: &str) -> Option<Self> {
        match k {
            "auto" => Some(LangPref::Auto),
            "de" => Some(LangPref::De),
            "en" => Some(LangPref::En),
            _ => None,
        }
    }
    /// Tatsächliche Sprache; `system` gilt bei `Auto`.
    pub fn resolve(self, system: Lang) -> Lang {
        match self {
            LangPref::Auto => system,
            LangPref::De => Lang::De,
            LangPref::En => Lang::En,
        }
    }
}

impl Lang {
    /// Aus einer Windows-LANGID: Deutsch bei primärer Sprache LANG_GERMAN
    /// (0x07, alle Regionen), sonst Englisch.
    pub fn from_langid(id: u16) -> Lang {
        if id & 0x3FF == 0x07 {
            Lang::De
        } else {
            Lang::En
        }
    }
}

thread_local! {
    static CURRENT: Cell<Lang> = const { Cell::new(Lang::De) };
}

pub fn lang() -> Lang {
    CURRENT.with(|c| c.get())
}

pub fn set_lang(l: Lang) {
    CURRENT.with(|c| c.set(l));
}

/// Feste Texte der aktuellen Sprache.
pub fn t() -> &'static Texts {
    match lang() {
        Lang::De => &DE,
        Lang::En => &EN,
    }
}

/// Sprachnamen im Menü, immer in der eigenen Sprache.
pub const NAME_DE: &str = "Deutsch";
pub const NAME_EN: &str = "English";

// ---------------------------------------------------------------- Zahlen

fn localize(s: &str) -> String {
    match lang() {
        Lang::De => s.replace('.', ","),
        Lang::En => s.to_string(),
    }
}

/// Zahl mit fester Anzahl Nachkommastellen und dem Dezimalzeichen der Sprache.
pub fn fixed(v: f32, decimals: usize) -> String {
    localize(&format!("{:.*}", decimals, v))
}

/// Zahl ohne unnötige Nachkommastellen (höchstens 2), Dezimalzeichen der Sprache.
pub fn short(v: f32) -> String {
    let s = format!("{:.2}", v);
    localize(s.trim_end_matches('0').trim_end_matches('.'))
}

// ---------------------------------------------------------------- feste Texte

pub struct Texts {
    // Kontextmenü
    pub menu_reset_peaks: &'static str,
    pub menu_reset_faults: &'static str,
    pub menu_settings: &'static str,
    pub menu_topmost: &'static str,
    pub menu_language: &'static str,
    pub menu_lang_auto: &'static str,
    pub menu_event_log: &'static str,
    pub menu_log_record: &'static str,
    pub menu_log_open: &'static str,
    pub menu_tray: &'static str,
    pub menu_close_tray: &'static str,
    pub menu_autostart: &'static str,
    pub menu_autostart_min: &'static str,
    pub menu_minimal: &'static str,
    /// Untermenü der Skins und ihre Namen (Reihenfolge wie `render::SKINS`)
    pub menu_skin: &'static str,
    pub skin_names: [&'static str; 5],
    pub menu_exit: &'static str,

    // Fensterknöpfe (Tooltips)
    pub btn_minimize: &'static str,
    pub btn_minimize_tray: &'static str,
    pub btn_close: &'static str,
    pub btn_close_tray: &'static str,
    /// Umschaltknopf, je nach Zielansicht
    pub btn_minimal: &'static str,
    pub btn_full: &'static str,

    // Hauptfenster
    /// "Stecker" in Panel-Titel und Klammern ("Stecker 1")
    pub connector: &'static str,
    /// Gruppenüberschriften im Kennzahlen-Panel
    pub head_conn: &'static str,
    pub head_psu: &'static str,
    /// Überschrift der Verlaufskurve (ersetzt "Netzteil")
    pub head_hist: &'static str,
    /// Statusfelder in `Fault`-Reihenfolge
    pub chips: [&'static str; FAULT_COUNT],
    /// Sammel-Statusfeld der Minimalansicht ohne Alarm
    pub chip_ok: &'static str,
    /// Sammel-Statusfeld, solange keine Pinwerte vorliegen
    pub chip_nodata: &'static str,
    // Kennzahl-Labels (kurz: ca. 50 Basiseinheiten bei 10er-Schrift)
    pub lbl_power: &'static str,
    pub lbl_sum: &'static str,
    pub lbl_max: &'static str,
    pub lbl_delta: &'static str,
    pub lbl_dev: &'static str,
    pub lbl_load: &'static str,
    pub lbl_gpu: &'static str,
    pub lbl_eff: &'static str,
    pub lbl_temp: &'static str,
    pub lbl_fan: &'static str,
    // Hinweise bei fehlenden Daten
    pub waiting: &'static str,
    pub frozen: &'static str,
    pub no_psu: &'static str,
    pub enable_plugin: &'static str,
    /// PSU-Einträge vorhanden, aber ohne gültige Werte
    pub no_values: &'static str,
    pub check_psu: &'static str,

    // Tooltips
    pub no_data: &'static str,
    pub st_disabled: &'static str,
    pub st_active: &'static str,
    pub st_latched: &'static str,
    pub st_ok: &'static str,
    /// Alarm lässt sich nicht auswerten (Werte fehlen)
    pub st_unknown: &'static str,
    /// Verbindung war unterbrochen (gehalten)
    pub link_latched: &'static str,
    pub tip_psu_w: &'static str,
    pub tip_eff: &'static str,
    pub tip_temp: &'static str,
    pub tip_fan: &'static str,

    // Einstellungsdialog
    pub dlg_title: &'static str,
    pub grp_limits: &'static str,
    pub grp_alarms: &'static str,
    pub grp_display: &'static str,
    /// Zeilen der Gruppe "Grenzwerte" (Reihenfolge wie `LIMIT_ROWS`)
    pub limit_rows: [&'static str; 8],
    /// Schieflast-Messart: Ampere, Prozent
    pub modes: [&'static str; 2],
    pub alarm_cols: [&'static str; 4],
    pub alarm_note: &'static str,
    pub disp_conn: &'static str,
    pub disp_psu: &'static str,
    pub disp_bars: &'static str,
    pub load_note: &'static str,
    pub btn_defaults: &'static str,
    pub btn_cancel: &'static str,
    pub err_number: &'static str,
    /// Beschriftungen im Dialog je `Fault` bzw. `Metric`
    pub fault_titles: [&'static str; FAULT_COUNT],
    pub metric_titles: [&'static str; METRIC_COUNT],

    // Tooltips im Einstellungsdialog (Zeilenumbrüche von Hand, das
    // Tooltip-Fenster bricht nicht um)
    /// Reihenfolge wie `limit_rows`
    pub limit_tips: [&'static str; 8],
    /// je `Fault`
    pub fault_tips: [&'static str; FAULT_COUNT],
    /// Reihenfolge wie `alarm_cols`
    pub col_tips: [&'static str; 4],
    /// je `Metric`
    pub metric_tips: [&'static str; METRIC_COUNT],
    pub defaults_tip: &'static str,
    // Warum ein Feld gesperrt ist
    pub off_amps: &'static str,
    pub off_percent: &'static str,
    pub off_alarm: &'static str,
    pub off_history: &'static str,

    // Meldungen von `Limits::validate`
    pub err_warn_range: &'static str,
    pub err_limit_range: &'static str,
    pub err_warn_above: &'static str,
    pub err_full_scale: &'static str,
    pub err_full_scale_low: &'static str,
    pub err_imb_a: &'static str,
    pub err_imb_pct: &'static str,
    pub err_min_load: &'static str,
    pub err_rated_w: &'static str,

    // Datenquelle: Menü, Meldungen, Dialog und Erststart
    pub menu_source: &'static str,
    pub no_device: &'static str,
    pub check_usb: &'static str,
    pub no_answer: &'static str,
    /// Abschaltursachen des Netzteils (`PsuSnapshot::trip` 1 bis 3)
    pub trips: [&'static str; 3],
    pub src_title: &'static str,
    pub src_welcome_title: &'static str,
    pub src_welcome_intro: &'static str,
    pub src_psu: &'static str,
    pub src_ab: &'static str,
    pub src_not_found: &'static str,
    /// Afterburner: liefert PSU-Werte, läuft ohne, läuft nicht
    pub src_ab_states: [&'static str; 3],
    /// In der Reihenfolge von `SOURCE_MODES`
    pub src_modes: [&'static str; 3],
    pub src_mode_notes: [&'static str; 3],
    pub src_rate: &'static str,
    // Tooltips: Abfragerate, Afterburner ohne PSU-Werte
    pub src_rate_tip: &'static str,
    pub src_ab_tip: &'static str,
    pub src_readonly: &'static str,
    pub src_warn: &'static str,
    pub src_later: &'static str,
    pub src_start: &'static str,
    pub src_check: &'static str,
    pub src_checks: &'static str,
    pub src_searching: &'static str,
    pub src_retry: &'static str,
    pub src_close: &'static str,
}

static DE: Texts = Texts {
    menu_reset_peaks: "Peaks zurücksetzen\tDoppelklick",
    menu_reset_faults: "Alarme zurücksetzen\tKlick auf Status",
    menu_settings: "Einstellungen …",
    menu_topmost: "Immer im Vordergrund",
    menu_language: "Sprache",
    menu_lang_auto: "Automatisch (Windows)",
    menu_event_log: "Ereignis-Log",
    menu_log_record: "Alarme aufzeichnen (events.csv)",
    menu_log_open: "Ordner öffnen",
    menu_tray: "In den Infobereich minimieren",
    menu_close_tray: "Schließen in den Infobereich",
    menu_autostart: "Mit Windows starten",
    menu_autostart_min: "Minimiert starten",
    menu_minimal: "Minimalansicht	M",
    menu_skin: "Skin\tS",
    skin_names: ["Klassisch", "Stealth", "Kabelbaum", "Hex-Radar", "Leiste"],
    menu_exit: "Beenden",
    btn_minimize: "Minimieren",
    btn_minimize_tray: "In den Infobereich minimieren",
    btn_close: "Beenden",
    btn_close_tray: "In den Infobereich schließen",
    btn_minimal: "Minimalansicht (M)",
    btn_full: "Volle Ansicht (M)",

    connector: "Stecker",
    head_conn: "STECKER",
    head_psu: "NETZTEIL",
    head_hist: "VERLAUF · 2 MIN",
    chips: ["ALARM S1", "ALARM S2", "ÜBERSTROM", "SCHIEFLAST", "VERBINDUNG"],
    chip_ok: "ALLES OK",
    chip_nodata: "KEINE DATEN",
    lbl_power: "Leistung",
    lbl_sum: "Σ Strom",
    lbl_max: "Max",
    lbl_delta: "Δ Pins",
    lbl_dev: "Abw.",
    lbl_load: "Auslast.",
    lbl_gpu: "GPU",
    lbl_eff: "Effizienz",
    lbl_temp: "Temp.",
    lbl_fan: "Lüfter",
    waiting: "warte auf Daten …",
    frozen: "Werte eingefroren – neu starten",
    no_psu: "Keine PSU-Daten",
    enable_plugin: "PSU-Plugin in Afterburner aktivieren",
    no_values: "Keine Werte vom Netzteil",
    check_psu: "USB-Verbindung zum Netzteil prüfen",

    no_data: "keine Daten",
    st_disabled: "Alarm ist abgeschaltet.",
    st_active: "Jetzt aktiv.",
    st_latched: "War ausgelöst – Klick setzt zurück.",
    st_ok: "In Ordnung.",
    st_unknown: "Nicht ausgewertet: die Werte dafür fehlen.",
    link_latched: "War unterbrochen – Klick setzt zurück.",
    tip_psu_w: "Gesamte Ausgangsleistung des Netzteils (DC-Seite)",
    tip_eff: "Vom Netzteil gemeldeter Wirkungsgrad",
    tip_temp: "Temperatur im Netzteil",
    tip_fan: "Drehzahl des Netzteillüfters\n0 rpm: Lüfter steht",

    dlg_title: "PinGuard – Einstellungen",
    grp_limits: "Grenzwerte",
    grp_alarms: "Alarme",
    grp_display: "Anzeige",
    limit_rows: [
        "Pin gelb ab",
        "Pin rot / Überstrom ab",
        "Balken-Vollausschlag",
        "Schieflast messen als",
        "Schieflast (max − min) ab",
        "Schieflast (Abw. vom Mittel) ab",
        "  … erst ab Steckerstrom (Σ)",
        "Nennleistung je Stecker",
    ],
    modes: ["Ampere", "Prozent"],
    alarm_cols: ["Aktiv", "Halten", "Ton", "Zeigen"],
    alarm_note: "Halten: bleibt orange markiert, bis die Statuszeile angeklickt wird.\nZeigen: Fenster wiederherstellen, nach vorne holen und blinken.",
    disp_conn: "Stecker",
    disp_psu: "Netzteil",
    disp_bars: "Balken",
    load_note: "Auslastung bezieht sich auf die Nennleistung je Stecker.",
    btn_defaults: "Standardwerte",
    btn_cancel: "Abbrechen",
    err_number: "Bitte eine Zahl eingeben.",
    fault_titles: ["Netzteil-Alarm Stecker 1", "Netzteil-Alarm Stecker 2", "Überstrom (Pin ≥ Rot)", "Schieflast", "Verbindung verloren"],
    metric_titles: [
        "Leistung",
        "Σ Strom",
        "Höchster Pin",
        "Schieflast",
        "Auslastung",
        "GPU-Leistung",
        "Leistung (DC)",
        "Effizienz",
        "Temperatur",
        "Lüfter",
        "Spannungsschienen",
        "Verlauf stattdessen",
        "Mittelwert-Linie",
        "Warnlinie (gelb)",
    ],

    limit_tips: [
        "Ab diesem Strom wird ein Pin gelb.\nBei 600 W gleichmäßig verteilt trägt jeder Pin etwa 8,3 A.\nGelb heißt also: Der Pin trägt mehr als seinen Anteil.",
        "Ab diesem Strom wird ein Pin rot und der Überstrom-Alarm löst aus.\nDie 12V-2x6-Spezifikation erlaubt 9,2 A je Pin.\nDer Alarm endet erst knapp unter der Grenze (0,3 A), damit er nicht flattert.",
        "Strom, bei dem ein Pin-Balken voll ist.\nÄndert nur die Darstellung, keine Alarme.",
        "Prozent: größte Abweichung eines Pins vom Mittelwert.\nWirkt bei jeder Last gleich, ein ausgefallener Pin ergibt immer 100 %.\nAmpere: höchster minus niedrigster Pin.\nKann bei wenig Last selbst einen ausgefallenen Pin übersehen.",
        "Alarm ab diesem Unterschied zwischen höchstem und niedrigstem Pin.\nDie Anzeige wird ab der halben Grenze gelb.\nDer Alarm endet 10 % unter der Grenze.",
        "Alarm, wenn ein Pin so weit vom Mittelwert der sechs Pins abweicht.\nDie Anzeige wird ab der halben Grenze gelb.\nDer Alarm endet 10 % unter der Grenze.",
        "Unter diesem Gesamtstrom des Steckers wird die Schieflast nicht bewertet.\nBei wenig Last ergibt schon Messrauschen große Prozentwerte.",
        "Bezug für die Kennzahl „Auslastung“: gelb ab 85 %, rot ab 100 %.\nLöst keinen Alarm aus.",
    ],
    fault_tips: [
        "Das Netzteil meldet selbst einen Alarm für Stecker 1.\nDie Grenzwerte oben haben darauf keinen Einfluss.",
        "Das Netzteil meldet selbst einen Alarm für Stecker 2.\nDie Grenzwerte oben haben darauf keinen Einfluss.",
        "PinGuard prüft jeden Pin gegen „Pin rot / Überstrom ab“.",
        "PinGuard prüft, ob sich der Strom ungleich auf die Pins verteilt.\nNur, wenn alle sechs Pins eines Steckers Werte liefern.",
        "Es kommen keine Netzteil-Daten mehr an.\nZu sehen am Verbindungspunkt im Hauptfenster.",
    ],
    col_tips: [
        "Alarm auswerten und anzeigen.\nOhne Haken gibt es keine Meldung, keinen Ton und keinen Eintrag im Ereignis-Log.",
        "Bleibt nach dem Ende orange markiert, bis die Statuszeile angeklickt wird.\nSo fällt auch ein kurzer Alarm auf, den man verpasst hat.",
        "Kurzer Warnton (etwa 1 s), wenn der Alarm auslöst.",
        "Holt das Fenster nach vorne und lässt es in der Taskleiste blinken.\nDas Spiel oder Programm im Vordergrund behält die Tastatur.",
    ],
    metric_tips: [
        "Leistung über den 12V-2x6-Stecker: Summe der Pin-Ströme × 12-V-Spannung",
        "Summe aller Pin-Ströme",
        "Der höchste Pin-Strom und an welchem Pin er fließt",
        "Wie ungleich sich der Strom auf die Pins verteilt, in der links gewählten Messart",
        "Steckerleistung in Prozent der Nennleistung je Stecker",
        "Leistungsaufnahme der ganzen Grafikkarte.\nKommt nur von Afterburner (Sensor „Power“), beim direkten Lesen fehlt sie.",
        "Gesamte Ausgangsleistung des Netzteils.\nAus der Steckdose kommt etwas mehr (Leistung ÷ Effizienz).",
        "Vom Netzteil gemeldeter Wirkungsgrad",
        "Temperatur im Netzteil",
        "Drehzahl des Netzteillüfters",
        "Spannung und Strom der Schienen 12 V, 5 V und 3,3 V",
        "Zeigt die Steckerleistung der letzten 2 Minuten als Kurve.\nSie ersetzt die vier Netzteil-Werte darüber.",
        "Gestrichelte Linie beim Mittelwert der Pins.\nBei gleichmäßiger Last enden alle Balken nahe daran.",
        "Gelbe Linie bei „Pin gelb ab“.\nOhne Haken fehlt nur die Linie, die Pins werden trotzdem gelb.",
    ],
    defaults_tip: "Setzt Grenzwerte, Alarme und Anzeige zurück.\nGilt erst nach OK.",
    off_amps: "Gesperrt: gilt nur für die Messart „Ampere“.",
    off_percent: "Gesperrt: gilt nur für die Messart „Prozent“.",
    off_alarm: "Gesperrt: Der Alarm ist nicht aktiv.",
    off_history: "Gesperrt: Der Verlauf nimmt den Platz dieser Werte ein.",

    err_warn_range: "Gelb-Grenze muss zwischen 0,1 und 50 A liegen.",
    err_limit_range: "Rot-Grenze muss zwischen 0,1 und 50 A liegen.",
    err_warn_above: "Gelb-Grenze darf nicht über der Rot-Grenze liegen.",
    err_full_scale: "Vollausschlag muss zwischen 1 und 50 A liegen.",
    err_full_scale_low: "Vollausschlag darf nicht unter der roten Grenze liegen.",
    err_imb_a: "Schieflast-Grenze muss zwischen 0,1 und 50 A liegen.",
    err_imb_pct: "Schieflast-Grenze muss zwischen 1 und 500 % liegen.",
    err_min_load: "Mindestlast muss zwischen 0 und 300 A liegen.",
    err_rated_w: "Nennleistung muss zwischen 50 und 2000 W liegen.",

    menu_source: "Datenquelle …",
    no_device: "Netzteil nicht gefunden",
    check_usb: "USB-Kabel des Netzteils prüfen",
    no_answer: "Netzteil antwortet nicht",
    trips: ["Pin-Überstrom", "Schieflast", "über 18 A"],
    src_title: "PinGuard – Datenquelle",
    src_welcome_title: "Willkommen bei PinGuard",
    src_welcome_intro: "Woher soll PinGuard die Werte nehmen?",
    src_psu: "Netzteil am USB:",
    src_ab: "MSI Afterburner:",
    src_not_found: "nicht gefunden",
    src_ab_states: ["läuft, liefert PSU-Werte", "läuft, ohne PSU-Werte", "läuft nicht"],
    src_modes: ["Automatisch (empfohlen)", "Immer direkt vom Netzteil (USB)", "Nur MSI Afterburner"],
    src_mode_notes: [
        "Afterburner, solange es PSU-Werte liefert. Sonst direkt vom Netzteil.",
        "Zeigt zusätzlich die Ursache einer Abschaltung. Braucht kein Afterburner.",
        "Wie bisher. PinGuard fragt das Netzteil nie selbst ab.",
    ],
    src_rate: "Abfragen pro Sekunde (direkt):",
    src_rate_tip: "Wie oft PinGuard das Netzteil selbst abfragt.\nMehr Abfragen zeigen kurze Spitzen eher und kosten etwas mehr CPU-Zeit.\nOhne Wirkung, solange die Werte von Afterburner kommen.",
    src_ab_tip: "Afterburner läuft, gibt aber keine Netzteil-Werte weiter. In Afterburner unter\nEinstellungen → Überwachung: über „…“ das Plugin PSU.dll anhaken,\ndanach in der Liste die Einträge „PSU …“ anhaken und mit OK bestätigen.",
    src_readonly: "PinGuard liest nur. Einstellungen des Netzteils werden nie verändert.",
    src_warn: "Afterburner fragt das Netzteil gerade ebenfalls ab. Im Test lief beides zugleich störungsfrei. Friert Afterburners Überwachung doch einmal ein, Afterburner neu starten.",
    src_later: "Später änderbar über Rechtsklick → Datenquelle …",
    src_start: "Starten",
    src_check: "Bitte prüfen:",
    src_checks: "1. Das USB-Kabel vom Netzteil steckt an einem internen USB-2.0-Anschluss des Mainboards.\n2. Unterstützte Modelle: MPG Ai1300TS und MPG Ai1600TS.",
    src_searching: "PinGuard sucht im Hintergrund weiter und zeigt die Werte, sobald eine Quelle da ist.",
    src_retry: "Erneut suchen",
    src_close: "Schließen",
};

static EN: Texts = Texts {
    menu_reset_peaks: "Reset peaks\tDouble-click",
    menu_reset_faults: "Reset alarms\tClick on status",
    menu_settings: "Settings …",
    menu_topmost: "Always on top",
    menu_language: "Language",
    menu_lang_auto: "Automatic (Windows)",
    menu_event_log: "Event log",
    menu_log_record: "Record alarms (events.csv)",
    menu_log_open: "Open folder",
    menu_tray: "Minimize to notification area",
    menu_close_tray: "Close to notification area",
    menu_autostart: "Start with Windows",
    menu_autostart_min: "Start minimized",
    menu_minimal: "Minimal view	M",
    menu_skin: "Skin\tS",
    skin_names: ["Classic", "Stealth", "Harness", "Hex radar", "Strip"],
    menu_exit: "Exit",
    btn_minimize: "Minimize",
    btn_minimize_tray: "Minimize to tray",
    btn_close: "Exit",
    btn_close_tray: "Close to tray",
    btn_minimal: "Minimal view (M)",
    btn_full: "Full view (M)",

    connector: "Connector",
    head_conn: "CONNECTOR",
    head_psu: "PSU",
    head_hist: "HISTORY · 2 MIN",
    chips: ["ALARM C1", "ALARM C2", "OVERCURRENT", "IMBALANCE", "LINK"],
    chip_ok: "ALL OK",
    chip_nodata: "NO DATA",
    lbl_power: "Power",
    lbl_sum: "Σ Amps",
    lbl_max: "Max",
    lbl_delta: "Δ Pins",
    lbl_dev: "Dev.",
    lbl_load: "Load",
    lbl_gpu: "GPU",
    lbl_eff: "Eff.",
    lbl_temp: "Temp.",
    lbl_fan: "Fan",
    waiting: "waiting for data …",
    frozen: "values frozen – restart it",
    no_psu: "No PSU data",
    enable_plugin: "Enable PSU plugin in Afterburner",
    no_values: "No values from the PSU",
    check_psu: "Check the USB link to the PSU",

    no_data: "no data",
    st_disabled: "Alarm is disabled.",
    st_active: "Active now.",
    st_latched: "Was triggered – click to reset.",
    st_ok: "OK.",
    st_unknown: "Not evaluated: its values are missing.",
    link_latched: "Was interrupted – click to reset.",
    tip_psu_w: "Total PSU output power (DC side)",
    tip_eff: "Efficiency reported by the PSU",
    tip_temp: "Temperature inside the PSU",
    tip_fan: "PSU fan speed\n0 rpm: fan stopped",

    dlg_title: "PinGuard – Settings",
    grp_limits: "Limits",
    grp_alarms: "Alarms",
    grp_display: "Display",
    limit_rows: [
        "Pin yellow at",
        "Pin red / overcurrent at",
        "Bar full scale",
        "Measure imbalance as",
        "Imbalance (max − min) at",
        "Imbalance (dev. from mean) at",
        "  … only from connector Σ",
        "Rated power per connector",
    ],
    modes: ["Amps", "Percent"],
    alarm_cols: ["On", "Latch", "Sound", "Show"],
    alarm_note: "Latch: stays marked orange until the status bar is clicked.\nShow: restore the window, bring it to the front and flash.",
    disp_conn: "Connector",
    disp_psu: "PSU",
    disp_bars: "Bars",
    load_note: "Load refers to the rated power per connector.",
    btn_defaults: "Defaults",
    btn_cancel: "Cancel",
    err_number: "Please enter a number.",
    fault_titles: ["PSU alarm connector 1", "PSU alarm connector 2", "Overcurrent (pin ≥ red)", "Imbalance", "Connection lost"],
    metric_titles: [
        "Power",
        "Σ Current",
        "Highest pin",
        "Imbalance",
        "Load",
        "GPU power",
        "Power (DC)",
        "Efficiency",
        "Temperature",
        "Fan",
        "Voltage rails",
        "History instead",
        "Mean line",
        "Warning line (yellow)",
    ],

    limit_tips: [
        "A pin turns yellow at this current.\nWith 600 W spread evenly, each pin carries about 8.3 A.\nSo yellow means the pin carries more than its share.",
        "At this current a pin turns red and the overcurrent alarm fires.\nThe 12V-2x6 specification allows 9.2 A per pin.\nThe alarm ends slightly below the limit (0.3 A) so it does not flutter.",
        "Current at which a pin bar is full.\nOnly changes the display, not the alarms.",
        "Percent: largest deviation of a pin from the mean.\nWorks the same at any load, a failed pin always gives 100 %.\nAmps: highest minus lowest pin.\nCan miss even a failed pin at low load.",
        "Alarm at this difference between the highest and the lowest pin.\nThe figure turns yellow at half the limit.\nThe alarm ends 10 % below the limit.",
        "Alarm when a pin deviates this far from the mean of the six pins.\nThe figure turns yellow at half the limit.\nThe alarm ends 10 % below the limit.",
        "Below this total connector current, imbalance is not evaluated.\nAt low load, measurement noise alone gives large percentages.",
        "Reference for the “Load” figure: yellow at 85 %, red at 100 %.\nDoes not raise an alarm.",
    ],
    fault_tips: [
        "The PSU itself reports an alarm for connector 1.\nThe limits above do not affect it.",
        "The PSU itself reports an alarm for connector 2.\nThe limits above do not affect it.",
        "PinGuard checks every pin against “Pin red / overcurrent at”.",
        "PinGuard checks whether the current is spread unevenly over the pins.\nOnly while all six pins of a connector deliver values.",
        "No PSU data is arriving any more.\nShown by the connection dot in the main window.",
    ],
    col_tips: [
        "Evaluate and show the alarm.\nWhen off, there is no notice, no sound and no entry in the event log.",
        "Stays marked orange after it ended, until the status line is clicked.\nThis way you also notice a short alarm you missed.",
        "Short warning beep (about 1 s) when the alarm fires.",
        "Brings the window to the front and flashes it in the taskbar.\nThe game or program in use keeps the keyboard.",
    ],
    metric_tips: [
        "Power through the 12V-2x6 connector: sum of pin currents × 12 V voltage",
        "Sum of all pin currents",
        "The highest pin current and the pin that carries it",
        "How unevenly the current is spread over the pins, measured as chosen on the left",
        "Connector power in percent of the rated power per connector",
        "Power draw of the whole graphics card.\nOnly comes from Afterburner (sensor “Power”), not available when reading directly.",
        "Total output power of the PSU.\nThe draw from the wall is somewhat higher (power ÷ efficiency).",
        "Efficiency reported by the PSU",
        "Temperature inside the PSU",
        "PSU fan speed",
        "Voltage and current of the 12 V, 5 V and 3.3 V rails",
        "Shows connector power over the last 2 minutes as a chart.\nIt replaces the four PSU values above.",
        "Dashed line at the mean of the pins.\nWith an even load all bars end close to it.",
        "Yellow line at “Pin yellow at”.\nWhen off, only the line is gone; pins still turn yellow.",
    ],
    defaults_tip: "Resets limits, alarms and display.\nOnly takes effect with OK.",
    off_amps: "Locked: only applies when measuring in amps.",
    off_percent: "Locked: only applies when measuring in percent.",
    off_alarm: "Locked: the alarm is not on.",
    off_history: "Locked: the history takes the place of these values.",

    err_warn_range: "Yellow limit must be between 0.1 and 50 A.",
    err_limit_range: "Red limit must be between 0.1 and 50 A.",
    err_warn_above: "Yellow limit must not be above the red limit.",
    err_full_scale: "Full scale must be between 1 and 50 A.",
    err_full_scale_low: "Full scale must not be below the red limit.",
    err_imb_a: "Imbalance limit must be between 0.1 and 50 A.",
    err_imb_pct: "Imbalance limit must be between 1 and 500 %.",
    err_min_load: "Minimum load must be between 0 and 300 A.",
    err_rated_w: "Rated power must be between 50 and 2000 W.",

    menu_source: "Data source …",
    no_device: "PSU not found",
    check_usb: "Check the PSU's USB cable",
    no_answer: "PSU not answering",
    trips: ["pin overcurrent", "imbalance", "above 18 A"],
    src_title: "PinGuard – Data source",
    src_welcome_title: "Welcome to PinGuard",
    src_welcome_intro: "Where should PinGuard get its values from?",
    src_psu: "PSU on USB:",
    src_ab: "MSI Afterburner:",
    src_not_found: "not found",
    src_ab_states: ["running, delivers PSU values", "running, no PSU values", "not running"],
    src_modes: ["Automatic (recommended)", "Always directly from the PSU (USB)", "MSI Afterburner only"],
    src_mode_notes: [
        "Afterburner while it delivers PSU values, otherwise directly from the PSU.",
        "Also shows why the PSU tripped. Does not need Afterburner.",
        "As before. PinGuard never queries the PSU itself.",
    ],
    src_rate: "Queries per second (direct):",
    src_rate_tip: "How often PinGuard queries the PSU itself.\nMore queries catch short peaks better and take slightly more CPU time.\nNo effect while the values come from Afterburner.",
    src_ab_tip: "Afterburner is running but passes on no PSU values. In Afterburner under\nSettings → Monitoring: tick the plugin PSU.dll via “…”,\nthen tick the “PSU …” entries in the list and confirm with OK.",
    src_readonly: "PinGuard only reads. PSU settings are never changed.",
    src_warn: "Afterburner is querying the PSU as well right now. Both at once ran without trouble in testing. If Afterburner's monitoring ever freezes, restart Afterburner.",
    src_later: "Change it later via right-click → Data source …",
    src_start: "Start",
    src_check: "Please check:",
    src_checks: "1. The USB cable from the PSU is plugged into an internal USB 2.0 header of the mainboard.\n2. Supported models: MPG Ai1300TS and MPG Ai1600TS.",
    src_searching: "PinGuard keeps searching in the background and shows the values as soon as a source is there.",
    src_retry: "Search again",
    src_close: "Close",
};

// ---------------------------------------------------------------- Texte mit Platzhaltern
// Zahlen kommen bereits formatiert (`short`/`fixed`) herein.

fn pick(de: String, en: String) -> String {
    match lang() {
        Lang::De => de,
        Lang::En => en,
    }
}

/// Hinweis, wenn die Datenquelle nicht läuft.
pub fn not_running(source: &str) -> String {
    pick(format!("{source} läuft nicht"), format!("{source} not running"))
}

/// Hinweis, wenn die Datenquelle läuft, aber keine neuen Werte mehr liefert.
pub fn not_responding(source: &str) -> String {
    pick(format!("{source} reagiert nicht"), format!("{source} not responding"))
}

/// Ursache eines Netzteil-Alarms (`PsuSnapshot::trip`), wie sie das Netzteil nennt.
pub fn trip_reason(code: u8) -> String {
    let what = t().trips.get(code.wrapping_sub(1) as usize).map_or_else(|| code.to_string(), |s| s.to_string());
    pick(format!("Ursache: {what}"), format!("reason: {what}"))
}

/// Statuszeile: Netzteil-Alarm von Stecker `n` (1-basiert).
pub fn fault_alarm(n: usize) -> String {
    pick(format!("Netzteil-Alarm Stecker {n}: vom Netzteil selbst gemeldet"), format!("PSU alarm connector {n}: reported by the PSU itself"))
}

pub fn fault_overcurrent(a: &str) -> String {
    pick(format!("Überstrom: ein Pin führt {a} A oder mehr"), format!("Overcurrent: a pin carries {a} A or more"))
}

pub fn fault_imbalance_amps(a: &str) -> String {
    pick(
        format!("Schieflast: größter minus kleinster Pin-Strom ab {a} A"),
        format!("Imbalance: highest minus lowest pin current at {a} A or more"),
    )
}

pub fn fault_imbalance_pct(p: &str) -> String {
    pick(format!("Schieflast: ein Pin weicht {p} % oder mehr vom Mittel ab"), format!("Imbalance: a pin deviates {p} % or more from the mean"))
}

pub fn fault_nodata(source: &str) -> String {
    pick(format!("Verbindung: keine Netzteil-Daten von {source}"), format!("Link: no PSU data from {source}"))
}

/// Verbindungspunkt, wenn Daten ankommen.
pub fn link_ok(source: &str) -> String {
    pick(format!("Verbindung: Netzteil-Daten kommen von {source}"), format!("Link: receiving PSU data from {source}"))
}

/// Verbindungspunkt bei abgeschaltetem Alarm.
pub fn link_about(source: &str) -> String {
    pick(format!("Verbindung zu {source}"), format!("Link to {source}"))
}

/// Rote Linie im Balken-Panel.
pub fn tip_pin_limit(a: &str) -> String {
    pick(
        format!("Überstrom-Grenze: {a} A je Pin\nAb hier wird der Pin rot und ÜBERSTROM löst aus."),
        format!("Overcurrent limit: {a} A per pin\nAt this level the pin turns red and the overcurrent alarm triggers."),
    )
}

/// Gelbe Linie im Balken-Panel.
pub fn tip_pin_warn(a: &str) -> String {
    pick(format!("Warnschwelle: {a} A je Pin\nAb hier wird der Pin gelb."), format!("Warning threshold: {a} A per pin\nAt this level the pin turns yellow."))
}

/// Mittelwert-Linie; `conn` nur in der Zwei-Stecker-Ansicht (1-basiert),
/// `mean` fertig formatiert ohne Einheit.
pub fn tip_mean(conn: Option<usize>, mean: &str) -> String {
    let (of_de, of_en) = match conn {
        Some(c) => (format!(" von Stecker {c}"), format!(" of connector {c}")),
        None => (String::new(), String::new()),
    };
    pick(
        format!("Mittelwert der sechs Pins{of_de}: {mean} A\nGestrichelte Linie; bei gleichmäßiger Last enden alle Balken nahe daran."),
        format!("Mean of the six pins{of_en}: {mean} A\nDashed line; with an even load all bars end close to it."),
    )
}

/// Legende der Mittelwert-Linie in der Titelzeile; `mean` ohne Einheit.
pub fn mean_legend(mean: &str) -> String {
    pick(format!("Ø {mean} A"), format!("Ø {mean} A"))
}

/// Ein Pin-Balken; `now` ist der fertige Wert ("6,20 A" oder "keine Daten").
pub fn tip_pin(conn: usize, pin: usize, now: &str, peak: &str) -> String {
    pick(
        format!("Stecker {conn} · Pin {pin}\nAktuell: {now}\nPeak: {peak} A (Doppelklick setzt zurück)"),
        format!("Connector {conn} · Pin {pin}\nNow: {now}\nPeak: {peak} A (double-click resets)"),
    )
}

fn scope(both: bool) -> &'static str {
    match (lang(), both) {
        (_, false) => "",
        (Lang::De, true) => " beider Stecker",
        (Lang::En, true) => " of both connectors",
    }
}

/// Steckerleistung; `peak` = höchster Wert seit Start/Reset mit Einheit.
pub fn tip_conn_w(both: bool, peak: &str) -> String {
    let s = scope(both);
    pick(
        format!("Leistung über den 12V-2x6-Stecker\nSumme der Pin-Ströme{s} × 12-V-Spannung\nPeak seit Start: {peak} (Doppelklick setzt zurück)"),
        format!("Power through the 12V-2x6 connector\nSum of pin currents{s} × 12 V voltage\nPeak since start: {peak} (double-click resets)"),
    )
}

pub fn tip_load(rated_w: &str) -> String {
    pick(
        format!("Auslastung: Steckerleistung bezogen auf {rated_w} W Nennleistung je Stecker\nGelb ab 85 %, rot ab 100 %"),
        format!("Load: connector power relative to {rated_w} W rated power per connector\nYellow at 85 %, red at 100 %"),
    )
}

pub fn tip_sum(both: bool) -> String {
    let s = scope(both);
    pick(format!("Summe der Pin-Ströme{s}"), format!("Sum of pin currents{s}"))
}

pub fn tip_max(both: bool, warn: &str, limit: &str) -> String {
    let (ex_de, ex_en) = if both { ("1.3 = Stecker 1, Pin 3", "1.3 = connector 1, pin 3") } else { ("P3 = Pin 3", "P3 = pin 3") };
    pick(
        format!("Höchster Pin-Strom im Moment\n{ex_de}\nGelb ab {warn} A, rot ab {limit} A"),
        format!("Highest pin current right now\n{ex_en}\nYellow at {warn} A, red at {limit} A"),
    )
}

fn worst(both: bool) -> &'static str {
    match (lang(), both) {
        (_, false) => "",
        (Lang::De, true) => "\nAngezeigt wird der höhere Wert beider Stecker.",
        (Lang::En, true) => "\nShows the higher value of both connectors.",
    }
}

pub fn tip_imbalance_amps(both: bool, yellow: &str, alarm: &str) -> String {
    let w = worst(both);
    pick(
        format!("Schieflast: größter minus kleinster Pin-Strom\nGelb ab {yellow} A, Alarm ab {alarm} A{w}"),
        format!("Imbalance: highest minus lowest pin current\nYellow at {yellow} A, alarm at {alarm} A{w}"),
    )
}

pub fn tip_imbalance_pct(both: bool, yellow: &str, alarm: &str, min_load: &str) -> String {
    let w = worst(both);
    pick(
        format!("Schieflast: größte Abweichung eines Pins vom Mittelwert\nGelb ab {yellow} %, Alarm ab {alarm} %, bewertet ab {min_load} A Steckerstrom{w}"),
        format!("Imbalance: largest deviation of a pin from the mean\nYellow at {yellow} %, alarm at {alarm} %, evaluated from {min_load} A connector current{w}"),
    )
}

pub fn tip_gpu(source: &str) -> String {
    pick(
        format!("Leistungsaufnahme der Grafikkarte\n(Sensor „Power“ aus {source})"),
        format!("Power draw of the graphics card\n(sensor “Power” from {source})"),
    )
}

/// Verlaufskurve; Werte fertig mit Einheit, `peak` mit Alter in Sekunden.
pub fn tip_history(now: &str, peak: Option<(&str, u64)>, scale: &str) -> String {
    let (pk_de, pk_en) = match peak {
        Some((w, 0)) => (format!("Peak: {w} (gerade eben)"), format!("Peak: {w} (just now)")),
        Some((w, s)) => (format!("Peak: {w} (vor {})", duration(s)), format!("Peak: {w} ({} ago)", duration(s))),
        None => ("Peak: –".to_string(), "Peak: –".to_string()),
    };
    pick(
        format!("Steckerleistung der letzten 2 Minuten\nAktuell: {now}\n{pk_de}\nSkala 0–{scale} W, Lücke = keine Daten"),
        format!("Connector power over the last 2 minutes\nNow: {now}\n{pk_en}\nScale 0–{scale} W, gap = no data"),
    )
}

/// Alarm-Gedächtnis im Tooltip: Uhrzeit ("14:32"), schlimmster Wert (fertig
/// formatiert, siehe `memo_pin`/`memo_peak`) und Dauer in Sekunden.
/// `count`: Auslösungen seit dem Zurücksetzen; ab der zweiten steht die
/// Zahl dabei, Uhrzeit und Dauer gelten dann der letzten, der Wert allen.
pub fn memo_line(time: &str, worst: Option<&str>, secs: u64, count: u32) -> String {
    let d = duration(secs);
    let n = if count > 1 { format!(" ({count}×)") } else { String::new() };
    match worst {
        Some(w) => pick(format!("Ausgelöst {time} Uhr{n}, {w}, Dauer {d}"), format!("Triggered {time}{n}, {w}, duration {d}")),
        None => pick(format!("Ausgelöst {time} Uhr{n}, Dauer {d}"), format!("Triggered {time}{n}, duration {d}")),
    }
}

/// Zeile im Tooltip des Tray-Symbols: Alarme, die ausgelöst hatten und noch
/// gehalten sind (`names` fertig verbunden).
pub fn tray_was(names: &str) -> String {
    pick(format!("War aktiv: {names}"), format!("Was active: {names}"))
}

/// Höchster Pin-Strom eines Alarms; `conn` nur, wenn der Stecker genannt
/// werden soll (1-basiert), `amps` fertig formatiert.
pub fn memo_pin(conn: Option<usize>, pin: usize, amps: &str) -> String {
    match conn {
        Some(c) => pick(format!("Stecker {c} Pin {pin}: {amps} A"), format!("connector {c} pin {pin}: {amps} A")),
        None => pick(format!("Pin {pin}: {amps} A"), format!("pin {pin}: {amps} A")),
    }
}

/// Höchster Wert eines Alarms mit Einheit ("3,40 A", "42 %").
pub fn memo_peak(value: &str) -> String {
    pick(format!("Spitze {value}"), format!("peak {value}"))
}

/// Tooltip des Tray-Symbols: Steckerleistung und höchster Pin (fertig
/// formatiert, `pin` wie im Panel: "P3" bzw. "1.3").
pub fn tray_values(watts: &str, amps: &str, pin: &str) -> String {
    pick(format!("Stecker {watts} · Max {amps} ({pin})"), format!("Connector {watts} · max {amps} ({pin})"))
}

/// Markierung des höchsten Werts in der Kurve; `w` ohne Einheit.
pub fn chart_peak(w: &str) -> String {
    pick(format!("Peak {w} W"), format!("Peak {w} W"))
}

/// Dauer in Sekunden, kurz: "4 s", "2 min 5 s", "1 h 3 min".
pub fn duration(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if h > 0 {
        format!("{h} h {m} min")
    } else if m > 0 {
        format!("{m} min {s} s")
    } else {
        format!("{s} s")
    }
}

/// Spannungsschiene; `volts` ist die Nennspannung ohne Einheit ("3,3").
pub fn tip_rail(volts: &str) -> String {
    pick(format!("{volts}-V-Schiene des Netzteils: Spannung · Strom"), format!("{volts} V rail of the PSU: voltage · current"))
}

/// Zeile unter dem Tooltip eines Grenzwerts; Zahlen fertig formatiert.
pub fn tip_range(default: &str, lo: &str, hi: &str, unit: &str) -> String {
    pick(format!("Standard {default} {unit}, erlaubt {lo} bis {hi} {unit}"), format!("Default {default} {unit}, allowed {lo} to {hi} {unit}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_follow_language() {
        set_lang(Lang::De);
        assert_eq!(fixed(6.2, 2), "6,20");
        assert_eq!(short(9.2), "9,2");
        assert_eq!(short(12.0), "12");
        assert_eq!(short(0.25), "0,25");
        set_lang(Lang::En);
        assert_eq!(fixed(6.2, 2), "6.20");
        assert_eq!(short(9.2), "9.2");
        assert_eq!(short(600.0), "600");
        assert_eq!(fixed(3.3, 0), "3");
    }

    #[test]
    fn pref_and_langid() {
        assert_eq!(Lang::from_langid(0x0407), Lang::De); // de-DE
        assert_eq!(Lang::from_langid(0x0C07), Lang::De); // de-AT
        assert_eq!(Lang::from_langid(0x0807), Lang::De); // de-CH
        assert_eq!(Lang::from_langid(0x0409), Lang::En); // en-US
        assert_eq!(Lang::from_langid(0x040C), Lang::En); // fr-FR
        assert_eq!(LangPref::Auto.resolve(Lang::De), Lang::De);
        assert_eq!(LangPref::Auto.resolve(Lang::En), Lang::En);
        assert_eq!(LangPref::En.resolve(Lang::De), Lang::En);
        assert_eq!(LangPref::De.resolve(Lang::En), Lang::De);
        for p in [LangPref::Auto, LangPref::De, LangPref::En] {
            assert_eq!(LangPref::from_key(p.key()), Some(p));
        }
        assert_eq!(LangPref::from_key("fr"), None);
    }

    #[test]
    fn texts_switch() {
        set_lang(Lang::De);
        assert_eq!(t().chips[2], "ÜBERSTROM");
        assert_eq!(not_running("Afterburner"), "Afterburner läuft nicht");
        assert_eq!(not_responding("Afterburner"), "Afterburner reagiert nicht");
        set_lang(Lang::En);
        assert_eq!(t().chips[2], "OVERCURRENT");
        assert_eq!(not_running("Afterburner"), "Afterburner not running");
        assert_eq!(not_responding("Afterburner"), "Afterburner not responding");
        // Englische Tabelle ohne Umlaute/ß (Hinweis auf vergessene Übersetzung)
        let all = [EN.chips.as_slice(), EN.limit_rows.as_slice(), EN.fault_titles.as_slice(), EN.metric_titles.as_slice(), EN.trips.as_slice(), EN.src_modes.as_slice(), EN.src_mode_notes.as_slice(), EN.src_ab_states.as_slice(), EN.limit_tips.as_slice(), EN.fault_tips.as_slice(), EN.col_tips.as_slice(), EN.metric_tips.as_slice(), &[EN.defaults_tip, EN.off_amps, EN.off_percent, EN.off_alarm, EN.off_history, EN.src_rate_tip, EN.src_ab_tip, EN.src_warn, EN.src_checks, EN.src_searching, EN.no_device, EN.check_usb]].concat();
        assert!(all.iter().all(|s| !s.contains(['ä', 'ö', 'ü', 'Ä', 'Ö', 'Ü', 'ß'])));
    }
}
