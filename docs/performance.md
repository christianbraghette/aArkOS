# Performance: speeds, voltages, tweaks and throttling

How aArkOS runs the RK3326: the CPU, GPU and memory speeds, the voltages
they need, the profiles that scale them, the tweaks a user can change in
Settings > Tweaks (and how each one is tested before it is kept), and the
thermal throttling. The last section is the log of an open investigation:
hangs under full load.

## Clocks and rails

The SoC has two rails of its own, both from the RK817 PMIC:

| Rail | Feeds | Who asks for a voltage |
|---|---|---|
| `vdd_arm` | the four Cortex-A35 cores | cpufreq (`cpu0_opp_table`) |
| `vdd_logic` | the GPU, the bus between the CPUs and the SoC, the DDR controller | panfrost (`gpu_opp_table`), `px30-bus`, `px30-ddr` |

Every user of `vdd_logic` asks for its own minimum and the regulator core
gives the highest. So the GPU points are ranges (`<target min max>`, max
1150 mV): a single value would be an exact request that conflicts with
the others' minimums (`kernel/dts/rk3326-r36s-common.dtsi`).

### CPU (`cpu0_opp_table`)

| MHz | vdd_arm | |
|---|---|---|
| up to 1296 | mainline | mainline's table |
| 1416, 1512 | 1350 mV | the RK3326's rated maximum, as in the factory tree and Rockchip's kernel |
| 1560 | 1375 mV | overclock, disabled in the tree; `cpu_max=1560` |
| 1608 | 1400 mV | overclock, Rockchip's absolute maximum for vdd_arm; `cpu_max=1608` |

Above 1296 MHz the bus needs `vdd_logic` at least 1.1 V: with the GPU idle
at 950 mV and the CPU at 1416/1512 MHz the SoC froze. `kernel/modules/px30-bus.c`
does what Rockchip's `rockchip,px30-bus` (busfreq-policy `clkfreq`) does: a
clock notifier on APLL raises the floor before the PLL goes up and lowers
it after it goes down (`bus_opp_table`: 950 mV up to 1008 MHz, 1100 mV up
to 1512). The module parameter `px30_bus.high_uv=` (kernel command line)
tries a lower floor for the top point.

### GPU (`gpu_opp_table`, Mali-G31, panfrost)

| MHz | target mV | |
|---|---|---|
| 200 | 950 | |
| 300 | 975 | |
| 400 | 1050 | |
| 480 | 1125 | mainline's top; **off** (gpll/2.5, the half divider: see the hangs below) |
| 600 | 1150 | above Rockchip's 520: `clk_gpu` is gpll (1200 MHz) through an integer or half divider, so 600 = 1200/2 is a rate it really makes (520 is not) |

`config.txt gpu_max=` (400/600) disables the points above it
(`firmware/init` `gpu_dtb`).

### Memory (`dmc_opp_table`, `px30-ddr`)

The TPL (Rockchip's `rk3326_ddr_333MHz_v2.11.bin`, the same on every R36S
distribution) leaves the DDR at 333 MHz. `kernel/modules/px30-ddr.c` asks
BL31 for the rate of `config.txt ddr=` at boot (from the initramfs), with
the request the Rockchip kernel makes (`lcdc_type`, the VOP line flag, so
BL31 switches in the vertical blank), and then scales between 328 MHz and
that rate with the traffic (DFI monitor, `rockchip-dfi.patch`) and the CPU.

| MHz | vdd_logic | |
|---|---|---|
| 328 | 950 mV | the lowest point when scaling |
| 528 | 975 mV | |
| 666 | 1050 mV | Rockchip's kernel |
| 786 | 1100 mV | Rockchip's kernel's top |
| 924 | 1125 mV | overclock |
| 1032 | 1150 mV | overclock, the highest vdd_logic allows |

Refresh: the DDR bin runs the DRAM at the normal refresh rate
(`ddrbin_tool px30 -g`: `ext_temp_ref=0`, `derate_en=0`). The JEDEC rule
for DDR3 above 85 °C (case) is twice the refresh (tREFI 3.9 µs instead of
7.8). Rockchip's `ext_temp_ref` (fixed 2x/4x) is not in the RK3326 bin
(ddrbin_tool's guide lists RK356x, RK3528, RK1808, RV1126B), and `derate`
(refresh from the DRAM's MR4 temperature) is LPDDR only. No R36S
distribution doubles it.

### Profiles (Settings > System > Performance, `rootfs/r36s-settings`)

| Profile | CPU governor | GPU and memory governor |
|---|---|---|
| Powersave | powersave | powersave |
| Balanced (default) | ondemand (up at 70% load, 20 ms sampling, down slowly) | simple_ondemand |
| Performance | performance | performance |

The memory follows the GPU's governor over its whole range, 328 MHz up to
`ddr=`.

## Tweaks

Settings > Tweaks edits these `config.txt` keys; the firmware reads them
before it starts Alpine and changes the device tree it passes on
(`firmware/init`: `cpu_dtb`, `gpu_dtb`, `tweak_dtb`).

| Key | Values (default first) | What |
|---|---|---|
| `ddr` | 786 (as shipped; no line: `boot`, the TPL's 333), 528, 666, 924, 1032 | memory top speed |
| `cpu_max` | 1512, 1560, 1608 | CPU top speed |
| `gpu_max` | 600, 400 | GPU top speed |
| `cpu_uv` | 0-150 mV | every CPU point that much lower |
| `logic_uv` | 0-100 mV | every GPU, DDR and bus point that much lower |

### Trials

New values are a **trial** until they are confirmed (`firmware/init`,
`rootfs/tweak-test`). On the BOOT partition:

| File | |
|---|---|
| `tweaks-good` | the values that passed the test (or the first ones seen) |
| `tweaks-boot` | the values in use, known to start |
| `tweaks-trial` | the values being tried; gone once confirmed |
| `tweaks-mode` | the trial's kind: `boot` or `test` |
| `tweaks-ask` | from Settings, for the next power on: `boot` or `test` |
| `tweaks-result` | one line for Settings: how the last trial ended |

- **Apply** (`boot`): kept once the system has started.
- **Apply and test**, **Test**, or `config.txt` edited by hand (`test`):
  kept only if the test passes.
- A freeze, a watchdog reset or a power off leaves `tweaks-trial`: the next
  power on puts the last good values back (`boot`: `tweaks-boot`; `test`:
  `tweaks-good`) and writes `reverted: ...` in `tweaks-result`.

### The test (`rootfs/tweak-test`)

Under the Performance profile, whatever the saved one:

0. The values took: the memory, CPU and GPU top speeds are those asked.
1. **CPU, GPU and memory under load** for 120 s: stress-ng (every CPU
   method on 4 cores, a 128 MB memory stressor, `--verify`) with glmark2
   drawing on a DRM lease. GPU faults in the kernel log fail it.
2. **Memory test**: memtester on 96 MB.
3. **Memory speed changes**: each point from 328 MHz up to `ddr=` for 8 s,
   then 20 switches between the lowest and the top, under a checked memory
   stressor, with the CPU below px30-ddr's `cpu_khz`.

The system menu shows it (`src/sysmenu/src/tweak_test.rs`): the step, the
time, and twice a second the SoC and GPU temperatures, vdd_logic and the
CPU, GPU and memory speeds (the temperatures turn orange from 85 °C, where
the throttling holds).

For the hangs, every step is written to `BOOT:/logs/boot.log` and synced
as it starts, and during steps 1 and 2 a heartbeat every 5 s:

```
tweaks  step: CPU, GPU and memory under load
tweaks  under load: 25 s, vdd_logic 1125 mV, SoC 73 C, GPU 69 C, memory 786 MHz,
        CPU 1416 MHz, GPU 400 MHz, changes GPU 12 CPU 40
```

`changes` counts the speed changes so far (devfreq `trans_stat`, cpufreq
`stats/total_trans`): the throttling's own steps. After a hang the last
line says when, how hot and what was changing. `logs/pstore/` only ever
holds a panic or oops dump of the boot before (Alpine's kernel is built
without `CONFIG_PSTORE_CONSOLE`), and only after a reset: the hangs so far
left none.

## Throttling

The CPU and the GPU apart, each on its own sensor, as mainline's px30.dtsi
has them; the CPU's zone under `power_allocator`, as Arch R
(`kernel/dts/rk3326-r36s-common.dtsi`, `rootfs/r36s-settings`
`apply_thermal`). Not a setting: every RK3326 kernel uses these trips.

| Zone (sensor) | Trips | Cools | Governor |
|---|---|---|---|
| `soc-thermal` (TSADC 0) | 70 °C threshold, 85 °C target, 115 °C critical | CPU | `power_allocator` |
| `gpu-thermal` (TSADC 1) | 70, 85, 115 °C | GPU, from 85 °C | `step_wise` |

`power_allocator` gives the CPU a power budget from the threshold on and
holds the target with a PID loop: the CPU settles on a speed instead of
stepping up and down around the target as `step_wise` does (in the tweaks
test, under `step_wise`, the CPU changed speed about 40 times a second).
Its power model is px30.dtsi's: the zone's `sustainable-power = <750>`
(mW) and the cores' `dynamic-power-coefficient = <90>`. The 15 °C window
between threshold and target sets the PID's gains (`k_po =
sustainable-power / window`): a 5 °C window, tried first, made it three
times as aggressive and the CPU kept jumping.

The GPU steps down one speed at a time from 85 °C on its own sensor. Until
December 2026 it shared the CPU's budget, as in the Rockchip kernel, with
the Rockchip Mali power model's coefficient (733): a value made for the
vendor Mali driver and never measured with panfrost, so the split of the
budget between CPU and GPU was a guess. Apart, the GPU needs no power
model; the cost is that heat from the GPU slows the CPU first, through
the shared die, until the GPU's own sensor reaches 85 °C.

What the others do (from their sources, December 2026):

| | Trips (SoC) | SoC governor | GPU |
|---|---|---|---|
| Rockchip kernel (ArkOS, dArkOS) | 70 / 85 / 115 | `power_allocator` (kernel default) | in the SoC zone's budget, Mali power model; GPU zone a sensor only |
| mainline, ROCKNIX, Batocera | 70 / 85 / 115 | `step_wise` | own zone, `step_wise` from 85 |
| Arch R | 70 / 85 / 115 | `power_allocator` (udev rule) | own zone, `step_wise` from 85 |

None of them changes the trips on the RK3326; none throttles the DDR.

## Investigation: hangs under full load

Found with the tweaks test in December 2026, on one clone board (v12,
panel 8). The device hangs in step 1 (CPU + GPU + memory under load): the
screen freezes, nothing more reaches the logs, and only twice did the
watchdog reset it. Normal use (games) has not hung so far.

| Memory | SD (TF1) | throttle target | hang at | after |
|---|---|---|---|---|
| 786 | UHS SDR50 100 MHz | 85 | SoC 87 °C, vdd_logic just 1150 -> 1125 | 70-80 s |
| 786 | UHS SDR50 50 MHz | 85 | (no heartbeat yet) | - |
| 666 | UHS SDR50 100 MHz | 85 | 82 °C, falling from 85 | 50-60 s |
| 786 | High Speed 3.3 V 50 MHz | 85 | 86 °C | 30-40 s |
| 786 | UHS SDR50 100 MHz | 85 | **passed** (84-86 °C for about 50 s, vdd_logic 1150 throughout) | - |
| 786 | UHS SDR50 100 MHz | 80 | 85 °C, vdd_logic just 1150 -> 1100 | 100-110 s |
| 528 | UHS SDR50 100 MHz | 80 | 81-82 °C | 70-80 s |
| 786 | UHS SDR50 100 MHz | 70 | **74 °C** (GPU 70 °C), vdd_logic 1150 -> 1125 -> 1100 | 30-40 s |

Ruled out, one at a time:

- **The SD card**: same with UHS at 100 or 50 MHz and with High Speed at
  3.3 V (no tuning, no 1.8 V signalling); no mmc error before any hang.
- **The memory speed**: same at 528, 666 and 786 MHz; memtester passes at
  786 MHz cold (128 MB, right after the switch).
- **A falling vdd_logic as such**: it never went below what the memory
  speed needs (1100 mV at 786).
- **Heat alone**: with the target at 70 °C it hung at 74 °C, earlier and
  cooler than ever, while runs at 81-86 °C lasted longer.

What the hangs shared: they came shortly after the throttling started,
whatever its temperature, and in most of them `vdd_logic` had just changed
(the GPU stepping down from 600 MHz under load).

Then, with `thermal=70`:

| GPU | result |
|---|---|
| its zone's trip at 85 °C (never throttled, 600 MHz throughout) | passed twice; the SoC up to 87 °C; in the second run the GPU stepped 15 times near the end |
| 480 MHz point off (600 -> 400 -> 300 -> 200) | passed: **717 GPU speed changes**, vdd_logic at 1100 mV for the whole 120 s, SoC up to 84 °C |

**Cause: the GPU's 480 MHz point.** It is gpll/2.5, the clock's half
divider, the only GPU rate that is not an integer division of gpll
(600 = /2, 400 = /3, 300 = /4, 200 = /6). Stepping between 600 and 480
under load hung the SoC; with 480 off, hundreds of steps between the
other points held, at the same voltage (1100 mV) and temperatures. So
neither the GPU's speed changes as such nor a low vdd_logic when hot are
the cause. dArkOS runs its "520 MHz" (really 480: no PLL makes 520) at a
fixed rate, which holds. 480 is now off in `rk3326-r36s-common.dtsi`.

Right after one of those passing runs a restart, with the device still
hot and before the test started, hung once and never again: see
[known-issues.md](known-issues.md).

Leads that were not needed in the end, kept for reference:

- the DRAM above 85 °C at the normal refresh rate (see Memory above): less
  likely since the hang at 74 °C;
- CPU 1512 / GPU 600 together: a dArkOS user reports hangs at GPU 600 MHz +
  CPU 1.5 GHz that went away at 1.44 GHz + GPU 520 MHz;
- a thermal pad between the SoC and the back shell (the R36S has no heat
  spreader).
