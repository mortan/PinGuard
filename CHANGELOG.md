# Changelog

All notable changes to PinGuard. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/).

## [0.3.0] - 2026-12-23

Three changes you will notice first: the alarm sound repeats until you acknowledge it, imbalance
plays a sound by default (new installations), and *Automatic* reads the PSU directly when
Afterburner delivers incomplete pin values.

### Added

- **PinGuard can read the PSU directly over USB**, without MSI Afterburner. Right-click →
  *Data source …* chooses between *Automatic* (Afterburner while it delivers all six pins of
  every connector it reports, otherwise directly), *Always directly from the PSU* and *MSI Afterburner only*. PinGuard only
  sends read requests; it cannot change any setting of the PSU.
- With direct reading, the tooltip of a PSU alarm names the reason the PSU gives (pin
  overcurrent, imbalance, above 18 A).
- A one-time dialog at the first start shows what was found and asks for the data source.
- Command line option `--source auto|hid|mahm`; event log causes `nodevice` and `noanswer`.
- Tooltips in the settings dialog explain every limit, alarm and display option, with default,
  allowed range and the reason a field is greyed out. The data source dialog explains the query
  rate and what to do when Afterburner delivers no PSU values.
- **"Not evaluated" state:** a status field whose values are missing shows a hollow grey dot
  instead of a green one. The minimal view and the Strip skin show **NO DATA** instead of
  **ALL OK**, and the tray icon is grey, while no pin delivers a value.
- The tray tooltip lists latched alarms ("Was active: …").
- The tooltip of an alarm that fired more than once shows the count and the worst value of all
  occurrences.
- The alarm check boxes in the settings dialog have names for screen readers.

### Changed

- **The alarm sound repeats every 30 s** while an alarm with sound is active, until you click the
  status line or choose *Reset alarms*. A new alarm sounds again.
- **Imbalance plays a sound by default.** This applies to a new installation only; saved settings
  stay as they are.
- **Automatic data source:** Afterburner counts as delivering only with all six pins of every
  connector it reports. If only some PSU entries are ticked there, PinGuard reads the PSU directly, so both
  programs query it at the same time; if that is not possible, it shows Afterburner's partial values.
- In *Automatic* mode with Afterburner running but no PSU on USB, the notice is now "PSU not found /
  Check the PSU's USB cable". Only a hung Afterburner still shows its own notice.
- The pin that causes an imbalance, for example a dead pin at 0 A, is yellow or red instead of
  green.
- Red is reserved for the alarms at the connector. A missing connection alone is shown in orange:
  the window frame, the connection dot and the status field of the minimal view.
- The tray icon differs in shape as well as color: disc = OK, triangle = warning, square = alarm,
  hollow ring = no data.
- The menu entries *Limits and alarms …* and *Reset faults* are now called *Settings …* and *Reset
  alarms*.
- The bar full scale can no longer be set below the red limit.
- `--mock` and `--mock2` write no simulated alarms to the event log, and a trial run before the first
  real start creates no settings file, so the question about the data source still appears.
- The EXE needs no separately installed Visual C++ runtime any more. It is about 580 KB (was about
  400 KB).
- Lower memory use: Windows' text input framework is no longer loaded.
- Drawing the window takes about half to a third of the CPU time; the picture is unchanged.
- An existing installation switches to *Automatic*: it keeps using Afterburner as before and
  only reads the PSU itself while Afterburner delivers no complete set of pin values.
- The settings dialog, the data source dialogs and the right-click menu are dark, matching the
  main window.
- The settings dialog and the data source dialogs open centered over the main window and stay
  completely on its monitor.

### Fixed

- A PSU entry that you tick in Afterburner later now appears even if the number of entries stays the
  same.
- **Settings file:** an unreadable character no longer resets all settings, and an invalid limit
  falls back on its own instead of resetting all limits. The file is replaced as a whole, so a crash
  while saving cannot damage it.
- **Event log:** alarms that fire while `events.csv` is locked, for example open in Excel, are no
  longer lost: up to 200 lines are written with the next alarm. A locked `events.old.csv` no longer
  stops logging.
- An invalid value in a greyed-out field no longer blocks *OK* in the settings dialog.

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

[0.3.0]: https://github.com/mortan/PinGuard/compare/v0.2.1...v0.3.0
[0.2.1]: https://github.com/mortan/PinGuard/compare/v0.2.0...v0.2.1
[0.2.0]: https://github.com/mortan/PinGuard/compare/v0.1.1...v0.2.0
