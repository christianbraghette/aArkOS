# Boards: R36S families, device trees and overlays

The R36S is sold on several different boards. They share the SoC (RK3326)
and the PMIC (RK817), and differ in everything around them: GPIOs of the
buttons, the stick multiplexer, the panel power and reset lines, the PMIC
regulators and IO domains, the debug UART, the second card slot. aArkOS
describes each **family** of boards with one mainline device tree, the
smaller differences inside a family with **variant overlays**, and the
display panel with **panel overlays**:

```
rk3326.dtsi (mainline, downloaded for the kernel version)
 └─ kernel/dts/rk3326-r36s-common.dtsi     SoC side, the same on every board
     ├─ rk3326-r36s-clone.dts               family C
     ├─ rk3326-r36s-original.dts            family A (and its cousins)
     └─ rk3326-r36s-soysauce.dts            family B
kernel/dts/variants/<family>-<variant>.dtso board variants of a family
kernel/dts/overlays/<panel>.dtso            panels (&internal_display only:
                                            they apply to every family)
```

On the card: in the FIT image of each system's firmware partition
(FWA/FWB, no file system), `rk3326-r36s-<family>.dtb`,
`variants,<family>-<name>.dtbo`, `overlays,<panel>.dtbo` (the firmware
unpacks them as `variants/`, `overlays/`). `board=auto` starts clone, the
default family. Which board runs is chosen on the device
(see "Choosing the board").

Mainline bindings: `gpio-keys` (volume keys), `adc-keys`, `io-channel-mux` +
`gpio-mux` (the sticks), `gpio-leds`, `simple-audio-card`
(+ `simple-audio-amplifier`). Two out-of-tree drivers (kernel/modules/):
the panel's (`aarkos,generic-dsi`) and the gamepad's
(`aarkos,r36s-joypad`: the buttons as `gpio-keys` children, the sticks as
`adc-joystick` axes on the mux channels, the rumble PWM, one input device).

## Families

Boards with eMMC (eMCP: clone "type 1", "type 2 with amplifier",
"type 4", K36) are left out on purpose.

| | A. original | B. Soysauce | C. clone |
|---|---|---|---|
| Boards | R36S V12, V21, V22, V30 | Y3506 V03-V06 | G80C, G80CA, R36S-POWER, V20 |
| RAM | DDR3 | DDR3 | LPDDR3 |
| Buttons | gpio1 / gpio2 / gpio3 | gpio3 (L3 gpio0 PB3) | gpio3 (L3/R3 gpio2) |
| Volume | GPIO (gpio2 PA0/PA1) | GPIO (gpio3 PC6/PC5) | ADC ladder (SARADC 2) |
| Stick mux A / B / enable | gpio3 PB3 / PB0 / PB5 | gpio0 PB5 / PB4 / PC1 | gpio2 PC0 / PB7 / PB3 (V12 Variant 2, V20: PB4) |
| Panel reset / power | gpio3 PC0 / PMIC LDO8 2.8 V | gpio3 PC0 / LDO8 3.3 V + enable gpio1 PC2 | gpio3 PD3 / gpio3 PA3 (V12 Variant 3, V20: gpio3 PB7 / gpio0 PB5) |
| PMIC DCDC4, LDO4 | 3.3 V, 3.3 V | 3.3 V, 3.0 V | 3.0 V, 3.0 V |
| PMIC interrupt | gpio0 PB2 | gpio0 PA7 | gpio0 PB2 |
| TF2 card detect | gpio3 PB6 | gpio0 PB2 | gpio0 PA2 |
| Speaker | RK817 SPKO | amplifier on HPOL/HPOR, gpio3 PC4 | RK817 SPKO, gpio3 PA7 |
| Power LED (lit by U-Boot, on as long as the console is on) | bicolor gpio2 PB5 (high red, low green, no off): green from power on (U-Boot, for board=original or board=auto with the board ID in 140-190; on the clone boards the pin is the L3 button), red free for later | blue gpio0 PA0 | blue gpio0 PA0, red gpio0 PC1 (charging) |
| Rumble | disabled (gpio0 PB7 held low) | pwm0 | pwm0 |
| Debug UART | UART2 115200 | UART2 1.5 M | UART5 1.5 M |
| Input name of the volume keys | "volume-keys" | "volume-keys" | "adc-keys" |

Cousins on the family A board, by their factory trees: R36H, R36S Plus,
R46H, RGB20S (the same buttons and mux), R33S, RG36, G350, A10 Mini (a
different F key, mux order or no sticks), R40S, R50S (some buttons moved).
They start from rk3326-r36s-original.dts, their differences become variant
overlays. Panels of another
size than 640x480 also need the user interface to adapt.

Variants (variants/ in the firmware image, chosen with config.txt variant= or recovery
-> Board; the board ID resistor cannot tell them apart):

- clone-v20: R36S V20, panel reset gpio3 PB7, panel supply gpio0 PB5,
  stick mux enable gpio2 PB4 (arkos4clone "type 3");
- clone-v12v2: R36S V12 "Variant 2", stick mux enable gpio2 PB4
  (arkos4clone "type 5");
- clone-v12v3: R36S V12 "Variant 3", panel reset gpio3 PB7, panel supply
  gpio0 PB5, stick mux enable gpio2 PB3.

The base clone tree is G80C, G80CA (V1.1-V1.3), G80D, GR36 and R36S V12
"Variant 1" (the dArkOSRE collection names each factory tree by board);
the V12 boards also drive gpio3 PA7 for the speaker, the G80 boards do
not (harmless there: the pin is free).

The original board's revisions (V12-V30) differ only by their panels.
The Soysauce V06 (2026) adds a panel standby line (STBYB, gpio3 PB7): it
is held high in the Soysauce tree itself, unused on V03-V05, so no variant
is needed; its panel is overlays/r36s-sauce-v06.dtso.

Speaker: the RK817's output selector ("Playback Mux", HP or SPK) starts on
HP. Each family tree says where the speaker is (`r36s,speaker`: "spk" for
SPKO on the clone and original boards, "hp" on the Soysauce, whose speaker
amplifier is on the headphone output); the system menu (audio.rs) sets the
mux from it and from the headphone jack, and logs every change.

## Sources

- Factory device trees: the dArkOSRE-R36 collection (southoz/dArkOSRE-R36,
  48 boards, each tree named by its board: the board names of the variants
  come from it), the arkos4clone collection (lcdyk0517.github.io dtbTools,
  61 RK3326 trees, also the source of our panel overlays), dtbvault.com (5
  of 24 so far: the site allows guests 5 downloads per address; the
  Soysauce V06 panel), AeolusUX/R36S-DTB (28, only read: its CC BY-NC-ND
  license forbids derived work).
- Arch R (archr-linux/Arch-R): mainline trees for the original R36S
  (rk3326-gameconsole-r3xs.dtsi, -r36s.dts) and the Soysauce, run on those
  boards by its users. Its stick and button drivers are out of tree; the
  same hardware is described here with the mainline bindings.
- The vendor joypad driver's mux: channel n selects A = n >> 1, B = n & 1;
  its default axis order is right Y, right X, left Y, left X, and
  `amux-channel-mapping` gives the mux channel of each of those four. For
  the clone board (`<2 3 1 0>`) this gives the mapping verified on
  hardware; the original (default) and Soysauce (`<3 2 0 1>`) mappings are
  derived the same way.

Every family tree compiles without warnings of its own, every panel overlay
applies to every family, and rk3326-r36s-clone.dtb is the device tree the
image had before the split (compared node by node), plus the suspend fix.

## SD cards

A card starts at 3.3 V signaling and switches to 1.8 V (UHS-I) only when
both sides agree (CMD11), so on every family the I/O rail switches between
3.3 V and 1.8 V. The factory trees of the original (and ROCKNIX's and
Arch R's r3xs.dtsi) fix it at 1.8 V; Arch R's Soy Sauce found that this
freezes some cards, even at boot.

| | TF1 I/O / card power | TF2 I/O / card power |
|---|---|---|
| original, Soysauce | vccio_sd 1.8-3.3 V / vcc_sd 3.3 V | the same regulators (shared) |
| clone | vccio_sd 1.8-3.3 V / vcc_sd 1.8-3.3 V | vcc2v8_dvp 1.8-3.3 V / vcc3v3_dvp 3.3 V |

Our mmc_core (`kernel/modules/mmc_core.patch`, `sd_power.c`):

- **Shared I/O** (`aarkos,shared-vqmmc`, original and Soysauce): a card
  switches to 1.8 V only when it is the only card in the two slots; with a
  card in each, both run high speed at 3.3 V. A card put in while the other
  runs at 1.8 V would have to start at 1.8 V: it waits, unpowered, for the
  next resume or boot (kernel log: "the card waits for the next resume or
  boot"). The slots come up one at a time.
- **Power off**: a card's power stays off at least 200 ms
  (`power-off-delay-ms`) and the bus pins go to the `idle` pinctrl state
  (GPIO, pulled down), so the pull-ups do not keep the card alive: as the
  Rockchip kernel's dw_mmc.
- **Shutdown and reboot**: the I/O goes back to 3.3 V, where the boot ROM
  and U-Boot start the card (the PMIC keeps its levels over a warm reboot):
  as the Rockchip kernel's mmc_sd_shutdown.
- **Resume**: a card that does not come back is power cycled and tried once
  more (Arch R).

The system card is always the one in TF1 (`/dev/mmcblk0`, alias `mmc0`):
the firmware and the initramfs look for BOOT there, not for the first BOOT
found, since a card in TF2 may be another aArkOS card and come up first.

## To check on hardware

The clone family runs on hardware (R36S V12 "Variant 1" board, panel 8). Families A
and B, and the clone variants, are untested. Where the factory trees
and Arch R disagree, the trees follow Arch R; on a device these are the
first things to check:

- original: L3/R3 (Arch R gpio2 PA2/PA3, factory trees the other way round);
- Soysauce: L2/R2 (Arch R gpio3 PA1/PA2, factory the other way round);
  panel enable polarity (Arch R active high, factory active low); TF2 I/O
  supply (Arch R vccio_sd, factory LDO7); where the speaker is: Arch R
  found it behind an amplifier on the headphone output (r36s,speaker =
  "hp"), but the dArkOSRE factory trees have V03/V04 with an amplifier
  enable (gpio3 PC4) and no "use-ext-amplifier", and V05 with neither,
  which would mean the class-D output (SPKO);
- both: stick ranges and directions (Soysauce: narrower, per Arch R),
  battery values (from dArkOS's trees, see [battery.md](battery.md)); the
  shared SD I/O (see "SD cards"): one card
  in UHS-I, two cards at 3.3 V, a card put in TF2 while TF1 runs at 1.8 V
  waiting for a resume.

## Choosing the board

Each family tree has `r36s,board = "<family>"` at its root, each variant
overlay adds `r36s,board-variant`, so the running tree says what it is.

**U-Boot** (bootloader/rk3326-handheld_defconfig) composes the tree from
config.txt: `board=<family>` takes `rk3326-r36s-<family>.dtb` from the
firmware image (`auto`, unset or not there: `rk3326-r36s-clone.dtb`),
`variant=<name>` applies `variants,<family>-<name>.dtbo`, then the panel overlay
(BOOT:/mipi-panel.dtbo). The device trees come from the firmware
partition of the system being started. An overlay that fails to apply is left out. The firmware passes
this tree on to the system, so aArkOS never needs to know the board.

**The firmware** (firmware/init, "Board"):

- At every boot it logs the board, config.txt's choice, the board ID
  resistor (SARADC channel 0, 0..1023, the channel U-Boot's odroid-go2 code
  reads) and the panel id: `board: clone (config.txt board=auto), board ID
  ADC 510, panel id fe:52:02/fe0000` (clone R36S V12 Variant 1).
- With `board=auto`: the boards are searched when the resistor falls in
  a range of `board-ids.txt` (firmware image) that names another board than the
  running one, or when the panel does not answer at all. The firmware
  kexecs itself with each candidate tree (family + variant + panel overlay
  + the `/memory` node U-Boot added), starting from the board the range
  names, and keeps the first one whose panel answers. The ranges are Arch
  R's (its U-Boot scripts, tested on many devices): 140-190 R36S original
  (also the R33S), 490-540 "EE" clones; they are not learnt or changed on
  the device. They only say where to start: values are shared by boards
  of different makers (RG351V 515), and the Soysauce has no range of its
  own (it probably reads like the original: its search then goes on from
  "original", whose panel stays silent, to "soysauce"). A marker file
  (BOOT:/board-search) stops a search that a candidate broke (a power
  cycle) from starting again: the default family is kept then.
- Recovery menu -> Board: the list of families and variants; the chosen
  one is tried (A keeps it, B or 10 s goes back).
- Kept means: `board=`/`variant=` written to config.txt (U-Boot starts it
  from the next power on). Nothing is written while a board is only being
  tried, so a power cycle always goes back to the board that worked.

The list that grows with devices is the panels' (BOOT:/panel-ids.txt:
controller id -> panel overlay, learnt when a panel is kept), not the
boards'.

Limits: the automatic search only knows "the panel answers", which a
wrong family may also give (for example when it powers the panel and
its reset line is free); recovery -> Board corrects it.

Tested: the U-Boot command in QEMU's U-Boot (13 cases: no file, auto, a
family, family + variant, CRLF + forced panel, unknown family, unknown
variant, and the original board's LED for board= and board ID values),
the firmware's board functions with busybox on a fake BOOT partition (34
checks: list, config.txt, the ranges, the composed tree with /memory,
kexec arguments, search order, where board=auto starts a search). On
hardware (clone board, ADC 510): the log line, recovery -> Board ->
clone:type3, now clone:v20 (panel silent) going back to the board before.
