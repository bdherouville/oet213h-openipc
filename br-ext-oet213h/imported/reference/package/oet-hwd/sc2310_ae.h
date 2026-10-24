#ifndef OET_SC2310_AE_H
#define OET_SC2310_AE_H
#include <stdatomic.h>
/* TIB-022 / Camera and Media Pipeline §10.3–10.4. First SDK transport
 * candidate: fixed 25fps/VTS1351, analog gain 1..2x, digital gain unity.
 * ponytail: 161-line floor avoids changing the qualified 3314=04 branch;
 * qualify short-exposure/gain callbacks before widening this trial envelope. */
static atomic_uint sc2310_ae_lines = 300;
/* Canonical low-DCG mapping: analysis/runs/20260914-s91-sensor-gain-preparation.md. */
static atomic_uint sc2310_ae_again64 = 64;
/* Portrait metering: the central third dominates, with a nonzero edge weight.
 * Calibration knob: keep within the SDK's four-bit weighting range. */
#ifndef OET_AE_CENTER_WEIGHT
#define OET_AE_CENTER_WEIGHT 15
#endif
#if OET_AE_CENTER_WEIGHT < 1 || OET_AE_CENTER_WEIGHT > 15
#error OET_AE_CENTER_WEIGHT_must_be_1_to_15
#endif
static void sc2310_ae_center_weights(ISP_AE_STATISTICS_CFG_S *stats)
{
    for (unsigned y=0;y<AE_ZONE_ROW;++y)
        for (unsigned x=0;x<AE_ZONE_COLUMN;++x)
            stats->au8Weight[y][x]=(y>=AE_ZONE_ROW/3 && y<AE_ZONE_ROW-AE_ZONE_ROW/3 &&
                x>=AE_ZONE_COLUMN/3 && x<AE_ZONE_COLUMN-AE_ZONE_COLUMN/3) ? OET_AE_CENTER_WEIGHT : 1;
}
/* Move the same 5x7 region without losing its total weight at image edges. */
static int sc2310_ae_point_weights(ISP_AE_STATISTICS_CFG_S *stats,int px,int py)
{
    if(px<0 || px>999 || py<0 || py>999)return 0;
    const int height=AE_ZONE_ROW-2*(AE_ZONE_ROW/3), width=AE_ZONE_COLUMN-2*(AE_ZONE_COLUMN/3);
    int top=py*AE_ZONE_ROW/1000-height/2, left=px*AE_ZONE_COLUMN/1000-width/2;
    if(top<0)top=0;
    if(left<0)left=0;
    if(top>AE_ZONE_ROW-height)top=AE_ZONE_ROW-height;
    if(left>AE_ZONE_COLUMN-width)left=AE_ZONE_COLUMN-width;
    for(int y=0;y<AE_ZONE_ROW;y++)for(int x=0;x<AE_ZONE_COLUMN;x++)
        stats->au8Weight[y][x]=(y>=top && y<top+height && x>=left && x<left+width)?OET_AE_CENTER_WEIGHT:1;
    return 1;
}
static HI_S32 sc2310_ae_default(VI_PIPE pipe, AE_SENSOR_DEFAULT_S *d)
{
    if (pipe != 0 || !d) return HI_FAILURE;
    *d = (AE_SENSOR_DEFAULT_S){
        .au8HistThresh={0x0c,0x18,0x60,0x80}, .u8AeCompensation=0x20,
        .u32LinesPer500ms=1351*25/2, .u32FlickerFreq=12800, .f32Fps=25.0f,
        /* This OpenIPC SDK field is ns, unlike the vendor's microsecond ABI. */
        .u32HmaxTimes=1000000000u/(25*1351), .u32InitExposure=52000,
        .u32FullLinesStd=1351, .u32FullLinesMax=1351, .u32FullLines=1351,
        .u32MaxIntTime=1351-71, .u32MinIntTime=161,
        .u32MaxIntTimeTarget=1351-71, .u32MinIntTimeTarget=161,
        .stIntTimeAccu={.enAccuType=AE_ACCURACY_LINEAR,.f32Accuracy=1.0f},
        .u32MaxAgain=2048,.u32MinAgain=1024,.u32MaxAgainTarget=2048,.u32MinAgainTarget=1024,
        .stAgainAccu={.enAccuType=AE_ACCURACY_TABLE,.f32Accuracy=1.0f},
        .u32MaxDgain=1024,.u32MinDgain=1024,.u32MaxDgainTarget=1024,.u32MinDgainTarget=1024,
        .stDgainAccu={.enAccuType=AE_ACCURACY_TABLE,.f32Accuracy=1.0f},
        .u32MaxISPDgainTarget=4096,.u32MinISPDgainTarget=256,.u32ISPDgainShift=8,
        .au32Ratio={1024,64,64},.u8AERunInterval=1
    };
    return HI_SUCCESS;
}
static HI_VOID sc2310_ae_fps(VI_PIPE pipe, HI_FLOAT fps, AE_SENSOR_DEFAULT_S *d)
{
    (void)fps; /* Fixed transport qualification, no VTS changes. */
    sc2310_ae_default(pipe, d);
}
static HI_VOID sc2310_ae_slow(VI_PIPE pipe, HI_U32 lines, AE_SENSOR_DEFAULT_S *d)
{
    (void)lines;
    sc2310_ae_default(pipe, d);
}
static HI_VOID sc2310_ae_exposure(VI_PIPE pipe, HI_U32 lines)
{
    if (pipe != 0) return;
    sc2310_ae_lines = lines < 161 ? 161 : lines > 1280 ? 1280 : lines;
}
static HI_VOID sc2310_ae_gain_table(VI_PIPE pipe, HI_U32 *linear, HI_U32 *index)
{
    (void)pipe;
    *linear=1024; *index=0;
}
static HI_VOID sc2310_ae_gains(VI_PIPE pipe, HI_U32 again, HI_U32 dgain)
{
    (void)dgain; /* Digital range remains fixed unity. */
    if (pipe != 0) return;
    sc2310_ae_again64 = again < 64 ? 64 : again > 128 ? 128 : again;
}
static HI_VOID sc2310_ae_again_table(VI_PIPE pipe, HI_U32 *linear, HI_U32 *index)
{
    if (pipe != 0 || !linear || !index) return;
    unsigned gain = *linear < 1024 ? 1024 : *linear > 2048 ? 2048 : *linear;
    *index = gain / 16;
    *linear = *index * 16;
}
static HI_S32 sc2310_ae_registers(VI_PIPE pipe, ISP_SNS_REGS_INFO_S *r)
{
    if (pipe != 0 || !r) return HI_FAILURE;
    const unsigned exposure=sc2310_ae_lines*2;
    const unsigned again=sc2310_ae_again64;
    static const unsigned addresses[9]={0x3e00,0x3e01,0x3e02,0x3e06,0x3e07,0x3e08,0x3e09,0x320e,0x320f};
    const unsigned values[9]={exposure>>12,(exposure>>4)&255,(exposure&15)<<4,0,0x80,
        again==128?7:3,again==128?64:again,5,0x47};
    *r=(ISP_SNS_REGS_INFO_S){.enSnsType=ISP_SNS_I2C_TYPE,.u32RegNum=9,
        .u8Cfg2ValidDelayMax=2,.unComBus.s8I2cDev=0,.bConfig=HI_TRUE};
    for (unsigned i=0;i<9;++i)
        r->astI2cData[i]=(ISP_I2C_DATA_S){.bUpdate=HI_TRUE,.u8DelayFrmNum=0,
            .u8DevAddr=0x60,.u32RegAddr=addresses[i],.u32AddrByteNum=2,
            .u32Data=values[i],.u32DataByteNum=1};
    return HI_SUCCESS;
}
#ifdef OET_SC2310_AE_TEST
#include <assert.h>
int main(void)
{
    ISP_AE_STATISTICS_CFG_S stats={0};
    stats.stCrop.bEnable=HI_TRUE;
    sc2310_ae_center_weights(&stats);
    unsigned center=0,edge=0;
    for (unsigned y=0;y<AE_ZONE_ROW;++y) for (unsigned x=0;x<AE_ZONE_COLUMN;++x) {
        unsigned weight=stats.au8Weight[y][x];
        assert(weight>=1 && weight<=15);
        assert(weight==stats.au8Weight[AE_ZONE_ROW-1-y][x]);
        assert(weight==stats.au8Weight[y][AE_ZONE_COLUMN-1-x]);
        if(weight==OET_AE_CENTER_WEIGHT)center+=weight;else edge+=weight;
    }
    assert(stats.stCrop.bEnable && stats.au8Weight[0][0]==1);
    assert(stats.au8Weight[AE_ZONE_ROW/2][AE_ZONE_COLUMN/2]==OET_AE_CENTER_WEIGHT);
    assert(center>2*edge); /* Central subject has >2/3 of total metering weight. */
    ISP_AE_STATISTICS_CFG_S point=stats;
    assert(sc2310_ae_point_weights(&point,500,500));
    for(unsigned y=0;y<AE_ZONE_ROW;y++)for(unsigned x=0;x<AE_ZONE_COLUMN;x++)
        assert(point.au8Weight[y][x]==stats.au8Weight[y][x]);
    for(int py=0;py<1000;py+=37)for(int px=0;px<1000;px+=29) {
        assert(sc2310_ae_point_weights(&point,px,py));
        unsigned sum=0;
        for(unsigned y=0;y<AE_ZONE_ROW;y++)for(unsigned x=0;x<AE_ZONE_COLUMN;x++)sum+=point.au8Weight[y][x];
        assert(sum==center+edge && point.stCrop.bEnable);
        assert(point.au8Weight[py*AE_ZONE_ROW/1000][px*AE_ZONE_COLUMN/1000]==OET_AE_CENTER_WEIGHT);
    }
    assert(!sc2310_ae_point_weights(&point,-1,0) && !sc2310_ae_point_weights(&point,0,1000));
    AE_SENSOR_DEFAULT_S d;
    ISP_SNS_REGS_INFO_S r;
    assert(sc2310_ae_default(0,&d)==0 && d.u32MaxIntTime==1280 && d.u32HmaxTimes==29607);
    assert(d.u32MaxISPDgainTarget==4096 && d.u32MinISPDgainTarget==256 && d.u32ISPDgainShift==8);
    assert(sc2310_ae_default(1,&d)!=0 && sc2310_ae_registers(1,&r)!=0);
    for (unsigned n=0;n<4000;++n) {
        sc2310_ae_exposure(0,n);
        assert(sc2310_ae_registers(0,&r)==0);
        unsigned actual=(r.astI2cData[0].u32Data<<12 | r.astI2cData[1].u32Data<<4 | r.astI2cData[2].u32Data>>4)/2;
        assert(actual==(n<161?161:n>1280?1280:n));
        assert(r.u32RegNum==9 && r.unComBus.s8I2cDev==0 && r.u8Cfg2ValidDelayMax==2);
        assert(r.astI2cData[7].u32Data==5 && r.astI2cData[8].u32Data==0x47);
    }
    HI_U32 gain=9999,index=9999;
    sc2310_ae_gain_table(0,&gain,&index);
    assert(gain==1024 && index==0);
    for (unsigned requested=0;requested<65536;++requested) {
        gain=requested;
        sc2310_ae_again_table(0,&gain,&index);
        assert(gain==(requested<1024?1024:requested>2048?2048:(requested/16)*16));
        sc2310_ae_gains(0,index,0);
        assert(sc2310_ae_registers(0,&r)==0);
        assert(r.astI2cData[5].u32Data==(index==128?7:3));
        assert(r.astI2cData[6].u32Data==(index==128?64:index));
    }
    sc2310_ae_fps(0,25,&d); sc2310_ae_slow(0,1351,&d); sc2310_ae_gains(0,0,0);
    return 0;
}
#endif
#endif
