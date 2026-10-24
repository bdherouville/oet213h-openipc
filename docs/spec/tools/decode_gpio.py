#!/usr/bin/env python3
"""Usage: decode_gpio.py <kgpio.ko> <symbol>

Decode a kgpio.ko GPIO profile table {u32 gpio, u32 flags, char *name} using its REL relocations."""
import struct, sys
ko = open(sys.argv[1], 'rb').read(); symname = sys.argv[2].encode()
shoff, = struct.unpack_from('<I', ko, 0x20); shentsize, shnum, shstrndx = struct.unpack_from('<HHH', ko, 0x2e)
sh = [struct.unpack_from('<IIIIIIIIII', ko, shoff + i * shentsize) for i in range(shnum)]
def sname(i): o = sh[shstrndx][4] + sh[i][0]; return ko[o:ko.index(b'\0', o)]
symtab = next(i for i in range(shnum) if sh[i][1] == 2); strtab = sh[symtab][6]
syms = [struct.unpack_from('<IIIBBH', ko, sh[symtab][4] + j * 16) for j in range(sh[symtab][5] // 16)]
def symstr(n): o = sh[strtab][4] + n; return ko[o:ko.index(b'\0', o)]
tsym = next(s for s in syms if symstr(s[0]) == symname); sec = tsym[5]; start, size = tsym[1], tsym[2]
data = ko[sh[sec][4] + start: sh[sec][4] + start + size]
rel = next(i for i in range(shnum) if sh[i][1] == 9 and sh[i][7] == sec)
names = {}
for k in range(sh[rel][5] // 8):
    off, info = struct.unpack_from('<II', ko, sh[rel][4] + k * 8)
    if start <= off < start + size and (info & 0xff) == 2:  # R_ARM_ABS32
        s = syms[info >> 8]; addend, = struct.unpack_from('<I', data, off - start)
        o = sh[s[5]][4] + s[1] + addend; names[off - start] = ko[o:ko.index(b'\0', o)].decode()
for i in range(size // 12):
    g, f, _ = struct.unpack_from('<III', data, i * 12)
    if (i * 12 + 8) in names:
        print(f"{i:3d}  gpio {g:3d}  = GPIO{g // 8}_{g % 8}  flags {f} ({ {0:'out-low',1:'in',2:'out-high'}.get(f, f) })  {names[i * 12 + 8]}")
