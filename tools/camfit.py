import sys
sys.path.insert(0, "tools")
from catformat import load, WIDTH, HEIGHT
from shotstat import read_ppm
w,h,px = read_ppm(sys.argv[1])
out,_,_ = load(sys.argv[2])
scale = w/640
T=16
def lum(x,y):
    r,g,b=px[y][x]; return (r*299+g*587+b*114)//1000
# sample grid of tiles relative to a hypothetical camera, and score
def score(camx,camy):
    total=diff=n=0
    for ty in range(0,HEIGHT):
        for tx in range(0,WIDTH):
            vx = tx*T+8-camx; vy = ty*T+8-camy
            if vx<4 or vy<30 or vx>636 or vy>396: continue
            cx,cy=int(vx*scale),int(vy*scale)
            m=lum(cx,cy)
            solid = out[ty*WIDTH+tx] != 0x80
            total += 1
            if solid: diff += max(0, 120-m)
            else: diff += max(0, m-110)
            n+=1
    return diff/max(1,n),"n/a"
best=None
for camx in range(0,1024-640+1,8):
    for camy in range(0,1024-400+1,8):
        s,_=score(camx,camy)
        if best is None or s<best[0]: best=(s,camx,camy)
print("best camera guess", best)
