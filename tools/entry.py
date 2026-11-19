"""Disassemble the unpacked CATACOMB.EXE starting at its real entry point.

usage: entry.py [start_offset_in_image] [instruction_count]
"""
import os
import struct
import sys

from capstone import Cs, CS_ARCH_X86, CS_MODE_16

d = open(os.path.join(os.environ["TEMP"], "CATACOMB_UNP.EXE"), "rb").read()
w = lambda o: struct.unpack("<H", d[o:o + 2])[0]
hdr = w(8) * 16
img = d[hdr:]
entry = w(0x16) * 16 + w(0x14)
start = int(sys.argv[1], 0) if len(sys.argv) > 1 else entry
count = int(sys.argv[2]) if len(sys.argv) > 2 else 64
md = Cs(CS_ARCH_X86, CS_MODE_16)
for ins in md.disasm(img[start:start + count * 8], start):
    print("%05X  %-8s %s" % (ins.address, ins.mnemonic, ins.op_str))
