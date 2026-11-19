import struct, os, sys
from capstone import *

p = os.path.join(os.environ['TEMP'], 'CATACOMB_UNP.EXE')
d = open(p, 'rb').read()
base = struct.unpack('<H', d[8:10])[0] * 16
ip = struct.unpack('<H', d[0x14:0x16])[0]
cs = struct.unpack('<H', d[0x16:0x18])[0]
ss = struct.unpack('<H', d[0x0e:0x10])[0]
sp = struct.unpack('<H', d[0x10:0x12])[0]
print('base', hex(base), 'entry', hex(base + cs * 16 + ip), 'ss:sp', hex(ss), hex(sp))
md = Cs(CS_ARCH_X86, CS_MODE_16)
md.detail = False
start = base + cs * 16 + ip
code = d[start:start + 400]
for i in md.disasm(code, ip):
    print(hex(i.address), i.mnemonic, i.op_str)
