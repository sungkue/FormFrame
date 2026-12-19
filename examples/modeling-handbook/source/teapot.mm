_ys = [.020,.045,.075,.110,.145,.180,.210,.230,.250,.266,.272,.278]
_rs = [.063,.078,.093,.100,.098,.086,.066,.045,.030,.029,.033,.035]
_ms = [.65,.57,.32,0,-.20,-.50,-.85,-.93,-.35,0,.50,0]
def radius(y):
    i=0
    for j in range(11):
        if y>=_ys[j]:
            i=j
    h=_ys[i+1]-_ys[i]
    t=clamp((y-_ys[i])/h,0,1)
    return (2*t*t*t-3*t*t+1)*_rs[i]+(t*t*t-2*t*t+t)*h*_ms[i]+(-2*t*t*t+3*t*t)*_rs[i+1]+(t*t*t-t*t)*h*_ms[i+1]
_outer = [(radius(.020+i*.258/144),.020+i*.258/144) for i in range(145)]
profile = [(0,.012),(.046,.012),(.046,0),(.0575,0),(.058,.001),(.058,.013),(.059,.015)]+_outer+[(.0355,.278),(.036,.279),(.036,.281),(.032,.2835),(.022,.286),(.012,.2875),(.006,.290),(.0076,.292),(.008,.294),(.0076,.296),(.0056,.298),(0,.300)]
_body = revolve(profile,segs=96) | mat("Jade celadon",color="#629c8b",roughness=.28)
foot = ring(.0585,.047,.004,segs=128) | move(0,.004,0) | mat("Deep jade foot",color="#356556",roughness=.26)
collar = ring(.0355,.0275,.003,segs=128) | move(0,.275,0) | mat("Pale jade rim",color="#9cc5ac",roughness=.23)
_handle = tube([(-.068,.204,0),(-.110,.229,0),(-.147,.218,0),(-.164,.179,0),(-.157,.128,0),(-.131,.091,0),(-.086,.073,0)],r=.0095,segs=28,smooth=10) | mat("Handle glaze",color="#5b9582",roughness=.23)
def sx(t) = .078+.090*t
def sy(t) = .128+.122*t-.035*sin(pi*t)
def dx(t) = .090
def dy(t) = .122-.035*pi*cos(pi*t)
def rr(t) = .023-.013*t+.003*t*t
def sp(t,a,r) = (sx(t)-r*cos(a)*dy(t)/sqrt(dx(t)*dx(t)+dy(t)*dy(t)),sy(t)+r*cos(a)*dx(t)/sqrt(dx(t)*dx(t)+dy(t)*dy(t)),-r*sin(a))
_spoutrows = [[sp(i/36,j*tau/64,rr(i/36)) for j in range(64)] for i in range(37)]
_innerrows = [[sp(1-i/36,j*tau/64,rr(1-i/36)-.0032) for j in range(64)] for i in range(37)]
_spout = patch(_spoutrows+_innerrows+[_spoutrows[0]],wrap=True) | mat("Spout glaze",color="#699f8a",roughness=.28)
def petalpoint(t,w,a):
    u=.030*t
    v=.0074*sin(pi*t)*sin(pi*t)*w
    x=u*sin(a)+v*cos(a)
    y=.133+u*cos(a)-v*sin(a)
    return (x,y,sqrt(radius(y)*radius(y)-x*x)+.00012)
body = merge([_body,_handle,_spout])
_petals_light = []
_petals_warm = []
_hearts = []
_veins = []
def veinpoint(t,a):
    p=petalpoint(t,0,a)
    return (p[0],p[1],p[2]-.00012)
for f in range(6):
    for k in range(6):
        _a=k*tau/6
        _petal=patch([[petalpoint(.08+i*.86/12,-1+j/2,_a) for j in range(5)] for i in range(13)]) | rot_y(f*60)
        if k%2==0:
            _petals_light += [_petal | mat("Ivory inlay",color="#d9dcb7",roughness=.35,double_sided=True)]
        else:
            _petals_warm += [_petal | mat("Warm inlay",color="#bbc8a2",roughness=.38,double_sided=True)]
        _vein=tube([veinpoint(.23+i*.57/5,_a) for i in range(6)],r=.00045,r_end=.00024,segs=8,smooth=2) | rot_y(f*60) | mat("Incised jade lines",color="#446b56",roughness=.4)
        _veins += [_vein]
    _center=cyl(.0038,.0006,segs=24,axis="z") | move(0,.133,radius(.133)+.0002) | rot_y(f*60) | mat("Dark inlay",color="#284e43",roughness=.31)
    _hearts += [_center]
flowers_light = merge(_petals_light)
flowers_warm = merge(_petals_warm)
hearts = merge(_hearts)
veins = merge(_veins)




