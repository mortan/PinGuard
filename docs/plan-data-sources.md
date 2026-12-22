# Plan: Own data sources for PinGuard (reading the PSU without Afterburner)

As of 2026-12-22: **`HidSource` and the source selection are implemented** (`src/source/hid.rs`,
`auto.rs`, `src/source_dlg.rs`); section 7 describes the design and 7.1 what differs from it.
Measurement results are in 6.1 to 6.3. This file collects everything needed to extend PinGuard with its own data
sources later. It can be used on its own. Evidence and derivations (function addresses, hashes,
log excerpts) are covered in detail in `docs/hid-protocol-analysis.md`.

Labels: **[confirmed]** = seen in code or observed live, **[derived]** = conclusion,
**[open]** = still to be clarified.

---

## 1. Starting point (v1)

- PinGuard reads the values from Afterburner's shared memory `MAHMSharedMemory`. It is filled
  by the Afterburner plugin `Plugins\Monitoring\PSU.dll`, which polls the PSU via USB HID.
  Layout, source names and connection logic: `src/source/mahm.rs`, `README.md`.
- The data source is swappable via the trait `PsuSource` (`src/source/mod.rs`):
  ```rust
  pub enum Reading { Data(PsuSnapshot), NoPsu, Offline }
  pub trait PsuSource { fn poll(&mut self) -> Reading; fn period_ms(&self) -> u32; fn name(&self) -> &'static str; }
  ```
  `MahmSource` and `MockSource` (`--mock`, `--mock2`) exist. New sources only need this
  trait; nothing changes in the display.
- `PsuSnapshot` (`src/model.rs`) consists of one `Option<f32>` per value (indices in
  `model::idx`). New values (AC voltage, OCP status with reason) get new fields there.
- Constraint: resource usage must stay minimal (today 14 MB WS, 3 MB private, 0.03 % CPU,
  no GPU). Do not load D3D (otherwise RTSS injects itself), redraw only on new data.

## 2. Options at a glance

| | A: Lower Afterburner period | B: `HwinfoSource` | C: `HidSource` (own USB access) |
|---|---|---|---|
| Effort | setting, 0 code | ~200–250 lines, ½ day | ~300–400 lines, ~1.5 days incl. measurement test |
| Without Afterburner | no | yes (needs HWiNFO) | yes |
| Risk to the PSU | none | none | low (whitelist, see 5.6) |
| Rate | configurable (default 1 s) | 2 s (configurable in HWiNFO) | free, sensible 1–5 Hz |
| OCP/alarm status | 0/1 per connector | **none** | **with reason** (pin OCP/imbalance/18 A) |
| Extra values | – | total runtime, min/max/avg | AC voltage, protection alarms, OCP thresholds, runtime, serial no. |
| Pitfalls | – | free version: shared memory time-limited | 4th reader on the device, firmware updates |

**Recommendation (from the analysis):** implement C, but in stages and as an **additional**
source with MAHM as fallback. B is a cheap, risk-free fallback but does not replace C.
Try A once beforehand; it costs nothing.

## 3. Order of implementation

1. **Without own access (risk-free)**
   - [ ] Test option A: in Afterburner, Settings → Monitoring → set the hardware polling
         period to 250 ms. Do the PSU values in PinGuard change more often than once per second?
   - [ ] In `MSI Afterburner\Plugins\Monitoring\PSU.cfg`, set `EnableLog = 1` under `[Debug]`
         and restart Afterburner. `PSU.log` then contains the device list, the handshake
         string and, **once, all 30 decoded words of the READ_ALL block**. Use this to
         interpret the unknown words 22–30 (5.4). Afterwards set `EnableLog = 0` again.
   - [ ] As administrator, check in Process Explorer or with `handle.exe -a -p HWiNFO64`
         whether HWiNFO holds a handle to `\BaseNamedObjects\MSI_PSU_Mutex` and to the HID device.
2. **Measurement test (only after explicit approval by the user)**, see section 6.
3. **Implement `HidSource`** (section 7). Rate depending on the measurement test: 2–5 Hz if
   the firmware updates faster than 1 Hz and no collisions occur, otherwise 1 Hz.
4. **Optional `HwinfoSource`** as another fallback (section 8).
5. **Extend the display** (section 9).

---

## 4. Device and access

- USB `VID_0DB0 & PID_AA6F` ("MPG Ai1300TS"), HID interface `HID\VID_0DB0&PID_AA6F\…`
  **[confirmed]**.
- HID caps: UsagePage `0xFF00` (vendor-defined), Usage `0x0001`,
  Input = Output = **65 bytes** (report ID 0 + 64 payload bytes), **no feature reports**
  **[confirmed]**.
- Other models with the same protocol: `0xE749` MEG Ai1000P, `0x56D4` MEG Ai1300P
  (multi-rail layout), `0xC9EB` MEG Ai1600T (totals only), `0x808C` MPG Ai1600TS
  (same layout as Ai1300TS) **[confirmed]**.
- Who accesses it today **[confirmed/derived]**:

  | Program | Rate | Mutex `Global\MSI_PSU_Mutex` |
  |---|---|---|
  | Afterburner PSU.dll | 1 s (`HwPollPeriod`) | **only during handshake**, cyclic E0/C1 queries **without** mutex; `hid_read` blocks **without timeout** |
  | MSI Center (module "Power Supply Unit") | profile timer 60 s, monitor rate [open] | around **every** transaction, reopens the device per transaction |
  | HWiNFO64 8.60 | 2 s | [open] |

  PinGuard would be the fourth reader.
- Windows delivers every input report to **every** open handle. Responses to other
  programs therefore also land in PinGuard's queue (and vice versa).

## 5. Protocol

### 5.1 Transaction [confirmed]

```
HidD_FlushQueue(handle)                 // discard old input reports
out = [0u8; 65]
out[0] = 0x00                           // report ID
out[1] = type                           // 0x51 READ | 0xFA HANDSHAKE   (0x50 WRITE: NEVER)
out[2] = register
WriteFile(handle, out, 65)
ReadFile(handle, in, 65)                // with timeout (overlapped)!
// With Windows WriteFile+ReadFile, in[0] = report ID (0); hidapi strips it.
// Check echo: in[1] == type && in[2] == register  (with hidapi: in[0], in[1])
// Payload from in[3]                              (with hidapi: from in[2])
```

The analysis gives offsets from hidapi's point of view (without the report ID byte).
**All byte offsets below are also counted without the report ID.** With raw `ReadFile`,
add 1.

### 5.2 Command types and registers [confirmed, names from MSI Center `cPSU.CMD`]

Type (byte 1): `0x51` READ, `0x50` WRITE (**never send**), `0xFA` HANDSHAKE (with register
`0x51`; the response from byte 2 is an ASCII string with identifier/version).

| Register | Name | Content | For PinGuard |
|---|---|---|---|
| `0xE0` | READ_ALL | all measurements in one block (5.3) | **cyclic** |
| `0xC1` | OCP12V2x6_STATE | hardware OCP status per connector (5.5) | **cyclic** |
| `0xE1` | READ_ALERTSTATUS | protection alarms, one byte each (6.2) | rarely (10 s) |
| `0x20` | VIN | AC input voltage | **not answered by the Ai1300TS (6.1), do not send** |
| `0xD0` / `0xD1` | RUNTIME_NOW / TOTAL | runtime, u32 seconds | optional |
| `0x10`–`0x13` | MFR_ID / MODEL / REVISION / SERIAL | ASCII | once |
| `0x42` | READ_FANDUTY | fan duties and zero-fan flag (6.2) | optional |
| `0xC0` | OCP configuration | thresholds and times, one u8 each (layout [open]) | not for now (not in the whitelist) |
| `0x41`, `0x43`, `0xC2` | fan mode, zero fan, buzzer | settings | **not needed** |
| `0xF1` | SAVE_SETTING | store settings permanently | **never** |

The individual registers `0x24`–`0x2C`, `0x30`, `0x40` return the same as READ_ALL and are
not needed.

### 5.3 READ_ALL (`0x51 0xE0`) on the Ai1300TS [confirmed]

Word *i* = little-endian u16 at byte `2 + 2·i`, each LINEAR11 (5.4).

| Word | Bytes | Value | Unit | MAHM name |
|---|---|---|---|---|
| 0 | 2–3 | 12 V current | A | PSU 12V current |
| 1 | 4–5 | 5 V current | A | PSU 5V current |
| 2 | 6–7 | 3.3 V current | A | PSU 3.3V current |
| 3–8 | 8–19 | connector 1, pins 1–6 | A | PSU 12VHPWR1_1…6 current |
| 9–14 | 20–31 | connector 2, pins 1–6 | A | PSU 12VHPWR2_1…6 current |
| 15 | 32–33 | output power (DC, `P_Out`) | W | PSU power |
| 16 | 34–35 | efficiency | % | PSU efficiency |
| 17 | 36–37 | temperature | °C | PSU temperature |
| 18 | 38–39 | fan | RPM | PSU fan speed |
| 19 | 40–41 | 12 V voltage | V | PSU 12V voltage |
| 20 | 42–43 | 5 V voltage | V | PSU 5V voltage |
| 21 | 44–45 | 3.3 V voltage | V | PSU 3.3V voltage |
| 22–30 | 46–63 | unknown | [open] | – (interpret with `EnableLog`) |

`PSU power` is the DC output power. AC input is ≈ `P_Out / (Eff / 100)`.

### 5.4 LINEAR11 [confirmed]

```rust
fn linear11(w: u16) -> f32 {
    let exp = (w as i16) >> 11;                     // 5 bits, signed
    let mant = ((w << 5) as i16) >> 5;              // 11 bits, signed (PMBus-compliant)
    (mant as f32 * (exp as f32).exp2()).max(0.0)    // measurements are >= 0
}
```

PSU.dll always evaluates the mantissa unsigned (`w & 0x7FF`). For values ≥ 0 this is
identical. The exponent differs per value: pins in 1/16 A (−4), 12 V voltage in 1/64 V (−6),
see 6.1. (The earlier guess of 1/256 V was wrong: 3092 does not fit into 11 bits.)

Test vectors from raw words: 6.5625 A = 105 × 2⁻⁴ → `0xE069`; 12.078 V = 773 × 2⁻⁶ →
`0xD305`; 654 W = 327 × 2¹ → `0x0947`. Fixtures: `tests/fixtures/`.

### 5.5 OCP status (`0x51 0xC1`) [confirmed/derived]

- Connector 1: status byte at **byte 2**, connector 2: at **byte 23** (`2 + 0x15`) [confirmed].
- Values (enum `OCP_12V2x6_Status`): `0` Normal, `1` OCP_Point (pin overcurrent),
  `2` Current_Diff (imbalance), `3` OCP_18A [confirmed].
- Each connector block continues with `RunTime` (u32), `TotalTime` (u32) and 6 pin currents
  (u16), 21 bytes per block in total [derived]. Whether these are live values or values at
  the time of tripping is [open].
- The status is set by the firmware and presumably stays until reset [derived]. Short
  overcurrents are therefore visible even at 1 Hz. That is more valuable than a high
  polling rate.
- Afterburner only reads `C1` with `SoftwareAlarm = 0` in `PSU.cfg` (user's setting: 0).
  With `1`, the plugin computes the alarm itself (`MaxCurrent` / `CurrentDif`).

### 5.6 Safety rule: whitelist

Reads and writes differ in the type byte. There are no feature reports. Therefore:

- Hard-compiled whitelist, **no generic send API**.
- **Product (binding):** `FA 51`, `51 E0`, `51 C1`. Nothing else.
- **Measurement tool `examples/hid_probe.rs` only:** in addition `51 r` with
  `r ∈ {0xE1, 0xD0, 0xD1, 0x10, 0x11, 0x12, 0x13, 0x42}`.
- `0x20` was in the list from the analysis and is removed: the Ai1300TS does not answer it (6.1).
- All other bytes of the report are 0.
- Only registers that Afterburner or MSI Center read themselves. Whether a read command on
  an unknown register has side effects cannot be verified.
- Unit test ensuring that the report builder only produces whitelisted combinations.

---

## 6. Measurement test (before implementation, only with approval)

Small separate test program, e.g. `examples/hid_probe.rs` or a `--hid-probe` switch.
It sends only whitelisted commands, under the mutex.

1. Open the device, handshake, read `0x10`–`0x13` once and log them.
2. For 30 s, send `0x51 0xE0` at 10 Hz. Log raw words with timestamps and count how often
   the pin words change → actual update rate of the firmware.
3. Log `C1`, `E1`, `D0`, `D1`, `0x20`, `0x42` raw once each and compare with the display in
   MSI Center / HWiNFO → clarify formats.
4. In parallel, check whether Afterburner reports errors: watch Afterburner monitoring for
   gaps, or set `EnableLog = 1` and search `PSU.log` for "Failed to update data".
   Caution: PSU.dll reads without a timeout. If the firmware dropped a request on a
   collision, Afterburner's polling thread would hang. Abort criterion: Afterburner's PSU
   values freeze → stop the test immediately, restart Afterburner.
5. Check whether `CreateFileW` with read and write access works **without admin**
   (Afterburner runs elevated, PinGuard does not). Without write access no request is
   possible; then only MAHM or HWiNFO remain.
6. Save the results as fixtures (`tests/fixtures/e0_*.bin`, `c1_*.bin`).

### 6.1 Results of the measurement test (2026-12-22) [confirmed]

Run with `examples/hid_probe.rs` (whitelist only, under the mutex, not elevated) while
Afterburner (1 s) and HWiNFO64 were polling; MSI Center was not running. One short pass
(3 s at 2 Hz) and one full pass (30 s at 10 Hz). Fixtures: `tests/fixtures/e0_*.bin`,
`c1_ai1300ts_normal.bin` (64 bytes each, hidapi view without the report ID).

- **Direct reading works without Afterburner's help and without admin rights.** Opening the
  device read/write and `CreateMutexW("Global\MSI_PSU_Mutex")` both succeed from a
  non-elevated process.
- **Coexistence:** 315 of 315 transactions in the full pass succeeded: no timeout, no foreign
  response, 2.6 ms on average, 3.0 ms at most. Afterburner's timestamp kept advancing during
  and after the test and its PSU values in MAHM kept changing; Afterburner and HWiNFO stayed
  responsive. `PSU.log` was not enabled, so single lost Afterburner cycles are not ruled out.
- **Firmware update rate is at least 10 Hz:** 299 of 299 consecutive E0 blocks differed, the
  pin words in 252 of them.
- **E0:** words 0–21 as in 5.3 and plausible against Afterburner (e.g. 654 W, 94.4 %, pins
  5.6–5.9 A, 12.078 V). **Words 22–30 are all zero.** Exponents seen: pins −4 (1/16 A),
  12 V current −2, 12 V voltage **−6 (1/64 V)**, 5 V and 3.3 V voltage −7, efficiency −3,
  power +1 (2 W steps), fan +2, temperature 0.
- **`0x20` (VIN) is not answered by this firmware** (read timeout, no echo). It was sent
  twice in the short pass and dropped afterwards. AC voltage is therefore not available, and
  an unanswered request is exactly what must be avoided next to Afterburner: `0x20` is
  removed from the whitelist.
- **`0xD0` / `0xD1`:** little-endian u32 **seconds** from byte 2 (both advanced by 31 in
  31 s). `D0` = time since power-on, `D1` = total runtime.
- **`0xC1`:** layout as derived in 5.5. With status 0 the runtimes are 0 and the six pin
  words are `0xE000` (0 A) while E0 showed about 6 A per pin, so the block holds the values
  **at the time of tripping**, not live values. Not yet seen with a tripped status.
- **`0xE1`:** all zero without an alarm; layout in 6.2.
- **`0x42`:** payload `00 00 00 01` with the fan stopped (0 RPM); layout in 6.2 (duties 0,
  zero fan enabled).

### 6.3 Collision test next to Afterburner (2026-12-22) [confirmed]

`hid_probe OUTDIR stress|mixed SECONDS [HZ]`, run while Afterburner (1 s, E0 + C1, no mutex)
and HWiNFO64 were polling and a game was drawing 400–700 W; MSI Center not running.

| Stage | Load from the probe | Queries | Timeouts | Foreign responses | Slowest |
|---|---|---|---|---|---|
| `stress 120 0` | E0 back to back, about 500 per second | 59 933 | 0 | 1 | 3.2 ms |
| `mixed 300 10` | E0 and C1 alternating at 10 Hz | 3 001 | 0 | 0 | 3.3 ms |

- In the stress stage a probe transaction was in flight practically all the time, so each of
  Afterburner's roughly 240 requests in those two minutes overlapped one of ours. None was
  lost on our side, and Afterburner's timestamp and PSU values kept advancing during and
  after both stages: **the firmware answers overlapping requests one after the other instead
  of dropping one.**
- Not covered: `PSU.log` was off, so single Afterburner cycles discarded for an echo
  mismatch (harmless, 6.1) were not counted; no run over hours; MSI Center not running.
- Consequence: the hang described in 6.1 could not be provoked. The `auto` rule (Afterburner
  first) stays as decided; the warning for `hid` next to Afterburner can be worded as a
  rare, unobserved case.

### 6.2 Layouts from MSI Center's module (2026-12-22) [confirmed in code]

Read from the IL of `API_Power Supply Unit.dll` 1.0.0.38 (SHA-256 `f7833895…74bb`, class
`cPSU`), metadata only, nothing executed. MSI Center indexes its buffer including the report
ID; the offsets below are converted to the hidapi view used elsewhere in this file.

- **`0xE1` (`GET_ALERTSTATUS`) is one byte per alarm, not a bit field.** Byte `2 + i` ≠ 0
  means alarm `Alert_Index_TS[i]` is active. For the Ai1300TS / Ai1600TS (18 entries):

  | Byte | Alarm |
  |---|---|
  | 2, 3, 4 | OCP 12 V, OCP 5 V, OCP 3.3 V |
  | 5–10 | OCP 12V-2x6 connector 1, pins 1–6 |
  | 11–16 | OCP 12V-2x6 connector 2, pins 1–6 |
  | 17, 18, 19 | OPP, OTP, fan |

  The TS models report **no** OVP, UVP or AC alarm (those exist only in the tables of the
  other models).
- **`0x42` (`GET_FAN_DUTY`):** byte 2 `ActualDuty`, byte 3 `CalcDuty`, byte 4 `SetDuty`,
  byte 5 `ZeroFanEnable` (1 = on); the last two only on the TS models. The duty unit is
  presumably percent [derived from the names].
- **`0xC1` (`GET_OCP12V2x6_STATE`):** exactly the layout of 5.5. Byte 2 status, bytes 3–6
  `RunTime` (u32 LE), 7–10 `TotalTime` (u32 LE), 11–22 six LINEAR11 pin currents; connector 2
  the same from byte 23 (status 23, times 24–31, pins 32–43). MSI Center writes the raw block
  to its log as an error whenever a status is non-zero. Together with the zero values seen
  in 6.1 this is the record of the trip: run time, total run time (seconds, as `D0`/`D1`)
  and the pin currents at that moment [derived]. How and when the firmware clears it is
  still unknown. (MSI Center itself reads pin 6 of connector 2 from one byte twice, a bug
  on its side.)
- **`0x20` (`GET_VIN`):** MSI Center returns without sending anything for the Ai1300TS and
  Ai1600TS. This matches the timeout in 6.1: the TS models have no VIN register.
- **`0xD0` / `0xD1`:** u32 LE from byte 2, as measured.
- **Why a lost request matters (PSU.dll, re-checked 2026-12-22):** the E0/C1 exchange runs
  synchronously inside the exported `GetSourceData`, i.e. on the Afterburner thread that asks
  the plugin for values, with a blocking `hid_read`. A failed E0 keeps the previous block
  and is only logged with `EnableLog = 1` ("Failed to update data"); a failed C1 is ignored
  silently.
- **Handshake:** `"MPG Ai1300TS"`; `0x10` `"MSI"`, `0x11` `"MPG Ai1300TS"`, `0x12` `"10"`.

## 7. Implementing `HidSource` (`src/source/hid.rs`)

- **Device discovery:** `SetupDiGetClassDevsW(&GUID_DEVINTERFACE_HID, …, DIGCF_PRESENT | DIGCF_DEVICEINTERFACE)`
  → `SetupDiEnumDeviceInterfaces` → `SetupDiGetDeviceInterfaceDetailW` → open path →
  `HidD_GetAttributes` (VID `0x0DB0`, PID `0xAA6F`, optionally `0x808C`) and `HidD_GetPreparsedData`
  + `HidP_GetCaps` (UsagePage `0xFF00`, report lengths 65).
- **Opening:** `CreateFileW(GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE,
  OPEN_EXISTING, FILE_FLAG_OVERLAPPED)`. **Keep the handle open** (like PSU.dll). On errors,
  close it and search again with a 2–5 s backoff (like `MahmSource`).
- **Transaction:**
  1. `CreateMutexW(None, false, "Global\\MSI_PSU_Mutex")` once; per transaction
     `WaitForSingleObject(mutex, 200)`. On `WAIT_TIMEOUT` skip the cycle, on
     `WAIT_ABANDONED` continue normally. Then `ReleaseMutex`.
  2. `HidD_FlushQueue` → `WriteFile` (overlapped, timeout ~100 ms) → `ReadFile` (overlapped,
     timeout ~100 ms, otherwise `CancelIoEx`).
  3. Check the echo. Discard foreign responses (different register) and read at most 2
     more reports, then give up. On failure, keep the last value.
- **Rate:** cyclic `E0` + `C1` (the measurement test supports 2–5 Hz), `E1` every 10 s. Use the same commands as Afterburner where possible; then foreign
  responses in our own queue have the same content and are harmless.
- **Mapping:** LINEAR11 → `PsuSnapshot` per table 5.3. `GPU_W` is not available via HID;
  if needed, keep taking it from MAHM or drop it.
- **Source selection** (decided 2026-12-22): three modes, INI key `source`, flag `--source`.
  - `auto` (default): **Afterburner first.** Use MAHM while it delivers all six pins of every
    connector it reports, otherwise read the PSU directly. Two programs poll at the same time only if the
    user chose it or if Afterburner publishes just part of the pins; if direct reading fails then,
    Afterburner's partial values are shown.
    The fallback happens in the same query (no gap, nothing latched); the way back only after
    Afterburner has delivered for 5 s. Latched alarms and peaks survive a switch.
  - `hid`: always direct. If MAHM delivers PSU values at the same time, the source dialog
    shows a warning about the blocking read in Afterburner (6.1).
  - `mahm`: Afterburner only, as in v1; nothing is ever sent to the PSU.
  - One more option: `hid_rate` = 1, 2 (default) or 5 queries per second; the timer runs
    every 250 ms, at 5 queries per second every 200 ms, so the window redraws at most four or five
    times per second.
- **UI:** a menu entry "Data source …" below "Settings …" opens a small second
  dialog: found/not found for PSU and Afterburner, the three modes as radio buttons, the
  rate, the read-only note. No submenu, because status and warning need room.
- **First start:** a new installation (no INI) gets a one-time welcome dialog with what was
  found and `auto` preselected; if nothing is found it lists the two checks (internal USB
  cable, supported model) and PinGuard keeps searching. An update from an older version
  (INI without `source`) shows no dialog, since `auto` behaves as before for Afterburner users.
- **Display:** the tooltip of the connection dot names the active source (`name()`); with the
  direct source the tooltip of a PSU alarm names the trip reason.
- **Firmware protection** (not implemented, see 7.1): check the handshake string and PID. With an
  unknown version keep reading, but show "untested firmware" in the UI.
- **Cargo features:** `Win32_Devices_HumanInterfaceDevice`,
  `Win32_Devices_DeviceAndDriverInstallation`, `Win32_Storage_FileSystem`, `Win32_System_IO`.
  No additional crates.
- **Tests:** LINEAR11 (test vectors), parsing of the E0/C1 fixture blocks, whitelist test,
  echo check.
- **Measure resources again after integration** (target unchanged: < 15 MB WS, ≈ 0 % CPU,
  0 GPU; result in 7.1). With a higher polling rate, only track peaks and redraw at 2–4 Hz (not
  implemented, every new reading is drawn).

### 7.1 Implemented, and what differs from the design above

- **Whitelist in the product (5.6):** only the handshake, `E0` and `C1`. The other registers of 5.6
  are used by `examples/hid_probe.rs` only.
- **Alarm status:** unknown until `C1` has been read. After three failed reads in a row it is unknown
  again and retried only every 2 s; it is forgotten when the connection is dropped.
- **Timeouts:** mutex 30 ms, write 50 ms, read 60 ms (the query runs in the window thread; the
  PSU answers in 2 to 3 ms). Two missed queries keep the last values, the third reports
  "PSU not answering" and reopens the device after 2 s.
- **Not built:** a source label drawn in the window, a notice or event log line for a switch,
  the "untested firmware" notice, AC and protection alarm displays (section 9), `HwinfoSource`
  (section 8). `GPU_W` is empty while reading directly.
- **Checked on the real PSU:** values in direct mode against Afterburner, the first-start
  dialog, automatic mode with Afterburner running, resources (15.5 MB working set, 3.4 MB
  private, 0.05 % CPU, 4 threads at 2 queries per second). **Not checked:** the "Data source"
  dialog on screen, the automatic fallback with the real Afterburner stopped, a tripped alarm
  with its reason, standby, unplugging the cable.

## 8. Optional: `HwinfoSource` (`src/source/hwinfo.rs`)

- Read shared memory `Global\HWiNFO_SENS_SM2` (`OpenFileMappingW` + `FILE_MAP_READ`);
  "Shared Memory Support" must be enabled in HWiNFO (user's setting: `SensorsSM=1`).
- Header (publicly documented, check against the HWiNFO SDK when implementing): signature
  `'HWiS'`, version 2, revision 1, `poll_time` (i64), offsets/sizes/counts of the sensor
  section (here 29 × 392 bytes) and the reading section (163 × 460 bytes), polling period
  (2000 ms).
- Reading: type, sensor index, reading ID, label (ANSI and UTF-8), unit,
  `Value/Min/Max/Avg` as f64.
- Sensor "MSI MPG Ai1300TS" (ID `0xF5000917`). Pins e.g. reading IDs
  `0x04000010…15` (label "+12V-2x6_1 Pin1…6 Current"). **Look up by sensor name and
  label/ID, not by index.** Stale detection via `poll_time`, as with MAHM.
- Provides pins, rails, temperature, fan, P_Out, efficiency and total runtime. **No**
  alarm or OCP status. Connector 2 only appears when it is in use.
- In the **free** HWiNFO version, shared memory is time-limited (presumably 12 h, not
  verified). The user has a license.

## 9. Display extensions (after `HidSource`)

- Status line: replace or supplement ALARM C1/C2 with the actual reason
  ("PIN OCP", "IMBALANCE HW", "18 A"). Latched as before.
- New metric "AC": input voltage (V) and AC power (`P_Out / Eff`).
- Protection alarms from `E1` (OVP/UVP/OCP/OPP/OTP/fan/AC) as a combined chip once the
  bit layout is clarified.
- Show the source in the notice/tooltip ("HID", "Afterburner", "HWiNFO").
- With faster polling: per-pin peaks from all samples, display still at ≤ 4 Hz.

## 10. Open questions

| Question | How to clarify |
|---|---|
| ~~Meaning of READ_ALL words 22–30~~ | answered in 6.1: all zero |
| ~~Firmware update rate~~ | answered in 6.1: at least 10 Hz |
| ~~Layout of E1, meaning of 0x42, C1 block~~ | answered in 6.2 from MSI Center's module (PSU.dll does not contain them: it only ever sends `FA 51`, `51 E0` and `51 C1`) |
| How and when the firmware clears a tripped C1 status | only observable after a real trip |
| Layout of C0 (OCP thresholds); should C0 go into the whitelist? | only after clarifying how MSI Center reads it |
| Firmware behavior on parallel requests | 6.1: clean over 30 s at 10 Hz next to Afterburner and HWiNFO; not tested with MSI Center running or over hours |
| ~~Device access without admin~~ | answered in 6.1: works |
| Does HWiNFO use the MSI mutex? | Process Explorer / `handle.exe` as admin |
| Monitor rate of MSI Center | not decisive (respects the mutex) |

## 11. Risks

| Risk | Mitigation |
|---|---|
| A write command changes fan/OCP/buzzer settings or stores them (`0xF1`) | whitelist (5.6), no generic send API, test |
| Afterburner's polling thread hangs on a collision (reads without timeout) | low rate, same commands as Afterburner, measurement test with abort criterion |
| Afterburner occasionally loses a cycle (echo mismatch) | harmless (value 1 s old), only send E0/C1 |
| A firmware update changes the layout | check handshake/PID, "untested" notice, MAHM as fallback |
| No write access without admin | then disable the HID source, use MAHM/HWiNFO |
| MSI Center overwrites fan settings on startup | does not affect PinGuard, for information only |

## 12. Done when

- [ ] With `--source hid`, PinGuard shows the same values as Afterburner/HWiNFO (comparison as in v1).
- [ ] Runs without Afterburner, falls back to MAHM when the device is missing and reconnects
      automatically.
- [ ] Hardware OCP status with reason is displayed and latched.
- [ ] Afterburner, MSI Center and HWiNFO run in parallel without dropouts (Afterburner log clean).
- [ ] Only whitelisted commands are sent (test exists).
- [ ] Resource usage measured and updated in the README (< 15 MB WS, ≈ 0 % CPU, 0 GPU).

---

## 13. Smaller open items (independent of the above)

- [ ] Test reconnecting with the real Afterburner: quit → notice, restart → values back
      after about 2 s. So far only tested with a simulated section (`--mahm-name`); the steps
      are in `docs/test-protocol.md`, part 4.
- [ ] Optional: always show connector 2 (like MSI Center) instead of only when it carries current.

## 14. Sources

- `docs/hid-protocol-analysis.md`: full analysis with evidence (PSU.dll from
  Afterburner 4.6.7, `API_Power Supply Unit.dll` 1.0.0.38 from MSI Center, MSI Center log,
  HWiNFO64 8.60).
- `README.md`: v1 architecture, decision for GDI, measurements.
- `src/source/mahm.rs`: MAHM layout and source names.
