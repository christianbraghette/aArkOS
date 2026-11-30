// SPDX-License-Identifier: GPL-2.0-only
// SPDX-FileCopyrightText: 2026 Christian Braghette <christianbraghette@gmail.com>
/*
 * aArkOS: the R36S controls as one gamepad, "R36S Gamepad": the buttons
 * (GPIOs), the analog sticks (IIO channels, behind the io-channel-mux of the
 * device tree) and the rumble motor (PWM).
 *
 * Mainline has a driver for each part (gpio-keys, adc-joystick, pwm-vibra),
 * but each one is its own input device: SDL does not take gpio-keys for a
 * joystick (buttons, no axes) and RetroArch sees the sticks as a second
 * controller. The vendor drivers (Hardkernel odroidgo3-joypad, ROCKNIX
 * rocknix-singleadc-joypad) are one device, but poll the buttons, drive
 * the stick mux themselves and take the stick centre from whatever the
 * sticks read when the device is opened. This one does what the three
 * mainline drivers do, in one device:
 *   - buttons: an interrupt on both edges, then the level read again after
 *     the debounce time, as gpio-keys does (no polling)
 *   - sticks: read every poll-interval ms while the device is open, ranges
 *     from the device tree (abs-range, inverted when min > max), as
 *     adc-joystick does
 *   - rumble: FF_RUMBLE on the PWM, as pwm-vibra does (optional: not every
 *     board has a motor)
 *
 * Device tree:
 *
 *	odroidgo3-joypad {
 *		compatible = "aarkos,r36s-joypad";
 *		io-channels = <&amux_adc 0>, ...;	one per axis@N
 *		poll-interval = <10>;			ms, the sticks
 *		debounce-interval = <5>;		ms, the buttons (default 5)
 *		pwms = <&pwm0 0 1000000 0>;		optional, the motor
 *		pwm-names = "rumble";
 *		#address-cells = <1>;
 *		#size-cells = <0>;
 *
 *		axis@0 {				as adc-joystick
 *			reg = <0>;			index in io-channels
 *			linux,code = <ABS_X>;
 *			abs-range = <768 256>;
 *			abs-fuzz = <32>;
 *			abs-flat = <32>;
 *		};
 *		button-a {				as gpio-keys
 *			gpios = <&gpio3 RK_PC0 GPIO_ACTIVE_LOW>;
 *			linux,code = <BTN_EAST>;
 *		};
 *	};
 *
 * The name and ids are those of the uinput gamepad that r36s-gamepad made
 * before this driver, so the SDL mapping and the RetroArch autoconfig
 * (rootfs/archr/gamecontrollerdb.txt, rootfs/R36S-Gamepad.cfg) match it.
 */
#include <linux/gpio/consumer.h>
#include <linux/iio/consumer.h>
#include <linux/input.h>
#include <linux/interrupt.h>
#include <linux/module.h>
#include <linux/platform_device.h>
#include <linux/property.h>
#include <linux/pwm.h>
#include <linux/workqueue.h>

#define R36S_JOYPAD_NAME	"R36S Gamepad"
#define R36S_JOYPAD_VENDOR	0x5233		/* "R3" */
#define R36S_JOYPAD_PRODUCT	0x3653		/* "6S" */
#define R36S_JOYPAD_VERSION	1

/*
 * The firmware (built in, r36s_joypad.sticks=0 on its command line) only
 * needs the buttons: no stick reads every poll-interval while its menus and
 * the charge screen wait for a key
 */
static bool sticks = true;
module_param(sticks, bool, 0444);
MODULE_PARM_DESC(sticks, "Report the analog sticks (default: yes)");

struct r36s_button {
	struct r36s_joypad *joy;
	struct gpio_desc *gpio;
	struct delayed_work work;
	unsigned int code;
	int irq;
};

struct r36s_axis {
	unsigned int code;
	bool inverted;
};

struct r36s_joypad {
	struct device *dev;
	struct input_dev *input;
	unsigned int debounce_ms;

	struct r36s_button *buttons;
	unsigned int num_buttons;

	struct iio_channel *chans;
	struct r36s_axis *axes;
	unsigned int num_axes;

	struct pwm_device *pwm;
	struct work_struct rumble_work;
	u16 level;
};

/* ------------------------------------------------------------------------ */
/* Buttons                                                                  */

static void r36s_button_report(struct r36s_button *b)
{
	int val = gpiod_get_value_cansleep(b->gpio);

	if (val < 0) {
		dev_err(b->joy->dev, "button %u: read error %d\n", b->code, val);
		return;
	}
	input_report_key(b->joy->input, b->code, val);
	input_sync(b->joy->input);
}

static void r36s_button_work(struct work_struct *work)
{
	struct r36s_button *b = container_of(work, struct r36s_button, work.work);

	r36s_button_report(b);
}

static irqreturn_t r36s_button_irq(int irq, void *data)
{
	struct r36s_button *b = data;

	/* the level is read once it is stable, in the work */
	mod_delayed_work(system_dfl_wq, &b->work,
			 msecs_to_jiffies(b->joy->debounce_ms));
	return IRQ_HANDLED;
}

static void r36s_buttons_report_all(struct r36s_joypad *joy)
{
	unsigned int i;

	for (i = 0; i < joy->num_buttons; i++)
		r36s_button_report(&joy->buttons[i]);
}

static void r36s_buttons_cancel(void *data)
{
	struct r36s_joypad *joy = data;
	unsigned int i;

	for (i = 0; i < joy->num_buttons; i++)
		cancel_delayed_work_sync(&joy->buttons[i].work);
}

static int r36s_button_setup(struct r36s_joypad *joy, struct r36s_button *b,
			     struct fwnode_handle *child)
{
	struct device *dev = joy->dev;
	int error;

	b->joy = joy;
	error = fwnode_property_read_u32(child, "linux,code", &b->code);
	if (error)
		return dev_err_probe(dev, error, "%pfwP: linux,code missing\n",
				     child);

	b->gpio = devm_fwnode_gpiod_get(dev, child, NULL, GPIOD_IN, NULL);
	if (IS_ERR(b->gpio))
		return dev_err_probe(dev, PTR_ERR(b->gpio), "%pfwP: no GPIO\n",
				     child);

	b->irq = gpiod_to_irq(b->gpio);
	if (b->irq < 0)
		return dev_err_probe(dev, b->irq, "%pfwP: no interrupt\n", child);

	INIT_DELAYED_WORK(&b->work, r36s_button_work);
	input_set_capability(joy->input, EV_KEY, b->code);
	return 0;
}

/* ------------------------------------------------------------------------ */
/* Sticks                                                                   */

static void r36s_joypad_poll(struct input_dev *input)
{
	struct r36s_joypad *joy = input_get_drvdata(input);
	unsigned int i;
	int val, ret;

	for (i = 0; i < joy->num_axes; i++) {
		ret = iio_read_channel_raw(&joy->chans[i], &val);
		if (ret < 0)
			return;
		if (joy->axes[i].inverted)
			val = input_abs_get_min(input, joy->axes[i].code) +
			      input_abs_get_max(input, joy->axes[i].code) - val;
		input_report_abs(input, joy->axes[i].code, val);
	}
	input_sync(input);
}

static int r36s_axis_setup(struct r36s_joypad *joy, struct fwnode_handle *child)
{
	struct device *dev = joy->dev;
	struct r36s_axis *axis;
	s32 range[2];
	u32 fuzz = 0, flat = 0;
	u32 reg;
	int error;

	error = fwnode_property_read_u32(child, "reg", &reg);
	if (error || reg >= joy->num_axes)
		return dev_err_probe(dev, -EINVAL,
				     "%pfwP: reg missing or past io-channels\n",
				     child);
	axis = &joy->axes[reg];

	error = fwnode_property_read_u32(child, "linux,code", &axis->code);
	if (error)
		return dev_err_probe(dev, error, "%pfwP: linux,code missing\n",
				     child);
	error = fwnode_property_read_u32_array(child, "abs-range", (u32 *)range, 2);
	if (error)
		return dev_err_probe(dev, error, "%pfwP: abs-range missing\n",
				     child);
	if (range[0] > range[1]) {
		axis->inverted = true;
		swap(range[0], range[1]);
	}
	fwnode_property_read_u32(child, "abs-fuzz", &fuzz);
	fwnode_property_read_u32(child, "abs-flat", &flat);
	input_set_abs_params(joy->input, axis->code, range[0], range[1],
			     fuzz, flat);
	return 0;
}

/* ------------------------------------------------------------------------ */
/* Rumble                                                                   */

static void r36s_rumble_apply(struct r36s_joypad *joy, u16 level)
{
	struct pwm_state state;
	int error;

	pwm_get_state(joy->pwm, &state);
	pwm_set_relative_duty_cycle(&state, level, 0xffff);
	state.enabled = level != 0;
	error = pwm_apply_might_sleep(joy->pwm, &state);
	if (error)
		dev_err(joy->dev, "rumble: PWM error %d\n", error);
}

static void r36s_rumble_work(struct work_struct *work)
{
	struct r36s_joypad *joy = container_of(work, struct r36s_joypad,
					       rumble_work);

	r36s_rumble_apply(joy, READ_ONCE(joy->level));
}

static int r36s_rumble_play(struct input_dev *input, void *data,
			    struct ff_effect *effect)
{
	struct r36s_joypad *joy = input_get_drvdata(input);
	u16 level = effect->u.rumble.strong_magnitude;

	/* one motor: the strong one, else the weak one */
	if (!level)
		level = effect->u.rumble.weak_magnitude;
	WRITE_ONCE(joy->level, level);
	schedule_work(&joy->rumble_work);
	return 0;
}

static void r36s_rumble_stop(struct r36s_joypad *joy)
{
	cancel_work_sync(&joy->rumble_work);
	r36s_rumble_apply(joy, 0);
}

static void r36s_rumble_off(void *data)
{
	r36s_rumble_stop(data);
}

static int r36s_rumble_setup(struct r36s_joypad *joy)
{
	struct device *dev = joy->dev;
	struct pwm_state state;
	int error;

	if (!IS_ENABLED(CONFIG_INPUT_FF_MEMLESS) ||
	    !device_property_present(dev, "pwms"))
		return 0;

	joy->pwm = devm_pwm_get(dev, "rumble");
	if (IS_ERR(joy->pwm))
		return dev_err_probe(dev, PTR_ERR(joy->pwm), "no rumble PWM\n");

	/* off until a game plays an effect */
	pwm_init_state(joy->pwm, &state);
	state.enabled = false;
	error = pwm_apply_might_sleep(joy->pwm, &state);
	if (error)
		return dev_err_probe(dev, error, "rumble PWM off\n");

	INIT_WORK(&joy->rumble_work, r36s_rumble_work);
	error = devm_add_action_or_reset(dev, r36s_rumble_off, joy);
	if (error)
		return error;

	input_set_capability(joy->input, EV_FF, FF_RUMBLE);
	return input_ff_create_memless(joy->input, NULL, r36s_rumble_play);
}

/* ------------------------------------------------------------------------ */

static int r36s_joypad_open(struct input_dev *input)
{
	struct r36s_joypad *joy = input_get_drvdata(input);

	/* buttons held since before the open: their state, not only edges */
	r36s_buttons_report_all(joy);
	return 0;
}

static void r36s_joypad_close(struct input_dev *input)
{
	struct r36s_joypad *joy = input_get_drvdata(input);

	if (joy->pwm)
		r36s_rumble_stop(joy);
}

static int r36s_joypad_probe(struct platform_device *pdev)
{
	struct device *dev = &pdev->dev;
	struct r36s_joypad *joy;
	struct input_dev *input;
	unsigned int nb = 0, na = 0, poll_ms = 0, i;
	int error;

	joy = devm_kzalloc(dev, sizeof(*joy), GFP_KERNEL);
	if (!joy)
		return -ENOMEM;
	joy->dev = dev;
	joy->debounce_ms = 5;
	device_property_read_u32(dev, "debounce-interval", &joy->debounce_ms);

	input = devm_input_allocate_device(dev);
	if (!input)
		return -ENOMEM;
	joy->input = input;
	input->name = R36S_JOYPAD_NAME;
	input->phys = "r36s-joypad/input0";
	input->id.bustype = BUS_HOST;
	input->id.vendor = R36S_JOYPAD_VENDOR;
	input->id.product = R36S_JOYPAD_PRODUCT;
	input->id.version = R36S_JOYPAD_VERSION;
	input->open = r36s_joypad_open;
	input->close = r36s_joypad_close;
	input_set_drvdata(input, joy);

	/* children with "gpios" are buttons, the others axes */
	device_for_each_child_node_scoped(dev, child) {
		if (fwnode_property_present(child, "gpios"))
			joy->num_buttons++;
	}
	joy->buttons = devm_kcalloc(dev, joy->num_buttons,
				    sizeof(*joy->buttons), GFP_KERNEL);
	if (joy->num_buttons && !joy->buttons)
		return -ENOMEM;

	if (sticks && device_property_present(dev, "io-channels")) {
		joy->chans = devm_iio_channel_get_all(dev);
		if (IS_ERR(joy->chans))
			return dev_err_probe(dev, PTR_ERR(joy->chans),
					     "no IIO channels\n");
		while (joy->chans[joy->num_axes].indio_dev)
			joy->num_axes++;
		joy->axes = devm_kcalloc(dev, joy->num_axes,
					 sizeof(*joy->axes), GFP_KERNEL);
		if (!joy->axes)
			return -ENOMEM;
	}

	device_for_each_child_node_scoped(dev, child) {
		if (fwnode_property_present(child, "gpios")) {
			error = r36s_button_setup(joy, &joy->buttons[nb++], child);
		} else if (joy->chans) {
			error = r36s_axis_setup(joy, child);
			na++;
		} else {
			continue;
		}
		if (error)
			return error;
	}
	if (joy->chans && na != joy->num_axes)
		return dev_err_probe(dev, -EINVAL, "%u axes for %u io-channels\n",
				     na, joy->num_axes);

	if (joy->num_axes) {
		error = device_property_read_u32(dev, "poll-interval", &poll_ms);
		if (error || !poll_ms)
			return dev_err_probe(dev, -EINVAL, "poll-interval missing\n");
		error = input_setup_polling(input, r36s_joypad_poll);
		if (error)
			return error;
		input_set_poll_interval(input, poll_ms);
	}

	error = r36s_rumble_setup(joy);
	if (error)
		return error;

	error = input_register_device(input);
	if (error)
		return error;

	/*
	 * devm undoes in reverse order: the interrupts go first, then the
	 * button works, then the input device they report to
	 */
	error = devm_add_action_or_reset(dev, r36s_buttons_cancel, joy);
	if (error)
		return error;

	for (i = 0; i < joy->num_buttons; i++) {
		struct r36s_button *b = &joy->buttons[i];

		error = devm_request_any_context_irq(dev, b->irq, r36s_button_irq,
						     IRQF_TRIGGER_RISING |
						     IRQF_TRIGGER_FALLING,
						     "r36s-joypad", b);
		if (error < 0)
			return dev_err_probe(dev, error, "button %u: IRQ %d\n",
					     b->code, b->irq);
	}

	platform_set_drvdata(pdev, joy);
	dev_info(dev, "%u buttons, %u axes%s\n", joy->num_buttons,
		 joy->num_axes, joy->pwm ? ", rumble" : "");
	return 0;
}

static int r36s_joypad_suspend(struct device *dev)
{
	struct r36s_joypad *joy = dev_get_drvdata(dev);

	r36s_buttons_cancel(joy);
	if (joy->pwm) {
		cancel_work_sync(&joy->rumble_work);
		r36s_rumble_apply(joy, 0);
	}
	return 0;
}

static int r36s_joypad_resume(struct device *dev)
{
	struct r36s_joypad *joy = dev_get_drvdata(dev);

	/* buttons pressed or released while asleep */
	r36s_buttons_report_all(joy);
	if (joy->pwm && READ_ONCE(joy->level))
		schedule_work(&joy->rumble_work);
	return 0;
}

static DEFINE_SIMPLE_DEV_PM_OPS(r36s_joypad_pm_ops, r36s_joypad_suspend,
				r36s_joypad_resume);

static const struct of_device_id r36s_joypad_of_match[] = {
	{ .compatible = "aarkos,r36s-joypad" },
	{ }
};
MODULE_DEVICE_TABLE(of, r36s_joypad_of_match);

static struct platform_driver r36s_joypad_driver = {
	.probe = r36s_joypad_probe,
	.driver = {
		.name = "r36s-joypad",
		.of_match_table = r36s_joypad_of_match,
		.pm = pm_sleep_ptr(&r36s_joypad_pm_ops),
	},
};
module_platform_driver(r36s_joypad_driver);

MODULE_DESCRIPTION("R36S buttons, analog sticks and rumble as one gamepad");
MODULE_LICENSE("GPL");
MODULE_IMPORT_NS("IIO_CONSUMER");
