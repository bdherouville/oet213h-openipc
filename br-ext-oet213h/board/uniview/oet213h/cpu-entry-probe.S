/* Clean diagnostic code, not an installer or a hardware initialization stub.
 * A32 privileged entry required. Writes only the in-image 40-byte record.
 * No stack use, MMIO, cache-control writes or interrupt-mode changes.
 * Preserves r4-r11, sp, lr and CPSR; returns zero via incoming lr.
 * UNKNOWN: physical execution and return through stock bootm are unvalidated.
 */
.syntax unified
.arch armv7-a
.arm
.section .text.probe,"ax",%progbits
.balign 4
.global oet_cpu_entry_probe
.global oet_cpu_entry_record
.type oet_cpu_entry_probe,%function
oet_cpu_entry_probe:
    adr r3, oet_cpu_entry_record
    str r0, [r3, #28]
    str r1, [r3, #32]
    str r2, [r3, #36]
    mrs r0, cpsr
    str r0, [r3, #4]
    mrc p15, 0, r0, c1, c0, 0
    str r0, [r3, #8]
    mrc p15, 0, r0, c0, c0, 0
    str r0, [r3, #12]
    mrc p15, 0, r0, c0, c0, 5
    str r0, [r3, #16]
    str sp, [r3, #20]
    str lr, [r3, #24]
    dsb sy
    movw r0, #0x4550
    movt r0, #0x4f43
    str r0, [r3]
    dsb sy
    mov r0, #0
    bx lr
.size oet_cpu_entry_probe, .-oet_cpu_entry_probe
.balign 4
/* LE u32: magic=0x4f434550, CPSR, SCTLR, MIDR, MPIDR, SP, LR, r0,r1,r2.
 * A fresh image has zero magic; stale records must not be treated as new runs.
 */
.type oet_cpu_entry_record,%object
oet_cpu_entry_record:
    .space 40, 0
.size oet_cpu_entry_record, .-oet_cpu_entry_record
.section .note.GNU-stack,"",%progbits
