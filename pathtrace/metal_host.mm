// FormFrame Path, Apple Silicon worker. Build with ARC and C++17.
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#include "metal_shared.h"
#include "energy.h"
#define FF_HOST_TABLES
#include "directions.h"
#include <cstdlib>
#include <climits>
#include <chrono>
#include <algorithm>
#include <charconv>
#include <cstring>
#include <future>
#include <cmath>
#include <cstdio>
#include <filesystem>
#include <fstream>
#include <stdexcept>
#include <string>
#include <vector>

namespace fs = std::filesystem;
using Clock = std::chrono::steady_clock;
using std::runtime_error;
static double seconds(Clock::time_point t) { return std::chrono::duration<double>(Clock::now()-t).count(); }

struct Input {
    std::ifstream stream;
    size_t left;
    explicit Input(const fs::path& file):stream(file,std::ios::binary),left(fs::file_size(file)) {
        if (!stream) throw runtime_error("cannot open input");
    }
    template<class T> std::vector<T> read(size_t count) {
        if(count > left/sizeof(T)) throw runtime_error("truncated input");
        std::vector<T> v(count);
        size_t bytes=count*sizeof(T);
        if(bytes && !stream.read((char*)v.data(),bytes)) throw runtime_error("input read failed");
        left-=bytes;
        return v;
    }
    unsigned integer() { return read<unsigned>(1)[0]; }
    void end() { if(left) throw runtime_error("unexpected trailing input"); }
};

static void waitForGPU(id<MTLCommandBuffer> commands) {
    [commands waitUntilCompleted];
    if(commands.status != MTLCommandBufferStatusCompleted)
        throw runtime_error(commands.error.localizedDescription.UTF8String ?: "Metal command failed");
}

static int unpackBaseMap(int slot) { return slot < -1 ? ((-(slot + 2)) & 0x3ff) - 1 : slot; }
static int unpackMrMap(int slot) { return slot < -1 ? ((-(slot + 2)) & 0x7fff) - 1 : slot; }
static int unpackEmissiveMap(int slot) { return slot < -1 ? (-(slot + 2)) >> 15 : -1; }
static int unpackNormalMap(int slot) { return slot < -1 ? -(slot + 2) / 256 - 1 : slot; }

struct SceneState {
    unsigned nv=0, nt=0;
    bool hasEmissive=false;
    std::vector<Vertex> cpuVerts;
    std::vector<uint4> cpuTris;
    std::vector<Mat> cpuMats;
};

static bool buildLightCdf(const std::vector<Vertex>& vertices,const std::vector<uint4>& tri,const std::vector<Mat>& mats,std::vector<float>& cdf) {
    unsigned nt=unsigned(tri.size());
    std::vector<double> sums(nt);
    double sum=0;
    for(unsigned i=0;i<nt;i++){
        auto q=tri[i];
        auto a=vertices[q.x].p,b=vertices[q.y].p,c=vertices[q.z].p,e=mats[q.w].emission;
        double x=b.x-a.x,y=b.y-a.y,z=b.z-a.z,u=c.x-a.x,v=c.y-a.y,w=c.z-a.z;
        sum+=std::hypot(y*w-z*v,z*u-x*w,x*v-y*u)*(.2126*e.x+.7152*e.y+.0722*e.z);
        sums[i]=sum;
    }
    if(sum>0){
        cdf.resize(nt);
        for(unsigned i=0;i<nt;i++) cdf[i]=float(sums[i]/sum);
        return true;
    }
    return false;
}

struct Renderer {
    id<MTLDevice> device = MTLCreateSystemDefaultDevice();
    id<MTLCommandQueue> queue = [device newCommandQueue];
    id<MTLComputePipelineState> pipeline = nil;
    id<MTLAccelerationStructure> acceleration = nil;
    id<MTLBuffer> indexBuffer = nil;
    NSUInteger triangleCount = 0;
    id<MTLBuffer> buffers[15] = {};

    Renderer() {
        if(!device || !device.supportsRaytracing || !queue)
            throw runtime_error("FormFrame Path requires a Metal ray tracing device");
        printf("device=%s\n", device.name.UTF8String);
    }
    id<MTLBuffer> allocate(size_t bytes, const void* src=nullptr) {
        id<MTLBuffer> b = [device newBufferWithLength:bytes options:MTLResourceStorageModeShared];
        if(!b) throw runtime_error("Metal buffer allocation failed");
        if(src) std::memcpy(b.contents,src,bytes);
        return b;
    }
    template<class T> void upload(int slot,const std::vector<T>& data) {
        if(!data.empty()) buffers[slot]=allocate(data.size()*sizeof(T),data.data());
    }
    void rebuild() {
        auto geom=[MTLAccelerationStructureTriangleGeometryDescriptor descriptor];
        geom.vertexBuffer=buffers[2];
        geom.vertexStride=sizeof(Vertex);
        geom.vertexFormat=MTLAttributeFormatFloat3;
        geom.indexBuffer=indexBuffer;
        geom.indexType=MTLIndexTypeUInt32;
        geom.triangleCount=triangleCount;
        geom.opaque=YES;
        auto desc=[MTLPrimitiveAccelerationStructureDescriptor descriptor];
        desc.geometryDescriptors=@[geom];
        auto sizes=[device accelerationStructureSizesWithDescriptor:desc];
        acceleration=[device newAccelerationStructureWithSize:sizes.accelerationStructureSize];
        auto scratch=[device newBufferWithLength:sizes.buildScratchBufferSize options:MTLResourceStorageModePrivate];
        if(!acceleration || !scratch) throw runtime_error("Metal acceleration structure allocation failed");
        auto commands=[queue commandBuffer];
        auto enc=[commands accelerationStructureCommandEncoder];
        if(!enc) throw runtime_error("Metal acceleration encoder unavailable");
        [enc buildAccelerationStructure:acceleration descriptor:desc scratchBuffer:scratch scratchBufferOffset:0];
        [enc endEncoding];
        [commands commit];
        waitForGPU(commands);
    }
    void build(const std::vector<uint4>& triangles) {
        // Metal requires packed index triplets. The fourth word is a material ID.
        indexBuffer=allocate(triangles.size()*3*sizeof(unsigned));
        triangleCount=triangles.size();
        auto dst=static_cast<unsigned*>(indexBuffer.contents);
        for(auto& t:triangles) {
            *dst++=t.x; *dst++=t.y; *dst++=t.z;
        }
        rebuild();
    }
    void compile(const char* path,const Params& p) {
        NSError* error=nil;
        NSString* source=[NSString stringWithContentsOfFile:[NSString stringWithUTF8String:path]
                                                  encoding:NSUTF8StringEncoding error:&error];
        if(!source) throw runtime_error(error.localizedDescription.UTF8String ?: "cannot read Metal shader");
        auto options=[MTLCompileOptions new];
        options.languageVersion=MTLLanguageVersion3_1;
        options.fastMathEnabled=NO;
        options.preprocessorMacros=@{@"FF_GUIDE":@(int(p.guideCell>0)), @"FF_SSS":@(p.hasSSS),
                                     @"FF_LIGHTS":@(p.hasLights), @"FF_GLASS":@(int(p.glassMaterial>=0)),
                                     @"FF_FLAT":@(int(p.ew==1 && p.eh==1)), @"FF_MEDIUM":@(int(p.density!=0))};
        auto library=[device newLibraryWithSource:source options:options error:&error];
        if(!library) throw runtime_error(error.localizedDescription.UTF8String ?: "Metal shader compilation failed");
        auto kernel=[library newFunctionWithName:@"renderPath"];
        if(!kernel) throw runtime_error("missing Metal renderPath kernel");
        pipeline=[device newComputePipelineStateWithFunction:kernel error:&error];
        if(!pipeline) throw runtime_error(error.localizedDescription.UTF8String ?: "Metal pipeline failed");
        // Optional arguments must still be bound. Avoid aliasing writable guide storage.
        for(int i=2;i<15;i++) if(!buffers[i]) buffers[i]=allocate(16);
    }
    id<MTLCommandBuffer> dispatch(const Params& p) {
        @autoreleasepool {
            auto commands=[queue commandBuffer];
            auto enc=[commands computeCommandEncoder];
            if(!enc) throw runtime_error("Metal compute encoder unavailable");
            [enc setComputePipelineState:pipeline];
            [enc setBytes:&p length:sizeof(p) atIndex:0];
            [enc setAccelerationStructure:acceleration atBufferIndex:1];
            for(int i=2;i<15;i++) [enc setBuffer:buffers[i] offset:0 atIndex:i];
            NSUInteger w=pipeline.threadExecutionWidth;
            NSUInteger h=std::min<NSUInteger>(4,pipeline.maxTotalThreadsPerThreadgroup/w);
            [enc dispatchThreads:MTLSizeMake(p.width,p.height,1) threadsPerThreadgroup:MTLSizeMake(w,h,1)];
            [enc endEncoding];
            [commands commit];
            return commands;
        }
    }
};

static SceneState loadScene(Input& in, Params& p, Renderer& gpu, bool keepForDeltas) {
    SceneState state;
    if(in.integer()!=0x31544646) throw runtime_error("invalid scene magic");
    unsigned nv=in.integer(), nt=in.integer(), nm=in.integer(), nx=in.integer();
    if(p.glassMaterial < -1 || (p.glassMaterial>=0 && unsigned(p.glassMaterial)>=nm)) throw runtime_error("invalid glass material index");
    if(!nv || !nt || !nm || nx>in.left/8) throw runtime_error("invalid scene counts");
    state.nv=nv; state.nt=nt;
    p.nTriangles=nt;
    auto vertices=in.read<Vertex>(nv);
    for(auto& v:vertices)
        if(!std::isfinite(v.p.x)||!std::isfinite(v.p.y)||!std::isfinite(v.p.z)||!std::isfinite(v.n.x+v.n.y+v.n.z+v.uv.x+v.uv.y+v.color.x+v.color.y+v.color.z))
            throw runtime_error("invalid vertex");
    gpu.upload(2,vertices);
    auto tri=in.read<uint4>(nt);
    for(auto& q:tri) if(q.x>=nv||q.y>=nv||q.z>=nv||q.w>=nm) throw runtime_error("invalid triangle");
    gpu.upload(3,tri);
    gpu.build(tri);
    auto mats=in.read<Mat>(nm);
    bool emits=false;
    for(auto& m:mats){
        if(!(m.roughness>=0 && m.roughness<=1 && m.metallic>=0 && m.metallic<=1)) throw runtime_error("invalid material");
        float3 e=m.emission;
        if(!std::isfinite(e.x+e.y+e.z)||e.x<0||e.y<0||e.z<0) throw runtime_error("invalid emission");
        if(m.normalMap<-1 && (-(m.normalMap+2)&255)==0)p.hasSSS=1;
        emits |= e.x+e.y+e.z>0;
    }
    state.hasEmissive=emits;
    if(emits){
        std::vector<float> cdf;
        if(buildLightCdf(vertices,tri,mats,cdf)){
            p.hasLights=1;
            gpu.upload(12,cdf);
        }
    }
    if(keepForDeltas && emits){
        state.cpuVerts=std::move(vertices);
        state.cpuTris=std::move(tri);
        state.cpuMats=mats;
    } else {
        std::vector<Vertex>().swap(vertices);
        std::vector<uint4>().swap(tri);
    }
    for(auto& m:mats)
        for(int i:{unpackBaseMap(m.baseMap),unpackMrMap(m.mrMap),unpackEmissiveMap(m.mrMap),unpackNormalMap(m.normalMap)})
            if(i < -1 || (i>=0 && unsigned(i)>=nx)) throw runtime_error("invalid texture index");

    gpu.upload(4,mats);
    std::vector<TextureInfo> textures;
    std::vector<unsigned> pixels;
    for(unsigned i=0;i<nx;i++) {
        unsigned w=in.integer(),h=in.integer();
        if(!w || !h || size_t(w)*h>UINT_MAX-pixels.size()) throw runtime_error("invalid texture dimensions");
        textures.push_back({unsigned(pixels.size()),w,h});
        auto data=in.read<unsigned>(size_t(w)*h);
        pixels.insert(pixels.end(),data.begin(),data.end());
    }
    in.end();
    gpu.upload(13,textures);
    gpu.upload(14,pixels);
    printf("vertices=%u triangles=%u textures=%u\n",nv,nt,nx);
    return state;
}

template<class T> static T number(const char* s) {
    T n{};
    auto end=s+std::strlen(s);
    auto result=std::from_chars(s,end,n);
    if(result.ec!=std::errc{} || result.ptr!=end || !std::isfinite(double(n)))
        throw runtime_error(std::string("invalid number: ")+s);
    return n;
}

// libc++ floating-point from_chars isn't available on every deployment target.
template<> float number<float>(const char* s) {
    char* end=nullptr;
    float n=std::strtof(s,&end);
    if(end==s || *end || !std::isfinite(n)) throw runtime_error(std::string("invalid float: ")+s);
    return n;
}

static float3 make_float3(float x,float y,float z) { return {x,y,z}; }

static int render(int argc,char** argv) {
    auto start=Clock::now();
    if(argc!=11 && argc!=23) throw runtime_error("usage: worker-metal kernel.metal scene.fft sky.bin cameras.bin outDir width height spp depth seed [glassMaterial ior density albedoR albedoG albedoB lowerX lowerY lowerZ upperX upperY upperZ]");
    Params p={};
    p.width=number<int>(argv[6]); p.height=number<int>(argv[7]);
    p.spp=number<int>(argv[8]); p.depth=number<int>(argv[9]);
    int seed=number<int>(argv[10]);
    p.glassMaterial=-1;
    p.ior=1.5f;
    p.albedo=make_float3(1,1,1);
    p.lower=make_float3(-1,-1,-1);
    p.upper=make_float3(1,1,1);
    if(argc==23) {
        p.glassMaterial=number<int>(argv[11]);
        p.ior=number<float>(argv[12]);
        p.density=number<float>(argv[13]);
        auto vec=[&](int i){ return make_float3(number<float>(argv[i]),number<float>(argv[i+1]),number<float>(argv[i+2])); };
        p.albedo=vec(14); p.lower=vec(17); p.upper=vec(20);
        if(p.ior<=1 || p.density<0 || p.albedo.x<0 || p.albedo.x>1 || p.albedo.y<0 || p.albedo.y>1 ||
           p.albedo.z<0 || p.albedo.z>1 || p.lower.x>=p.upper.x || p.lower.y>=p.upper.y || p.lower.z>=p.upper.z)
            throw runtime_error("invalid glass IOR or medium parameters");
    }
    if(std::getenv("FORMFRAME_PT_HAZE")) p.density=-p.density;
    if(const char* nearClip=std::getenv("FORMFRAME_PT_NEAR")){
        p.nearClip=number<float>(nearClip);
        if(p.nearClip<0)throw runtime_error("invalid near clip");
    }
    if(p.width<1 || p.height<1 || uint64_t(p.width)*p.height>(1u<<30) || p.spp<1 || p.depth<1)
        throw runtime_error("invalid render dimensions or samples");
    p.focusDist=1.f;
    p.lensRadius=0.f;
    Input scene(argv[2]), sky(argv[3]), frames(argv[4]);
    unsigned nCams=frames.integer();
    if(!nCams) throw runtime_error("no cameras");
    auto cameras=frames.read<Camera>(nCams);
    std::vector<float2> dof(nCams,{1.f,0.f});
    if(frames.left==size_t(nCams)*sizeof(float2)) dof=frames.read<float2>(nCams);
    frames.end();
    for(auto d:dof)
        if(!std::isfinite(d.x)||!std::isfinite(d.y)||d.y<0.f||(d.y>0.f&&d.x<=0.f))
            throw runtime_error("invalid camera DOF parameters");
    const char* deltaPrefix=std::getenv("FORMFRAME_PT_VERT_DELTAS");
    fs::path out(argv[5]);
    fs::create_directories(out);

    Renderer gpu;
    // Two six-bit blocks cover the low 12 bits. Higher bits stay in sampler.h.
    unsigned sobol[128][64]={};
    for(unsigned row=0;row<128;++row)
        for(int bit=0;bit<6;++bit)
            if(row & (1u<<bit))
                for(int dim=0;dim<64;++dim)
                    sobol[row][dim]^=directions[dim][bit+6*(row>>6)];

    gpu.buffers[5]=gpu.allocate(sizeof(energyTable),energyTable);
    gpu.buffers[6]=gpu.allocate(sizeof(sobol),sobol);
    auto state=loadScene(scene,p,gpu,deltaPrefix!=nullptr);
    p.ew=sky.integer(); p.eh=sky.integer();
    if(p.ew<1||p.eh<1||size_t(p.ew)*p.eh>INT_MAX) throw runtime_error("invalid sky dimensions");
    gpu.upload(7,sky.read<float3>(size_t(p.ew)*p.eh));
    auto skyMass=sky.read<float>(size_t(p.ew)*p.eh);
    float prev=0.f;
    for(float mass:skyMass){
        if(!(mass>=prev && mass<=1.f)) throw runtime_error("invalid sky CDF");
        prev=mass;
    }
    if(prev!=1.f) throw runtime_error("sky CDF must end at one");
    gpu.upload(8,skyMass);
    sky.end();
    size_t size=size_t(p.width)*p.height*sizeof(float3);
    p.writeDepth=std::getenv("FORMFRAME_PT_DEPTH")!=nullptr;
    size_t depthBytes=p.writeDepth?size_t(p.width)*p.height*sizeof(float):0;

    gpu.buffers[10]=gpu.allocate(size+depthBytes);
    id<MTLBuffer> spare=nil;
    if(cameras.size()>1) spare=gpu.allocate(size+depthBytes);
    if(const char* cell=std::getenv("FORMFRAME_PT_GUIDE_CELL")){
        p.guideCell=number<float>(cell);
        if(p.guideCell<=0)throw runtime_error("guide cell width must be positive");
        gpu.buffers[11]=gpu.allocate(65536*8*sizeof(float));
        std::memset(gpu.buffers[11].contents,0,gpu.buffers[11].length);
    }
    // Inverse CDF matches the sampler's 24-bit uniform variates.
    constexpr int levels=1<<24;
    if((p.ew!=1 || p.eh!=1) && !std::getenv("FORMFRAME_PT_SKY_SEARCH")){
        gpu.buffers[9]=[gpu.device newBufferWithLength:levels*sizeof(int) options:MTLResourceStorageModeShared];
        if(gpu.buffers[9]){
            int* inv=static_cast<int*>(gpu.buffers[9].contents);
            int index=0;
            for(int i=0;i<levels;++i){
                while(skyMass[index]<=float(i)/levels) ++index;
                inv[i]=index;
            }
            p.hasInverse=1;
        }
    }
    gpu.compile(argv[1],p);
    printf("sky_lookup=%s emitters=%s setup_s=%.6f\n",p.hasInverse?"inverse24":"binary",p.hasLights?"active":"none",seconds(start));
    if(p.guideCell>0){
        p.pilot=1;
        p.batch=2;
        for(size_t k=0;k<std::min(size_t(3),cameras.size());++k){
            size_t idx=(cameras.size()-1)*k/2;
            p.camera=cameras[idx];
            p.focusDist=dof[idx].x;
            p.lensRadius=dof[idx].y;
            p.seed=int(unsigned(seed)^0x85ebca77u^unsigned(k));
            waitForGPU(gpu.dispatch(p));
        }
        p.pilot=0;
    }
    const char *first=std::getenv("FORMFRAME_PT_FIRST"), *step=std::getenv("FORMFRAME_PT_STEP");
    unsigned startFrame=first?number<unsigned>(first):0u, stride=step?number<unsigned>(step):1u;
    std::future<void> writer;
    const bool hold=!deltaPrefix && std::getenv("FORMFRAME_PT_HOLD")!=nullptr;
    auto publish=[&](size_t i){
        if(writer.valid()){ writer.get(); printf("ready=%zu\n",i); fflush(stdout); }
    };
    for(size_t i=0;i<cameras.size();i++){
        if(hold && i && std::memcmp(&cameras[i],&cameras[i-1],sizeof(Camera))==0 &&
           dof[i].x==dof[i-1].x && dof[i].y==dof[i-1].y){
            publish(i-1);
            printf("hold=%zu\n",i); fflush(stdout);
            continue;
        }
        auto frame=Clock::now();
        if(deltaPrefix && i>0){
            char suffix[16];
            snprintf(suffix,sizeof(suffix),".%04zu.verts",i);
            Input d(std::string(deltaPrefix)+suffix);
            if(d.integer()!=0x31565450u) throw runtime_error("invalid vertex delta magic");
            unsigned spanCount=d.integer();
            bool touchedEmissive=false;
            std::vector<std::pair<unsigned,unsigned>> spans;
            spans.reserve(spanCount);
            Vertex* dst=static_cast<Vertex*>(gpu.buffers[2].contents);
            for(unsigned s=0;s<spanCount;++s){
                unsigned vStart=d.integer(), vCount=d.integer();
                if(vStart>state.nv || vCount>state.nv-vStart) throw runtime_error("vertex delta out of range");
                auto verts=d.read<Vertex>(vCount);
                for(auto& v:verts)
                    if(!std::isfinite(v.p.x)||!std::isfinite(v.p.y)||!std::isfinite(v.p.z)||!std::isfinite(v.n.x+v.n.y+v.n.z+v.uv.x+v.uv.y+v.color.x+v.color.y+v.color.z))
                        throw runtime_error("invalid delta vertex");
                if(vCount){
                    std::memcpy(dst+vStart,verts.data(),size_t(vCount)*sizeof(Vertex));
                    if(p.hasLights && state.hasEmissive){
                        std::memcpy(state.cpuVerts.data()+vStart,verts.data(),size_t(vCount)*sizeof(Vertex));
                        spans.push_back({vStart,vStart+vCount});
                    }
                }
            }
            d.end();
            if(!spans.empty()){
                for(const auto& q:state.cpuTris){
                    const float3 e=state.cpuMats[q.w].emission;
                    if(!(e.x+e.y+e.z>0.f)) continue;
                    for(auto [lo,hi]:spans){
                        if((q.x>=lo&&q.x<hi)||(q.y>=lo&&q.y<hi)||(q.z>=lo&&q.z<hi)){
                            touchedEmissive=true;
                            break;
                        }
                    }
                    if(touchedEmissive) break;
                }
            }
            if(spanCount) gpu.rebuild();
            if(touchedEmissive){
                std::vector<float> cdf;
                if(buildLightCdf(state.cpuVerts,state.cpuTris,state.cpuMats,cdf))
                    std::memcpy(gpu.buffers[12].contents,cdf.data(),cdf.size()*sizeof(float));
            }
            printf("delta_frame=%zu spans=%u\n",i,spanCount);
        }
        p.camera=cameras[i];
        p.focusDist=dof[i].x;
        p.lensRadius=dof[i].y;
        p.seed=int(unsigned(seed)+startFrame+unsigned(i)*stride);
        // One tracked queue preserves accumulation order. setBytes snapshots p.
        // Submit the next batch before retiring the previous one (at most two live).
        id<MTLCommandBuffer> previous=nil;
        double gpuSeconds=0;
        unsigned batches=0;
        auto retire=[&] {
            if(!previous) return;
            waitForGPU(previous);
            gpuSeconds+=previous.GPUEndTime-previous.GPUStartTime;
        };
        for(p.sampleStart=0;p.sampleStart<p.spp;p.sampleStart+=p.batch){
            // Keep large frames responsive without changing sample count or order.
            p.batch=std::min(p.spp-p.sampleStart,std::clamp(4194304/(p.width*p.height),1,16));
            auto current=gpu.dispatch(p);
            retire();
            previous=current;
            ++batches;
        }
        retire(); // Every batch must succeed before publishing a frame.
        publish(i-1);
        // The last writer is done. Keep this frame alive in the new writer
        // and render directly into the other shared buffer.
        id<MTLBuffer> pixels=gpu.buffers[10];
        if(spare){
            gpu.buffers[10]=spare;
            spare=pixels;
        }
        double trace=seconds(frame);
        char filename[32];
        snprintf(filename,sizeof(filename),"%04zu.raw",i);
        writer=std::async(std::launch::async,[pixels,size,depthBytes,path=out/filename](){
            std::ofstream file(path,std::ios::binary);
            auto data=static_cast<const char*>(pixels.contents);
            file.write(data,size);
            file.close();
            if(!file) throw runtime_error("failed to write raw frame");
            if(depthBytes){
                file.open(fs::path(path).replace_extension(".depth"),std::ios::binary);
                file.write(data+size,depthBytes);
                file.close();
                if(!file) throw runtime_error("failed to write depth frame");
            }
        });
        printf("frame=%zu render_readback_s=%.6f frame_s=%.6f batches=%u gpu_s=%.6f\n",i,trace,seconds(frame),batches,gpuSeconds);
        fflush(stdout);
    }
    publish(cameras.size()-1);

    printf("total_s=%.6f\n",seconds(start));
    return 0;
}

int main(int argc,char** argv) {
    @autoreleasepool {
        try {
            return render(argc,argv);
        } catch(const std::exception& e) {
            fprintf(stderr,"pathtrace: %s\n",e.what());
            return 1;
        }
    }
}
