"""Lower FormFrame's shared path integrator to Metal. Fail closed on source drift."""
import re
from pathlib import Path


def read(name):
    return Path(__file__).with_name(name).read_text(encoding='utf8')


def srgb_table():
    # RGBA8 base color is decoded before interpolation. Scalar maps stay linear.
    values = [i / 255 for i in range(256)]
    linear = [v / 12.92 if v <= .04045 else ((v + .055) / 1.055) ** 2.4 for v in values]
    return 'constant float srgbToLinear[256] = {' + ','.join(f'{v:.12e}f' for v in linear) + '};'


def generate():
    cu = read('device.cu')
    lib = cu[cu.index('static constexpr float PI'):cu.index('extern "C" __global__')]
    lib = re.sub(r'#include "(\w+\.h)"', lambda m: read(m[1]), lib)
    lib += cu[cu.index('D float mis('):cu.index('extern "C" __global__ void __raygen__main')]
    body = cu.split('uint3 k=optixGetLaunchIndex();')[1].rsplit('}', 1)[0]
    src = lib + '\n// ENTRY\n' + body

    def change(old, new):
        nonlocal src
        if old not in src:
            raise ValueError(f'Metal port needs updating: missing {old!r}')
        src = src.replace(old, new)

    change('#include "directions.h"', 'constant unsigned directions[' + read('directions.h').split('directions[')[1])
    change('#pragma once', '')
    change('static constexpr', 'constant')
    change('constexpr unsigned cells', 'constant unsigned cells')
    change('__ffs(n)-1', 'ctz(n)')
    change('__brev', 'reverse_bits')
    change('__expf', 'exp')
    # xi is an exact 24-bit fraction. Its complement is exact in binary32.
    change('log1pf(-xi)', 'log(1.f-xi)')
    for op in ['cos', 'sin', 'tan', 'acos', 'atan2', 'log', 'exp', 'sqrt', 'rsqrt',
               'fmin', 'fmax', 'fabs', 'copysign', 'fma', 'floor']:
        src = re.sub(r'\b' + op + r'f\(', op+'(', src)
    src = re.sub(r'__(?:float|uint|int)_as_(\w+)', r'as_type<\1>', src)
    src = re.sub(r'\bmake_float([23])', r'float\1', src)
    src = re.sub(r'\b(dot|cross|mul|add|sub|norm|metal)\b', r'ff_\1', src)
    src = re.sub(r'\(&([\w.]+)\.x\)\[i\]', r'\1[i]', src)

    # MSL pointers and references carry an explicit address space.
    change('const Vertex &', 'device const Vertex &')
    change('const Mat &', 'device const Mat &')
    change('const Camera &', 'constant Camera &')
    # Keep packed triples on the wire, aligned float3 in arithmetic.
    src = re.sub(r'\b(cam\.(?:pos|target)|[abc]\.(?:p|n|color)|m\.(?:base|emission)|'
                 r'params\.(?:vertices\[t\.\w\]\.p|materials\[t\.w\]\.emission|albedo))\b',
                 r'float3(\1)', src)
    change('return params.env[y*params.ew+x];','return float3(params.env[y*params.ew+x]);')
    src = re.sub(r'\b((?:const )?(?:Surface|MedHomog|Rng|float3|float|unsigned)) &', r'thread \1 &', src)
    change('D float* histogram', 'D device atomic_float* histogram')
    change('float *bins;', 'device atomic_float *bins;')
    change('atomicAdd(histogram(x)+octant(w),sqrt(y))',
           'atomic_fetch_add_explicit(histogram(x)+octant(w),sqrt(y),memory_order_relaxed)')
    src = re.sub(r'bins\[(.*?)\]', r'atomic_load_explicit(bins+\1,memory_order_relaxed)', src)
    change('params.guide&&!params.pilot', 'FF_GUIDE&&!params.pilot')
    change('params.pilot&&last', 'FF_GUIDE&&params.pilot&&last')
    change('params.flatSky', 'FF_FLAT')
    change('params.hasSSS', 'FF_SSS')
    change('params.glassMaterial>=0', 'FF_GLASS')
    change('params.density==0.f', '!FF_MEDIUM')
    change('if(params.density>0.f||', 'if(FF_MEDIUM&&(params.density>0.f||')
    change('params.density<0.f&&!inside))', 'params.density<0.f&&!inside)))')
    change('if(params.inverse)', 'if(params.hasInverse)')
    src = re.sub(r'params\.lightCdf(?!\[)', 'FF_LIGHTS', src)
    change('reinterpret_cast<float*>', 'reinterpret_cast<device float*>')
    change('params.sampleStart?params.pixels[i]', 'params.sampleStart?float3(params.pixels[i])')
    src = re.sub(r'tex2D<float4>\(params.textures\[(.*?)\],tu,tv\)',
                 lambda m: 'bilinear(ctx,ctx.textures['+m[1]+'],tu,tv,' +
                 ('true' if m[1] in ('m.baseMap','baseMap','emissiveMap') else 'false') + ')', src)
    for table, stride in [('energy', '(E_RES+2)'), ('sobol', '64')]:
        src = re.sub(r'params\.'+table+r'\[(.*?)\]\[(.*?)\]', r'ctx.'+table+r'[(\1)*'+stride+r'+(\2)]', src)
    buffers = 'vertices|triangles|materials|env|cdf|inverse|pixels|guide|lightCdf'
    src = re.sub(r'params\.('+buffers+r')\b', r'ctx.\1', src).replace('params.', 'ctx.p.')

    # Pass scene explicitly into functions that read resources or sample the RNG.
    names = ('rnd primary bsdfEnergy evaluate sampleDir sampleEmissive surface skyTexel sky sampleSky '
             'glassDir med_sample med_phase_sample sample hazeDirection emitterPdf sampleEmitter '
             'cellIndex histogram learn Guide inMedium mediumLength hazeSegment direct subsurface path trace')
    change('Guide guide(o)', 'Guide guide(ctx,o)')
    src = re.sub(r'\b('+ '|'.join(names.split()) +r')\(', r'\1(ctx,', src)
    src = re.sub(r'\bD ((?:\w+[ *]+)*\w+)\(ctx,', r'inline \1(thread const Scene &ctx,', src)
    src = re.sub(r'\bD ', 'inline ', src)
    lib, body = src.split('// ENTRY')
    shared = read('metal_shared.h').replace('#pragma once', '')
    if 'E_RES' not in shared:
        shared += '\nconstant int E_RES=' + re.search(r'E_RES=(\d+)', read('energy.h'))[1] + ';\n'
    out = read('kernel.metal').replace('// SHARED', shared + srgb_table()).replace('// INTEGRATOR', lib).replace('// RAYGEN', body)
    if re.search(r'optix|__device__|tex2D|params\.|cuda', out, re.I):
        raise ValueError('untranslated CUDA reference')
    if (out.count('bilinear(ctx,') != 4 or out.count('trace(ctx,') != 4 or
            re.findall(r'\[\[buffer\((\d+)\)\]\]', out) != list(map(str, range(15)))):
        raise ValueError('unexpected Metal resource or trace layout')
    return out


if __name__ == '__main__':
    print(generate())
