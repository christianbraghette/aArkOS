// SPDX-License-Identifier: GPL-2.0
// SPDX-FileCopyrightText: 2026 Christian Braghette
/*
 * aArkOS: the Rockchip kernel's RK817 fuel gauge and charger drivers
 * (rk817_battery.c, rk817_charger.c) on a mainline kernel.
 *
 * The mainline RK8xx MFD creates a single "rk817-charger" cell, without a
 * device tree node, for its own rk817_charger driver. This module binds to
 * that cell in its place and creates the two devices the Rockchip drivers
 * expect, children of the PMIC like the Rockchip MFD makes them, on the
 * PMIC's "battery" (compatible "rk817,battery") and "charger" (compatible
 * "rk817,charger") nodes.
 */

#include <linux/module.h>
#include <linux/of.h>
#include <linux/platform_device.h>

extern struct platform_driver rk817_battery_driver;
extern struct platform_driver rk817_charge_driver;

static void rk817_bsp_unregister(void *data)
{
	platform_device_unregister(data);
}

static int rk817_bsp_add(struct device *dev, const char *node,
			 const char *name)
{
	struct device *pmic = dev->parent;
	struct platform_device_info info = {
		.parent = pmic,
		.name = name,
		.id = PLATFORM_DEVID_NONE,
	};
	struct platform_device *pdev;
	struct device_node *np;

	np = of_get_child_by_name(pmic->of_node, node);
	if (!np || !of_device_is_available(np)) {
		of_node_put(np);
		dev_warn(dev, "no %s node under the PMIC\n", node);
		return 0;
	}

	info.fwnode = of_fwnode_handle(np);
	pdev = platform_device_register_full(&info);
	of_node_put(np);
	if (IS_ERR(pdev))
		return dev_err_probe(dev, PTR_ERR(pdev), "adding %s\n", name);

	return devm_add_action_or_reset(dev, rk817_bsp_unregister, pdev);
}

static int rk817_bsp_probe(struct platform_device *pdev)
{
	int ret;

	/* the gauge first: the charger reads the soc it saves */
	ret = rk817_bsp_add(&pdev->dev, "battery", "rk817-bsp-battery");
	if (ret)
		return ret;

	return rk817_bsp_add(&pdev->dev, "charger", "rk817-bsp-charger");
}

static struct platform_driver rk817_bsp_driver = {
	.probe = rk817_bsp_probe,
	.driver = {
		.name = "rk817-charger",
	},
};

static struct platform_driver * const rk817_bsp_drivers[] = {
	&rk817_battery_driver,
	&rk817_charge_driver,
	&rk817_bsp_driver,
};

static int __init rk817_bsp_init(void)
{
	return platform_register_drivers(rk817_bsp_drivers,
					 ARRAY_SIZE(rk817_bsp_drivers));
}
module_init(rk817_bsp_init);

static void __exit rk817_bsp_exit(void)
{
	platform_unregister_drivers(rk817_bsp_drivers,
				    ARRAY_SIZE(rk817_bsp_drivers));
}
module_exit(rk817_bsp_exit);

MODULE_DESCRIPTION("RK817 fuel gauge and charger, Rockchip kernel drivers");
MODULE_LICENSE("GPL");
MODULE_ALIAS("platform:rk817-charger");
