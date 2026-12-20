mat2 turn(float a) {
    float c = cos(a), s = sin(a);
    return mat2(c, s, -s, c);
}
float bell(float x) { return exp(-x*x); }
float hash(float i) { return fract(sin(i*94.17+2.6)*12752.31); }
float glint(vec2 p) {
    vec2 q = abs(p);
    float crosshair = exp(-q.x*2.8 - q.y*65.) + exp(-q.y*4.1 - q.x*70.);
    return crosshair + .68*exp(-length(q)*7.);
}

vec4 transition(vec2 uv) {
    vec3 bg = getFromColor(uv).rgb;
    float t = progress;
    float live = smoothstep(.035,.16,t)*(1.-smoothstep(.39,.83,t));
    vec2 p = turn(-.316)*((uv-origin)*vec2(ratio,1.)/scale);
    float charge = bell((t-.092)/.033);
    float reach = smoothstep(.07,.41,t);
    float head = -3.27 + 4.36*(1.-pow(1.-reach,1.5));
    float tail = -3.38 + 4.7*smoothstep(.24,.85,t);
    vec2 axes = vec2(.63,.237)*(.83+.18*reach+.065*smoothstep(.38,.80,t));
    vec2 q = p/axes;
    float a = mod(atan(q.y,q.x) + 3.75,6.283185)-3.75;
    float d = length(q)-1.;
    float u = clamp((a-tail)/max(head-tail,.02),0.,1.);
    // Bring the width back to zero at both ends of a short stroke.
    float span = smoothstep(.04,2.2,head-tail);
    float shape = pow(max(0.,sin(3.141593*u)),.85)*span;
    float width = live*shape*(.18+.37*u);
    float filaments = .006*sin(11.*a-29.*t)+.004*sin(23.*a-41.*t);
    d += .023*sin(3.*a+1.)*shape + filaments*shape;
    float fan = max(.001,width);
    float band = d/fan;
    float k = smoothstep(0.,.26,shape);
    float taper = .13+.87*pow(shape,.7);
    float mask = k*smoothstep(-.94,-.86,band)*(1.-smoothstep(.11,.18,band));
    float strand = sin(24.*band+7.*sin(4.*a-11.*t)-24.*t);
    float broken = smoothstep(-.75,.72,strand + .4*sin(17.*a+band*40.));
    vec3 glow = hue*(.22*bell(d/.25)+.30*bell(d/.083))*shape;
    vec3 silk = mix(vec3(.075,.14,.6),hue,smoothstep(-1.,-.09,band));
    glow += silk*mask*(.17+.51*bell(band/.43)+.24*broken);
    glow += vec3(.79,1.,.94)*k*(bell((d-.035*width)/(.023*taper))*1.54+bell((d+.045*width)/(.050*taper))*.41);
    vec3 gold = vec3(1.,.57,.16);
    for (int j=0; j<13; ++j) {
        float i=float(j);
        float offset = (.16-.148*i+.20*sin(a*2.6+i*4.-13.*t))*fan;
        float curve = d-offset;
        float gap = smoothstep(.06,.52,sin(4.*a+42.*hash(i)-18.*t)+.6);
        vec3 tint = (j==1 || j==6) ? gold : hue;
        glow += tint*gap*k*(.90*bell(curve/(.005*taper))+.18*bell(curve/.023))*(1.-i*.051);
    }
    float outer = d-(.096+.063*sin(4.*a-6.*t))*shape;
    glow += gold*k*(1.18*bell(outer/(.006*taper))+.22*bell(outer/.032));
    for (int j=0; j<3; ++j) {
        float i = float(j);
        float trail = d - (.14+.094*i)*shape - (.06+.04*i)*shape*sin(3.*a+7.*t+i);
        float fleck = smoothstep(.2,.89,.44+.54*sin(9.*a+1.5*i-21.*t));
        glow += mix(hue,gold,.46*i)*k*(.44+.5*fleck)*(.85*bell(trail/.004)+.12*bell(trail/.018));
    }
    vec2 tip = axes*vec2(cos(head),sin(head));
    glow += vec3(1.,.86,.51)*glint(turn(-.72)*(p-tip)/.113)*2.6;
    for (int j=0; j<108; ++j) {
        float i=float(j), n=hash(i+16.);
        float b=-3.14+4.11*n;
        float age=t-(.07+.215*pow(n,.75)+.038*hash(i+110.));
        float flight=max(age,0.);
        vec2 c=vec2(cos(b),sin(b))*axes*(1.+(1.-exp(-flight*4.7))*(hash(i+30.)-.39)*.61);
        vec2 pt=turn(-b)*(p-c);
        float h=.0017+.0065*pow(hash(i+23.),4.);
        float fade=smoothstep(.0,.031,age)*(1.-smoothstep(.04,.5,age));
        float shard=abs(pt.x/h)+abs(pt.y/(h*(1.2+hash(i+12.)*2.2)));
        glow += mix(hue,gold,step(.58,hash(i+4.)))*fade*(1.7*bell(shard)+.31*bell(length(pt)/(h*3.)));
    }
    float drift = t*.74;
    for(int j=0; j<7; ++j) {
        float i=float(j);
        float b = -3.23+4.*hash(i+32.)+drift;
        vec2 at = axes*vec2(cos(b),sin(b))*(.46+.76*hash(i+16.));
        float size = .024+.02*hash(i+11.);
        glow += (gold+vec3(.2,.1,.4))*glint(turn(.26)*(p-at)/size)*bell((t-.28-.22*hash(i+12.))/.124);
    }
    vec3 lightField = live*glow+charge*vec3(1.,.76,.28)*glint((p+vec2(.52,-.024))/.132);
    return vec4(bg + (1.-bg)*(1.-exp(-lightField)),1.);
}
