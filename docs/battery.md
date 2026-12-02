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

## Changes to the Rockchip drivers

Each file's header lists them; in short:

- **Charger detection.** Mainline has neither the Rockchip Type-C extcon
  events nor the BC1.2 detection of the Rockchip USB PHY. Without a
  `dc-det` GPIO, the RK817's own VBUS detection (`PLUG_IN_STS`) is the
  charger: on the R36S that is the charge-only port, so an adapter there is
  a dedicated one and gets `max_input_current`, as the factory DC
  detection would give it. No board tree has a `dc-det` GPIO: the factory
  ones differ per board (clone gpio3 PA5, dArkOS gpio0 PB3, the pin of the
  ODROID-GO Advance) and none is verified.
- **No OTG or boost control.** The factory charger switches the RK817's
  5 V boost and OTG switch; on mainline the regulator driver owns them and
  powers the OTG port with them.
- **Sleep length** from the boot time clock instead of the RTC.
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
| 041 | % from the power-on voltage (high under charge) after 30 min off | starts from the saved % and capacity; the counter only if they differ by more than 10% ("halt") |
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
