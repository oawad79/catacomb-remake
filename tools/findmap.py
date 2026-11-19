import os, struct, re, sys
from capstone import *

d = open(os.path.join(os.environ['TEMP'], 'CATACOMB_UNP.EXE'), 'rb').read()
base = 0x400
md = Cs(CS_ARCH_X86, CS_MODE_16)

def find_imm(val, limit=30):
    pat = struct.pack('<H', val)
    return [m.start() for m in re.finditer(re.escape(pat), d)][:limit]

def show(fileoff, back=10, fwd=24, label=''):
    addr = (fileoff - base) & 0xffff
    seg = (fileoff - base) >> 4
    print('=== %s file %06x seg %04x off %04x' % (label, fileoff, seg, addr & 0xf))
    start = fileoff - back
    code = d[start:fileoff+fwd]
    # start disasm at a likely instruction boundary: just show
    for i in md.disasm(code, (addr - back) & 0xffff):
        marker = '<--' if i.address == addr & 0xffff else ''
        print('%04x: %-8s %s %s' % (i.address, i.mnemonic, i.op_str, marker))

for v in [0x06d6, 0x7bbe, 0x7bc0, 0x83cc, 0x90d8, 0x8406, 0x104, 0x90e6, 0x6d6, 0x414a]:
    idxs = find_imm(v)
    print('VALUE', hex(v), len(idxs), [hex(i) for i in idxs[:10]])
    for i in idxs[:4]:
        show(i, 8, 20, hex(v))
