//! Automatische Quellenwahl: Afterburner, solange es PSU-Werte liefert,
//! sonst direkt vom Netzteil. So fragen nie zwei Programme gleichzeitig ab,
//! ohne dass es ausdrücklich so eingestellt wurde.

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
}

impl<M: PsuSource, H: PsuSource> AutoSource<M, H> {
    pub fn new(mahm: M, hid: H) -> Self {
        AutoSource { mahm, hid, on_hid: false, good_since: None }
    }

    /// Abfrage zur Zeit `now` (ms, monoton).
    pub fn step(&mut self, now: u64) -> Reading {
        let m = self.mahm.poll();
        let good = matches!(m, Reading::Data(_));
        if !self.on_hid {
            if good {
                return m;
            }
            // Afterburner liefert nichts: ohne Lücke direkt lesen.
            self.on_hid = true;
            self.good_since = None;
        } else if good {
            let since = *self.good_since.get_or_insert(now);
            if now.saturating_sub(since) >= BACK_MS {
                return self.back(m);
            }
        } else {
            self.good_since = None;
        }
        match self.hid.poll() {
            h @ Reading::Data(_) => h,
            // Direkt kommt nichts, Afterburner liefert: nicht erst abwarten.
            _ if good => self.back(m),
            // Kein Netzteil am USB: Afterburners Meldung sagt mehr, wenn es
            // läuft (Plugin aus, Netzteil nicht erreichbar, hängt).
            Reading::NoDevice if m != Reading::Offline => m,
            h => h,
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
        if self.on_hid {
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

    fn data(w: f32) -> Reading {
        let mut s = PsuSnapshot::default();
        s.vals[idx::PSU_W] = Some(w);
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
        // Afterburner läuft ohne PSU-Werte: dessen Meldung
        for m in [Reading::NoPsu, Reading::NoValues, Reading::Stalled] {
            a.mahm.now = m;
            assert_eq!(a.step(1000), m);
        }
        // Netzteil da, antwortet aber nicht
        a.hid.now = Reading::NoAnswer;
        assert_eq!(a.step(2000), Reading::NoAnswer);
        // Afterburner liefert wieder: sofort zurück, ohne die Frist
        a.mahm.now = data(1.0);
        assert_eq!(a.step(3000), data(1.0));
        assert_eq!(a.name(), "Afterburner");
    }
}
