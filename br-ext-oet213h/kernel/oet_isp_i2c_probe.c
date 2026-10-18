/* RAM diagnostic only. Registers an ISP callback that NEVER writes the bus.
 * Load/unload with the ISP stopped, under the board runner's exclusive lock. */
#include <linux/module.h>
#include <linux/atomic.h>
#include <linux/interrupt.h>
#include <linux/rcupdate.h>
#include "isp_ext.h"
#include "mod_ext.h"

static atomic_t calls=ATOMIC_INIT(0), atomic_calls=ATOMIC_INIT(0), irq_calls=ATOMIC_INIT(0);
static isp_export_func *isp;

static hi_s32 observe(hi_u8 bus, hi_u8 address, hi_u32 reg,
                     hi_u32 reg_bytes, hi_u32 value, hi_u32 data_bytes)
{
    int number=atomic_inc_return(&calls);
    if (in_atomic()) atomic_inc(&atomic_calls);
    if (irqs_disabled()) atomic_inc(&irq_calls);
    if (number<=9)
        pr_info("OET_ISP_I2C_PROBE n=%d bus=%u address=%02x reg=%04x value=%02x widths=%u,%u atomic=%d irq_off=%d writes=0\n",
                number,bus,address,reg,value,reg_bytes,data_bytes,!!in_atomic(),!!irqs_disabled());
    return -EOPNOTSUPP; /* Do not tell the ISP that an I2C write took place. */
}

static int __init probe_init(void)
{
    isp_bus_callback callback={.pfn_isp_write_i2c_data=observe};
    int result;
    isp=func_entry(isp_export_func,HI_ID_ISP);
    if (!isp || !isp->pfn_isp_register_bus_callback) return -ENODEV;
    result=isp->pfn_isp_register_bus_callback(0,ISP_BUS_TYPE_I2C,&callback);
    if (result) return result;
    pr_info("OET_ISP_I2C_PROBE_READY writes=0\n");
    return 0;
}

static void __exit probe_exit(void)
{
    isp_bus_callback callback={0};
    isp->pfn_isp_register_bus_callback(0,ISP_BUS_TYPE_I2C,&callback);
    synchronize_rcu();
    pr_info("OET_ISP_I2C_PROBE_END calls=%d atomic=%d irq_off=%d writes=0\n",
        atomic_read(&calls),atomic_read(&atomic_calls),atomic_read(&irq_calls));
}
module_init(probe_init);
module_exit(probe_exit);
MODULE_LICENSE("GPL");
MODULE_DESCRIPTION("OET ISP I2C callback context probe; no bus writes");
