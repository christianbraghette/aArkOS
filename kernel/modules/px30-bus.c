// SPDX-License-Identifier: GPL-2.0-only
// SPDX-FileCopyrightText: 2026 Christian Braghette <christianbraghette@gmail.com>
/*
 * aArkOS: the PX30/RK3326 logic rail (vdd_logic) floor that the CPU rate
 * needs.
 *
 * vdd_logic feeds the GPU, the bus between the CPUs and the rest of the
 * SoC, and the DDR controller; the CPU cores have a rail of their own
 * (vdd_arm). Above 1296 MHz the bus side needs more than the GPU's lowest
 * point: with the GPU idle at 950 mV and the CPU at 1416 or 1512 MHz the
 * SoC froze. Rockchip's kernel ties vdd_logic to the CPU PLL for this:
 * "rockchip,px30-bus" with busfreq-policy "clkfreq" on APLL
 * (drivers/devfreq/rockchip_bus.c, rockchip_bus_clkfreq, in the vendor
 * kernel dArkOS runs), whose logic this follows:
 *
 *   - a clock notifier on APLL; the floor for a rate is the lowest point of
 *     the operating-points-v2 table at or above it (the highest above the
 *     table): each point is "up to this CPU rate, at least this voltage";
 *   - going up the floor is raised before the PLL changes, and if that
 *     fails the rate change is refused; going down it is lowered after;
 *     an aborted change going up puts the old rate's floor back;
 *   - only a minimum (up to INT_MAX): the regulator core gives the rail the
 *     highest of what its users ask, the GPU (panfrost, a range per
 *     operating point, rk3326-r36s-common.dtsi) and the DDR (px30-ddr)
 *     theirs.
 *
 * high_uv (module parameter, also px30_bus.high_uv= on the kernel command
 * line) replaces the voltage of the table's highest point: for finding the
 * lowest one that holds without rebuilding the device tree.
 */

#include <linux/clk.h>
#include <linux/module.h>
#include <linux/mutex.h>
#include <linux/of.h>
#include <linux/platform_device.h>
#include <linux/pm_opp.h>
#include <linux/regulator/consumer.h>

static unsigned int high_uv;
module_param(high_uv, uint, 0444);
MODULE_PARM_DESC(high_uv, "vdd_logic floor at the highest CPU point, in uV (0: the device tree's)");

struct px30_bus {
	struct device *dev;
	struct clk *clk;
	struct regulator *vdd;
	struct notifier_block nb;
	struct mutex lock;
	unsigned long top_hz;	/* the table's highest point */
	unsigned long uv;	/* the floor asked for now */
	unsigned long changes;
};

/* The floor for a CPU PLL rate: the lowest point at or above it */
static unsigned long px30_bus_floor(struct px30_bus *bus, unsigned long rate)
{
	unsigned long hz = rate;
	struct dev_pm_opp *opp;
	unsigned long uv;

	opp = dev_pm_opp_find_freq_ceil(bus->dev, &hz);
	if (IS_ERR(opp)) {
		/* above the table: its highest point */
		hz = bus->top_hz;
		opp = dev_pm_opp_find_freq_exact(bus->dev, hz, true);
		if (IS_ERR(opp))
			return 0;
	}
	uv = dev_pm_opp_get_voltage(opp);
	dev_pm_opp_put(opp);

	/* A value outside vdd_logic's sane range is ignored */
	if (hz == bus->top_hz && high_uv >= 900000 && high_uv <= 1350000)
		uv = high_uv;
	return uv;
}

static int px30_bus_set(struct px30_bus *bus, unsigned long rate)
{
	unsigned long uv = px30_bus_floor(bus, rate);
	int ret;

	if (!uv)
		return -EINVAL;
	if (uv == bus->uv)
		return 0;
	ret = regulator_set_voltage(bus->vdd, uv, INT_MAX);
	if (ret) {
		dev_err(bus->dev, "cannot hold vdd_logic at %lu uV for %lu MHz (%d)\n",
			uv, rate / 1000000, ret);
		return ret;
	}
	bus->uv = uv;
	bus->changes++;
	return 0;
}

static int px30_bus_clk_notify(struct notifier_block *nb, unsigned long event,
			       void *data)
{
	struct px30_bus *bus = container_of(nb, struct px30_bus, nb);
	struct clk_notifier_data *nd = data;
	int ret = 0;

	mutex_lock(&bus->lock);
	switch (event) {
	case PRE_RATE_CHANGE:
		if (nd->new_rate > nd->old_rate)
			ret = px30_bus_set(bus, nd->new_rate);
		break;
	case POST_RATE_CHANGE:
		if (nd->new_rate < nd->old_rate)
			ret = px30_bus_set(bus, nd->new_rate);
		break;
	case ABORT_RATE_CHANGE:
		if (nd->new_rate > nd->old_rate)
			ret = px30_bus_set(bus, nd->old_rate);
		break;
	}
	mutex_unlock(&bus->lock);
	return notifier_from_errno(ret);
}

static ssize_t floor_uv_show(struct device *dev, struct device_attribute *attr,
			     char *buf)
{
	struct px30_bus *bus = dev_get_drvdata(dev);

	return sysfs_emit(buf, "%lu\n", bus->uv);
}
static DEVICE_ATTR_RO(floor_uv);

static ssize_t changes_show(struct device *dev, struct device_attribute *attr,
			    char *buf)
{
	struct px30_bus *bus = dev_get_drvdata(dev);

	return sysfs_emit(buf, "%lu\n", bus->changes);
}
static DEVICE_ATTR_RO(changes);

static struct attribute *px30_bus_attrs[] = {
	&dev_attr_floor_uv.attr,
	&dev_attr_changes.attr,
	NULL
};
ATTRIBUTE_GROUPS(px30_bus);

static int px30_bus_probe(struct platform_device *pdev)
{
	struct device *dev = &pdev->dev;
	struct dev_pm_opp *opp;
	struct px30_bus *bus;
	unsigned long rate;
	int ret;

	bus = devm_kzalloc(dev, sizeof(*bus), GFP_KERNEL);
	if (!bus)
		return -ENOMEM;
	bus->dev = dev;
	mutex_init(&bus->lock);
	platform_set_drvdata(pdev, bus);

	ret = devm_pm_opp_of_add_table(dev);
	if (ret)
		return dev_err_probe(dev, ret, "no operating points\n");
	bus->top_hz = ULONG_MAX;
	opp = dev_pm_opp_find_freq_floor(dev, &bus->top_hz);
	if (IS_ERR(opp))
		return dev_err_probe(dev, PTR_ERR(opp), "no operating points\n");
	dev_pm_opp_put(opp);

	bus->clk = devm_clk_get(dev, "bus");
	if (IS_ERR(bus->clk))
		return dev_err_probe(dev, PTR_ERR(bus->clk), "no CPU PLL\n");
	bus->vdd = devm_regulator_get(dev, "bus");
	if (IS_ERR(bus->vdd))
		return dev_err_probe(dev, PTR_ERR(bus->vdd), "no bus supply\n");

	/*
	 * Start from the highest point's floor, the safe side whatever the
	 * PLL does meanwhile, then follow its changes: the first one down
	 * lowers it. (The clock calls stay outside bus->lock: the notifier
	 * runs with the clock framework's lock held and then takes bus->lock.)
	 */
	rate = clk_get_rate(bus->clk);
	mutex_lock(&bus->lock);
	ret = px30_bus_set(bus, bus->top_hz);
	mutex_unlock(&bus->lock);
	if (ret)
		return ret;
	bus->nb.notifier_call = px30_bus_clk_notify;
	ret = clk_notifier_register(bus->clk, &bus->nb);
	if (ret)
		return dev_err_probe(dev, ret, "cannot follow the CPU PLL\n");

	dev_info(dev, "vdd_logic floor %lu mV (the %lu MHz point's%s) until the CPU PLL, now %lu MHz, changes\n",
		 bus->uv / 1000, bus->top_hz / 1000000,
		 high_uv ? ", high_uv" : "", rate / 1000000);
	return 0;
}

static void px30_bus_remove(struct platform_device *pdev)
{
	struct px30_bus *bus = platform_get_drvdata(pdev);

	clk_notifier_unregister(bus->clk, &bus->nb);
	regulator_set_voltage(bus->vdd, 0, INT_MAX);
}

static const struct of_device_id px30_bus_of_match[] = {
	{ .compatible = "aarkos,px30-bus" },
	{ }
};
MODULE_DEVICE_TABLE(of, px30_bus_of_match);

static struct platform_driver px30_bus_driver = {
	.probe	= px30_bus_probe,
	.remove	= px30_bus_remove,
	.driver	= {
		.name		= "px30-bus",
		.of_match_table	= px30_bus_of_match,
		.dev_groups	= px30_bus_groups,
	},
};
module_platform_driver(px30_bus_driver);

MODULE_DESCRIPTION("PX30/RK3326 vdd_logic floor for the CPU PLL rate");
MODULE_LICENSE("GPL");
