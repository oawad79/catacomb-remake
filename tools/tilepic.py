import sys
sys.path.insert(0, "tools")
from shotstat import read_ppm
w,h,px = read_ppm(sys.argv[1])
x0,y0,size = int(sys.argv[2]), int(sys.argv[3]), int(sys.argv[4])
ramp = " .:-=+*#%@"
print("tile at capture (%d,%d) %dx%d" % (x0,y0,size,size))
for y in range(y0, y0+size):
    line=[]
    for x in range(x0, x0+size):
        r,g,b=px[y][x]
        v=(r*299+g*587+b*114)//1000
        line.append(ramp[min(9,v*10//256)])
    print("".join(line))
