<p align="center"><img src="assets/dmonitor_128.png" width="96" alt="DMonitor logo"></p>

<h1 align="center">DMonitor</h1>
<p align="center"><a href="README.md">English</a> · <b>Magyar</b></p>
<p align="center">Modern hardverszenzor-monitor Windowsra, Linuxra és macOS-re, Rustban. Áttekinthető fa nézet minden szenzorral, mentett sablonokkal, grafikonokkal és egy kattintásos képmentéssel.</p>

<p align="center">
  <b>⬇ Letöltés:</b>
  <a href="https://github.com/tothdavid201/DMonitor/releases/latest/download/DMonitor.exe"><b>Windows</b></a> (DMonitor.exe)
  &nbsp;·&nbsp;
  <a href="https://github.com/tothdavid201/DMonitor/releases/latest/download/DMonitor-linux-x86_64.tar.gz"><b>Linux</b></a> (x86_64)
  &nbsp;·&nbsp;
  <a href="https://github.com/tothdavid201/DMonitor/releases/latest/download/DMonitor-macos.zip"><b>macOS</b></a> (Apple silicon + Intel)
</p>
<p align="center">
  <a href="https://tothdavid201.github.io/DMonitor/">Weboldal</a>
  &nbsp;·&nbsp;
  <a href="CODE_SIGNING_POLICY.md">Kódaláírás és adatvédelem</a>
  &nbsp;·&nbsp;
  <a href="https://github.com/tothdavid201/DMonitor/releases">Kiadások</a>
</p>

![DMonitor](docs/screenshot.png)

## Mit tud

| | |
|---|---|
| **Fa nézet** | Eszköz → szenzortípus → szenzor (→ al-szenzor, pl. magonkénti órajel), Érték / Min / Max / Átlag / Előzmény oszlopokkal |
| **Összegző kártyák** | A táblázat fölött: CPU, a GPU-k, a memória, a rendszermeghajtó és az akku egy pillantásra, a legmagasabb hőfok színes csempén (mint a tálcán), mellette a terhelés, órajel és fogyasztás, alatta kis grafikon. Kártyára kattintva nagy grafikon nyílik; az alatta lévő gombokkal az eszköz többi értékére válthatsz (terhelés, fogyasztás, órajel…), és amit ott kiválasztasz, az lesz a kártya kis grafikonja, az értéke pedig számmal is ott áll a kártyán. **Ki-be kapcsolhatók** a *Kibontás* / *Összecsukás* melletti négyzetes gombbal (vagy a Beállítások → Megjelenítés részben); első induláskor be vannak kapcsolva. |
| **Rugalmas oszlopok** | Oszlopcím húzása: **átrendezés**. Oszlopszél húzása: **szélesség**, dupla katt a szélen: **automatikus illesztés**. A fejlécen jobb klikk: oszlopok be/ki, sorrend, visszaállítás. Széles ablakban az oszlopok **arányosan széthúzódnak** (az előzménygrafikon a legjobban), a beállított szélességek a minimumok. |
| **Húzd és ejtsd** | **Eszköz** fejlécének húzása: eszközök sorrendje. **Típuscsoport** (pl. Clocks) húzása: a típusok sorrendje minden eszközben. **Kedvencek** húzása: kedvencek sorrendje. Eszközre jobb klikk: Fel / Le / sorrend visszaállítása. |
| **Sablonok** | Mentett nézetek: látható típusok, eszközök, sorrend, kinyitott csoportok, elrejtett szenzorok, oszlopelrendezés (sorrend + szélesség). Egy kattintás vagy `Ctrl+1…9`. Beépített: *All sensors, Temperatures, Thermals & Fans, Performance, GPU, Storage, Battery*. Módosítás után `•` jelzés, Mentés / Visszaállítás gomb. Indítási sablon beállítható. |
| **Típus-chipek** | Kattintás: típus be/ki. **Shift/Ctrl+kattintás vagy dupla katt: csak ez a típus, minden eszközben kinyitva.** Jobb klikk: kinyitás / becsukás mindenhol. |
| **Csoport-fejléc** | Kattintás: nyit/csuk. **Shift+kattintás: ugyanazt a típust minden eszközben nyitja/csukja.** |
| **Snapshot** 📷 | A látható sorokat **teljes hosszban** (nem csak a képernyőn látszó részt) szép PNG kártyára rendereli: logó, idő, sablonnév, mini grafikonok (a gépnév csak akkor, ha bekapcsolod). Mentés a `Képek/DMonitor` (`Pictures/DMonitor`) mappába és vágólapra. `Ctrl+S` / `F12`, 1×/2×/3× felbontás. |
| **Kedvencek** ★ | Bármely szenzor kitűzhető (dupla katt / jobb klikk), a lista tetején jelenik meg. |
| **Tálca / menüsor** | Szenzorválasztás a Beállítások → *Tálca* részben (vagy bármely hőmérséklet-, terhelés- vagy teljesítményszenzorra jobb klikk → **Megjelenítés a tálcán**), akár többre is. Mindegyik egy kis csempe lesz az értékével, és a csempe színe a hőfokot követi: hidegen cián, aztán zöld, a *Meleg ettől* értéktől sárga, a *Forró ettől* értéktől piros (a terhelés 0 és 100 % között). Windowson és Linuxon szenzoronként egy ikon, a macOS menüsorában a csempék egymás mellett. Lekicsinyített ablaknál is frissülnek. A **Fusson tovább a tálcán** opcióval a bezárás és a kis méretre váltás a tálcára rejti az ablakot (ha nincs kiválasztott szenzor, a DMonitor ikonja áll ott). A csempére kattintva megnyílik a DMonitor, jobb klikkel eltávolítható, vagy kiléphetsz. A Beállítások → *Tálca* élő előnézettel listázza őket. A Windows az új ikonokat először az óra melletti **^** nyíl alá teszi: húzd őket a tálcára (vagy használd a *Tálcabeállítások…* gombot), és a Windows ott tartja őket. |
| **Indítás bejelentkezéskor** | Beállítások → *Indítás*: **A DMonitor induljon el bejelentkezéskor** és **Indítás kis méretben** (bekapcsolt *Fusson tovább a tálcán* mellett rejtve, a tálcán indul). Windowson, amíg a DMonitor rendszergazdaként fut (ez az alapbeállítás), ez egy *DMonitor* nevű feladat a Feladatütemezőben, amely UAC-kérdés nélkül, rendszergazdaként indítja, akkuról is; különben egy bejegyzés az indítási alkalmazások között. macOS: LaunchAgent (előbb tedd a `DMonitor.app`-ot az Alkalmazások mappába). Linux: bejegyzés a `~/.config/autostart` mappában. |
| **Adatvédelem** | A Beállítások → *Adatvédelem* röviden leírja: minden ezen a gépen marad, semmit nem gyűjt és nem küld el (nincs telemetria, nincs fiók). Az egyetlen automatikus kapcsolat a frissítéskeresés a GitHubra, ez kikapcsolható. A gép neve alapból rejtve van (fejléc, képek, másolt szöveg), a *Gépnév megjelenítése* kapcsolja vissza. Az összeomlás-jelentésekből kimarad a felhasználói mappád, a bejelentkezési neved és a gép neve. Lásd: [Kódaláírás és adatvédelem](#kódaláírás-és-adatvédelem). |
| **Részletes grafikon** | Szenzorra kattintva alul nagy grafikon (utolsó 15 perc), hover-értékkel és Most/Min/Max/Átlag értékekkel. |
| **Keresés** | `Ctrl+F`: szűrés eszköz-, típus- vagy szenzornévre. |
| **CSV naplózás** | `F5`: minden szenzor CSV-be (`Dokumentumok/DMonitor/Logs`), Excel-barát. |
| **Nyelv** | Az első indításkor a rendszer nyelvét követi (magyar rendszeren magyar, egyébként angol), a Beállítások → *Language* alatt átváltható (azonnal, újraindítás nélkül). A szenzornevek angolok maradnak. |
| **Egyéb** | Eszköz-összegzés a fejlécsorban (pl. `70°C · 12% · 4.55 GHz · 16.6 W`), színezett értékek állítható hőfok-küszöbbel, °C/°F, mindig felül, kompakt sorok, szövegként másolás (`Ctrl+Shift+C`), Min/Max nullázás (`Ctrl+R`), mindent kinyit/becsuk (`Ctrl+E` / `Ctrl+Shift+E`), elrejtett eszközök/szenzorok. |

![Snapshot](docs/snapshot-temperatures.png)

## Platformok

| | Windows 10 / 11 (x64) | Linux (x86_64) | macOS 11+ (Apple silicon és Intel) |
|---|---|---|---|
| **Letöltés** | [`DMonitor.exe`](https://github.com/tothdavid201/DMonitor/releases/latest/download/DMonitor.exe), egyetlen hordozható exe | [`DMonitor-linux-x86_64.tar.gz`](https://github.com/tothdavid201/DMonitor/releases/latest/download/DMonitor-linux-x86_64.tar.gz): program, ikon, `.desktop` fájl | [`DMonitor-macos.zip`](https://github.com/tothdavid201/DMonitor/releases/latest/download/DMonitor-macos.zip): `DMonitor.app`, univerzális |
| **Hőmérsékletek** | CPU magonként (PawnIO), package, ACPI / ASUS EC, GPU, NVMe, akku | Minden hwmon chip: CPU magonként (coretemp / k10temp), GPU (amdgpu / NVML / nouveau), NVMe / SATA (drivetemp), Wi-Fi, ACPI, super-I/O, laptop EC | SMC (Intel) vagy IOHID szenzorok (Apple silicon): CPU / SoC lapkák, Intelen magonként is, GPU, SSD, akku |
| **Ventilátorok, feszültségek** | ASUS EC ventilátorok, NVIDIA GPU feszültség | A kernel által látott összes hwmon ventilátor / feszültség / áram | Ventilátorok (SMC: névvel, a maximum %-ában) |
| **Fogyasztás** | CPU package / magok / GT / DRAM (RAPL), NVIDIA GPU | CPU package / magok / DRAM (RAPL, **root**), PL1 / PL2, AMD és NVIDIA GPU | A gép teljes fogyasztása (SMC, ha a Mac közli), CPU package fogyasztás (SMC, Intel Macen) |
| **Órajelek, terhelés** | Magonként és szálanként, GPU motorok és **GPU Total** (a legterheltebb motor, mint a Feladatkezelőben) | Magonként és szálanként, AMD / Intel / NVIDIA GPU | Szálankénti terhelés, GPU terhelés (a CPU névleges órajele a buboréksúgójában) |
| **Tárolók** | NVMe állapot (SMART), aktivitás, sebesség, IOPS, késleltetés, foglaltság | Aktivitás, sebesség, IOPS, késleltetés, foglaltság csatolási pontonként; NVMe állapot (**root**) | Kötetenként foglaltság és olvasási / írási sebesség |
| **Crash Watch** | Eseménynapló: kékhalál, leállás, programösszeomlás, GPU reset, WHEA | systemd journal: kernelpánik (pstore), váratlan leállás, core dump, GPU lefagyás / Xid, MCE, OOM killer, I/O hibák | Pánik- és összeomlás-jelentések, a kernel „előző leállás oka” bejegyzése |
| **Tálca** | Értesítési terület, szenzoronként egy csempe | Rendszertálca (StatusNotifierItem: KDE és a legtöbb asztal; GNOME alatt az AppIndicator bővítménnyel), szenzoronként egy csempe | Menüsor, a csempék egymás mellett egy elemben |
| **Önfrissítés** | Kicseréli az exét | Kicseréli a programfájlt (ha a felhasználód írhatja) | Kicseréli a `DMonitor.app`-ot |

**Windows:** letöltés után indítsd el, telepíteni nem kell (hordozható módban a beállítások az exe mellett vannak, egyébként a `%APPDATA%\DMonitor` mappában). A kiadások egyelőre nincsenek kódaláírva, ezért a Windows SmartScreen figyelmeztetést mutat a letöltött exére („Ismeretlen közzétevő”): kattints a **További információ → Futtatás mindenképp** gombra. Minden kiadás mellett ott a fájlok SHA-256 ellenőrzőösszege, a beépített frissítő ezt ellenőrzi. Részletek: [Kódaláírás és adatvédelem](#kódaláírás-és-adatvédelem).

**Linux:** kicsomagolás után `./dmonitor` (X11 vagy Wayland, OpenGL). Nem kell hozzá driver és root sem; root jog csak a CPU package fogyasztását (a RAPL energiaszámlálók a Linux 5.10 óta csak rootként olvashatók) és az NVMe állapotot adja hozzá: egyszeri listához `sudo ./dmonitor --dump`. A Crash Watch a rendszernaplót (journal) olvassa: a legtöbb disztribúción a felhasználód eléri (`systemd-journal`, `adm` vagy `wheel` csoport), és az előző indítás végét csak tartós (persistent) journal mutatja. Az archívumban lévő `README.txt` leírja, hogyan kerül a DMonitor az alkalmazásmenübe.

**macOS:** kicsomagolás után a `DMonitor.app`-ot húzd az Alkalmazások mappába. Az appot az Apple nem hitelesítette (notarizálta), csak ad-hoc aláírt, ezért az első indításhoz **jobb klikk → Megnyitás** kell (vagy Rendszerbeállítások → Adatvédelem és biztonság → *Megnyitás mindenképp*). Nem használ drivert és rendszergazdai jogot. macOS-en nem érhető el: Apple siliconon a CPU package fogyasztása és a magonkénti feszültség (az Apple ezeket csak a root jogot igénylő `powermetrics`-nek adja), a meghajtók állapota (SMART) és az élő CPU-órajel (a macOS csak a névleges maximumot adja, ezt a DMonitor a CPU buboréksúgójában mutatja). Egy APFS-tároló rendszer- és adatkötete (`/` és `/System/Volumes/Data`) közös tárhelyen osztozik, ezért egy meghajtóként jelenik meg.

## Crash Watch (crash-figyelő) ♥

A DMonitor futás közben egy **„fekete dobozt”** vezet: minden szenzor utolsó 10 percét memóriában tartja, és kis, forgó CSV szeletekben (2–3 mp-enként fsync-elve) a lemezre is írja. Így kékhalál vagy áramszünet után is megmarad, mi történt a legvégén.

| Mit érzékel | Hogyan |
|---|---|
| **Kékhalál (BSOD)** | Újraindítás után: `WER-SystemErrorReporting 1001`, `Kernel-Power 41` stop kóddal. A stop kód neve és magyarázata (pl. `0x116 VIDEO_TDR_FAILURE` → GPU driver) |
| **Váratlan leállás / lefagyás** | `Kernel-Power 41` stop kód nélkül, `EventLog 6008`, nyomva tartott bekapcsológomb felismerése. A normál Windows leállást (`1074`/`6006`/`13`) **nem** jelzi hibának |
| **Program összeomlása** | Élőben, 5 mp-enként: `Application Error 1000`. App neve, hibás modul (pl. NVIDIA driver DLL), kivételkód magyarázattal (`c0000005`, `c000001d`, …) |
| **GPU driver reset** | `Display 4101`, `nvlddmkm` Xid, `LiveKernelEvent 141/117/1b0/193` |
| **Hardverhiba** | `WHEA-Logger` (fatális és javított), CPU fojtás a firmware-től, kevés memória, lemezhibák |
| **A DMonitor saját összeomlása** | Panic hook és natív kivételszűrő (Linuxon / macOS-en signal handler), a következő indításkor jelentéssel |

**Linuxon** ugyanezek a jelentések a systemd journalból készülnek: pstore-ban megőrzött kernelpánik, leállási bejegyzés nélkül véget ért előző indítás, `systemd-coredump` programösszeomlás, GPU lefagyás (amdgpu / i915) és NVIDIA Xid hiba, machine-check / EDAC hardverhiba, CPU hőfojtás, az OOM killer és lemez I/O hibák. **macOS-en** a `DiagnosticReports` pánik- és összeomlás-jelentéseiből, valamint a kernel indításkor naplózott „előző leállás oka” bejegyzéséből (bekapcsológomb, áramkimaradás, túlmelegedés elleni védelem, watchdog).

Minden eseményhez **jelentés** készül (Crash Watch ablak + `report.html` + `sensors.csv`):
* **Valószínű okok:** a stop kód vagy kivétel jelentése, és szenzoralapú szabályok. Ilyen például a CPU ≥ 95 °C, a GPU ≥ 88 °C, az SSD ≥ 72 °C, a GPU termikus fojtása vagy teljesítménylimitje, az órajel-esés terhelés alatt, a megtelt RAM/commit/VRAM, a lemerült akku, a leállt ventilátor, illetve a terhelés vagy üresjárat jellege.
* **Utolsó értékek:** utolsó, max (utolsó 30 mp), max és átlag (5 perc).
* **Grafikonok** az esemény előtti percekről.

Rendszerösszeomlás után az ablak magától megnyílik; élő eseménynél értesítés jön „View report” linkkel. A fejlécben a ♥ gomb pirossal jelzi az új jelentéseket. A jelentések helye a beállítások mappájában a `crash/incidents` mappa (lásd *Build és futtatás*).

## Szenzorforrások Windowson (kernel driver nélkül)

| Eszköz | Forrás | Adatok |
|---|---|---|
| CPU | PDH *Processor Information*, *Energy Meter* (Intel RAPL), topológia API | Effektív órajel magonként (P/E mag felismerés), terhelés szálanként, Package / IA Cores / GT / DRAM fogyasztás |
| CPU (PawnIO, admin) | [PawnIO](https://pawnio.eu) driver + beépített `IntelMSR` modul, **csak olvasás** | **Magonkénti hőfok** (Cores (Max) + Core #n), **Package**, **VID** magonként, **PL1 / PL2 / PL4** |
| Alaplap | ACPI hőzónák (PDH), **ASUS ATK ACPI** (`\\.\ATKACPI`) | `\_TZ.*` hőfokok; ASUS gépeken CPU / PCH / GPU hőfok és ventilátor-RPM |
| GPU (bármely gyártó) | DXGI + PDH *GPU Engine* / *GPU Adapter Memory* | 3D / Copy / Video / Compute terhelés, dedikált és megosztott memória |
| NVIDIA GPU | NVML (`nvml.dll`) + NVAPI (`nvapi64.dll`) | **GPU feszültség**, GPU / **Hot Spot** (+ Memory Junction / Board, ha van), GPU teljesítmény + Power Limit, Graphics / Memory / Video órajel, GPU / Memory / **Frame Buffer** / **Video Engine** / **Bus Interface** / 3D / Copy terhelés, Dedicated / Shared Memory, PCIe, Power / Temperature / Utilization Limit, P-state |
| NVMe SSD | `IOCTL_STORAGE_QUERY_PROPERTY` (NVMe SMART log) | Hőfokok, állapot %, tartalék, bekapcsolt órák, ciklusok, nem biztonságos leállások, média hibák, olvasott/írt TB |
| Lemezek | PDH *PhysicalDisk*, `GetDiskFreeSpaceEx` | Foglaltság, aktivitás, olvasás/írás MB/s, IOPS, késleltetés |
| Akkumulátor | Battery IOCTL (`starship-battery`) | Feszültség, töltés/merítés W, tervezett / teljes / aktuális kapacitás, kopás, töltöttség, ciklusszám |
| Memória | `GlobalMemoryStatusEx` | Fizikai és virtuális (commit) használat |
| Hálózat | PDH *Network Adapter / Interface* | Le/fel sebesség, munkamenet-forgalom (virtuális adapterek csak forgalom után) |

**Rendszergazda mód:** a DMonitor alapból rendszergazdaként indul (UAC kérdés), mert a magonkénti CPU adatokhoz kell. Ha a UAC-ot elutasítod, admin nélkül fut tovább. A PawnIO-n kívül minden adat így is olvasható. Kikapcsolás: Beállítások → *Hardware access* → „Always start as administrator”, vagy a `--no-elevate` kapcsoló.

**PawnIO:** ingyenes, aláírt, nyílt forrású driver (csak Windowson). Ha nincs telepítve, a Beállítások → *Hardware access* részben egy gombbal feltelepíthető (`winget install namazso.PawnIO`). Az állapotsor jelzi, ha a magonkénti hőfokok ki vannak kapcsolva. A DMonitor a hivatalos `IntelMSR.bin` modult tartalmazza ([PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) 0.2.12, LGPL-2.1, licenc: `assets/pawnio/COPYING`), és csak olvasható regisztereket kérdez le.

### Linux és macOS

| Eszköz | Linux | macOS |
|---|---|---|
| CPU | `/proc/stat`, cpufreq, topológia (P/E magok), RAPL (`/sys/class/powercap`), hwmon `coretemp` / `k10temp` / `zenpower` | sysinfo: szálankénti terhelés, névleges órajel; IOHID / SMC hőfokok |
| Alaplap | hwmon: ACPI, PCH, super-I/O (`nct6775`, `it87`, …), laptop EC (`asus`, `thinkpad`, `dell_smm`, …); név a DMI-ből | SMC ventilátorok és teljes fogyasztás, további SMC / IOHID hőfokok |
| GPU | NVML (NVIDIA, ugyanazok a szenzorok, mint Windowson, az NVAPI-s extrák nélkül), amdgpu sysfs (terhelés, VRAM) + hwmon (edge / junction / memory, ventilátor, fogyasztás, órajelek), i915 / xe órajel | sysinfo: terhelés, memória; GPU hőfokok |
| Tárolók | `/sys/block/*/stat`, `statvfs`, NVMe SMART napló ioctl (root), hwmon `nvme` / `drivetemp` | sysinfo: kötetek (foglaltság, olvasás / írás); SSD hőfok |
| Akku, memória, hálózat | `starship-battery`, `/proc/meminfo`, `/proc/net/dev` | `starship-battery`, sysinfo |

## Frissítések

A DMonitor indításkor (és futás közben naponta egyszer) megnézi a GitHubon a legújabb kiadást. Ha van újabb, a fejlécben megjelenik egy zöld **Update** gomb és egy értesítés. Az **Install & restart** letölti a rendszerednek való csomagot (`DMonitor.exe`, `DMonitor-linux-x86_64.tar.gz` vagy `DMonitor-macos.zip`), ellenőrzi a méretét és az SHA-256 lenyomatát (a GitHub által közölt digest alapján), a helyére teszi az új verziót (Windows: exe csere; Linux: a programfájl cseréje egyetlen atomi lépésben; macOS: a `DMonitor.app` cseréje), és újraindul. A HTTPS Windowson WinHTTP, máshol rustls, és csak GitHubos `https://` címet fogad el. Egy verzió kihagyható („Skip this version”), az automatikus ellenőrzés kikapcsolható: Beállítások → *Updates*. Az ellenőrzés egyetlen kérés az `api.github.com` felé, a gépről semmilyen adatot nem küld.

**Új verzió kiadása** (fejlesztőknek): egy parancs, ami átírja a verziót a `Cargo.toml`-ban, ellenőrzi, hogy lefordul-e, commitol, taggel (a kiadási megjegyzés a tag üzenetébe kerül) és pushol:

```powershell
.\scripts\release.ps1 0.2.0 -Notes "- Új: ...`n- Javítás: ..."
```

A tag elindítja a kiadási workflow-t (`.github/workflows/release.yml`) a GitHub Actionsben: a GitHub saját Windows-gépén lefordítja és teszteli a `DMonitor.exe`-t, aláírja, amint a kódaláírás elindul (az aláírási lépés megvan, de még nem aktív), lefordítja és próbafuttatja a Linux- és macOS-csomagokat (`.github/workflows/build-unix.yml`), végül egyszerre mindhárom fájllal létrehozza a GitHub kiadást. Kiadott fájl sosem személyes gépen készül. A futó DMonitorok a következő indításkor (vagy legkésőbb egy napon belül) felajánlják a frissítést. Saját fordításhoz: Linuxon `scripts/package-linux.sh`, Macen `scripts/package-macos.sh`.

### Korlátok

Windowson egyelőre nem támogatott: SuperIO feszültségek/ventilátorok asztali alaplapokon, a GPU tápágai (Core Power Supply / Frame Buffer / 8-PIN feszültség-áram), a GPU Crossbar / System Domain órajelei, az IccMax, valamint AMD processzoron a magonkénti hőfok (ahhoz másik PawnIO modul kell). SATA SMART attribútumok egyelőre nincsenek (csak NVMe), AMD/Intel dGPU hőfok sincs (csak terhelés és memória).

Linux: csak azok a chipek látszanak, amelyekhez be van töltve kernel driver (asztali super-I/O chipekhez kellhet a `sensors-detect`, vagy az `nct6775` / `it87` modul). Nincsenek SATA SMART attribútumok, sem a csak NVAPI-ból elérhető NVIDIA értékek (hot spot, memory junction, magfeszültség), és az Intel GPU terhelése sem látszik. A program egyelőre csak x86_64-re készül.

macOS: lásd fent, a *Platformok* résznél. Az app ad-hoc aláírt, nem notarizált.

## Build és futtatás

```powershell
cargo build --release
.\target\release\dmonitor.exe
```

Linuxon és macOS-en: `cargo build --release && ./target/release/dmonitor` (Rust stable és egy C fordító kell, más csomag nem).

* `dmonitor --dump` / `--dump-file <fájl>`: minden szenzor kiírása (konzolra vagy fájlba), a hardverhozzáférés állapotával (PawnIO, csak rootként olvasható értékek) és provider-időzítésekkel
* `dmonitor.exe --no-elevate`: indulás rendszergazda kérés nélkül (Windows)
* `dmonitor.exe --export-logo <mappa>`: a logó PNG-k és `.ico` exportja
* `dmonitor.exe --check-update`: van-e újabb kiadás a GitHubon
* `dmonitor.exe --install-update [--force]`: a legújabb kiadás letöltése és telepítése grafikus felület nélkül
* `dmonitor.exe --crash-analyze-days <n>`: az utolsó n nap legutóbbi váratlan leállásáról / kékhaláláról jelentés készül a valódi eseménynaplóból (szenzoradat nélkül; Windows)

A beállítások és sablonok a beállítások mappájában, a `config.json`-ban vannak: Windowson `%APPDATA%\DMonitor`, Linuxon `~/.config/DMonitor` (`$XDG_CONFIG_HOME`), macOS-en `~/Library/Application Support/DMonitor`. **Hordozható mód** (Beállítások → Templates & data): ha a program mellett van egy `dmonitor.json`, az app azt használja, és semmit nem ír a felhasználói mappába. Ez pendrive-on is kényelmes.

## Felépítés

```
src/
  main.rs          ablak, ikon, CLI kapcsolók
  app.rs           egész UI: fa tábla, sablonsáv, típus-chipek, grafikon, beállítások, gyorsbillentyűk
  theme.rs         sötét téma, színek, a rendszer UI betűtípusa + Phosphor ikonok
  fonts.rs         UI betűtípus OS-enként (Segoe UI, San Francisco, a fontconfig sans-serif betűje), tartalék: az egui betűje
  platform.rs      OS-segédek: admin / root, gépnév, mappa vagy link megnyitása
  i18n/            felület nyelve: t() / tr!() fordítás, magyar szótárak (hu_ui.rs, hu_crash.rs)
  model.rs         Hardware → SensorGroup → Sensor modell, mértékegységek
  monitor.rs       háttérszál: mintavétel, min/max/átlag/előzmény, CSV napló
  config.rs        beállítások + nézet sablonok (ViewState)
  snapshot.rs      teljes hosszú PNG renderelés (tiny-skia + ab_glyph)
  autostart.rs     indítás bejelentkezéskor: Feladatütemező-feladat vagy Run kulcs (Windows), LaunchAgent (macOS), XDG autostart (Linux)
  tray.rs          tálcacsempék (Windowson és Linuxon egy-egy ikon, a macOS menüsorában egy sáv; tray-icon, tiny-skia + ab_glyph rajzolja)
  crash/           Crash Watch: recorder.rs (fekete doboz), events.rs (Windows eseménynapló), journal.rs (Linux journal), diag.rs (macOS jelentések), analysis.rs (okok), report.rs (HTML), mod.rs (figyelő, session, panic hook)
  crash_view.rs    Crash Watch ablak
  update.rs        frissítéskeresés (GitHub Releases; WinHTTP vagy rustls), letöltés, SHA-256, exe / programfájl / app csere
  update_view.rs   frissítés gomb, ablak és beállítások
  logo.rs          procedurális logó (az app ikon és az exe .ico is ebből készül, build.rs)
  providers/       Windows: cpu (+ PawnIO MSR), system (ACPI + ASUS ATK), memory, gpu (DXGI/PDH/NVML/NVAPI), nvapi, pawnio, storage (NVMe SMART), network, pdh, win
                   közös: battery, nvgpu (NVML szenzorok), procfs (Linux szövegformátum-értelmezők, minden rendszeren tesztelve)
                   linux/: cpu, memory, gpu, storage, network, hwmon    macos/: sysinfo provider, smc (ventilátorok, fogyasztás)
```

Renderer: eframe/egui **glow (OpenGL)** minden rendszeren. A wgpu-t is kipróbáltam, de DX12-vel ~380 MB memóriát használt, mert mindkét GPU-n létrehoz egy próbaeszközt. OpenGL-lel kb. 170 MB NVML nélkül, és az exe 10,5 MB.

## Kódaláírás és adatvédelem

A kiadások **egyelőre nincsenek kódaláírva**. A SignPath Foundation általi ingyenes aláírás a terv, amint a projekt megfelel a feltételeiknek; addig minden kiadás mellett ott a fájlok SHA-256 ellenőrzőösszege, és a frissítő telepítés előtt ellenőrzi. Ha az aláírás elindul, csak a GitHub Actions által, a repó tagelt forráskódjából fordított fájlok kapnak aláírást, minden kérést a karbantartó hagy jóvá: [CODE_SIGNING_POLICY.md](CODE_SIGNING_POLICY.md) (angolul).

A DMonitor semmilyen telemetriát, szenzoradatot vagy crash-adatot nem küld sehova. Egyetlen automatikus hálózati kérése a frissítéskeresés (indításkor és naponta egyszer egy kérés az `api.github.com` felé, ami csak `DMonitor/<verzió>` néven azonosítja magát), és ez a Beállítások → *Updates* részben kikapcsolható. Letöltés (frissítés, PawnIO driver) csak akkor történik, ha rákattintasz.

## Felelősségkizárás és védjegyek

A DMonitort „ahogy van” adjuk, mindenféle garancia nélkül (lásd az [MIT licencet](LICENSE)). A szenzorértékek a hardvertől és a driverektől jönnek, lehetnek pontatlanok vagy hiányosak; a Crash-figyelő által megadott okok a naplókból levont becslések, nem diagnózis. Az opcionális PawnIO driver telepítése a te döntésed; a DMonitor csak olvas rajta keresztül.

A Windows, macOS, Linux, NVIDIA, Intel, AMD, ASUS és a többi említett terméknév a tulajdonosaik védjegye. A DMonitor független projekt, nem áll kapcsolatban velük, és nem ők ajánlják.

## Licenc

[MIT](LICENSE). A DMonitor nyílt forrású crate-ekből és betűtípusokból épül, ezek saját licence alatt; a teljes szövegük a [`licenses/`](licenses) mappában, a programban (Beállítások → Névjegy → *Nyílt forrású licencek*, vagy `dmonitor --licenses`) és a Linux- és macOS-csomagokban van. A mellékelt PawnIO `IntelMSR` modul (0.2.12-es kiadás, módosítatlan) licence LGPL-2.1 ([`assets/pawnio/COPYING`](assets/pawnio/COPYING)). Részletek: [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
