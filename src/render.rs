//! Zeichnen mit GDI (Text, ClearType) und GDI+ (geglättete Formen) in einen
//! Backbuffer. Gezeichnet wird nur auf Anforderung (neue Daten, WM_PAINT,
//! Größenänderung) – es gibt keine Animationsschleife.
//!
//! Bewusst kein Direct2D: Direct2D lädt auch im Software-Modus D3D/WARP, und
//! dann injiziert sich RTSS (samt NVAPI) in den Prozess – das kostete
//! ~30 MB Working Set und ~60 MB privaten Speicher mehr.
//!
//! Das Layout ist in einem festen Basisraster (`BASE_W` × `BASE_H` DIPs)
//! definiert und wird auf die Fenstergröße skaliert.

use crate::i18n::{self, fixed, short, t};
use crate::model::*;
use crate::source::Reading;
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, RECT, SIZE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::GdiPlus::*;

mod skins;

/// Aussehen der Oberfläche (INI `skin`). `Classic` ist das ursprüngliche
/// Layout in diesem Modul, die übrigen zeichnet `skins.rs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Skin {
    Classic = 0,
    /// Standard bei neuer Installation (siehe `Settings::parse`)
    #[default]
    Stealth = 1,
    Harness = 2,
    Radar = 3,
    Strip = 4,
}
pub const SKIN_COUNT: usize = 5;
pub const SKINS: [Skin; SKIN_COUNT] = [Skin::Classic, Skin::Stealth, Skin::Harness, Skin::Radar, Skin::Strip];

impl Skin {
    /// Schlüssel in der INI-Datei.
    pub fn key(self) -> &'static str {
        ["classic", "stealth", "harness", "radar", "strip"][self as usize]
    }
    pub fn from_key(k: &str) -> Option<Self> {
        SKINS.into_iter().find(|s| s.key() == k)
    }
    /// Name im Menü (aktuelle Sprache).
    pub fn title(self) -> &'static str {
        t().skin_names[self as usize]
    }
}

pub const BASE_W: f32 = 440.0;
pub const BASE_H: f32 = 196.0;
/// Statuszeile (Klick = Fehler zurücksetzen), in Basiskoordinaten.
pub const STATUS_Y0: f32 = 166.0;
pub const STATUS_Y1: f32 = 190.0;
pub const STATUS_X0: f32 = 6.0;
pub const STATUS_X1: f32 = 434.0;
/// Breite der Minimalansicht (nur das Balken-Panel, gleiche Höhe).
pub const MIN_W: f32 = 212.0;
/// Statuszeile der Minimalansicht: Steckerleistung links, Sammelstatus rechts.
const MIN_POWER_X1: f32 = 70.0;
const MIN_CHIP_X0: f32 = 75.0;
const MIN_X1: f32 = 206.0;

/// Basisgröße des Layouts (Breite, Höhe) je nach Skin und Ansicht.
pub fn base_size(skin: Skin, minimal: bool) -> (f32, f32) {
    match (skin, minimal) {
        (Skin::Classic | Skin::Stealth, true) => (MIN_W, BASE_H),
        (Skin::Harness, true) => (skins::HARNESS_MIN_W, BASE_H),
        (Skin::Radar, true) => (BASE_H, BASE_H),
        (Skin::Strip, false) => (BASE_W, skins::STRIP_H),
        (Skin::Strip, true) => (skins::STRIP_MIN_W, skins::STRIP_H),
        (_, false) => (BASE_W, BASE_H),
    }
}

/// Umriss des Fensters in Basiskoordinaten für Skins mit abgeschrägten
/// Ecken; leer = rechteckiges Fenster.
pub fn window_shape(skin: Skin, minimal: bool) -> Vec<(f32, f32)> {
    skins::outline(skin, minimal, 0.0)
}

/// Löst ein Klick an dieser Stelle (Basiskoordinaten) das Zurücksetzen der
/// gehaltenen Alarme aus? Statusfelder und Verbindungsanzeige.
pub fn clears_at(x: f32, y: f32, v: &View) -> bool {
    if v.skin == Skin::Classic {
        status_hit(x, y, v.minimal) || !v.minimal && link_hit(x, y, v.config, v.monitor)
    } else {
        skins::clears_at(x, y, v)
    }
}

/// Klickfläche der Statuszeile (Klick = gehaltene Alarme zurücksetzen).
pub fn status_hit(x: f32, y: f32, minimal: bool) -> bool {
    let x0 = if minimal { MIN_CHIP_X0 } else { STATUS_X0 };
    let x1 = if minimal { MIN_X1 } else { STATUS_X1 };
    (x0..=x1).contains(&x) && (STATUS_Y0..=STATUS_Y1).contains(&y)
}

// Farben (Ampel aus den RTSS-Overlays übernommen)
const GREEN: u32 = 0x3CDC78;
const YELLOW: u32 = 0xFFC400;
const RED: u32 = 0xFF3B3B;
const BG: u32 = 0x101216;
const PANEL: u32 = 0x1A1D23;
const TRACK: u32 = 0x272B33;
const TEXT: u32 = 0xF0F0F0;
const DIM: u32 = 0x8A909C;
const FAINT: u32 = 0x4A505C;
/// Pin-Nummern: heller als `FAINT`, damit sie auch klein lesbar bleiben.
const PIN_NO: u32 = 0x6A7080;
const ACCENT: u32 = 0x4FC3F7;
const AMBER: u32 = 0xFFA726;

fn argb(c: u32, a: f32) -> u32 {
    ((a.clamp(0.0, 1.0) * 255.0) as u32) << 24 | (c & 0xFFFFFF)
}

/// RGB → COLORREF (BGR); Alpha wird mit dem Hintergrund `bg` vorgemischt,
/// weil GDI-Text keine Transparenz kennt.
fn colorref(c: u32, a: f32, bg: u32) -> COLORREF {
    let mix = |sh: u32| {
        let f = ((c >> sh) & 0xFF) as f32;
        let b = ((bg >> sh) & 0xFF) as f32;
        (f * a + b * (1.0 - a)).round() as u32
    };
    COLORREF(mix(16) | mix(8) << 8 | mix(0) << 16)
}

fn level_color(l: &Limits, a: f32) -> u32 {
    match l.pin_level(a) {
        0 => GREEN,
        1 => YELLOW,
        _ => RED,
    }
}

/// Farbe des Pins `p`: nach seinem Strom; der Ausreißer einer Schieflast
/// (z. B. ein toter Pin mit 0 A) in deren Stufe statt in gesundem Grün.
fn pin_color(l: &Limits, st: &ConnectorStats, p: usize) -> u32 {
    match l.pin_state(st, p) {
        0 => GREEN,
        1 => YELLOW,
        _ => RED,
    }
}

/// Farbe einer Kennzahl: unauffällig weiß, Farbe nur bei Warnung/Alarm.
fn value_color(level: u8) -> u32 {
    match level {
        0 => TEXT,
        1 => YELLOW,
        _ => RED,
    }
}

#[derive(Clone, Copy)]
struct R {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

fn rect(l: f32, t: f32, r: f32, b: f32) -> R {
    R { left: l, top: t, right: r, bottom: b }
}

// Balkenfläche (Basiskoordinaten); von Zeichnen und Tooltips gemeinsam genutzt.
const BAR_TOP: f32 = 30.0;
const BAR_BOTTOM: f32 = 124.0;
const BAR_X0: f32 = 14.0;
const BAR_X1: f32 = 198.0;

/// y-Position eines Pin-Stroms in der Balkenfläche.
fn amp_y(lim: &Limits, a: f32) -> f32 {
    let fs = lim.full_scale_a;
    BAR_BOTTOM - (a.clamp(0.0, fs) / fs) * (BAR_BOTTOM - BAR_TOP)
}

/// Breite des Strichmusters plus Abstand vor dem Text der Mittelwert-Legende.
const MEAN_LEG_SAMPLE: f32 = 9.5;

/// Titel des Balken-Panels in der Ein-Stecker-Ansicht.
fn title_text(conn: usize) -> String {
    format!("12V-2x6 · {} {}", t().connector, conn + 1)
}

/// y-Position der Mittelwert-Linie eines Steckers.
fn mean_y(lim: &Limits, st: &ConnectorStats) -> f32 {
    amp_y(lim, st.sum_a / PINS as f32)
}

/// Breite einer Steckergruppe und Abstand zwischen den Gruppen.
fn bar_groups(n: usize) -> (f32, f32) {
    let gap = if n == 2 { 10.0 } else { 0.0 };
    ((BAR_X1 - BAR_X0 - gap * (n as f32 - 1.0)) / n as f32, gap)
}

/// Anordnung des Kennzahlen-Panels: je Gruppe eine Überschrift und darunter
/// die eingeblendeten Kennzahlen zweispaltig. Von Zeichnen und Tooltips
/// gemeinsam genutzt.
struct MetricLayout {
    heads: Vec<(&'static str, R)>,
    cells: Vec<(Metric, R)>,
    /// Fläche der Verlaufskurve unter ihrer Überschrift (ersetzt die
    /// Gruppe „Netzteil“)
    chart: Option<R>,
}

/// Mindesthöhe der Verlaufskurve; die Stecker-Zeilen werden notfalls
/// gestaucht.
const CHART_MIN_H: f32 = 36.0;

/// Gruppen mit Überschrift in der aktuellen Sprache.
fn metric_groups() -> [(&'static str, &'static [Metric]); 2] {
    [(t().head_conn, &CONNECTOR_METRICS), (t().head_psu, &PSU_METRICS)]
}
const METRIC_X0: f32 = 212.0;
const METRIC_COL_W: f32 = 111.0;
const METRIC_TOP: f32 = 10.0;
/// Oberkante der Schienen-Zeile.
const RAILS_TOP: f32 = 130.0;

fn metric_layout(cfg: &Config) -> MetricLayout {
    // Mit Verlaufskurve entfällt die Netzteil-Gruppe (zweite Gruppe).
    let hist = cfg.shows(Metric::History);
    let groups: Vec<(&'static str, Vec<Metric>)> = metric_groups()
        .iter()
        .take(if hist { 1 } else { 2 })
        .map(|(name, ms)| (*name, ms.iter().copied().filter(|m| cfg.shows(*m)).collect::<Vec<_>>()))
        .filter(|(_, ms)| !ms.is_empty())
        .collect();
    let mut out = MetricLayout { heads: Vec::new(), cells: Vec::new(), chart: None };
    let rows: usize = groups.iter().map(|(_, ms)| ms.len().div_ceil(2)).sum();
    if rows == 0 && !hist {
        return out;
    }
    let avail = if cfg.shows(Metric::Rails) { RAILS_TOP } else { 157.0 } - METRIC_TOP;
    // Normal 24er-Zeilen; sind alle Kennzahlen eingeblendet (5 Zeilen),
    // werden sie auf gut 19 gestaucht. Die Kurve bekommt mindestens
    // `CHART_MIN_H` und sonst den ganzen Rest.
    let head_h = 12.0;
    let heads = groups.len() + hist as usize;
    let chart_min = if hist { CHART_MIN_H } else { 0.0 };
    let row_h = ((avail - heads as f32 * head_h - chart_min) / rows.max(1) as f32).min(24.0);
    let mut y = METRIC_TOP;
    for (name, ms) in &groups {
        out.heads.push((name, rect(METRIC_X0, y, METRIC_X0 + 2.0 * METRIC_COL_W, y + head_h)));
        y += head_h;
        for (i, m) in ms.iter().enumerate() {
            let x = METRIC_X0 + (i % 2) as f32 * METRIC_COL_W;
            let top = y + (i / 2) as f32 * row_h;
            out.cells.push((*m, rect(x, top, x + METRIC_COL_W, top + row_h)));
        }
        y += ms.len().div_ceil(2) as f32 * row_h;
    }
    if hist {
        out.heads.push((t().head_hist, rect(METRIC_X0, y, METRIC_X0 + 2.0 * METRIC_COL_W, y + head_h)));
        y += head_h;
        out.chart = Some(rect(METRIC_X0, y, METRIC_X0 + 2.0 * METRIC_COL_W, METRIC_TOP + avail));
    }
    out
}

/// Zeichenfläche der Kurve innerhalb ihrer Fläche: links bündig mit den
/// Kennzahlen, rechts Platz für die Skala.
fn chart_plot(r: R) -> R {
    rect(r.left + 9.0, r.top + 6.0, r.right - 34.0, r.bottom - 6.0)
}

/// Mittelpunkt des Verbindungspunkts: am Ende der Netzteil-Überschrift;
/// ist die Gruppe ausgeblendet, an der verbleibenden Überschrift, ohne
/// Kennzahlen oben rechts im Panel.
fn link_pos(cfg: &Config) -> (f32, f32) {
    let y = metric_layout(cfg).heads.last().map_or(16.5, |(_, r)| (r.top + 1.0 + r.bottom) / 2.0 + 0.5);
    (422.5, y)
}

/// Liegt der Punkt (Basiskoordinaten) auf der Verbindungsanzeige? Bei
/// aktivem Ausfall gehört der Text links vom Punkt dazu.
pub fn link_hit(x: f32, y: f32, cfg: &Config, monitor: &Monitor) -> bool {
    let (cx, cy) = link_pos(cfg);
    let shows_text = cfg.alarm(Fault::NoData).enabled && monitor.fault(Fault::NoData).active;
    let left = cx - if shows_text { 62.0 } else { 7.0 };
    (left..=cx + 7.0).contains(&x) && (cy - 6.0..=cy + 6.0).contains(&y)
}

/// Fensterknöpfe oben rechts. Das Fenster hat keine Titelleiste; die Knöpfe
/// erscheinen nur, solange die Maus über dem Fenster steht.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WinButton {
    /// Zwischen voller und Minimalansicht umschalten
    View = 0,
    Minimize = 1,
    Close = 2,
}

/// Zustand der Fensterknöpfe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Chrome {
    /// Maus steht über dem Fenster.
    pub shown: bool,
    /// Knopf unter der Maus
    pub hot: Option<WinButton>,
}

const WIN_BUTTONS: [WinButton; 3] = [WinButton::View, WinButton::Minimize, WinButton::Close];

fn button_rect(b: WinButton, skin: Skin, minimal: bool) -> R {
    // Oben rechts: in der Minimalansicht im Balken-Panel, in der Leiste
    // (`Strip`) dicht am oberen Rand.
    let (w, _) = base_size(skin, minimal);
    let (x0, y0) = match skin {
        Skin::Strip => (w - 72.0, 4.0),
        _ => (w - 65.0, 10.0),
    };
    let x = x0 + b as u32 as f32 * 19.0;
    rect(x, y0, x + 16.0, y0 + 12.0)
}

/// Fensterknopf an einem Punkt in Basiskoordinaten (mit etwas Rand, damit
/// zwischen den Knöpfen keine tote Stelle bleibt).
pub fn button_at(x: f32, y: f32, skin: Skin, minimal: bool) -> Option<WinButton> {
    WIN_BUTTONS.into_iter().find(|b| {
        let r = button_rect(*b, skin, minimal);
        (r.left - 1.5..r.right + 1.5).contains(&x) && (r.top - 2.0..r.bottom + 2.0).contains(&y)
    })
}

/// Die angezeigten Statusfelder mit Beschriftung und Fläche. Die Verbindung
/// zur Datenquelle gehört nicht dazu, sie hat ihren Punkt im Kennzahlen-Panel.
fn visible_chips(v: &View) -> Vec<(Fault, &'static str, R)> {
    let chips: Vec<_> =
        FAULTS.iter().filter(|f| **f != Fault::NoData && v.monitor.show_fault(**f)).map(|f| (*f, t().chips[*f as usize])).collect();
    let gap = 5.0;
    let n = chips.len() as f32;
    let cw = (STATUS_X1 - STATUS_X0 - gap * (n - 1.0)) / n;
    chips
        .iter()
        .enumerate()
        .map(|(i, (f, label))| {
            let x = STATUS_X0 + i as f32 * (cw + gap);
            (*f, *label, rect(x, STATUS_Y0, x + cw, STATUS_Y1))
        })
        .collect()
}

/// Sammelstatus der Minimalansicht: alle angezeigten Fehlerarten
/// einschließlich der Verbindung (dort gibt es keinen Verbindungspunkt).
fn min_faults(v: &View) -> Vec<Fault> {
    FAULTS.iter().copied().filter(|f| v.monitor.show_fault(*f)).collect()
}

/// Zustand des Sammelstatus: aktive bzw. gehaltene (nicht mehr aktive)
/// eingeschaltete Alarme.
fn min_state(v: &View) -> (Vec<Fault>, Vec<Fault>) {
    let on: Vec<Fault> = min_faults(v).into_iter().filter(|f| v.config.alarm(*f).enabled).collect();
    let active = on.iter().copied().filter(|f| v.monitor.fault(*f).active).collect();
    let latched = on
        .iter()
        .copied()
        .filter(|f| {
            let st = v.monitor.fault(*f);
            st.latched && !st.active
        })
        .collect();
    (active, latched)
}

/// Sind die Pins überwacht (liefert mindestens einer einen Wert)? Ohne das
/// steht im Sammelstatus kein „alles in Ordnung“.
fn monitored(v: &View) -> bool {
    matches!(v.reading, Reading::Data(s) if s.has_pins())
}

/// Zustand des Rahmens und des Sammelstatus als Ganzes: aktiver Alarm,
/// nur die Verbindung fehlt, gehaltener Alarm, nichts überwacht, sonst in
/// Ordnung. `Chip::Off` kommt nicht vor.
fn overall(v: &View) -> (Chip, String) {
    let (active, latched) = min_state(v);
    if active.iter().any(|f| *f != Fault::NoData) {
        (Chip::Active, min_label(&active))
    } else if !active.is_empty() {
        (Chip::Lost, min_label(&active))
    } else if !latched.is_empty() {
        (Chip::Latched, min_label(&latched))
    } else if !monitored(v) {
        (Chip::Unknown, t().chip_nodata.to_string())
    } else {
        (Chip::Ok, min_label(&[]))
    }
}

/// Beschriftung des Sammelstatus: erster Alarm, weitere als „+N“.
fn min_label(fs: &[Fault]) -> String {
    match fs {
        [] => t().chip_ok.to_string(),
        [f] => t().chips[*f as usize].to_string(),
        [f, rest @ ..] => format!("{} +{}", t().chips[*f as usize], rest.len()),
    }
}

/// Beschreibung einer Fehlerart für den Tooltip.
fn fault_what(lim: &Limits, f: Fault, source: &str) -> String {
    match f {
        Fault::Alarm1 => i18n::fault_alarm(1),
        Fault::Alarm2 => i18n::fault_alarm(2),
        Fault::OverCurrent => i18n::fault_overcurrent(&short(lim.pin_limit_a)),
        Fault::Imbalance => match lim.imbalance_mode {
            ImbalanceMode::Amps => i18n::fault_imbalance_amps(&short(lim.imbalance_a)),
            ImbalanceMode::Percent => i18n::fault_imbalance_pct(&short(lim.imbalance_pct)),
        },
        Fault::NoData => i18n::fault_nodata(source),
    }
}

/// Zustandstext einer Fehlerart für den Tooltip.
fn fault_state(v: &View, f: Fault) -> &'static str {
    match v.monitor.chip(v.config, f) {
        Chip::Off => t().st_disabled,
        Chip::Active | Chip::Lost => t().st_active,
        Chip::Latched => t().st_latched,
        Chip::Unknown => t().st_unknown,
        Chip::Ok => t().st_ok,
    }
}

/// Tooltip der Steckerleistung in der Minimalansicht.
fn min_power_hint(v: &View) -> Hint {
    let pk = v.monitor.power_peak;
    let both = match v.reading {
        Reading::Data(s) => summary(s).is_some_and(|s| s.both),
        _ => false,
    };
    Hint { id: 351, text: i18n::tip_conn_w(both, &opt(Some(pk).filter(|p| *p > 0.0), 0, "W")) }
}

/// Tooltips der Statuszeile in der Minimalansicht.
fn min_status_hint(x: f32, v: &View) -> Option<Hint> {
    if (STATUS_X0..=MIN_POWER_X1).contains(&x) {
        return Some(min_power_hint(v));
    }
    if !(MIN_CHIP_X0..=MIN_X1).contains(&x) {
        return None;
    }
    Some(min_chips_hint(v))
}

/// Tooltip des Sammelstatus: je Fehlerart Kurzname und Zustand, darunter
/// ggf. das Gedächtnis.
fn min_chips_hint(v: &View) -> Hint {
    let mut text = String::new();
    for f in min_faults(v) {
        if !text.is_empty() {
            text.push('\n');
        }
        text += &format!("{}: {}", t().chips[f as usize], fault_state(v, f));
        if let Some(m) = memo_text(v, f) {
            text += &format!("\n   {m}");
        }
    }
    Hint { id: 350, text }
}

/// Zeile mit dem Alarm-Gedächtnis (Uhrzeit, schlimmster Wert, Dauer),
/// solange der Alarm aktiv oder gehalten ist.
fn memo_text(v: &View, f: Fault) -> Option<String> {
    let st = v.monitor.fault(f);
    if !(st.active || st.latched) {
        return None;
    }
    let m = v.monitor.memo(f)?;
    let worst = match m.worst {
        Worst::None => None,
        Worst::Pin { conn, pin, amps } => {
            // Stecker nur nennen, wenn Stecker 2 im Spiel ist
            let c = (conn == 1 || v.monitor.used[1]).then_some(conn + 1);
            Some(i18n::memo_pin(c, pin + 1, &fixed(amps, 1)))
        }
        Worst::Imbalance { value, mode } => Some(i18n::memo_peak(&match mode {
            ImbalanceMode::Amps => format!("{} A", fixed(value, 2)),
            ImbalanceMode::Percent => format!("{} %", fixed(value, 0)),
        })),
        Worst::Trip(code) => Some(i18n::trip_reason(code)),
    };
    Some(i18n::memo_line(&m.at.hhmm(), worst.as_deref(), m.duration_s(st.active, v.now_ms), m.count))
}

/// Tooltip für eine Stelle der Oberfläche. `id` kennzeichnet den Bereich
/// (bleibt gleich, solange die Maus im selben Bereich ist), der Text kann
/// sich mit den Daten ändern.
pub struct Hint {
    pub id: u32,
    pub text: String,
}

/// Tooltip eines Statusfelds: Beschreibung, Zustand, ggf. Gedächtnis.
fn chip_hint(v: &View, fault: Fault) -> Hint {
    let what = fault_what(&v.config.limits, fault, v.source_name);
    let state = fault_state(v, fault);
    let text = match memo_text(v, fault) {
        Some(m) => format!("{what}\n{state}\n{m}"),
        None => format!("{what}\n{state}"),
    };
    Hint { id: 300 + fault as u32, text }
}

/// Tooltip der Verbindungsanzeige.
fn link_hint(v: &View) -> Hint {
    let st = v.monitor.fault(Fault::NoData);
    let text = if !v.config.alarm(Fault::NoData).enabled {
        format!("{}\n{}", i18n::link_about(v.source_name), t().st_disabled)
    } else if st.active {
        format!("{}\n{}", i18n::fault_nodata(v.source_name), t().st_active)
    } else if st.latched {
        format!("{}\n{}", i18n::link_ok(v.source_name), t().link_latched)
    } else {
        i18n::link_ok(v.source_name)
    };
    let text = match memo_text(v, Fault::NoData) {
        Some(m) => format!("{text}\n{m}"),
        None => text,
    };
    Hint { id: 300 + Fault::NoData as u32, text }
}

/// Tooltip der Verlaufskurve (auch ohne aktuelle Daten, der Verlauf bleibt).
fn chart_hint(v: &View) -> Hint {
    let h = &v.monitor.history;
    let now = opt(h.latest(), 0, "W");
    let peak = h.peak().map(|(i, w)| (opt(Some(w), 0, "W"), (HISTORY_LEN - 1 - i) as u64));
    let scale = fixed(history_scale(h.peak().map_or(0.0, |p| p.1)), 0);
    Hint { id: 240, text: i18n::tip_history(&now, peak.as_ref().map(|(w, s)| (w.as_str(), *s)), &scale) }
}

fn limit_hint(lim: &Limits) -> Hint {
    Hint { id: 1, text: i18n::tip_pin_limit(&short(lim.pin_limit_a)) }
}

fn warn_hint(lim: &Limits) -> Hint {
    Hint { id: 2, text: i18n::tip_pin_warn(&short(lim.pin_warn_a)) }
}

/// Tooltip der Mittelwert-Linie (`id` 3) bzw. ihrer Legende (`id` 4).
fn mean_hint(stats: &[ConnectorStats; 2], c: usize, both: bool, id: u32) -> Hint {
    Hint { id, text: i18n::tip_mean(both.then_some(c + 1), &fixed(stats[c].sum_a / PINS as f32, 2)) }
}

/// Tooltip eines Pins: aktueller Wert und Peak.
fn pin_hint(v: &View, stats: &[ConnectorStats; 2], c: usize, p: usize) -> Hint {
    let now = if stats[c].have[p] { format!("{} A", fixed(stats[c].pins[p], 2)) } else { t().no_data.into() };
    let text = i18n::tip_pin(c + 1, p + 1, &now, &fixed(v.monitor.peaks[c][p], 2));
    Hint { id: 100 + (c * PINS + p) as u32, text }
}

/// Tooltip einer Kennzahl; `both`: zwei Stecker angezeigt.
fn metric_hint(v: &View, m: Metric, both: bool) -> Option<Hint> {
    let lim = &v.config.limits;
    let text = match m {
        Metric::ConnW => {
            let pk = v.monitor.power_peak;
            i18n::tip_conn_w(both, &opt(Some(pk).filter(|p| *p > 0.0), 0, "W"))
        }
        Metric::Load => i18n::tip_load(&short(lim.connector_rated_w)),
        Metric::SumA => i18n::tip_sum(both),
        Metric::MaxPin => i18n::tip_max(both, &short(lim.pin_warn_a), &short(lim.pin_limit_a)),
        Metric::Imbalance => match lim.imbalance_mode {
            ImbalanceMode::Amps => i18n::tip_imbalance_amps(both, &short(lim.imbalance_a * 0.5), &short(lim.imbalance_a)),
            ImbalanceMode::Percent => {
                i18n::tip_imbalance_pct(both, &short(lim.imbalance_pct * 0.5), &short(lim.imbalance_pct), &short(lim.imbalance_min_load_a))
            }
        },
        Metric::GpuW => i18n::tip_gpu(v.source_name),
        Metric::PsuW => t().tip_psu_w.to_string(),
        Metric::Eff => t().tip_eff.to_string(),
        Metric::Temp => t().tip_temp.to_string(),
        Metric::Fan => t().tip_fan.to_string(),
        // keine Zellen im Kennzahlen-Panel
        Metric::Rails | Metric::History | Metric::MeanLine | Metric::WarnLine => return None,
    };
    Some(Hint { id: 200 + m as u32, text })
}

/// Tooltip einer Spannungsschiene (0 = 12 V, 1 = 5 V, 2 = 3,3 V).
fn rail_hint(i: usize) -> Hint {
    Hint { id: 220 + i as u32, text: i18n::tip_rail(&short(RAIL_VOLTS[i])) }
}

/// Liefert den Tooltip für einen Punkt in Basiskoordinaten.
pub fn hint_at(x: f32, y: f32, v: &View) -> Option<Hint> {
    if v.skin != Skin::Classic {
        return skins::hint_at(x, y, v);
    }
    let lim = &v.config.limits;

    // Statuszeile
    if (STATUS_Y0..=STATUS_Y1).contains(&y) {
        if v.minimal {
            return min_status_hint(x, v);
        }
        let (fault, _, _) = visible_chips(v).into_iter().find(|(_, _, r)| x >= r.left && x <= r.right)?;
        if fault == Fault::NoData {
            return None;
        }
        return Some(chip_hint(v, fault));
    }

    // Verbindungspunkt (nicht in der Minimalansicht)
    if !v.minimal && link_hit(x, y, v.config, v.monitor) {
        return Some(link_hint(v));
    }

    // Minimalansicht: rechts vom Balken-Panel gibt es nichts
    if v.minimal && x > MIN_W {
        return None;
    }
    // Verlaufskurve (auch ohne aktuelle Daten, der Verlauf bleibt)
    let layout = metric_layout(v.config);
    if layout.chart.is_some_and(|r| (r.left..r.right).contains(&x) && (r.top..r.bottom).contains(&y)) {
        return Some(chart_hint(v));
    }

    let Reading::Data(snap) = v.reading else { return None };
    let stats = [ConnectorStats::from_snapshot(snap, 0), ConnectorStats::from_snapshot(snap, 1)];
    let (vis, nvis) = visible_connectors(&stats);
    let vis = &vis[..nvis];
    let both = nvis == 2;

    // Balken-Panel
    if (BAR_X0 - 3.0..=BAR_X1 + 3.0).contains(&x) {
        let in_bars = (BAR_TOP..=BAR_BOTTOM).contains(&y);
        let in_title = (9.0..=25.0).contains(&y);
        let mean_shown = v.config.shows(Metric::MeanLine);
        // Legende „Ø …“ in der Titelzeile (nur Ein-Stecker-Ansicht)
        if !both && mean_shown && in_title && stats[vis[0]].active() && v.mean_legend.is_some_and(|(l, r)| (l..=r).contains(&x)) {
            return Some(mean_hint(&stats, vis[0], both, 4));
        }
        let on_label = !both && x >= 158.0 && in_title;
        if on_label || (in_bars && (y - amp_y(lim, lim.pin_limit_a)).abs() <= 2.5) {
            return Some(limit_hint(lim));
        }
        if v.config.shows(Metric::WarnLine) && in_bars && (y - amp_y(lim, lim.pin_warn_a)).abs() <= 2.5 {
            return Some(warn_hint(lim));
        }
        // Mittelwert-Linie der Steckergruppe unter der Maus (hinter den Grenzlinien)
        if mean_shown && in_bars && (BAR_X0..BAR_X1).contains(&x) {
            let (group_w, gap) = bar_groups(nvis);
            let g = (((x - BAR_X0) / (group_w + gap)) as usize).min(nvis - 1);
            let c = vis[g];
            if stats[c].active() && x - BAR_X0 - g as f32 * (group_w + gap) < group_w && (y - mean_y(lim, &stats[c])).abs() <= 2.5 {
                return Some(mean_hint(&stats, c, both, 3));
            }
        }
        if (26.0..=157.0).contains(&y) && (BAR_X0..BAR_X1).contains(&x) {
            let (group_w, gap) = bar_groups(nvis);
            let g = (((x - BAR_X0) / (group_w + gap)) as usize).min(nvis - 1);
            let lx = x - BAR_X0 - g as f32 * (group_w + gap);
            if lx < group_w {
                let p = ((lx / group_w * PINS as f32) as usize).min(PINS - 1);
                return Some(pin_hint(v, &stats, vis[g], p));
            }
        }
        return None;
    }

    // Kennzahlen
    let cell = layout.cells.into_iter().find(|(_, r)| (r.left..r.right).contains(&x) && (r.top..r.bottom).contains(&y));
    if let Some((m, _)) = cell {
        return metric_hint(v, m, both);
    }

    // Rails
    if v.config.shows(Metric::Rails) && (218.0..431.0).contains(&x) && (132.0..=157.0).contains(&y) {
        return Some(rail_hint((((x - 218.0) / 71.0) as usize).min(2)));
    }
    None
}

/// Tooltip des Tray-Symbols: Steckerleistung, höchster Pin, aktive Alarme
/// (Kurzname wie in der Statuszeile) und solche, die ausgelöst hatten und
/// noch gehalten sind. Sonst wäre ein gelbes Symbol nach dem Spielen nicht
/// von einer bloßen Warnstufe zu unterscheiden.
pub fn tray_tip(v: &View) -> String {
    let mut s = String::from("PinGuard\n");
    match v.reading {
        Reading::Data(snap) => match summary(snap) {
            Some(sm) => {
                let pin = if sm.both { format!("{}.{}", sm.max_conn + 1, sm.max_pin + 1) } else { format!("P{}", sm.max_pin + 1) };
                s += &i18n::tray_values(&opt(Some(sm.watts), 0, "W"), &opt(Some(sm.max_a), 1, "A"), &pin);
            }
            None => s += t().no_data,
        },
        Reading::NoPsu => s += t().no_psu,
        Reading::NoValues => s += t().no_values,
        Reading::Offline => s += &i18n::not_running(v.source_name),
        Reading::Stalled => s += &i18n::not_responding(v.source_name),
        Reading::NoDevice => s += t().no_device,
        Reading::NoAnswer => s += t().no_answer,
    }
    let active: Vec<&str> = FAULTS.iter().filter(|f| **f != Fault::NoData && v.monitor.fault(**f).active).map(|f| t().chips[*f as usize]).collect();
    if !active.is_empty() {
        s += "\n";
        s += &active.join(" · ");
    }
    let was: Vec<&str> = FAULTS
        .iter()
        .filter(|f| v.config.alarm(**f).enabled && matches!(v.monitor.fault(**f), FaultState { active: false, latched: true }))
        .map(|f| t().chips[*f as usize])
        .collect();
    if !was.is_empty() {
        s += "\n";
        s += &i18n::tray_was(&was.join(" · "));
    }
    s
}

/// Nennspannungen der Schienen (Beschriftung und Tooltip).
const RAIL_VOLTS: [f32; 3] = [12.0, 5.0, 3.3];

/// Messwert mit Einheit im Zahlenformat der Sprache, "–" wenn er fehlt.
fn opt(v: Option<f32>, decimals: usize, unit: &str) -> String {
    match v {
        Some(v) => format!("{} {}", fixed(v, decimals), unit),
        None => "–".into(),
    }
}

/// Zweizeiliger Hinweis, wenn keine Messwerte vorliegen.
fn nodata_text(v: &View) -> Option<(String, &'static str)> {
    match v.reading {
        Reading::Data(_) => None,
        Reading::Offline => Some((i18n::not_running(v.source_name), t().waiting)),
        Reading::Stalled => Some((i18n::not_responding(v.source_name), t().frozen)),
        Reading::NoPsu => Some((t().no_psu.to_string(), t().enable_plugin)),
        Reading::NoValues => Some((t().no_values.to_string(), t().check_psu)),
        Reading::NoDevice => Some((t().no_device.to_string(), t().check_usb)),
        Reading::NoAnswer => Some((t().no_answer.to_string(), t().check_psu)),
    }
}

/// Summen über die angezeigten Stecker.
#[derive(Clone, Copy)]
struct Sel {
    watts: f32,
    sum_a: f32,
    /// Höchster Pin-Strom, sein Stecker und sein Pin
    max_a: f32,
    max_conn: usize,
    max_pin: usize,
    /// Schieflast in der gewählten Messart und ihre Stufe
    imb: Option<f32>,
    imb_lvl: u8,
}

/// Summen über die angezeigten Stecker `vis`; `None`, wenn keiner einen
/// Pinwert liefert.
fn selection(lim: &Limits, stats: Option<&[ConnectorStats; 2]>, vis: &[usize]) -> Option<Sel> {
    let s = stats?;
    if !vis.iter().any(|&c| s[c].present) {
        return None;
    }
    let mut out = Sel { watts: 0.0, sum_a: 0.0, max_a: 0.0, max_conn: 0, max_pin: 0, imb: None, imb_lvl: 0 };
    for &c in vis {
        out.watts += s[c].watts;
        out.sum_a += s[c].sum_a;
        if s[c].max_a >= out.max_a {
            out.max_a = s[c].max_a;
            out.max_conn = c;
            out.max_pin = s[c].max_pin;
        }
        // Schieflast nur von Steckern mit allen sechs Pin-Werten
        if s[c].complete {
            let v = lim.imbalance_value(&s[c]);
            out.imb = Some(out.imb.map_or(v, |i| i.max(v)));
        }
        out.imb_lvl = out.imb_lvl.max(lim.imbalance_level(&s[c]));
    }
    Some(out)
}

/// Beschriftung, Wert und Stufe (0 unauffällig, 1 gelb, 2 rot) einer
/// Kennzahl; `None` für Anzeigen ohne Zelle. `nvis`: Anzahl angezeigter Stecker.
fn metric_text(m: Metric, cfg: &Config, snap: Option<&PsuSnapshot>, sel: Option<Sel>, nvis: usize) -> Option<(&'static str, String, u8)> {
    let lim = &cfg.limits;
    let g = |i: usize| snap.and_then(|s| s.get(i));
    let tx = t();
    Some(match m {
        Metric::ConnW => (tx.lbl_power, opt(sel.map(|s| s.watts), 0, "W"), 0),
        Metric::Load => {
            let load = sel.map(|s| s.watts / (lim.connector_rated_w * nvis as f32) * 100.0);
            let lvl = match load {
                Some(l) if l >= 100.0 => 2,
                Some(l) if l >= 85.0 => 1,
                _ => 0,
            };
            (tx.lbl_load, opt(load, 0, "%"), lvl)
        }
        Metric::SumA => (tx.lbl_sum, opt(sel.map(|s| s.sum_a), 1, "A"), 0),
        Metric::MaxPin => match sel {
            Some(s) => {
                let pin = if nvis == 2 { format!("{}.{}", s.max_conn + 1, s.max_pin + 1) } else { format!("P{}", s.max_pin + 1) };
                (tx.lbl_max, format!("{} A {}", fixed(s.max_a, 1), pin), lim.pin_level(s.max_a))
            }
            None => (tx.lbl_max, "–".into(), 0),
        },
        // Schieflast in der gewählten Messart; Stufe wie die
        // Alarmbewertung (bei Prozent erst ab Mindestlast).
        Metric::Imbalance => {
            let lvl = sel.map_or(0, |s| s.imb_lvl);
            match lim.imbalance_mode {
                ImbalanceMode::Amps => (tx.lbl_delta, opt(sel.and_then(|s| s.imb), 2, "A"), lvl),
                ImbalanceMode::Percent => (tx.lbl_dev, opt(sel.and_then(|s| s.imb), 0, "%"), lvl),
            }
        }
        Metric::GpuW => (tx.lbl_gpu, opt(g(idx::GPU_W), 0, "W"), 0),
        Metric::PsuW => (tx.lbl_power, opt(g(idx::PSU_W), 0, "W"), 0),
        Metric::Eff => (tx.lbl_eff, opt(g(idx::EFF), 1, "%"), 0),
        Metric::Temp => (tx.lbl_temp, opt(g(idx::TEMP), 0, "°C"), 0),
        Metric::Fan => (tx.lbl_fan, opt(g(idx::FAN), 0, "rpm"), 0),
        Metric::Rails | Metric::History | Metric::MeanLine | Metric::WarnLine => return None,
    })
}

#[derive(Clone, Copy)]
enum Align {
    Left,
    Center,
    Right,
}

/// Schriften; Größe in DIPs im Basisraster und Gewicht in `FONT_SPECS`.
#[derive(Clone, Copy)]
enum F {
    Label,
    Value,
    Small,
    Title,
    Chip,
    Msg,
    /// Pinwerte in der Zwei-Stecker-Ansicht
    Tiny,
}
const FONT_SPECS: [(f32, i32); 7] = [(10.0, 400), (14.0, 600), (10.5, 600), (11.0, 600), (9.5, 700), (13.0, 600), (8.5, 600)];

pub struct Renderer {
    gdip_token: usize,
    dpi: f32,
    /// Skalierung Basis → DIP und Versatz in DIPs (für Hit-Tests).
    pub scale: f32,
    pub offset: (f32, f32),
    // Schriften für die aktuelle Pixelskalierung
    fonts: Vec<HFONT>,
    font_px: f32,
    /// x-Bereich der Mittelwert-Legende beim letzten Zeichnen (für `View`)
    pub mean_legend: Option<(f32, f32)>,
    /// Fensterknöpfe; setzt `main.rs` aus der Mausposition.
    pub chrome: Chrome,
    /// Minimalansicht (schmaleres Basisraster); setzt `main.rs`.
    pub minimal: bool,
    /// Gewählter Skin; setzt `main.rs`.
    pub skin: Skin,
    /// Die Schriften in `fonts` gehören zu den Skins (`skins::FONTS`).
    fonts_skinned: bool,
}

/// Was gezeichnet werden soll.
pub struct View<'a> {
    pub reading: &'a Reading,
    pub monitor: &'a Monitor,
    pub config: &'a Config,
    pub source_name: &'a str,
    /// Monotone Zeit in ms (Dauer aktiver Alarme im Tooltip)
    pub now_ms: u64,
    /// x-Bereich der Mittelwert-Legende beim letzten Zeichnen
    /// (`Renderer::mean_legend`; ihre Breite hängt von der Schrift ab)
    pub mean_legend: Option<(f32, f32)>,
    /// Minimalansicht (`Renderer::minimal`)
    pub minimal: bool,
    /// Skin (`Renderer::skin`)
    pub skin: Skin,
}

impl Renderer {
    pub fn new() -> Option<Self> {
        let mut token = 0usize;
        let input = GdiplusStartupInput { GdiplusVersion: 1, ..Default::default() };
        let st = unsafe { GdiplusStartup(&mut token, &input, std::ptr::null_mut()) };
        if st.0 != 0 {
            return None;
        }
        Some(Renderer {
            gdip_token: token,
            dpi: 96.0,
            scale: 1.0,
            offset: (0.0, 0.0),
            fonts: Vec::new(),
            font_px: 0.0,
            mean_legend: None,
            chrome: Chrome::default(),
            minimal: false,
            skin: Skin::Classic,
            fonts_skinned: false,
        })
    }

    pub fn set_dpi(&mut self, dpi: u32) {
        self.dpi = dpi.max(48) as f32;
    }

    /// Gibt die Schriften frei (z. B. wenn minimiert).
    pub fn discard(&mut self) {
        unsafe {
            for f in self.fonts.drain(..) {
                let _ = DeleteObject(f);
            }
        }
        self.font_px = 0.0;
    }

    /// Berechnet Skalierung/Versatz für eine Clientgröße in Pixeln.
    pub fn update_layout(&mut self, w: u32, h: u32) {
        let k = self.dpi / 96.0;
        let (wd, hd) = (w as f32 / k, h as f32 / k);
        let (bw, bh) = base_size(self.skin, self.minimal);
        self.scale = (wd / bw).min(hd / bh).max(0.1);
        self.offset = ((wd - bw * self.scale) / 2.0, (hd - bh * self.scale) / 2.0);
    }

    /// Wandelt Clientpixel in Basiskoordinaten.
    pub fn to_base(&self, x: i32, y: i32) -> (f32, f32) {
        let k = self.dpi / 96.0;
        ((x as f32 / k - self.offset.0) / self.scale, (y as f32 / k - self.offset.1) / self.scale)
    }

    /// Schriften für die Pixelskalierung `px`; die Skins haben ihren eigenen
    /// Satz (Bahnschrift, mit Windows ausgeliefert). Es existiert immer nur
    /// der Satz des aktiven Skins.
    unsafe fn ensure_fonts(&mut self, px: f32, skinned: bool) {
        if (self.font_px - px).abs() < 1e-3 && !self.fonts.is_empty() && self.fonts_skinned == skinned {
            return;
        }
        for f in self.fonts.drain(..) {
            let _ = DeleteObject(f);
        }
        let height = |size: f32| -((size * px).round() as i32).max(1);
        // DEFAULT_CHARSET = 1, CLEARTYPE_QUALITY = 5
        if skinned {
            for (size, weight, italic, narrow) in skins::FONTS {
                let face = if narrow { w!("Bahnschrift Condensed") } else { w!("Bahnschrift") };
                self.fonts.push(CreateFontW(height(size), 0, 0, 0, weight, italic as u32, 0, 0, 1, 0, 0, 5, 0, face));
            }
        } else {
            for (size, weight) in FONT_SPECS {
                self.fonts.push(CreateFontW(height(size), 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 5, 0, w!("Segoe UI")));
            }
        }
        self.font_px = px;
        self.fonts_skinned = skinned;
    }

    /// Zeichnet in den Backbuffer und kopiert ihn ins Fenster.
    pub fn render(&mut self, wnd_dc: HDC, w: u32, h: u32, v: &View) {
        if w == 0 || h == 0 {
            return;
        }
        self.update_layout(w, h);
        let k = self.dpi / 96.0;
        let px = self.scale * k;
        let skinned = v.skin != Skin::Classic;
        let (panel, accent) = if skinned { (skins::BG2, skins::ACCENT2) } else { (PANEL, ACCENT) };
        unsafe {
            self.ensure_fonts(px, skinned);
            let Some(buf) = Backbuffer::new(wnd_dc, w as i32, h as i32) else { return };
            let dc = buf.dc;
            let mut g: *mut GpGraphics = std::ptr::null_mut();
            if GdipCreateFromHDC(dc, &mut g).0 != 0 {
                return;
            }
            let mut brush: *mut GpSolidFill = std::ptr::null_mut();
            let mut path: *mut GpPath = std::ptr::null_mut();
            GdipCreateSolidFill(argb(if skinned { skins::BG2 } else { BG }, 1.0), &mut brush);
            GdipCreatePath(FillModeAlternate, &mut path);
            GdipFillRectangle(g, brush as *mut GpBrush, 0.0, 0.0, w as f32, h as f32);
            GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
            GdipSetPixelOffsetMode(g, PixelOffsetModeHalf);
            GdipScaleWorldTransform(g, px, px, MatrixOrderAppend);
            GdipTranslateWorldTransform(g, self.offset.0 * k, self.offset.1 * k, MatrixOrderAppend);

            // Stift für die Verlaufskurve (Breite in Basiseinheiten)
            let mut pen: *mut GpPen = std::ptr::null_mut();
            GdipCreatePen1(argb(accent, 1.0), 1.1, UnitWorld, &mut pen);

            let tiny = if skinned { skins::SF::Narrow as usize } else { F::Tiny as usize };
            let p = Painter { g, dc, brush, path, pen, px, ox: self.offset.0 * k, oy: self.offset.1 * k, fonts: &self.fonts, panel, accent, tiny, pending: Default::default() };
            self.mean_legend = if skinned {
                skins::draw(&p, v);
                None
            } else {
                p.draw(v)
            };
            p.draw_buttons(self.chrome, v.skin, self.minimal);
            GdipFlush(g, FlushIntentionSync);

            GdipDeletePen(pen);
            GdipDeletePath(path);
            GdipDeleteBrush(brush as *mut GpBrush);
            GdipDeleteGraphics(g);
            let _ = BitBlt(wnd_dc, 0, 0, w as i32, h as i32, dc, 0, 0, SRCCOPY);
        }
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        self.discard();
        unsafe { GdiplusShutdown(self.gdip_token) };
    }
}

/// Backbuffer für genau ein Bild; `Drop` gibt ihn wieder frei.
///
/// Eine DIB-Section, weil GDI+ geglättete Formen darin 3- bis 5-mal schneller
/// zeichnet als in einer geräteabhängigen Bitmap (ganzes Bild etwa ein Drittel
/// der Zeit, pixelgleich). Sie belegt w*h*4 Byte im Prozess, deshalb lebt sie
/// nur während des Zeichnens; das Anlegen kostet je Bild etwa 0,3 ms.
pub(crate) struct Backbuffer {
    pub(crate) dc: HDC,
    bmp: HBITMAP,
    old_bmp: HGDIOBJ,
}

impl Backbuffer {
    pub(crate) unsafe fn new(wnd_dc: HDC, w: i32, h: i32) -> Option<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // oberste Zeile zuerst
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let bmp = CreateDIBSection(wnd_dc, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        let dc = CreateCompatibleDC(wnd_dc);
        if dc.is_invalid() {
            let _ = DeleteObject(bmp);
            return None;
        }
        let old_bmp = SelectObject(dc, bmp);
        SetBkMode(dc, TRANSPARENT);
        Some(Backbuffer { dc, bmp, old_bmp })
    }
}

impl Drop for Backbuffer {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old_bmp);
            let _ = DeleteObject(self.bmp);
            let _ = DeleteDC(self.dc);
        }
    }
}

/// Zustand eines einzelnen Zeichenvorgangs.
struct Painter<'a> {
    g: *mut GpGraphics,
    dc: HDC,
    brush: *mut GpSolidFill,
    path: *mut GpPath,
    pen: *mut GpPen,
    px: f32,
    ox: f32,
    oy: f32,
    fonts: &'a [HFONT],
    /// Hintergrund hinter Text und Beschriftungen (Vormischen von Alpha,
    /// Unterlage von Legenden und Fensterknöpfen)
    panel: u32,
    /// Farbe von Verlaufskurve und Mittelwert-Linie
    accent: u32,
    /// Index der kleinsten Schrift (Beschriftung der Verlaufskurve)
    tiny: usize,
    /// Seit dem letzten Flush wurde mit GDI+ gezeichnet.
    pending: std::cell::Cell<bool>,
}

impl Painter<'_> {
    fn fill(&self, r: R, c: u32, a: f32) {
        unsafe {
            self.pending.set(true);
            GdipSetSolidFillColor(self.brush, argb(c, a));
            GdipFillRectangle(self.g, self.brush as *mut GpBrush, r.left, r.top, r.right - r.left, r.bottom - r.top);
        }
    }

    fn fill_round(&self, r: R, rad: f32, c: u32, a: f32) {
        let d = (rad * 2.0).min(r.right - r.left).min(r.bottom - r.top);
        if d <= 0.01 {
            return self.fill(r, c, a);
        }
        unsafe {
            let p = self.path;
            GdipResetPath(p);
            GdipAddPathArc(p, r.left, r.top, d, d, 180.0, 90.0);
            GdipAddPathArc(p, r.right - d, r.top, d, d, 270.0, 90.0);
            GdipAddPathArc(p, r.right - d, r.bottom - d, d, d, 0.0, 90.0);
            GdipAddPathArc(p, r.left, r.bottom - d, d, d, 90.0, 90.0);
            GdipClosePathFigure(p);
            self.pending.set(true);
            GdipSetSolidFillColor(self.brush, argb(c, a));
            GdipFillPath(self.g, self.brush as *mut GpBrush, p);
        }
    }

    fn text(&self, s: &str, f: F, r: R, al: Align, c: u32, a: f32) {
        self.text_i(s, f as usize, r, al, colorref(c, a, self.panel));
    }

    /// Text in der Schrift mit Index `font` (je Skin eigener Satz).
    fn text_i(&self, s: &str, font: usize, r: R, al: Align, color: COLORREF) {
        let mut s: Vec<u16> = s.encode_utf16().collect();
        let mut rc = RECT {
            left: (self.ox + r.left * self.px).round() as i32,
            top: (self.oy + r.top * self.px).round() as i32,
            right: (self.ox + r.right * self.px).round() as i32,
            bottom: (self.oy + r.bottom * self.px).round() as i32,
        };
        let flags = DT_SINGLELINE
            | DT_VCENTER
            | DT_NOPREFIX
            | DT_NOCLIP
            | match al {
                Align::Left => DT_LEFT,
                Align::Center => DT_CENTER,
                Align::Right => DT_RIGHT,
            };
        unsafe {
            // GDI+ muss fertig gezeichnet haben, bevor GDI-Text darüber kommt.
            if self.pending.replace(false) {
                GdipFlush(self.g, FlushIntentionSync);
            }
            SelectObject(self.dc, self.fonts[font]);
            SetTextColor(self.dc, color);
            DrawTextW(self.dc, &mut s, &mut rc, flags);
        }
    }

    /// Textbreite in Basiskoordinaten.
    fn text_width(&self, s: &str, f: F) -> f32 {
        self.text_width_i(s, f as usize)
    }

    fn text_width_i(&self, s: &str, font: usize) -> f32 {
        let s: Vec<u16> = s.encode_utf16().collect();
        let mut sz = SIZE::default();
        unsafe {
            SelectObject(self.dc, self.fonts[font]);
            let _ = GetTextExtentPoint32W(self.dc, &s, &mut sz);
        }
        sz.cx as f32 / self.px
    }

    /// Zeichnet alles; liefert den Bereich der Mittelwert-Legende (für Tooltips).
    fn draw(&self, v: &View) -> Option<(f32, f32)> {
        let snap = match v.reading {
            Reading::Data(s) => Some(s),
            _ => None,
        };
        let stats = snap.map(|s| [ConnectorStats::from_snapshot(s, 0), ConnectorStats::from_snapshot(s, 1)]);
        let (vis, nvis) = stats.as_ref().map(visible_connectors).unwrap_or(([0, 0], 1));

        // Panels
        self.fill_round(rect(6.0, 6.0, 206.0, 160.0), 6.0, PANEL, 1.0);
        if !v.minimal {
            self.fill_round(rect(212.0, 6.0, 434.0, 160.0), 6.0, PANEL, 1.0);
        }

        let legend = self.draw_bars(v, stats.as_ref(), &vis[..nvis]);
        if v.minimal {
            self.draw_min_status(v, snap);
        } else {
            self.draw_metrics(v.config, &v.monitor.history, snap, stats.as_ref(), &vis[..nvis]);
            self.draw_link(v);
            self.draw_status(v);
        }

        // Hinweis bei fehlenden Daten über dem Balken-Panel
        if let Some((l1, l2)) = nodata_text(v) {
            self.fill_round(rect(14.0, 58.0, 198.0, 108.0), 5.0, BG, 0.88);
            self.text(&l1, F::Msg, rect(14.0, 62.0, 198.0, 82.0), Align::Center, AMBER, 1.0);
            self.text(l2, F::Label, rect(14.0, 84.0, 198.0, 102.0), Align::Center, DIM, 1.0);
        }
        legend
    }

    /// Zeichnet das Balken-Panel; liefert den x-Bereich der Mittelwert-Legende,
    /// falls sie gezeichnet wurde.
    fn draw_bars(&self, v: &View, stats: Option<&[ConnectorStats; 2]>, vis: &[usize]) -> Option<(f32, f32)> {
        let (top, bottom) = (BAR_TOP, BAR_BOTTOM);
        let lim = &v.config.limits;
        let y_of = |a: f32| amp_y(lim, a);
        let (x0, x1) = (BAR_X0, BAR_X1);
        let compact = vis.len() == 2;
        let (group_w, gap) = bar_groups(vis.len());

        if compact {
            // Wie in MSI Center (GPU Safeguard+): je Stecker eine Klammer über
            // seinen sechs Pins, beschriftet mit der Steckernummer.
            for (g, &c) in vis.iter().enumerate() {
                let (l, r) = (x0 + g as f32 * (group_w + gap) + 1.0, x0 + g as f32 * (group_w + gap) + group_w - 1.0);
                let mid = (l + r) / 2.0;
                let label = format!("{} {}", t().connector, c + 1);
                // Lücke in der Klammer: mindestens wie bisher, bei längerem
                // Text (englisch) so breit wie nötig.
                let half = (self.text_width(&label, F::Title) / 2.0 + 3.0).clamp(27.0, (r - l) / 2.0 - 4.0);
                let yl = 17.0;
                self.fill(rect(l, yl - 0.5, mid - half, yl + 0.5), FAINT, 1.0);
                self.fill(rect(mid + half, yl - 0.5, r, yl + 0.5), FAINT, 1.0);
                self.fill(rect(l, yl - 0.5, l + 1.0, 26.0), FAINT, 1.0);
                self.fill(rect(r - 1.0, yl - 0.5, r, 26.0), FAINT, 1.0);
                self.text(&label, F::Title, rect(mid - half, 9.0, mid + half, 25.0), Align::Center, DIM, 1.0);
            }
        } else {
            let title = title_text(vis[0]);
            self.text(&title, F::Title, rect(14.0, 9.0, 200.0, 25.0), Align::Left, DIM, 1.0);
        }

        for (g, &c) in vis.iter().enumerate() {
            let gx = x0 + g as f32 * (group_w + gap);
            let step = group_w / PINS as f32;
            let bw = step * 0.64;
            let st = stats.map(|s| s[c]);
            for p in 0..PINS {
                let bx = gx + p as f32 * step + (step - bw) / 2.0;
                self.fill_round(rect(bx, top, bx + bw, bottom), 2.0, TRACK, 1.0);
                // Ein Pin ohne Wert (Quelle in Afterburner abgeschaltet)
                // bekommt keinen Balken, nicht 0 A.
                let val = st.filter(|s| s.have[p]).map(|s| s.pins[p]);
                if let Some(a) = val {
                    let col = st.map_or(GREEN, |s| pin_color(lim, &s, p));
                    let y = y_of(a);
                    if bottom - y > 0.5 {
                        self.fill_round(rect(bx, y, bx + bw, bottom), 2.0, col, 1.0);
                    }
                    let txt = fixed(a, if compact { 1 } else { 2 });
                    let f = if compact { F::Tiny } else { F::Small };
                    self.text(&txt, f, rect(bx - 8.0, 126.0, bx + bw + 8.0, 141.0), Align::Center, col, 1.0);
                } else {
                    self.text("–", F::Small, rect(bx - 8.0, 126.0, bx + bw + 8.0, 141.0), Align::Center, FAINT, 1.0);
                }
                // Peak seit Start / Reset: dünne helle Linie, damit er sich vom
                // Balken abhebt; im gelben/roten Bereich in Ampelfarbe.
                let pk = v.monitor.peaks[c][p];
                if pk > 0.05 {
                    let y = y_of(pk);
                    let (pc, pa) = match lim.pin_level(pk) {
                        0 => (TEXT, 0.8),
                        _ => (level_color(lim, pk), 1.0),
                    };
                    self.fill(rect(bx - 1.0, y - 0.6, bx + bw + 1.0, y + 0.6), pc, pa);
                }
                self.text(&format!("{}", p + 1), F::Label, rect(bx - 6.0, 141.0, bx + bw + 6.0, 155.0), Align::Center, PIN_NO, 1.0);
            }
        }
        // Mittelwert-Linie je Steckergruppe: gestrichelt in ACCENT auf
        // dunkler Unterlage, damit sie sich über Balken, Peaks und den
        // Grenzlinien abhebt. Nur bei Strom.
        let show_mean = v.config.shows(Metric::MeanLine);
        let mut mean_single = None;
        if show_mean {
            for (g, &c) in vis.iter().enumerate() {
                let Some(st) = stats.map(|s| s[c]).filter(|s| s.active()) else { continue };
                let (l, r) = (x0 + g as f32 * (group_w + gap) - 1.0, x0 + g as f32 * (group_w + gap) + group_w + 1.0);
                let y = mean_y(lim, &st);
                self.fill(rect(l, y - 1.3, r, y + 1.3), BG, 0.75);
                self.dashes(l, r, y, 0.55);
                mean_single = Some(st.sum_a / PINS as f32);
            }
        }

        // Rot-Grenze (Überstrom) und Gelb-Markierung (ausblendbar)
        let yl = y_of(lim.pin_limit_a);
        self.fill(rect(x0 - 3.0, yl - 0.6, x1 + 3.0, yl + 0.6), RED, 0.9);
        if v.config.shows(Metric::WarnLine) {
            let yw = y_of(lim.pin_warn_a);
            self.fill(rect(x0 - 3.0, yw - 0.4, x1 + 3.0, yw + 0.4), YELLOW, 0.55);
        }
        let lbl = format!("{} A", fixed(lim.pin_limit_a, 1));
        let lw = self.text_width(&lbl, F::Label);
        if compact {
            // Die Titelzeile gehört den Klammern: Beschriftung bleibt an der
            // Linie, aber hinterlegt, damit Peaks sie nicht durchstreichen.
            let ly = yl.max(top + 12.0);
            self.fill_round(rect(x1 - lw - 3.0, ly - 13.0, x1 + 3.0, ly - 1.5), 2.0, PANEL, 0.9);
            self.text(&lbl, F::Label, rect(140.0, ly - 13.0, x1, ly - 1.0), Align::Right, RED, 1.0);
            None
        } else {
            // Als Legende in die Titelzeile, frei von Balken und Peaks.
            let red_l = x1 - lw - 11.0;
            self.fill(rect(red_l, 16.4, x1 - lw - 3.0, 17.6), RED, 0.9);
            self.text(&lbl, F::Label, rect(140.0, 9.0, x1 + 3.0, 25.0), Align::Right, RED, 1.0);
            // Mittelwert-Legende links daneben, falls sie neben den Titel passt
            let mean = mean_single?;
            let txt = i18n::mean_legend(&fixed(mean, 1));
            let right = (red_l - 5.0).min(157.0);
            let left = right - self.text_width(&txt, F::Label) - MEAN_LEG_SAMPLE;
            let title_r = 14.0 + self.text_width(&title_text(vis[0]), F::Title);
            if left < title_r + 3.0 {
                return None;
            }
            self.dashes(left, left + 7.0, 17.0, 0.55);
            self.text(&txt, F::Label, rect(left + MEAN_LEG_SAMPLE, 9.0, right + 1.0, 25.0), Align::Left, ACCENT, 1.0);
            Some((left - 1.0, right + 1.0))
        }
    }

    /// Gestrichelte Linie aus kurzen Rechtecken (3 lang, 2 Lücke).
    fn dashes(&self, l: f32, r: f32, y: f32, half: f32) {
        let mut x = l;
        while x < r {
            self.fill(rect(x, y - half, (x + 3.0).min(r), y + half), self.accent, 1.0);
            x += 5.0;
        }
    }

    fn cell(&self, r: R, label: &str, value: &str, vcol: u32) {
        let x = r.left;
        if x > METRIC_X0 + 1.0 {
            self.fill(rect(x, r.top + 3.0, x + 0.7, r.bottom - 3.0), FAINT, 0.6);
        }
        self.text(label, F::Label, rect(x + 9.0, r.top, x + 60.0, r.bottom), Align::Left, DIM, 1.0);
        self.text(value, F::Value, rect(x + 30.0, r.top, x + 104.0, r.bottom), Align::Right, vcol, 1.0);
    }

    fn draw_metrics(&self, cfg: &Config, history: &PowerHistory, snap: Option<&PsuSnapshot>, stats: Option<&[ConnectorStats; 2]>, vis: &[usize]) {
        let g = |i: usize| snap.and_then(|s| s.get(i));
        let sel = selection(&cfg.limits, stats, vis);
        let layout = metric_layout(cfg);
        for (name, r) in &layout.heads {
            let r = rect(r.left + 9.0, r.top + 1.0, r.right - 8.0, r.bottom);
            self.text(name, F::Tiny, r, Align::Left, PIN_NO, 1.0);
            let lx = r.left + self.text_width(name, F::Tiny) + 6.0;
            let ly = (r.top + r.bottom) / 2.0 + 0.5;
            self.fill(rect(lx, ly - 0.35, r.right, ly + 0.35), FAINT, 0.6);
        }
        for (m, r) in &layout.cells {
            let Some((label, value, level)) = metric_text(*m, cfg, snap, sel, vis.len()) else { continue };
            // Die Steckerleistung ist die Leitgröße und immer in ACCENT.
            let col = if *m == Metric::ConnW { ACCENT } else { value_color(level) };
            self.cell(*r, label, &value, col);
        }
        if let Some(r) = layout.chart {
            self.draw_history(r, history);
        }

        // Rails
        if !cfg.shows(Metric::Rails) {
            return;
        }
        self.fill(rect(220.0, 131.0, 426.0, 131.7), FAINT, 0.6);
        let rails = [(idx::V12, idx::A12), (idx::V5, idx::A5), (idx::V33, idx::A33)];
        for (i, (vi, ai)) in rails.iter().enumerate() {
            let x = 218.0 + i as f32 * 71.0;
            let name = format!("{} V", short(RAIL_VOLTS[i]));
            self.text(&name, F::Label, rect(x, 132.0, x + 70.0, 144.0), Align::Center, DIM, 1.0);
            let txt = match (g(*vi), g(*ai)) {
                (None, None) => "–".to_string(),
                (v, a) => format!("{} · {}", opt(v, 2, "V"), opt(a, 1, "A")),
            };
            self.text(&txt, F::Label, rect(x - 2.0, 144.0, x + 72.0, 157.0), Align::Center, TEXT, 0.9);
        }
    }

    /// Verlaufskurve der Steckerleistung: Linie mit schwach gefüllter
    /// Fläche, Hilfslinien oben/unten, Skala rechts, Peak als Punkt.
    fn draw_history(&self, area: R, h: &PowerHistory) {
        let r = chart_plot(area);
        let peak = h.peak();
        let scale = history_scale(peak.map_or(0.0, |p| p.1));
        self.fill(rect(r.left, r.top - 0.3, r.right, r.top + 0.3), FAINT, 0.5);
        self.fill(rect(r.left, r.bottom - 0.35, r.right, r.bottom + 0.35), FAINT, 0.9);
        let label = |y: f32, s: &str| self.text_i(s, self.tiny, rect(r.right + 2.0, y - 6.0, area.right - 8.0, y + 6.0), Align::Right, colorref(PIN_NO, 1.0, self.panel));
        label(r.top, &format!("{} W", fixed(scale, 0)));
        label(r.bottom, "0 W");

        let step = (r.right - r.left) / (HISTORY_LEN - 1) as f32;
        let pos = |i: usize, w: f32| PointF { X: r.left + i as f32 * step, Y: r.bottom - (w / scale).clamp(0.0, 1.0) * (r.bottom - r.top) };
        // Zusammenhängende Abschnitte einzeln zeichnen: Lücken bleiben leer.
        // Puffer auf dem Stack: Punkte plus zwei Basispunkte für die Fläche.
        let mut pts = [PointF::default(); HISTORY_LEN + 2];
        let mut n = 0;
        for (i, v) in h.iter().enumerate() {
            match v {
                Some(w) => {
                    pts[n] = pos(i, w);
                    n += 1;
                }
                None => {
                    self.history_run(&mut pts, n, r.bottom);
                    n = 0;
                }
            }
        }
        self.history_run(&mut pts, n, r.bottom);

        if let Some((i, w)) = peak {
            let p = pos(i, w);
            self.fill_round(rect(p.X - 1.8, p.Y - 1.8, p.X + 1.8, p.Y + 1.8), 1.8, self.accent, 1.0);
            // Beschriftung neben dem Punkt, zur Mitte hin, hinterlegt
            let txt = i18n::chart_peak(&fixed(w, 0));
            let tw = self.text_width_i(&txt, self.tiny);
            let (l, rr) = if p.X > (r.left + r.right) / 2.0 { (p.X - 5.0 - tw, p.X - 5.0) } else { (p.X + 5.0, p.X + 5.0 + tw) };
            let cy = p.Y.clamp(r.top + 4.0, r.bottom - 6.0);
            self.fill_round(rect(l - 2.0, cy - 5.0, rr + 2.0, cy + 5.0), 2.0, self.panel, 0.85);
            self.text_i(&txt, self.tiny, rect(l, cy - 6.0, rr + 1.0, cy + 5.0), Align::Left, colorref(TEXT, 0.9, self.panel));
        }
    }

    /// Ein zusammenhängender Abschnitt der Kurve (`n` Punkte in `pts`).
    fn history_run(&self, pts: &mut [PointF], n: usize, base: f32) {
        match n {
            0 => {}
            1 => {
                let p = pts[0];
                self.fill_round(rect(p.X - 0.8, p.Y - 0.8, p.X + 0.8, p.Y + 0.8), 0.8, self.accent, 1.0);
            }
            _ => unsafe {
                pts[n] = PointF { X: pts[n - 1].X, Y: base };
                pts[n + 1] = PointF { X: pts[0].X, Y: base };
                self.pending.set(true);
                GdipSetSolidFillColor(self.brush, argb(self.accent, 0.13));
                GdipFillPolygon(self.g, self.brush as *mut GpBrush, pts.as_ptr(), (n + 2) as i32, FillModeAlternate);
                GdipDrawLines(self.g, self.pen, pts.as_ptr(), n as i32);
            },
        }
    }

    /// Minimieren und Schließen oben rechts im Kennzahlen-Panel; über der
    /// Überschriftenlinie, die dafür freigestellt wird.
    fn draw_buttons(&self, chrome: Chrome, skin: Skin, minimal: bool) {
        if !chrome.shown {
            return;
        }
        let (first, last) = (button_rect(WinButton::View, skin, minimal), button_rect(WinButton::Close, skin, minimal));
        self.fill(rect(first.left - 5.0, first.top - 2.0, last.right + 3.0, last.bottom + 2.0), self.panel, 1.0);
        // Die Skins verstellen den Stift (Farbe und Breite).
        unsafe {
            GdipSetPenWidth(self.pen, 1.1);
        }
        for b in WIN_BUTTONS {
            let r = button_rect(b, skin, minimal);
            let hot = chrome.hot == Some(b);
            let bg = match (hot, b) {
                (false, _) => TRACK,
                (true, WinButton::Close) => RED,
                (true, _) => 0x343944,
            };
            self.fill_round(r, 3.0, bg, 1.0);
            let (cx, cy) = ((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0);
            let col = if hot { 0xFFFFFF } else { TEXT };
            match b {
                // Umriss der Zielansicht: schmal (nur Balken) bzw. breit mit
                // Trennlinie (Balken und Kennzahlen)
                WinButton::View => unsafe {
                    self.pending.set(true);
                    GdipSetPenColor(self.pen, argb(col, 1.0));
                    let hw = if minimal { 4.2 } else { 2.4 };
                    GdipDrawRectangle(self.g, self.pen, cx - hw, cy - 3.0, 2.0 * hw, 6.0);
                    if minimal {
                        GdipDrawLine(self.g, self.pen, cx - 0.6, cy - 3.0, cx - 0.6, cy + 3.0);
                    }
                },
                WinButton::Minimize => self.fill(rect(cx - 3.2, cy + 1.0, cx + 3.2, cy + 2.1), col, 1.0),
                WinButton::Close => unsafe {
                    self.pending.set(true);
                    GdipSetPenColor(self.pen, argb(col, 1.0));
                    GdipDrawLine(self.g, self.pen, cx - 2.8, cy - 2.8, cx + 2.8, cy + 2.8);
                    GdipDrawLine(self.g, self.pen, cx + 2.8, cy - 2.8, cx - 2.8, cy + 2.8);
                },
            }
        }
    }

    /// Verbindung zur Datenquelle: kleiner Punkt am Ende der Überschrift.
    /// Grün = Daten kommen, rot mit Text = Ausfall, orange Ring = war
    /// unterbrochen (gehalten), blass = Alarm abgeschaltet.
    fn draw_link(&self, v: &View) {
        let (cx, cy) = link_pos(v.config);
        let st = v.monitor.fault(Fault::NoData);
        let dot = |r: f32, c: u32, a: f32| self.fill_round(rect(cx - r, cy - r, cx + r, cy + r), r, c, a);
        // Überschriftenlinie unter Punkt (und Text) freistellen
        let clear = |left: f32| self.fill(rect(left, cy - 3.5, 430.0, cy + 3.5), PANEL, 1.0);
        if !v.config.alarm(Fault::NoData).enabled {
            clear(cx - 6.5);
            dot(2.2, FAINT, 1.0);
        } else if st.active {
            let txt = t().no_data;
            let right = cx - 7.0;
            clear(right - self.text_width(txt, F::Tiny) - 5.0);
            dot(2.6, AMBER, 1.0);
            self.text(txt, F::Tiny, rect(right - 56.0, cy - 6.5, right, cy + 5.5), Align::Right, AMBER, 1.0);
        } else if st.latched {
            clear(cx - 7.0);
            dot(3.0, AMBER, 1.0);
            dot(1.8, PANEL, 1.0);
        } else {
            clear(cx - 6.5);
            dot(2.2, GREEN, 0.9);
        }
    }

    /// Statuszeile der Minimalansicht: Steckerleistung und ein Sammelfeld
    /// (rot = aktiv, orange umrandet = gehalten, sonst grüner Punkt).
    fn draw_min_status(&self, v: &View, snap: Option<&PsuSnapshot>) {
        let pr = rect(STATUS_X0, STATUS_Y0, MIN_POWER_X1, STATUS_Y1);
        self.fill_round(pr, 4.0, PANEL, 1.0);
        let watts = snap.and_then(summary).map(|s| s.watts);
        self.text(&opt(watts, 0, "W"), F::Value, pr, Align::Center, ACCENT, 1.0);

        let r = rect(MIN_CHIP_X0, STATUS_Y0, MIN_X1, STATUS_Y1);
        let (state, label) = overall(v);
        self.chip(r, &label, state);
    }

    fn draw_status(&self, v: &View) {
        for (f, label, r) in visible_chips(v) {
            self.chip(r, label, v.monitor.chip(v.config, f));
        }
    }

    /// Ein Statusfeld: rot = aktiv, orange gefüllt = nur die Verbindung
    /// fehlt, orange umrandet = gehalten, grüner
    /// Punkt = in Ordnung, hohler grauer Punkt = nicht ausgewertet (Werte
    /// fehlen), nur blass = Alarm abgeschaltet.
    fn chip(&self, r: R, label: &str, state: Chip) {
        match state {
            Chip::Off => {
                self.fill_round(r, 4.0, PANEL, 1.0);
                self.text(label, F::Chip, r, Align::Center, FAINT, 1.0);
            }
            Chip::Active => {
                self.fill_round(r, 4.0, RED, 1.0);
                self.text(label, F::Chip, r, Align::Center, 0xFFFFFF, 1.0);
            }
            Chip::Lost => {
                self.fill_round(r, 4.0, AMBER, 1.0);
                self.text(label, F::Chip, r, Align::Center, BG, 1.0);
            }
            Chip::Latched => {
                self.fill_round(r, 4.0, AMBER, 1.0);
                self.fill_round(rect(r.left + 1.2, r.top + 1.2, r.right - 1.2, r.bottom - 1.2), 3.0, PANEL, 1.0);
                self.text(label, F::Chip, r, Align::Center, AMBER, 1.0);
            }
            Chip::Unknown | Chip::Ok => {
                self.fill_round(r, 4.0, PANEL, 1.0);
                // Punkt und Text gemeinsam zentrieren
                let x = (r.left + r.right - (self.text_width(label, F::Chip) + 9.0)) / 2.0;
                let dot = rect(x, r.top + 10.0, x + 4.0, r.top + 14.0);
                if state == Chip::Ok {
                    self.fill_round(dot, 2.0, GREEN, 0.8);
                } else {
                    self.fill_round(rect(dot.left - 0.5, dot.top - 0.5, dot.right + 0.5, dot.bottom + 0.5), 2.5, DIM, 1.0);
                    self.fill_round(rect(dot.left + 0.7, dot.top + 0.7, dot.right - 0.7, dot.bottom - 0.7), 1.3, PANEL, 1.0);
                }
                self.text(label, F::Chip, rect(x + 9.0, r.top, r.right, r.bottom), Align::Left, DIM, 1.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot() -> PsuSnapshot {
        let mut s = PsuSnapshot::default();
        for p in 0..PINS {
            s.vals[idx::PIN0 + p] = Some(6.0 + p as f32 * 0.1);
            s.vals[idx::PIN0 + PINS + p] = Some(0.0);
        }
        s.vals[idx::V12] = Some(12.0);
        s.vals[idx::ALARM0] = Some(0.0);
        s.vals[idx::ALARM0 + 1] = Some(0.0);
        s
    }

    #[test]
    fn hints() {
        i18n::set_lang(i18n::Lang::De);
        let (cfg, mut mon) = (Config::default(), Monitor::default());
        let reading = Reading::Data(snapshot());
        mon.update(Some(&snapshot()), &cfg);
        let v = View { reading: &reading, monitor: &mon, config: &cfg, source_name: "Test", now_ms: 0, mean_legend: None, minimal: false, skin: Skin::Classic };

        // Pin 3 von Stecker 1: Wert und Peak, gleiche id im ganzen Balken
        let h = hint_at(88.0, 100.0, &v).unwrap();
        assert_eq!(h.id, 102);
        assert!(h.text.contains("Pin 3") && h.text.contains("6,20 A"));
        assert_eq!(hint_at(90.0, 150.0, &v).unwrap().id, 102);
        // Grenzlinien haben Vorrang vor dem Balken darunter
        assert_eq!(hint_at(88.0, amp_y(&cfg.limits, 9.2), &v).unwrap().id, 1);
        assert_eq!(hint_at(88.0, amp_y(&cfg.limits, cfg.limits.pin_warn_a), &v).unwrap().id, 2);
        // Kennzahlen und Rails
        // Standard: Stecker (Leistung, Σ / Max, Δ), Netzteil (Leistung, Effizienz / Temp., Lüfter)
        assert!(hint_at(250.0, 58.0, &v).unwrap().text.contains("P3 = Pin 3"));
        // Leistung mit Peak seit Start
        let pw = hint_at(250.0, 34.0, &v).unwrap();
        assert_eq!(pw.id, 200 + Metric::ConnW as u32);
        assert!(pw.text.ends_with("Peak seit Start: 450 W (Doppelklick setzt zurück)"), "{}", pw.text);
        assert_eq!(hint_at(380.0, 118.0, &v).unwrap().id, 200 + Metric::Fan as u32);
        assert!(hint_at(250.0, 15.0, &v).is_none()); // Gruppenüberschrift
        assert!(hint_at(250.0, 150.0, &v).unwrap().text.starts_with("12-V"));
        // alles eingeblendet: fünf gestauchte Zeilen passen über die Schienen
        let mut all = Config { show: [true; METRIC_COUNT], ..cfg };
        all.show[Metric::History as usize] = false;
        let l = metric_layout(&all);
        assert!(l.heads.len() == 2 && l.cells.len() == 10 && l.chart.is_none());
        assert!(l.cells.iter().all(|(_, r)| r.bottom <= RAILS_TOP + 0.01 && r.bottom - r.top >= 19.0));
        // mit Verlaufskurve: Stecker-Gruppe bleibt, Netzteil entfällt, Kurve
        // passt auch bei sechs Stecker-Kennzahlen über die Schienen
        all.show[Metric::History as usize] = true;
        let l = metric_layout(&all);
        assert_eq!(l.heads.len(), 2);
        assert_eq!(l.heads[1].0, "VERLAUF · 2 MIN");
        assert!(l.cells.iter().all(|(m, _)| CONNECTOR_METRICS.contains(m)) && l.cells.len() == 6);
        let ch = l.chart.unwrap();
        assert!(ch.bottom <= RAILS_TOP + 0.01 && ch.bottom - ch.top >= CHART_MIN_H - 0.01);
        assert!(l.cells.iter().all(|(_, r)| r.bottom <= ch.top - 11.9));
        // nichts eingeblendet: kein Tooltip, keine Schienen
        let none = Config { show: [false; METRIC_COUNT], ..cfg };
        let vn = View { reading: &reading, monitor: &mon, config: &none, source_name: "Test", now_ms: 0, mean_legend: None, minimal: false, skin: Skin::Classic };
        assert!(hint_at(250.0, 58.0, &vn).is_none() && hint_at(250.0, 150.0, &vn).is_none());
        // Statuszeile: ALARM S2 ist ausgeblendet, die Verbindung hat ihren
        // eigenen Punkt, bleiben drei Felder
        assert!(hint_at(60.0, 178.0, &v).unwrap().text.ends_with("In Ordnung."));
        assert_eq!(hint_at(420.0, 178.0, &v).unwrap().id, 300 + Fault::Imbalance as u32);
        // Verbindungspunkt am Ende der Netzteil-Überschrift
        let link = hint_at(422.0, 77.0, &v).unwrap();
        assert_eq!(link.id, 300 + Fault::NoData as u32);
        assert_eq!(link.text, "Verbindung: Netzteil-Daten kommen von Test");
        assert!(hint_at(400.0, 77.0, &v).is_none()); // Text nur bei Ausfall
        // ohne Netzteil-Gruppe an der Stecker-Überschrift, ohne Kennzahlen oben rechts
        let mut no_psu = cfg;
        for m in PSU_METRICS {
            no_psu.show[m as usize] = false;
        }
        assert!(link_hit(422.0, 17.0, &no_psu, &mon) && !link_hit(422.0, 77.0, &no_psu, &mon));
        assert!(link_hit(422.0, 16.5, &none, &mon));
        // zwischen den Panels und außerhalb: nichts
        assert!(hint_at(209.0, 100.0, &v).is_none());
        assert!(hint_at(-5.0, 100.0, &v).is_none());

        // ohne Daten nur die Statuszeile
        let off = Reading::Offline;
        let v = View { reading: &off, monitor: &mon, config: &cfg, source_name: "Test", now_ms: 0, mean_legend: None, minimal: false, skin: Skin::Classic };
        assert!(hint_at(88.0, 100.0, &v).is_none());
        assert!(hint_at(420.0, 178.0, &v).is_some());
        // Ausfall: Punkt samt Text ist aktiv, danach gehalten bis zum Zurücksetzen
        mon.update(None, &cfg);
        let v = View { reading: &off, monitor: &mon, config: &cfg, source_name: "Test", now_ms: 0, mean_legend: None, minimal: false, skin: Skin::Classic };
        assert!(hint_at(400.0, 77.0, &v).unwrap().text.contains("Jetzt aktiv."));
        mon.update(Some(&snapshot()), &cfg);
        let v = View { reading: &reading, monitor: &mon, config: &cfg, source_name: "Test", now_ms: 0, mean_legend: None, minimal: false, skin: Skin::Classic };
        assert!(hint_at(422.0, 77.0, &v).unwrap().text.contains("Klick setzt zurück."));
        mon.clear_faults();
        let v = View { reading: &reading, monitor: &mon, config: &cfg, source_name: "Test", now_ms: 0, mean_legend: None, minimal: false, skin: Skin::Classic };
        assert!(!hint_at(422.0, 77.0, &v).unwrap().text.contains('\n'));
    }

    #[test]
    fn window_buttons() {
        assert_eq!(button_at(402.0, 16.0, Skin::Classic, false), Some(WinButton::Minimize));
        assert_eq!(button_at(421.0, 16.0, Skin::Classic, false), Some(WinButton::Close));
        assert_eq!(button_at(411.5, 16.0, Skin::Classic, false), Some(WinButton::Close)); // Lücke gehört zu einem Knopf
        assert_eq!(button_at(383.0, 16.0, Skin::Classic, false), Some(WinButton::View));
        assert_eq!(button_at(370.0, 16.0, Skin::Classic, false), None);
        assert_eq!(button_at(402.0, 30.0, Skin::Classic, false), None);
        // im Panel und innerhalb der Größenränder des Fensters
        let r = button_rect(WinButton::Close, Skin::Classic, false);
        assert!(r.right < 434.0 - 3.0 && r.top > 6.0 + 3.0);
        // Minimalansicht: oben rechts im Balken-Panel
        let r = button_rect(WinButton::Close, Skin::Classic, true);
        assert!(r.right < 206.0 - 3.0 && r.top > 6.0 + 3.0);
        assert_eq!(button_at(174.0, 16.0, Skin::Classic, true), Some(WinButton::Minimize));
        assert_eq!(button_at(155.0, 16.0, Skin::Classic, true), Some(WinButton::View));
        assert_eq!(button_at(402.0, 16.0, Skin::Classic, true), None);
        for l in [i18n::Lang::De, i18n::Lang::En] {
            i18n::set_lang(l);
            assert!(!t().btn_minimize.is_empty() && !t().btn_minimize_tray.is_empty() && !t().btn_close.is_empty());
        }
    }

    #[test]
    fn minimal_view() {
        i18n::set_lang(i18n::Lang::De);
        let cfg = Config::default();
        let mut mon = Monitor::default();
        let reading = Reading::Data(snapshot());
        mon.update(Some(&snapshot()), &cfg);
        let v = View { reading: &reading, monitor: &mon, config: &cfg, source_name: "Test", now_ms: 0, mean_legend: None, minimal: true, skin: Skin::Classic };
        // Balken wie in der vollen Ansicht
        assert_eq!(hint_at(88.0, 100.0, &v).unwrap().id, 102);
        // Statuszeile: Leistung links, Sammelstatus rechts mit allen Fehlerarten
        assert!(hint_at(30.0, 178.0, &v).unwrap().text.contains("Peak seit Start: 450 W"));
        let st = hint_at(140.0, 178.0, &v).unwrap();
        assert_eq!(st.id, 350);
        assert!(st.text.starts_with("ALARM S1: In Ordnung.\n") && st.text.contains("VERBINDUNG: In Ordnung."), "{}", st.text);
        assert!(!st.text.contains("ALARM S2")); // Stecker 2 nie belegt
        assert_eq!(min_label(&min_state(&v).0), "ALLES OK");
        // Kennzahlen, Verbindungspunkt und alte Statusfelder gibt es nicht
        assert!(hint_at(72.0, 178.0, &v).is_none());
        assert!(!status_hit(30.0, 178.0, true) && status_hit(140.0, 178.0, true));
        // Überstrom und Schieflast aktiv: erster Name plus Anzahl
        let mut hot = snapshot();
        hot.vals[idx::PIN0 + 2] = Some(9.6);
        mon.update(Some(&hot), &cfg);
        let reading = Reading::Data(hot);
        let v = View { reading: &reading, monitor: &mon, config: &cfg, source_name: "Test", now_ms: 0, mean_legend: None, minimal: true, skin: Skin::Classic };
        assert_eq!(min_label(&min_state(&v).0), "ÜBERSTROM +1");
        // Ausfall der Verbindung erscheint ebenfalls im Sammelstatus
        mon.clear_faults();
        mon.update(None, &cfg);
        let off = Reading::Offline;
        let v = View { reading: &off, monitor: &mon, config: &cfg, source_name: "Test", now_ms: 0, mean_legend: None, minimal: true, skin: Skin::Classic };
        assert_eq!(min_label(&min_state(&v).0), "VERBINDUNG");
        assert_eq!(base_size(Skin::Classic, true), (MIN_W, BASE_H));
    }

    #[test]
    fn hints_english() {
        i18n::set_lang(i18n::Lang::En);
        let (cfg, mut mon) = (Config::default(), Monitor::default());
        let reading = Reading::Data(snapshot());
        mon.update(Some(&snapshot()), &cfg);
        let v = View { reading: &reading, monitor: &mon, config: &cfg, source_name: "Test", now_ms: 0, mean_legend: None, minimal: false, skin: Skin::Classic };
        let h = hint_at(88.0, 100.0, &v).unwrap();
        assert_eq!(h.id, 102);
        assert!(h.text.starts_with("Connector 1 · Pin 3") && h.text.contains("6.20 A"), "{}", h.text);
        assert!(hint_at(88.0, amp_y(&cfg.limits, 9.2), &v).unwrap().text.starts_with("Overcurrent limit: 9.2 A per pin"));
        assert!(hint_at(250.0, 58.0, &v).unwrap().text.contains("P3 = pin 3"));
        assert!(hint_at(250.0, 34.0, &v).unwrap().text.ends_with("Peak since start: 450 W (double-click resets)"));
        let mut reset = mon.clone();
        reset.clear_peaks();
        let vr = View { monitor: &reset, ..View { reading: &reading, monitor: &mon, config: &cfg, source_name: "Test", now_ms: 0, mean_legend: None, minimal: false, skin: Skin::Classic } };
        assert!(hint_at(250.0, 34.0, &vr).unwrap().text.contains("Peak since start: –"));
        assert!(hint_at(250.0, 150.0, &v).unwrap().text.starts_with("12 V rail"));
        let ok = hint_at(60.0, 178.0, &v).unwrap().text;
        assert!(ok.starts_with("PSU alarm connector 1") && ok.ends_with("\nOK."), "{ok}");
        assert!(hint_at(420.0, 178.0, &v).unwrap().text.starts_with("Imbalance"));
        assert_eq!(hint_at(422.0, 77.0, &v).unwrap().text, "Link: receiving PSU data from Test");
        // gleiche Bereiche wie auf Deutsch
        i18n::set_lang(i18n::Lang::De);
        assert_eq!(hint_at(380.0, 118.0, &v).unwrap().id, 200 + Metric::Fan as u32);
        i18n::set_lang(i18n::Lang::En);
        assert_eq!(hint_at(380.0, 118.0, &v).unwrap().id, 200 + Metric::Fan as u32);
        assert!(hint_at(380.0, 118.0, &v).unwrap().text.starts_with("PSU fan speed"));
    }

    #[test]
    fn mean_and_warn_line() {
        let mut cfg = Config::default();
        let mut mon = Monitor::default();
        mon.update(Some(&snapshot()), &cfg);
        let reading = Reading::Data(snapshot());
        let st = ConnectorStats::from_snapshot(&snapshot(), 0);
        // Mittel 6,25 A bei 12 A Vollausschlag: 48,96 über der Unterkante
        assert!((mean_y(&cfg.limits, &st) - (BAR_BOTTOM - 6.25 / 12.0 * (BAR_BOTTOM - BAR_TOP))).abs() < 1e-4);
        let y_mean = mean_y(&cfg.limits, &st);
        let y_warn = amp_y(&cfg.limits, cfg.limits.pin_warn_a);
        i18n::set_lang(i18n::Lang::De);
        {
            // Standard: Linie aus, an ihrer Stelle der Pin-Balken
            let v = View { reading: &reading, monitor: &mon, config: &cfg, source_name: "Test", now_ms: 0, mean_legend: None, minimal: false, skin: Skin::Classic };
            assert_eq!(hint_at(88.0, y_mean, &v).unwrap().id, 102);
            assert_eq!(hint_at(88.0, y_warn, &v).unwrap().id, 2); // Warnlinie an
        }
        cfg.show[Metric::MeanLine as usize] = true;
        cfg.show[Metric::WarnLine as usize] = false;
        let v = View { reading: &reading, monitor: &mon, config: &cfg, source_name: "Test", now_ms: 0, mean_legend: Some((120.0, 157.0)), minimal: false, skin: Skin::Classic };
        let h = hint_at(88.0, y_mean + 2.0, &v).unwrap();
        assert_eq!(h.id, 3);
        assert!(h.text.starts_with("Mittelwert der sechs Pins: 6,25 A\n"), "{}", h.text);
        // Warnlinie aus: ohne Tooltip, darunter der Balken
        assert_eq!(hint_at(88.0, y_warn, &v).unwrap().id, 102);
        // Grenzlinie hat Vorrang (Mittel nahe 9,2 A)
        assert_eq!(hint_at(88.0, amp_y(&cfg.limits, 9.2), &v).unwrap().id, 1);
        // Legende in der Titelzeile
        assert_eq!(hint_at(140.0, 17.0, &v).unwrap().id, 4);
        let vn = View { reading: &reading, monitor: &mon, config: &cfg, source_name: "Test", now_ms: 0, mean_legend: None, minimal: false, skin: Skin::Classic };
        assert!(hint_at(140.0, 17.0, &vn).is_none());
        i18n::set_lang(i18n::Lang::En);
        assert!(hint_at(88.0, y_mean, &v).unwrap().text.starts_with("Mean of the six pins: 6.25 A\n"));

        // zwei Stecker: je Gruppe eine eigene Linie, Stecker im Text
        let mut two = snapshot();
        for p in 0..PINS {
            two.vals[idx::PIN0 + PINS + p] = Some(3.0);
        }
        let r2 = Reading::Data(two);
        let v2 = View { reading: &r2, monitor: &mon, config: &cfg, source_name: "Test", now_ms: 0, mean_legend: None, minimal: false, skin: Skin::Classic };
        let y2 = amp_y(&cfg.limits, 3.0);
        assert!(hint_at(180.0, y2, &v2).unwrap().text.starts_with("Mean of the six pins of connector 2: 3.00 A"));
        assert_ne!(hint_at(40.0, y2, &v2).unwrap().id, 3); // über Stecker 1 liegt dort keine Linie
        i18n::set_lang(i18n::Lang::De);
        assert!(hint_at(40.0, y_mean, &v2).unwrap().text.starts_with("Mittelwert der sechs Pins von Stecker 1: 6,25 A"));
        // Stecker ohne Strom: keine Linie
        let idle = Reading::Data(snap_idle());
        let vi = View { reading: &idle, monitor: &mon, config: &cfg, source_name: "Test", now_ms: 0, mean_legend: Some((120.0, 157.0)), minimal: false, skin: Skin::Classic };
        assert_ne!(hint_at(88.0, BAR_BOTTOM - 0.5, &vi).map(|h| h.id), Some(3));
        assert_ne!(hint_at(140.0, 17.0, &vi).map(|h| h.id), Some(4));
    }

    fn snap_idle() -> PsuSnapshot {
        let mut s = snapshot();
        for p in 0..PINS {
            s.vals[idx::PIN0 + p] = Some(0.0);
        }
        s
    }

    /// Werte außerhalb der Skala bleiben in der Balkenfläche; ein Pin ohne
    /// Wert hat im Tooltip keinen Strom.
    #[test]
    fn bars_clamp_and_missing_pin() {
        let lim = Limits::default();
        assert_eq!(amp_y(&lim, -5.0), BAR_BOTTOM);
        assert_eq!(amp_y(&lim, 0.0), BAR_BOTTOM);
        assert_eq!(amp_y(&lim, 12.0), BAR_TOP);
        assert_eq!(amp_y(&lim, 999.0), BAR_TOP);
        assert_eq!(amp_y(&lim, f32::INFINITY), BAR_TOP);
        assert!((amp_y(&lim, 6.0) - (BAR_TOP + BAR_BOTTOM) / 2.0).abs() < 1e-3);

        let cfg = Config::default();
        let mon = Monitor::default();
        let mut s = snapshot();
        s.vals[idx::PIN0 + 1] = None;
        let reading = Reading::Data(s);
        let v = View { reading: &reading, monitor: &mon, config: &cfg, source_name: "Test", now_ms: 0, mean_legend: None, minimal: false, skin: Skin::Classic };
        i18n::set_lang(i18n::Lang::En);
        let (group_w, _) = bar_groups(1);
        let x_of = |p: usize| BAR_X0 + (p as f32 + 0.5) * group_w / PINS as f32;
        let missing = hint_at(x_of(1), 80.0, &v).unwrap().text;
        assert!(missing.contains("Pin 2") && missing.contains("Now: no data"), "{missing}");
        let present = hint_at(x_of(0), 80.0, &v).unwrap().text;
        assert!(present.contains("Pin 1") && present.contains(" A\n") && !present.contains("no data"), "{present}");
    }

    #[test]
    fn tray_tips() {
        let cfg = Config::default();
        let mut mon = Monitor::default();
        let mut hot = snapshot();
        hot.vals[idx::PIN0 + 2] = Some(9.6);
        mon.update(Some(&hot), &cfg);
        let reading = Reading::Data(hot);
        let v = View { reading: &reading, monitor: &mon, config: &cfg, source_name: "Test", now_ms: 0, mean_legend: None, minimal: false, skin: Skin::Classic };
        i18n::set_lang(i18n::Lang::De);
        // Σ 37,5 − 6,2 + 9,6 = 40,9 A × 12 V; Δ 3,6 A löst auch Schieflast aus
        assert_eq!(tray_tip(&v), "PinGuard\nStecker 491 W · Max 9,6 A (P3)\nÜBERSTROM · SCHIEFLAST");
        i18n::set_lang(i18n::Lang::En);
        assert_eq!(tray_tip(&v), "PinGuard\nConnector 491 W · max 9.6 A (P3)\nOVERCURRENT · IMBALANCE");
        let off = Reading::Offline;
        let mon = Monitor::default();
        let v = View { reading: &off, monitor: &mon, config: &cfg, source_name: "Test", now_ms: 0, mean_legend: None, minimal: false, skin: Skin::Classic };
        assert_eq!(tray_tip(&v), "PinGuard\nTest not running");
        let stalled = Reading::Stalled;
        let v = View { reading: &stalled, monitor: &mon, config: &cfg, source_name: "Test", now_ms: 0, mean_legend: None, minimal: false, skin: Skin::Classic };
        assert_eq!(tray_tip(&v), "PinGuard\nTest not responding");
        assert!(tray_tip(&v).encode_utf16().count() < 128);
        let silent = Reading::NoValues;
        let v = View { reading: &silent, monitor: &mon, config: &cfg, source_name: "Test", now_ms: 0, mean_legend: None, minimal: false, skin: Skin::Classic };
        assert_eq!(tray_tip(&v), "PinGuard\nNo values from the PSU");
    }

    #[test]
    fn memo_hints() {
        let cfg = Config::default();
        let mut mon = Monitor::default();
        let at = |ms, minute| Now { ms, local: LocalTime { year: 2026, month: 11, day: 12, hour: 14, minute, second: 0 } };
        let mut hot = snapshot();
        hot.vals[idx::PIN0 + 2] = Some(9.6);
        mon.update_at(Some(&hot), &cfg, at(1_000, 32));
        let reading = Reading::Data(hot);
        let v = View { reading: &reading, monitor: &mon, config: &cfg, source_name: "Test", now_ms: 5_000, mean_legend: None, minimal: false, skin: Skin::Classic };
        // Überstrom ist das zweite Statusfeld (ALARM S2 ausgeblendet)
        i18n::set_lang(i18n::Lang::De);
        let h = hint_at(200.0, 178.0, &v).unwrap();
        assert_eq!(h.id, 300 + Fault::OverCurrent as u32);
        assert!(h.text.ends_with("Jetzt aktiv.\nAusgelöst 14:32 Uhr, Pin 3: 9,6 A, Dauer 4 s"), "{}", h.text);
        i18n::set_lang(i18n::Lang::En);
        assert!(hint_at(200.0, 178.0, &v).unwrap().text.ends_with("Triggered 14:32, pin 3: 9.6 A, duration 4 s"));
        // Verbindung verloren und wieder da: gehalten, mit Dauer
        mon.update_at(None, &cfg, at(10_000, 33));
        mon.update_at(Some(&snapshot()), &cfg, at(72_000, 34));
        let reading = Reading::Data(snapshot());
        let v = View { reading: &reading, monitor: &mon, config: &cfg, source_name: "Test", now_ms: 99_000, mean_legend: None, minimal: false, skin: Skin::Classic };
        assert!(hint_at(422.0, 77.0, &v).unwrap().text.ends_with("click to reset.\nTriggered 14:33, duration 1 min 2 s"));
        i18n::set_lang(i18n::Lang::De);
        assert!(hint_at(422.0, 77.0, &v).unwrap().text.ends_with("Ausgelöst 14:33 Uhr, Dauer 1 min 2 s"));
        // Zurücksetzen löscht das Gedächtnis
        mon.clear_faults();
        let v = View { reading: &reading, monitor: &mon, config: &cfg, source_name: "Test", now_ms: 99_000, mean_legend: None, minimal: false, skin: Skin::Classic };
        assert!(!hint_at(200.0, 178.0, &v).unwrap().text.contains("Ausgelöst"));
        assert!(!hint_at(422.0, 77.0, &v).unwrap().text.contains("Ausgelöst"));
    }

    #[test]
    fn history_hints() {
        let mut cfg = Config::default();
        cfg.show[Metric::History as usize] = true;
        let mut mon = Monitor::default();
        let reading = Reading::Data(snapshot());
        mon.update(Some(&snapshot()), &cfg);
        // Peak vor 5 s
        let mut hot = snapshot();
        hot.vals[idx::PIN0] = Some(9.0);
        let base = snapshot();
        for s in 100..110 {
            mon.record_power(s, Some(if s == 104 { &hot } else { &base }));
        }
        let v = View { reading: &reading, monitor: &mon, config: &cfg, source_name: "Test", now_ms: 0, mean_legend: None, minimal: false, skin: Skin::Classic };
        let l = metric_layout(&cfg);
        assert!(l.chart.is_some());
        i18n::set_lang(i18n::Lang::De);
        let h = hint_at(300.0, 105.0, &v).unwrap();
        assert_eq!(h.id, 240);
        // 6,0…6,5 A je Pin: Σ 37,5 A × 12 V = 450 W, Peak mit 9 A auf Pin 1 = 486 W
        assert!(h.text.contains("Aktuell: 450 W") && h.text.contains("Peak: 486 W (vor 5 s)") && h.text.contains("0–600 W"), "{}", h.text);
        // Netzteil-Kennzahlen gibt es nicht mehr, der Verbindungspunkt sitzt an der Kurven-Überschrift
        assert!(hint_at(380.0, 118.0, &v).unwrap().id == 240);
        assert_eq!(hint_at(422.0, 77.0, &v).unwrap().id, 300 + Fault::NoData as u32);
        i18n::set_lang(i18n::Lang::En);
        let h = hint_at(300.0, 105.0, &v).unwrap();
        assert!(h.text.starts_with("Connector power over the last 2 minutes") && h.text.contains("Peak: 486 W (5 s ago)"), "{}", h.text);
        // auch ohne aktuelle Daten bleibt der Verlauf erklärt
        let off = Reading::Offline;
        let v = View { reading: &off, monitor: &mon, config: &cfg, source_name: "Test", now_ms: 0, mean_legend: None, minimal: false, skin: Skin::Classic };
        assert!(hint_at(300.0, 105.0, &v).is_some());
        // leerer Verlauf
        let empty = Monitor::default();
        let v = View { reading: &off, monitor: &empty, config: &cfg, source_name: "Test", now_ms: 0, mean_legend: None, minimal: false, skin: Skin::Classic };
        assert!(hint_at(300.0, 105.0, &v).unwrap().text.contains("Now: –\nPeak: –"));
    }

    /// Englische Chip- und Kennzahl-Texte sind mit der echten Schrift
    /// gemessen nicht breiter als die deutschen und passen in ihre Fläche.
    #[test]
    fn english_labels_fit() {
        unsafe {
            let dc = CreateCompatibleDC(None);
            assert!(!dc.is_invalid());
            let px = 4.0; // Pixel je Basiseinheit, genug Auflösung zum Messen
            let width = |s: &str, f: F| {
                let (size, weight) = FONT_SPECS[f as usize];
                let font = CreateFontW(-((size * px).round() as i32), 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 5, 0, w!("Segoe UI"));
                let old = SelectObject(dc, font);
                let w: Vec<u16> = s.encode_utf16().collect();
                let mut sz = SIZE::default();
                let _ = GetTextExtentPoint32W(dc, &w, &mut sz);
                SelectObject(dc, old);
                let _ = DeleteObject(font);
                sz.cx as f32 / px
            };
            let texts = |l: i18n::Lang| {
                i18n::set_lang(l);
                let t = t();
                let labels = [t.lbl_power, t.lbl_sum, t.lbl_max, t.lbl_delta, t.lbl_dev, t.lbl_load, t.lbl_gpu, t.lbl_eff, t.lbl_temp, t.lbl_fan];
                (t.chips, labels)
            };
            let (de_chips, de_labels) = texts(i18n::Lang::De);
            let (en_chips, en_labels) = texts(i18n::Lang::En);
            // Alle vier Statusfelder sichtbar (die Verbindung hat keins):
            // schmalste Breite; Punkt + Abstand 9, dazu etwas Rand.
            let chip_w = (STATUS_X1 - STATUS_X0 - 3.0 * 5.0) / 4.0;
            for c in de_chips.iter().chain(&en_chips) {
                let w = width(c, F::Chip);
                assert!(w + 9.0 + 12.0 <= chip_w, "Chip {c} passt nicht ({w})");
            }
            // Sammelstatus der Minimalansicht: längster Name mit „+N“
            for l in [i18n::Lang::De, i18n::Lang::En] {
                i18n::set_lang(l);
                let longest = t().chips.iter().chain([&t().chip_ok, &t().chip_nodata]).map(|c| width(&format!("{c} +4"), F::Chip)).fold(0.0, f32::max);
                assert!(longest + 12.0 <= MIN_X1 - MIN_CHIP_X0, "Sammelstatus zu breit ({longest})");
            }
            assert!(width("1300 W", F::Value) + 6.0 <= MIN_POWER_X1 - STATUS_X0);
            // Text neben dem Verbindungspunkt bleibt in der Klickfläche
            for l in [i18n::Lang::De, i18n::Lang::En] {
                i18n::set_lang(l);
                assert!(width(t().no_data, F::Tiny) <= 55.0);
            }
            // Hinweis bei fehlenden Daten: Feld 14 … 198 über dem Balken-Panel
            for l in [i18n::Lang::De, i18n::Lang::En] {
                i18n::set_lang(l);
                for s in [i18n::not_running("Afterburner"), i18n::not_responding("Afterburner"), t().no_psu.to_string(), t().no_values.to_string()] {
                    let w = width(&s, F::Msg);
                    assert!(w + 8.0 <= 184.0, "Hinweis {s} zu breit ({w})");
                }
                for s in [t().no_device, t().no_answer] {
                    let w = width(s, F::Msg);
                    assert!(w + 8.0 <= 184.0, "Hinweis {s} zu breit ({w})");
                }
                for s in [t().waiting, t().frozen, t().enable_plugin, t().check_psu, t().check_usb] {
                    let w = width(s, F::Label);
                    assert!(w + 8.0 <= 184.0, "Hinweis {s} zu breit ({w})");
                }
            }
            // Label-Bereich: x + 9 … x + 60
            for (d, e) in de_labels.iter().zip(en_labels) {
                let (wd, we) = (width(d, F::Label), width(e, F::Label));
                assert!(we <= wd + 0.5, "Label {e} ({we}) breiter als {d} ({wd})");
                assert!(we <= 51.0, "Label {e} zu breit ({we})");
            }
            // Mittelwert-Legende neben Titel und Grenzwert-Legende (Rechnung
            // wie in `draw_bars`); auf Deutsch passt sie, auf Englisch wird sie
            // bei Bedarf weggelassen, der Titel bleibt frei.
            for l in [i18n::Lang::De, i18n::Lang::En] {
                i18n::set_lang(l);
                let red_l = BAR_X1 - width(&format!("{} A", fixed(9.2, 1)), F::Label) - 11.0;
                let right = (red_l - 5.0).min(157.0);
                let left = right - width(&i18n::mean_legend(&fixed(8.0, 1)), F::Label) - MEAN_LEG_SAMPLE;
                let title_r = 14.0 + width(&title_text(0), F::Title);
                if l == i18n::Lang::De {
                    assert!(left >= title_r + 3.0, "Mittelwert-Legende passt nicht: {left} < {title_r}");
                }
                assert!(right < 158.0); // getrennt vom Tooltip-Bereich der Grenzwert-Legende
            }
            // Klammertitel in der Zwei-Stecker-Ansicht passt in die Gruppe
            let (group_w, _) = bar_groups(2);
            assert!(width("Connector 2", F::Title) + 6.0 <= group_w - 2.0 - 8.0);
            let _ = DeleteDC(dc);
        }
    }
}
