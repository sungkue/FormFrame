#version 430 core
layout(local_size_x=16,local_size_y=16) in;
layout(std430,binding=0) readonly buffer InputA {vec4 A[];};
layout(std430,binding=1) readonly buffer InputB {vec4 B[];};
layout(std430,binding=2) readonly buffer InputC {vec4 C[];};
layout(std430,binding=3) readonly buffer InputD {vec4 D[];};
layout(std430,binding=4) writeonly buffer OutputE {vec4 E[];};
layout(std430,binding=5) writeonly buffer OutputF {vec4 F[];};
layout(std430,binding=6) readonly buffer Params {vec4 p[];};
layout(std430,binding=7) buffer Pressure {float P[];};
#define N int(p[0].x)
#define G int(p[0].y)
#define sizeM p[0].z
#define dt p[0].w
#define win p[1].xy
#define shiftM p[1].zw
#define now p[2].x
#define nv int(p[2].y)
#define nc int(p[2].z)
#define settle p[2].w
#define centres p[3]
#define wind p[4]
#define decay p[5]
#define stepIndex int(p[6].x)
#define steps int(p[6].y)
#define jacobi int(p[6].z)
#define index2(q,n) (clamp((q).x,0,(n)-1)+(n)*clamp((q).y,0,(n)-1))
