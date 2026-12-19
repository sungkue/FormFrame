# +Z forward. Rows along spine are (z, centre Y, half width, half depth).
def gold(m) = m | mat("Ochre",color="#dc8033",roughness=.76)
def ink(m) = m | mat("Soot",color="#321c17",roughness=.84,double_sided=True)
def rice(m) = m | mat("Almond",color="#ffe2ad",roughness=.79,double_sided=True)
def brown(m) = m | mat("Cedar",color="#78422a",roughness=.79,double_sided=True)
def pearl(m) = m | mat("Bone",color="#ffeccb",roughness=.43)
def bell(t) = 2.718281828**(-t*t)
def cr(a,b,c,d,t) = b+.5*t*((c-a)+t*((2*a-5*b+4*c-d)+t*(3*(b-c)+d-a)))
def section(data,t):
    if t>=len(data)-1: return data[-1]
    i=min(len(data)-2,max(0,floor(t)))
    a,b,c,d=(data[max(0,i-1)],data[i],data[i+1],data[min(len(data)-1,i+2)])
    return [cr(a[j],b[j],c[j],d[j],t-i) for j in range(4)]
def oval(x,y,z,w,h,d) = sphere(1,scale=(w,h,d),segs=36,rings=24) | move(x,y,z)
def pair(m) = m | mirror_x()
def line(points,r,s) = tube(points,r=r,r_end=s,segs=10,smooth=5)
def plane(rows) = patch(rows,wrap=True)
back=[(-1.075,.73,0,0),(-1.01,.779,.162,.162),(-.86,.814,.252,.279),(-.67,.843,.26,.308),(-.46,.86,.214,.301),(-.23,.886,.21,.308),(.02,.909,.256,.368),(.28,.937,.329,.416),(.438,.926,.359,.448),(.57,.871,.349,.414),(.724,.837,.298,.384),(.91,.79,.23,.258),(1.03,.733,0,0)]
def bodypoint(t,a,lift=0):
    z,y,w,h=section(back,t)
    ridge=.036*bell((t-8.02)/1.07)*cos(2.5*a)*bell(a/.73)
    return ((w+lift)*sin(a),y+(h+lift)*cos(a)+ridge,z)
def bodyrow(t):
    z,y,w,h=section(back,t)
    return [(w*sin(a),y+h*cos(a)+min(1,10*abs(w))*.036*bell((t-8.02)/1.07)*cos(2.5*a)*bell(a/.73),z) for a in [tau*(j/72-.5) for j in range(72)]]
torso=gold(plane([bodyrow(i/6) for i in range(73)]))
def bibrow(t):
    z,y,w,h=section(back,t)
    return [((w+.0025)*sin(a),y+(h+.0025)*cos(a),z) for a in [pi+(j/20-.5)*(1.1+.22*sin(t*1.7)) for j in range(21)]]
belly=rice(patch([bibrow(1.4+9.35*i/60) for i in range(61)]))
def rib(t,drift,end,width,phase):
    rows=[]
    for i in range(31):
        q=i/30
        a=end*q
        mid=t+drift*(q+.23*sin(q*6+phase))+.062*sin(q*9+phase)
        b=width*(.93+.22*sin(q*12+phase)+.06*cos(31*q))*(1-.92*q**3)
        rows=rows+[[bodypoint(mid+b*u,a,.0045+.0005*cos(phase)) for u in [-1,-.5,0,.5,1]]]
    return patch(rows)
marks=[(1.72,-.24,1.89,.115,1),(2.45,-.47,2.02,.113,.2),(3.29,-.37,1.81,.142,2.5),(4.1,-.59,2.34,.14,.3),(4.76,-.25,1.8,.107,1.9),(5.5,-.38,2.45,.147,.5),(6.17,-.69,1.74,.13,2.1),(6.93,-.68,2.27,.148,1.4),(7.71,-.95,2.02,.17,.5),(8.52,-.44,1.93,.167,1.4),(9.34,-.215,2.12,.147,2),(10.12,.21,1.7,.138,.9)]
saddle=ink(pair(merge([rib(t,d,e,w,p) for t,d,e,w,p in marks])))
# Knees lead into slimmer metacarpals. Each paw is placed separately.
fore=[(.048,.266,.716,0),(.109,.267,.699,.109),(.19,.27,.626,.109),(.29,.283,.549,.099),(.445,.308,.524,.132),(.601,.331,.469,.155),(.78,.308,.437,.186),(.917,.255,.441,.186),(1.07,.186,.423,.134),(1.167,.134,.397,0)]
hind=[(.043,.254,-.874,0),(.093,.248,-.889,.105),(.172,.242,-.932,.091),(.285,.244,-1.004,.085),(.362,.244,-1.017,.092),(.466,.246,-.934,.118),(.597,.247,-.771,.158),(.775,.219,-.697,.18),(.919,.167,-.717,.145),(1.041,.09,-.746,0)]
def lp(tab,t,a,side,shift,lift):
    y,x,z,r=section(tab,t)
    v=1.08+.21*bell((t-6.8)/1.8)
    return (side*(x+(r+lift)*cos(a)),y,z+shift*(1-.5*t/9)+(v*r+lift)*sin(a))
def legrow(tab,t,side,shift):
    y,x,z,r=section(tab,t)
    v=1.08+.21*bell((t-6.8)/1.8)
    return [(side*x+(r if t>0 and t<9 else 0)*cos(a),y,z+shift*(1-.5*t/9)+v*(r if t>0 and t<9 else 0)*sin(a)) for a in [tau*j/46 for j in range(46)]]
def leg(tab,s,d) = plane([legrow(tab,i/6,s,d) for i in range(55)])
def cuff(tab,t,s,d,k,span=1.52):
    rows=[]
    for i in range(25):
        u=i/24
        a=-1.72+(span+1.72)*u
        h=t+.22*sin(a*2+k)+.29*u+.056*cos(13*u)
        w=(.195+.036*sin(23*u+k))*(1-.89*u**3)
        rows=rows+[[lp(tab,h+q*w,a,s,d,.003) for q in [-1,0,1]]]
    return patch(rows)
def paw(x,z):
    return merge([oval(x,.106,z,.125,.088,.142)]+[oval(x+j*.059,.066,z+.099-.013*j*j,.042,.062+.005*(1.5-abs(j)),.086) for j in [-1.5,-.5,.5,1.5]])
def nail(x,z,j):
    return line([(x+j*.059,.091,z+.15-.013*j*j),(x+j*.06,.073,z+.191-.013*j*j),(x+j*.058,.027,z+.205-.013*j*j)],.017,.0018)
legs=[("near_front",fore,-1,-.382,.266,.716),("far_front",fore,1,.01,.266,.716),("near_back",hind,-1,-.154,.254,-.87),("far_back",hind,1,.193,.254,-.87)]
for label,tab,s,d,x,z in legs:
    export(label,gold(leg(tab,s,d)))
    export(label+"_ink",ink(merge([cuff(tab,t,s,d,k,e) for t,k,e in [(2.06,2,1.16),(3.21,3,1.64),(4.68,1.2,1.54),(5.71,.3,1.28),(6.85,3.6,1.65)]])))
    export(label+"_foot",gold(paw(s*x,z+d)) | align_ymin(0))
    export(label+"_claws",pearl(merge([nail(s*x,z+d,j) for j in [-1.5,-.5,.5,1.5]])))
# The tail bends in the YZ plane. Its rolling frame keeps the paint bands concentric.
tailpath=[(-.89,.802,.093,.0),(-1.073,.948,.097,.061),(-1.119,1.119,.10,.122),(-1.077,1.293,.105,.161),(-1.214,1.503,.11,.094),(-1.188,1.66,.098,.062),(-1.009,1.764,.088,.048),(-.821,1.772,.079,.041),(-.677,1.696,.069,.071),(-.667,1.591,.056,.078),(-.729,1.548,0,.061)]
def tailrow(t,pad):
    z,y,r,x=section(tailpath,t)
    a=section(tailpath,max(0,t-.01))
    b=section(tailpath,min(10,t+.01))
    angle=atan2(b[1]-a[1],b[0]-a[0])
    return [(x+((r if t<10 else 0)+pad)*sin(q),y+((r if t<10 else 0)+pad)*cos(q)*cos(angle),z-((r if t<10 else 0)+pad)*cos(q)*sin(angle)) for q in [tau*j/40 for j in range(40)]]
tail=gold(plane([tailrow(i/12,0) for i in range(121)]))
tail_bands=ink(merge([plane([tailrow(k+.39*j/7,.0026) for j in range(8)]) for k in [.76,1.82,2.85,3.91,5.12,6.34,7.54]]+[plane([tailrow(8.55+i*.12,.0028) for i in range(13)])]))
# Head contours are deliberately fuller across the cheeks than the temples.
def headrow(v):
    a=pi*(v-.5)
    y=.743+.263*sin(a)
    w=.316*(cos(a) if v>0 and v<1 else 0)*(1+.061*bell((v-.44)/.1))
    dep=.237*(cos(a) if v>0 and v<1 else 0)
    return [(w*cos(b),y,.955+dep*sin(b)+.014*bell((v-.48)/.12)*sin(3*b)*dep/.237) for b in [tau*j/72 for j in range(72)]]
head=gold(plane([headrow(i/48) for i in range(49)]))
def ball(x,y,z,w,h,d,angle=0,yaw=0) = oval(0,0,0,w,h,d) | rot(0,yaw,angle) | move(x,y,z)
ear_edge=ink(pair(ball(.221,.934,.914,.089,.102,.051,-26,20)))
ear_fur=gold(pair(ball(.222,.935,.929,.084,.098,.052,-26,20)))
ear_rim=rice(pair(ball(.221,.933,.955,.073,.087,.046,-26,20)))
ear_well=brown(pair(ball(.224,.933,.974,.054,.065,.034,-26,20)))
ear_dark=ink(pair(ball(.216,.92,.984,.04,.05,.027,-26,20)))
ear_brush=rice(pair(merge([line([(.197+.014*j,.892,1.01),(.192+.017*j,.92,1.014),(.18+.019*j,.942+.003*j,1.008)],.008,.0007) for j in range(4)])))
# The lower jaw, curled lip and two overlapping cheeks close at the philtrum.
chin=rice(oval(0,.537,1.128,.147,.067,.099))
mouth=ink(oval(0,.583,1.183,.154,.036,.081))
ruff=rice(pair(ball(.182,.649,1.062,.122,.08,.081,23,23)))
snout=rice(pair(ball(.074,.618,1.199,.105,.074,.081,5,8)))
lip=ink(pair(line([(.001,.633,1.272),(.007,.592,1.265),(.046,.563,1.255),(.11,.562,1.252),(.16,.585,1.218)],.0055,.002)))
canines=pearl(pair(capsule_chain([(.115,.574,1.219,.019),(.117,.544,1.225,.015),(.113,.518,1.231,.009),(.105,.493,1.236,.001)],segs=20,smooth=6)))
bridge=gold(merge([ball(0,.709,1.181,.062,.101,.05),ball(0,.674,1.21,.065,.047,.054)]))
rhinarium=ink(loft([(.621,ellipse(.006,.008,30)),(.636,ellipse(.03,.018,30)),(.651,ellipse(.052,.023,30)),(.665,ellipse(.056,.018,30)),(.67,ellipse(.038,.013,30))]) | move(0,0,1.257))
nose_leather=brown(ball(0,.655,1.268,.047,.016,.014))
nostril=ink(pair(ball(.033,.649,1.28,.012,.006,.004,16,15)))
# Red eye socket, gold iris, ink pupil and reflected pin light.
eye_well=ink(pair(ball(.122,.755,1.153,.103,.064,.051,18,21)))
eye_lining=pair(ball(.123,.753,1.17,.096,.058,.043,18,21)) | mat("Vermilion",color="#ad2916",roughness=.45)
iris_rim=ink(pair(ball(.112,.755,1.19,.072,.051,.035,17,18)))
iris=pair(ball(.111,.755,1.196,.066,.046,.034,17,18)) | mat("Amber",color="#ffb50c",roughness=.31)
inner_iris=pair(ball(.105,.754,1.211,.045,.034,.025,17,16)) | mat("Topaz",color="#ffd34b",roughness=.33)
pupils=ink(pair(ball(.098,.754,1.232,.018,.022,.012,7,13)))
spark=pearl(pair(sphere(1,scale=(.0054,.0054,.003),segs=16,rings=10) | move(.09,.766,1.243)))
eyelid=ink(pair(line([(.026,.731,1.218),(.081,.772,1.24),(.139,.799,1.216),(.196,.825,1.173),(.228,.85,1.13)],.005,.012)))
brow_ink=ink(pair(ball(.122,.832,1.165,.135,.054,.047,22,20)))
brows=rice(pair(ball(.12,.836,1.174,.134,.052,.047,22,20)))
_brow_spots=ink(pair(merge([ball(.06+.032*i,.812+.014*i,1.239-.013*i,.009+.0015*i,.013,.007,32,12) for i in range(5)])))
def whisker(i):
    x=.073+.009*i
    y=.594+.012*i
    return line([(x,y,1.265),(.171,y+.014+.006*i,1.295),(.281,y+.009+.013*i,1.314),(.371+.022*sin(i*1.7),y-.027+.024*i,1.294),(.423+.027*cos(i*1.89),y-.074+.038*i,1.277)],.0032,.00058)
whiskers=pearl(pair(merge([whisker(i) for i in range(5)])))
muzzle_dots=ink(pair(merge([oval(x,y,1.199+.081*sqrt(max(.04,1-((x-.074)/.105)**2-((y-.618)/.074)**2)),.006,.005,.006) for x,y in [(.054,.626),(.079,.641),(.108,.644),(.134,.635),(.14,.611),(.111,.618),(.087,.615),(.066,.601),(.096,.594),(.124,.596)]])))
set_landmark("nose",(0,.655,1.282))
set_landmark("withers",(0,1.41,.438))
set_landmark("hip",(0,.843,-.67))
