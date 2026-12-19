# Standing figure, 2.10 m to the finial. Body and head share the centreline.
def lacquer(m) = m | mat("Cinnabar",color="#992c27",roughness=.46,metallic=.16,double_sided=True)
def shade(m) = m | mat("Oxblood",color="#581b1c",roughness=.61,double_sided=True)
def bronze(m) = m | mat("Gilt",color="#daa056",roughness=.36,metallic=.69)
def light(m) = m | mat("Highlight",color="#f5c47c",metallic=.47,roughness=.35)
def iron(m) = m | mat("Steel",color="#37353e",metallic=.61,roughness=.45)
def cord(m) = m | mat("Cord",color="#331f21",roughness=.62)
def red(m) = m | mat("Damask",color="#90252a",roughness=.8,grain="cloth")
def blue(m) = m | mat("Indigo",color="#25263b",roughness=.78,grain="cloth")
def black(m) = m | mat("Boots",color="#322428",roughness=.48,grain="leather")
def white(m) = m | mat("Linen",color="#f0dec2",roughness=.77)
def mirror(m) = m | mirror_x()
def blob(x,y,z,w,h,d) = sphere(1,scale=(w,h,d),segs=32,rings=20) | move(x,y,z)
def bead(p,r) = sphere(r,segs=12,rings=8) | move(p)
def stroke(p,r,s) = tube(p,r=r,r_end=s,segs=10,smooth=4)
def hoop(w,d,y,r) = torus(1,r/w,segs=80,tube_segs=10) | scale(w,w,d) | move(0,y,0)
def ell(w,d,cx,cz,n=48) = [(cx+w*cos(tau*i/n),cz+d*sin(tau*i/n)) for i in range(n)]
def form(data) = loft([(y,ell(w,d,x,z)) for y,w,d,x,z in data])
def sp(t) = 2.718281828**(-t*t)
def folds(w,d,z,n,amount) = [((w+amount*sin(n*a+.7*cos(5*a)))*cos(a),z+(d+amount*sin(n*a+.7*cos(5*a)))*sin(a)) for a in [tau*i/80 for i in range(80)]]
# Convex toe, heel and narrow instep.
_foot=[(.011,.057,.116,0,.04),(.025,.061,.12,0,.042),(.055,.059,.116,0,.043),(.072,.054,.101,0,.04),(.091,.05,.083,0,.026),(.118,.047,.065,0,.012),(.154,.05,.061,0,.005),(.205,.055,.063,0,0),(.286,.069,.072,0,0),(.345,.071,.074,0,0)]
boots=black(mirror(form(_foot) | rot_y(7) | move(.147,0,0)))
sole=cord(mirror(form([(0,.057,.116,0,.04),(.004,.06,.119,0,.04),(.022,.0615,.121,0,.042),(.026,.059,.118,0,.042)]) | rot_y(7) | move(.147,0,0)))
boot_bind=bronze(mirror(hoop(.071,.076,.326,.0025) | move(.147,0,0)))
boot_edge=black(mirror(hoop(.071,.075,.332,.006) | move(.147,0,0)))
boot_seam=cord(mirror(stroke([(0,.028,.161),(0,.052,.16),(0,.084,.117),(0,.14,.065),(0,.21,.063),(0,.33,.074)],.0033,.0022) | rot_y(7) | move(.147,0,0)))
def pant() = loft([(y,folds(w,d,z,12,k)) for y,w,d,z,k in [(.312,.062,.063,0,.003),(.342,.079,.073,0,.005),(.358,.095,.096,.005,.009),(.387,.108,.102,.004,.007),(.446,.114,.105,.002,.005),(.51,.109,.1,0,.008),(.597,.102,.101,0,.006),(.75,.096,.105,0,.006),(.916,.097,.111,0,.004)]])
trousers=blue(mirror(pant() | move(.141,0,0)))
# Three-quarter ellipse cuirass tapers at the waist. Skirt flares away from the knees.
def width(y) = (.163+.205*(1.21-y)+.006*sin(3*(1.21-y))) if y<1.21 else (.169+.042*sp((y-1.403)/.164)-.096*sp((y-1.647)/.082))
def depth(y) = (.134+.114*(1.21-y)) if y<1.21 else (.131+.028*sp((y-1.407)/.116)-.063*sp((y-1.638)/.078))
def front(y) = .008+.01*sp((y-1.405)/.17)
def slit(y) = .032+.149*max(0,(.877-y)/.48)**1.45
def shell(y,a,lift) = ((width(y)+lift)*sin(a),y,front(y)+(depth(y)+lift)*cos(a))
body=shade(form([(y,width(y),depth(y),0,front(y)) for y in [1.041,1.126,1.2,1.28,1.34,1.4,1.45,1.5,1.55,1.59,1.625]]))
def skirtrow(y,pad) = [shell(y,slit(y)+(tau-2*slit(y))*(1-j/96),pad+.0027*cos(j*pi/2)) for j in range(97)]
coat=red(patch([skirtrow(.412+i*.055,-.002) for i in range(15)]))
hem=cord(patch([skirtrow(y,.001) for y in [.411,.414,.421,.425]]))
piping=bronze(patch([skirtrow(y,.006) for y in [.427,.430]]))
lining=blue(form([(.437,.228,.139,0,0),(.572,.215,.154,0,0),(.862,.188,.142,0,0),(1.22,.145,.116,0,0)]))
opening=cord(mirror(stroke([shell(y,slit(y),.002) for y in [.413,.51,.61,.73,.8,.9,1,1.14,1.206]],.006,.004)))
def edge(y) = .062 if y>=1.21 else slit(y)+.039
def platepos(y,k,n,t,lift):
    a=edge(y)+(tau-2*edge(y))*(k+t)/n
    return shell(y,a,lift)
def plate(y,h,k,n):
    return patch([[platepos(y+h*t,k,n,u,.009+.007*(1-t)+.0017*sin(pi*u)) for u in [.976,.899,.5,.101,.024]] for t in [0,.04,.92,1]])
def nail(y,h,k,n) = bead(platepos(y+.012,k,n,.5,.017),.00435 if y<1.2 else .0047)
def ties(y,h,k,n) = stroke([platepos(y+h*t,k,n,.5,lift) for t,lift in [(.86,.0115),(.975,.015),(1.06,.016),(1.13,.013)]],.0019,.0019)
def welt(y,h,n) = tube([platepos(y,0,n,t/88*n,.0158) for t in range(89)],r=.0023,segs=8,smooth=1)
rows=[("skirt_1",.488,.071,54),("skirt_2",.556,.071,52),("skirt_3",.624,.071,50),("skirt_4",.692,.071,48),("skirt_5",.76,.071,46),("skirt_6",.828,.071,44),("skirt_7",.896,.071,42),("skirt_8",.964,.071,40),("skirt_9",1.032,.071,38),("skirt_10",1.10,.073,36),("chest_1",1.236,.059,36),("chest_2",1.292,.059,38),("chest_3",1.348,.059,40),("chest_4",1.404,.059,40),("chest_5",1.46,.059,38),("chest_6",1.516,.052,36)]
for label,y,h,n in rows:
    export(label,lacquer(merge([plate(y,h,k,n) for k in range(n)])))
    export(label+"_stud",bronze(merge([nail(y,h,k,n) for k in range(n)])))
    export(label+"_edge",cord(welt(y,h,n)))
    export(label+"_tie",cord(merge([ties(y,h,k,n) for k in range(n)])))
# Leather centre band and toggle fasteners.
placket=cord(mirror(stroke([shell(y,.042,.016) for y in [1.21,1.27,1.32,1.39,1.44,1.5,1.55]],.007,.006)))
def clasp(y):
    z=front(y)+depth(y)+.021
    return merge([stroke([(-.04,y,z-.005),(-.015,y,z),(.018,y,z),(.04,y,z-.005)],.005,.005),bead((.039,y,z-.005),.008),bead((-.039,y,z-.005),.008)])
clasps=iron(merge([clasp(y) for y in [1.287,1.366,1.446,1.519]]))
buttons=light(mirror(merge([bead((.039,y,front(y)+depth(y)+.022),.0038) for y in [1.287,1.366,1.446,1.519]])))
sash=blue(form([(y,width(y)+.026,depth(y)+.027,0,front(y)) for y in [1.157,1.165,1.207,1.228,1.236]]))
sash_binding=black(merge([hoop(width(y)+.026,depth(y)+.027,y,.0041) | move(0,0,front(y)) for y in [1.16,1.233]]))
buckle=bronze(box(.112,.073,.017,bevel=.006,segs=5) | move(0,1.196,.184))
recess=cord(box(.099,.059,.008,bevel=.004) | move(0,1.196,.191))
def flower(r,z):
    return merge([ballrad(r,k,z) for k in range(8)]+[bead((0,0,z+.001),r*.26)])
def ballrad(r,k,z) = sphere(1,scale=(.165*r,.415*r,.162*r),segs=14,rings=10) | move(0,.61*r,z) | rot_z(45*k)
sun_disk=light(flower(.027,.197) | move(0,1.196,0))
buckle_stars=bronze(mirror(merge([flower(.011,.196) | move(.036,y,0) for y in [1.182,1.211]])))
def badge(a) = flower(.02,0) | rot_y(deg(a)) | move(shell(1.196,a,.028))
sash_boss=bronze(mirror(merge([badge(a) for a in [.54,1.02,1.52,2.04,2.61]])))
# Soft folds are gathered above the forearm and spread towards the shoulder.
def garment() = loft([(y,folds(w,d,z,10,k)) for y,w,d,z,k in [(.925,.046,.053,0,.003),( .962,.048,.042,0,.003),(1.034,.052,.048,0,.003),(1.107,.063,.06,-.004,.003),(1.13,.088,.08,-.013,.008),(1.147,.1,.091,-.016,.007),(1.172,.103,.098,-.016,.006),(1.199,.095,.096,-.018,.005),(1.273,.081,.083,-.012,.008),(1.422,.079,.085,0,.005),(1.5,.065,.057,0,.003),(1.532,.037,.044,.005,.003)]])
def bent(m) = m | move(0,-1.5,0) | rot_z(14.2) | move(.204,1.51,0)
sleeves=red(mirror(bent(garment())))
def armguard(y,r,d) = form([(y,r,d,0,0),(y+.004,r+.002,d+.002,0,0),(y+.05,r+.0025,d+.003,0,0),(y+.054,r,d,0,0)])
cuffs=cord(mirror(bent(form([(.913,.051,.05,0,.004),(.927,.057,.058,0,.002),(1.065,.074,.073,0,-.002),(1.096,.077,.077,0,-.003)]))))
bracer=lacquer(mirror(bent(merge([armguard(.932+i*.049,.059+.006*i,.06+.006*i) for i in range(3)]))))
bracer_rim=black(mirror(bent(merge([hoop(.058+.006*i,.06+.006*i,.931+.049*i,.005) for i in range(4)]))))
bracer_rivets=bronze(mirror(bent(merge([merge([bead(((.061+.006*j)*cos(i*pi/5),.949+j*.049,(.062+.006*j)*sin(i*pi/5)),.004) for i in range(10)]) for j in range(3)]))))
# Each tier flares over the row below it. Contact is checked from the back as well as the front.
def shoulder(t,a,dr):
    w=.117-.018*t-.067*t**6+dr
    d=.135-.01*t-.08*t**6+dr
    return (.251-.071*t+w*cos(a),1.337+.243*t-.047*cos(a)*(1-t),d*sin(a))
def flap(i,j):
    return patch([[shoulder((i+v)/5,tau*(j+u)/17,.006*(1-v)+.002*sin(pi*u)) for u in [.019,.11,.5,.89,.981]] for v in [0,.09,.92,1]])
def spaulder(i) = merge([flap(i,j) for j in range(17)])
def seamed(i,pad,r) = tube([shoulder(i/5,tau*k/60,pad) for k in range(61)],r=r,segs=8,smooth=1,cap=False)
guards=lacquer(mirror(merge([spaulder(i) for i in range(5)])))
shoulder_rims=cord(mirror(merge([seamed(i,.006,.0038) for i in range(5)])))
lower_braid=bronze(mirror(seamed(.12,.0065,.0022)))
shoulder_studs=light(mirror(merge([merge([bead(shoulder((i+.21)/5,tau*(j+.5)/17,.008),.0043) for j in range(17)]) for i in range(5)])))
# Relaxed hands. A staggered knuckle arc shortens the little finger.
def skin(m) = m | mat("Skin",color="#c08360",roughness=.65)
def palm() = form([(.821,.014,.028,.365,.027),(.84,.024,.044,.369,.026),(.877,.028,.044,.372,.021),(.903,.025,.034,.372,.018),(.957,.031,.033,.366,.006)])
def relaxed(m) = m | move(-.369,0,0) | rot_y(-26) | move(.352,.011,0)
hands=skin(mirror(relaxed(palm())))
def finger(j,z,h,r):
    x=.369+.004*cos(j)
    return capsule_chain([(x,.846,z,r*1.08),(x+.001,.821,z+.001,r),(x-.003,.796+h*.28,z+.005,r*.9),(x-.013,.774+h,z+.012,r*.8),(x-.025,.767+h,z+.017,r*.72)],segs=14,smooth=4)
fingers=skin(mirror(relaxed(merge([finger(i,z,h,r) for i,z,h,r in [(0,.055,.009,.011),(1,.034,0,.0115),(2,.013,.006,.0107),(3,-.005,.022,.0091)]]))))
thumb=skin(mirror(relaxed(capsule_chain([(.363,.879,.045,.019),(.346,.85,.066,.015),(.334,.825,.071,.013),(.333,.806,.07,.011)],segs=18,smooth=5))))
nails=mirror(relaxed(blob(.332,.811,.079,.007,.011,.003))) | mat("Cuticle",color="#d59b7b",roughness=.55)
# Overlapping lapel and collar.
neck=skin(blob(0,1.607,0,.069,.111,.074))
shoulder_cloth=shade(form([(1.50,.165,.127,0,.005),(1.545,.183,.12,0,0),(1.574,.157,.098,0,0),(1.597,.079,.082,0,0)]))
collar=white(mirror(stroke([(.008,1.52,.158),(.038,1.556,.132),(.071,1.593,.092),(.079,1.62,.041),(.064,1.629,-.012),(.04,1.628,-.06)],.016,.014)))
collar_binding=cord(mirror(stroke([(.006,1.509,.161),(.056,1.559,.138),(.093,1.594,.091),(.098,1.613,.025),(.083,1.62,-.044)],.005,.005)))
# Face. The eye socket, cheek, glabella and nasal bridge share one continuous surface.
def hair(m) = m | mat("Ink hair",color="#272129",roughness=.81,double_sided=True)
def silver(m) = m | mat("Pewter hair",color="#736260",roughness=.78)
def umber(m) = m | mat("Warm shadow",color="#83452f",roughness=.82)
def mouth(m) = m | mat("Sienna",color="#a05244",roughness=.55)
def headW(y) = (.094-.016*sp((y-1.631)/.035)) * sqrt(1-((y-1.731)/.127)**2)**.67
def skullD(y) = (.108-.011*sp((y-1.638)/.045)) * sqrt(1-((y-1.731)/.127)**2)**.72
def relief(x,y):
    e=abs(x)
    eye=-.008*sp((e-.035)/.022)*sp((y-1.747)/.012)
    cheek=.008*sp((e-.047)/.027)*sp((y-1.719)/.016)
    ridge=.008*sp((e-.028)/.029)*sp((y-1.763)/.011)
    bridge=.026*sp(x/.014)*sp((y-1.723)/.034)
    nose=.018*sp(x/.016)*sp((y-1.704)/.012)+.0145*sp((e-.014)/.008)*sp((y-1.7)/.009)
    jaw=.014*sp(x/.042)*sp((y-1.667)/.029)+.016*sp(x/.038)*sp((y-1.635)/.017)
    return eye+cheek+ridge+bridge+nose+jaw
def frontZ(x,y) = .019+skullD(y)*sqrt(1-(x/headW(y))**2)+relief(x,y)
def facepoint(y,a,w,d):
    x=w*cos(a)
    z=.019+d*sin(a)
    return (x,y,z+(relief(x,y) if sin(a)>0 else 0))
def facering(y):
    w,d=(headW(y),skullD(y))
    return [facepoint(y,tau*i/144,w,d) for i in range(144)]
face=skin(patch([facering(1.606+i*.002) for i in range(126)],wrap=True))
ears=skin(mirror(blob(.087,1.719,.012,.017,.035,.017)))
ear_shadow=umber(mirror(blob(.096,1.721,.025,.009,.019,.007)))
def fp(x,y,r) = (x,y,frontZ(x,y)+r)
def lash(u,k):
    x=.013+u*.044
    y=1.744+u*.005+(k*.0058)*sin(pi*u)**.82
    return fp(x,y,.0014+.0041*sin(pi*u))
def eyelid(k,r) = tube([lash(i/20,k) for i in range(21)],r=r,r_end=r*.65,segs=10,smooth=1)
def whitepoint(u,k):
    x,y,z=lash(u,k)
    return (x,y,z+.0019*(1-abs(k))*sin(pi*u))
eye=white(mirror(patch([[whitepoint(.036+.928*i/32,k/5) for k in range(-5,6)] for i in range(33)])))
orb=hair(mirror(blob(.0325,1.747,.1199,.0069,.0068,.0039)))
pupil=mirror(sphere(1,scale=(.0044,.0047,.0016),segs=16,rings=8) | move(.032,1.747,.1232)) | mat("Obsidian",color="#171118",roughness=.28)
glint=light(mirror(bead((.0308,1.749,.1245),.00125)))
upper_lid=hair(mirror(eyelid(1,.0019)))
lower_lid=umber(mirror(eyelid(-.8,.00104)))
def fold(points,r) = tube([fp(x,y,.00024) for x,y in points],r=r,r_end=r*.35,segs=7,smooth=4)
creases=umber(mirror(merge([fold(coords,.00085) for coords in [[(.016,1.752),(.029,1.757),(.047,1.758),(.064,1.752)],[(.016,1.738),(.03,1.735),(.048,1.736),(.062,1.742)],[(.019,1.7),(.028,1.69),(.034,1.675),(.038,1.664)],[(.058,1.746),(.065,1.743),(.073,1.742)],[(.006,1.759),(.009,1.771),(.013,1.779)]]])))
def brow(u,v):
    x=.007+u*.065
    y=1.76+.0084*sin(u*2.57)+.0007*u+.0058*v*(1-u**2.6)
    return fp(x,y,.0006+.0028*(1-v*v))
brows=hair(mirror(patch([[brow(i/30,k/4) for k in range(-4,5)] for i in range(30)])))
nostrils=umber(mirror(blob(.0116,1.698,.1512,.0043,.0023,.0038)))
def lipline(t):
    x=.027*t
    y=1.675-.002*t*t-.0009*sp(t/.18)
    return fp(x,y,.0016)
lips=mouth(stroke([lipline(i/10) for i in range(-10,11)],.0033,.0033))
lip_line=cord(stroke([(x,y,z+.003) for x,y,z in [lipline(i/10) for i in range(-10,11)]],.00094,.00085))
def beardpos(u,v,lift):
    y=1.652-.138*u+.027*abs(v)**1.5*(1-u)
    x=(.065*(1-u**1.65)+.0037)*v
    z=.122+.034*u-.065*v*v*(1-u)+.01*sin(pi*u)+.0015*sin(33*v+u*5)+lift
    return (x,y,z)
def beardrow(i):
    return [beardpos(i/42,j/32,0) for j in range(-32,33)]
beard=hair(patch([beardrow(i) for i in range(43)]))
beard_mass=hair(form([(1.515,.001,.001,0,.155),(1.539,.018,.016,0,.135),(1.573,.035,.027,0,.114),(1.602,.051,.042,0,.09),(1.634,.061,.045,0,.072),(1.651,.053,.041,0,.071)]))
def lock(v,h) = stroke([beardpos(.029+.94*i*h/9,v+.04*sin(1.5*i+v*12),.0014) for i in range(10)],.00125,.00033)
streaks=silver(merge([lock(j/21,.76+.22*cos(j*6.9)) for j in [-19,-17,-16,-13,-9,-7,-5,-1,2,6,9,10,14,16,19]]))
strands=hair(merge([lock(j/23,.86+.14*cos(j*.9)) for j in range(-20,21)]))
goatee=hair(stroke([(0,1.666,.119),(0,1.649,.126),(0,1.615,.139)],.008,.003))
def whisker_row(i):
    t=i/32
    x=.0008+.059*t
    cy=1.689-.019*(.5-.5*cos(pi*t))+.008*t**10+.002*sin(6*t)
    cz=.137+.004*sin(4*t)-.035*t*t
    h=.00042+.0085*(1-t**2.1)*(.59+.42*sin(pi*t))
    return [(x,cy+h*sin(a),cz+.71*h*cos(a)) for a in [tau*j/18 for j in range(18)]]
moustache_hair=hair(mirror(patch([whisker_row(i) for i in range(33)],wrap=True)))
def silver_line(a) = tube([whisker_row(i)[a] for i in range(3,29)],r=.0006,r_end=.00018,segs=7,smooth=1)
moustache_grey=silver(mirror(merge([silver_line(1),silver_line(16)])))
set_landmark("head",(0,1.732,.018))
set_landmark("eye.L",(.0325,1.747,.12))
set_landmark("eye.R",(-.0325,1.747,.12))
# Cheek flaps sweep back around the neck, leaving the face open.
def guard(v,u,k):
    a=(.811-.06*v)+(tau-2*(.811-.06*v))*u
    w=.11+.065*(1-v)**1.6+k
    y=1.575+.221*v+.023*cos(a)*(1-v)
    return (w*sin(a),y,.012+(w+.014)*cos(a))
def flapline(u,k,r) = tube([guard(i/18,u,k) for i in range(19)],r=r,segs=10,smooth=1)
def flapband(v,k,r) = tube([guard(v,i/90,k) for i in range(91)],r=r,segs=9,smooth=1)
veil=shade(patch([[guard(i/24,1-j/88,0) for j in range(89)] for i in range(25)]))
def curtain(j):
    return patch([[guard(i/16,(j+v)/16,.002+.003*sin(pi*v)) for v in [.987,.84,.53,.21,.013]] for i in range(17)])
flaps=lacquer(merge([curtain(i) for i in range(16)]))
flap_cord=cord(merge([flapline(t,.003,.005) for t in [0,1]]+[flapband(0,.002,.0065),flapband(.06,.003,.0038)]))
flap_gold=bronze(merge([flapline(t,.007,.0018) for t in [.008,.992]]+[flapband(.026,.006,.0019)]))
flap_dots=bronze(merge([merge([bead(guard(k,(j+.5)/16,.006),.0042) for j in range(16)]) for k in [.113,.367,.638,.851]]))
# Dark metal dome, gold ribs, and a chased front medallion.
def dome(a,b,lift) = ((.111+lift)*cos(a)*sin(b),1.779+(.127+lift)*sin(a),.018+(.127+lift)*cos(a)*cos(b))
cap=iron(patch([[dome(1.546*i/36,-j*tau/88,0) for j in range(88)] for i in range(37)],wrap=True))
def rib(a,r) = tube([dome(1.48*i/24,a,.001) for i in range(25)],r=r,segs=10,smooth=1)
ribs=bronze(merge([rib(k*pi/4,.0029 if k%2==0 else .0018) for k in range(8)]))
rim=iron(form([(1.778,.116,.131,0,.018),(1.784,.117,.132,0,.018),(1.804,.113,.129,0,.018),(1.809,.111,.126,0,.018)]))
rim_edge=bronze(merge([hoop(.116,.132,1.78,.0029),hoop(.113,.129,1.806,.0021)]) | move(0,0,.018))
rim_studs=light(merge([bead((.116*sin(t),1.793,.018+.132*cos(t)),.0036) for t in [tau*i/32 for i in range(32)]]))
medallion=bronze(blob(0,1.815,.144,.028,.028,.004))
medallion_inner=cord(blob(0,1.815,.147,.0235,.0235,.0025))
crest=light(flower(.019,.151) | move(0,1.815,0))
def wave(s):
    return stroke([(.018,1.827+.002*s,.147),(.036,1.839+.002*s,.133),(.05,1.834+.002*s,.126),(.044,1.825+.002*s,.136),(.04,1.829+.002*s,.136)],.0018,.00094)
scrolls=bronze(mirror(merge([wave(i) for i in [-1,1]])))
spike=bronze(revolve([(0,1.891),(.023,1.891),(.027,1.899),(.027,1.905),(.019,1.916),(.012,1.922),(.01,1.989),(.015,2),(.017,2.006),(.014,2.015),(.007,2.021),(.009,2.033),(.012,2.039),(.003,2.085),(0,2.1)],segs=44) | move(0,0,.018))
knots=light(merge([hoop(.015,.015,2.007,.003),hoop(.009,.009,2.026,.002),hoop(.02,.02,1.919,.003)]) | move(0,0,.018))
def tassel(t):
    a=.046+.009*cos(7*t)
    drop=.057*(1-cos(t))+.014*sin(6*t)
    return stroke([(.008*sin(t),1.998,.018+.008*cos(t)),(.021*sin(t),1.977,.011+.022*cos(t)),(.035*sin(t),1.946,-.008+.036*cos(t)),(a*sin(t),1.916-drop,-.025+.051*cos(t)),(1.16*a*sin(t),1.901-drop,-.051+.055*cos(t))],.0053,.0011)
tassels=red(merge([tassel(i*tau/43) for i in range(43)]))
silk=merge([tassel(i*tau/11+.033) for i in range(11)]) | mat("Fire silk",color="#c5342b",roughness=.49)
# Relief motifs repeat at a smaller scale than the armour.
def vine(i,j):
    u=1.28*i
    return tube([shell(.454+.014*sin(a*2+j)+.004*cos(a*4),u+.205+j*.243+.19*(a/pi)+.006,.006) for a in [pi*k/24 for k in range(25)]],r=.0016,segs=8,smooth=1)
brocade=mirror(merge([vine(0,j) for j in range(5)])) | mat("Brocade",color="#b95b36",roughness=.62,metallic=.23)
hem_scroll=bronze(mirror(merge([bead(shell(.455,.206+.243*j,.006),.0027) for j in range(5)])))
def flourish(v):
    return stroke([(.005,.002*v,0),(.015,.009*v,.001),(.027,.012*v,-.001),(.033,.007*v,.001),(.029,.005*v,.002),(.028,.008*v,.002)],.0018,.0006)
plate_curls=light(mirror(merge([flourish(1),flourish(-1)])) | move(0,1.196,.198))
def sleeve_trim(i):
    return stroke([shoulder(t,tau*(i+.5)/17,.013) for t in [.01,.05,.10,.16]],.0015,.0012)
sleeve_braid=bronze(mirror(merge([sleeve_trim(i) for i in range(17)])))
def plume_core(y,r,z) = (y,ell(r,r*.78,0,z,40))
plume=shade(loft([plume_core(y,r,z) for y,r,z in [(1.881,.029,-.044),(1.91,.04,-.019),(1.94,.031,-.002),(1.97,.019,.008),(1.994,.01,.016)]]))
