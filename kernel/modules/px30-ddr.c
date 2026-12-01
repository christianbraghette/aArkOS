// SPDX-License-Identifier: GPL-2.0-only
// SPDX-FileCopyrightText: 2026 Christian Braghette
/*
 * aArkOS: the PX30/RK3326 DDR rate through Rockchip's BL31: set at boot, and
 * then, with a range, scaled with the memory traffic (devfreq).
 *
 * The TPL trains the DDR at 333 MHz and nothing in mainline changes it after
 * that: BL31 owns the DDR controller and PHY, and only it can retrain the
 * DDR at another rate. The kernel asks it through ROCKCHIP_SIP_DRAM_FREQ,
 * the request travelling in two pages shared with the firmware: the first
 * holds the rate, the second the board's DDR settings (drive strength, ODT,
 * de-skew) from the "ddr_timing" node, which BL31 applies when it switches.
 * ROUND_RATE must precede SET_RATE (SET_RATE alone hangs the SoC), and
 * SET_RATE may return with the switch still pending; BL31 then finishes from
 * FIQ and raises the complete interrupt.
 *
 * When it binds, it switches to the point of the node's operating-points-v2
 * table that the mhz parameter names (config.txt ddr=, through the
 * initramfs). With the DDR monitor (DFI, "devfreq-events", rockchip-dfi
 * with rockchip-dfi.patch) it then becomes a devfreq device ("dmc") with
 * the simple_ondemand governor, as the Rockchip kernel's dmc driver
 * (upthreshold 40, downdifferential 20, its px30.dtsi), over the points of
 * the table from the lowest up to that one. The system's performance
 * profile sets its governor as the GPU's (ui::settings, r36s-settings):
 * powersave (328 MHz), simple_ondemand (Balanced) or performance (the
 * top). With simple_ondemand (the last two points with any governor):
 *
 *   - the load is the share of DDR cycles with an access (the DFI counters),
 *     every 100 ms, as bandwidth (load x rate), so samples taken at
 *     different rates compare;
 *   - up at once: above 40% of the current rate, straight to the top;
 *   - with the CPU at 1200 MHz or more (cpu_khz) straight to the top too,
 *     whatever the traffic: emulators wait on the DDR's latency, which the
 *     traffic does not show (mGBA stayed at 328 MHz on traffic alone, and
 *     its sound crackled);
 *   - down slowly: the governor sees the highest bandwidth of the last
 *     hold_ms (1 s), so the rate drops only after a whole second of low
 *     traffic. An emulator's traffic comes in bursts (one frame at a time):
 *     without this the rate would follow every frame;
 *   - a switch only while the screen is being scanned out (the VOP's clocks
 *     on, an active area set), always in the vertical blank (below); with
 *     the screen off the rate stays as it is, since switching then froze
 *     the SoC;
 *   - vdd_logic follows: raised before a switch up, lowered after one down.
 *
 * The initramfs loads it with
 * the display ON (the splash up): with the display off SET_RATE froze the
 * SoC every time, while ArchR and ROCKNIX switch with the screen running
 * (BL31 finishes the switch from FIQ, which may need the VOP). The rate BL31
 * reports after the switch is checked against the one asked for, and
 * anything that fails before the switch leaves the DDR as the TPL set it
 * (the device then does not bind). vdd_logic also feeds
 * the GPU: the driver holds a minimum on it (the point's voltage) for as
 * long as the system runs.
 *
 * BL31 hands out the shared pages once per boot: the module cannot be
 * unloaded and binds once.
 *
 * The display scans out of DDR the whole time. As the Rockchip kernel does
 * (rockchip_dmc.c rockchip_ddr_set_rate, develop-4.19), the request tells
 * BL31 the screen type (MIPI) and asks it to wait (wait_flag0/1): it then
 * switches at the VOP's line flag 1, which the vendor kernel puts at the end
 * of the active area on PX30, inside the vertical blank. Mainline only
 * programs line flag 0, so this sets line flag 1 itself (ArchR's 054 does
 * the same in the VOP driver). vblank=0 sends the request without them,
 * as before.
 *
 * Protocol and DDR settings layout from ArchR's px30_dmc.c
 * (archr-linux/Arch-R, projects/ArchR/devices/RK3326/patches/linux/
 * 051-devfreq-add-a-px30-rk3326-dmc-driver.patch), itself after ROCKNIX's
 * px30_dmc.c (Zhenyu Qi) and Rockchip's rockchip_dmc.c (develop-5.10).
 */

#include <linux/arm-smccc.h>
#include <linux/clk.h>
#include <linux/clk-provider.h>
#include <linux/completion.h>
#include <linux/cpu.h>
#include <linux/cpufreq.h>
#include <linux/devfreq.h>
#include <linux/devfreq-event.h>
#include <linux/math64.h>
#include <linux/interrupt.h>
#include <linux/io.h>
#include <linux/irq.h>
#include <linux/module.h>
#include <linux/of.h>
#include <linux/of_address.h>
#include <linux/platform_device.h>
#include <linux/pm_opp.h>
#include <linux/pm_qos.h>
#include <linux/regulator/consumer.h>
#include <linux/sizes.h>
#include <linux/slab.h>

#include <soc/rockchip/pm_domains.h>
#include <soc/rockchip/rockchip_sip.h>

/* Rockchip's downstream BL31 for PX30 (ArchR 050, vendor rockchip_sip.h) */
#define PX30_SIP_DRAM_GET_VERSION	0x08	/* SET_ODT_PD's number */
#define PX30_SIP_SHARE_MEM		0x82000009
#define PX30_SIP_SHARE_PAGE_TYPE_DDR	2
#define PX30_SIP_RET_SET_RATE_TIMEOUT	-6	/* switch pending, IRQ follows */

/* Five 60 Hz frames, as long as the vendor driver waits */
#define PX30_DDR_WAIT_MS	85
/* Oldest DDR interface of BL31 the vendor driver accepts */
#define PX30_DDR_MIN_VERSION	0x103

static unsigned int mhz = 528;
module_param(mhz, uint, 0444);
MODULE_PARM_DESC(mhz, "DDR rate, in MHz: a point of the device tree's table");

static unsigned int cpu_khz = 1200000;
module_param(cpu_khz, uint, 0444);
MODULE_PARM_DESC(cpu_khz, "CPU rate from which the DDR goes to the top, in kHz (0: traffic only)");

static unsigned int hold_ms = 1000;
module_param(hold_ms, uint, 0444);
MODULE_PARM_DESC(hold_ms, "Low traffic needed this long before the rate goes down, in ms");

/* devfreq polling, and how many samples the hold keeps (hold_ms at most) */
#define PX30_DDR_POLL_MS	100
#define PX30_DDR_HOLD_MAX	50

static bool vblank = true;
module_param(vblank, bool, 0444);
MODULE_PARM_DESC(vblank, "Switch in the vertical blank of the screen (as the Rockchip kernel)");

/* VOP big (the one driving the DSI), mainline rockchip_vop_reg.h */
#define PX30_VOP_REG_CFG_DONE		0x000
#define PX30_VOP_LINE_FLAG		0x030	/* flag 0: 11:0, flag 1: 27:16 */
#define PX30_VOP_DSP_VACT_ST_END	0x10c	/* active end: 11:0 */
/* Screen types of the BL31 interface (vendor rockchip_dmc.h) */
#define PX30_DDR_SCREEN_NULL		0
#define PX30_DDR_SCREEN_MIPI		7

/* PX30S: bits 15:14 of DDR_GRF_CON1 are 3 (vendor rockchip-cpuinfo.c).
 * Its BL31 needs a DDR FSP setup first, which only the vendor kernel does. */
#define PX30_DDR_GRF_BASE	0xff630000
#define PX30_DDR_GRF_CON1	0x04

/* Per rank: four byte lanes of 21 signals, packed into 11 words each */
#define PX30_DDR_LANES		4
#define PX30_DDR_LANE_SKEWS	21
#define PX30_DDR_LANE_WORDS	DIV_ROUND_UP(PX30_DDR_LANE_SKEWS, 2)

/* Start of the request page */
struct px30_ddr_req {
	u32 hz;
	u32 lcdc_type;
	u32 vop;
	u32 vop_dclk_mode;
	u32 sr_idle_en;
	u32 addr_mcu_el3;
	u32 wait_flag1;
	u32 wait_flag0;
	u32 complt_hwirq;
};

/* The timing page holds struct px30_ddr_timing: these first, in this order */
static const char * const px30_ddr_param_names[] = {
	"ddr2_speed_bin", "ddr3_speed_bin", "ddr4_speed_bin",
	"pd_idle", "sr_idle", "sr_mc_gate_idle", "srpd_lite_idle",
	"standby_idle", "auto_pd_dis_freq", "auto_sr_dis_freq",
	"ddr2_dll_dis_freq", "ddr3_dll_dis_freq", "ddr4_dll_dis_freq",
	"phy_dll_dis_freq",

	"ddr2_odt_dis_freq", "phy_ddr2_odt_dis_freq", "ddr2_drv", "ddr2_odt",
	"phy_ddr2_ca_drv", "phy_ddr2_ck_drv", "phy_ddr2_dq_drv", "phy_ddr2_odt",

	"ddr3_odt_dis_freq", "phy_ddr3_odt_dis_freq", "ddr3_drv", "ddr3_odt",
	"phy_ddr3_ca_drv", "phy_ddr3_ck_drv", "phy_ddr3_dq_drv", "phy_ddr3_odt",

	"phy_lpddr2_odt_dis_freq", "lpddr2_drv", "phy_lpddr2_ca_drv",
	"phy_lpddr2_ck_drv", "phy_lpddr2_dq_drv", "phy_lpddr2_odt",

	"lpddr3_odt_dis_freq", "phy_lpddr3_odt_dis_freq", "lpddr3_drv",
	"lpddr3_odt", "phy_lpddr3_ca_drv", "phy_lpddr3_ck_drv",
	"phy_lpddr3_dq_drv", "phy_lpddr3_odt",

	"lpddr4_odt_dis_freq", "phy_lpddr4_odt_dis_freq", "lpddr4_drv",
	"lpddr4_dq_odt", "lpddr4_ca_odt", "phy_lpddr4_ca_drv",
	"phy_lpddr4_ck_cs_drv", "phy_lpddr4_dq_drv", "phy_lpddr4_odt",

	"ddr4_odt_dis_freq", "phy_ddr4_odt_dis_freq", "ddr4_drv", "ddr4_odt",
	"phy_ddr4_ca_drv", "phy_ddr4_ck_drv", "phy_ddr4_dq_drv", "phy_ddr4_odt",
};

static const char * const px30_ddr_ca_names[] = {
	"ddr3a1_ddr4a9_de-skew", "ddr3a0_ddr4a10_de-skew",
	"ddr3a3_ddr4a6_de-skew", "ddr3a2_ddr4a4_de-skew",
	"ddr3a5_ddr4a8_de-skew", "ddr3a4_ddr4a5_de-skew",
	"ddr3a7_ddr4a11_de-skew", "ddr3a6_ddr4a7_de-skew",
	"ddr3a9_ddr4a0_de-skew", "ddr3a8_ddr4a13_de-skew",
	"ddr3a11_ddr4a3_de-skew", "ddr3a10_ddr4cs0_de-skew",
	"ddr3a13_ddr4a2_de-skew", "ddr3a12_ddr4ba1_de-skew",
	"ddr3a15_ddr4odt0_de-skew", "ddr3a14_ddr4a1_de-skew",
	"ddr3ba1_ddr4a15_de-skew", "ddr3ba0_ddr4bg0_de-skew",
	"ddr3ras_ddr4cke_de-skew", "ddr3ba2_ddr4ba0_de-skew",
	"ddr3we_ddr4bg1_de-skew", "ddr3cas_ddr4a12_de-skew",
	"ddr3ckn_ddr4ckn_de-skew", "ddr3ckp_ddr4ckp_de-skew",
	"ddr3cke_ddr4a16_de-skew", "ddr3odt0_ddr4a14_de-skew",
	"ddr3cs0_ddr4act_de-skew", "ddr3reset_ddr4reset_de-skew",
	"ddr3cs1_ddr4cs1_de-skew", "ddr3odt1_ddr4odt1_de-skew",
};

struct px30_ddr_timing {
	u32 param[ARRAY_SIZE(px30_ddr_param_names)];
	u32 ca_skew[ARRAY_SIZE(px30_ddr_ca_names) / 2];
	u32 cs_skew[2][PX30_DDR_LANES * PX30_DDR_LANE_WORDS];
	u32 available;
};

static_assert(sizeof(struct px30_ddr_timing) <= SZ_4K);

struct px30_ddr {
	struct device *dev;
	struct px30_ddr_req __iomem *req;
	struct completion done;
	struct regulator *vdd;
	int irq;
	unsigned long target;	/* the highest operating point */
	unsigned long volt;	/* its vdd_logic */
	unsigned long rate;	/* as BL31 reports it */
	u32 screen;		/* screen type for BL31, PX30_DDR_SCREEN_* */

	/* Scaling (devfreq), only with a range and the DDR monitor */
	struct devfreq *devfreq;
	struct devfreq_event_dev *edev;
	struct devfreq_dev_profile profile;
	struct devfreq_simple_ondemand_data ondemand;
	struct clk *vop_clk[3];	/* the VOP's: all on while it scans out */
	unsigned long bw[PX30_DDR_HOLD_MAX];	/* load x MHz, per mille */
	unsigned int bw_n, bw_i;
	unsigned long switches, skipped;
};

/*
 * Line flag 1 of the VOP at the end of its active area, where BL31 times the
 * switch; the screen type for the request, NULL (no wait) when the VOP shows
 * nothing. The initramfs loads this only with the DSI enabled, so the VOP is
 * powered and clocked. (The VOP driver's register cache does not know this
 * bit field: a later mode set may clear it, after the switch.)
 */
static u32 px30_ddr_vblank_setup(struct px30_ddr *ddr)
{
	struct device_node *np;
	void __iomem *vop;
	u32 vact_end, flag;

	np = of_find_compatible_node(NULL, NULL, "rockchip,px30-vop-big");
	if (!np)
		return PX30_DDR_SCREEN_NULL;
	vop = of_device_is_available(np) ? of_iomap(np, 0) : NULL;
	of_node_put(np);
	if (!vop)
		return PX30_DDR_SCREEN_NULL;

	/*
	 * Written only when it is not there yet (first switch, after a mode
	 * set): these writes and cfg_done are outside the VOP driver's lock,
	 * and a cfg_done in the middle of its plane update would show that
	 * update half done for a frame
	 */
	vact_end = readl(vop + PX30_VOP_DSP_VACT_ST_END) & 0xfff;
	flag = readl(vop + PX30_VOP_LINE_FLAG);
	if (vact_end && ((flag >> 16) & 0xfff) != vact_end) {
		flag = (flag & ~(0xfffU << 16)) | (vact_end << 16);
		writel(flag, vop + PX30_VOP_LINE_FLAG);
		writel(readl(vop + PX30_VOP_REG_CFG_DONE) | 1, vop + PX30_VOP_REG_CFG_DONE);
		dev_info_once(ddr->dev, "switching in the vertical blank (VOP line flag 1 at line %u)\n",
			 vact_end);
	}
	iounmap(vop);
	return vact_end ? PX30_DDR_SCREEN_MIPI : PX30_DDR_SCREEN_NULL;
}

static struct arm_smccc_res px30_ddr_sip(u32 page, u32 cmd)
{
	struct arm_smccc_res res;

	arm_smccc_smc(ROCKCHIP_SIP_DRAM_FREQ, page, 0, cmd, 0, 0, 0, 0, &res);
	return res;
}

static bool px30_ddr_is_px30s(void)
{
	void __iomem *grf = ioremap(PX30_DDR_GRF_BASE, SZ_4K);
	u32 val;

	if (!grf)
		return true;	/* unknown: do not touch the DDR */
	val = readl_relaxed(grf + PX30_DDR_GRF_CON1);
	iounmap(grf);
	return ((val >> 14) & 0x3) == 0x3;
}

/* Four bits per signal, the first of each pair in the high nibble */
static int px30_ddr_read_skew(struct device_node *np, const char *name,
			      u32 *word, bool low)
{
	u32 val;
	int ret;

	ret = of_property_read_u32(np, name, &val);
	if (ret)
		return ret;
	if (val > 0xf)
		return -ERANGE;

	*word |= val << (low ? 0 : 4);
	return 0;
}

static int px30_ddr_read_cs_skew(struct device_node *np, unsigned int cs,
				 u32 *words)
{
	unsigned int lane, i;
	char name[32];
	int ret;

	for (lane = 0; lane < PX30_DDR_LANES; lane++) {
		for (i = 0; i < PX30_DDR_LANE_SKEWS; i++) {
			if (i < 2)
				snprintf(name, sizeof(name), "cs%u_dm%u_%cx_de-skew",
					 cs, lane, i % 2 ? 't' : 'r');
			else if (i < 18)
				snprintf(name, sizeof(name), "cs%u_dq%u_%cx_de-skew",
					 cs, lane * 8 + (i - 2) / 2,
					 i % 2 ? 't' : 'r');
			else if (i == 18)
				snprintf(name, sizeof(name), "cs%u_dqs%u_rx_de-skew",
					 cs, lane);
			else
				snprintf(name, sizeof(name), "cs%u_dqs%u%c_tx_de-skew",
					 cs, lane, i == 19 ? 'p' : 'n');

			/* The odd signal out of a lane sits alone, low nibble */
			ret = px30_ddr_read_skew(np, name,
						 &words[lane * PX30_DDR_LANE_WORDS + i / 2],
						 i % 2 || i == PX30_DDR_LANE_SKEWS - 1);
			if (ret)
				return ret;
		}
	}

	return 0;
}

static int px30_ddr_parse_timing(struct device_node *np,
				 struct px30_ddr_timing *t)
{
	unsigned int i;
	int ret;

	for (i = 0; i < ARRAY_SIZE(px30_ddr_param_names); i++) {
		ret = of_property_read_u32(np, px30_ddr_param_names[i],
					   &t->param[i]);
		if (ret)
			return ret;
	}

	for (i = 0; i < ARRAY_SIZE(px30_ddr_ca_names); i++) {
		ret = px30_ddr_read_skew(np, px30_ddr_ca_names[i],
					 &t->ca_skew[i / 2], i % 2);
		if (ret)
			return ret;
	}

	for (i = 0; i < ARRAY_SIZE(t->cs_skew); i++) {
		ret = px30_ddr_read_cs_skew(np, i, t->cs_skew[i]);
		if (ret)
			return ret;
	}

	t->available = 1;
	return 0;
}

/* The board's DDR settings into the timing page; none: the TPL's stay */
static int px30_ddr_load_timing(struct px30_ddr *ddr, void __iomem *page)
{
	struct device_node *np;
	struct px30_ddr_timing *t;
	int ret;

	np = of_parse_phandle(ddr->dev->of_node, "ddr_timing", 0);
	if (!np) {
		dev_info(ddr->dev, "no ddr_timing, keeping the loader's DDR settings\n");
		return 0;
	}

	t = kzalloc(sizeof(*t), GFP_KERNEL);
	if (!t) {
		of_node_put(np);
		return -ENOMEM;
	}

	ret = px30_ddr_parse_timing(np, t);
	of_node_put(np);
	if (ret)
		dev_warn(ddr->dev, "incomplete ddr_timing (%d), keeping the loader's DDR settings\n",
			 ret);
	else
		memcpy_toio(page, t, sizeof(*t));
	kfree(t);
	return 0;
}

static irqreturn_t px30_ddr_complete_irq(int irq, void *data)
{
	struct px30_ddr *ddr = data;

	complete(&ddr->done);
	return IRQ_HANDLED;
}

static int px30_ddr_read_rate(struct px30_ddr *ddr)
{
	struct arm_smccc_res res;

	res = px30_ddr_sip(PX30_SIP_SHARE_PAGE_TYPE_DDR,
			   ROCKCHIP_SIP_CONFIG_DRAM_GET_RATE);
	if (res.a0 || !res.a1)
		return -EIO;

	ddr->rate = res.a1;
	return 0;
}

static int px30_ddr_set_rate(struct px30_ddr *ddr, unsigned long rate)
{
	struct pm_qos_request qos = {};
	struct arm_smccc_res res;
	int ret;

	/* SET_RATE hangs the SoC unless ROUND_RATE prepared it */
	writel(rate, &ddr->req->hz);
	res = px30_ddr_sip(PX30_SIP_SHARE_PAGE_TYPE_DDR,
			   ROCKCHIP_SIP_CONFIG_DRAM_ROUND_RATE);
	if (res.a0 || !res.a1)
		return -EINVAL;
	rate = res.a1;
	if (rate == ddr->rate)
		return 0;

	ret = rockchip_pmu_block();
	if (ret)
		return ret;
	cpus_read_lock();
	/* BL31 parks the other CPUs through FIQ: keep them out of deep idle */
	cpu_latency_qos_add_request(&qos, 0);

	writel(rate, &ddr->req->hz);
	/* With a screen, BL31 switches at the VOP line flag, in the blank */
	writel(ddr->screen, &ddr->req->lcdc_type);
	writel(ddr->screen != PX30_DDR_SCREEN_NULL, &ddr->req->wait_flag1);
	writel(ddr->screen != PX30_DDR_SCREEN_NULL, &ddr->req->wait_flag0);
	reinit_completion(&ddr->done);
	res = px30_ddr_sip(PX30_SIP_SHARE_PAGE_TYPE_DDR,
			   ROCKCHIP_SIP_CONFIG_DRAM_SET_RATE);
	if ((int)res.a1 == PX30_SIP_RET_SET_RATE_TIMEOUT &&
	    !wait_for_completion_timeout(&ddr->done,
					 msecs_to_jiffies(PX30_DDR_WAIT_MS)))
		dev_warn(ddr->dev, "no completion from BL31\n");

	cpu_latency_qos_remove_request(&qos);
	cpus_read_unlock();
	rockchip_pmu_unblock();

	ret = px30_ddr_read_rate(ddr);
	if (ret || res.a0 || ddr->rate != rate) {
		dev_err(ddr->dev, "switch to %lu Hz failed (%#lx), DDR at %lu Hz\n",
			rate, res.a0, ddr->rate);
		return -EIO;
	}

	return 0;
}

/*
 * The switch, in order (px30_ddr_switch); each step that ends is in the
 * kernel log:
 *   1  BL31's DDR interface version
 *   2  the pages shared with BL31, the DDR settings, DRAM_INIT, the rate now
 *   3  ROUND_RATE to the target (BL31 prepares the switch)
 *   4  vdd_logic at least the target's voltage
 *   5  SET_RATE (ROUND_RATE again first), then the rate BL31 reports
 */
static int px30_ddr_do_step(struct px30_ddr *ddr, int step)
{
	struct device *dev = ddr->dev;
	struct arm_smccc_res res;
	void __iomem *share;
	int ret;

	switch (step) {
	case 1:
		res = px30_ddr_sip(0, PX30_SIP_DRAM_GET_VERSION);
		if (res.a0 || res.a1 < PX30_DDR_MIN_VERSION) {
			dev_err(dev, "step 1: BL31 without DDR frequency scaling (%#lx, %#lx)\n",
				res.a0, res.a1);
			return -ENODEV;
		}
		dev_info(dev, "step 1: BL31 DDR interface %#lx\n", res.a1);
		return 0;
	case 2:
		/* The request page, then the timing page */
		arm_smccc_smc(PX30_SIP_SHARE_MEM, 2, PX30_SIP_SHARE_PAGE_TYPE_DDR,
			      0, 0, 0, 0, 0, &res);
		if (res.a0) {
			dev_err(dev, "step 2: no memory shared with BL31 (%#lx)\n", res.a0);
			return -ENOMEM;
		}
		share = devm_ioremap(dev, res.a1, 2 * SZ_4K);
		if (!share)
			return -ENOMEM;
		memset_io(share, 0, 2 * SZ_4K);
		ddr->req = share;
		ret = px30_ddr_load_timing(ddr, share + SZ_4K);
		if (ret)
			return ret;
		writel(irqd_to_hwirq(irq_get_irq_data(ddr->irq)), &ddr->req->complt_hwirq);
		res = px30_ddr_sip(PX30_SIP_SHARE_PAGE_TYPE_DDR,
				   ROCKCHIP_SIP_CONFIG_DRAM_INIT);
		if (res.a0) {
			dev_err(dev, "step 2: BL31 DDR init failed (%#lx)\n", res.a0);
			return -EIO;
		}
		ret = px30_ddr_read_rate(ddr);
		if (ret) {
			dev_err(dev, "step 2: BL31 does not report the DDR rate\n");
			return ret;
		}
		dev_info(dev, "step 2: pages shared, DDR init done, DDR at %lu MHz\n",
			 ddr->rate / 1000000);
		return 0;
	case 3:
		writel(ddr->target, &ddr->req->hz);
		res = px30_ddr_sip(PX30_SIP_SHARE_PAGE_TYPE_DDR,
				   ROCKCHIP_SIP_CONFIG_DRAM_ROUND_RATE);
		if (res.a0 || !res.a1) {
			dev_err(dev, "step 3: ROUND_RATE %lu Hz refused (%#lx)\n",
				ddr->target, res.a0);
			return -EINVAL;
		}
		dev_info(dev, "step 3: ROUND_RATE %lu -> %lu Hz\n", ddr->target, res.a1);
		return 0;
	case 4:
		/* Only a minimum: the GPU shares the rail */
		ret = regulator_set_voltage(ddr->vdd, ddr->volt, INT_MAX);
		if (ret) {
			dev_err(dev, "step 4: cannot hold vdd_logic at %lu uV (%d)\n",
				ddr->volt, ret);
			return ret;
		}
		dev_info(dev, "step 4: vdd_logic >= %lu mV (now %d mV)\n", ddr->volt / 1000,
			 regulator_get_voltage(ddr->vdd) / 1000);
		return 0;
	case 5:
		ddr->screen = vblank ? px30_ddr_vblank_setup(ddr) : PX30_DDR_SCREEN_NULL;
		ret = px30_ddr_set_rate(ddr, ddr->target);
		if (ret) {
			regulator_set_voltage(ddr->vdd, 0, INT_MAX);
			return ret;
		}
		dev_info(dev, "step 5: DDR at %lu MHz\n", ddr->rate / 1000000);
		return 0;
	}
	return -EINVAL;
}

static int px30_ddr_switch(struct px30_ddr *ddr)
{
	int step, ret;

	for (step = 1; step <= 5; step++) {
		ret = px30_ddr_do_step(ddr, step);
		if (ret)
			return ret;
	}
	return 0;
}

/* ---- scaling (devfreq) ---------------------------------------------------- */

/* The VOP scans out: its clocks are all on (they are off with the screen off) */
static bool px30_ddr_screen_on(struct px30_ddr *ddr)
{
	unsigned int i;

	for (i = 0; i < ARRAY_SIZE(ddr->vop_clk); i++)
		if (!ddr->vop_clk[i] || !__clk_is_enabled(ddr->vop_clk[i]))
			return false;
	return true;
}

static int px30_ddr_target(struct device *dev, unsigned long *freq, u32 flags)
{
	struct px30_ddr *ddr = dev_get_drvdata(dev);
	unsigned long old = ddr->rate, volt;
	struct dev_pm_opp *opp;
	int ret;

	opp = devfreq_recommended_opp(dev, freq, flags);
	if (IS_ERR(opp))
		return PTR_ERR(opp);
	volt = dev_pm_opp_get_voltage(opp);
	dev_pm_opp_put(opp);
	if (*freq == old)
		return 0;

	/* Screen off (or no VOP): the rate stays, the governor asks again */
	ddr->screen = px30_ddr_screen_on(ddr) && vblank ?
		px30_ddr_vblank_setup(ddr) : PX30_DDR_SCREEN_NULL;
	if (!px30_ddr_screen_on(ddr) || (vblank && ddr->screen == PX30_DDR_SCREEN_NULL)) {
		ddr->skipped++;
		*freq = old;
		return 0;
	}

	/* Going up, vdd_logic first */
	if (*freq > old) {
		ret = regulator_set_voltage(ddr->vdd, volt, INT_MAX);
		if (ret) {
			dev_err(dev, "cannot hold vdd_logic at %lu uV (%d)\n", volt, ret);
			*freq = old;
			return ret;
		}
	}

	/*
	 * No switch when it fails or when BL31 rounds the rate to the one the
	 * DDR already runs at (px30_ddr_set_rate() returns 0 then): the old
	 * rate's voltage stays, or comes back after a raise
	 */
	ret = px30_ddr_set_rate(ddr, *freq);
	if (ret || ddr->rate == old) {
		if (*freq > old)
			regulator_set_voltage(ddr->vdd, ddr->volt, INT_MAX);
		*freq = ddr->rate;
		return ret;
	}
	ddr->switches++;

	/* Going down, vdd_logic after */
	if (*freq < old)
		regulator_set_voltage(ddr->vdd, volt, INT_MAX);
	ddr->volt = volt;
	return 0;
}

/*
 * The load for the governor: the highest bandwidth of the last hold_ms
 * (fast up, slow down), against what the current rate can carry.
 */
static int px30_ddr_get_dev_status(struct device *dev,
				   struct devfreq_dev_status *stat)
{
	struct px30_ddr *ddr = dev_get_drvdata(dev);
	struct devfreq_event_data ed;
	unsigned long cur = ddr->rate / 1000000, peak = 0;
	unsigned int i;
	u64 pm = 0;
	int ret;

	ret = devfreq_event_get_event(ddr->edev, &ed);
	if (ret)
		return ret;
	if (ed.total_count)
		pm = min_t(u64, div64_u64((u64)ed.load_count * 1000, ed.total_count), 1000);

	/*
	 * A busy CPU wants the top rate whatever the traffic: an emulator is
	 * held up by the DDR's latency on each cache miss, not by its bandwidth
	 * (mGBA stayed at 328 MHz, under 40% of it, and its sound crackled as
	 * at the loader's 333). The sample is then a full load at the top rate.
	 */
	if (cpu_khz && cpufreq_quick_get(0) >= cpu_khz)
		ddr->bw[ddr->bw_i] = 1000 * (ddr->target / 1000000);
	else
		ddr->bw[ddr->bw_i] = pm * cur;
	ddr->bw_i = (ddr->bw_i + 1) % ddr->bw_n;
	for (i = 0; i < ddr->bw_n; i++)
		peak = max(peak, ddr->bw[i]);

	stat->current_frequency = ddr->rate;
	stat->total_time = 1000 * cur;
	stat->busy_time = min(peak, stat->total_time);
	return 0;
}

static int px30_ddr_get_cur_freq(struct device *dev, unsigned long *freq)
{
	struct px30_ddr *ddr = dev_get_drvdata(dev);

	*freq = ddr->rate;
	return 0;
}

static ssize_t switches_show(struct device *dev, struct device_attribute *attr,
			     char *buf)
{
	struct px30_ddr *ddr = dev_get_drvdata(dev);

	return sysfs_emit(buf, "%lu %lu\n", ddr->switches, ddr->skipped);
}
static DEVICE_ATTR_RO(switches);

/* The VOP's clocks, to tell whether it scans out */
static int px30_ddr_get_vop(struct px30_ddr *ddr)
{
	static const char * const names[] = { "aclk_vop", "dclk_vop", "hclk_vop" };
	struct device_node *np;
	unsigned int i;
	int ret = 0;

	np = of_find_compatible_node(NULL, NULL, "rockchip,px30-vop-big");
	if (!np)
		return -ENODEV;
	for (i = 0; i < ARRAY_SIZE(names) && !ret; i++) {
		ddr->vop_clk[i] = of_clk_get_by_name(np, names[i]);
		if (IS_ERR(ddr->vop_clk[i])) {
			ret = PTR_ERR(ddr->vop_clk[i]);
			ddr->vop_clk[i] = NULL;
		}
	}
	of_node_put(np);
	return ret;
}

/*
 * After the switch at boot: scale from the lowest point up to mhz with the
 * traffic (the performance profile may then pick another governor)
 */
static int px30_ddr_scaling(struct px30_ddr *ddr)
{
	struct device *dev = ddr->dev;
	unsigned long hz;
	struct dev_pm_opp *opp;
	int ret;

	ddr->edev = devfreq_event_get_edev_by_phandle(dev, "devfreq-events", 0);
	if (IS_ERR(ddr->edev)) {
		dev_warn(dev, "no DDR monitor (%ld): fixed at %lu MHz\n",
			 PTR_ERR(ddr->edev), ddr->rate / 1000000);
		ddr->edev = NULL;
		return 0;
	}
	ret = px30_ddr_get_vop(ddr);
	if (ret) {
		dev_warn(dev, "no VOP clocks (%d): fixed at %lu MHz\n", ret,
			 ddr->rate / 1000000);
		return 0;
	}
	ret = devfreq_event_enable_edev(ddr->edev);
	if (ret)
		return ret;

	/* Only the points up to mhz: above it nothing was tested */
	for (hz = 0; !IS_ERR(opp = dev_pm_opp_find_freq_ceil(dev, &hz)); hz++) {
		dev_pm_opp_put(opp);
		if (hz > ddr->target)
			dev_pm_opp_disable(dev, hz);
	}

	ddr->bw_n = clamp(hold_ms / PX30_DDR_POLL_MS, 1U, (unsigned int)PX30_DDR_HOLD_MAX);
	ddr->ondemand.upthreshold = 40;
	ddr->ondemand.downdifferential = 20;
	ddr->profile.polling_ms = PX30_DDR_POLL_MS;
	ddr->profile.initial_freq = ddr->rate;
	ddr->profile.target = px30_ddr_target;
	ddr->profile.get_dev_status = px30_ddr_get_dev_status;
	ddr->profile.get_cur_freq = px30_ddr_get_cur_freq;

	ddr->devfreq = devm_devfreq_add_device(dev, &ddr->profile,
					       DEVFREQ_GOV_SIMPLE_ONDEMAND,
					       &ddr->ondemand);
	if (IS_ERR(ddr->devfreq)) {
		ret = PTR_ERR(ddr->devfreq);
		ddr->devfreq = NULL;
		devfreq_event_disable_edev(ddr->edev);
		dev_warn(dev, "no devfreq (%d): fixed at %lu MHz\n", ret, ddr->rate / 1000000);
		return 0;
	}
	devm_devfreq_register_opp_notifier(dev, ddr->devfreq);
	if (device_create_file(dev, &dev_attr_switches))
		dev_warn(dev, "no switches attribute\n");
	dev_info(dev, "scaling up to %lu MHz with the traffic (simple_ondemand 40/20) and the CPU (top from %u MHz), down after %u ms\n",
		 ddr->target / 1000000, cpu_khz / 1000, ddr->bw_n * PX30_DDR_POLL_MS);
	return 0;
}

static int px30_ddr_probe(struct platform_device *pdev)
{
	struct device *dev = &pdev->dev;
	struct dev_pm_opp *opp;
	struct px30_ddr *ddr;
	int ret;

	if (px30_ddr_is_px30s())
		return dev_err_probe(dev, -ENODEV, "PX30S/RK3326S: DDR left as the loader set it\n");

	ddr = devm_kzalloc(dev, sizeof(*ddr), GFP_KERNEL);
	if (!ddr)
		return -ENOMEM;
	ddr->dev = dev;
	init_completion(&ddr->done);
	platform_set_drvdata(pdev, ddr);

	/* The target: the operating point mhz names, and its vdd_logic */
	ret = devm_pm_opp_of_add_table(dev);
	if (ret)
		return dev_err_probe(dev, ret, "no operating points\n");
	ddr->target = (unsigned long)mhz * 1000000;
	opp = dev_pm_opp_find_freq_exact(dev, ddr->target, true);
	if (IS_ERR(opp))
		return dev_err_probe(dev, PTR_ERR(opp), "no %u MHz point in the table\n", mhz);
	ddr->volt = dev_pm_opp_get_voltage(opp);
	dev_pm_opp_put(opp);

	ddr->vdd = devm_regulator_get(dev, "center");
	if (IS_ERR(ddr->vdd))
		return dev_err_probe(dev, PTR_ERR(ddr->vdd), "no center supply\n");

	ddr->irq = platform_get_irq_byname(pdev, "complete_irq");
	if (ddr->irq < 0)
		return ddr->irq;
	/* Left enabled: it may fire before SET_RATE returns */
	ret = devm_request_irq(dev, ddr->irq, px30_ddr_complete_irq, 0,
			       dev_name(dev), ddr);
	if (ret)
		return ret;

	dev_info(dev, "switching to %lu MHz, vdd_logic >= %lu mV\n",
		 ddr->target / 1000000, ddr->volt / 1000);
	ret = px30_ddr_switch(ddr);
	if (ret)
		return ret;
	return px30_ddr_scaling(ddr);
}

static const struct of_device_id px30_ddr_of_match[] = {
	{ .compatible = "aarkos,px30-ddr" },
	{ }
};
/* No MODULE_DEVICE_TABLE: udev must not load it; the initramfs loads it
 * once the display is on (only with r36s.ddr=MHZ on the command line:
 * config.txt ddr=, through the firmware) */

static struct platform_driver px30_ddr_driver = {
	.probe	= px30_ddr_probe,
	.driver	= {
		.name			= "px30-ddr",
		.of_match_table		= px30_ddr_of_match,
		/* BL31 hands out the shared pages once per boot */
		.suppress_bind_attrs	= true,
	},
};

/* No module_exit: once loaded it stays (the shared pages are per boot) */
static int __init px30_ddr_init(void)
{
	return platform_driver_register(&px30_ddr_driver);
}
module_init(px30_ddr_init);

MODULE_DESCRIPTION("PX30/RK3326 DDR rate through BL31: set at boot, then scaled with the traffic");
MODULE_LICENSE("GPL");
