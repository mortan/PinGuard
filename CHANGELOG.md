# Changelog

All notable changes to PinGuard. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- **PinGuard can read the PSU directly over USB**, without MSI Afterburner. Right-click →
  *Data source …* chooses between *Automatic* (Afterburner while it delivers PSU values,
  otherwise directly), *Always directly from the PSU* and *MSI Afterburner only*. PinGuard only
  sends read requests; it cannot change any setting of the PSU.
- With direct reading, the tooltip of a PSU alarm names the reason the PSU gives (pin
  overcurrent, imbalance, above 18 A).
- A one-time dialog at the first start shows what was found and asks for the data source.
- Command line option `--source auto|hid|mahm`; event log causes `nodevice` and `noanswer`.
- Tooltips in the settings dialog explain every limit, alarm and display option, with default,
  allowed range and the reason a field is greyed out. The data source dialog explains the query
  rate and what to do when Afterburner delivers no PSU values.

### Changed

- Drawing the window takes about half to a third of the CPU time; the picture is unchanged.
- An existing installation switches to *Automatic*: it keeps using Afterburner as before and
  only reads the PSU itself while Afterburner delivers no PSU values.
- The settings dialog, the data source dialogs and the right-click menu are dark, matching the
  main window.
- The settings dialog and the data source dialogs open centered over the main window and stay
  completely on its monitor.

## [0.2.1] - 2026-12-17

### Changed

- **Stealth** is the default skin. This applies to a new installation only: an existing
  `pinguard.ini` keeps its skin, and one from a version before 0.2.0 keeps the classic look.

## [0.2.0] - 2026-12-13

### Added

- **Four skins** next to the classic layout: **Stealth**, **Harness**, **Hex radar** and
  **Strip**. Switch with right-click → *Skin* or the **S** key; each skin has a full and a
  minimal view, and the choice is remembered. In the new skins the window frame turns red while
  an alarm is active and orange while one is latched.
- **Close to notification area:** with this option on (right-click menu, available while
  *Minimize to notification area* is on), the close button, Alt+F4 and *Close window* in the
  taskbar only hide PinGuard to the notification area. Monitoring, alarms and the event log keep
  running; *Exit* in the menu still quits.
- **Start minimized:** while *Start with Windows* is on, PinGuard can start minimized, or only
  as the notification area icon if *Minimize to notification area* is on.
- **"Afterburner not responding"** notice and tray tip when Afterburner is running but has
  stopped updating its values, distinct from "Afterburner not running".
- A separate notice when the PSU entries exist but carry no values.

### Changed

- Overcurrent and imbalance alarms clear with hysteresis: an alarm stays active until the value
  is 0.3 A (overcurrent) or 10 % (imbalance) below its limit. A value hovering at the limit now
  raises one alarm instead of a series.
- Imbalance is only evaluated while all six pins of a connector report values. A pin you
  untick in Afterburner shows "–" instead of a 0 A bar.
- **Event log:** a lost connection is now logged with its cause, `offline`, `stalled`, `nopsu`
  or `novalues`, instead of `nodata`. Adjust any script that reads `events.csv`.
- The EXE is about 400 KB (was about 340 KB).

### Fixed

- A frozen Afterburner no longer shows its last values as live for 10 s after every reconnect,
  and no longer logs a no-data event every 12 s while it hangs.
- After waking from standby, PinGuard no longer drops the connection to Afterburner by mistake.
  An Afterburner polling period above 10 s no longer causes repeated disconnects: PinGuard now
  waits for three polling periods before it treats the values as frozen.
- The *ALARM C1* field is hidden when only connector 2 carries current, as *ALARM C2* already
  was for connector 2. An active or latched alarm of an unused connector still shows.

[0.2.1]: https://github.com/mortan/PinGuard/compare/v0.2.0...v0.2.1
[0.2.0]: https://github.com/mortan/PinGuard/compare/v0.1.1...v0.2.0
