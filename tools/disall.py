"""Disassemble the unpacked CATACOMB.EXE (16-bit real mode) to a text listing.

usage: disall.py [outfile]
"""
import os
import struct
import sys

from capstone import Cs, CS_ARCH_X86, CS_MODE_16

p = os.path.join(os.environ["TEMP"], "CATACOMB_UNP.EXE")
d = open(p, "rb").read()
base = struct.unpack("<H", d[8:10])[0] * 16
# MZ header size in paragraphs, then strip it to get the load image.
hdr = struct.unpack("<H", d[8:10])[0] * 16
img = d[hdr:]
base = 0x100  # COM-style flat offset the original tools used

md = Cs(CS_ARCH_X86, CS_MODE_16)
out = open(sys.argv[1], "w", encoding="utf-8") if len(sys.argv) > 1 else sys.stdout
for ins in md.disasm(img, base):
    out.write("%05X  %-8s %s\n" % (ins.address, ins.mnemonic, ins.op_str))
if out is not sys.stdout:
    out.close()
print("wrote", len(img), "bytes")
