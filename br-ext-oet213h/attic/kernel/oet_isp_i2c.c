/* ISP frame callback runs atomically; native I2C sleeps. Queue one coherent
 * nine-register batch and measure completion against the 40ms frame period.
 * RAM qualification: load/unload with camera stopped under exclusive runner. */
#include <linux/module.h>
#include <linux/i2c.h>
#include <linux/workqueue.h>
#include <linux/spinlock.h>
#include <linux/ktime.h>
#include <linux/rcupdate.h>
#include "isp_ext.h"
#include "mod_ext.h"
#include "oet_isp_i2c_batch.h"

static struct i2c_adapter *adapter;
static isp_export_func *isp;
static DEFINE_SPINLOCK(batch_lock);
static struct oet_sensor_batch incoming;
static u8 queued[9];
static u64 incoming_ns, queued_ns, max_us;
static bool pending, stopping, halted;
static unsigned accepted, completed, errors, rejected, late;

static void fail_batch(int result, bool deadline)
{
    unsigned long flags;
    spin_lock_irqsave(&batch_lock,flags);
    halted=true;
    errors++;
    if(deadline) late++;
    spin_unlock_irqrestore(&batch_lock,flags);
    pr_err("OET_ISP_I2C_FAILED rc=%d deadline=%u\n",result,deadline);
}

static void transfer_batch(struct work_struct *work)
{
    unsigned long flags;
    unsigned i;
    int result;
    u8 data[9];
    u64 started,elapsed;
    (void)work;
    for (;;) {
        spin_lock_irqsave(&batch_lock,flags);
        if (!pending || stopping || halted) {
            spin_unlock_irqrestore(&batch_lock,flags);
            return;
        }
        memcpy(data,queued,sizeof(data));
        started=queued_ns;
        pending=false;
        spin_unlock_irqrestore(&batch_lock,flags);
        i2c_lock_bus(adapter,I2C_LOCK_SEGMENT);
        result=1;
        for(i=0;i<9;++i) {
            u8 bytes[3]={oet_sensor_regs[i]>>8,oet_sensor_regs[i]&255,data[i]};
            struct i2c_msg msg={.addr=0x30,.len=3,.buf=bytes};
            if(ktime_get_ns()-started>=40000000ULL) { result=-ETIME; break; }
            result=__i2c_transfer(adapter,&msg,1);
            if(result!=1) break;
        }
        i2c_unlock_bus(adapter,I2C_LOCK_SEGMENT);
        elapsed=ktime_get_ns()-started;
        do_div(elapsed,1000);
        if(elapsed>max_us) max_us=elapsed;
        if(result!=1 || elapsed>=40000) {
            fail_batch(result==1?-ETIME:result,elapsed>=40000);
            return;
        }
        completed++;
    }
}
static DECLARE_WORK(sensor_work,transfer_batch);

static hi_s32 queue_register(hi_u8 bus,hi_u8 address,hi_u32 reg,
                            hi_u32 reg_bytes,hi_u32 value,hi_u32 data_bytes)
{
    unsigned long flags;
    int result;
    spin_lock_irqsave(&batch_lock,flags);
    if(stopping || halted) { spin_unlock_irqrestore(&batch_lock,flags); return -EIO; }
    if(!incoming.count) incoming_ns=ktime_get_ns();
    result=oet_sensor_push(&incoming,bus,address,reg,reg_bytes,value,data_bytes);
    if(result<0 || (result==1 && pending)) {
        rejected++;
        halted=true;
        spin_unlock_irqrestore(&batch_lock,flags);
        pr_err("OET_ISP_I2C_REJECT bus=%u reg=%04x sequence_or_backlog=1\n",bus,reg);
        return -EINVAL;
    }
    if(result==1) {
        memcpy(queued,incoming.data,sizeof(queued));
        queued_ns=incoming_ns;
        pending=true;
        accepted++;
        schedule_work(&sensor_work);
    }
    spin_unlock_irqrestore(&batch_lock,flags);
    return 0; /* Accepted by queue; only completed counter proves transfer. */
}

static int __init bridge_init(void)
{
    isp_bus_callback callback={.pfn_isp_write_i2c_data=queue_register};
    int result;
    isp=func_entry(isp_export_func,HI_ID_ISP);
    if(!isp || !isp->pfn_isp_register_bus_callback) return -ENODEV;
    adapter=i2c_get_adapter(0);
    if(!adapter) return -ENODEV;
    result=isp->pfn_isp_register_bus_callback(0,ISP_BUS_TYPE_I2C,&callback);
    if(result) { i2c_put_adapter(adapter); return result; }
    pr_info("OET_ISP_I2C_READY bus=0 address=30 lines=161..1280 gain=1 vts=1351 deadline_us=40000\n");
    return 0;
}

static void __exit bridge_exit(void)
{
    isp_bus_callback callback={0};
    unsigned long flags;
    spin_lock_irqsave(&batch_lock,flags);
    stopping=true;
    spin_unlock_irqrestore(&batch_lock,flags);
    isp->pfn_isp_register_bus_callback(0,ISP_BUS_TYPE_I2C,&callback);
    synchronize_rcu();
    cancel_work_sync(&sensor_work);
    i2c_put_adapter(adapter);
    pr_info("OET_ISP_I2C_END accepted=%u completed=%u rejected=%u errors=%u late=%u max_us=%llu\n",
        accepted,completed,rejected,errors,late,(unsigned long long)max_us);
}
module_init(bridge_init);
module_exit(bridge_exit);
MODULE_LICENSE("GPL");
MODULE_DESCRIPTION("OET frame-triggered native I2C exposure qualification bridge");
