import struct, os

WIDTH=64; HEIGHT=64; SIZE=WIDTH*HEIGHT
def decompress(data, outsize=SIZE):
    out=bytearray(); i=0; n=len(data)
    while i<n and len(out)<outsize:
        b=data[i]; i+=1
        if b<0x80: out.extend(bytes([data[i]])*(b+3)); i+=1
        else:
            c=b-0x7F; out.extend(data[i:i+c]); i+=c
    return bytes(out[:outsize])
names={0xE6:"player",0xE7:"teleport",0xE8:"goblin",0xE9:"skeleton",0xEA:"ogre",
 0xEB:"gargoyle",0xEC:"dragon",0xED:"turbogre",0xEE:"guns",0xEF:"gune",0xF0:"secretgate"}
here=os.path.dirname(os.path.abspath(__file__))
for li in range(1,11):
    raw=open(os.path.join(here,"..",f"LEVEL{li}.CAT"),"rb").read()
    t=decompress(raw[4:],struct.unpack("<H",raw[0:2])[0])
    counts={}
    for v in t:
        if v>=0xE6: counts[v]=counts.get(v,0)+1
    print(f"L{li}: " + ", ".join(f"{names.get(v,'?')}(0x{v:02X})={counts[v]}" for v in sorted(counts)))
