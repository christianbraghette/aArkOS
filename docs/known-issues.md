# Known issues

Problems seen on the device that are not fixed yet, or not yet understood.
aArkOS is developed and tested on one clone board (v12, panel 8); other
boards have had less testing.

## A hang at boot, with the device hot (seen once)

Right after a five-minute tweaks test, a restart stopped after the
initramfs's `switch_root` (about 10 s after power on) and before the tweaks
test started: no load, the Balanced profile, the memory scaling with the
traffic. The screen froze and nothing more reached the logs. It has not
happened again in the five boots that followed, each started hot from a
test.

What would help: a serial console on the debug UART (`ttyS5`, 1500000 baud,
3.3 V), which shows the kernel's last lines even in a total hang. The logs
on the card cannot: the lines written after `switch_root` are not synced
until later, and `logs/pstore/` only ever holds a panic or oops dump
(Alpine's kernel has no `CONFIG_PSTORE_CONSOLE`).

## Battery voltage and current readings freeze

On the charge screen, the battery voltage and current the gauge reports
stayed the same for half an hour (the % kept moving: it follows the charge
counter), and Alpine read the same values right after the boot, a
positive current with the charger unplugged. They came back after a minute
or two of use. The guess: the RK817 stops updating them in relax mode,
with the current under `sleep_enter_current` (300 mA), as at the end of a
charge. Not proven: the mainline driver before showed the same at about
500 mA. The charge screen and `system.log` now log the gauge's registers
(relax mode, charge state, the raw readings) to tell; see
[battery.md](battery.md).

## The battery % after another system or an older build

The gauge keeps its % and its charge counter in the PMIC, not on the
card: after a system that kept them differently (aArkOS before the
Rockchip drivers, other distributions), the % shown at first can be far
off. One full charge, left on the charger until it shows 100%, sets it
right.

## The GPU's power model is borrowed

The throttling gives the CPU and the GPU one power budget
(`power_allocator`, see [performance.md](performance.md)). The GPU's
`dynamic-power-coefficient` (733) is the Rockchip kernel's, made for the
vendor Mali driver, not measured with panfrost. If it is off, the budget is
split unevenly between CPU and GPU; the GPU zone's own trip at 85 °C stops
the GPU anyway.

## Overclocks are not proven

`cpu_max=1560/1608` and `ddr=924/1032` (Settings > Tweaks) are above what
Rockchip's own kernel runs. The tweaks test checks them before they are
kept, but nobody has shown that they run faster, or that they stay stable
over long sessions.

## Hangs under full load (fixed)

Under full CPU, GPU and memory load the SoC used to hang within 30-110 s.
The cause was the GPU's 480 MHz point (the clock's half divider), now off.
The whole investigation is in [performance.md](performance.md#investigation-hangs-under-full-load).
