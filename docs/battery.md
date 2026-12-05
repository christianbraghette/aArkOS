# Battery: the RK817 fuel gauge and charger

How aArkOS charges the battery and reports its level: the Rockchip
kernel's drivers on the mainline kernel (`rk817_bsp`), why they replace
the mainline driver, and how they compare with what other systems do.

## What runs

The RK817 PMIC charges the pack itself (linear charger) and counts the
charge going in and out (coulomb counter). Two drivers from the Rockchip
kernel (`github.com/rockchip-linux/kernel`, develop-6.12 at `470f9dcc`)
drive it, built as one module, `rk817_bsp` (`kernel/modules/rk817-bsp`):

| File | Does |
|---|---|
| `rk817_battery.c` | the fuel gauge: the displayed % (`dsoc`), smoothed against the counter's (`rsoc`), full-charge and low-voltage handling, sleep correction from the rested voltage, the saved % and capacity in the PMIC's NVRAM |
| `rk817_charger.c` | the charger: charge voltage and current, input limit, termination, the charger supply (`rk817-charger`) |
| `rk817_bsp_core.c` | ours: binds to the `rk817-charger` cell the mainline MFD creates and adds the two devices on the PMIC's `battery` and `charger` nodes |

The same module is built into the firmware kernel (`stage_firmware`): its
driver runs first at every power on and on the charge screen, so both
kernels keep the gauge the same way.

Sysfs: `/sys/class/power_supply/rk817-battery` (`capacity`, `status`,
`voltage_now`, `current_now`, ...), `/sys/class/power_supply/rk817-charger`
(`online`). The red LED follows `rk817-battery-charging`.

## How the % moves

- **At power on** the gauge starts from the % and the charge counter it
  saved in the PMIC, never from a voltage measured under the charger. It
  starts over from the voltage only when the battery was disconnected
  (`first 1` in the log). Before that, the step Rockchip's U-Boot takes
  at every power on (mainline U-Boot does not): a counter that went down
  while the device was off is thrown away and the saved capacity kept
  (the RK817 counts about 150 mA with the device off), a counter that
  went up (charged while off) is taken (`power on: counter ..., saved
  ...` in the log). When the counter went down and the voltage the PMIC
  read at power on, with no load, gives a capacity more than 20% under
  the saved one, the battery itself went down (weeks off) and the voltage
  is taken (`voltage taken`); Rockchip's U-Boot only counts that. The halt rule after it (the counter and the saved
  capacity more than 10% apart, `halt 1`) is then left with nothing to
  find. The minutes-off counter is cleared once read, as there. There is no time
  rule: the mainline driver's "off for 30 minutes, start from the
  voltage" (the old 70%-at-power-on bug) is gone.
- **Charging**: "Charging" while the charger is in and the % below 100,
  even after the charger IC stopped; the % shown follows the counter's
  (`rsoc`) at a limited pace.
- **End of charge** (the RK817's CHARGE_FINISH, under `chrg_finish_cur`):
  the counter is set to the full capacity, and the % shown climbs to 100
  by 1% every minute or two. With a gauge in step that is the last few %;
  a long climb means the % was off before.
- **Resume from sleep**: after a long enough rest (the PMIC samples the
  relaxed voltage every 8 minutes, `RLX_SPT`), that voltage corrects the
  counter
  (`sleep relax voltage calib` in the log).
- **Empty**: under `power_off_thresd` the % goes to 0 and the console
  powers off (dArkOS's rule, below).

## Logs

On the card's BOOT partition (`logs/`):

| Where | Line | Says |
|---|---|---|
| `system.log`, `boot.log` | `rk817-bsp-battery ...: boot: dsoc ... rsoc ..., counter ... mAh, fcc ... mAh, first .., halt .. (..), off .. min, power-on .. mV, now .. mV .. mA` | where the gauge started: the % shown and the counter's (x1000), the counter, the full capacity, first power on, the halt rule, the time off (`off .. min` is the PMIC's OFF_CNT, in tens of minutes as the mainline driver notes: 60 after about 9 hours; it stops at 255) |
| `system.log` (firmware) | `rk817-bsp-battery ...: power on: counter .. mAh, saved .. mAh ...` | the counter moved while off by more than 10 mAh: `saved kept` (it went down), `voltage taken` (it went down and so did the power-on voltage, by more than 20%) or `counter taken` (charged while off). Only the firmware kernel's `boot:` line has the minutes off: it clears them, Alpine's reads 0 |
| `system.log`, `boot.log` | `rk817-bsp-battery ...: probe: CAL_OFFSET 0x...., IOFFSET 0x...., PWRON_CUR 0x.... (.. mA), ADC_CONFIG0 0x.., GG_CON 0x..` | before the driver recalibrates: the current offset the PMIC subtracted while off (CAL_OFFSET) and the one it measured (IOFFSET), the current it read at power on, the gauge's enable (ADC_CONFIG0 bit 7) and sample settings. The firmware kernel's line is the one after the time off |
| `boot.log` | `battery: ..% <status>, .. mV, .. mA; gauge boot: ...` | the gauge as Alpine starts |
| `boot.log` | `battery: gauge relax .., charge state .., ADC vol 0x.... cur 0x.... (GG_CON .., GG_STS .., CHRG_STS ..)` | the PMIC's own registers: relax mode (GG_STS bit 1), the charge state (CHRG_STS bits 4-6: 0 off, 2 trickle, 3 CC/CV, 4 finished, 5-7 errors), the raw voltage and current readings |
| `boot.log`, firmware | `charge screen: ..% <status>, .. mV, .. mA; gauge ...` | every 5 minutes on the charge screen, with the registers; `charge screen: gauge ...` when relax mode or the charge state changes |
| `boot.log`, shutdown | `LEDs: ..., battery ...`, `gauge: ...` | the battery at power off and the driver's last lines |
| `boot.log`, shutdown | `gauge registers: counter .. mAh (Q_PRESS ........), saved .. mAh, off count .., CAL_OFFSET ...., IOFFSET ...., PWRON_CUR ...., ADC_CONFIG0 .., GG_CON ..` | the PMIC's charge counter, the capacity the driver saved and its minutes counter as the system powers off, then the same raw registers as the `probe:` line: against the next `boot:` and `probe:` lines, what the gauge did while off |

The voltage and current readings can stand still for a long time while the
% moves (see [known-issues.md](known-issues.md)): the register lines are
there to find out why.

## Changes to the Rockchip drivers

Each file's header lists them; in short:

- **Charger detection.** Mainline has neither the Rockchip Type-C extcon
  events nor the BC1.2 detection of the Rockchip USB PHY. Without a
  `dc-det` GPIO, the RK817's own VBUS detection (`PLUG_IN_STS`) is the
  charger: on the R36S that is the charge-only port, so an adapter there is
  a dedicated one and gets `max_input_current`, as the factory DC
  detection would give it. No board tree has a `dc-det` GPIO: the factory
  ones differ per board (clone gpio3 PA5, dArkOS gpio0 PB3, the pin of the
  ODROID-GO Advance) and none is verified. The R36S charges from that
  port only: anything on the OTG port (a computer, or a source the USB
  PHY's BC1.2 detection reports on its extcon, `extcon = <&u2phy>` in the
  tree) keeps the input at 450 mA, so the charger never asks a computer
  for more (`charger plugged in, input limit 450 mA, OTG port in use` in
  the log). A charger plugged in starts at 450 mA (`(OTG port check)`) and
  gets `max_input_current` once the OTG port stayed free for 5 seconds: the
  PHY looks at the port every 2 s and its detection takes up to 0.7 s.
- **No OTG switch control; boost control on the clone only.** The factory
  charger switches the RK817's 5 V boost and OTG switch; on mainline the
  regulator driver owns them and powers the OTG port with them. On the
  clone (`aarkos,boost-follows-id`) the charger turns the boost on with an
  OTG adapter on the port (extcon `USB-HOST`) and off otherwise, as the
  port's 5 V (vcc_host) is always on there; the boost is also off while
  the console sleeps, so a device on the port draws nothing then (it is
  enumerated again at wake up). A computer on the OTG port
  never charges: its 5 V does not reach the charger's USB pin (`PLUG_IN`
  stays 0, also with OTG_EN set by hand), see the RK817 datasheet, Fig.
  4-16.
- **Sleep length** from the boot time clock instead of the RTC.
- **The gauge off at power off** (GG_EN, ADC_CONFIG0 bit 7; not for a
  reboot or the kexec into Alpine), on again at the next probe: with the
  device off the RK817 counts about 150 mA that nothing draws. Turned on,
  the gauge reads about 0 V until its first sample, and the PMIC takes the
  power-on voltage and current as the gauge starts, so the probe waits for
  both (`gauge was off: ...` in the log). Being tested: `ADC_CONFIG0 0x7c`
  on the `probe:` line means it stayed off, and a `power on:` line that is
  gone means the counter no longer moved. With the gauge off the PMIC's
  minutes-off counter stays at 0.
- Mainline API updates (timers, no i2c client), the supplies named
  `rk817-charger` / `rk817-usb` (`ac` / `usb` in the Rockchip kernel), a
  `boot:` line in the log with where the gauge started.

## Board values

Device tree, under the PMIC (`kernel/dts/rk3326-r36s-<board>.dts`):

| Board | Battery values from | Capacity | Input / charge |
|---|---|---|---|
| clone | its factory tree (dArkOS `user-original.dts`) | 3124 mAh | 1500 / 2000 mA |
| original | dArkOS `r36s-panel4.dts` | 3380 mAh | 1500 / 2000 mA |
| soysauce | dArkOS `sauce-v06.dts` | 3188 mAh | 1500 / 2000 mA |

The currents are dArkOS's. The clone factory trees charge at 800 mA
(500 mA on a few, which aArkOS used before: about 480 mA into the pack).

## Compared with the other systems

**Mainline `rk817_charger` + the Arch R / ROCKNIX patches** (what aArkOS
ran before, `rk817_charger.patch`): the mainline driver trusts the counter
and recalibrates little; the patches cover its gaps. Against the Rockchip
gauge:

| Patch | Fixes | Rockchip gauge |
|---|---|---|
| 040 | saved % clamped to 10% | keeps its own saved % (0..100000) |
| 041 | % from the power-on voltage (high under charge) after 30 min off | starts from the saved % and capacity; a counter that went up while off is taken, one that went down is not (Rockchip U-Boot's step) |
| 042 | counter wrong across sleep | resume smoothing, rested voltage calibration |
| 043 | "Charging" from the current (separate charger IC) | the RK817 is the charger here: "Charging" when the charger supply is online |
| 044 | full charge from an external charger | the RK817's own charge finish, the finish algorithm takes the % to 100 |
| 045 | SYS_CAN_SD | the same (`gate_function_disable` unset) |
| 046 | counter left low by a charge taken off | none: off charging runs through the firmware's charge screen, with this driver counting |

**dArkOS** runs the Rockchip 4.4 drivers from the ODROID-GO Advance
kernel (`christianhaitian/linux`, `odroidgoA-4.4.y`). Its changes:

- the charger takes BC1.2 as "USB" (450 mA) and relies on the `dc_det_gpio`
  of the tree for the 1500 mA input (commits `26dbf83`, `a3a2a4f`);
- the gauge powers the system off (`orderly_poweroff`) when the voltage
  stays under `power_off_thresd` for a minute, at once 50 mV below it
  (`deebe1c`); the 6.12 driver only takes the % down. Ported, forced if
  the power off command fails (the firmware kernel has none): the log
  line is `battery under ... mV: power off`.
- no temperature property (the R36S has no thermistor; the 6.12 driver
  reports a fixed value without an `ntc_table`).
