import sys
sys.path.insert(0, "tools")
from shotstat import read_ppm
w,h,px = read_ppm(sys.argv[1])
# print only "bright warm" pixels (the title glyphs) as a mask
x0,y0,x1,y1,cols = 160,80,1120,200,120
rows = max(1, int(cols*(y1-y0)/(x1-x0)/2.1))
for ry in range(rows):
    line=[]
    for rx in range(cols):
        a=x0+rx*(x1-x0)//cols; b=x0+max(rx+1,(rx+1)*(x1-x0)//cols)
        c=y0+ry*(y1-y0)//rows; d=y0+max(ry+1,(ry+1)*(y1-y0)//rows)
        hit=n=0
        for y in range(c,d):
            for x in range(a,b):
                r,g,bb=px[y][x]
                if r>200 and g>190 and bb<200: hit+=1
                n+=1
        line.append("#" if hit*3>=n else ("+" if hit>0 else "."))
    print("".join(line))
