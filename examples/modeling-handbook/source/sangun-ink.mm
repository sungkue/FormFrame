# Contact pigment and brush tips evaluated on the sculpt.
def ray(x,y) = surface_hit((x,y,1.7),(0,0,-1))
def pt(x,y,lift):
    p,n=ray(x,y)
    return (x,y,p[2]+lift)
def pigment(m) = m | mat("Brush",color="#372321",roughness=.81,double_sided=True)
def ivory(m) = m | mat("Down",color="#ffdfae",roughness=.87,double_sided=True)
def spot(x,y,r,s):
    p,n=ray(x,y)
    return sphere(1,scale=(r,.0038,s),segs=16,rings=10) | aim((0,1,0),n) | move(p)
def headmark(x,y):
    a=asin((y-.743)/.263)
    v=a/pi+.5
    co=cos(a)
    w=.316*co*(1+.061*2.718281828**(-(((v-.44)/.1)**2)))
    b=acos(clamp(x/w,-1,1))
    z=.955+.237*co*sin(b)+.014*2.718281828**(-(((v-.48)/.12)**2))*sin(3*b)*co
    return (x,y,z+.0036)
def slash(x,y,dx,dy,w,k):
    rows=[]
    for i in range(25):
        t=i/24
        cx=x+dx*t+.007*sin(k+6*t)*sin(pi*t)
        cy=y+dy*t-.009*sin(4*t)
        b=w*(.38+.66*sin(3.1*t)**.65)*(.92+.095*sin(18*t+k))
        rows=rows+[[headmark(cx+u*b,cy-.25*u*b) for u in [-1,-.5,0,.5,1]]]
    return patch(rows)
temple=pigment(merge([slash(x,y,u,v,b,k) for x,y,u,v,b,k in [(.194,.914,.039,-.129,.012,1),(.223,.89,.046,-.126,.012,2),(.249,.865,.046,-.098,.008,3)]]) | mirror_x())
cheek_brush=pigment(merge([slash(x,y,u,v,b,k) for x,y,u,v,b,k in [(.291,.801,-.107,-.144,.016,1),(.313,.764,-.111,-.129,.014,2),(.299,.697,-.077,-.083,.011,3)]]) | mirror_x())
crown=pigment(merge([spot(x,y,w,d) for x,y,w,d in [(0,.992,.026,.012),(0,.965,.022,.014),(0,.935,.02,.014),(0,.904,.016,.012),(0,.872,.01,.01)]]))
freckles=pigment(merge([spot(x,y,w,d) for x,y,w,d in [(.036,.989,.016,.009),(.069,.982,.018,.011),(.099,.97,.013,.011),(.127,.951,.012,.01),(.148,.932,.008,.009),(.04,.963,.018,.011),(.078,.949,.014,.012),(.112,.936,.01,.008),(.04,.93,.014,.01),(.069,.923,.009,.008),(.032,.901,.01,.008),(.02,.87,.005,.007)]]) | mirror_x())
def fur(x,y,dx,dy,r):
    p=surface_hit((x,y,1.18),(0,0,-1))[0]
    return tube([p,(x+dx*.4,y+dy*.38,p[2]+.006),(x+dx*.78,y+dy*.83,p[2]-.003),(x+dx,y+dy,p[2]-.018)],r=r,r_end=.00065,segs=8,smooth=3)
tufts=ivory(merge([fur(.22+.0024*i,.644+.0037*i,.048+.014*cos(i),-.025+.013*sin(i*2),.0058) for i in range(12)]) | mirror_x())
brow_ink=pigment(merge([spot(.063+.027*i,.815+.0113*i,.0068,.009) for i in range(6)]) | mirror_x())
set_landmark("crown",pt(0,.955,0))
set_landmark("iris",pt(.097,.754,0))
