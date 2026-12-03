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
or two of use. Seen once; the mainline driver before showed the same at
about 500 mA.

Not relax mode: in a later charge (89 to 100%, 36 minutes) the gauge went
into relax mode at about 600 mA, not under `sleep_enter_current` (300 mA),
and its raw readings kept changing in relax mode; nothing froze that time.
The charge screen and `boot.log` log the gauge's registers (relax mode,
charge state, the raw readings): if it happens again, raw readings that
stay the same point at the PMIC, raw readings that change under a frozen
mV and mA at the driver. See [battery.md](battery.md).

## The charge counter dropped overnight, with the device off

After a full charge (counter 2999 mAh) and a night off, the gauge read
586 mAh at power on: the saved capacity and the counter more than 10%
apart, the driver took the counter ("system halt last time") and showed
19%. The battery was full all the same (4164 mV at power on, after the
rest). About 2400 mAh in some 9-10 hours: as if the gauge had counted
about 250 mA while off. Seen once. The power off now logs the counter
(`gauge registers:` in `boot.log`), to set against the next `boot:` line
after a timed power off of less than 255 minutes. A full charge sets the
counter right again.

## The battery % after another system or an older build

The gauge keeps its % and its charge counter in the PMIC, not on the
card: after a system that kept them differently (aArkOS before the
Rockchip drivers, other distributions), the % shown at first can be far
off. One full charge, left on the charger until it shows 100%, sets it
right.

## Overclocks are not proven

`cpu_max=1560/1608` and `ddr=924/1032` (Settings > Tweaks) are above what
Rockchip's own kernel runs. The tweaks test checks them before they are
kept, but nobody has shown that they run faster, or that they stay stable
over long sessions.

## Hangs under full load (fixed)

Under full CPU, GPU and memory load the SoC used to hang within 30-110 s.
The cause was the GPU's 480 MHz point (the clock's half divider), now off.
The whole investigation is in [performance.md](performance.md#investigation-hangs-under-full-load).
