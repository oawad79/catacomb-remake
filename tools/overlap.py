import sys
path = sys.argv[1]
x0, y0, x1, y1 = map(float, sys.argv[2:6])
rows=[]
for line in open(path):
    if line.startswith("#") or not line.strip(): continue
    p=line.split()
    cell=int(p[0]); x,y,w,h = map(float,p[1:5]); col=list(map(float,p[5:9]))
    if x < x1 and x+w > x0 and y < y1 and y+h > y0:
        rows.append((cell,x,y,w,h,col))
print("%d quads overlap the probe rect" % len(rows))
for r in rows[-14:]:
    print("cell %3d  rect %g,%g %gx%g  colour %s" % (r[0],r[1],r[2],r[3],r[4],["%.2f"%c for c in r[5]]))
