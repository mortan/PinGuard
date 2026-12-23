# Test protocol

How PinGuard's failure cases are tested: which cases exist, which are covered automatically, and
a checklist for the rest.

When to run what:

- **Before every commit:** `cargo test` and `cargo clippy --all-targets`, the latter also with
  `--features sim`.
- **After a change to `model.rs`, `source/` or the alarm handling in `main.rs`:** the simulator
  scenarios of the affected catalog group (A or B), for alarm reactions part 3.
- **After a change to drawing, tray, tooltips or the polling rate:** a visual check with `ok`,
  `multi`, `dual` and `missing-pin`, and the resource measurement (part 6). After a change to
  shared drawing code or to a skin, in every skin (step 3.10).
- **Before a release:** the whole checklist, parts 2 to 6, with the results in the table at the end.
- **After an Afterburner or PSU firmware update:** part 4.

Three levels:

1. **`cargo test`** checks the logic, including every simulator scenario in virtual time.
2. **Simulator** (part 2 and 3): a fake Afterburner plays the scenarios in real time against the
   real `pinguard.exe`. This is for what only a person can judge: drawing, sound, tray, flashing.
3. **Real Afterburner and PSU** (part 4): the connection cases that depend on Afterburner's actual
   behavior.

Rules:

- **Never provoke a fault on the real connector.** To see alarms with live data, lower the limits
  in *Settings …* (for example pin yellow and red at 5 A, imbalance 5 %) and restore them
  afterwards.
- The test instance uses its own settings folder (see part 2), so the real `pinguard.ini` and
  `events.csv` stay untouched. It runs next to a normal PinGuard instance.

## 1. Failure catalog

"Scenario" is a simulator scenario (part 2), "Test" a unit test, "Manual" a step in part 3 to 5.

### A. Data source

| ID | Case | Expected | Covered by |
|---|---|---|---|
| A1 | Afterburner not running when PinGuard starts | Notice, grey tray icon, nothing latched, no sound, no log line | Scenario `late-start`; Test `faults_latch_and_clear` |
| A2 | Afterburner started later | Values within 2 s | Scenario `late-start`; Manual 4.1 |
| A3 | Afterburner closed normally (`0xDEAD`) | "not running" at once, NO DATA latched, log `offline` | Scenario `quit`; Manual 4.2 |
| A4 | Afterburner killed | Values frozen for 10 s, then "not responding", then "not running", log `stalled` | Scenario `kill`; Test `stalled_source_that_disappears_is_offline`; Manual 4.3 |
| A5 | Afterburner hangs | "not responding" until it recovers; frozen values never count as fresh | Scenario `stall`; Test `frozen_timestamp_stays_stalled_across_reconnects`; Manual 4.4 |
| A6 | PSU plugin off, no PSU sources | "No PSU data", log `nopsu` | Scenario `no-plugin`; Test `no_psu_entries`; Manual 4.5 |
| A7 | Sources added, removed or reordered at runtime | Every value stays with its pin | Scenario `reindex`; Test `index_invalidated_on_reorder`; Manual 4.6 |
| A8 | Unusable header (version, sizes, count, truncated) | "not running", no crash | Scenario `corrupt`; Tests `implausible_headers`, `dead_signature` |
| A9 | PSU sources present, all values invalid | "No values from the PSU", log `novalues` | Scenario `invalid`; Test `invalid_values_are_not_a_missing_plugin` |
| A10 | A single pin source is missing | Pin shows "–", imbalance not evaluated, overcurrent still works (*MSI Afterburner only*; in automatic mode see A23) | Scenario `missing-pin`; Tests `dead_pin_vs_missing_pin`, `bars_clamp_and_missing_pin` |
| A11 | Standby and resume | No "not responding", nothing latched after waking up | Test `long_poll_gap_restarts_the_stale_window`; Manual 4.7 |
| A12 | Afterburner polling period above 10 s | One "not responding" after start, then stable | Scenario `slow`; Test `slow_polling_interval_extends_the_stale_window` |
| A13 | Values frozen while the timestamp keeps running | Not detectable (known limit) | – |
| A14 | USB link between PSU and mainboard unplugged | Open: depends on what the plugin publishes then | Manual 4.8 |
| A15 | Direct reading: no supported PSU on USB | "PSU not found", retried every 2 s, log `nodevice` | Tests `missing_device_is_retried`, `unplugged_psu_is_gone_at_once`; Manual 4.12 |
| A16 | Direct reading: PSU found but silent | Last values stay for two missed queries, then "PSU not answering", log `noanswer`; recovers by itself | Tests `single_misses_keep_the_last_values`, `silent_psu_is_reported_and_recovers` |
| A17 | Direct reading: only the status query fails | Values continue. The PSU alarms are "not evaluated" until the status has been read once; the last status stays for two failed reads, the third makes it unknown again (retried every 2 s). It is forgotten when the connection is dropped | Tests `failed_status_query_keeps_the_last_status`, `unread_status_is_unknown_not_ok`, `status_is_forgotten_with_the_link` |
| A18 | Automatic: Afterburner stops or loses its PSU values | Direct reading takes over in the same query, nothing latched | Test `falls_back_without_a_gap_and_returns_after_five_seconds`; Manual 4.11 |
| A19 | Automatic: Afterburner comes back | Back to Afterburner after 5 s of values; a shorter return does not switch; the PSU is not queried while Afterburner delivers all six pins of every connector it reports | Tests `afterburner_first_and_psu_left_alone`, `a_short_return_of_afterburner_does_not_switch`; Manual 4.11 |
| A20 | Automatic: neither source available | "PSU not found / Check the PSU's USB cable", also if Afterburner runs without PSU values; only a hung Afterburner shows its own "not responding" | Test `without_any_source` |
| A21 | Only read commands leave PinGuard | No report outside handshake, `E0` and `C1` can be built | Test `only_whitelisted_reports` |
| A22 | A missing source is ticked later while the number of entries stays the same | It is searched again on every Afterburner update and appears with the next one | Test `missing_source_is_found_later` |
| A23 | Automatic: Afterburner delivers only part of the pins (a connector that reports pins lacks one; an unused connector with six zero values does not make up for it) | Direct reading takes over; without a PSU on USB the partial values from Afterburner are shown | Test `partial_afterburner_values_are_not_enough` |

### B. Measured values

| ID | Case | Expected | Covered by |
|---|---|---|---|
| B1 | Overcurrent (limit 9.19 / 9.20 A), connector 1 and 2 | Pin red, OVERCURRENT, sound | Scenarios `overcurrent`, `dual`; Tests `levels`, `hysteresis_overcurrent`, `simultaneous_alarms_and_connector_2` |
| B2 | Warning level 8.5 to 9.2 A | Yellow, no alarm | Scenario `warn`; Test `status_levels` |
| B3 | Imbalance in percent, minimum load, half-limit warning | Alarm only above 20 A connector current | Scenario `imbalance`; Tests `imbalance_percent_mode`, `hysteresis_imbalance` |
| B4 | Imbalance in amps | Alarm from 3 A difference | Tests `imbalance_percent_mode`, `hysteresis_imbalance`; Manual 3.8 |
| B5 | Dead pin (0 A, the others take over) | IMBALANCE at 100 % with sound, the dead pin's value red instead of green | Scenario `dead-pin`; Tests `dead_pin_vs_missing_pin`, `outlier_pin_takes_the_imbalance_level` |
| B6 | Alarm flag of the PSU, connector 1 and 2 | ALARM C1 / C2, the field of an unused connector appears | Scenario `psu-alarm`; Tests `imbalance_and_alarm`, `alarm_s2_only_when_connector2_used`, `alarm_s1_hidden_when_only_connector2_used` |
| B7 | Several alarms in the same moment | One sound, one log line per alarm | Scenario `multi`; Test `simultaneous_alarms_and_connector_2` |
| B8 | Short spike; a latched alarm fires again | Stays latched, tooltip keeps the worst value of all occurrences and shows the count, e.g. "(3×)"; time and duration of the last one | Scenario `spike`; Test `alarm_memo` |
| B9 | Value hovering around the limit | One alarm, not a series | Scenario `flutter`; Tests `hysteresis_overcurrent`, `hysteresis_imbalance` |
| B10 | Implausible values (negative, above full scale, NaN) | No crash, bars clipped | Scenario `extreme`; Tests `implausible_values`, `bars_clamp_and_missing_pin` |
| B11 | Connector 2 comes into use or drops out | Layout switches cleanly | Scenario `dual`; Test `visible` |
| B12 | Direct reading: values and trip reason of the PSU | Same values as Afterburner; the alarm tooltip names the reason | Tests `decodes_recorded_block`, `ocp_status_per_connector`, `linear11_vectors`, `trip_reason_is_remembered`; Manual 4.10 |
| B13 | Values an alarm needs are missing | Status field with hollow grey dot, "Not evaluated: its values are missing."; summary field NO DATA and grey tray icon while no pin delivers a value | Test `missing_values_are_not_ok`; Manual 3.9 |

### C. Reaction to alarms

| ID | Case | Covered by |
|---|---|---|
| C1 | Sound on/off per alarm, first sound, repetition every 30 s until acknowledged, no audio device | Tests `wav_header_and_level`, `sounding_follows_active_alarms_with_sound`; Manual 3.1 |
| C2 | Bring window to front from taskbar and notification area, without taking focus | Manual 3.2 |
| C3 | Latch, reset by click and menu, active alarm stays | Test `faults_latch_and_clear`; Manual 3.3 |
| C4 | Alarm disabled | Test `configurable_limits_and_alarms`; Manual 3.4 |
| C5 | Event log line, log off, file locked (lines are kept, up to 200, and written with the next alarm), rotation (skipped while only `events.old.csv` is locked) | Tests `csv_line_and_header`, `append_creates_and_rotates`, `locked_file_is_an_error`; Manual 3.5 |
| C6 | Tray icon color, shape and tooltip | Tests `status_levels`, `tray_tips`, `icon_shape`, `icon_shapes_differ`, `only_alarm_lines_count_as_urgent`; Manual 3.6 |
| C7 | Settings changed while an alarm is active | Test `settings_change_while_alarm_is_active`; Manual 3.7 |
| C8 | Minimized: nothing drawn, alarms still react | Manual 3.2 |
| C9 | Minimal view, both languages | Tests `minimal_view`, `hints_english`, `english_labels_fit`; Manual 3.9 |
| C10 | Skins: every skin in full and minimal view, one and two connectors, both languages; switching keeps the window scale | Tests `layouts_stay_inside_the_window`, `regions_and_hints`, `window_buttons_inside_the_outline`, `texts_fit`, `roundtrip`; Manual 3.10 |
| C11 | Tooltips in the dialogs | Tests `tips_complete_and_short`, `tips_name_range_and_reason`, `areas_scale_with_the_dialog`; Manual 3.11 |

### D. Environment

| ID | Case | Covered by |
|---|---|---|
| D1 | `pinguard.ini` missing, damaged (unreadable characters) or with invalid values: only the affected value falls back | Tests `roundtrip`, `old_ini_and_bad_values`, `ansi_file_and_atomic_save` |
| D2 | Explorer restarted | Manual 5.1 |
| D3 | Monitor removed, DPI changed | Manual 5.2 |
| D4 | Second instance | Manual 5.3 |
| D5 | Long run | Manual 5.4 |
| D6 | Resource budget | Part 6 |
| D7 | Data source setting: missing or unknown `source`, `hid_rate` | Tests `roundtrip`, `old_ini_and_bad_values` |
| D8 | First start without `pinguard.ini`; update from a version without `source` | Manual 5.5 |
| D9 | Settings dialog: full scale below the red limit, invalid value in a greyed-out field | Test `full_scale_not_below_red`; Manual 3.12 |

Not monitored and therefore not tested: 12 V undervoltage, PSU overtemperature and a stopped fan
are displayed but raise no alarm.

## 2. Simulator scenarios

Build both programs. The simulator is the same crate with the `sim` feature (a console program in
`target\debug`); the instance under test is the normal release build.

```powershell
cargo build --release
```

```powershell
cargo build --features sim
```

Terminal 1, the fake Afterburner. Without a name it starts with `ok` and waits for input:

```powershell
cargo run --features sim -- --sim
```

Terminal 2, PinGuard under test with its own settings folder:

```powershell
$env:APPDATA = "$env:TEMP\pinguard-test"; .\target\release\pinguard.exe --mahm-name PinGuardSim
```

In terminal 1, type a scenario name and press Enter. The simulator prints each phase with what
PinGuard should show. After a scenario it keeps normal operation until you start the next one.
`list` shows all scenarios, `q` quits like a normal Afterburner exit.

Before each scenario, click the status line to clear latched alarms and double-click to reset the
peaks. Delete `%TEMP%\pinguard-test` to start with default settings (sound on for every alarm except
*Connection lost*).

| Scenario | ID | Check | OK |
|---|---|---|---|
| `warn` | B2 | Pin 3 yellow at 8.80 A, tray icon yellow, no alarm | ☐ |
| `overcurrent` | B1 | Pin 3 red, OVERCURRENT red, one beep; afterwards orange outline, tooltip "pin 3: 9.6 A, duration 8 s" | ☐ |
| `spike` | B8 | One beep, alarm stays latched, peak line at 9.6 A | ☐ |
| `flutter` | B9 | Exactly one beep in 8 s of hovering, one `overcurrent` line in the log | ☐ |
| `imbalance` | B3 | No alarm at low load with pin 2 at 0 A; IMBALANCE at 33 % with one beep, pin 1 red; stays red at 28 %, pin 1 yellow | ☐ |
| `dead-pin` | B5 | IMBALANCE at 100 % with one beep, "0.00" of pin 2 red, no OVERCURRENT | ☐ |
| `psu-alarm` | B6 | ALARM C1 with beep; an ALARM C2 field appears and disappears again after a reset | ☐ |
| `multi` | B7 | Three red fields at once, one beep, three log lines with the same time | ☐ |
| `dual` | B1, B11 | 12 bars, power is the sum, highest pin "9.5 A 2.5", back to 6 bars | ☐ |
| `late-start` | A1, A2 | Quit the simulator with `q`, restart PinGuard, then start the simulator with `--sim late-start`: notice, grey icon, nothing latched; then values within 2 s | ☐ |
| `quit` | A3 | "not running" at once, connection dot and frame solid orange (nothing red); back within 2 s; orange ring on the connection dot; log `offline` | ☐ |
| `kill` | A4 | Frozen 10 s, "not responding", then "not running"; log `stalled` | ☐ |
| `stall` | A5 | "not responding / values frozen" until the simulator resumes | ☐ |
| `slow` | A12 | One "not responding" after about 10 s, none afterwards | ☐ |
| `no-plugin` | A6 | "No PSU data / Enable PSU plugin in Afterburner"; log `nopsu` | ☐ |
| `invalid` | A9 | "No values from the PSU / Check the USB link to the PSU"; log `novalues` | ☐ |
| `missing-pin` | A10 | Pin 2 "–" without bar, imbalance figure "–", no IMBALANCE | ☐ |
| `reindex` | A7 | Pin n keeps showing 6.n0 A through the reorder, then only pin 2 turns to "–" | ☐ |
| `corrupt` | A8 | "not running", back within 2 s, no crash | ☐ |
| `extreme` | B10 | Bars clipped at full scale, nothing overlaps | ☐ |

## 3. Alarm reactions

With the simulator running. Settings are changed in right-click → *Settings …*. Sound can only be
judged by a person at the PC (marked "user").

| No. | ID | Steps | Expected | OK |
|---|---|---|---|---|
| 3.1 | C1 | Default settings, play `overcurrent`, then `imbalance`. Turn *Sound* off for overcurrent and play `overcurrent` again. Turn it on again, set *Pin yellow at* and *Pin red / overcurrent at* to 7 A (normal operation is then an overcurrent), restart the simulator (`q`, start it again), wait more than a minute, click the status line, wait another 30 s. Restore the limits. | User: one beep for overcurrent and one for imbalance; none for overcurrent after turning it off. The first beep comes without a noticeable delay. The lasting alarm beeps when the values return and then every 30 s; after the click the field stays red without further beeps. | ☐ |
| 3.2 | C2, C8 | Turn *Show* on for overcurrent. Minimize PinGuard, focus another window, play `overcurrent`. Repeat with *Minimize to notification area*. Repeat while a full-screen game or video has the focus. | Window reappears and flashes in the taskbar, the other window keeps the keyboard focus. | ☐ |
| 3.3 | C3 | Play `overcurrent`. Click the status line while the alarm is red, then again after it ended. Repeat with right-click → *Reset alarms*. Then play `overcurrent` twice without a click and hover the field. | While active the field stays red (user: no further beep for this alarm, the next new alarm beeps again); afterwards the orange outline disappears. After two runs the tooltip shows "(2×)" and the worst value. | ☐ |
| 3.4 | C4 | Turn *On* off for *Imbalance*, play `dead-pin`. | IMBALANCE field is pale, no reaction, no log line. | ☐ |
| 3.5 | C5 | Open `events.csv` in Excel (locks the file), play `overcurrent`, close Excel, play it again. Turn the log off and play it once more. | No error or hang while locked; the first run's lines appear together with the second; nothing is logged with the log off. | ☐ |
| 3.6 | C6 | *Minimize to notification area* on. Play `warn`, `overcurrent`, `quit`. | Yellow triangle, red square, hollow grey ring (green disc in between when nothing is latched); tooltip shows power, highest pin and the active alarm, afterwards "Was active: OVERCURRENT". The tooltip values refresh at most every 3 s, a change of state or alarm shows at once. | ☐ |
| 3.7 | C7 | Play `overcurrent`; while it is red, open the dialog and raise *Pin red / overcurrent at* to 10 A, confirm. Then lower it back during the next run. | Alarm ends on confirming; user: no beep at the moment a changed setting makes an alarm appear (at most the 30 s repetition starts later). | ☐ |
| 3.8 | B4 | Set *Measure imbalance as* to *Amps*. Play `imbalance`, then `dead-pin`. | `imbalance` raises no alarm (2.4 A difference), `dead-pin` does (9 A). | ☐ |
| 3.9 | C9 | Press **M** for the minimal view, play `multi`. Switch the language and play it again. Turn *On* off for *Connection lost*, reset the alarms and quit the simulator; turn it on again afterwards. | Status field shows the first alarm and "+2"; without a source it shows NO DATA with a hollow grey dot, not ALL OK; all texts fit in both languages. | ☐ |
| 3.10 | C10 | Press **S** to go through all skins while `ok`, `multi`, `dual` and `missing-pin` play; in each skin also press **M**. Hover the top right corner, click a latched status field, minimize, switch the skin from the tray menu and restore. | Every skin shows the same values and alarms as the classic one; frame (all skins except Classic) red while an electrical alarm is active, orange while one is latched or only the connection is missing; window buttons appear inside the window; the click clears the latch; the window keeps its scale and comes back in the shape of the new skin. | ☐ |
| 3.11 | C11 | In *Settings …* hover the limit rows, alarm names, column heads, check boxes, display options and *Defaults*, also greyed-out ones; click while a tooltip shows; move the mouse out of the dialog. In *Data source …* hover the query rate and, while Afterburner runs without PSU values, its status line. Both languages. | Tooltip after about half a second, at once when moving on to the next area; greyed-out fields name the reason; it disappears on a click and when leaving the dialog; no text is cut off. | ☐ |
| 3.12 | D9 | In *Settings …* set *Bar full scale* to 9 A, confirm. Restore it, clear the greyed-out imbalance field, confirm. | "Full scale must not be below the red limit."; the greyed-out field does not block OK. | ☐ |

## 4. Real Afterburner and PSU

With the normal PinGuard instance (no `--mahm-name`).

Steps 4.1 to 4.8 need *Data source* set to *MSI Afterburner only*: in the default *Automatic* mode
PinGuard would switch to USB and the expected notices never appear. Steps from 4.11 on name their own
setting.

| No. | ID | Steps | Expected | OK |
|---|---|---|---|---|
| 4.1 | A1, A2 | Close Afterburner, start PinGuard, then start Afterburner. | "Afterburner not running", nothing latched; values within 2 s. | ☐ |
| 4.2 | A3 | Close Afterburner via its window or tray menu, start it again. | "not running" within a second; values back within 2 s; NO DATA latched. | ☐ |
| 4.3 | A4 | `taskkill /F /IM MSIAfterburner.exe`, later start it again. | Values frozen for about 10 s, "not responding", then "not running"; values back after the restart. | ☐ |
| 4.4 | A5 | Suspend the Afterburner process (Resource Monitor → *Suspend process*) for 30 s, then resume. | "not responding" after about 10 s, values back within 2 s after resuming. | ☐ |
| 4.5 | A6 | In Afterburner's Monitoring tab, untick all `PSU …` graphs, apply; tick them again. | "No PSU data"; values back at once. | ☐ |
| 4.6 | A7, A10 | Untick `PSU 12VHPWR1_2 current` only, apply. Move a PSU graph to another position, apply. Tick everything again. | Pin 2 shows "–", no IMBALANCE under load; all other values stay correct after reordering. | ☐ |
| 4.7 | A11 | Put the PC to sleep for more than a minute and wake it up. | Values continue, no "not responding", no orange ring on the connection dot. | ☐ |
| 4.8 | A14 | Only if easy to reach: with the PC idle, unplug the PSU's USB cable from the mainboard header. | Open. Note what PinGuard and Afterburner show; the expected notice is "No values from the PSU". | ☐ |
| 4.9 | B1, B3 | Under GPU load, lower *Pin yellow at* and *Pin red / overcurrent at* to 5 A, then *Imbalance (dev. from mean) at* to 5 %; restore all. | OVERCURRENT, then IMBALANCE; both end after restoring. An alarm created by changing a limit is not logged and does not beep at once; the repeated sound follows after 30 s if it is still active (user). | ☐ |
| 4.10 | – | Under GPU load, compare with Afterburner's own graphs or MSI Center. | Pin currents, 12 V and power agree. | ☐ |
| 4.11 | A18, A19 | *Data source* on *Automatic*. Close Afterburner, wait, start it again. | Values continue without a notice; the connection tooltip says USB, and Afterburner again about 5 s after it delivers. | ☐ |
| 4.12 | A15 | *Data source* on *Always directly*, Afterburner closed. Only if easy to reach: unplug the PSU's USB cable, plug it in again. | "PSU not found"; values back within about 2 s. | ☐ |
| 4.13 | – | Open *Data source …* in both languages, with Afterburner running and closed. | Status lines match; the warning shows only for *Always directly* while Afterburner delivers PSU values; nothing is cut off. | ☐ |

## 5. Environment

| No. | ID | Steps | Expected | OK |
|---|---|---|---|---|
| 5.1 | D2 | With the tray icon on, restart Explorer (Task Manager → Windows Explorer → Restart). | The icon comes back. | ☐ |
| 5.2 | D3 | Move PinGuard to the second monitor, close it, disconnect that monitor, start it. Move it between monitors with different scaling. | Window appears on a visible monitor; text stays sharp, layout intact. | ☐ |
| 5.3 | D4 | Start `pinguard.exe` a second time. | The existing window comes to the front, no second window. | ☐ |
| 5.4 | D5 | Leave PinGuard running for a day of normal use including gaming. | Memory and handle count in Task Manager are not climbing. | ☐ |
| 5.5 | D8 | Start with an empty settings folder (`$env:APPDATA` redirected), once with and once without a source available. Then start with an INI that has no `source` line. With an empty settings folder, start with `--mock` first, exit, then start normally. | Welcome dialog with what was found, *Automatic* preselected; with nothing found the two checks and *Search again*; no dialog for the existing INI. The `--mock` run creates neither `pinguard.ini` nor `events.csv`, the dialog still appears afterwards. | ☐ |

## 6. Resources

After part 2 and 3 (the alarm sound has played), with the simulator on `ok` or the real
Afterburner under load, measure for 120 s: working set, private bytes, CPU, threads, GPU engine
usage (Task Manager → Details, columns *GPU engine* and *Threads*).

Reference (release build, live data, about 500 W GPU load): 14.2 MB working set, 3.0 MB private,
0.03 % CPU, 4 threads, no GPU engine. After the first alarm sound: about +3 MB working set,
+0.7 MB private, +4 threads. Direct reading at 2 queries per second (60 s, about 650 W PSU load):
15.5 MB working set, 3.4 MB private, 0.05 % CPU, 4 threads.

| Value | Measured | OK |
|---|---|---|
| Working set | | ☐ |
| Private bytes | | ☐ |
| CPU | | ☐ |
| Threads | | ☐ |
| GPU engine | | ☐ |

## Result

| Date | Version | Tester | Failed items |
|---|---|---|---|
| 2026-12-23 | 0.3.0 | automated run | None in part 2 (window and event log of all scenarios; all skins with `multi`, `dual`, `missing-pin`, full and minimal view, English) and part 6 (simulator only, 60 s: 11.7 MB working set, 2.8 MB private, 2 threads, no GPU engine; 1.9 to 5.0 ms CPU per second with `--mock`, depending on the skin). Not run: sound, tray icon and tooltips in part 2, parts 3 to 5, live figures of part 6 |
