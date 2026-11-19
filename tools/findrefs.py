import os, struct, re
d = open(os.path.join(os.environ['TEMP'], 'CATACOMB_UNP.EXE'), 'rb').read()
for target in [0x19f4, 0x19f4 - 0x400, 0x1df4, 0x19c0, 0x1e00]:
    pat = struct.pack('<H', target)
    idxs = [m.start() for m in re.finditer(re.escape(pat), d)]
    print(hex(target), len(idxs), [hex(i) for i in idxs[:20]])
# strings offsets
for s in [b'LEVEL', b'SOUNDS.CAT', b'DEMO.CAT', b'Entering', b'VGAPICS']:
    print(s, [hex(i) for i in re.finditer(re.escape(s), d)][:10])
