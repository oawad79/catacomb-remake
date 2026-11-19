import sys, os

if len(sys.argv) < 2:
    print("usage: python tools/unpack_cat.py LEVEL1.CAT [LEVEL2.CAT ...]")
    sys.exit(0)

def decompress(data, outsize):
    out = bytearray()
    i = 0
    while len(out) < outsize:
        b = data[i]; i += 1
        if b < 0x80:
            n = b + 3
            v = data[i]; i += 1
            out.extend([v] * n)
        else:
            n = b - 0x7f
            out.extend(data[i:i+n]); i += n
    return bytes(out[:outsize]), i

for fn in sys.argv[1:]:
    d = open(fn, 'rb').read()
    print(fn, 'size', len(d), 'head', d[:8].hex())
    if len(d) > 4 and d[:4] == b'\x00\x10\x00\x00':
        out, used = decompress(d[4:], 4096)
        print('  decompressed', len(out), 'used', used, 'of', len(d)-4, 'distinct', len(set(out)))
        print('  first', out[:32].hex(), 'last', out[-16:].hex())
        # dump as 64x64 rows with hex
        for y in range(0, 64):
            print('   ', y, ' '.join('%02x' % c for c in out[y*64:(y+1)*64]))
    elif len(d) > 4:
        out, used = decompress(d[4:], 4096)
        print('  demo decompressed', len(out), 'used', used)
