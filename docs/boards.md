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

On the card (BOOT partition): `dtbs/rk3326-r36s-<family>.dtb`,
`overlays/variants/*.dtbo`, `overlays/panels/*.dtbo`, and
`rk3326-r36s.dtb`, a copy of one family (`BOARD=` in build.sh, clone by
default) for `board=auto`. Which board runs is chosen on the device (see
"Choosing the board").

Only mainline bindings: `gpio-keys`, `adc-keys`, `adc-joystick` behind
`io-channel-mux` + `gpio-mux`, `pwm-vibrator`, `gpio-leds`,
`simple-audio-card` (+ `simple-audio-amplifier`). The one out-of-tree
driver is the panel's (`archr,generic-dsi`, kernel/modules/).

## Families

Boards with eMMC (eMCP: clone "type 1", "type 2 with amplifier",
"type 4", K36) are left out on purpose.

| | A. original | B. Soysauce | C. clone |
|---|---|---|---|
| Boards | R36S V12, V21, V22, V30 | Y3506 V03-V06 | G80C, G80CA, R36S-POWER, V20 |
| RAM | DDR3 | DDR3 | LPDDR3 |
| Buttons | gpio1 / gpio2 / gpio3 | gpio3 (L3 gpio0 PB3) | gpio3 (L3/R3 gpio2) |
| Volume | GPIO (gpio2 PA0/PA1) | GPIO (gpio3 PC6/PC5) | ADC ladder (SARADC 2) |
| Stick mux A / B / enable | gpio3 PB3 / PB0 / PB5 | gpio0 PB5 / PB4 / PC1 | gpio2 PC0 / PB7 / PB3 (type 3: PB4) |
| Panel reset / power | gpio3 PC0 / PMIC LDO8 2.8 V | gpio3 PC0 / LDO8 3.3 V + enable gpio1 PC2 | gpio3 PD3 / gpio3 PA3 (type 3: gpio3 PB7 / gpio0 PB5) |
| PMIC DCDC4, LDO4 | 3.3 V, 3.3 V | 3.3 V, 3.0 V | 3.0 V, 3.0 V |
| PMIC interrupt | gpio0 PB2 | gpio0 PA7 | gpio0 PB2 |
| TF2 card detect | gpio3 PB6 | gpio0 PB2 | gpio0 PA2 |
| Speaker | RK817 SPKO | amplifier on HPOL/HPOR, gpio3 PC4 | RK817 SPKO, gpio3 PA7 |
| LED (boot: lit by U-Boot, off at the end of the boot) | bicolor gpio2 PB5: red while booting (only with board=original: on the other boards the pin is a button), then green | blue gpio0 PA0 | blue gpio0 PA0, red gpio0 PC1 (charging) |
| Rumble | disabled (gpio0 PB7 held low) | pwm0 | pwm0 |
| Debug UART | UART2 115200 | UART2 1.5 M | UART5 1.5 M |
| Input name of the volume keys | "volume-keys" | "volume-keys" | "adc-keys" |

Cousins on the family A board, by their factory trees: R36H, R36S Plus,
R46H, RGB20S (the same buttons and mux), R33S, RG36, G350, A10 Mini (a
different F key, mux order or no sticks), R40S, R50S (some buttons moved).
They start from rk3326-r36s-original.dts, their differences become variant
overlays. Panels of another
size than 640x480 also need the user interface to adapt.

## Sources

- Factory device trees: the arkos4clone collection
  (lcdyk0517.github.io dtbTools, 61 RK3326 trees, also the source of our
  panel overlays), AeolusUX/R36S-DTB (28), dtbvault.com (5 of 24 so far:
  the site allows guests 5 downloads per address).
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

## To check on hardware

The clone family runs on hardware (type 2/5 board, panel 8). Families A
and B, and the clone type 3 variant, are untested. Where the factory trees
and Arch R disagree, the trees follow Arch R; on a device these are the
first things to check:

- original: L3/R3 (Arch R gpio2 PA2/PA3, factory trees the other way round);
- Soysauce: L2/R2 (Arch R gpio3 PA1/PA2, factory the other way round);
  panel enable polarity (Arch R active high, factory active low); TF2 I/O
  supply (Arch R vccio_sd, factory LDO7); speaker through the amplifier on
  the headphone output (mainline codec, no vendor ext-amplifier mode);
- both: stick ranges and directions (Soysauce: narrower, per Arch R),
  battery values (Arch R's).

## Choosing the board

Each family tree has `r36s,board = "<family>"` at its root, each variant
overlay adds `r36s,board-variant`, so the running tree says what it is.

**U-Boot** (bootloader/rk3326-handheld_defconfig) composes the tree from
config.txt: `board=<family>` loads `dtbs/rk3326-r36s-<family>.dtb`
(`auto`, unset or a missing file: `rk3326-r36s.dtb`), `variant=<name>`
applies `overlays/variants/<family>-<name>.dtbo`, then the panel overlay
as before. An overlay that fails to apply is left out. The firmware passes
this tree on to the system, so aArkOS never needs to know the board.

**The firmware** (firmware/init, "Board"):

- At every boot it logs the board, config.txt's choice, the board ID
  resistor (SARADC channel 0, 0..1023, the channel U-Boot's odroid-go2 code
  reads) and the panel id: `board: clone (config.txt board=auto), board ID
  ADC 512, panel id fe:52:02/fe0000`.
- With `board=auto`: a value in `overlays/board-ids.txt` (learnt, within
  40) that names another board switches to it. If the panel does not
  answer at all, the boards are searched: the firmware kexecs itself with
  each candidate tree (family + variant + panel overlay + the `/memory`
  node U-Boot added), and keeps the first one whose panel answers. A
  marker file (BOOT:/board-search) stops a search that a candidate broke
  (a power cycle) from starting again: the default family is kept then.
- Recovery menu -> Board: the list of families and variants; the chosen
  one is tried (A keeps it, B or 10 s goes back).
- Kept means: `board=`/`variant=` written to config.txt (U-Boot starts it
  from the next power on) and a line `<adc> <board>` in board-ids.txt.
  Nothing is written while a board is only being tried, so a power cycle
  always goes back to the board that worked.

Limits: the automatic search only knows "the panel answers", which a
wrong family may also give (for example when it powers the panel and
its reset line is free); recovery -> Board corrects it. The board ID values
of the families are not known yet: the logs of each device will tell.

Tested: the U-Boot command in QEMU's U-Boot (7 config.txt cases: no file,
auto, a family, family + variant, CRLF + forced panel, unknown family,
unknown variant), the firmware's board functions with busybox on a fake
BOOT partition (26 checks: list, config.txt, board-ids.txt, the composed
tree with /memory, kexec arguments, search order). Not tested on hardware.
