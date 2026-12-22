# CLAUDE.md

PinGuard is a compact Windows desktop monitor for the 12V-2x6 (12VHPWR) connector and the PSU
values of the **MSI MPG Ai1300TS PCIE5**. It reads MSI Afterburner's shared memory
(`MAHMSharedMemory`, PSU plugin `PSU.dll`) read-only, or the PSU itself over USB HID with read
commands only, and shows per-pin currents, faults and metrics.
It runs on a second monitor while gaming, so **minimal RAM/CPU/GPU usage is the top requirement**.

Docs: `README.md` (English, user-facing only: features, controls, settings, resource usage),
`docs/plan-data-sources.md` and `docs/hid-protocol-analysis.md` (HID protocol, measurements on the
real PSU, design of the source selection; HWiNFO source still only planned), `docs/test-protocol.md` (failure catalog, simulator scenarios, manual checklist). INI keys
and defaults are defined in `src/settings.rs` and `src/model.rs`.

Measured (release build, live data, game at ~500 W GPU load, 120 s): 14.2 MB working set, 3.0 MB
private, 0.03 % total CPU (16 logical CPUs), 4 threads, no GPU engine usage. The first Direct2D
version used 43 MB WS, 74 MB private, 21 threads. The first alarm sound loads the audio stack (`PlaySoundW`, src/sound.rs): about +3 MB WS,
+0.7 MB private and +4 threads until exit; nothing changes before an alarm sound has played.
Re-measure after changes to drawing or polling.
Direct reading (`--source hid`, 2 queries per second, 60 s, about 650 W PSU load): 15.5 MB working
set, 3.4 MB private, 0.05 % CPU, 4 threads.

Skins (release build, `--mock`, which redraws twice a second, 826 px wide at 144 DPI, 120 s, all
five at once): classic 14.1 MB working set, 2.9 MB private, 0.045 % CPU; Stealth 15.5 / 3.1 /
0.063 %; Harness 13.2 / 2.9 / 0.063 %; Hex radar 15.9 / 3.2 / 0.072 %; Strip 13.1 / 2.9 / 0.018 %;
4 threads each. Compare skins only within one such run, not with the live figures above.
These figures predate the per-frame DIB backbuffer. Old and new build side by side (`--mock`, 1109 px
wide, 48 s, CPU time per second): classic 8.1 → 4.6 ms, Stealth 14.3 → 4.6, Harness 20.5 → 7.2, Hex
radar 18.2 → 5.5, Strip 3.6 → 2.0; memory between frames unchanged.
All figures above predate switching off the text input framework at startup (`ImmDisableIME`) and
the static C runtime. Old and new build side by side (`--mock`, Stealth, 826 px wide at 144 DPI,
60 s): working set 15.4 → 11.4 MB, private 3.1 → 2.6 MB, 37 → 29 modules, 4 → 2 threads, CPU
unchanged (6.8 ms per second). The live figures have not been re-measured since.

Thresholds: 12V-2x6 spec allows 9.2 A per pin (≈ 8.3 A/pin at 600 W). Default colors: green < 8.5 A,
yellow 8.5–9.2 A, red ≥ 9.2 A, full scale 12 A. Imbalance defaults to percent (30 % above 20 A);
sound is on by default for every alarm except a lost connection (new installations only) and repeats
every 30 s while the alarm is active, until a click on the status line acknowledges it. Active alarms
clear with hysteresis (overcurrent 0.3 A below the limit, imbalance 10 % below limit
and minimum load); imbalance is only evaluated when all six pins of a connector have values.

## Build and test

```bash
cargo build --release      # target\release\pinguard.exe (~580 KB, static C runtime, no console window)
cargo test                 # includes the whitelist test of examples/hid_probe.rs (sends nothing)
cargo clippy --all-targets                  # and again with --features sim (see below)
cargo run -- --mock        # fake data, no hardware needed (--mock2: both connectors in use)
cargo run --features sim -- --sim [SCENARIO]   # fake Afterburner (console), see docs/test-protocol.md
```

- Windows only, MSVC toolchain. `build.rs` embeds `assets/pinguard.ico` and the manifest for
  common controls version 6 by writing a `.res` file directly (no `rc.exe`, no extra crate).
  Regenerate the icon with `python assets/make_icon.py`.
- Other flags: `--topmost`, `--minimized`, `--source auto|hid|mahm` (data source for this run),
  `--mahm-name NAME` (read a different shared memory section, tests only; such an instance runs
  next to the normal one and never queries the real PSU unless `--source` says so).
- `examples/hid_probe.rs` is the measurement tool for the real PSU (raw dumps, rate and collision
  tests). It sends to the PSU, so run it only when the user asks for it.
- Tests must not touch `%APPDATA%\PinGuard`, the registry or the notification area (temp dir only).
  This holds for a manually started test instance too: `--mahm-name` only changes the section and
  the single-instance name, the instance still reads the real `pinguard.ini` and writes simulated
  alarms into the real `events.csv` (`--mock`/`--mock2` never write `events.csv` and create no INI if
  there is none, but they do use an existing `pinguard.ini`).
  Start it with a redirected settings folder:
  `$env:APPDATA = "$env:TEMP\pinguard-test"; .\target\release\pinguard.exe --mahm-name PinGuardSim`
- Failure cases: `docs/test-protocol.md` holds the catalog and the manual checklist. The simulator
  scenarios in `src/source/sim.rs` (feature `sim`, never in the release build) carry their expected
  alarms and source states, and `cargo test` replays each one in virtual time. A new failure case
  gets a scenario or a unit test plus a catalog row.
- The console player (`sim::run`) is only compiled with `--features sim`; `cargo test` does not
  build it. Clippy therefore runs twice, without and with the feature.

## When to run which tests

| Trigger | Run |
|---|---|
| Before every commit | `cargo test`, `cargo clippy --all-targets`, `cargo clippy --all-targets --features sim`; no errors, no warnings |
| Change to `model.rs`, `source/` or the alarm handling in `main.rs` | in addition the simulator scenarios of the affected catalog group against a test instance (A data source, B measured values; for alarm reactions part 3 of the protocol) |
| Change to `render.rs`, `render/skins.rs`, `tray.rs`, `tip.rs` or the polling rate | in addition a visual check with `ok`, `multi`, `dual`, `missing-pin` and the resource measurement (part 6); for shared drawing code or a skin in every skin (step 3.10) |
| Before a release (version bump) | the whole checklist, parts 2 to 6, results in the table of the protocol |
| New Afterburner version or PSU firmware | part 4 |

- **What green tests say.** The scenario replay in `cargo test` runs the real `MahmSource` and
  `Monitor`, but only compares how often each alarm is raised and the sequence of source states
  (plus the pin values read and the end state). It does not run `App::tick`, so event log, sound,
  tray, flashing and drawing are not covered, nor is the moment an alarm is raised. Those need a
  scenario played against a test instance.
- **Who checks what.** Claude can play a scenario against a test instance (redirected settings
  folder, sounds switched off in its INI), capture the window with `PrintWindow`, read `events.csv`
  and judge both against the `expect` text of each phase. The test window shows up on the user's
  screen for that time. Sound, tray icon, taskbar flashing, focus, tooltips under the mouse and
  part 4 (real Afterburner, standby) can only be checked by the user: name them as unchecked
  instead of reporting them as tested.

## Architecture

```
src/
  main.rs          window, message loop, timer, DPI, hit test, menu
  model.rs         PsuSnapshot, metrics, peaks, faults, alarm memory, history ring buffer, limits
  render.rs        layout + drawing (GDI+/GDI), colors; the classic skin, shared metric and
                   tooltip texts, skin choice (`Skin`)
  render/skins.rs  the other skins (Stealth, Harness, Hex radar, Strip): layout, hit areas, drawing
  i18n.rs          all visible texts (German/English), number format, language choice
  settings.rs      INI persistence (%APPDATA%\PinGuard\pinguard.ini)
  settings_dlg.rs  native Win32 settings dialog (in-memory template)
  source_dlg.rs    dialog "Data source" and the one-time dialog at the first start
  dlg_theme.rs     dark look of both dialogs: colors via WM_CTLCOLOR*, own WM_PAINT for buttons,
                   check boxes, radio buttons, group frames and the drop-down field;
                   dark context menu (two undocumented uxtheme ordinals, light menu if missing)
  tip.rs           custom tooltip popup
  dlg_tip.rs       tooltips in the dialogs: areas in dialog units, mouse tracking via WM_SETCURSOR
  sound.rs         alarm beep: WAV generated in memory, played with PlaySoundW
  tray.rs          tray icon (icons generated at runtime)
  events.rs        event log events.csv
  autostart.rs     HKCU\...\Run entry
  source/          trait PsuSource; mahm.rs (Afterburner), hid.rs (PSU over USB HID),
                   auto.rs (Afterburner first, otherwise HID), mock.rs (fake data),
                   sim.rs (fake Afterburner section + scenarios, tests and feature `sim` only)
```

## Hard constraints

- **No Direct2D / D3D / GPU APIs and no UI framework.** Direct2D loads D3D11/WARP, RTSS then injects
  into the process (43 MB WS vs. 14 MB now). Draw with GDI+/GDI into a backbuffer.
- The backbuffer is a **DIB section that lives for one frame only** (`Backbuffer` in `render.rs`).
  A device-dependent bitmap makes every antialiased GDI+ shape 3 to 5 times slower, a permanent DIB
  costs width × height × 4 bytes of private memory. Fill full-window areas without antialiasing
  (`fill_bg`).
- **No continuous rendering.** Poll every 250 ms (200 ms at 5 direct queries per second), redraw only
  when values change or on `WM_PAINT`/resize; nothing is drawn while minimized.
- Look up MAHM entries **by name, never by index**; rebuild the lookup when `dwNumEntries` changes.
  Handle `0xDEAD` signature and a frozen timestamp (10 s, or three Afterburner polling periods if
  that is longer) by reconnecting. A poll gap above 3 s (standby) restarts that window.
- Snapshot values are `Option<f32>`; missing sources are normal.
- Data access stays behind `PsuSource`. Nothing may ever be sent to the PSU outside the whitelist
  in `docs/plan-data-sources.md`: reports are built only by `hid::Cmd::report`, which knows the
  handshake and the read registers `E0` and `C1`. There is no generic send function; a new
  register needs a line in that document first.
- The HID query runs in the window thread, so its timeouts stay short (`MUTEX_MS`, `WRITE_MS`,
  `READ_MS` in `hid.rs`). In automatic mode the PSU is not queried while Afterburner delivers
  all six pins of every connector it reports.
- Keep dependencies minimal (currently only the `windows` crate); release profile is size-optimized.

- **Skins share everything but geometry and style.** A skin describes its areas in
  `skins::layout`; drawing, tooltips and click areas read that one description. Values, labels and
  tooltip texts come from the shared helpers in `render.rs` (`metric_text`, `*_hint`), so a new
  metric or alarm shows up in every skin. Skins use only fonts that ship with Windows (Bahnschrift)
  and only fills, polygons and linear gradients: no blur, glow or animation.

## Conventions

- Every user-visible string goes through `src/i18n.rs` with both German and English text; numbers
  use the language's decimal separator. The settings dialog accepts both `,` and `.`.
  Exception: the console output of the simulator (`sim.rs`) is for the tester, English only and
  not routed through `i18n.rs`.
- The cause keys in `events.csv` (`offline`, `stalled`, `nopsu`, `novalues`, `nodevice`, `noanswer`, from
  `Reading::cause_key`) are part of the file format. Do not rename them; a new cause gets a new key
  and a line in `README.md`.
- New settings get an INI key with a default; invalid or missing values fall back to the default,
  each on its own (then yellow is capped at red and full scale raised to red). One exception: a
  missing `skin` key in an existing INI means Classic.
  Document user-visible features in `README.md` (English, no implementation details).
- Code comments are in German, docs in English. Commit messages are in English, imperative summary line plus
  a bullet list body.
- The user communicates in German.
