# PinGuard

A tiny monitor for the 12V-2x6 (12VHPWR) GPU power connector and the PSU values of the
**MSI MPG Ai1300TS PCIE5**. It shows the current on every pin, warns about overcurrent and
imbalance, and keeps an eye on power, efficiency, temperature and fan.

PinGuard is made to sit on a second monitor while you game, so it is built to cost you
**practically nothing**:

- **~3 MB RAM** as shown in Task Manager (the working set of ~14–19 MB also counts Windows DLLs
  that are shared with other programs)
- **0.01 % CPU** on average (about 2 ms of work per second)
- **No GPU load at all**: no Direct3D, no overlay hooks, no animation loop. It only redraws when new data arrives
- A single **~580 KB** EXE, with no installer and no runtime

![Pin currents rise in the default skin, Stealth, until pin 3 triggers an overcurrent alarm; the window then switches through the Harness, Hex radar, Strip and Classic skins while the alarm stays latched](docs/demo.gif)

The demo starts in the default skin, Stealth, and then goes through the four other
[skins](#skins), from a hexagon radar to a flat strip for the edge of a screen. The bar with the
skin names is only part of the picture.

The same load cycle in the minimal view:

![Minimal view: only the pin bars, connector power and one status field](docs/minimal.gif)

## Requirements

- Windows 11
- **MSI MPG Ai1300TS PCIE5** with its USB cable connected to the **G.I. port** of the PSU and to
  a USB header on the mainboard
- Optional: **[MSI Afterburner](https://www.msi.com/Landing/afterburner/graphics-cards)**
  **4.6.7 or newer**

PinGuard can get its values in two ways: from Afterburner, whose bundled **PSU monitoring plugin**
reads the PSU over USB and publishes the values, or directly from the PSU over the same USB cable.
By default it uses Afterburner while that delivers all six pins of every connector it reports and reads the PSU
itself otherwise, so PinGuard also works without Afterburner. See [Data source](#data-source). RivaTuner
Statistics Server (the on-screen display) is not needed.

The MPG Ai1600TS uses the same protocol and is detected as well, but has not been tested.

## Setting up MSI Afterburner

Only needed if you want PinGuard to take its values from Afterburner, or want Afterburner to
react to alarms (see below).

You only need to do this once.

MSI describes the plugin setup in their article
[MSI GPU Safeguard+ x MSI Afterburner](https://www.msi.com/blog/msi-gpu-safeguard-msi-afterburner-protect-your-gpu-by-reducing-power-during-abnormal-current).

1. Install MSI Afterburner 4.6.7 or newer, only from msi.com or Guru3D (MSI warns about fake
   download sites). The PSU plugin (`Plugins\Monitoring\PSU.dll`) is included.
2. Open Afterburner's **Settings** and go to the **Monitoring** tab.

   ![Monitoring tab with the … button next to "Active hardware monitoring graphs"](docs/afterburner/1-monitoring-tab.png)

3. Click the **…** button next to *Active hardware monitoring graphs*. In the window
   *Hardware monitoring plugins*, tick **PSU.dll** and confirm with OK.

   ![Hardware monitoring plugins with PSU.dll ticked](docs/afterburner/2-plugins.png)

4. Back in the list of *Active hardware monitoring graphs*, the new PSU entries now appear. Tick
   these (Afterburner only publishes ticked entries):

   ![The PSU entries ticked in the list of monitoring graphs](docs/afterburner/3-psu-sources.png)

   - `PSU 12VHPWR1_1 current` … `PSU 12VHPWR1_6 current` (the six pins, **required**)
   - `PSU 12VHPWR2_1 current` … `PSU 12VHPWR2_6 current` (second connector, if your card has one)
   - `PSU 12VHPWR1 alarm`, `PSU 12VHPWR2 alarm`
   - `PSU 12V voltage`, `PSU 12V current`, `PSU 5V voltage`, `PSU 5V current`,
     `PSU 3.3V voltage`, `PSU 3.3V current`
   - `PSU power`, `PSU efficiency`, `PSU temperature`, `PSU fan speed`
   - optional: `Power` (GPU board power, for the *GPU power* metric)

   The order of the entries doesn't matter. Anything you leave unticked simply stays empty in
   PinGuard.
5. Optional: on the **General** tab, enable *Start with Windows* and *Start minimized*, so
   Afterburner is always running in the background.
6. Click **OK**. The values now update once per second (Afterburner's default
   *Hardware polling period* of 1000 ms). Keep the period at a few seconds at most: with *MSI
   Afterburner only*, or if the PSU is not reachable over USB, more than 10 s between updates makes
   PinGuard report Afterburner as not responding once after starting, until it has seen the actual
   period.

### Recommended: let Afterburner react to alarms (GPU Safeguard+)

PinGuard shows and warns, but it doesn't change anything on your system. Afterburner can act
on its own: with **MSI GPU Safeguard+** enabled, it lowers the graphics card's power limit to
75 % as soon as the power supply reports abnormal current on the connector, and the PSU beeps.
Both work side by side.

1. In the **Monitoring** tab, select `PSU 12VHPWR1 alarm` (or `PSU 12VHPWR2 alarm` for the
   connector you actually use) and tick **Enable MSI GPU Safeguard+**.

   ![PSU 12VHPWR1 alarm selected with "Enable MSI GPU Safeguard+" ticked](docs/afterburner/4-gpu-safeguard.png)

2. Click the **…** button next to it. In *Alarm settings*, tick **Launch application on alarm**
   and load the **lowpowerprofile** that ships with Afterburner with the **…** button next to
   *Command line* (path `%AB%`, command line `-lowpowerprofile …`). *Play sound on alarm* adds a
   warning sound on the PC.

   ![Alarm settings with "Launch application on alarm" and the lowpowerprofile command line](docs/afterburner/5-alarm-settings.png)

If an alarm fires, shut the PC down and check that the 12V-2x6 connector is fully seated and the
cable is undamaged.

With *MSI Afterburner only*, PinGuard shows a matching notice if Afterburner isn't running, has
stopped updating its values, publishes no PSU entries or the PSU entries carry no values. In
*Automatic* mode it reads the PSU directly in these cases. If the PSU is not reachable over USB
either, the notice is "PSU not found / Check the PSU's USB cable"; only a hung Afterburner is still
reported as not responding. PinGuard connects automatically as soon as the data is there.

If you untick a single pin and PinGuard takes its values from Afterburner, that pin shows "–"
instead of a bar, and imbalance is not evaluated for its connector until all six pins report again.
Overcurrent still applies to the remaining pins.

## Installation

Download `pinguard.exe` from the [latest release](https://github.com/mortan/PinGuard/releases/latest),
put it anywhere and start it. There is no installer. To run it at logon, right-click →
*Start with Windows*.

The EXE is not code-signed, so Windows SmartScreen may warn about an unknown publisher on the
first start (*More info* → *Run anyway*). Each release also lists the file's SHA-256 checksum
(`pinguard.exe.sha256`), which you can compare with `Get-FileHash pinguard.exe` in PowerShell.

Settings are stored in `%APPDATA%\PinGuard\pinguard.ini`.

If you move the EXE, tick *Start with Windows* again: the old entry still points to the old place.

### Uninstall

Turn off *Start with Windows* in the right-click menu, choose *Exit*, then delete the EXE and the
folder `%APPDATA%\PinGuard` (settings and event log).

## What you see

| Area | Content |
|---|---|
| Pin bars | The 6 pins of the active connector. Green below 8.5 A, yellow from 8.5 A, red from 9.2 A (the 12V-2x6 per-pin limit). At 600 W spread evenly, each pin carries 8.33 A, so a healthy connector stays green; yellow means a pin carries clearly more than its share. The pin that causes an imbalance, for example a dead pin at 0 A, turns yellow or red with the imbalance level. A small line marks each pin's peak. An optional dashed line shows the pin average. Connector 2 only appears once it carries current. |
| Connector | Power as the large figure, below it total current, highest pin, imbalance. Optional: load relative to 600 W and GPU board power. |
| PSU | DC output power, efficiency, temperature, fan speed. Can be replaced by a **2-minute history chart** of connector power. |
| Rails | 12 V / 5 V / 3.3 V voltage and current in one line; the tooltip names the rail. |
| Connection dot | In front of the title. Green = data is coming in, solid orange = no data, orange ring = the connection was lost in the meantime. Red is reserved for the alarms at the connector. |
| Status line | **ALARM C1/C2** (alarm reported by the PSU itself), **OVERCURRENT** (a pin above the red limit), **IMBALANCE**. Red = active, orange outline = was active (latched until you click it), green dot = OK, hollow grey dot = not evaluated because its values are missing. |
| Window frame | The overall state (all skins except Classic): red while an electrical alarm (PSU alarm, overcurrent, imbalance) is active, orange while an alarm is latched or only the connection is missing. |

This describes the default skin, Stealth; the other [skins](#skins) arrange the same content
differently.

With the history chart enabled, it takes the place of the PSU values and shows connector power
over the last two minutes, with the peak marked:

![History chart following a load cycle: power climbs to a peak near 690 W and drops again, then the imbalance alarm fires and the nearly dead pin 2 turns red](docs/history.gif)

Hover over almost anything for a tooltip with exact values and limits. While an alarm is active or
latched, its tooltip shows when it fired, how long it lasted and the worst value, e.g.
"Triggered 14:32, pin 3: 9.6 A, duration 4 s". If a latched alarm fires again, the tooltip also
counts: "Triggered 14:32 (3×), pin 3: 14.0 A, duration 4 s". Time and duration then belong to the
last occurrence, the value is the worst of all.

Note: PSU power is the DC output power. The draw from the wall is roughly PSU power ÷ efficiency.

A low 12 V voltage, a high PSU temperature and a stopped fan are displayed but raise no alarm.

## Controls

- **Drag** anywhere to move the window. **Resize** from the edges; the aspect ratio is kept.
- **Minimal view / minimize / close:** buttons appear at the top right while the mouse is over the
  window.
- **M key:** switch between the full and the minimal view (while the window is active).
- **S key:** switch to the next skin (while the window is active).
- **Click the status line or the connection dot:** clear latched alarms and silence an active one.
- **Double-click:** reset the peaks.
- **Right-click:** menu with *Reset peaks*, *Reset alarms*, *Settings …*, *Data source …*, *Minimal view*, *Skin*,
  *Always on top*, *Minimize to notification area*, *Close to notification area*, *Start with Windows*,
  *Start minimized*, *Language*, *Event log* and *Exit*.
- **Start minimized:** available while *Start with Windows* is on. PinGuard then starts
  minimized with Windows, or only as the notification area icon if *Minimize to notification
  area* is on. Starting it by hand still opens the window.
- Only one instance runs. Starting it again brings the existing window to the front.

### Minimal view

The view button at the top right, the **M** key or right-click → *Minimal view* shrink the window
to the pin bars. Below them are the connector power
and a single status field: **ALL OK** with a green dot, red with the alarm name while an alarm is
active (further alarms as "+1", "+2" …), an orange outline while an alarm is latched, or **NO DATA**
with a hollow grey dot while no pin delivers a value. The link to the data source is part of this field: a lost connection alone fills it orange (**LINK**). Hover over the field to
see every alarm's state, and click it to clear latched alarms. The same button, key or menu item
returns to the full view. The window keeps its height, and the choice is remembered.

### Skins

Right-click → *Skin* or the **S** key changes the look. The data, limits, alarms and tooltips are
the same in every skin, and each one has a full and a minimal view. The choice is remembered.

**Stealth** is the default and the skin shown above. If you already used a version without
skins, PinGuard keeps the classic look until you switch. The pictures show each skin's full and
minimal view at the same moment: high load, pin 3 in the yellow range.

**Stealth:** segmented pin bars, connector power in large type, slanted status fields and angled
window corners.

![Stealth skin, full view](docs/skins/stealth.png) ![Stealth skin, minimal view](docs/skins/stealth-minimal.png)

**Classic:** the original layout with rounded panels, solid pin bars and the metrics in two
groups, *Connector* and *PSU*.

![Classic skin, full view](docs/skins/classic.png) ![Classic skin, minimal view](docs/skins/classic-minimal.png)

**Harness:** six horizontal wires run into the connector on the right; each contact shows its
pin's current.

![Harness skin, full view](docs/skins/harness.png) ![Harness skin, minimal view](docs/skins/harness-minimal.png)

**Hex radar:** the six pins as the corners of a hexagon. An even load gives a regular hexagon,
imbalance distorts it, and a pin above the limit pokes through the dashed red ring.

![Hex radar skin, full view](docs/skins/radar.png) ![Hex radar skin, minimal view](docs/skins/radar-minimal.png)

**Strip:** a flat bar for the edge of a screen: one status field, small pin bars, connector power
and up to three metrics.

![Strip skin, full view](docs/skins/strip.png)

![Strip skin, minimal view](docs/skins/strip-minimal.png)

Clicking a status field or the connection dot clears latched alarms in every skin.

Good to know:

- **Strip** has room for only three of your enabled metrics and shows neither the rails nor the
  history chart. Its minimal view has no metrics.
- **Hex radar** with two connectors in use draws connector 2 as a light outline over connector 1.

### Tray

With *Minimize to notification area* enabled, minimizing hides the window from the taskbar. An icon in
the notification area shows the state by color and shape: **green disc** = OK, **yellow triangle** =
warning level or a latched alarm, **red square** = alarm active, **hollow grey ring** = no data (no
pin value available). Its tooltip shows connector power, the highest pin, active alarms and, as
"Was active: …", latched ones. Left-click brings the window back, right-click opens the menu.

*Close to notification area* (available while *Minimize to notification area* is on) keeps
PinGuard running when you close the window: the close button, Alt+F4 and *Close window* in the
taskbar only hide it, like minimizing. Monitoring, alarms and the event log carry on. To quit,
use *Exit* in the menu of the window or the notification area icon.

### Limits and alarms

Right-click → *Settings …* (changes apply immediately). Hover over a setting for a tooltip
with what it does, its default and allowed range, and why it is greyed out:

| Setting | Default |
|---|---|
| Pin yellow at | 8.5 A |
| Pin red / overcurrent at | 9.2 A |
| Bar full scale (not below the red limit) | 12 A |
| Measure imbalance as | Percent |
| Imbalance (max − min) at, for *Amps* | 3 A |
| Imbalance (dev. from mean) at, for *Percent* | 30 % |
| … only from connector Σ (total connector current), for *Percent* | 20 A |
| Rated power per connector (for the load figure) | 600 W |

**Percent or amps?** *Percent* (the default) scales with the load: a failed pin is 100 %
deviation, whether the card draws 200 W or 600 W. *Amps* compares the strongest with the weakest
pin. It is meaningful under high load but can miss even a failed pin at low load. Below the minimum current it isn't evaluated, because measurement noise alone
causes large percentages there. Either way the imbalance figure turns yellow at half the limit and
red at the limit.

An alarm that has fired stays active until the value is clearly back below its limit: 0.3 A below
the red limit for overcurrent, 10 % below the limit for imbalance. A value hovering right at the
limit therefore triggers one alarm, not a series of them.

For every alarm (*PSU alarm connector 1*, *PSU alarm connector 2*, *Overcurrent*, *Imbalance*,
*Connection lost*) you can choose:

- **On:** evaluate and show it
- **Latch:** keep it marked in orange until you click the status line
- **Sound:** play a short warning beep (two bursts of four quick beeps, about 1 s) when it fires,
  and again every 30 s while it is active
- **Show:** bring the window to the front (without stealing focus) and flash it in the taskbar

Clicking the status line (or right-click → *Reset alarms*) acknowledges an active alarm: it stays red,
but the sound stops repeating. A new alarm sounds again.

By default all alarms are on and latching. The alarms from the PSU (connector 1 and 2), overcurrent
and imbalance also play a sound, since you rarely look at a second monitor while gaming; a dead pin
at medium load only shows up as imbalance. *Connection lost* stays silent. *Show* is off for all of
them.

These defaults only apply when there is no `pinguard.ini` yet. PinGuard writes the file with all
settings, so later versions with different defaults don't change an existing setup.

The same dialog lets you show or hide each metric, the rails, the yellow warning line, the average
line and the history chart.

### Data source

Right-click → *Data source …* shows whether the PSU was found on USB and whether Afterburner is
delivering PSU values, and lets you choose:

- **Automatic** (default): Afterburner while it delivers all six pins of every connector it reports,
  otherwise directly from the PSU. When you close Afterburner, PinGuard continues without a gap;
  after a crash or hang of Afterburner the switch takes about 10 seconds. Once Afterburner has been
  delivering again for five seconds, PinGuard goes back to it. This way two programs normally don't
  query the PSU at the same time. The exception: if only some of the PSU entries are ticked in
  Afterburner, PinGuard reads the PSU directly while Afterburner keeps querying it too. If direct
  reading is not possible, PinGuard shows the partial values from Afterburner.
- **Always directly from the PSU (USB):** works without Afterburner.
- **MSI Afterburner only:** PinGuard never queries the PSU itself.

When PinGuard reads directly, the tooltip of a PSU alarm also names the reason the PSU gives:
pin overcurrent, imbalance or above 18 A. If the PSU does not answer the query for its alarm status,
the PSU alarms show as not evaluated. The GPU power is not available then, because it comes
from Afterburner. *Queries per second* (1, 2 or 5) applies to direct reading only.

PinGuard only ever sends read requests to the PSU. It cannot change fan, protection or any other
setting of the PSU.

The first time PinGuard starts, it asks once which source to use. The connection dot's tooltip
names the source currently in use.

### Event log

PinGuard appends a line to `%APPDATA%\PinGuard\events.csv` for every new alarm: time, alarm type,
all 12 pin currents, 12 V voltage and connector power (semicolon-separated, decimal point). At
1 MB the file is renamed to `events.old.csv`, replacing an older one, and a new one is started. If
the file is locked, for example because it is open in Excel, PinGuard keeps up to 200 lines and
writes them with the next alarm. Turn the log off or open the folder via right-click → *Event log*.

Alarm types are `alarm1`, `alarm2`, `overcurrent` and `imbalance`. A lost connection is logged
with its cause: `offline` (Afterburner not running), `stalled` (Afterburner not responding),
`nopsu` (no PSU entries), `novalues` (PSU entries without values), `nodevice` (no PSU found on
USB) or `noanswer` (PSU found, but not answering). Versions up to 0.1.1 wrote
`nodata` for all of these.

### Language

English and German. By default PinGuard follows the Windows display language. You can change it
via right-click → *Language*; it applies immediately.

## Command line

```
pinguard.exe [--topmost] [--minimized] [--mock | --mock2] [--source auto|hid|mahm]
```

- `--topmost` starts the window always on top. This stays on until you turn off *Always on top* in
  the menu.
- `--minimized` starts minimized, or only as the notification area icon if *Minimize to
  notification area* is on.
- `--source` uses this data source for one run instead of the saved one: `auto`, `hid` (directly
  from the PSU) or `mahm` (Afterburner). *Data source …* is greyed out for that run.
- `--mock` shows simulated data (including overcurrent, imbalance and a short dropout) so you can
  try PinGuard without the hardware; `--mock2` does the same with both connectors in use. Simulated
  alarms are not written to the event log, and a trial run before the first real start leaves no
  settings behind.

A second start only brings the running window to the front, so close PinGuard before you try
`--mock`.

## Building from source

```bash
cargo build --release
```

Requires Rust with the MSVC toolchain. The result is `target\release\pinguard.exe`.

## Disclaimer

PinGuard is a monitoring aid. It is not affiliated with or endorsed by MSI, and there is no
guarantee that it detects every fault or prevents damage to the connector, the cable or your
hardware.

## License

MIT, see [LICENSE](LICENSE).
