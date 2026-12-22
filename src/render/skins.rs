//! Alternative Oberflächen („Skins“) neben dem klassischen Layout in
//! `render.rs`: Stealth (segmentierte Balken, schräge Fensterecken),
//! Kabelbaum (waagerechte Adern in einen Stecker), Hex-Radar (die sechs Pins
//! als Sechseck) und Leiste (flacher Streifen für den Bildschirmrand).
//!
//! Jeder Skin beschreibt seine Flächen in `layout`; Zeichnen, Tooltips und
//! Klickflächen lesen dieselbe Beschreibung. Die Texte der Tooltips und die
//! Kennzahlen kommen aus `render.rs`, damit alle Skins dasselbe anzeigen.
//! Gezeichnet wird wie dort nur mit GDI/GDI+ und nur auf Anforderung.

use super::*;

/// Höhe der Leiste (`Strip`) und Breiten der Minimalansichten.
pub(super) const STRIP_H: f32 = 48.0;
pub(super) const STRIP_MIN_W: f32 = 306.0;
pub(super) const HARNESS_MIN_W: f32 = 306.0;

// Farben. Ampelfarben wie im klassischen Layout; der Verlauf Türkis →
// Violett → Magenta ist der einzige Schmuck und zeigt nie einen Zustand.
pub(super) const BG2: u32 = 0x0B0B0E;
pub(super) const ACCENT2: u32 = 0x9C86FF;
const TRACK2: u32 = 0x1C1C24;
const LINE2: u32 = 0x26262E;
const EDGE: u32 = 0x2A2A33;
const WELL: u32 = 0x101014;
const IDLE: u32 = 0x15151A;
const TEXT2: u32 = 0xF4F4F8;
const SOFT: u32 = 0xD8D8E0;
const DIM2: u32 = 0x8E8E9C;
const TEAL: u32 = 0x2EE6D6;
const VIOLET: u32 = 0x7B5CFF;
const MAGENTA: u32 = 0xFF2E88;
/// Farbverlauf: (Farbe, Deckkraft, Position 0…1)
type Stops = [(u32, f32, f32)];
const SHEEN: [(u32, f32, f32); 3] = [(TEAL, 1.0, 0.0), (VIOLET, 1.0, 0.5), (MAGENTA, 1.0, 1.0)];
/// Derselbe Verlauf, nach rechts auslaufend (Zierlinie am oberen Rand)
const SHEEN_FADE: [(u32, f32, f32); 4] = [(TEAL, 1.0, 0.0), (VIOLET, 1.0, 0.45), (MAGENTA, 1.0, 0.8), (MAGENTA, 0.0, 1.0)];
/// Textfarbe je Stufe einer Kennzahl (unauffällig, gelb, rot)
const LEVEL: [u32; 3] = [TEXT2, YELLOW, RED];

/// Schriften der Skins; Größe in DIPs im Basisraster, Gewicht und kursiv
/// in `FONTS`.
#[derive(Clone, Copy)]
pub(super) enum SF {
    /// Steckerleistung groß
    Hero,
    /// Steckerleistung in Leiste und Radar
    Big,
    Title,
    Val,
    /// Pinwerte und Kennzahlen in engen Zellen
    Pin,
    Lbl,
    Chip,
    Tiny,
    Msg,
    /// Pinwerte in der Zwei-Stecker-Ansicht: schmaler Schnitt, damit
    /// zweistellige Werte nebeneinander passen
    Narrow,
}
/// (Größe, Gewicht, kursiv, schmaler Schnitt)
pub(super) const FONTS: [(f32, i32, bool, bool); 10] = [
    (30.0, 700, true, false),
    (20.0, 700, true, false),
    (12.5, 700, true, false),
    (13.5, 700, false, false),
    (11.0, 700, false, false),
    (8.5, 400, false, false),
    (9.5, 700, false, false),
    (8.5, 600, false, false),
    (12.0, 600, false, false),
    (9.0, 600, false, true),
];

/// Schräge an den Fensterecken je Skin (Basiseinheiten).
fn chamfer(skin: Skin) -> f32 {
    match skin {
        Skin::Stealth => 14.0,
        Skin::Strip => 10.0,
        Skin::Radar => 8.0,
        _ => 0.0,
    }
}

/// Umriss des Fensters, um `inset` nach innen versetzt. Stealth und Leiste
/// sind oben rechts und unten links abgeschrägt, das Radar an allen vier
/// Ecken. Leer für rechteckige Fenster.
pub(super) fn outline(skin: Skin, minimal: bool, inset: f32) -> Vec<(f32, f32)> {
    let (w, h) = base_size(skin, minimal);
    let c = chamfer(skin);
    // Eine 45°-Kante rückt um inset · (√2 − 1) entlang der Seite ein.
    let (i, k) = (inset, c + inset * 0.414);
    match skin {
        Skin::Stealth | Skin::Strip => vec![(i, i), (w - k, i), (w - i, k), (w - i, h - i), (k, h - i), (i, h - k)],
        Skin::Radar => vec![(k, i), (w - k, i), (w - i, k), (w - i, h - k), (w - k, h - i), (k, h - i), (i, h - k), (i, k)],
        _ => Vec::new(),
    }
}

// ---------------------------------------------------------------- Daten

/// Messwerte, einmal je Zeichnen bzw. Tooltip aufbereitet.
struct Data<'a> {
    snap: Option<&'a PsuSnapshot>,
    stats: Option<[ConnectorStats; 2]>,
    vis: [usize; 2],
    nvis: usize,
    sel: Option<Sel>,
}

fn data<'a>(v: &View<'a>) -> Data<'a> {
    let snap = match v.reading {
        Reading::Data(s) => Some(s),
        _ => None,
    };
    let stats = snap.map(|s| [ConnectorStats::from_snapshot(s, 0), ConnectorStats::from_snapshot(s, 1)]);
    let (vis, nvis) = stats.as_ref().map(visible_connectors).unwrap_or(([0, 0], 1));
    let sel = selection(&v.config.limits, stats.as_ref(), &vis[..nvis]);
    Data { snap, stats, vis, nvis, sel }
}

impl Data<'_> {
    /// Farbe eines Pins (siehe `pin_color`); ohne Werte grün.
    fn pin_color(&self, lim: &Limits, c: usize, pin: usize) -> u32 {
        self.stats.map_or(GREEN, |st| pin_color(lim, &st[c], pin))
    }
}

// ---------------------------------------------------------------- Layout

/// Anordnung der Pins.
#[derive(Clone, Copy)]
enum Pins {
    /// Senkrechte Balken in `bars`; Werte und Nummern reichen bis `below`,
    /// `gap` trennt die Gruppen in der Zwei-Stecker-Ansicht.
    V { bars: R, below: f32, gap: f32 },
    /// Waagerechte Adern, sechs Zeilen in `area` (siehe `hgeom`)
    H { area: R },
    /// Sechseck mit Pin 1 oben, im Uhrzeigersinn; `r` = Vollausschlag
    Radar { cx: f32, cy: f32, r: f32 },
}

/// Flächen eines Skins in Basiskoordinaten.
struct Lay {
    w: f32,
    h: f32,
    pins: Pins,
    /// Mittelpunkt des Verbindungspunkts vor dem Titel
    link: Option<(f32, f32)>,
    /// Steckerleistung groß (`Metric::ConnW`)
    hero: Option<R>,
    /// Auslastung neben der Steckerleistung (`Metric::Load`)
    load: Option<R>,
    /// Summenstrom neben der Steckerleistung im Radar (`Metric::SumA`)
    sum: Option<R>,
    cells: Vec<(Metric, R)>,
    /// Spalten des Kennzahlen-Rasters: 3 oder 4, 1 = Liste (Beschriftung
    /// links, Wert rechts), 0 = Leiste
    cols: usize,
    /// Zeile mit den drei Spannungsschienen
    rails: Option<R>,
    /// Verlaufskurve samt Überschrift
    chart: Option<R>,
    chips: Vec<(Fault, R)>,
    /// Sammelstatus (Minimalansicht, Leiste)
    status: Option<R>,
    /// Steckerleistung der Minimalansicht
    power: Option<R>,
}

/// Anteile der drei Schienen an der Schienen-Zeile: 12 V braucht mehr Platz
/// (dreistellige Ströme).
const RAIL_SPLIT: [f32; 4] = [0.0, 0.4, 0.7, 1.0];

/// Breite einer Steckergruppe bei `n` Gruppen mit Abstand `gap`.
fn group_w(x0: f32, x1: f32, n: usize, gap: f32) -> f32 {
    (x1 - x0 - gap * (n as f32 - 1.0)) / n as f32
}

/// Adern einer Steckergruppe im Kabelbaum: (linker Rand, Ader links, Ader
/// rechts, Kontakt links, Kontakt rechts). Bei zwei Steckern stehen zwei
/// schmale Gruppen nebeneinander.
fn hgeom(area: R, n: usize, g: usize) -> (f32, f32, f32, f32, f32) {
    if n == 1 {
        (area.left, area.left + 12.0, area.left + 220.0, area.left + 230.0, area.left + 278.0)
    } else {
        let b = area.left + g as f32 * 145.0;
        (b, b + 11.0, b + 93.0, b + 99.0, b + 133.0)
    }
}

/// Statusfelder nebeneinander.
fn chip_row(faults: &[Fault], x0: f32, x1: f32, y0: f32, y1: f32, gap: f32) -> Vec<(Fault, R)> {
    let n = faults.len().max(1) as f32;
    let cw = (x1 - x0 - gap * (n - 1.0)) / n;
    faults.iter().enumerate().map(|(i, f)| (*f, rect(x0 + i as f32 * (cw + gap), y0, x0 + i as f32 * (cw + gap) + cw, y1))).collect()
}

/// Kennzahlen als Raster in `area`; mit Verlaufskurve bekommt diese den
/// Rest der Fläche (mindestens `CHART_MIN`).
fn grid(l: &mut Lay, ms: Vec<Metric>, area: R, hist: bool, max_row: f32, cols: usize) {
    const CHART_MIN: f32 = 34.0;
    let rows = ms.len().div_ceil(cols.max(1));
    let avail = area.bottom - area.top - if hist { CHART_MIN } else { 0.0 };
    let row_h = if rows > 0 { (avail / rows as f32).min(max_row) } else { 0.0 };
    let cw = (area.right - area.left) / cols.max(1) as f32;
    for (i, m) in ms.into_iter().enumerate() {
        let (x, y) = (area.left + (i % cols) as f32 * cw, area.top + (i / cols) as f32 * row_h);
        l.cells.push((m, rect(x, y, x + cw, y + row_h)));
    }
    l.cols = cols;
    if hist {
        l.chart = Some(rect(area.left, area.top + rows as f32 * row_h, area.right, area.bottom));
    }
}

fn layout(v: &View, nvis: usize) -> Lay {
    use Metric::*;
    let cfg = v.config;
    let (w, h) = base_size(v.skin, v.minimal);
    let mut l = Lay {
        w,
        h,
        pins: Pins::V { bars: rect(0.0, 0.0, 0.0, 0.0), below: 0.0, gap: 0.0 },
        link: None,
        hero: None,
        load: None,
        sum: None,
        cells: Vec::new(),
        cols: 3,
        rails: None,
        chart: None,
        chips: Vec::new(),
        status: None,
        power: None,
    };
    // Wie im klassischen Layout: die Verbindung hat kein Statusfeld.
    let faults: Vec<Fault> = FAULTS.iter().copied().filter(|f| *f != Fault::NoData && v.monitor.show_fault(*f)).collect();
    let shown = |ms: &[Metric]| ms.iter().copied().filter(|m| cfg.shows(*m)).collect::<Vec<_>>();
    let hist = cfg.shows(History);
    let rails = cfg.shows(Rails);
    // Kennzahlen neben der groß gezeigten Steckerleistung; mit Verlaufskurve
    // entfällt wie im klassischen Layout die Gruppe „Netzteil“.
    let side = |with_load: bool, with_sum: bool| {
        let mut ms = shown(&[SumA, MaxPin, Imbalance, Load, GpuW]);
        ms.retain(|m| (*m != Load || with_load) && (*m != SumA || with_sum));
        if !hist {
            ms.extend(shown(&PSU_METRICS));
        }
        ms
    };
    let hero = cfg.shows(ConnW);
    match (v.skin, v.minimal) {
        (Skin::Stealth, false) => {
            l.pins = Pins::V { bars: rect(14.0, 32.0, 198.0, 124.0), below: 155.0, gap: 10.0 };
            l.link = Some((15.5, 16.5));
            if hero {
                l.hero = Some(rect(210.0, 28.0, 350.0, 78.0));
                if cfg.shows(Load) {
                    l.load = Some(rect(352.0, 28.0, 430.0, 83.0));
                }
            }
            if rails {
                l.rails = Some(rect(210.0, 149.0, 430.0, 160.0));
            }
            let area = rect(210.0, if hero { 87.0 } else { 30.0 }, 430.0, if rails { 145.0 } else { 160.0 });
            let ms = side(!hero, true);
            let cols = if ms.len() > 6 || (hist && ms.len() > 3) { 4 } else { 3 };
            grid(&mut l, ms, area, hist, 28.0, cols);
            l.chips = chip_row(&faults, 16.0, 424.0, 166.0, 188.0, 6.0);
        }
        (Skin::Stealth, true) => {
            l.pins = Pins::V { bars: rect(14.0, 32.0, 198.0, 124.0), below: 155.0, gap: 10.0 };
            l.power = Some(rect(10.0, 166.0, 72.0, 188.0));
            l.status = Some(rect(76.0, 166.0, 202.0, 188.0));
        }
        (Skin::Harness, false) => {
            l.pins = Pins::H { area: rect(12.0, 31.0, 298.0, if rails { 145.0 } else { 157.0 }) };
            l.link = Some((15.5, 16.5));
            let mut top = 30.0;
            if hero {
                l.hero = Some(rect(310.0, 26.0, 428.0, 60.0));
                top = 66.0;
                if cfg.shows(Load) {
                    l.load = Some(rect(310.0, 60.0, 428.0, 72.0));
                    top = 76.0;
                }
            }
            if rails {
                l.rails = Some(rect(12.0, 149.0, 298.0, 160.0));
            }
            grid(&mut l, side(!hero, true), rect(310.0, top, 428.0, 160.0), hist, 15.0, 1);
            l.chips = chip_row(&faults, 12.0, 428.0, 166.0, 188.0, 5.0);
        }
        (Skin::Harness, true) => {
            l.pins = Pins::H { area: rect(12.0, 31.0, 298.0, 157.0) };
            l.power = Some(rect(12.0, 166.0, 80.0, 188.0));
            l.status = Some(rect(84.0, 166.0, 294.0, 188.0));
        }
        (Skin::Radar, minimal) => {
            let (cx, cy, r) = if minimal { (98.0, 86.0, 58.0) } else { (96.0, 98.0, 68.0) };
            l.pins = Pins::Radar { cx, cy, r };
            // Das Sechseck bleibt frei: bei wenig Last ist die Fläche
            // kleiner als jede Zahl in ihrer Mitte.
            if minimal {
                l.power = Some(rect(8.0, 168.0, 70.0, 188.0));
                l.status = Some(rect(74.0, 168.0, 188.0, 188.0));
                return l;
            }
            l.link = Some((199.5, 16.5));
            // Steckerleistung groß über den Kennzahlen, der Summenstrom
            // rechts daneben; ohne sie ist er eine Kennzahl wie die anderen.
            let sum = hero && cfg.shows(SumA);
            if hero {
                l.hero = Some(rect(196.0, 29.0, 340.0, 63.0));
            }
            if sum {
                l.sum = Some(rect(342.0, 29.0, 430.0, 63.0));
            }
            // Vier Statusfelder (Stecker 2 belegt) passen nur als 2 × 2.
            let chips_top = if faults.len() > 3 {
                l.chips = faults.iter().enumerate().map(|(i, f)| {
                    let (x, y) = (196.0 + (i % 2) as f32 * 119.0, 156.0 + (i / 2) as f32 * 17.0);
                    (*f, rect(x, y, x + 115.0, y + 15.0))
                }).collect();
                156.0
            } else {
                l.chips = chip_row(&faults, 196.0, 430.0, 166.0, 188.0, 4.0);
                166.0
            };
            if rails {
                l.rails = Some(rect(196.0, chips_top - 17.0, 430.0, chips_top - 6.0));
            }
            let ms = side(true, !hero);
            let cols = if ms.len() > 6 || (hist && ms.len() > 3) { 4 } else { 3 };
            let area = rect(196.0, if hero { 68.0 } else { 32.0 }, 430.0, chips_top - if rails { 21.0 } else { 6.0 });
            grid(&mut l, ms, area, hist, if hist { 30.0 } else { 52.0 }, cols);
        }
        (Skin::Strip, minimal) => {
            l.status = Some(rect(12.0, 13.0, 108.0, 35.0));
            l.pins = Pins::V { bars: rect(116.0, 8.0, 224.0, if nvis == 2 { 40.0 } else { 30.0 }), below: 42.0, gap: 6.0 };
            if hero {
                l.hero = Some(rect(230.0, 8.0, 302.0, 40.0));
            }
            if !minimal {
                // Die ersten drei eingeblendeten Kennzahlen in dieser Rangfolge
                let mut x = 306.0;
                for m in shown(&[MaxPin, Imbalance, PsuW, Temp, Eff, Fan, SumA, Load, GpuW]).into_iter().take(3) {
                    let cw = if m == MaxPin { 48.0 } else { 40.0 };
                    l.cells.push((m, rect(x, 8.0, x + cw, 40.0)));
                    x += cw;
                }
                l.cols = 0;
            }
        }
        (Skin::Classic, _) => {}
    }
    l
}

// ---------------------------------------------------------------- Bereiche

/// Bereich der Oberfläche unter einem Punkt.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Region {
    /// Pin eines Steckers
    Pin(usize, usize),
    /// Pin im Radar mit zwei Steckern: beide Werte
    PinBoth(usize),
    Limit,
    Warn,
    /// Mittelwert-Linie eines Steckers
    Mean(usize),
    Metric(Metric),
    Rail(usize),
    Chart,
    Chip(Fault),
    /// Sammelstatus
    Status,
    /// Steckerleistung der Minimalansicht
    Power,
    Link,
}

fn region_at(x: f32, y: f32, v: &View) -> Option<Region> {
    let d = data(v);
    let l = layout(v, d.nvis);
    let inside = |r: &R| (r.left..r.right).contains(&x) && (r.top..r.bottom).contains(&y);
    if let Some((f, _)) = l.chips.iter().find(|(_, r)| inside(r)) {
        return Some(Region::Chip(*f));
    }
    if l.status.as_ref().is_some_and(inside) {
        return Some(Region::Status);
    }
    if l.power.as_ref().is_some_and(inside) {
        return Some(Region::Power);
    }
    if l.link.is_some_and(|(cx, cy)| (x - cx).abs() <= 7.0 && (y - cy).abs() <= 7.0) {
        return Some(Region::Link);
    }
    // Die Verlaufskurve bleibt auch ohne aktuelle Daten erklärt.
    if l.chart.as_ref().is_some_and(inside) {
        return Some(Region::Chart);
    }
    let stats = d.stats.as_ref()?;
    for (r, m) in [(l.hero, Metric::ConnW), (l.load, Metric::Load), (l.sum, Metric::SumA)] {
        if r.as_ref().is_some_and(inside) {
            return Some(Region::Metric(m));
        }
    }
    if let Some(r) = pin_region(x, y, v, &l, stats, &d.vis[..d.nvis]) {
        return Some(r);
    }
    if let Some((m, _)) = l.cells.iter().find(|(_, r)| inside(r)) {
        return Some(Region::Metric(*m));
    }
    let r = l.rails.filter(inside)?;
    let f = (x - r.left) / (r.right - r.left);
    Some(Region::Rail(RAIL_SPLIT[1..].iter().position(|s| f < *s).unwrap_or(2)))
}

/// Pin, Grenz-, Warn- oder Mittelwert-Linie unter einem Punkt. Die Linien
/// haben Vorrang vor dem Pin darunter.
fn pin_region(x: f32, y: f32, v: &View, l: &Lay, stats: &[ConnectorStats; 2], vis: &[usize]) -> Option<Region> {
    let (cfg, lim) = (v.config, &v.config.limits);
    let fs = lim.full_scale_a;
    let frac = |a: f32| a.clamp(0.0, fs) / fs;
    let n = vis.len();
    let near = |pos: f32, at: f32| (pos - at).abs() <= 2.5;
    let warn = cfg.shows(Metric::WarnLine);
    let mean = |c: usize| (cfg.shows(Metric::MeanLine) && stats[c].active()).then(|| stats[c].sum_a / PINS as f32);
    match l.pins {
        Pins::V { bars, below, gap } => {
            if !(bars.left - 3.0..=bars.right + 3.0).contains(&x) || !(bars.top - 4.0..=below).contains(&y) {
                return None;
            }
            let y_of = |a: f32| bars.bottom - frac(a) * (bars.bottom - bars.top);
            let in_bars = (bars.top..=bars.bottom).contains(&y);
            if in_bars && near(y, y_of(lim.pin_limit_a)) {
                return Some(Region::Limit);
            }
            if warn && in_bars && near(y, y_of(lim.pin_warn_a)) {
                return Some(Region::Warn);
            }
            let gw = group_w(bars.left, bars.right, n, gap);
            let g = (((x - bars.left) / (gw + gap)).max(0.0) as usize).min(n - 1);
            let lx = x - bars.left - g as f32 * (gw + gap);
            if !(0.0..gw).contains(&lx) {
                return None;
            }
            let c = vis[g];
            if in_bars && mean(c).is_some_and(|m| near(y, y_of(m))) {
                return Some(Region::Mean(c));
            }
            Some(Region::Pin(c, ((lx / gw * PINS as f32) as usize).min(PINS - 1)))
        }
        Pins::H { area } => {
            if !(area.top..area.bottom).contains(&y) {
                return None;
            }
            let pin = (((y - area.top) / (area.bottom - area.top) * PINS as f32) as usize).min(PINS - 1);
            for (g, &c) in vis.iter().enumerate() {
                let (left, wl, wr, _, cr) = hgeom(area, n, g);
                if !(left..cr).contains(&x) {
                    continue;
                }
                let x_of = |a: f32| wl + frac(a) * (wr - wl);
                if near(x, x_of(lim.pin_limit_a)) {
                    return Some(Region::Limit);
                }
                if warn && near(x, x_of(lim.pin_warn_a)) {
                    return Some(Region::Warn);
                }
                if mean(c).is_some_and(|m| near(x, x_of(m))) {
                    return Some(Region::Mean(c));
                }
                return Some(Region::Pin(c, pin));
            }
            None
        }
        Pins::Radar { cx, cy, r } => {
            let (dx, dy) = (x - cx, y - cy);
            let dist = (dx * dx + dy * dy).sqrt();
            // Bis über die Beschriftung der Ecken hinaus
            if dist > r + 26.0 {
                return None;
            }
            // Winkel ab Pin 1 (oben) im Uhrzeigersinn; der Pin ist die
            // nächste Achse.
            let ang = dx.atan2(-dy).to_degrees().rem_euclid(360.0);
            let pin = (((ang + 30.0) / 60.0) as usize) % PINS;
            // Radius des Sechsecks durch diesen Punkt (Ecken auf den Achsen)
            let rel = ((ang - pin as f32 * 60.0 + 180.0).rem_euclid(360.0) - 180.0).abs();
            let hex = dist * (30.0 - rel).to_radians().cos() / 30f32.to_radians().cos();
            if near(hex, r * frac(lim.pin_limit_a)) {
                return Some(Region::Limit);
            }
            if warn && near(hex, r * frac(lim.pin_warn_a)) {
                return Some(Region::Warn);
            }
            if let Some(&c) = vis.iter().find(|&&c| mean(c).is_some_and(|m| near(hex, r * frac(m)))) {
                return Some(Region::Mean(c));
            }
            Some(if n == 2 { Region::PinBoth(pin) } else { Region::Pin(vis[0], pin) })
        }
    }
}

/// Tooltip für einen Punkt in Basiskoordinaten.
pub(super) fn hint_at(x: f32, y: f32, v: &View) -> Option<Hint> {
    let region = region_at(x, y, v)?;
    let d = data(v);
    let lim = &v.config.limits;
    let both = d.nvis == 2;
    Some(match region {
        Region::Chip(f) => chip_hint(v, f),
        Region::Status => min_chips_hint(v),
        Region::Power => min_power_hint(v),
        Region::Link => link_hint(v),
        Region::Chart => chart_hint(v),
        Region::Limit => limit_hint(lim),
        Region::Warn => warn_hint(lim),
        Region::Mean(c) => mean_hint(d.stats.as_ref()?, c, both, 3),
        Region::Pin(c, p) => pin_hint(v, d.stats.as_ref()?, c, p),
        Region::PinBoth(p) => {
            let stats = d.stats.as_ref()?;
            let (a, b) = (pin_hint(v, stats, 0, p), pin_hint(v, stats, 1, p));
            Hint { id: a.id, text: format!("{}\n{}", a.text, b.text) }
        }
        Region::Metric(m) => return metric_hint(v, m, both),
        Region::Rail(i) => rail_hint(i),
    })
}

/// Klick setzt gehaltene Alarme zurück: Statusfelder, Sammelstatus und
/// Verbindungspunkt.
pub(super) fn clears_at(x: f32, y: f32, v: &View) -> bool {
    matches!(region_at(x, y, v), Some(Region::Chip(_) | Region::Status | Region::Link))
}

// ---------------------------------------------------------------- Zeichnen

/// Deckend gemischte Farbe: `c` mit Anteil `a` über `bg`.
fn mix(c: u32, bg: u32, a: f32) -> u32 {
    let m = |sh: u32| {
        let (f, b) = (((c >> sh) & 0xFF) as f32, ((bg >> sh) & 0xFF) as f32);
        ((f * a + b * (1.0 - a)).round() as u32) << sh
    };
    m(16) | m(8) | m(0)
}

/// Farbe einer Peak-Marke: hell, im gelben/roten Bereich in Ampelfarbe.
fn peak_color(lim: &Limits, pk: f32) -> (u32, f32) {
    match lim.pin_level(pk) {
        0 => (TEXT2, 0.85),
        _ => (level_color(lim, pk), 1.0),
    }
}

impl Painter<'_> {
    fn st(&self, s: &str, f: SF, r: R, al: Align, c: u32) {
        self.text_i(s, f as usize, r, al, colorref(c, 1.0, 0));
    }

    fn sw(&self, s: &str, f: SF) -> f32 {
        self.text_width_i(s, f as usize)
    }

    /// Deckende Fläche über das ganze Fenster. Ohne Glättung, weil keine Kante
    /// zu sehen ist: mit Glättung kostet sie so viel wie viele Balken.
    fn fill_bg(&self, r: R, c: u32) {
        unsafe {
            GdipSetSmoothingMode(self.g, SmoothingModeNone);
            self.fill(r, c, 1.0);
            GdipSetSmoothingMode(self.g, SmoothingModeAntiAlias);
        }
    }

    fn dot(&self, x: f32, y: f32, r: f32, c: u32) {
        self.fill_round(rect(x - r, y - r, x + r, y + r), r, c, 1.0);
    }

    fn poly(&self, pts: &[PointF], c: u32, a: f32) {
        unsafe {
            self.pending.set(true);
            GdipSetSolidFillColor(self.brush, argb(c, a));
            GdipFillPolygon(self.g, self.brush as *mut GpBrush, pts.as_ptr(), pts.len() as i32, FillModeAlternate);
        }
    }

    /// Linienzug bzw. geschlossener Umriss mit Breite `w` (Basiseinheiten).
    fn stroke(&self, pts: &[PointF], closed: bool, c: u32, a: f32, w: f32) {
        unsafe {
            self.pending.set(true);
            GdipSetPenColor(self.pen, argb(c, a));
            GdipSetPenWidth(self.pen, w);
            if closed {
                GdipDrawPolygon(self.g, self.pen, pts.as_ptr(), pts.len() as i32);
            } else {
                GdipDrawLines(self.g, self.pen, pts.as_ptr(), pts.len() as i32);
            }
        }
    }

    /// Pinsel mit Farbverlauf über `span`; der Aufrufer gibt ihn frei.
    unsafe fn line_brush(&self, span: R, stops: &Stops, vertical: bool) -> Option<*mut GpLineGradient> {
        let n = stops.len().min(6);
        let (mut cols, mut pos) = ([0u32; 6], [0f32; 6]);
        for (i, (c, a, at)) in stops.iter().take(n).enumerate() {
            (cols[i], pos[i]) = (argb(*c, *a), *at);
        }
        let p1 = PointF { X: span.left, Y: span.top };
        let p2 = if vertical { PointF { X: span.left, Y: span.bottom } } else { PointF { X: span.right, Y: span.top } };
        let mut b: *mut GpLineGradient = std::ptr::null_mut();
        if n < 2 || GdipCreateLineBrush(&p1, &p2, cols[0], cols[n - 1], WrapModeTileFlipXY, &mut b).0 != 0 {
            return None;
        }
        GdipSetLinePresetBlend(b, cols.as_ptr(), pos.as_ptr(), n as i32);
        Some(b)
    }

    /// Füllt `r` mit dem Verlauf, der über `span` läuft (für Balken, die
    /// nur einen Teil des Verlaufs zeigen).
    fn grad(&self, r: R, span: R, stops: &Stops, vertical: bool) {
        unsafe {
            let Some(b) = self.line_brush(span, stops, vertical) else { return };
            self.pending.set(true);
            GdipFillRectangle(self.g, b as *mut GpBrush, r.left, r.top, r.right - r.left, r.bottom - r.top);
            GdipDeleteBrush(b as *mut GpBrush);
        }
    }

    fn grad_round(&self, r: R, rad: f32, stops: &Stops, vertical: bool) {
        let d = rad * 2.0;
        unsafe {
            let Some(b) = self.line_brush(r, stops, vertical) else { return };
            let p = self.path;
            GdipResetPath(p);
            GdipAddPathArc(p, r.left, r.top, d, d, 180.0, 90.0);
            GdipAddPathArc(p, r.right - d, r.top, d, d, 270.0, 90.0);
            GdipAddPathArc(p, r.right - d, r.bottom - d, d, d, 0.0, 90.0);
            GdipAddPathArc(p, r.left, r.bottom - d, d, d, 90.0, 90.0);
            GdipClosePathFigure(p);
            self.pending.set(true);
            GdipFillPath(self.g, b as *mut GpBrush, p);
            GdipDeleteBrush(b as *mut GpBrush);
        }
    }

    /// Senkrechte gestrichelte Linie (Mittelwert im Kabelbaum).
    fn vdashes(&self, x: f32, top: f32, bottom: f32) {
        let mut y = top;
        while y < bottom {
            self.fill(rect(x - 0.55, y, x + 0.55, (y + 3.0).min(bottom)), self.accent, 1.0);
            y += 5.0;
        }
    }
}

/// Zeichnet den Skin der Ansicht.
pub(super) fn draw(p: &Painter, v: &View) {
    let d = data(v);
    let l = layout(v, d.nvis);
    // Der Rahmen zeigt den Gesamtzustand: rot = elektrischer Alarm aktiv,
    // orange = Alarm gehalten oder nur die Verbindung fehlt, sonst
    // unauffällig. Rot bleibt den Alarmen am Stecker vorbehalten: ein noch
    // nicht gestartetes Afterburner ist kein Überstrom.
    let (active, latched) = min_state(v);
    let edge = if active.iter().any(|f| *f != Fault::NoData) {
        RED
    } else if !active.is_empty() || !latched.is_empty() {
        AMBER
    } else {
        EDGE
    };
    let calm = edge == EDGE;
    let all = rect(-40.0, -40.0, l.w + 40.0, l.h + 40.0);
    if v.skin == Skin::Harness {
        p.fill_bg(all, BG2);
        p.fill_round(rect(3.0, 3.0, l.w - 3.0, l.h - 3.0), 6.0, edge, 1.0);
        p.fill_round(rect(4.0, 4.0, l.w - 4.0, l.h - 4.0), 5.0, BG2, 1.0);
    } else {
        p.fill_bg(all, edge);
        let pts: Vec<PointF> = outline(v.skin, v.minimal, 1.0).into_iter().map(|(x, y)| PointF { X: x, Y: y }).collect();
        p.poly(&pts, BG2, 1.0);
        if calm {
            let line = rect(if v.skin == Skin::Radar { 9.0 } else { 1.0 }, 1.0, (l.w * 0.42).min(180.0), 2.6);
            p.grad(line, line, &SHEEN_FADE, false);
        }
    }

    let single = d.nvis == 1;
    match (v.skin, l.pins) {
        (Skin::Stealth, Pins::V { bars, gap, .. }) => {
            header(p, v, &d, 12.0, l.link, true);
            vbars(p, v, &d, bars, gap, VStyle { seg: true, values: Some((126.0, 140.0)), numbers: Some((141.0, 154.0)), legend: true, small: false });
        }
        (Skin::Strip, Pins::V { bars, gap, .. }) => {
            vbars(p, v, &d, bars, gap, VStyle { seg: false, values: single.then_some((31.0, 42.0)), numbers: None, legend: false, small: true });
        }
        (Skin::Harness, Pins::H { area }) => {
            header(p, v, &d, 12.0, l.link, single);
            hwires(p, v, &d, area, edge);
        }
        (Skin::Radar, Pins::Radar { cx, cy, r }) => {
            if !v.minimal {
                header(p, v, &d, 196.0, l.link, true);
            }
            radar(p, v, &d, cx, cy, r);
        }
        _ => {}
    }
    hero(p, v, &d, &l);
    cells(p, v, &d, &l);
    if let Some(r) = l.rails {
        rail_line(p, &d, r);
    }
    if let Some(r) = l.chart {
        chart(p, v, r);
    }
    chips(p, v, &l);
    nodata(p, v, &l);
}

/// Titelzeile: Verbindungspunkt, „12V-2x6“ und in der Ein-Stecker-Ansicht
/// der Stecker.
fn header(p: &Painter, v: &View, d: &Data, x: f32, link: Option<(f32, f32)>, title: bool) {
    let mut x = x;
    if let Some((cx, cy)) = link {
        let st = v.monitor.fault(Fault::NoData);
        // Grün = Daten kommen, orange gefüllt = Ausfall, orange Ring = war
        // unterbrochen (gehalten), blass = Alarm abgeschaltet.
        if !v.config.alarm(Fault::NoData).enabled {
            p.dot(cx, cy, 2.2, FAINT);
        } else if st.active {
            p.dot(cx, cy, 3.0, AMBER);
        } else if st.latched {
            p.dot(cx, cy, 3.2, AMBER);
            p.dot(cx, cy, 1.9, BG2);
        } else {
            p.dot(cx, cy, 2.4, GREEN);
        }
        x = cx + 6.5;
    }
    if !title {
        return;
    }
    let name = "12V-2x6";
    p.st(name, SF::Title, rect(x, 9.0, x + 90.0, 25.0), Align::Left, TEXT2);
    if d.nvis == 1 {
        let cx = x + p.sw(name, SF::Title) + 7.0;
        let conn = format!("{} {}", t().connector, d.vis[0] + 1).to_uppercase();
        p.st(&conn, SF::Lbl, rect(cx, 10.0, cx + 90.0, 25.0), Align::Left, DIM2);
    }
}

/// Darstellung der senkrechten Balken.
struct VStyle {
    /// In Segmente geteilt wie eine LED-Anzeige
    seg: bool,
    /// Zeile der Pinwerte (oben, unten)
    values: Option<(f32, f32)>,
    /// Zeile der Pinnummern bzw. der Steckernamen bei zwei Steckern
    numbers: Option<(f32, f32)>,
    /// Grenzwert als Legende in der Titelzeile
    legend: bool,
    /// Kleine Werte mit einer Nachkommastelle (Leiste)
    small: bool,
}

fn vbars(p: &Painter, v: &View, d: &Data, bars: R, gap: f32, s: VStyle) {
    let lim = &v.config.limits;
    let fs = lim.full_scale_a;
    let y_of = |a: f32| bars.bottom - (a.clamp(0.0, fs) / fs) * (bars.bottom - bars.top);
    let vis = &d.vis[..d.nvis];
    let compact = vis.len() == 2;
    let gw = group_w(bars.left, bars.right, vis.len(), gap);
    let step = gw / PINS as f32;
    let bw = step * if s.seg { 0.72 } else { 0.66 };
    let gx = |g: usize| bars.left + g as f32 * (gw + gap);
    let bx = |g: usize, pin: usize| gx(g) + pin as f32 * step + (step - bw) / 2.0;
    // Ein Pin ohne Wert (Quelle in Afterburner abgeschaltet) bekommt keinen
    // Balken, nicht 0 A.
    let val = |c: usize, pin: usize| d.stats.map(|st| st[c]).filter(|st| st.have[pin]).map(|st| st.pins[pin]);

    for (g, &c) in vis.iter().enumerate() {
        for pin in 0..PINS {
            let x = bx(g, pin);
            p.fill(rect(x, bars.top, x + bw, bars.bottom), TRACK2, 1.0);
            if let Some(a) = val(c, pin) {
                let y = y_of(a);
                if bars.bottom - y > 0.3 {
                    p.fill(rect(x, y, x + bw, bars.bottom), d.pin_color(lim, c, pin), 1.0);
                }
            }
        }
    }
    if s.seg {
        // Lücken über alle Balken hinweg statt einzelner Segmente: ein
        // Rechteck je Zeile.
        let mut y = bars.bottom - 4.0;
        while y > bars.top + 1.0 {
            p.fill(rect(bars.left - 1.0, y - 0.5, bars.right + 1.0, y + 0.5), BG2, 1.0);
            y -= 4.0;
        }
    }
    for (g, &c) in vis.iter().enumerate() {
        for pin in 0..PINS {
            let pk = v.monitor.peaks[c][pin];
            if pk > 0.05 {
                let (x, y) = (bx(g, pin), y_of(pk));
                let (pc, pa) = peak_color(lim, pk);
                p.fill(rect(x - 1.0, y - 0.6, x + bw + 1.0, y + 0.6), pc, pa);
            }
        }
        // Mittelwert-Linie je Steckergruppe, nur bei Strom
        if v.config.shows(Metric::MeanLine) {
            if let Some(st) = d.stats.map(|st| st[c]).filter(|st| st.active()) {
                let (l, r, y) = (gx(g) - 1.0, gx(g) + gw + 1.0, y_of(st.sum_a / PINS as f32));
                p.fill(rect(l, y - 1.3, r, y + 1.3), BG2, 0.75);
                p.dashes(l, r, y, 0.55);
            }
        }
    }
    // Rot-Grenze (Überstrom) und Gelb-Markierung (ausblendbar)
    let yl = y_of(lim.pin_limit_a);
    p.fill(rect(bars.left - 2.0, yl - 0.6, bars.right + 2.0, yl + 0.6), RED, 0.9);
    if v.config.shows(Metric::WarnLine) {
        let yw = y_of(lim.pin_warn_a);
        p.fill(rect(bars.left - 2.0, yw - 0.4, bars.right + 2.0, yw + 0.4), YELLOW, 0.55);
    }
    let lbl = format!("{} A", fixed(lim.pin_limit_a, 1));
    let legend = s.legend && !compact;
    if legend {
        let lw = p.sw(&lbl, SF::Lbl);
        p.fill(rect(bars.right - lw - 11.0, 16.4, bars.right - lw - 3.0, 17.6), RED, 0.9);
    }
    if let (true, Some((y0, _))) = (compact, s.numbers) {
        for g in 0..vis.len() {
            p.fill(rect(gx(g) + 1.0, y0 + 0.5, gx(g) + gw - 1.0, y0 + 1.0), LINE2, 1.0);
        }
    }

    // Texte zuletzt: jeder Wechsel von GDI+ zu GDI kostet einen Flush.
    if legend {
        p.st(&lbl, SF::Lbl, rect(bars.right - 60.0, 9.0, bars.right, 25.0), Align::Right, RED);
    }
    let small = compact || s.small;
    for (g, &c) in vis.iter().enumerate() {
        for pin in 0..PINS {
            let x = bx(g, pin);
            if let Some((y0, y1)) = s.values {
                let r = rect(x - 8.0, y0, x + bw + 8.0, y1);
                match val(c, pin) {
                    Some(a) => {
                        let font = if compact { SF::Narrow } else if small { SF::Tiny } else { SF::Pin };
                        p.st(&fixed(a, if small { 1 } else { 2 }), font, r, Align::Center, d.pin_color(lim, c, pin))
                    }
                    None => p.st("–", SF::Tiny, r, Align::Center, DIM2),
                }
            }
            if let (false, Some((y0, y1))) = (compact, s.numbers) {
                p.st(&format!("{}", pin + 1), SF::Lbl, rect(x - 6.0, y0, x + bw + 6.0, y1), Align::Center, DIM2);
            }
        }
        if let (true, Some((y0, y1))) = (compact, s.numbers) {
            let name = format!("{} {}", t().connector, c + 1);
            p.st(&name, SF::Lbl, rect(gx(g), y0 + 1.0, gx(g) + gw, y1), Align::Center, DIM2);
        }
    }
}

/// Kabelbaum: je Pin eine Ader, deren Füllung mit dem Strom wächst, und ein
/// Kontakt im Stecker mit dem Wert.
fn hwires(p: &Painter, v: &View, d: &Data, area: R, edge: u32) {
    let lim = &v.config.limits;
    let fs = lim.full_scale_a;
    let frac = |a: f32| a.clamp(0.0, fs) / fs;
    let vis = &d.vis[..d.nvis];
    let n = vis.len();
    let row_h = (area.bottom - area.top) / PINS as f32;
    let cy = |pin: usize| area.top + (pin as f32 + 0.5) * row_h;
    // halbe Höhe eines Kontakts
    let ch = (row_h / 2.0 - 1.5).min(8.0);
    let calm = edge == EDGE;
    let val = |c: usize, pin: usize| d.stats.map(|st| st[c]).filter(|st| st.have[pin]).map(|st| st.pins[pin]);

    for (g, &c) in vis.iter().enumerate() {
        let (_, wl, wr, cl, cr) = hgeom(area, n, g);
        // Steckergehäuse: Rahmen im Verlauf, im Alarm in der Zustandsfarbe
        let house = rect(cl - 4.0, area.top - 2.0, cr + 4.0, area.bottom + 2.0);
        if calm {
            p.grad_round(house, 6.0, &SHEEN, true);
        } else {
            p.fill_round(house, 6.0, edge, 1.0);
        }
        p.fill_round(rect(house.left + 1.0, house.top + 1.0, house.right - 1.0, house.bottom - 1.0), 5.0, BG2, 1.0);
        if n == 1 {
            // Rastnase
            let m = (area.top + area.bottom) / 2.0;
            p.fill_round(rect(house.right, m - 10.0, house.right + 4.0, m + 10.0), 1.5, if calm { VIOLET } else { edge }, 1.0);
        }
        for pin in 0..PINS {
            let y = cy(pin);
            p.fill_round(rect(wl, y - 2.0, wr, y + 2.0), 2.0, TRACK2, 1.0);
            let cell = rect(cl, y - ch, cr, y + ch);
            let inner = rect(cell.left + 0.8, cell.top + 0.8, cell.right - 0.8, cell.bottom - 0.8);
            match val(c, pin) {
                Some(a) => {
                    let col = d.pin_color(lim, c, pin);
                    let x = wl + frac(a) * (wr - wl);
                    if x - wl > 1.0 {
                        p.fill_round(rect(wl, y - 2.0, x, y + 2.0), 2.0, col, 1.0);
                    }
                    p.fill_round(cell, 3.0, col, 1.0);
                    p.fill_round(inner, 2.2, mix(col, BG2, 0.16), 1.0);
                }
                None => {
                    p.fill_round(cell, 3.0, LINE2, 1.0);
                    p.fill_round(inner, 2.2, BG2, 1.0);
                }
            }
            let pk = v.monitor.peaks[c][pin];
            if pk > 0.05 {
                let x = wl + frac(pk) * (wr - wl);
                let (pc, pa) = peak_color(lim, pk);
                p.fill(rect(x - 0.6, y - 4.5, x + 0.6, y + 4.5), pc, pa);
            }
        }
        if v.config.shows(Metric::MeanLine) {
            if let Some(st) = d.stats.map(|st| st[c]).filter(|st| st.active()) {
                p.vdashes(wl + frac(st.sum_a / PINS as f32) * (wr - wl), area.top, area.bottom);
            }
        }
        let xl = wl + frac(lim.pin_limit_a) * (wr - wl);
        p.fill(rect(xl - 0.6, area.top, xl + 0.6, area.bottom), RED, 0.9);
        if v.config.shows(Metric::WarnLine) {
            let xw = wl + frac(lim.pin_warn_a) * (wr - wl);
            p.fill(rect(xw - 0.4, area.top, xw + 0.4, area.bottom), YELLOW, 0.55);
        }
    }

    for (g, &c) in vis.iter().enumerate() {
        let (left, wl, wr, cl, cr) = hgeom(area, n, g);
        for pin in 0..PINS {
            let y = cy(pin);
            p.st(&format!("{}", pin + 1), SF::Lbl, rect(left, y - 7.0, wl - 4.0, y + 7.0), Align::Right, DIM2);
            let r = rect(cl, y - ch, cr, y + ch);
            match val(c, pin) {
                Some(a) => p.st(&fixed(a, if n == 2 { 1 } else { 2 }), if n == 2 { SF::Tiny } else { SF::Pin }, r, Align::Center, d.pin_color(lim, c, pin)),
                None => p.st("–", SF::Tiny, r, Align::Center, DIM2),
            }
        }
        if n == 2 {
            // Die Titelzeile gehört den beiden Steckern.
            let name = format!("{} {}", t().connector, c + 1).to_uppercase();
            p.st(&name, SF::Lbl, rect(wl, 10.0, cr, 25.0), Align::Center, DIM2);
        } else {
            let xl = wl + frac(lim.pin_limit_a) * (wr - wl);
            p.st(&format!("{} A", fixed(lim.pin_limit_a, 1)), SF::Lbl, rect(xl - 30.0, 14.0, xl + 30.0, 28.0), Align::Center, RED);
        }
    }
}

/// Hex-Radar: jede Achse ein Pin, die Fläche zeigt die Verteilung. In der
/// Mitte steht nichts, damit auch eine kleine Fläche lesbar bleibt. Bei
/// gleichmäßiger Last ist sie ein regelmäßiges Sechseck, Schieflast verzerrt
/// sie, Überstrom durchstößt den roten Grenzring. Bei zwei Steckern liegt
/// Stecker 2 als heller Umriss darüber.
fn radar(p: &Painter, v: &View, d: &Data, cx: f32, cy: f32, r: f32) {
    let lim = &v.config.limits;
    let fs = lim.full_scale_a;
    let frac = |a: f32| a.clamp(0.0, fs) / fs;
    let dir = |pin: usize| {
        let t = (-90.0 + 60.0 * pin as f32).to_radians();
        (t.cos(), t.sin())
    };
    let ax = |pin: usize, rad: f32| {
        let (ux, uy) = dir(pin);
        PointF { X: cx + ux * rad, Y: cy + uy * rad }
    };
    let hex = |rad: f32| -> [PointF; PINS] { std::array::from_fn(|i| ax(i, rad)) };
    let vis = &d.vis[..d.nvis];
    let both = vis.len() == 2;
    let stats = |c: usize| d.stats.map(|st| st[c]);

    p.poly(&hex(r), WELL, 1.0);
    p.stroke(&hex(r), true, EDGE, 1.0, 0.9);
    for k in [0.25, 0.5, 0.75] {
        p.stroke(&hex(r * k), true, LINE2, 0.8, 0.5);
    }
    for i in 0..PINS / 2 {
        p.stroke(&[ax(i, r), ax(i + 3, r)], false, LINE2, 0.8, 0.5);
    }
    for (g, &c) in vis.iter().enumerate() {
        let Some(st) = stats(c) else { continue };
        // Pins ohne Wert fehlen als Ecke.
        let mut pts = [PointF::default(); PINS];
        let mut k = 0;
        for pin in (0..PINS).filter(|pin| st.have[*pin]) {
            pts[k] = ax(pin, r * frac(st.pins[pin]));
            k += 1;
        }
        let col = if g == 1 { SOFT } else { level_color(lim, st.max_a) };
        if k >= 3 {
            if g == 0 {
                p.poly(&pts[..k], col, 0.2);
            }
            p.stroke(&pts[..k], true, col, 1.0, 1.7);
        } else if k == 2 {
            p.stroke(&pts[..2], false, col, 1.0, 1.7);
        }
    }
    if v.config.shows(Metric::MeanLine) {
        for st in vis.iter().filter_map(|&c| stats(c)).filter(|st| st.active()) {
            p.stroke(&hex(r * frac(st.sum_a / PINS as f32)), true, p.accent, 0.9, 0.6);
        }
    }
    if v.config.shows(Metric::WarnLine) {
        p.stroke(&hex(r * frac(lim.pin_warn_a)), true, YELLOW, 0.6, 0.6);
    }
    // Grenzring gestrichelt, damit er sich von einer roten Datenfläche abhebt
    unsafe {
        GdipSetPenDashStyle(p.pen, DashStyleDash);
    }
    p.stroke(&hex(r * frac(lim.pin_limit_a)), true, RED, 0.95, 1.0);
    unsafe {
        GdipSetPenDashStyle(p.pen, DashStyleSolid);
    }
    for &c in vis {
        for pin in 0..PINS {
            // Peak: kurzer Querstrich auf der Achse
            let pk = v.monitor.peaks[c][pin];
            if pk > 0.05 {
                let ((ux, uy), m) = (dir(pin), ax(pin, r * frac(pk)));
                let (pc, pa) = peak_color(lim, pk);
                p.stroke(&[PointF { X: m.X - uy * 3.0, Y: m.Y + ux * 3.0 }, PointF { X: m.X + uy * 3.0, Y: m.Y - ux * 3.0 }], false, pc, pa, 0.9);
            }
        }
    }
    for (g, &c) in vis.iter().enumerate() {
        let Some(st) = stats(c) else { continue };
        for pin in (0..PINS).filter(|pin| st.have[*pin]) {
            let m = ax(pin, r * frac(st.pins[pin]));
            if g == 1 {
                p.dot(m.X, m.Y, 2.8, SOFT);
                p.dot(m.X, m.Y, 1.8, pin_color(lim, &st, pin));
            } else {
                p.dot(m.X, m.Y, 2.4, pin_color(lim, &st, pin));
            }
        }
    }
    // Legende bei zwei Steckern: Kürzel wie in den Statusfeldern (S1/S2)
    let key = t().connector.chars().next().unwrap_or('C');
    let (lx, ly) = (cx - r - 16.0, 9.0);
    if both {
        let col = stats(vis[0]).map_or(GREEN, |st| level_color(lim, st.max_a));
        p.fill(rect(lx, ly + 4.0, lx + 7.0, ly + 5.4), col, 1.0);
        p.fill(rect(lx, ly + 13.0, lx + 7.0, ly + 14.4), SOFT, 1.0);
    }

    // Texte zuletzt
    let text = |c: usize, pin: usize, decimals: usize| match stats(c).filter(|st| st.have[pin]) {
        Some(st) => (fixed(st.pins[pin], decimals), pin_color(lim, &st, pin)),
        None => ("–".to_string(), DIM2),
    };
    for pin in 0..PINS {
        let m = ax(pin, r + 14.0);
        if both {
            for (g, &c) in vis.iter().enumerate() {
                let (txt, col) = text(c, pin, 1);
                let y0 = m.Y - 9.0 + g as f32 * 9.0;
                p.st(&txt, SF::Tiny, rect(m.X - 20.0, y0, m.X + 20.0, y0 + 9.0), Align::Center, col);
            }
        } else {
            // Pinnummer klein vor dem Wert, beides zusammen zentriert
            let num = format!("{}", pin + 1);
            let (txt, col) = text(vis[0], pin, 2);
            let (wn, wv) = (p.sw(&num, SF::Tiny), p.sw(&txt, SF::Pin));
            let left = m.X - (wn + 3.0 + wv) / 2.0;
            p.st(&num, SF::Tiny, rect(left, m.Y - 7.0, left + wn + 1.0, m.Y + 7.0), Align::Left, DIM2);
            p.st(&txt, SF::Pin, rect(left + wn + 3.0, m.Y - 7.0, left + wn + 4.0 + wv, m.Y + 7.0), Align::Left, col);
        }
    }
    if both {
        for (g, &c) in vis.iter().enumerate() {
            let y = ly + g as f32 * 9.0;
            p.st(&format!("{key}{}", c + 1), SF::Tiny, rect(lx + 10.0, y, lx + 40.0, y + 9.5), Align::Left, DIM2);
        }
    }
}

/// Steckerleistung (groß bzw. in der Minimalansicht), im Radar mit dem
/// Summenstrom daneben, und Auslastung mit Balken im Verlauf.
fn hero(p: &Painter, v: &View, d: &Data, l: &Lay) {
    let watts = d.sel.map(|s| s.watts);
    let load = l.load.and_then(|r| Some((r, metric_text(Metric::Load, v.config, d.snap, d.sel, d.nvis)?)));
    // Balken der Auslastung: Stealth über die ganze Spalte, Kabelbaum
    // neben dem Wert.
    if let Some((r, _)) = &load {
        let bar = if v.skin == Skin::Stealth { rect(210.0, r.bottom - 4.0, 430.0, r.bottom - 1.0) } else { rect(r.left, r.top + 4.5, r.right - 36.0, r.top + 7.5) };
        let part = d.sel.map_or(0.0, |s| (s.watts / (v.config.limits.connector_rated_w * d.nvis as f32)).clamp(0.0, 1.0));
        p.fill(bar, TRACK2, 1.0);
        if part > 0.0 {
            p.grad(rect(bar.left, bar.top, bar.left + (bar.right - bar.left) * part, bar.bottom), bar, &SHEEN, false);
        }
    }
    if let (Skin::Radar, Some(r)) = (v.skin, l.hero) {
        p.fill(rect(r.left, r.top - 1.0, 430.0, r.top - 0.5), LINE2, 1.0);
    }
    if let Some(r) = l.hero {
        match v.skin {
            Skin::Stealth | Skin::Harness | Skin::Radar => {
                let mut body = rect(r.left - 1.0, r.top, r.right, r.bottom);
                if v.skin == Skin::Stealth {
                    p.st(&t().lbl_power.to_uppercase(), SF::Lbl, rect(r.left, r.top + 1.0, r.right, r.top + 11.0), Align::Left, DIM2);
                    body.top += 11.0;
                }
                // Zahl groß, Einheit klein daneben und etwas tiefer
                let num = watts.map_or("–".to_string(), |w| fixed(w, 0));
                if watts.is_some() {
                    p.st(&num, SF::Hero, body, Align::Left, TEXT2);
                    let x = body.left + p.sw(&num, SF::Hero) + 5.0;
                    let mid = (body.top + body.bottom) / 2.0 + 6.0;
                    p.st("W", SF::Title, rect(x, mid - 8.0, x + 20.0, mid + 8.0), Align::Left, DIM2);
                } else {
                    p.st(&num, SF::Val, body, Align::Left, DIM2);
                }
            }
            _ => p.st(&opt(watts, 0, "W"), SF::Big, r, Align::Center, TEXT2),
        }
    }
    if let Some(r) = l.sum {
        p.st(&t().lbl_sum.to_uppercase(), SF::Lbl, rect(r.left, r.top + 2.0, r.right, r.top + 12.0), Align::Right, DIM2);
        p.st(&opt(d.sel.map(|s| s.sum_a), 1, "A"), SF::Val, rect(r.left, r.top + 13.0, r.right, r.bottom), Align::Right, TEXT2);
    }
    if let Some(r) = l.power {
        p.st(&opt(watts, 0, "W"), SF::Val, r, Align::Center, TEXT2);
    }
    if let Some((r, (label, value, level))) = load {
        let col = LEVEL[level.min(2) as usize];
        if v.skin == Skin::Stealth {
            p.st(&label.to_uppercase(), SF::Lbl, rect(r.left, r.top + 1.0, r.right, r.top + 11.0), Align::Right, DIM2);
            p.st(&value, SF::Val, rect(r.left, r.top + 16.0, r.right, r.top + 36.0), Align::Right, col);
        } else {
            p.st(&value, SF::Tiny, rect(r.right - 34.0, r.top, r.right, r.bottom), Align::Right, col);
        }
    }
}

/// Kennzahlen: Raster (Beschriftung über dem Wert), Liste (Beschriftung
/// links, Wert rechts) oder die Zellen der Leiste.
fn cells(p: &Painter, v: &View, d: &Data, l: &Lay) {
    if l.cols > 0 {
        for (_, r) in &l.cells {
            p.fill(rect(r.left, r.top, r.right - if l.cols > 1 { 5.0 } else { 0.0 }, r.top + 0.5), LINE2, 1.0);
        }
    }
    for (m, r) in &l.cells {
        let Some((label, value, level)) = metric_text(*m, v.config, d.snap, d.sel, d.nvis) else { continue };
        // Ohne Gruppenüberschriften braucht die Netzteil-Leistung ihren
        // eigenen Namen („Leistung“ ist die des Steckers).
        let label = if *m == Metric::PsuW { t().head_psu.to_string() } else { label.to_uppercase() };
        let (col, height) = (LEVEL[level.min(2) as usize], r.bottom - r.top);
        match l.cols {
            0 => {
                p.st(&label, SF::Tiny, rect(r.left, r.top + 2.0, r.right, r.top + 13.0), Align::Left, DIM2);
                p.st(&value, SF::Pin, rect(r.left, r.top + 13.0, r.right, r.top + 28.0), Align::Left, col);
            }
            1 => {
                p.st(&label, SF::Lbl, *r, Align::Left, DIM2);
                p.st(&value, if height >= 12.5 { SF::Pin } else { SF::Tiny }, *r, Align::Right, col);
            }
            cols => {
                p.st(&label, SF::Lbl, rect(r.left, r.top + 2.0, r.right, r.top + 11.0), Align::Left, DIM2);
                let font = if cols == 3 && height >= 24.0 { SF::Val } else { SF::Pin };
                p.st(&value, font, rect(r.left, r.top + 10.0, r.right, r.bottom.min(r.top + 28.0)), Align::Left, col);
            }
        }
    }
}

/// Die drei Spannungsschienen in einer Zeile: Spannung und Strom. Die
/// Schiene ergibt sich aus der Spannung, der Tooltip nennt sie.
fn rail_line(p: &Painter, d: &Data, r: R) {
    p.fill(rect(r.left, r.top - 2.5, r.right, r.top - 2.0), LINE2, 1.0);
    let g = |i: usize| d.snap.and_then(|s| s.get(i));
    let w = r.right - r.left;
    for (i, (vi, ai)) in [(idx::V12, idx::A12), (idx::V5, idx::A5), (idx::V33, idx::A33)].into_iter().enumerate() {
        let txt = match (g(vi), g(ai)) {
            (None, None) => format!("{} V –", short(RAIL_VOLTS[i])),
            (volts, amps) => format!("{} · {}", opt(volts, 2, "V"), opt(amps, 1, "A")),
        };
        let al = [Align::Left, Align::Center, Align::Right][i];
        p.st(&txt, SF::Tiny, rect(r.left + w * RAIL_SPLIT[i], r.top, r.left + w * RAIL_SPLIT[i + 1], r.bottom), al, SOFT);
    }
}

/// Verlaufskurve, bei genug Höhe mit Überschrift; die Kurve selbst
/// zeichnet `draw_history`.
fn chart(p: &Painter, v: &View, r: R) {
    let head = r.bottom - r.top >= 44.0;
    if head {
        p.st(t().head_hist, SF::Lbl, rect(r.left, r.top + 1.0, r.right, r.top + 11.0), Align::Left, DIM2);
    }
    let top = r.top + if head { 13.0 } else { 4.0 };
    unsafe {
        // Die Skins verstellen den Stift.
        GdipSetPenColor(p.pen, argb(p.accent, 1.0));
        GdipSetPenWidth(p.pen, 1.1);
    }
    // `draw_history` rückt seine Zeichenfläche ein (siehe `chart_plot`).
    p.draw_history(rect(r.left - 9.0, top - 6.0, r.right + 8.0, r.bottom + 4.0), &v.monitor.history);
}

/// Form der Statusfelder je Skin.
#[derive(Clone, Copy)]
enum Shape {
    /// Parallelogramm (Stealth, Leiste)
    Skew,
    /// abgerundet (Kabelbaum)
    Round,
    /// spitze Enden wie ein gestrecktes Sechseck (Radar)
    Cut,
}

/// Passt der Statuspunkt neben die Beschriftung?
fn dot_fits(p: &Painter, label: &str, r: &R) -> bool {
    p.sw(label, SF::Chip) + 9.0 + 12.0 <= r.right - r.left
}

/// Zeichnet ein Statusfeld; `dot`: Punkt im Ruhezustand (grün = in
/// Ordnung, hohl und grau = nicht ausgewertet).
fn chip(p: &Painter, shape: Shape, r: R, label: &str, state: Chip, dot: bool) {
    let fill = |i: f32, c: u32| {
        let (l, t, rr, b, m) = (r.left, r.top + i, r.right, r.bottom - i, (r.top + r.bottom) / 2.0);
        match shape {
            Shape::Round => p.fill_round(rect(l + i, t, rr - i, b), 4.0 - i, c, 1.0),
            Shape::Skew => p.poly(&[PointF { X: l + 5.0 + i, Y: t }, PointF { X: rr - i, Y: t }, PointF { X: rr - 5.0 - i, Y: b }, PointF { X: l + i, Y: b }], c, 1.0),
            Shape::Cut => {
                let (k, e) = (5.0 + i * 0.4, i * 1.4);
                p.poly(&[PointF { X: l + k, Y: t }, PointF { X: rr - k, Y: t }, PointF { X: rr - e, Y: m }, PointF { X: rr - k, Y: b }, PointF { X: l + k, Y: b }, PointF { X: l + e, Y: m }], c, 1.0)
            }
        }
    };
    match state {
        Chip::Active => {
            fill(0.0, RED);
            p.st(label, SF::Chip, r, Align::Center, BG2);
        }
        Chip::Lost => {
            fill(0.0, AMBER);
            p.st(label, SF::Chip, r, Align::Center, BG2);
        }
        Chip::Latched => {
            fill(0.0, AMBER);
            fill(1.2, BG2);
            p.st(label, SF::Chip, r, Align::Center, AMBER);
        }
        Chip::Off => {
            // nur blass, ohne Statuspunkt
            fill(0.0, IDLE);
            p.st(label, SF::Chip, r, Align::Center, FAINT);
        }
        Chip::Unknown | Chip::Ok => {
            fill(0.0, IDLE);
            // Punkt und Text gemeinsam zentriert
            if dot {
                let x = (r.left + r.right - (p.sw(label, SF::Chip) + 9.0)) / 2.0;
                let m = (r.top + r.bottom) / 2.0;
                if state == Chip::Ok {
                    p.dot(x + 2.0, m, 2.0, GREEN);
                } else {
                    p.dot(x + 2.0, m, 2.5, DIM2);
                    p.dot(x + 2.0, m, 1.3, IDLE);
                }
                p.st(label, SF::Chip, rect(x + 9.0, r.top, r.right, r.bottom), Align::Left, DIM2);
            } else {
                p.st(label, SF::Chip, r, Align::Center, DIM2);
            }
        }
    }
}

fn chips(p: &Painter, v: &View, l: &Lay) {
    let shape = match v.skin {
        Skin::Harness => Shape::Round,
        Skin::Radar => Shape::Cut,
        _ => Shape::Skew,
    };
    // In schmalen Feldern entfällt der Punkt, dann aber in der ganzen Zeile.
    let dots = l.chips.iter().all(|(f, r)| dot_fits(p, t().chips[*f as usize], r));
    for (f, r) in &l.chips {
        chip(p, shape, *r, t().chips[*f as usize], v.monitor.chip(v.config, *f), dots);
    }
    if let Some(r) = l.status {
        // Sammelstatus wie in der klassischen Minimalansicht: erster Alarm,
        // weitere als „+N“; die Verbindung gehört dazu.
        let (state, label) = overall(v);
        chip(p, shape, r, &label, state, dot_fits(p, &label, &r));
    }
}

/// Fläche des Hinweises bei fehlenden Daten: über den Pins, in der Leiste
/// über Balken und Leistung.
fn nodata_rect(v: &View, l: &Lay) -> R {
    match l.pins {
        Pins::V { .. } if v.skin == Skin::Strip => rect(112.0, 4.0, 304.0, 44.0),
        Pins::V { bars, .. } => rect(bars.left, 58.0, bars.right, 108.0),
        Pins::H { area } => rect(area.left + 28.0, 64.0, area.right - 28.0, 114.0),
        Pins::Radar { cx, cy, .. } => rect(cx - 84.0, cy - 25.0, cx + 84.0, cy + 25.0),
    }
}

fn nodata(p: &Painter, v: &View, l: &Lay) {
    let Some((l1, l2)) = nodata_text(v) else { return };
    let r = nodata_rect(v, l);
    let m = (r.top + r.bottom) / 2.0;
    p.fill_round(r, 5.0, BG2, 0.9);
    p.st(&l1, SF::Msg, rect(r.left, m - 19.0, r.right, m + 1.0), Align::Center, AMBER);
    p.st(l2, SF::Lbl, rect(r.left, m + 2.0, r.right, m + 18.0), Align::Center, DIM2);
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEW: [Skin; 4] = [Skin::Stealth, Skin::Harness, Skin::Radar, Skin::Strip];

    /// Stecker 1 mit 6,0 … 6,5 A, Stecker 2 mit `second` A je Pin.
    fn snapshot(second: f32) -> PsuSnapshot {
        let mut s = PsuSnapshot::default();
        for p in 0..PINS {
            s.vals[idx::PIN0 + p] = Some(6.0 + p as f32 * 0.1);
            s.vals[idx::PIN0 + PINS + p] = Some(second);
        }
        s.vals[idx::V12] = Some(12.0);
        s
    }

    fn view<'a>(reading: &'a Reading, mon: &'a Monitor, cfg: &'a Config, skin: Skin, minimal: bool) -> View<'a> {
        View { reading, monitor: mon, config: cfg, source_name: "Test", now_ms: 0, mean_legend: None, minimal, skin }
    }

    fn overlap(a: &R, b: &R) -> bool {
        a.left < b.right - 0.01 && b.left < a.right - 0.01 && a.top < b.bottom - 0.01 && b.top < a.bottom - 0.01
    }

    /// Alle Flächen liegen im Fenster und überdecken sich nicht, in jeder
    /// Ansicht, mit einem und zwei Steckern und mit allen bzw. keinen
    /// eingeblendeten Kennzahlen.
    #[test]
    fn layouts_stay_inside_the_window() {
        let all = Config { show: [true; METRIC_COUNT], ..Config::default() };
        let mut no_hist = all;
        no_hist.show[Metric::History as usize] = false;
        let none = Config { show: [false; METRIC_COUNT], ..Config::default() };
        for cfg in [Config::default(), all, no_hist, none] {
            for second in [0.0, 3.0] {
                let mut mon = Monitor::default();
                let reading = Reading::Data(snapshot(second));
                mon.update(Some(&snapshot(second)), &cfg);
                for (skin, minimal) in NEW.into_iter().flat_map(|s| [(s, false), (s, true)]) {
                    let v = view(&reading, &mon, &cfg, skin, minimal);
                    let d = data(&v);
                    assert_eq!(d.nvis, if second > 0.0 { 2 } else { 1 });
                    let l = layout(&v, d.nvis);
                    let what = format!("{skin:?} minimal={minimal} second={second} show={:?}", cfg.show);
                    assert_eq!((l.w, l.h), base_size(skin, minimal));
                    let pins = match l.pins {
                        Pins::V { bars, below, .. } => rect(bars.left, bars.top, bars.right, below),
                        Pins::H { area } => area,
                        // samt Beschriftung der Ecken
                        Pins::Radar { cx, cy, r } => rect(cx - r - 20.0, cy - r - 21.0, cx + r + 20.0, cy + r + 21.0),
                    };
                    // Flächen, die sich gegenseitig nicht überdecken dürfen
                    let mut flat: Vec<R> = l.cells.iter().map(|c| c.1).chain(l.chips.iter().map(|c| c.1)).collect();
                    flat.extend([l.hero, l.load, l.sum, l.rails, l.chart, l.status, l.power].into_iter().flatten());
                    flat.push(pins);
                    for (i, a) in flat.iter().enumerate() {
                        assert!(flat[i + 1..].iter().all(|b| !overlap(a, b)), "Überdeckung: {what}");
                    }
                    for r in &flat {
                        let ok = r.left >= 4.0 && r.top >= 4.0 && r.right <= l.w - 4.0 && r.bottom <= l.h - 4.0 && r.right > r.left && r.bottom > r.top;
                        assert!(ok, "außerhalb ({}, {}, {}, {}): {what}", r.left, r.top, r.right, r.bottom);
                    }
                    // Zeilen bleiben hoch genug für ihre Schrift, die Kurve
                    // für ihre Zeichenfläche.
                    assert!(l.cells.iter().all(|(_, r)| r.bottom - r.top >= 10.0), "Zelle zu flach: {what}");
                    assert!(l.chart.is_none_or(|r| r.bottom - r.top >= 30.0), "Kurve zu flach: {what}");
                    assert_eq!(l.chart.is_some(), cfg.shows(Metric::History) && !minimal && skin != Skin::Strip, "{what}");
                    if let Some((cx, cy)) = l.link {
                        assert!(flat.iter().all(|r| !overlap(r, &rect(cx - 7.0, cy - 7.0, cx + 7.0, cy + 7.0))), "Verbindungspunkt: {what}");
                    }
                }
            }
        }
    }

    #[test]
    fn regions_and_hints() {
        i18n::set_lang(i18n::Lang::De);
        let cfg = Config::default();
        let mut mon = Monitor::default();
        let reading = Reading::Data(snapshot(0.0));
        mon.update(Some(&snapshot(0.0)), &cfg);
        let id = |x: f32, y: f32, v: &View| super::super::hint_at(x, y, v).map(|h| h.id);
        let metric = |m: Metric| Some(200 + m as u32);
        let fault = |f: Fault| Some(300 + f as u32);

        // Stealth: Balken, Linien, Kennzahlen, Schienen, Statusfelder
        let v = view(&reading, &mon, &cfg, Skin::Stealth, false);
        let h = super::super::hint_at(90.0, 100.0, &v).unwrap();
        assert_eq!(h.id, 102);
        assert!(h.text.contains("Pin 3") && h.text.contains("6,20 A"), "{}", h.text);
        assert_eq!(id(90.0, 150.0, &v), Some(102)); // Pinnummer
        assert_eq!(id(90.0, 124.0 - 9.2 / 12.0 * 92.0, &v), Some(1));
        assert_eq!(id(90.0, 124.0 - 8.5 / 12.0 * 92.0, &v), Some(2));
        assert_eq!(id(250.0, 60.0, &v), metric(Metric::ConnW));
        // Standard: sieben Kennzahlen in vier Spalten
        assert_eq!(id(215.0, 95.0, &v), metric(Metric::SumA));
        assert!(super::super::hint_at(270.0, 95.0, &v).unwrap().text.contains("P3 = Pin 3"));
        assert_eq!(id(420.0, 95.0, &v), metric(Metric::PsuW));
        assert_eq!(id(325.0, 125.0, &v), metric(Metric::Fan));
        assert_eq!([220.0, 300.0, 420.0].map(|x| id(x, 155.0, &v)), [Some(220), Some(221), Some(222)]);
        assert_eq!(id(60.0, 177.0, &v), fault(Fault::Alarm1));
        assert_eq!(id(400.0, 177.0, &v), fault(Fault::Imbalance));
        let link = super::super::hint_at(15.5, 16.5, &v).unwrap();
        assert_eq!((link.id, link.text.as_str()), (304, "Verbindung: Netzteil-Daten kommen von Test"));
        // Klick setzt zurück: Statusfelder und Verbindungspunkt, sonst nichts
        assert!(clears_at(60.0, 177.0, &v) && clears_at(15.5, 16.5, &v));
        assert!(!clears_at(90.0, 100.0, &v) && !clears_at(250.0, 60.0, &v) && !clears_at(300.0, 20.0, &v));
        assert_eq!(id(204.0, 100.0, &v), None);
        // Mittelwert-Linie nur eingeblendet
        let mut mean = cfg;
        mean.show[Metric::MeanLine as usize] = true;
        let y_mean = 124.0 - 6.25 / 12.0 * 92.0;
        assert_eq!(id(90.0, y_mean, &v), Some(102));
        assert_eq!(id(90.0, y_mean, &view(&reading, &mon, &mean, Skin::Stealth, false)), Some(3));

        // Kabelbaum: Zeile = Pin, Grenzlinie senkrecht, Kontakt gehört zum Pin
        let v = view(&reading, &mon, &cfg, Skin::Harness, false);
        assert_eq!(id(100.0, 78.0, &v), Some(102));
        assert_eq!(id(260.0, 78.0, &v), Some(102));
        assert_eq!(id(24.0 + 9.2 / 12.0 * 208.0, 78.0, &v), Some(1));
        assert_eq!(id(350.0, 70.0, &v), metric(Metric::SumA));
        assert_eq!(id(100.0, 155.0, &v), Some(220));
        assert!(clears_at(100.0, 177.0, &v) && !clears_at(100.0, 78.0, &v));

        // Radar: Ecke mit Beschriftung, Grenzring; die Mitte gehört den
        // Pins, Leistung und Summenstrom stehen rechts über den Kennzahlen
        let v = view(&reading, &mon, &cfg, Skin::Radar, false);
        assert_eq!(id(96.0, 80.0, &v), Some(100));
        assert_eq!(id(230.0, 45.0, &v), metric(Metric::ConnW));
        assert_eq!(id(400.0, 45.0, &v), metric(Metric::SumA));
        assert_eq!(id(167.0, 139.0, &v), Some(102));
        // ohne große Leistung ist der Summenstrom eine Kennzahl im Raster
        let mut no_hero = cfg;
        no_hero.show[Metric::ConnW as usize] = false;
        let vn = view(&reading, &mon, &no_hero, Skin::Radar, false);
        assert_eq!((id(230.0, 45.0, &vn), id(320.0, 45.0, &vn)), (metric(Metric::SumA), metric(Metric::Imbalance)));
        assert_eq!(id(96.0, 98.0 - 9.2 / 12.0 * 68.0, &v), Some(1));
        // auch auf der Kante zwischen zwei Achsen (Apothem)
        assert_eq!(id(96.0 + 9.2 / 12.0 * 68.0 * 0.866, 98.0, &v), Some(1));
        assert_eq!(id(190.0, 190.0, &v), None);
        assert_eq!(id(230.0, 80.0, &v), metric(Metric::MaxPin));
        assert_eq!(id(199.5, 16.5, &v), fault(Fault::NoData));
        // zwei Stecker: beide Werte in einem Tooltip
        let two = Reading::Data(snapshot(3.0));
        let both = super::super::hint_at(167.0, 139.0, &view(&two, &mon, &cfg, Skin::Radar, false)).unwrap();
        assert!(both.text.contains("Stecker 1") && both.text.contains("Stecker 2") && both.text.contains("3,00 A"), "{}", both.text);

        // Leiste: Sammelstatus, Balken, Leistung, drei Kennzahlen
        let v = view(&reading, &mon, &cfg, Skin::Strip, false);
        assert_eq!(id(60.0, 24.0, &v), Some(350));
        assert!(clears_at(60.0, 24.0, &v) && !clears_at(161.0, 20.0, &v));
        assert_eq!(id(161.0, 20.0, &v), Some(102));
        assert_eq!(id(260.0, 24.0, &v), metric(Metric::ConnW));
        assert_eq!([320.0, 360.0, 400.0].map(|x| id(x, 24.0, &v)), [metric(Metric::MaxPin), metric(Metric::Imbalance), metric(Metric::PsuW)]);
        assert_eq!(id(320.0, 24.0, &view(&reading, &mon, &cfg, Skin::Strip, true)), None);

        // Minimalansicht: Leistung links, Sammelstatus mit allen Fehlerarten
        let v = view(&reading, &mon, &cfg, Skin::Stealth, true);
        assert_eq!((id(30.0, 177.0, &v), id(140.0, 177.0, &v)), (Some(351), Some(350)));
        assert!(clears_at(140.0, 177.0, &v) && !clears_at(30.0, 177.0, &v));
        let v = view(&reading, &mon, &cfg, Skin::Radar, true);
        assert_eq!((id(30.0, 178.0, &v), id(120.0, 178.0, &v)), (Some(351), Some(350)));

        // ohne Daten bleiben nur Status und Verbindung
        let off = Reading::Offline;
        for skin in NEW {
            let v = view(&off, &mon, &cfg, skin, false);
            assert_eq!(id(if skin == Skin::Strip { 161.0 } else { 90.0 }, if skin == Skin::Strip { 20.0 } else { 100.0 }, &v), None, "{skin:?}");
        }
        assert_eq!(id(60.0, 177.0, &view(&off, &mon, &cfg, Skin::Stealth, false)), fault(Fault::Alarm1));
    }

    /// Die Fensterknöpfe liegen in jedem Skin im Fenster, auch unter der
    /// abgeschrägten Ecke oben rechts.
    #[test]
    fn window_buttons_inside_the_outline() {
        for (skin, minimal) in SKINS.into_iter().flat_map(|s| [(s, false), (s, true)]) {
            let (w, h) = base_size(skin, minimal);
            let (first, last) = (button_rect(WinButton::View, skin, minimal), button_rect(WinButton::Close, skin, minimal));
            // Unterlage wie in `draw_buttons`
            let (l, t, r, b) = (first.left - 5.0, first.top - 2.0, last.right + 3.0, last.bottom + 2.0);
            assert!(l >= 4.0 && t >= 2.0 && r <= w - 3.0 && b <= h - 3.0, "{skin:?} {minimal}");
            // Die Schräge läuft von (w − c, 0) nach (w, c); der Rahmen ist 1 breit.
            assert!(r - (w - chamfer(skin)) + 1.5 <= t, "{skin:?} {minimal}");
            assert_eq!(button_at((last.left + last.right) / 2.0, (last.top + last.bottom) / 2.0, skin, minimal), Some(WinButton::Close));
            assert_eq!(button_at(first.left + 1.0, first.top + 1.0, skin, minimal), Some(WinButton::View));
        }
        // Umriss: Ecken in der Reihenfolge des Uhrzeigersinns, im Fenster
        for (skin, minimal) in NEW.into_iter().flat_map(|s| [(s, false), (s, true)]) {
            let (w, h) = base_size(skin, minimal);
            let pts = outline(skin, minimal, 0.0);
            assert_eq!(pts.is_empty(), skin == Skin::Harness);
            assert!(pts.iter().all(|(x, y)| (0.0..=w).contains(x) && (0.0..=h).contains(y)));
            assert!(outline(skin, minimal, 1.0).iter().all(|(x, y)| (1.0..=w - 1.0).contains(x) && (1.0..=h - 1.0).contains(y)));
        }
        assert!(window_shape(Skin::Classic, false).is_empty());
    }

    /// Texte passen mit der echten Schrift gemessen in ihre Flächen, auf
    /// Deutsch und Englisch.
    #[test]
    fn texts_fit() {
        unsafe {
            let dc = CreateCompatibleDC(None);
            assert!(!dc.is_invalid());
            let px = 4.0; // Pixel je Basiseinheit, genug Auflösung zum Messen
            let width = |s: &str, f: SF| {
                let (size, weight, italic, narrow) = FONTS[f as usize];
                let face = if narrow { w!("Bahnschrift Condensed") } else { w!("Bahnschrift") };
                let font = CreateFontW(-((size * px).round() as i32), 0, 0, 0, weight, italic as u32, 0, 0, 1, 0, 0, 5, 0, face);
                let old = SelectObject(dc, font);
                let w: Vec<u16> = s.encode_utf16().collect();
                let mut sz = SIZE::default();
                let _ = GetTextExtentPoint32W(dc, &w, &mut sz);
                SelectObject(dc, old);
                let _ = DeleteObject(font);
                sz.cx as f32 / px
            };
            let cfg = Config { show: [true; METRIC_COUNT], ..Config::default() };
            let mut mon = Monitor::default();
            let reading = Reading::Data(snapshot(3.0));
            mon.update(Some(&snapshot(3.0)), &cfg);
            let off = Reading::Offline;
            for lang in [i18n::Lang::De, i18n::Lang::En] {
                i18n::set_lang(lang);
                let tx = t();
                for skin in NEW {
                    // Vier Statusfelder (zwei Stecker): Beschriftung samt
                    // schräger bzw. spitzer Enden
                    let v = view(&reading, &mon, &cfg, skin, false);
                    let l = layout(&v, 2);
                    for (f, r) in &l.chips {
                        let w = width(tx.chips[*f as usize], SF::Chip);
                        assert!(w + 12.0 <= r.right - r.left, "{skin:?}: Statusfeld {} zu breit ({w})", tx.chips[*f as usize]);
                    }
                    // Sammelstatus: längster Name mit „+N“
                    for minimal in [false, true] {
                        let l = layout(&view(&reading, &mon, &cfg, skin, minimal), 2);
                        if let Some(r) = l.status {
                            let longest = tx.chips.iter().chain([&tx.chip_ok, &tx.chip_nodata]).map(|c| width(&format!("{c} +4"), SF::Chip)).fold(0.0, f32::max);
                            assert!(longest + 12.0 <= r.right - r.left, "{skin:?} minimal={minimal}: Sammelstatus zu breit ({longest})");
                        }
                        if let Some(r) = l.power {
                            assert!(width("1300 W", SF::Val) + 4.0 <= r.right - r.left, "{skin:?}");
                        }
                    }
                    // Hinweis bei fehlenden Daten
                    for minimal in [false, true] {
                        let v = view(&off, &mon, &cfg, skin, minimal);
                        let r = nodata_rect(&v, &layout(&v, 1));
                        for s in [i18n::not_running("Afterburner"), i18n::not_responding("Afterburner"), tx.no_psu.to_string(), tx.no_values.to_string()] {
                            assert!(width(&s, SF::Msg) + 8.0 <= r.right - r.left, "{skin:?} minimal={minimal}: Hinweis {s} zu breit");
                        }
                        for s in [tx.waiting, tx.frozen, tx.enable_plugin, tx.check_psu] {
                            assert!(width(s, SF::Lbl) + 8.0 <= r.right - r.left, "{skin:?} minimal={minimal}: Hinweis {s} zu breit");
                        }
                    }
                    // Kennzahlen: Beschriftung und längster Wert je Zelle
                    for hist in [false, true] {
                        let mut c = cfg;
                        c.show[Metric::History as usize] = hist;
                        let l = layout(&view(&reading, &mon, &c, skin, false), 2);
                        for (m, r) in &l.cells {
                            let (label, _, _) = metric_text(*m, &c, None, None, 2).unwrap();
                            let label = if *m == Metric::PsuW { tx.head_psu.to_string() } else { label.to_uppercase() };
                            let value = match m {
                                Metric::MaxPin => format!("{} A 1.3", fixed(10.1, 1)),
                                Metric::SumA => format!("{} A", fixed(101.3, 1)),
                                Metric::Imbalance | Metric::Load => "100 %".to_string(),
                                Metric::Eff => format!("{} %", fixed(92.7, 1)),
                                Metric::Temp => "51 °C".to_string(),
                                Metric::Fan => "1254 rpm".to_string(),
                                _ => "1300 W".to_string(),
                            };
                            let (cw, height) = (r.right - r.left, r.bottom - r.top);
                            let (lf, vf, sum) = match l.cols {
                                0 => (SF::Tiny, SF::Pin, false),
                                1 => (SF::Lbl, if height >= 12.5 { SF::Pin } else { SF::Tiny }, true),
                                cols => (SF::Lbl, if cols == 3 && height >= 24.0 { SF::Val } else { SF::Pin }, false),
                            };
                            let (lw, vw) = (width(&label, lf), width(&value, vf));
                            let need = if sum { lw + vw + 4.0 } else { lw.max(vw) + 1.0 };
                            assert!(need <= cw, "{skin:?} hist={hist}: {label} / {value} zu breit ({lw}, {vw}) für {cw}");
                        }
                        if let Some(r) = l.rails {
                            let w = r.right - r.left;
                            let texts = [(fixed(12.05, 2), fixed(108.3, 1)), (fixed(5.04, 2), fixed(12.3, 1)), (fixed(3.32, 2), fixed(12.3, 1))];
                            for (i, (volts, amps)) in texts.iter().enumerate() {
                                let tw = width(&format!("{volts} V · {amps} A"), SF::Tiny);
                                assert!(tw + 2.0 <= w * (RAIL_SPLIT[i + 1] - RAIL_SPLIT[i]), "{skin:?}: Schiene {i} zu breit ({tw})");
                            }
                        }
                    }
                }
                // Steckerleistung: groß mit Einheit daneben bzw. in einem Stück
                let big = width("1300", SF::Hero) + 5.0 + width("W", SF::Title);
                for skin in [Skin::Stealth, Skin::Harness, Skin::Radar] {
                    let r = layout(&view(&reading, &mon, &cfg, skin, false), 2).hero.unwrap();
                    assert!(big <= r.right - r.left, "{skin:?}: Leistung zu breit ({big})");
                }
                let r = layout(&view(&reading, &mon, &cfg, Skin::Strip, false), 2).hero.unwrap();
                assert!(width("1300 W", SF::Big) <= r.right - r.left);
                // Summenstrom neben der Leistung im Radar
                let r = layout(&view(&reading, &mon, &cfg, Skin::Radar, false), 2).sum.unwrap();
                let sum = width(&format!("{} A", fixed(101.3, 1)), SF::Val).max(width(&tx.lbl_sum.to_uppercase(), SF::Lbl));
                assert!(sum <= r.right - r.left, "Summenstrom zu breit ({sum})");
                // Pinwerte: zwei Stecker nebeneinander (schmale Schrift),
                // Kontakte des Kabelbaums, Ecken des Radars
                let value = fixed(10.14, 1);
                for (skin, x0, x1, gap) in [(Skin::Stealth, 14.0, 198.0, 10.0), (Skin::Strip, 116.0, 224.0, 6.0)] {
                    if skin == Skin::Stealth {
                        assert!(width(&value, SF::Narrow) <= group_w(x0, x1, 2, gap) / PINS as f32, "{skin:?}");
                    }
                    let single = if skin == Skin::Strip { (fixed(10.14, 1), SF::Tiny) } else { (fixed(10.14, 2), SF::Pin) };
                    assert!(width(&single.0, single.1) <= group_w(x0, x1, 1, gap) / PINS as f32, "{skin:?}");
                }
                assert!(width(&fixed(10.14, 2), SF::Pin) + 4.0 <= 48.0 && width(&value, SF::Tiny) + 4.0 <= 34.0);
                assert!(width("6", SF::Tiny) + 3.0 + width(&fixed(10.14, 2), SF::Pin) <= 42.0);
                assert!(width(&value, SF::Tiny) <= 40.0);
            }
            let _ = DeleteDC(dc);
        }
    }
}
