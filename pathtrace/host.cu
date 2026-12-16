#include "common.h"
#define FF_HOST_TABLES
#include "directions.h"
#include <optix_function_table_definition.h>
#include <optix_stubs.h>
#include <optix_stack_size.h>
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
static void check(cudaError_t e) {
    if(e!=cudaSuccess) throw runtime_error(cudaGetErrorString(e));
}
static void check(OptixResult e) {
    if(e!=OPTIX_SUCCESS) throw runtime_error(optixGetErrorName(e));
}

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
template<class T> T* upload(const std::vector<T>& v) {
    if(v.empty()) return nullptr;
    T* d=nullptr;
    size_t n=v.size()*sizeof(T);
    check(cudaMalloc(&d,n));
    check(cudaMemcpy(d,v.data(),n,cudaMemcpyHostToDevice));
    return d;
}
template<class T, size_t Rows, size_t Cols>
static auto uploadTable(const T (&table)[Rows][Cols]) -> const T (*)[Cols] {
    T (*device)[Cols]=nullptr;
    check(cudaMalloc(&device,sizeof(table)));
    check(cudaMemcpy(device,table,sizeof(table),cudaMemcpyHostToDevice));
    return device;
}
static CUdeviceptr allocate(size_t bytes) {
    void *p=nullptr;
    check(cudaMalloc(&p,bytes));
    return CUdeviceptr(p);
}

// One worker owns one scene for the sequence. Its CUDA context is released at process exit.
static void loadScene(Input& in, Params& p, OptixDeviceContext ctx) {
    if(in.integer()!=0x31544646) throw runtime_error("invalid scene magic");
    unsigned nv=in.integer(), nt=in.integer(), nm=in.integer(), nx=in.integer();
    if(p.glassMaterial < -1 || (p.glassMaterial>=0 && unsigned(p.glassMaterial)>=nm)) throw runtime_error("invalid glass material index");
    if(!nv || !nt || !nm || nx>in.left/8) throw runtime_error("invalid scene counts");
    p.nTriangles=nt;
    p.lightCdf=nullptr;
    auto vertices=in.read<Vertex>(nv);
    for(auto& v:vertices)
        if(!std::isfinite(v.p.x)||!std::isfinite(v.p.y)||!std::isfinite(v.p.z)||!std::isfinite(v.n.x+v.n.y+v.n.z+v.uv.x+v.uv.y+v.color.x+v.color.y+v.color.z))
            throw runtime_error("invalid vertex");
    p.vertices=upload(vertices);
    auto tri=in.read<uint4>(nt);
    for(auto& q:tri) if(q.x>=nv||q.y>=nv||q.z>=nv||q.w>=nm) throw runtime_error("invalid triangle");
    p.triangles=upload(tri);
    auto mats=in.read<Mat>(nm);
    bool emits=false;
    for(auto& m:mats){
        if(!(m.roughness>=0 && m.roughness<=1 && m.metallic>=0 && m.metallic<=1)) throw runtime_error("invalid material");
        float3 e=m.emission;
        if(!std::isfinite(e.x+e.y+e.z)||e.x<0||e.y<0||e.z<0) throw runtime_error("invalid emission");
        if(m.normalMap<-1 && (-(m.normalMap+2)&255)==0)p.hasSSS=1;
        emits |= e.x+e.y+e.z>0;
    }
    if(emits){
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
            std::vector<float> cdf(nt);
            for(unsigned i=0;i<nt;i++) cdf[i]=float(sums[i]/sum);
            p.lightCdf=upload(cdf);
        }
    }
    std::vector<Vertex>().swap(vertices);
    std::vector<uint4>().swap(tri);
    for(auto& m:mats)
        for(int i:{m.baseMap,m.mrMap,m.normalMap < -1 ? -(m.normalMap+2)/256-1 : m.normalMap})
            if(i < -1 || (i>=0 && unsigned(i)>=nx)) throw runtime_error("invalid texture index");
    // Each color view decodes sRGB before bilinear filtering. Keep the raw
    // handle for packed scalar data even when an image serves both roles.
    if(nx>unsigned(INT_MAX)/2) throw runtime_error("too many textures");
    std::vector<bool> color(nx,false);
    for(auto& m:mats) if(m.baseMap>=0) {
        color[m.baseMap]=true;
        m.baseMap+=int(nx);
    }
    p.materials=upload(mats);
    OptixBuildInput input={};
    input.type=OPTIX_BUILD_INPUT_TYPE_TRIANGLES;
    auto& a=input.triangleArray;
    CUdeviceptr vertex=CUdeviceptr(p.vertices);
    a.vertexBuffers=&vertex;
    a.vertexFormat=OPTIX_VERTEX_FORMAT_FLOAT3;
    a.numVertices=nv;
    a.vertexStrideInBytes=sizeof(Vertex);
    a.indexBuffer=CUdeviceptr(p.triangles);
    a.indexFormat=OPTIX_INDICES_FORMAT_UNSIGNED_INT3;
    a.numIndexTriplets=nt;
    a.indexStrideInBytes=sizeof(uint4);
    unsigned flags=OPTIX_GEOMETRY_FLAG_DISABLE_ANYHIT;
    a.flags=&flags;
    a.numSbtRecords=1;
    OptixAccelBuildOptions opts={};
    opts.buildFlags=OPTIX_BUILD_FLAG_ALLOW_COMPACTION | OPTIX_BUILD_FLAG_PREFER_FAST_TRACE;
    opts.operation=OPTIX_BUILD_OPERATION_BUILD;
    OptixAccelBufferSizes sizes={};
    check(optixAccelComputeMemoryUsage(ctx,&opts,&input,1,&sizes));
    auto scratch=allocate(sizes.tempSizeInBytes),gas=allocate(sizes.outputSizeInBytes);
    OptixAccelEmitDesc emit={};
    emit.type=OPTIX_PROPERTY_TYPE_COMPACTED_SIZE;
    emit.result=allocate(sizeof(uint64_t));
    check(optixAccelBuild(ctx,0,&opts,&input,1,scratch,sizes.tempSizeInBytes,gas,sizes.outputSizeInBytes,&p.gas,&emit,1));
    uint64_t bytes=0;
    check(cudaMemcpy(&bytes,(void*)emit.result,sizeof(bytes),cudaMemcpyDeviceToHost));
    check(cudaFree((void*)scratch));
    check(cudaFree((void*)emit.result));
    if(bytes && bytes<sizes.outputSizeInBytes){
        auto compact=allocate(bytes);
        check(optixAccelCompact(ctx,0,p.gas,compact,bytes,&p.gas));
        check(cudaFree((void*)gas));
    }
    std::vector<cudaTextureObject_t> textures(2*nx);
    for(unsigned i=0;i<nx;i++) {
        unsigned w=in.integer(),h=in.integer();
        if(!w||!h) throw runtime_error("empty texture");
        auto data=in.read<uchar4>(size_t(w)*h);
        auto format=cudaCreateChannelDesc<uchar4>();
        cudaArray_t array;
        check(cudaMallocArray(&array,&format,w,h));
        check(cudaMemcpy2DToArray(array,0,0,data.data(),size_t(w)*4,size_t(w)*4,h,cudaMemcpyHostToDevice));
        cudaResourceDesc resource={};
        resource.resType=cudaResourceTypeArray;
        resource.res.array.array=array;
        cudaTextureDesc tex={};
        tex.addressMode[0]=tex.addressMode[1]=cudaAddressModeWrap;
        tex.filterMode=cudaFilterModeLinear;
        tex.readMode=cudaReadModeNormalizedFloat;
        tex.normalizedCoords=1;
        check(cudaCreateTextureObject(&textures[i],&resource,&tex,nullptr));
        if(color[i]) {
            tex.sRGB=1;
            check(cudaCreateTextureObject(&textures[nx+i],&resource,&tex,nullptr));
        }
    }
    in.end();
    p.textures=upload(textures);
    printf("vertices=%u triangles=%u textures=%u gas_bytes=%llu\n",nv,nt,nx,(unsigned long long)bytes);
}
struct alignas(OPTIX_SBT_RECORD_ALIGNMENT) Record { char header[OPTIX_SBT_RECORD_HEADER_SIZE]; };
static OptixPipeline makePipeline(OptixDeviceContext ctx,Input& ptx,OptixShaderBindingTable& sbt,const Params& p) {
    auto code=ptx.read<char>(ptx.left);
    OptixModuleCompileOptions mod={};
    std::vector<OptixModuleCompileBoundValueEntry> fields;
    if(!std::getenv("FORMFRAME_PT_GUIDE_CELL")){
        fields.push_back({offsetof(Params,guide),sizeof(p.guide),&p.guide,"guide"});
        fields.push_back({offsetof(Params,pilot),sizeof(p.pilot),&p.pilot,"pilot"});
    }
    fields.push_back({offsetof(Params,density),sizeof(p.density),&p.density,"density"});
    fields.push_back({offsetof(Params,hasSSS),sizeof(p.hasSSS),&p.hasSSS,"subsurface"});
    if(p.glassMaterial<0)fields.push_back({offsetof(Params,glassMaterial),sizeof(p.glassMaterial),&p.glassMaterial,"glass"});
    if(!p.lightCdf)fields.push_back({offsetof(Params,lightCdf),sizeof(p.lightCdf),&p.lightCdf,"no emitters"});
    fields.push_back({offsetof(Params,flatSky),sizeof(p.flatSky),&p.flatSky,"constant sky"});
    fields.push_back({offsetof(Params,writeDepth),sizeof(p.writeDepth),&p.writeDepth,"depth output"});
    mod.boundValues=fields.empty()?nullptr:fields.data();
    mod.numBoundValues=unsigned(fields.size());
    OptixPipelineCompileOptions cfg={};
    cfg.traversableGraphFlags=OPTIX_TRAVERSABLE_GRAPH_FLAG_ALLOW_SINGLE_GAS;
    cfg.numPayloadValues=3;
    cfg.numAttributeValues=2;
    cfg.pipelineLaunchParamsVariableName="params";
    cfg.usesPrimitiveTypeFlags=OPTIX_PRIMITIVE_TYPE_FLAGS_TRIANGLE;
    OptixModule module;
    check(optixModuleCreate(ctx,&mod,&cfg,code.data(),code.size(),nullptr,nullptr,&module));
    OptixProgramGroupDesc d[3]={};
    d[0].kind=OPTIX_PROGRAM_GROUP_KIND_RAYGEN;
    d[0].raygen.module=module;
    d[0].raygen.entryFunctionName="__raygen__main";
    d[1].kind=OPTIX_PROGRAM_GROUP_KIND_MISS;
    d[1].miss.module=module;
    d[1].miss.entryFunctionName="__miss__main";
    d[2].kind=OPTIX_PROGRAM_GROUP_KIND_HITGROUP;
    d[2].hitgroup.moduleCH=module;
    d[2].hitgroup.entryFunctionNameCH="__closesthit__main";
    OptixProgramGroupOptions groupOpts={};
    OptixProgramGroup groups[3]={};
    check(optixProgramGroupCreate(ctx,d,3,&groupOpts,nullptr,nullptr,groups));
    OptixPipelineLinkOptions linkOpts={};
    linkOpts.maxTraceDepth=1;
    OptixPipeline pipeline;
    check(optixPipelineCreate(ctx,&cfg,&linkOpts,groups,3,nullptr,nullptr,&pipeline));
    OptixStackSizes stack={};
    std::vector<Record> records(3);
    for(int i=0;i<3;i++) {
        check(optixUtilAccumulateStackSizes(groups[i],&stack,pipeline));
        check(optixSbtRecordPackHeader(groups[i],&records[i]));
    }
    unsigned a,b,c;
    check(optixUtilComputeStackSizes(&stack,1,0,0,&a,&b,&c));
    check(optixPipelineSetStackSize(pipeline,a,b,c,1));
    auto base=upload(records);
    sbt.raygenRecord=CUdeviceptr(base);
    sbt.missRecordBase=CUdeviceptr(base+1);
    sbt.hitgroupRecordBase=CUdeviceptr(base+2);
    sbt.missRecordCount=sbt.hitgroupRecordCount=1;
    sbt.missRecordStrideInBytes=sbt.hitgroupRecordStrideInBytes=sizeof(Record);
    for(auto g:groups) check(optixProgramGroupDestroy(g));
    check(optixModuleDestroy(module));
    return pipeline;
}
static void logOptix(unsigned,const char* tag,const char* msg,void*) { fprintf(stderr,"%s %s\n",tag,msg); }

template<class T> static T number(const char* s) {
    T n{};
    auto end=s+std::strlen(s);
    auto result=std::from_chars(s,end,n);
    if(result.ec!=std::errc{} || result.ptr!=end || !std::isfinite(double(n)))
        throw runtime_error(std::string("invalid number: ")+s);
    return n;
}

int main(int argc,char** argv) try {
    auto start=Clock::now();
    if(argc!=11 && argc!=23) throw runtime_error("usage: host device.ptx scene.fft sky.bin cameras.bin outDir width height spp depth seed [glassMaterial ior density albedoR albedoG albedoB lowerX lowerY lowerZ upperX upperY upperZ]");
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
    Input scene(argv[2]), sky(argv[3]), frames(argv[4]), ptx(argv[1]);
    auto cameras=frames.read<Camera>(frames.integer());
    frames.end();
    if(cameras.empty()) throw runtime_error("no cameras");
    fs::path out(argv[5]);
    fs::create_directories(out);
    check(cudaFree(nullptr));
    // Two six-bit blocks cover the low 12 bits. Higher bits stay in sampler.h.
    unsigned sobol[128][64]={};
    for(unsigned row=0;row<128;++row)
        for(int bit=0;bit<6;++bit)
            if(row & (1u<<bit))
                for(int dim=0;dim<64;++dim)
                    sobol[row][dim]^=directions[dim][bit+6*(row>>6)];
    p.energy=uploadTable(energyTable);
    p.sobol=uploadTable(sobol);
    check(optixInit());
    OptixDeviceContext ctx;
    OptixDeviceContextOptions opts={};
    opts.logCallbackFunction=logOptix;
    opts.logCallbackLevel=2;
    check(optixDeviceContextCreate(nullptr,&opts,&ctx));
    OptixShaderBindingTable sbt={};

    auto loaded=Clock::now();
    loadScene(scene,p,ctx);
    p.ew=sky.integer(); p.eh=sky.integer();
    if(p.ew<1||p.eh<1||size_t(p.ew)*p.eh>INT_MAX) throw runtime_error("invalid sky dimensions");
    p.env=upload(sky.read<float3>(size_t(p.ew)*p.eh));
    auto skyMass=sky.read<float>(size_t(p.ew)*p.eh);
    float prev=0.f;
    for(float mass:skyMass){
        if(!(mass>=prev && mass<=1.f)) throw runtime_error("invalid sky CDF");
        prev=mass;
    }
    if(prev!=1.f) throw runtime_error("sky CDF must end at one");
    p.cdf=upload(skyMass);
    sky.end();
    size_t size=size_t(p.width)*p.height*sizeof(float3);
    p.writeDepth=std::getenv("FORMFRAME_PT_DEPTH")!=nullptr;
    size_t depthBytes=p.writeDepth?size_t(p.width)*p.height*sizeof(float):0;
    p.flatSky=p.ew==1 && p.eh==1;
    auto pipeline=makePipeline(ctx,ptx,sbt,p);
    auto params=allocate(sizeof(Params));
    p.pixels=(float3*)allocate(size+depthBytes);
    float3 *cpu;
    check(cudaMallocHost(&cpu,size+depthBytes));
    if(const char* cell=std::getenv("FORMFRAME_PT_GUIDE_CELL")){
        p.guideCell=number<float>(cell);
        if(p.guideCell<=0)throw runtime_error("guide cell width must be positive");
        size_t bytes=65536*8*sizeof(float);
        p.guide=(float*)allocate(bytes);
        check(cudaMemset(p.guide,0,bytes));
    }
    // rnd() returns exactly one of 2^24 equally spaced floats. Ties advance
    // past every equal CDF entry, exactly as in the original upper-bound search.
    constexpr int levels=1<<24;
    if(!p.flatSky && !std::getenv("FORMFRAME_PT_SKY_SEARCH")){
        std::vector<int> inv;
        try { inv.resize(levels); } catch(const std::bad_alloc&) {}
        if(!inv.empty()){
            auto status=cudaMalloc(&p.inverse,levels*sizeof(int));
            if(status==cudaErrorMemoryAllocation){
                cudaGetLastError();
                p.inverse=nullptr;
            }else{
                check(status);
                int index=0;
                for(int i=0;i<levels;++i){
                    float u=float(i)/levels;
                    while(skyMass[index]<=u) ++index;
                    inv[i]=index;
                }
                check(cudaMemcpy(p.inverse,inv.data(),levels*sizeof(int),cudaMemcpyHostToDevice));
            }
        }
    }
    size_t freeBytes,total;
    check(cudaMemGetInfo(&freeBytes,&total));
    printf("sky_lookup=%s emitters=%s\n",p.inverse?"inverse24":"binary",p.lightCdf?"active":"none");
    printf("pre_scene_s=%.6f setup_s=%.6f free_bytes=%zu\n",std::chrono::duration<double>(loaded-start).count(),seconds(loaded),freeBytes);
    if(p.guide){
        p.pilot=1;
        p.batch=2;
        for(size_t k=0;k<std::min(size_t(3),cameras.size());++k){
            p.camera=cameras[(cameras.size()-1)*k/2];
            p.seed=int(unsigned(seed)^0x85ebca77u^unsigned(k));
            check(cudaMemcpy((void*)params,&p,sizeof(p),cudaMemcpyHostToDevice));
            check(optixLaunch(pipeline,0,params,sizeof(p),&sbt,p.width,p.height,1));
        }
        check(cudaDeviceSynchronize());
        p.pilot=0;
    }
    const char *first=std::getenv("FORMFRAME_PT_FIRST"), *step=std::getenv("FORMFRAME_PT_STEP");
    unsigned startFrame=first?number<unsigned>(first):0u, stride=step?number<unsigned>(step):1u;
    std::future<void> writer;
    const bool hold=std::getenv("FORMFRAME_PT_HOLD")!=nullptr;
    auto publish=[&](size_t i){
        if(writer.valid()){ writer.get(); printf("ready=%zu\n",i); fflush(stdout); }
    };
    for(size_t i=0;i<cameras.size();i++){
        if(hold && i && std::memcmp(&cameras[i],&cameras[i-1],sizeof(Camera))==0){
            publish(i-1);
            printf("hold=%zu\n",i); fflush(stdout);
            continue;
        }
        auto frame=Clock::now();
        p.camera=cameras[i];
        p.seed=int(unsigned(seed)+startFrame+unsigned(i)*stride);
        for(p.sampleStart=0;p.sampleStart<p.spp;p.sampleStart+=p.batch){
            // Bound kernel duration under WDDM. Preserve all samples and their order.
            p.batch=std::min(32,p.spp-p.sampleStart);
            check(cudaMemcpy((void*)params,&p,sizeof(p),cudaMemcpyHostToDevice));
            check(optixLaunch(pipeline,0,params,sizeof(p),&sbt,p.width,p.height,1));
        }
        // The previous frame can write during tracing but must release the pinned
        // buffer before this frame takes it. Propagate any I/O error on get().
        publish(i-1);
        check(cudaMemcpy(cpu,p.pixels,size+depthBytes,cudaMemcpyDeviceToHost));
        double trace=seconds(frame);
        char filename[32];
        snprintf(filename,sizeof(filename),"%04zu.raw",i);
        writer=std::async(std::launch::async,[cpu,size,depthBytes,path=out/filename](){
            std::ofstream file(path,std::ios::binary);
            auto data=reinterpret_cast<const char*>(cpu);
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
        printf("frame=%zu render_readback_s=%.6f frame_s=%.6f\n",i,trace,seconds(frame));
        fflush(stdout);
    }
    publish(cameras.size()-1);
    check(cudaFreeHost(cpu));
    check(optixPipelineDestroy(pipeline));
    check(optixDeviceContextDestroy(ctx));
    printf("total_s=%.6f\n",seconds(start));
    return 0;
} catch(const std::exception& e) {
    size_t freeBytes=0,total=0;
    cudaMemGetInfo(&freeBytes,&total);
    fprintf(stderr,"pathtrace: %s (GPU free %zu of %zu bytes)\n",e.what(),freeBytes,total);
    return 1;
}
