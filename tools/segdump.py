import struct, os, sys
from capstone import *

p = os.path.join(os.environ['TEMP'], 'CATACOMB_UNP.EXE')
d = open(p, 'rb').read()
base = struct.unpack('<H', d[8:10])[0] * 16
md = Cs(CS_ARCH_X86, CS_MODE_16)

def segfile(seg):
    return base + seg * 16

def dump(seg, off, n, label=''):
    start = segfile(seg) + off
    print('=== %s seg %04x off %04x file %06x' % (label, seg, off, start))
    code = d[start:start + n]
    for i in md.disasm(code, off):
        print('%04x: %-7s %s' % (i.address, i.mnemonic, i.op_str))

for arg in sys.argv[1:]:
    parts = arg.split(':')
    dump(int(parts[0], 16), int(parts[1], 16), int(parts[2], 16) if len(parts) > 2 else 300)
