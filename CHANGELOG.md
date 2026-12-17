# Changelog

What changed in each DMonitor release. The newest is at the top; "Unreleased" is what the
next release will contain.

## Unreleased

**New**
- **The first start follows the system language:** Hungarian on a Hungarian Windows, macOS or Linux, English otherwise. A language picked in Settings → Language stays as it is.
- **CPU package power on Intel Macs** (SMC `PCPC`), under the CPU.
- **Per-core temperatures on Intel Macs** (SMC `TC<n>C`): *Cores (Max)* with each core under it.
- **Fans by name on Macs** ("Left side", "Right side" from the SMC) and how fast each runs against its maximum, in %.
- **Network ports by name on macOS:** "Wi-Fi (en0)" instead of "en0"; Thunderbolt ports show only once they carry traffic.

**Fixed**
- **Updating no longer gets stuck at "Restarting".** With *Keep running in the tray* on, the old version hid itself in the tray instead of quitting, so the new one could not take over until you quit DMonitor by hand. The old version now quits; and if an older one (0.1.8 or earlier) still hides, the new version closes it after 15 seconds and starts. The same fix applies to *Restart as administrator*, where the new copy now also waits for the old one to close.
- **Memory in use on macOS** is now counted as Activity Monitor counts it (app memory, wired and compressed). It showed far too little before: 28 % on a Mac that Activity Monitor showed at 68 %. (Contributed by PowerGame2002.)
- **Total system power was missing on Intel Macs:** their SMC reports `PSTR` as a signed fixed-point value (`sp87`), which was not decoded.
- **Two "Battery" temperatures on Macs:** the SMC's is now *Battery (SMC)*, and sensors that share a label get a number.

## 0.1.8

**New**
- **Switch the graph to another sensor of the same device:** under the big graph, one button per main value (temperature, load, power, clock, fan, voltage…) and a list of every sensor of the device. Clicking an overview card opens its device here, so you can go on to the GPU's load, power or clock from its card.
- **The card shows your pick:** what you choose under the big graph becomes the small graph along the bottom of that device's overview card, and its value is written on the card in the graph's color (for example the GPU's clock), unless the tile or the ring already shows it. The choice stays after a restart. Picking the hottest temperature again returns the card to its default. The card's tooltip names what it graphs.

**Privacy**
- **The computer's name is hidden by default:** it no longer shows in the header, on snapshots or in copied text, as a computer's name often includes its owner's name and snapshots are made to be shared. Settings → Privacy → *Show the computer name* brings it back.

**Security**
- Windows, "Start DMonitor when I sign in" as administrator: the startup task's definition is no longer written to the Temp folder, where another program could swap it before it was registered and get a task that runs its own command as administrator at every sign-in. It is now written in DMonitor's Program Files folder, which only administrators can change, and turning the option off also clears a definition a cut-short registration left there. (Contributed by PowerGame2002.)
- The updater no longer installs a release that has no published SHA-256 checksum; it asks you to download it from the releases page instead. Every DMonitor release has one, so updates work as before. (Contributed by PowerGame2002.)

**Fixed**
- The graph's header: the NOW / MIN / MAX / AVG values no longer cover the sensor's name, and all four show.
- Graph axis: a narrow range (such as 61–64 °C) no longer repeats the same whole number; it shows one decimal.
- DMonitor comes to the front when you start it, also after the administrator (UAC) prompt, instead of opening behind the active window.
- Overview cards: the ring and the temperature tile no longer crowd the device's name.
- Windows: GPU sensors pinned to the tray, favorites, hidden GPUs and other GPU settings are no longer lost when the computer restarts. (A GPU's id included a number Windows changes at every boot.) Settings saved by earlier versions are carried over.

## 0.1.7

**New**
- **Load rings on the overview cards:** the CPU's and GPU's load (GPU Total), the memory in use and the battery's charge as a ring that fills with the value, in the same colors as the tiles. Where a device has a temperature, its tile stays on the left and the ring sits on the right.

**Fixed**
- **Only one DMonitor runs at a time.** Starting it again (a second double-click, or the sign-in start while it already runs) no longer opens another copy: the running one comes to the front, also from the tray, and the new start closes. On Windows this happens before any administrator prompt, so starting it twice never asks UAC for nothing.

## 0.1.6

**New**
- **Overview cards** above the table: CPU, each GPU, memory, the system drive and the battery at a glance. Each card shows the hottest temperature on a tile colored like the tray tiles (or the load where there is no temperature), the load, clock, power or memory in use beside it, and a small graph. Click a card for the big graph of its value.
- **The overview cards can be turned on and off** with the new button next to *Expand* / *Collapse* (four squares), or in Settings → Display → *Show overview cards above the table*. They are on at the first start.
- **GPU Total:** a new first row under the GPU's loads, the busiest engine, as Task Manager reports a GPU's load. The "GPU" row alone can stay low while video encoding or copying keeps the card busy and warm.
- **Settings → Privacy:** what DMonitor does with data, in plain words: everything stays on this computer, nothing is collected or sent; the only automatic connection is the update check to GitHub, which can be turned off. A one-time note says so at the first start.
- **Open-source licenses:** the full license texts of every crate and font built into DMonitor are now inside the program (Settings → About → *Open-source licenses*, or `dmonitor --licenses`) and in the Linux and macOS packages.

**Fixed**
- **Start at sign-in (Windows, as administrator):** the task now runs a copy of DMonitor in Program Files, which only administrators can change, instead of the exe wherever it was (Downloads, for example), where any program could have replaced it before the next sign-in. A task set up with 0.1.5 is moved over automatically the next time DMonitor runs as administrator. Turning the option off removes the copy again.
- The download page and README said code signing was on its way; releases are not code-signed yet, and the texts now say so.

## 0.1.5

**New**
- **Start at sign-in** (Settings → Startup). On Windows, while DMonitor runs as administrator, a Task Scheduler task starts it as administrator without a UAC prompt, on battery too; otherwise an entry under Startup apps. macOS: a LaunchAgent. Linux: an XDG autostart entry.
- **Start minimized** when started at sign-in, or hidden in the tray with *Keep running in the tray*, without taking the focus.

## 0.1.4

**Fixed**
- *Keep running in the tray* did nothing until a sensor was pinned to the tray. Now the DMonitor icon stands in the tray while no sensor is picked.

**New**
- With *Keep running in the tray*, minimizing also hides the window in the tray.
- Settings → Tray: an *Add a sensor…* list.

## 0.1.3

**New**
- Tray tiles colored by temperature (cyan, green, yellow from *Warm from*, red from *Hot from*); loads use the same scale.
- macOS: the same colored tiles in the menu bar.
- *Keep running in the tray when the window is closed*.
- Settings → Tray: live preview of the tiles and, on Windows, a *Taskbar settings…* button.

## 0.1.2

**New**
- Values in the tray: right-click a temperature, load or power sensor → *Show in tray*.

**Fixed**
- macOS: the system and data volumes of an APFS container showed as two drives.
- macOS: the CPU clock, which macOS only reports as the rated maximum, moved to the CPU's tooltip.
- macOS: no NVIDIA option in Settings.
- Settings scroll when they don't fit the window.

## 0.1.1

**New**
- Linux and macOS versions.
- Releases are built on GitHub Actions; code signing through SignPath Foundation is being set up.

## 0.1.0

- First release.
