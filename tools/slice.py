import sys
sys.path.insert(0, "tools")
from shotstat import read_ppm
w,h,px = read_ppm(sys.argv[1])
def lum(x,y):
    r,g,b=px[y][x]; return (r*299+g*587+b*114)//1000
for y in (500, 560, 620, 700, 780):
    vals = [lum(x,y) for x in range(0,w,16)]
    print("y=%d" % y)
    print("  " + " ".join("%3d"%v for v in vals))
