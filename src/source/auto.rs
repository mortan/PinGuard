//! Automatische Quellenwahl: Afterburner, solange es die Pinwerte eines
//! Steckers vollständig liefert, sonst direkt vom Netzteil. So fragen nie
//! zwei Programme gleichzeitig ab, solange Afterburner alles Nötige liefert.
//! Sind dort nur einzelne PSU-Einträge eingeschaltet, wäre die Überwachung
//! lückenhaft: dann liest PinGuard selbst.

use super::{PsuSource, Reading};

/// So lange muss Afterburner wieder Werte liefern, bevor zurückgeschaltet
/// wird (sonst spränge die Quelle beim Start von Afterburner hin und her).
const BACK_MS: u64 = 5_000;

pub struct AutoSource<M: PsuSource, H: PsuSource> {
    mahm: M,
    hid: H,
    /// Gerade wird direkt gelesen.
    on_hid: bool,
    /// Seit wann Afterburner wieder Werte liefert (nur während `on_hid`).
    good_since: Option<u64>,
    /// Der zuletzt gemeldete Stand kam vom direkten Zugriff (für `name`).
    from_hid: bool,
}

impl<M: PsuSource, H: PsuSource> AutoSource<M, H> {
    pub fn new(mahm: M, hid: H) -> Self {
        AutoSource { mahm, hid, on_hid: false, good_since: None, from_hid: false }
    }

    /// Abfrage zur Zeit `now` (ms, monoton).
    pub fn step(&mut self, now: u64) -> Reading {
        let (r, from_hid) = self.choose(now);
        self.from_hid = from_hid;
        r
    }

    /// Stand und ob er vom direkten Zugriff stammt.
    fn choose(&mut self, now: u64) -> (Reading, bool) {
        let m = self.mahm.poll();
        // Gut ist Afterburner erst mit vollständigen Pinwerten.
        let good = matches!(&m, Reading::Data(s) if s.pins_complete());
        if !self.on_hid {
            if good {
                return (m, false);
            }
            // Afterburner liefert nichts: ohne Lücke direkt lesen.
            self.on_hid = true;
            self.good_since = None;
        } else if good {
            let since = *self.good_since.get_or_insert(now);
            if now.saturating_sub(since) >= BACK_MS {
                return (self.back(m), false);
            }
        } else {
            self.good_since = None;
        }
        match self.hid.poll() {
            h @ Reading::Data(_) => (h, true),
            // Direkt kommt nichts, Afterburner liefert: nicht erst abwarten.
            _ if good => (self.back(m), false),
            // Direkt kommt nichts, Afterburner liefert einen Teil: besser
            // als gar keine Werte. Der direkte Zugriff wird weiter versucht.
            _ if matches!(m, Reading::Data(_)) => (m, false),
            // Kein Netzteil am USB und Afterburner hängt: das ist die
            // Ursache, die der Nutzer beheben kann. Läuft Afterburner ohne
            // PSU-Werte, bleibt es bei „Netzteil nicht gefunden“: auch sein
            // Plugin braucht das USB-Kabel.
            Reading::NoDevice if m == Reading::Stalled => (m, false),
            h => (h, true),
        }
    }

    fn back(&mut self, m: Reading) -> Reading {
        self.on_hid = false;
        self.good_since = None;
        self.hid.suspend();
        m
    }
}

impl<M: PsuSource, H: PsuSource> PsuSource for AutoSource<M, H> {
    fn poll(&mut self) -> Reading {
        self.step(unsafe { windows::Win32::System::SystemInformation::GetTickCount64() })
    }

    fn period_ms(&self) -> u32 {
        self.mahm.period_ms().min(self.hid.period_ms())
    }

    fn name(&self) -> &'static str {
        if self.from_hid {
            self.hid.name()
        } else {
            self.mahm.name()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{idx, PsuSnapshot};

    /// Quelle, die den vorgegebenen Stand meldet.
    struct Fake {
        now: Reading,
        name: &'static str,
        polls: u32,
        suspended: u32,
    }

    impl PsuSource for Fake {
        fn poll(&mut self) -> Reading {
            self.polls += 1;
            self.now
        }
        fn period_ms(&self) -> u32 {
            250
        }
        fn name(&self) -> &'static str {
            self.name
        }
        fn suspend(&mut self) {
            self.suspended += 1;
        }
    }

    /// Vollständige Werte: alle Pins von Stecker 1.
    fn data(w: f32) -> Reading {
        let mut s = PsuSnapshot::default();
        s.vals[idx::PSU_W] = Some(w);
        for p in 0..6 {
            s.vals[idx::PIN0 + p] = Some(1.0);
        }
        Reading::Data(s)
    }

    /// Nur ein Teil der Werte (in Afterburner sind nicht alle Pins an).
    fn partial(w: f32) -> Reading {
        let mut s = PsuSnapshot::default();
        s.vals[idx::PSU_W] = Some(w);
        s.vals[idx::PIN0] = Some(1.0);
        Reading::Data(s)
    }

    fn auto(mahm: Reading, hid: Reading) -> AutoSource<Fake, Fake> {
        AutoSource::new(Fake { now: mahm, name: "Afterburner", polls: 0, suspended: 0 }, Fake { now: hid, name: "USB", polls: 0, suspended: 0 })
    }

    #[test]
    fn afterburner_first_and_psu_left_alone() {
        let mut a = auto(data(1.0), data(2.0));
        for t in 0..40 {
            assert_eq!(a.step(t * 250), data(1.0));
        }
        assert_eq!(a.name(), "Afterburner");
        // Solange Afterburner liefert, wird das Netzteil nie selbst abgefragt.
        assert_eq!(a.hid.polls, 0);
    }

    #[test]
    fn falls_back_without_a_gap_and_returns_after_five_seconds() {
        let mut a = auto(data(1.0), data(2.0));
        a.step(0);
        for bad in [Reading::Offline, Reading::Stalled, Reading::NoPsu, Reading::NoValues] {
            a.mahm.now = bad;
            // schon in derselben Abfrage direkt
            assert_eq!(a.step(1000), data(2.0));
            assert_eq!(a.name(), "USB");
            a.mahm.now = data(1.0);
            assert_eq!(a.step(2000), data(2.0));
            assert_eq!(a.step(6999), data(2.0));
            assert_eq!(a.step(7000), data(1.0));
            assert_eq!(a.name(), "Afterburner");
        }
        assert_eq!(a.hid.suspended, 4);
    }

    #[test]
    fn a_short_return_of_afterburner_does_not_switch() {
        let mut a = auto(Reading::Offline, data(2.0));
        a.step(0);
        a.mahm.now = data(1.0);
        assert_eq!(a.step(1000), data(2.0));
        a.mahm.now = Reading::Offline;
        assert_eq!(a.step(3000), data(2.0));
        // die Frist beginnt neu
        a.mahm.now = data(1.0);
        assert_eq!(a.step(4000), data(2.0));
        assert_eq!(a.step(8000), data(2.0));
        assert_eq!(a.step(9000), data(1.0));
    }

    #[test]
    fn without_any_source() {
        // nichts da: das fehlende Netzteil melden
        let mut a = auto(Reading::Offline, Reading::NoDevice);
        assert_eq!(a.step(0), Reading::NoDevice);
        // Afterburner läuft ohne PSU-Werte: weiter das fehlende Netzteil
        // (sein Plugin braucht dasselbe USB-Kabel)
        for m in [Reading::NoPsu, Reading::NoValues] {
            a.mahm.now = m;
            assert_eq!(a.step(1000), Reading::NoDevice);
            assert_eq!(a.name(), "USB");
        }
        // Afterburner hängt: dessen Meldung, unter seinem Namen
        a.mahm.now = Reading::Stalled;
        assert_eq!(a.step(1500), Reading::Stalled);
        assert_eq!(a.name(), "Afterburner");
        // Netzteil da, antwortet aber nicht
        a.hid.now = Reading::NoAnswer;
        assert_eq!(a.step(2000), Reading::NoAnswer);
        // Afterburner liefert wieder: sofort zurück, ohne die Frist
        a.mahm.now = data(1.0);
        assert_eq!(a.step(3000), data(1.0));
        assert_eq!(a.name(), "Afterburner");
    }

    /// Liefert Afterburner nur einen Teil der Pins, liest PinGuard selbst;
    /// ohne Netzteil am USB bleiben wenigstens Afterburners Werte.
    #[test]
    fn partial_afterburner_values_are_not_enough() {
        let mut a = auto(partial(1.0), data(2.0));
        assert_eq!(a.step(0), data(2.0));
        assert_eq!(a.name(), "USB");
        // auch nach der Frist nicht zurück
        assert_eq!(a.step(10_000), data(2.0));
        a.hid.now = Reading::NoDevice;
        assert_eq!(a.step(11_000), partial(1.0));
        assert_eq!(a.name(), "Afterburner");
        // vollständig: zurück zu Afterburner, das Netzteil bleibt in Ruhe
        a.mahm.now = data(1.0);
        assert_eq!(a.step(12_000), data(1.0));
        let polls = a.hid.polls;
        a.step(13_000);
        assert_eq!(a.hid.polls, polls);
    }
}
