// SPDX-License-Identifier: GPL-2.0-only
/*
 * rk817 charger driver
 *
 * Copyright (C) 2018 Rockchip Electronics Co., Ltd.
 * xsf <xsf@rock-chips.com>
 *
 * This program is free software; you can redistribute it and/or modify it
 * under the terms and conditions of the GNU General Public License,
 * version 2, as published by the Free Software Foundation.
 *
 * This program is distributed in the hope it will be useful, but WITHOUT
 * ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or
 * FITNESS FOR A PARTICULAR PURPOSE.  See the GNU General Public License for
 * more details.
 *
 * aArkOS: from the Rockchip kernel (github.com/rockchip-linux/kernel,
 * develop-6.12 at 470f9dccbdc42e7b8a824d0a5c5640a10e9457d2), built on a
 * mainline kernel as part of rk817_bsp (see rk817_bsp_core.c). Changes:
 * - the Type-C extcon and BC1.2 (rk_usbbc) charger detection removed,
 *   mainline has neither: without a dc-det GPIO, the RK817's own VBUS
 *   detection is the (dedicated) charger, see rk817_charge_plug_worker();
 *   anything on the OTG port (the mainline USB PHY's extcon) keeps the
 *   input at 450 mA, see rk817_charge_otg_port_in();
 * - no OTG 5 V control (OTG_EN, OTG_SLP_EN, the otg_switch regulator):
 *   the mainline regulator driver owns them and powers the R36S OTG port
 *   with them; the boost (BOOST_EN) only with aarkos,boost-follows-id,
 *   see rk817_charge_boost_follow_id(), and off in sleep there, see
 *   rk817_charge_suspend();
 * - the power supplies named rk817-charger and rk817-usb ("ac" and "usb");
 * - no i2c client; the driver registered by rk817_bsp_core.c as
 *   "rk817-bsp-charger".
 */

#include <linux/delay.h>
#include <linux/extcon.h>
#include <linux/gpio/consumer.h>
#include <linux/iio/consumer.h>
#include <linux/iio/iio.h>
#include <linux/irq.h>
#include <linux/jiffies.h>
#include <linux/mfd/rk808.h>
#include <linux/module.h>
#include <linux/of.h>
#include <linux/of_device.h>
#include <linux/platform_device.h>
#include <linux/power_supply.h>
#include <linux/regmap.h>
#include <linux/timer.h>
#include <linux/workqueue.h>

static int dbg_enable;
module_param_named(dbg_charger, dbg_enable, int, 0644);

#define DBG(args...) \
	do { \
		if (dbg_enable) { \
			pr_info(args); \
		} \
	} while (0)

#define CHARGE_DRIVER_VERSION		"1.0"

#define DISABLE	0x00
#define ENABLE	0x01
#define OTG_SLP_ENABLE	0x01
#define OTG_SLP_DISABLE	0x00
#define OTG_ENABLE		0x11
#define OTG_DISABLE		0x10
#define RK817_BOOST_ENABLE	0x11
#define RK817_BOOST_DISABLE	0x10
#define OTG_MODE		0x01
#define OTG_MODE_ON		0x01
#define DEFAULT_INPUT_VOLTAGE	4500
#define DEFAULT_INPUT_CURRENT	2000
#define DEFAULT_CHRG_VOLTAGE	4200
#define DEFAULT_CHRG_CURRENT	1400
#define DEFAULT_CHRG_TERM_MODE	1
#define DEFAULT_CHRG_TERM_CUR		150
#define SAMPLE_RES_10MR		10
#define SAMPLE_RES_20MR		20
#define SAMPLE_RES_DIV1		1
#define SAMPLE_RES_DIV2		2

#define INPUT_450MA		450
#define INPUT_1500MA	1500

#define CURRENT_TO_ADC(current, samp_res)	\
	(current * 1000 * samp_res / 172)

enum charge_current {
	CHRG_CUR_1000MA,
	CHRG_CUR_1500MA,
	CHRG_CUR_2000MA,
	CHRG_CUR_2500MA,
	CHRG_CUR_2750MA,
	CHRG_CUR_3000MA,
	CHRG_CUR_3500MA,
	CHRG_CUR_500MA,
};

enum charge_voltage {
	CHRG_VOL_4100MV,
	CHRG_VOL_4150MV,
	CHRG_VOL_4200MV,
	CHRG_VOL_4250MV,
	CHRG_VOL_4300MV,
	CHRG_VOL_4350MV,
	CHRG_VOL_4400MV,
	CHRG_VOL_4450MV,
};

enum input_voltage {
	INPUT_VOL_4000MV,
	INPUT_VOL_4100MV,
	INPUT_VOL_4200MV,
	INPUT_VOL_4300MV,
	INPUT_VOL_4400MV,
	INPUT_VOL_4500MV,
	INPUT_VOL_4600MV,
	INPUT_VOL_4700MV,
};

enum input_current {
	INPUT_CUR_450MA,
	INPUT_CUR_80MA,
	INPUT_CUR_850MA,
	INPUT_CUR_1500MA,
	INPUT_CUR_1750MA,
	INPUT_CUR_2000MA,
	INPUT_CUR_2500MA,
	INPUT_CUR_3000MA,
};

enum charge_clk {
	CHRG_CLK_1M,
	CHRG_CLK_2M,
};

enum charge_term_sel {
	CHRG_TERM_150MA,
	CHRG_TERM_200MA,
	CHRG_TERM_300MA,
	CHRG_TERM_400MA,
};

enum charge_timer_trickle {
	CHRG_TIMER_TRIKL_30MIN,
	CHRG_TIMER_TRIKL_45MIN,
	CHRG_TIMER_TRIKL_60MIN,
	CHRG_TIMER_TRIKL_90MIN,
	CHRG_TIMER_TRIKL_120MIN,
	CHRG_TIMER_TRIKL_150MIN,
	CHRG_TIMER_TRIKL_180MIN,
	CHRG_TIMER_TRIKL_210MIN,
};

enum charge_timer_cccv {
	CHRG_TIMER_CCCV_4H,
	CHRG_TIMER_CCCV_5H,
	CHRG_TIMER_CCCV_6H,
	CHRG_TIMER_CCCV_8H,
	CHRG_TIMER_CCCV_10H,
	CHRG_TIMER_CCCV_12H,
	CHRG_TIMER_CCCV_14H,
	CHRG_TIMER_CCCV_16H,
};

enum charge_status {
	CHRG_OFF,
	DEAD_CHRG,
	TRICKLE_CHRG,
	CC_OR_CV_CHRG,
	CHRG_TERM,
	USB_OVER_VOL,
	BAT_TMP_ERR,
	BAT_TIM_ERR,
};

enum discharge_ilimit {
	DISCHRG_2000MA,
	DISCHRG_2500MA,
	DISCHRG_3000MA,
	DISCHRG_3500MA,
	DISCHRG_4000MA,
};

enum bat_system_comp_time {
	DLY_20US,
	DLY_10US,
	DLY_40US,
	DLY_20US_AGAIN,
};

enum charge_term_mode {
	CHRG_ANALOG,
	CHRG_DIGITAL,
};

enum charger_t {
	USB_TYPE_UNKNOWN_CHARGER,
	USB_TYPE_NONE_CHARGER,
	USB_TYPE_USB_CHARGER,
	USB_TYPE_AC_CHARGER,
	USB_TYPE_CDP_CHARGER,
	DC_TYPE_DC_CHARGER,
	DC_TYPE_NONE_CHARGER,
};

enum charger_state {
	OFFLINE = 0,
	ONLINE
};

enum rk817_charge_fields {
	CHRG_BAT_TAB2,
	BOOST_EN, OTG_EN, OTG_SLP_EN, CHRG_CLK_SEL,
	CHRG_EN, CHRG_VOL_SEL, CHRG_CT_EN, CHRG_CUR_SEL,
	USB_VLIM_EN, USB_VLIM_SEL, USB_ILIM_EN, USB_ILIM_SEL,
	SYS_CAN_SD,  USB_SYS_EN, BAT_OVP_EN, CHRG_TERM_ANA_DIG,
	CHRG_TERM_ANA_SEL,
	CHRG_TERM_DIG,
	BAT_HTS_TS, BAT_LTS_TS,
	CHRG_TIMER_TRIKL_EN, CHRG_TIMER_TRIKL,
	CHRG_TIMER_CCCV_EN, CHRG_TIMER_CCCV,
	BAT_EXS, CHG_STS, BAT_OVP_STS, CHRG_IN_CLAMP,
	USB_EXS, USB_EFF,
	BAT_DIS_ILIM_STS, BAT_SYS_CMP_DLY, BAT_DIS_ILIM_EN,
	BAT_DISCHRG_ILIM,
	PLUG_IN_STS, SOC_REG0, SOC_REG1, SOC_REG2,  RK817B_FLAG,
	F_MAX_FIELDS
};

static const struct reg_field rk817_charge_reg_fields[] = {
	[CHRG_BAT_TAB2] = REG_FIELD(0x62, 7, 7),
	[SOC_REG0] = REG_FIELD(0x9A, 0, 7),
	[SOC_REG1] = REG_FIELD(0x9B, 0, 7),
	[SOC_REG2] = REG_FIELD(0x9C, 0, 7),
	[BOOST_EN] = REG_FIELD(0xB4, 1, 5),
	[OTG_EN] = REG_FIELD(0xB4, 2, 6),
	[OTG_SLP_EN] = REG_FIELD(0xB5, 6, 6),
	[CHRG_EN] = REG_FIELD(0xE4, 7, 7),
	[CHRG_VOL_SEL] = REG_FIELD(0xE4, 4, 6),
	[CHRG_CT_EN] = REG_FIELD(0xE4, 3, 3),
	[CHRG_CUR_SEL] = REG_FIELD(0xE4, 0, 2),

	[USB_VLIM_EN] = REG_FIELD(0xE5, 7, 7),
	[USB_VLIM_SEL] = REG_FIELD(0xE5, 4, 6),
	[USB_ILIM_EN] = REG_FIELD(0xE5, 3, 3),
	[USB_ILIM_SEL] = REG_FIELD(0xE5, 0, 2),

	[SYS_CAN_SD] = REG_FIELD(0xE6, 7, 7),
	[USB_SYS_EN] = REG_FIELD(0xE6, 6, 6),
	[BAT_OVP_EN] = REG_FIELD(0xE6, 3, 3),
	[CHRG_TERM_ANA_DIG] = REG_FIELD(0xE6, 2, 2),
	[CHRG_TERM_ANA_SEL] = REG_FIELD(0xE6, 0, 1),

	[CHRG_TERM_DIG] = REG_FIELD(0xE7, 0, 7),

	[BAT_HTS_TS] = REG_FIELD(0xE8, 0, 7),

	[BAT_LTS_TS] = REG_FIELD(0xE9, 0, 7),

	[CHRG_TIMER_TRIKL_EN] = REG_FIELD(0xEA, 7, 7),
	[CHRG_TIMER_TRIKL] = REG_FIELD(0xEA, 4, 6),
	[CHRG_TIMER_CCCV_EN] = REG_FIELD(0xEA, 3, 3),
	[CHRG_TIMER_CCCV] = REG_FIELD(0xEA, 0, 2),

	[BAT_EXS] = REG_FIELD(0xEB, 7, 7),
	[CHG_STS] = REG_FIELD(0xEB, 4, 6),
	[BAT_OVP_STS] = REG_FIELD(0xEB, 3, 3),
	[CHRG_IN_CLAMP] = REG_FIELD(0xEB, 2, 2),
	[USB_EXS] = REG_FIELD(0xEB, 1, 1),
	[USB_EFF] = REG_FIELD(0xEB, 0, 0),

	[BAT_DIS_ILIM_STS] = REG_FIELD(0xEC, 6, 6),
	[BAT_SYS_CMP_DLY] = REG_FIELD(0xEC, 4, 5),
	[BAT_DIS_ILIM_EN] = REG_FIELD(0xEC, 3, 3),
	[BAT_DISCHRG_ILIM] = REG_FIELD(0xEC, 0, 2),
	[PLUG_IN_STS] = REG_FIELD(0xf0, 6, 6),
	[CHRG_CLK_SEL] = REG_FIELD(0xF3, 6, 6),
	[RK817B_FLAG] = REG_FIELD(0xFF, 0, 0),
};

struct charger_platform_data {
	u32 max_input_current;
	u32 min_input_voltage;

	u32 max_chrg_current;
	u32 max_chrg_voltage;

	u32 chrg_finish_cur;
	u32 chrg_term_mode;

	u32 power_dc2otg;
	u32 dc_det_level;
	struct gpio_desc *dc_det_pin;
	bool support_dc_det;
	int virtual_power;
	int sample_res;
	int otg5v_suspend_enable;
	bool extcon;
	int gate_function_disable;
};

struct rk817_charger {
	struct platform_device *pdev;
	struct device *dev;
	struct rk808 *rk817;
	struct regmap *regmap;
	struct regmap_field *rmap_fields[F_MAX_FIELDS];

	struct power_supply *ac_psy;
	struct power_supply *usb_psy;
	struct extcon_dev *cable_edev;
	struct charger_platform_data *pdata;
	struct workqueue_struct *usb_charger_wq;
	struct workqueue_struct *dc_charger_wq;
	struct delayed_work dc_work;
	struct delayed_work usb_work;
	struct delayed_work host_work;
	struct delayed_work discnt_work;
	struct delayed_work irq_work;
	struct notifier_block bc_nb;
	struct notifier_block cable_cg_nb;
	struct notifier_block cable_host_nb;
	struct notifier_block cable_discnt_nb;
	unsigned int bc_event;
	enum charger_t usb_charger;
	enum charger_t dc_charger;
	struct regulator *otg5v_rdev;
	u8 ac_in;
	u8 usb_in;
	u8 otg_in;
	/* aArkOS: the input kept at 450 mA for the OTG port (plug worker) */
	u8 otg_port_in;
	unsigned long plug_jiffies;
	bool logged_plug;
	int logged_limit;
	/* aArkOS: the boost follows the OTG port's ID pin (boost_follow_id) */
	bool boost_follows_id;
	bool boost_on;
	u8 dc_in;
	u8 prop_status;

	u32 max_input_current;
	u32 min_input_voltage;

	u32 max_chrg_current;
	u32 max_chrg_voltage;

	u32 chrg_finish_cur;
	u32 chrg_term_mode;

	u8 res_div;
	u8 otg_slp_state;
	u8 plugin_trigger;
	u8 plugout_trigger;
	int plugin_irq;
	int plugout_irq;
	bool is_rk817b;
};

static enum power_supply_property rk817_ac_props[] = {
	POWER_SUPPLY_PROP_ONLINE,
	POWER_SUPPLY_PROP_STATUS,
	POWER_SUPPLY_PROP_VOLTAGE_MAX,
	POWER_SUPPLY_PROP_CURRENT_MAX,
};

static enum power_supply_property rk817_usb_props[] = {
	POWER_SUPPLY_PROP_ONLINE,
	POWER_SUPPLY_PROP_STATUS,
	POWER_SUPPLY_PROP_VOLTAGE_MAX,
	POWER_SUPPLY_PROP_CURRENT_MAX,
};

static int rk817_charge_ac_get_property(struct power_supply *psy,
					enum power_supply_property psp,
					union power_supply_propval *val)
{
	struct rk817_charger *charge = power_supply_get_drvdata(psy);
	int ret = 0;

	switch (psp) {
	case POWER_SUPPLY_PROP_ONLINE:
		if (charge->pdata->virtual_power)
			val->intval = 1;
		else
			val->intval = (charge->ac_in | charge->dc_in);

		DBG("ac report online: %d\n", val->intval);
		break;
	case POWER_SUPPLY_PROP_STATUS:
		if (charge->pdata->virtual_power)
			val->intval = POWER_SUPPLY_STATUS_CHARGING;
		else
			val->intval = charge->prop_status;

		DBG("report prop: %d\n", val->intval);
		break;
	case POWER_SUPPLY_PROP_VOLTAGE_MAX:
		val->intval = charge->max_chrg_voltage * 1000;	/* uV */
		break;
	case POWER_SUPPLY_PROP_CURRENT_MAX:
		val->intval = charge->max_chrg_current * 1000;	/* uA */
		break;
	default:
		ret = -EINVAL;
		break;
	}

	return ret;
}

static int rk817_charge_usb_get_property(struct power_supply *psy,
					 enum power_supply_property psp,
					 union power_supply_propval *val)
{
	struct rk817_charger *charge = power_supply_get_drvdata(psy);
	int ret = 0;

	switch (psp) {
	case POWER_SUPPLY_PROP_ONLINE:
		if (charge->pdata->virtual_power)
			val->intval = 1;
		else
			val->intval = charge->usb_in;

		DBG("usb report online: %d\n", val->intval);
		break;
	case POWER_SUPPLY_PROP_STATUS:
		if (charge->pdata->virtual_power)
			val->intval = POWER_SUPPLY_STATUS_CHARGING;
		else
			val->intval = charge->prop_status;

		DBG("report prop: %d\n", val->intval);
		break;
	case POWER_SUPPLY_PROP_VOLTAGE_MAX:
		val->intval = charge->max_chrg_voltage;
		break;
	case POWER_SUPPLY_PROP_CURRENT_MAX:
		val->intval = charge->max_chrg_current;
		break;
	default:
		ret = -EINVAL;
		break;
	}

	return ret;
}

static const struct power_supply_desc rk817_ac_desc = {
	/* aArkOS: named as the mainline driver's ("ac" in the Rockchip kernel) */
	.name		= "rk817-charger",
	.type		= POWER_SUPPLY_TYPE_MAINS,
	.properties	= rk817_ac_props,
	.num_properties	= ARRAY_SIZE(rk817_ac_props),
	.get_property	= rk817_charge_ac_get_property,
};

static const struct power_supply_desc rk817_usb_desc = {
	.name		= "rk817-usb",
	.type		= POWER_SUPPLY_TYPE_USB,
	.properties	= rk817_usb_props,
	.num_properties	= ARRAY_SIZE(rk817_usb_props),
	.get_property	= rk817_charge_usb_get_property,
};

static int rk817_charge_init_power_supply(struct rk817_charger *charge)
{
	struct power_supply_config psy_cfg = { .drv_data = charge, };

	charge->usb_psy = devm_power_supply_register(charge->dev,
						     &rk817_usb_desc,
						     &psy_cfg);
	if (IS_ERR(charge->usb_psy)) {
		dev_err(charge->dev, "register usb power supply fail\n");
		return PTR_ERR(charge->usb_psy);
	}

	charge->ac_psy = devm_power_supply_register(charge->dev, &rk817_ac_desc,
						&psy_cfg);
	if (IS_ERR(charge->ac_psy)) {
		dev_err(charge->dev, "register ac power supply fail\n");
		return PTR_ERR(charge->ac_psy);
	}

	return 0;
}

static int rk817_charge_field_read(struct rk817_charger *charge,
				   enum rk817_charge_fields field_id)
{
	int ret;
	int val;

	ret = regmap_field_read(charge->rmap_fields[field_id], &val);
	if (ret < 0)
		return ret;

	return val;
}

static int rk817_charge_field_write(struct rk817_charger *charge,
				    enum rk817_charge_fields field_id,
				    unsigned int val)
{
	return regmap_field_write(charge->rmap_fields[field_id], val);
}

static int rk817_charge_field_force_write(struct rk817_charger *charge,
					  enum rk817_charge_fields field_id,
					  unsigned int val)
{
	return regmap_field_force_write(charge->rmap_fields[field_id], val);
}

static int rk817_charge_get_charge_state(struct rk817_charger *charge)
{
	return rk817_charge_field_read(charge, CHRG_EN);
}

static void rk817_charge_enable_charge(struct rk817_charger *charge)
{
	rk817_charge_field_write(charge, CHRG_EN, ENABLE);
}

static void rk817_charge_usb_to_sys_enable(struct rk817_charger *charge)
{
	rk817_charge_field_write(charge, USB_SYS_EN, ENABLE);
}

static void rk817_charge_sys_can_sd_disable(struct rk817_charger *charge)
{
	rk817_charge_field_write(charge, SYS_CAN_SD, DISABLE);
}

static int rk817_charge_get_charge_status(struct rk817_charger *charge)
{
	int status;

	status = rk817_charge_field_read(charge, CHG_STS);

	switch (status) {
	case CHRG_OFF:
		DBG("charge off...\n");
		break;
	case DEAD_CHRG:
		DBG("dead charge...\n");
		break;
	case TRICKLE_CHRG:
		DBG("trickle charge...\n");
		break;
	case CC_OR_CV_CHRG:
		DBG("CC or CV charge...\n");
		break;
	case CHRG_TERM:
		DBG("charge TERM...\n");
		break;
	case USB_OVER_VOL:
		DBG("USB over voltage...\n");
		break;
	case BAT_TMP_ERR:
		DBG("battery temperature error...\n");
		break;
	case BAT_TIM_ERR:
		DBG("battery timer error..\n");
		break;
	default:
		break;
	}

	return status;
}

static int rk817_charge_get_plug_in_status(struct rk817_charger *charge)
{
	return rk817_charge_field_read(charge, PLUG_IN_STS);
}

static void rk817_charge_set_charge_clock(struct rk817_charger *charge,
					  enum charge_clk clock)
{
	rk817_charge_field_write(charge, CHRG_CLK_SEL, clock);
}

static int is_battery_exist(struct rk817_charger *charge)
{
	return rk817_charge_field_read(charge, BAT_EXS);
}

static void rk817_charge_set_chrg_voltage(struct rk817_charger *charge,
					  int chrg_vol)
{
	int voltage;

	if (chrg_vol < 4100 || chrg_vol > 4500) {
		dev_err(charge->dev, "the charge voltage is error!\n");
	} else {
		voltage = (chrg_vol - 4100) / 50;
		if (charge->is_rk817b)
			rk817_charge_field_force_write(charge, CHRG_BAT_TAB2, 0);
		rk817_charge_field_force_write(charge,
					       CHRG_VOL_SEL,
					       CHRG_VOL_4100MV + voltage);

	}
}

static void rk817_charge_set_chrg_current(struct rk817_charger *charge,
					  int chrg_current)
{
	if (chrg_current < 500 || chrg_current > 3500)
		dev_err(charge->dev, "the charge current is error!\n");

	if (chrg_current < 1000)
		rk817_charge_field_write(charge, CHRG_CUR_SEL, CHRG_CUR_500MA);
	else if (chrg_current < 1500)
		rk817_charge_field_write(charge, CHRG_CUR_SEL, CHRG_CUR_1000MA);
	else if (chrg_current < 2000)
		rk817_charge_field_write(charge, CHRG_CUR_SEL, CHRG_CUR_1500MA);
	else if (chrg_current < 2500)
		rk817_charge_field_write(charge, CHRG_CUR_SEL, CHRG_CUR_2000MA);
	else if (chrg_current < 3000)
		rk817_charge_field_write(charge, CHRG_CUR_SEL, CHRG_CUR_2500MA);
	else if (chrg_current < 3500)
		rk817_charge_field_write(charge, CHRG_CUR_SEL, CHRG_CUR_3000MA);
	else
		rk817_charge_field_write(charge, CHRG_CUR_SEL, CHRG_CUR_3500MA);
}

static void rk817_charge_vlimit_enable(struct rk817_charger *charge)
{
	rk817_charge_field_write(charge, USB_VLIM_EN, ENABLE);
}

static void rk817_charge_set_input_voltage(struct rk817_charger *charge,
					   int input_voltage)
{
	int voltage;

	if (input_voltage < 4000)
		dev_err(charge->dev, "the input voltage is error.\n");

	voltage = INPUT_VOL_4000MV + (input_voltage - 4000) / 100;

	rk817_charge_field_write(charge, USB_VLIM_SEL, voltage);
	rk817_charge_vlimit_enable(charge);
}

static void rk817_charge_ilimit_enable(struct rk817_charger *charge)
{
	rk817_charge_field_write(charge, USB_ILIM_EN, ENABLE);
}

static void rk817_charge_set_input_current(struct rk817_charger *charge,
					   int input_current)
{
	if (input_current < 80 || input_current > 3000)
		dev_err(charge->dev, "the input current is error.\n");

	if (input_current < 450)
		rk817_charge_field_write(charge, USB_ILIM_SEL,
					 INPUT_CUR_80MA);
	else if (input_current < 850)
		rk817_charge_field_write(charge, USB_ILIM_SEL,
					 INPUT_CUR_450MA);
	else if (input_current < 1500)
		rk817_charge_field_write(charge, USB_ILIM_SEL,
					 INPUT_CUR_850MA);
	else if (input_current < 1750)
		rk817_charge_field_write(charge, USB_ILIM_SEL,
					 INPUT_CUR_1500MA);
	else if (input_current < 2000)
		rk817_charge_field_write(charge, USB_ILIM_SEL,
					 INPUT_CUR_1750MA);
	else if (input_current < 2500)
		rk817_charge_field_write(charge, USB_ILIM_SEL,
					 INPUT_CUR_2000MA);
	else if (input_current < 3000)
		rk817_charge_field_write(charge, USB_ILIM_SEL,
					 INPUT_CUR_2500MA);
	else
		rk817_charge_field_write(charge, USB_ILIM_SEL,
					 INPUT_CUR_3000MA);

	rk817_charge_ilimit_enable(charge);
}

static void rk817_charge_set_chrg_term_mod(struct rk817_charger *charge,
					   int mode)
{
	rk817_charge_field_write(charge, CHRG_TERM_ANA_DIG, mode);
}

static void rk817_charge_set_term_current_analog(struct rk817_charger *charge,
						 int chrg_current)
{
	int value;

	if (chrg_current < 200)
		value = CHRG_TERM_150MA;
	else if (chrg_current < 300)
		value = CHRG_TERM_200MA;
	else if (chrg_current < 400)
		value = CHRG_TERM_300MA;
	else
		value = CHRG_TERM_400MA;

	rk817_charge_field_write(charge,
				 CHRG_TERM_ANA_SEL,
				 value);
}

static void rk817_charge_set_term_current_digital(struct rk817_charger *charge,
						  int chrg_current)
{
	int value;
	u8 current_adc;

	value = CURRENT_TO_ADC(chrg_current, charge->res_div);

	value &= (0xff << 5);
	current_adc = value >> 5;
	rk817_charge_field_write(charge, CHRG_TERM_DIG, current_adc);
}

static void rk817_charge_set_chrg_finish_condition(struct rk817_charger *charge)
{
	if (charge->chrg_term_mode == CHRG_ANALOG)
		rk817_charge_set_term_current_analog(charge,
						     charge->chrg_finish_cur);
	else
		rk817_charge_set_term_current_digital(charge,
						      charge->chrg_finish_cur);

	rk817_charge_set_chrg_term_mod(charge, charge->chrg_term_mode);
}

static int rk817_charge_online(struct rk817_charger *charge)
{
	return (charge->ac_in | charge->usb_in | charge->dc_in);
}

static int rk817_charge_get_dsoc(struct rk817_charger *charge)
{
	int soc_save;

	soc_save = rk817_charge_field_read(charge, SOC_REG0);
	soc_save |= (rk817_charge_field_read(charge, SOC_REG1) << 8);
	soc_save |= (rk817_charge_field_read(charge, SOC_REG2) << 16);

	return soc_save / 1000;
}

static void rk817_charge_set_chrg_param(struct rk817_charger *charge,
					enum charger_t charger)
{
	switch (charger) {
	case USB_TYPE_NONE_CHARGER:
		charge->usb_in = 0;
		charge->ac_in = 0;
		if (charge->dc_in == 0) {
			charge->prop_status = POWER_SUPPLY_STATUS_DISCHARGING;
			rk817_charge_set_input_current(charge, INPUT_450MA);
		}
		power_supply_changed(charge->usb_psy);
		power_supply_changed(charge->ac_psy);
		break;
	case USB_TYPE_USB_CHARGER:
		charge->usb_in = 1;
		charge->ac_in = 0;
		charge->prop_status = POWER_SUPPLY_STATUS_CHARGING;
		if (charge->dc_in == 0)
			rk817_charge_set_input_current(charge, INPUT_450MA);
		power_supply_changed(charge->usb_psy);
		power_supply_changed(charge->ac_psy);
		break;
	case USB_TYPE_AC_CHARGER:
	case USB_TYPE_CDP_CHARGER:
		charge->ac_in = 1;
		charge->usb_in = 0;
		charge->prop_status = POWER_SUPPLY_STATUS_CHARGING;
		if (charger == USB_TYPE_AC_CHARGER)
			rk817_charge_set_input_current(charge,
						       charge->max_input_current);
		else
			rk817_charge_set_input_current(charge,
						       INPUT_1500MA);
		power_supply_changed(charge->usb_psy);
		power_supply_changed(charge->ac_psy);
		break;
	case DC_TYPE_DC_CHARGER:
		charge->dc_in = 1;
		charge->prop_status = POWER_SUPPLY_STATUS_CHARGING;
		rk817_charge_set_input_current(charge,
					       charge->otg_port_in ? INPUT_450MA :
					       charge->max_input_current);
		power_supply_changed(charge->usb_psy);
		power_supply_changed(charge->ac_psy);
		break;
	case DC_TYPE_NONE_CHARGER:
		charge->dc_in = 0;
		if (!rk817_charge_get_plug_in_status(charge)) {
			charge->ac_in = 0;
			charge->usb_in = 0;
			charge->prop_status = POWER_SUPPLY_STATUS_DISCHARGING;
			rk817_charge_set_input_current(charge, INPUT_450MA);
		} else if (charge->usb_in) {
			rk817_charge_set_input_current(charge, INPUT_450MA);
			charge->prop_status = POWER_SUPPLY_STATUS_CHARGING;
		}
		power_supply_changed(charge->usb_psy);
		power_supply_changed(charge->ac_psy);
		break;
	default:
		charge->prop_status = POWER_SUPPLY_STATUS_DISCHARGING;
		rk817_charge_set_input_current(charge, INPUT_450MA);
		break;
	}

	if (rk817_charge_online(charge) && rk817_charge_get_dsoc(charge) == 100)
		charge->prop_status = POWER_SUPPLY_STATUS_FULL;
}

static irqreturn_t rk817_charge_dc_det_isr(int irq, void *charger)
{
	struct rk817_charger *charge = (struct rk817_charger *)charger;

	if (gpiod_get_value(charge->pdata->dc_det_pin))
		irq_set_irq_type(irq, IRQF_TRIGGER_LOW);
	else
		irq_set_irq_type(irq, IRQF_TRIGGER_HIGH);

	queue_delayed_work(charge->dc_charger_wq, &charge->dc_work,
			   msecs_to_jiffies(10));

	return IRQ_HANDLED;
}

static enum charger_t rk817_charge_get_dc_state(struct rk817_charger *charge)
{
	int level;

	level = gpiod_get_value(charge->pdata->dc_det_pin);

	return (level == charge->pdata->dc_det_level) ?
		DC_TYPE_DC_CHARGER : DC_TYPE_NONE_CHARGER;
}

static void rk817_charge_dc_det_worker(struct work_struct *work)
{
	enum charger_t charger;
	struct rk817_charger *charge = container_of(work,
			struct rk817_charger, dc_work.work);

	charger = rk817_charge_get_dc_state(charge);
	if (charger == DC_TYPE_DC_CHARGER) {
		DBG("detect dc charger in..\n");
		rk817_charge_set_chrg_param(charge, DC_TYPE_DC_CHARGER);
	} else {
		DBG("detect dc charger out..\n");
		rk817_charge_set_chrg_param(charge, DC_TYPE_NONE_CHARGER);
	}
}

static int rk817_charge_init_dc(struct rk817_charger *charge)
{
	int ret, level;
	unsigned long irq_flags;
	unsigned int dc_det_irq;

	charge->dc_charger_wq = alloc_ordered_workqueue("%s",
				WQ_MEM_RECLAIM | WQ_FREEZABLE,
				"rk817-dc-wq");
	INIT_DELAYED_WORK(&charge->dc_work, rk817_charge_dc_det_worker);
	charge->dc_charger = DC_TYPE_NONE_CHARGER;

	if (!charge->pdata->support_dc_det)
		return 0;

	level = gpiod_get_value(charge->pdata->dc_det_pin);
	if (level == charge->pdata->dc_det_level)
		charge->dc_charger = DC_TYPE_DC_CHARGER;
	else
		charge->dc_charger = DC_TYPE_NONE_CHARGER;

	if (level)
		irq_flags = IRQF_TRIGGER_LOW;
	else
		irq_flags = IRQF_TRIGGER_HIGH;

	dc_det_irq = gpiod_to_irq(charge->pdata->dc_det_pin);
	ret = devm_request_irq(charge->dev, dc_det_irq, rk817_charge_dc_det_isr,
			       irq_flags, "rk817_dc_det", charge);
	if (ret != 0) {
		dev_err(charge->dev, "rk817_dc_det_irq request failed!\n");
		return ret;
	}

	enable_irq_wake(dc_det_irq);

	if (charge->dc_charger != DC_TYPE_NONE_CHARGER)
		rk817_charge_set_chrg_param(charge, charge->dc_charger);

	return 0;
}

/*
 * aArkOS: mainline has neither the Rockchip Type-C extcon events nor the
 * BC1.2 detection of the Rockchip USB PHY (rk_usbbc). Without a dc-det
 * GPIO, VBUS as the RK817 sees it (PLUG_IN_STS) is the charger: on the
 * R36S it is a charge-only port, so an adapter there is a dedicated one
 * and gets max_input_current, as the factory DC detection gives it.
 */
/*
 * aArkOS: the OTG port. The R36S charges from its own port; anything on the
 * OTG port (a computer, or any other source the mainline USB PHY's BC1.2
 * detection reports on its extcon) keeps the input at 450 mA, a computer's
 * USB 2 port: wherever that port's VBUS reaches the RK817's input, the
 * charger never asks a computer for max_input_current. A charger plugged in
 * starts at 450 mA and gets max_input_current once the OTG port stayed free
 * for OTG_PORT_CHECK_MS: the PHY looks at the port every 2 s and its BC1.2
 * detection takes up to about 0.7 s. Host mode (an OTG adapter, our own
 * 5 V) reports none of these.
 */
#define OTG_PORT_CHECK_MS	5000

static const unsigned int rk817_otg_port_cables[] = {
	EXTCON_CHG_USB_SDP, EXTCON_CHG_USB_CDP, EXTCON_CHG_USB_DCP,
	EXTCON_CHG_USB_SLOW,
};

static bool rk817_charge_otg_port_in(struct rk817_charger *charge)
{
	int i;

	if (!charge->cable_edev)
		return false;
	for (i = 0; i < ARRAY_SIZE(rk817_otg_port_cables); i++)
		if (extcon_get_state(charge->cable_edev,
				     rk817_otg_port_cables[i]) > 0)
			return true;
	return false;
}

static int rk817_charge_otg_port_evt(struct notifier_block *nb,
				     unsigned long event, void *ptr)
{
	struct rk817_charger *charge = container_of(nb, struct rk817_charger,
						    cable_cg_nb);

	mod_delayed_work(charge->usb_charger_wq, &charge->usb_work,
			 msecs_to_jiffies(10));
	return NOTIFY_DONE;
}

/*
 * aArkOS: the boost (BOOST_EN) follows the OTG port's ID pin, on boards
 * with aarkos,boost-follows-id (the R36S clone). There the port's 5 V
 * (vcc_host) is always on and comes from the boost's node (USB_MID), which
 * is also the charger's input: with the boost on, a computer's 5 V meets
 * ours. A computer never charges the console: its 5 V does not reach the
 * charger's USB pin (PLUG_IN stays 0, measured also with OTG_EN set), only
 * the DC port charges. So the boost is on only with an OTG adapter
 * on the port (ID low, the PHY's USB-HOST cable): a USB device gets 5 V,
 * anything else (a computer, a charger, nothing) none from us. The RK817
 * turns the boost off by itself when a charger comes on its own port: it is
 * written again on every pass, as the vendor driver does once the charger
 * is gone. The PHY reports nothing else that tells a computer from no
 * cable: on the clone VBUS stays valid with nothing plugged in.
 */
static void rk817_charge_boost_follow_id(struct rk817_charger *charge)
{
	bool host;

	if (!charge->boost_follows_id || !charge->cable_edev)
		return;
	host = extcon_get_state(charge->cable_edev, EXTCON_USB_HOST) > 0;
	rk817_charge_field_write(charge, BOOST_EN,
				 host ? RK817_BOOST_ENABLE : RK817_BOOST_DISABLE);
	if (host != charge->boost_on)
		dev_info(charge->dev, "OTG port: %s\n", host ?
			 "OTG adapter, boost on (5 V out)" :
			 "no OTG adapter, boost off");
	charge->boost_on = host;
}

static void rk817_charge_plug_worker(struct work_struct *work)
{
	struct rk817_charger *charge = container_of(work,
			struct rk817_charger, usb_work.work);
	bool plug = rk817_charge_get_plug_in_status(charge);
	bool otg = rk817_charge_otg_port_in(charge);
	bool checking = false;
	unsigned long end;
	int limit;

	rk817_charge_boost_follow_id(charge);

	if (plug && !charge->dc_in)
		charge->plug_jiffies = jiffies;
	if (plug && !otg) {
		end = charge->plug_jiffies + msecs_to_jiffies(OTG_PORT_CHECK_MS);
		if (time_before(jiffies, end)) {
			checking = true;
			queue_delayed_work(charge->usb_charger_wq,
					   &charge->usb_work, end - jiffies);
		}
	}
	charge->otg_port_in = otg || checking;

	if (plug)
		rk817_charge_set_chrg_param(charge, DC_TYPE_DC_CHARGER);
	else
		rk817_charge_set_chrg_param(charge, DC_TYPE_NONE_CHARGER);

	limit = plug && !charge->otg_port_in ? charge->max_input_current :
					      INPUT_450MA;
	if (plug != charge->logged_plug || limit != charge->logged_limit)
		dev_info(charge->dev, "charger %s, input limit %d mA%s\n",
			 plug ? "plugged in" : "unplugged", limit,
			 otg ? ", OTG port in use" :
			 checking ? " (OTG port check)" : "");
	charge->logged_plug = plug;
	charge->logged_limit = limit;
}

static int rk817_charge_usb_init(struct rk817_charger *charge)
{
	charge->usb_charger_wq = alloc_ordered_workqueue("%s",
				WQ_MEM_RECLAIM | WQ_FREEZABLE,
				"rk817-usb-wq");
	if (!charge->usb_charger_wq)
		return -ENOMEM;

	INIT_DELAYED_WORK(&charge->usb_work, rk817_charge_plug_worker);
	charge->usb_charger = USB_TYPE_NONE_CHARGER;

	return 0;
}

static void rk817_charge_pre_init(struct rk817_charger *charge)
{
	charge->max_chrg_current = charge->pdata->max_chrg_current;
	charge->max_input_current = charge->pdata->max_input_current;
	charge->max_chrg_voltage = charge->pdata->max_chrg_voltage;
	charge->min_input_voltage = charge->pdata->min_input_voltage;
	charge->chrg_finish_cur = charge->pdata->chrg_finish_cur;
	charge->chrg_term_mode = charge->pdata->chrg_term_mode;
	charge->is_rk817b = rk817_charge_field_read(charge, RK817B_FLAG);

	rk817_charge_set_input_voltage(charge, charge->min_input_voltage);

	rk817_charge_set_chrg_voltage(charge, charge->max_chrg_voltage);
	rk817_charge_set_chrg_current(charge, charge->max_chrg_current);

	rk817_charge_set_chrg_finish_condition(charge);

	if (!charge->pdata->gate_function_disable)
		rk817_charge_sys_can_sd_disable(charge);
	rk817_charge_usb_to_sys_enable(charge);
	rk817_charge_enable_charge(charge);

	rk817_charge_set_charge_clock(charge, CHRG_CLK_2M);
}

static void rk817_chage_debug(struct rk817_charger *charge)
{
	rk817_charge_get_charge_status(charge);
	DBG("charge state: %d\n", rk817_charge_get_charge_state(charge));
	DBG("max_chrg_current: %d\n"
	    "max_input_current: %d\n"
	    "min_input_voltage: %d\n"
	    "max_chrg_voltage: %d\n"
	    "max_chrg_finish_cur: %d\n"
	    "chrg_term_mode: %d\n",
	    charge->max_chrg_current,
	    charge->max_input_current,
	    charge->min_input_voltage,
	    charge->max_chrg_voltage,
	    charge->chrg_finish_cur,
	    charge->chrg_term_mode);
}

#ifdef CONFIG_OF
static int rk817_charge_parse_dt(struct rk817_charger *charge)
{
	struct charger_platform_data *pdata;
	struct device *dev = charge->dev;
	struct device_node *np = charge->dev->of_node;
	int ret;

	pdata = devm_kzalloc(dev, sizeof(*pdata), GFP_KERNEL);
	if (!pdata)
		return -ENOMEM;

	charge->pdata = pdata;
	pdata->max_chrg_current = DEFAULT_CHRG_CURRENT;
	pdata->max_input_current = DEFAULT_INPUT_CURRENT;
	pdata->max_chrg_voltage = DEFAULT_CHRG_VOLTAGE;
	pdata->min_input_voltage = DEFAULT_INPUT_VOLTAGE;
	pdata->chrg_finish_cur = DEFAULT_CHRG_TERM_CUR;
	pdata->chrg_term_mode = DEFAULT_CHRG_TERM_MODE;

	ret = of_property_read_u32(np, "max_chrg_current",
				   &pdata->max_chrg_current);
	if (ret < 0)
		dev_err(dev, "max_chrg_current missing!\n");

	ret = of_property_read_u32(np, "max_input_current",
				   &pdata->max_input_current);
	if (ret < 0)
		dev_err(dev, "max_input_current missing!\n");

	ret = of_property_read_u32(np, "max_chrg_voltage",
				   &pdata->max_chrg_voltage);
	if (ret < 0)
		dev_err(dev, "max_chrg_voltage missing!\n");

	ret = of_property_read_u32(np, "min_input_voltage",
				   &pdata->min_input_voltage);
	if (ret < 0)
		dev_WARN(dev, "min_input_voltage missing!\n");

	ret = of_property_read_u32(np, "chrg_finish_cur",
				   &pdata->chrg_finish_cur);

	if (ret < 0)
		dev_WARN(dev, "chrg_term_mode missing!\n");

	ret = of_property_read_u32(np, "chrg_term_mode",
				   &pdata->chrg_term_mode);
	if (ret < 0)
		dev_WARN(dev, "chrg_term_mode missing!\n");

	ret = of_property_read_u32(np, "virtual_power", &pdata->virtual_power);
	if (ret < 0)
		dev_err(dev, "virtual_power missing!\n");

	ret = of_property_read_u32(np, "power_dc2otg", &pdata->power_dc2otg);
	if (ret < 0)
		dev_err(dev, "power_dc2otg missing!\n");

	ret = of_property_read_u32(np, "sample_res", &pdata->sample_res);
	if (ret < 0) {
		pdata->sample_res = SAMPLE_RES_10MR;
		dev_err(dev, "sample_res missing!\n");
	}

	ret = of_property_read_u32(np, "otg5v_suspend_enable",
				   &pdata->otg5v_suspend_enable);
	if (ret < 0) {
		pdata->otg5v_suspend_enable = 1;
		dev_err(dev, "otg5v_suspend_enable missing!\n");
	}

	ret = of_property_read_u32(np, "gate_function_disable",
				   &pdata->gate_function_disable);
	if (ret < 0)
		dev_err(dev, "gate_function_disable missing!\n");

	if (!is_battery_exist(charge))
		pdata->virtual_power = 1;

	charge->res_div = (charge->pdata->sample_res == SAMPLE_RES_10MR) ?
		       SAMPLE_RES_DIV1 : SAMPLE_RES_DIV2;

	/* aArkOS: see rk817_charge_boost_follow_id(); on (always-on) until then */
	charge->boost_follows_id = of_property_read_bool(np, "aarkos,boost-follows-id");
	charge->boost_on = true;

	pdata->dc_det_pin = devm_gpiod_get_optional(dev, "dc-det", GPIOD_IN);
	if (IS_ERR_OR_NULL(pdata->dc_det_pin)) {
		pdata->support_dc_det = false;
		DBG("not support dc\n");
	} else {
		pdata->support_dc_det = true;
		DBG("support dc\n");
	}

	DBG("input_current:%d\n"
		"input_min_voltage: %d\n"
	    "chrg_current:%d\n"
	    "chrg_voltage:%d\n"
	    "sample_res:%d\n"
	    "extcon:%d\n"
	    "virtual_power:%d\n"
	    "power_dc2otg:%d\n",
	    pdata->max_input_current, pdata->min_input_voltage,
	    pdata->max_chrg_current,  pdata->max_chrg_voltage,
	    pdata->sample_res, pdata->extcon,
	    pdata->virtual_power, pdata->power_dc2otg);

	return 0;
}
#else
static int rk817_charge_parse_dt(struct rk817_charger *charge)
{
	return -ENODEV;
}
#endif

static void rk817_charge_irq_delay_work(struct work_struct *work)
{
	struct rk817_charger *charge = container_of(work,
			struct rk817_charger, irq_work.work);

	if (charge->plugin_trigger) {
		DBG("pmic: plug in\n");
		charge->plugin_trigger = 0;
		/* aArkOS: mod_, over a pending OTG port check (plug worker) */
		if (!charge->pdata->support_dc_det)
			mod_delayed_work(charge->usb_charger_wq, &charge->usb_work,
					 msecs_to_jiffies(10));
	} else if (charge->plugout_trigger) {
		DBG("pmic: plug out\n");
		charge->plugout_trigger = 0;
		rk817_charge_set_chrg_param(charge, USB_TYPE_NONE_CHARGER);
		rk817_charge_set_chrg_param(charge, DC_TYPE_NONE_CHARGER);
		/* aArkOS: a charger on the DC port turned the boost off */
		if (charge->boost_follows_id)
			mod_delayed_work(charge->usb_charger_wq, &charge->usb_work,
					 msecs_to_jiffies(10));
	} else {
		DBG("pmic: unknown irq\n");
	}
}

static irqreturn_t rk817_plug_in_isr(int irq, void *cg)
{
	struct rk817_charger *charge;

	charge = (struct rk817_charger *)cg;
	charge->plugin_trigger = 1;
	queue_delayed_work(charge->usb_charger_wq, &charge->irq_work,
			   msecs_to_jiffies(10));

	return IRQ_HANDLED;
}

static irqreturn_t rk817_plug_out_isr(int irq, void *cg)
{
	struct rk817_charger *charge;

	charge = (struct rk817_charger *)cg;
	charge->plugout_trigger = 1;
	queue_delayed_work(charge->usb_charger_wq, &charge->irq_work,
			   msecs_to_jiffies(10));

	return IRQ_HANDLED;
}

static int rk817_charge_init_irqs(struct rk817_charger *charge)
{
	struct rk808 *rk817 = charge->rk817;
	struct platform_device *pdev = charge->pdev;
	int ret, plug_in_irq, plug_out_irq;

	plug_in_irq = regmap_irq_get_virq(rk817->irq_data, RK817_IRQ_PLUG_IN);
	if (plug_in_irq < 0) {
		dev_err(charge->dev, "plug_in_irq request failed!\n");
		return plug_in_irq;
	}

	plug_out_irq = regmap_irq_get_virq(rk817->irq_data, RK817_IRQ_PLUG_OUT);
	if (plug_out_irq < 0) {
		dev_err(charge->dev, "plug_out_irq request failed!\n");
		return plug_out_irq;
	}

	ret = devm_request_threaded_irq(charge->dev, plug_in_irq, NULL,
					rk817_plug_in_isr,
					IRQF_TRIGGER_RISING | IRQF_ONESHOT,
					"rk817_plug_in", charge);
	if (ret) {
		dev_err(&pdev->dev, "plug_in_irq request failed!\n");
		return ret;
	}

	ret = devm_request_threaded_irq(charge->dev, plug_out_irq, NULL,
					rk817_plug_out_isr,
					IRQF_TRIGGER_RISING | IRQF_ONESHOT,
					"rk817_plug_out", charge);
	if (ret) {
		dev_err(&pdev->dev, "plug_out_irq request failed!\n");
		return ret;
	}

	charge->plugin_irq = plug_in_irq;
	charge->plugout_irq = plug_out_irq;

	INIT_DELAYED_WORK(&charge->irq_work, rk817_charge_irq_delay_work);

	return 0;
}

static const struct of_device_id rk817_charge_of_match[] = {
	{ .compatible = "rk817,charger", },
	{ },
};

static int rk817_charge_probe(struct platform_device *pdev)
{
	struct rk808 *rk817 = dev_get_drvdata(pdev->dev.parent);
	const struct of_device_id *of_id =
			of_match_device(rk817_charge_of_match, &pdev->dev);
	struct rk817_charger *charge;
	int i;
	int ret;

	if (!of_id) {
		dev_err(&pdev->dev, "Failed to find matching dt id\n");
		return -ENODEV;
	}

	charge = devm_kzalloc(&pdev->dev, sizeof(*charge), GFP_KERNEL);
	if (!charge)
		return -EINVAL;

	charge->rk817 = rk817;
	charge->pdev = pdev;
	charge->dev = &pdev->dev;
	platform_set_drvdata(pdev, charge);

	charge->regmap = rk817->regmap;
	if (IS_ERR(charge->regmap)) {
		dev_err(charge->dev, "Failed to initialize regmap\n");
		return -EINVAL;
	}

	for (i = 0; i < ARRAY_SIZE(rk817_charge_reg_fields); i++) {
		const struct reg_field *reg_fields = rk817_charge_reg_fields;

		charge->rmap_fields[i] =
			devm_regmap_field_alloc(charge->dev,
						charge->regmap,
						reg_fields[i]);
		if (IS_ERR(charge->rmap_fields[i])) {
			dev_err(charge->dev, "cannot allocate regmap field\n");
			return PTR_ERR(charge->rmap_fields[i]);
		}
	}

	ret = rk817_charge_parse_dt(charge);
	if (ret < 0) {
		dev_err(charge->dev, "charge parse dt failed!\n");
		return ret;
	}

	/* aArkOS: the OTG port's USB PHY, see rk817_charge_otg_port_in() */
	if (of_property_present(charge->dev->of_node, "extcon")) {
		charge->cable_edev = extcon_get_edev_by_phandle(charge->dev, 0);
		if (IS_ERR(charge->cable_edev))
			return dev_err_probe(charge->dev,
					     PTR_ERR(charge->cable_edev),
					     "OTG port extcon\n");
	}

	rk817_charge_pre_init(charge);

	ret = rk817_charge_init_power_supply(charge);
	if (ret) {
		dev_err(charge->dev, "init power supply fail!\n");
		return ret;
	}

	ret = rk817_charge_init_dc(charge);
	if (ret) {
		dev_err(charge->dev, "init dc failed!\n");
		return ret;
	}

	ret = rk817_charge_usb_init(charge);
	if (ret) {
		dev_err(charge->dev, "init usb failed!\n");
		return ret;
	}

	ret = rk817_charge_init_irqs(charge);
	if (ret) {
		dev_err(charge->dev, "init irqs failed!\n");
		goto irq_fail;
	}

	if (charge->cable_edev) {
		charge->cable_cg_nb.notifier_call = rk817_charge_otg_port_evt;
		ret = extcon_register_notifier_all(charge->cable_edev,
						   &charge->cable_cg_nb);
		if (ret) {
			dev_err(charge->dev, "OTG port extcon notifier failed\n");
			goto irq_fail;
		}
	}

	/*
	 * aArkOS: the charger already plugged in at boot, before the probe
	 * returns: the firmware's charge screen powers off when it reads the
	 * charger offline
	 */
	if (!charge->pdata->support_dc_det)
		rk817_charge_plug_worker(&charge->usb_work.work);

	rk817_chage_debug(charge);
	DBG("driver version: %s\n", CHARGE_DRIVER_VERSION);

	return 0;
irq_fail:
	cancel_delayed_work_sync(&charge->usb_work);
	cancel_delayed_work_sync(&charge->dc_work);
	destroy_workqueue(charge->usb_charger_wq);
	destroy_workqueue(charge->dc_charger_wq);

	return ret;
}

static void rk817_charger_shutdown(struct platform_device *dev)
{
	struct rk817_charger *charge =  platform_get_drvdata(dev);

	disable_irq(charge->plugin_irq);
	disable_irq(charge->plugout_irq);
	if (charge->cable_edev)
		extcon_unregister_notifier_all(charge->cable_edev,
					       &charge->cable_cg_nb);

	cancel_delayed_work_sync(&charge->usb_work);
	cancel_delayed_work_sync(&charge->dc_work);
	cancel_delayed_work_sync(&charge->irq_work);
	flush_workqueue(charge->usb_charger_wq);
	flush_workqueue(charge->dc_charger_wq);

	DBG("shutdown: ac=%d usb=%d dc=%d\n",
	    charge->ac_in, charge->usb_in, charge->dc_in);
}

/*
 * aArkOS: with aarkos,boost-follows-id (the clone) the OTG port's 5 V comes
 * from the boost: off while the console sleeps, a USB device there (a Wi-Fi
 * dongle, a gamepad) draws nothing from the battery. The plug worker is on a
 * freezable workqueue, so it does not turn it on again before resume; at
 * resume the boost follows the ID pin again and the USB host enumerates the
 * device anew.
 */
static int rk817_charge_suspend(struct device *dev)
{
	struct rk817_charger *charge = dev_get_drvdata(dev);

	if (charge->boost_follows_id && charge->boost_on)
		rk817_charge_field_write(charge, BOOST_EN, RK817_BOOST_DISABLE);
	return 0;
}

static int rk817_charge_resume(struct device *dev)
{
	struct rk817_charger *charge = dev_get_drvdata(dev);

	rk817_charge_boost_follow_id(charge);
	return 0;
}

static DEFINE_SIMPLE_DEV_PM_OPS(rk817_charge_pm_ops, rk817_charge_suspend,
				rk817_charge_resume);

struct platform_driver rk817_charge_driver = {
	.probe = rk817_charge_probe,
	.shutdown = rk817_charger_shutdown,
	.driver = {
		.name = "rk817-bsp-charger",
		.of_match_table = of_match_ptr(rk817_charge_of_match),
		.pm = pm_sleep_ptr(&rk817_charge_pm_ops),
	},
};

