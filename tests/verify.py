"""Windows integration check using only Python's standard library, ffmpeg and ffprobe."""
import argparse
import base64
import concurrent.futures
from decimal import Decimal
import hashlib
import json
import math
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import time
import threading
import os
import uuid
import queue
import ctypes
if os.name == "nt":
    from ctypes import wintypes
import zlib

SUITES = ("core", "wave1", "wave2", "wave3", "wave4", "wave5", "wave6", "wave7_async_parallel", "wave8_cues_camera_beats", "wave9_silhouette_fit", "wave10_calibrate_and_quad_silhouette", "wave11_part_silhouette_and_ik", "wave12_skeleton_free_silhouette", "wave13", "visibility", "phase1_lighting", "wave14_parallel_concurrency", "wave15_perf_and_scale", "wave16_vfx_and_cutscene_edit")


def fixture(folder):
    binary = bytearray()
    accessors, views = [], []

    def accessor(fmt, kind, component, rows):
        while len(binary) % 4:
            binary.append(0)
        start = len(binary)
        for row in rows:
            binary.extend(struct.pack("<" + fmt, *row))
        views.append(dict(buffer=0, byteOffset=start, byteLength=len(binary) - start))
        accessors.append(dict(bufferView=len(views)-1, componentType=component, type=kind, count=len(rows)))
        return len(accessors)-1

    pos = accessor("3f", "VEC3", 5126, [(-.3, 2, 0), (0, .6, 0), (.3, 2, 0)])
    joints = accessor("4B", "VEC4", 5121, [(0,0,0,0),(2,0,0,0),(0,0,0,0)])
    weights = accessor("4f", "VEC4", 5126, [(1,0,0,0)]*3)
    ibm = accessor("16f", "MAT4", 5126, [[1,0,0,0,0,1,0,0,0,0,1,0,0,-y,-z,1] for y,z in [(2,0),(1,.3),(0,0)]])
    times = accessor("f", "SCALAR", 5126, [(0,), (1,)])
    curve = accessor("3f", "VEC3", 5126, [(0,0,0),(0,2,0),(2,0,0),(0,0,0),(1,2,0),(0,0,0)])
    # Duplicate and unnamed joints require index selection. The mesh uses a separate root.
    doc = dict(asset=dict(version="2.0"), scene=0, scenes=[dict(nodes=[0,3])],
               nodes=[dict(name="rig:桁",children=[1],translation=[0,2,0]),
                      dict(name="joint",children=[2],translation=[0,-1,.3]),
                      dict(name="joint",translation=[0,-1,-.3]),dict(mesh=0,skin=0)],
               buffers=[dict(byteLength=len(binary),uri="part%201.bin")],bufferViews=views,accessors=accessors,
               meshes=[dict(primitives=[dict(attributes=dict(POSITION=pos,JOINTS_0=joints,WEIGHTS_0=weights))])],
               skins=[dict(joints=[0,1,2],inverseBindMatrices=ibm)],
               animations=[dict(samplers=[dict(input=times,output=curve,interpolation="CUBICSPLINE")],channels=[dict(sampler=0,target=dict(node=0,path="translation"))])])
    (folder/"part 1.bin").write_bytes(binary)
    (folder/"creature.gltf").write_text(json.dumps(doc),encoding="utf8")


def png(path):
    data=path.read_bytes()
    assert data[:8]==b"\x89PNG\r\n\x1a\n"
    i=8; blocks=b""
    while i<len(data):
        n,=struct.unpack_from(">I",data,i); k=data[i+4:i+8]; b=data[i+8:i+8+n]
        assert zlib.crc32(k+b)==struct.unpack_from(">I",data,i+8+n)[0]
        if k==b"IHDR": w,h=struct.unpack_from(">II",b)
        if k==b"IDAT": blocks+=b
        i+=12+n
    raw=zlib.decompress(blocks);assert len(raw)==h*(1+3*w)
    assert max(raw)>100
    return w,h


def fabric_fixture(folder):
    def chunk(k,data):
        return struct.pack(">I",len(data))+k+data+struct.pack(">I",zlib.crc32(k+data))
    tex=b"\x89PNG\r\n\x1a\n"+chunk(b"IHDR",struct.pack(">IIBBBBB",1,1,8,2,0,0,0))+chunk(b"IDAT",zlib.compress(bytes([0,255,0,0])))+chunk(b"IEND",b"")
    (folder/"fabric.png").write_bytes(tex)


def wave_one(folder, send):
    compact = send(dict(op="inspect", compact=True))
    assert "nodes" not in compact and compact["node_count"] == 4
    assert compact["skin_joint_count"] == 3 and compact["clips"][0]["duration_s"] == 1
    assert compact["mesh_nodes"][0]["tris"] == 1 and abs(compact["height"] - 1.4) < 1e-5
    passes = ["rgb", "alpha", "depth", "normal", "mask", "pose2d"]
    camera = dict(pos=[1.2, 1.7, 5], target=[0, 1, 0])
    shot = dict(op="shot", model="@actor", clip="#0", size=96, camera=camera,
                lighting="studio", shading="smooth", passes=passes)
    batch = dict(op="batch", root_dir="wave", actions=[dict(name="look", version="v1", steps=[
        dict(id="prop", op="make-model", script="prop = box(0.45, 1, 0.4)"),
        dict(id="actor", op="assemble", model="creature.gltf", hide_meshes=["#3"], attach=[
            dict(model="@prop", mode="rigid", parent_bone="#0", name="rigid"),
            dict(model="@prop", mode="weight_transfer", offset=[0, 1.2, 0], source_mesh="#3", name="coat")]),
        dict(shot, id="still", frame=0),
        dict(shot, id="seq", format="png_seq", start_frame=0, end_frame=1)])])
    steps = send(batch)["actions"][0]["steps"]
    assert all(s["status"] == "executed" for s in steps)
    assert all(s["status"] == "cached" for s in send(batch)["actions"][0]["steps"])
    rss=max(json.loads(Path(s["receipt"]).read_text())["resources"]["process_lifetime_peak_bytes"] for s in steps)
    assert rss<500_000_000
    print(f"Wave fixture daemon peak: {rss} bytes")
    receipt = json.loads(Path(steps[1]["receipt"]).read_text())
    assert receipt["product"] == steps[1]["product"]
    result = receipt["result"]
    assert result["primitives_hidden"] == 1 and result["primitives_added"] == 2
    assert result["mode_summary"] == {"rigid":1,"weight_transfer":1}
    data = Path(receipt["product"]).read_bytes()
    n, = struct.unpack_from("<I", data, 12)
    doc = json.loads(data[20:20+n])
    assert "mesh" not in doc["nodes"][3] and len(doc["animations"]) == 1
    for node in doc["nodes"]:
        assert all(node[k] is not None for k in ("camera","skin","children") if k in node),node
    for mesh in doc["meshes"]:
        for prim in mesh["primitives"]:
            assert all(prim[k] is not None for k in ("indices","material","targets") if k in prim),prim
    coat = next(node for node in doc["nodes"] if node.get("name","").startswith("coat/"))
    attrs = doc["meshes"][coat["mesh"]]["primitives"][0]["attributes"]
    assert coat["skin"] == 0
    def rows(attr, fmt):
        acc = doc["accessors"][attrs[attr]]
        view = doc["bufferViews"][acc["bufferView"]]
        return list(struct.iter_unpack(fmt, data[28+n+view["byteOffset"]:28+n+view["byteOffset"]+view["byteLength"]]))
    assert {r[0] for r in rows("JOINTS_0","<4H")} == {0,2}
    assert all(abs(sum(row)-1)<1e-6 for row in rows("WEIGHTS_0","<4f"))
    sampled = send(dict(op="sample", model=receipt["product"], clip="#0", frames=[0,15], bones=["rigid"]))
    assert abs(sampled[1]["rigid"][0]-sampled[0]["rigid"][0]-.75)<1e-6
    still = Path(steps[2]["product"])
    def pixels(path):
        assert png(path) == (96,96)
        data = path.read_bytes()
        i=8
        blocks=[]
        while i<len(data):
            n,=struct.unpack_from(">I",data,i)
            if data[i+4:i+8]==b"IDAT": blocks.append(data[i+8:i+8+n])
            i+=12+n
        raw=zlib.decompress(b"".join(blocks))
        return [raw[y*289+1+x*3:y*289+4+x*3] for y in range(96) for x in range(96)]
    black = bytes(3)
    alpha = pixels(still.with_stem("still_alpha"))
    visible = [p != black for p in alpha]
    assert 0 < sum(visible) < len(visible) and set(alpha)=={black,bytes([255]*3)}
    for name in ["normal","mask","depth"]:
        p=pixels(still.with_stem("still_"+name))
        assert [c != black for c in p] == visible and len(set(p))>=3, (name,len(set(p)))
    assert any(c != black for c in pixels(still.with_stem("still_pose2d")))
    seq=Path(steps[3]["product"])
    assert len(list(seq.glob("*.png"))) == 12
    import wave
    with wave.open(str(folder/"guide.wav"),"wb") as wav:
        wav.setparams((1,2,24000,0,"NONE",""))
        wav.writeframes(bytes(9600))
    movie=send(dict(shot, audio="guide.wav",audio_offset_s=0.02, model=receipt["product"], actors=[dict(model=steps[0]["product"],offset=[1,0,0])],
                    camera_keys=[dict(frame=0,**camera),dict(frame=2,pos=[1,1,5],target=[0,1,0])],
                    end_frame=2, output="wave.mp4", passes=["rgb","alpha"]))
    assert movie["frames"]==3
    def selected_ffmpeg():
        env_ff = os.environ.get("FORMFRAME_FFMPEG", "").strip()
        if env_ff:
            return env_ff
        exe = "ffmpeg.exe" if os.name == "nt" else "ffmpeg"
        candidates = []
        for d in os.environ.get("PATH", "").split(os.pathsep):
            if not d:
                continue
            p = Path(d) / exe
            if p.is_file():
                try:
                    out = subprocess.check_output(
                        [str(p), "-nostdin", "-hide_banner", "-encoders"],
                        stderr=subprocess.DEVNULL,
                    ).decode("utf8", "replace")
                except Exception:
                    out = ""
                encs = {row.split()[1] for row in out.splitlines() if len(row.split()) > 1}
                candidates.append((str(p), encs))
        for want in ("h264_nvenc", "libx264"):
            for path_s, encs in candidates:
                if want in encs:
                    return path_s
        return candidates[0][0] if candidates else "ffmpeg"

    encoders = subprocess.check_output([selected_ffmpeg(), "-nostdin", "-hide_banner", "-encoders"])
    avail_encoders = {row.split()[1] for row in encoders.splitlines() if len(row.split()) > 1}
    expected_encoder = next((e for e in ("libx264", "h264_mf") if e.encode() in avail_encoders), "mpeg4")
    expected_codec = "mpeg4" if expected_encoder == "mpeg4" else "h264"
    assert movie["encoder"] == expected_encoder
    for path in movie["outputs"]:
        streams=json.loads(subprocess.check_output(["ffprobe","-v","error","-show_streams","-of","json",path]))["streams"]
        assert any(s["codec_type"]=="audio" for s in streams)==(path==movie["outputs"][0])
        stream=streams[0]
        assert stream["codec_name"]==expected_codec and int(stream["nb_frames"])==3
    # Move just the distal donor joint. The rigid prop stays put while the coat stretches.
    bent = json.loads((folder/"creature.gltf").read_text())
    bent["animations"][0]["channels"][0]["target"]["node"] = 2
    (folder/"bent.gltf").write_text(json.dumps(bent))
    assembly = batch["actions"][0]["steps"][1].copy()
    del assembly["id"]
    assembly.update(model="bent.gltf", output="bent.glb")
    assembly["attach"]=[dict(a,model=steps[0]["product"]) for a in assembly["attach"]]
    send(assembly)
    def silhouette(frame):
        file=f"bend{frame}.png"
        send(dict(op="shot",model="bent.glb",clip="#0",camera=camera,frame=frame,
                  size=96,passes=["mask"],output=file))
        return pixels(folder/file)
    before,after=silhouette(0),silhouette(30)
    colors=set(before)-{black}
    assert len(colors)==2 and colors==set(after)-{black}
    shapes=[([i for i,c in enumerate(before) if c==v],[i for i,c in enumerate(after) if c==v]) for v in colors]
    assert any(a!=b and len(a)!=len(b) for a,b in shapes)
    (seq/"depth_0001.png").write_bytes(b"changed")
    assert "cached output changed" in send(batch,False)
    # A textured glTF with external image/buffer data must remain portable after assembly.
    textured=json.loads((folder/"creature.gltf").read_text())
    textured.pop("skins")
    textured.pop("animations")
    textured["nodes"]=[dict(mesh=0,name="fabric")]
    textured["scenes"]=[dict(nodes=[0])]
    uv_normals=struct.pack("<6f9f",0,0,0.5,1,1,0,0,0,1,0,0,1,0,0,1)
    (folder/"fabric.bin").write_bytes(uv_normals)
    textured["buffers"].append(dict(byteLength=len(uv_normals),uri="fabric.bin"))
    attributes={"POSITION":0}
    for key,offset,size,kind in [("TEXCOORD_0",0,24,"VEC2"),("NORMAL",24,36,"VEC3")]:
        textured["bufferViews"].append(dict(buffer=1,byteOffset=offset,byteLength=size))
        attributes[key]=len(textured["accessors"])
        textured["accessors"].append(dict(bufferView=len(textured["bufferViews"])-1,componentType=5126,count=3,type=kind))
    fabric_fixture(folder)
    textured.update(images=[dict(uri="fabric.png")],textures=[dict(source=0)],
                    materials=[dict(pbrMetallicRoughness=dict(baseColorTexture=dict(index=0),metallicFactor=0,roughnessFactor=1))])
    textured["meshes"][0]["primitives"]=[dict(attributes=attributes,material=0)]
    (folder/"fabric.gltf").write_text(json.dumps(textured))
    res=send(dict(op="assemble",model="creature.gltf",hide_meshes=["#3"],output="fabric.glb",
                  attach=[dict(model="fabric.gltf",mode="weight_transfer")]))
    assert res["materials_added"]==1
    send(dict(op="shot",model="fabric.glb",camera=camera,frame=0,size=96,appearance="material",
              texture_max=32,output="fabric-rgb.png"))
    assert any(p[0]>100 and p[0]>p[1]*3 and p[0]>p[2]*3 for p in pixels(folder/"fabric-rgb.png"))
    script=folder/"box with spaces.mm"
    script.write_text("prop = box(1, 2, 3)")
    model_batch=dict(op="batch",root_dir="wave",actions=[dict(name="models",version="v1",steps=[
        dict(id="inline",op="make-model",script="prop = box(1, 2, 3)"),
        dict(id="file",op="make-model",script_file=script.name)])])
    model_products=send(model_batch)["actions"][0]["steps"]
    for step in model_products:
        assert Path(step["product"]).is_file()
        assert abs(send(dict(op="inspect",model=step["product"],compact=True))["height"]-2)<1e-5
    script.write_text("prop = box(3, 1, 2)")
    assert "input changed" in send(model_batch,False)
    print("PASS make-model products, immutable receipts, rig attachment and deformation, compact inspection, six shot passes, animated camera, audio and "+expected_codec+".")


def pbr_fixture(folder):
    doc = json.loads((folder/"creature.gltf").read_text())
    uv = struct.pack("<6f", 0, 1, 0.5, 0, 1, 1)
    uri = lambda data, mime: "data:"+mime+";base64,"+base64.b64encode(data).decode()
    doc["buffers"].append(dict(uri=uri(uv,"application/octet-stream"), byteLength=len(uv)))
    doc["bufferViews"].append(dict(buffer=1,byteLength=len(uv)))
    prim=doc["meshes"][0]["primitives"][0]
    prim["attributes"]["TEXCOORD_1"]=len(doc["accessors"])
    doc["accessors"].append(dict(bufferView=len(doc["bufferViews"])-1,componentType=5126,count=3,type="VEC2"))
    prim["material"]=0
    def swatch(color):
        def chunk(k,b):
            return struct.pack(">I",len(b))+k+b+struct.pack(">I",zlib.crc32(k+b))
        return bytes.fromhex("89504e470d0a1a0a")+chunk(b"IHDR",struct.pack(">IIBBBBB",1,1,8,2,0,0,0))+chunk(b"IDAT",zlib.compress(bytes([0,*color])))+chunk(b"IEND",b"")
    swatches=[(150,90,65),(35,175,190),(0,80,225),(88,0,45),(30,0,0)]
    doc["images"]=[dict(uri=uri(swatch(c),"image/png")) for c in swatches]
    doc["textures"]=[dict(source=i) for i in range(len(swatches))]
    maps=[dict(index=i,texCoord=1) for i in range(len(swatches))]
    pbr=dict(baseColorTexture=maps[0],metallicRoughnessTexture=maps[2])
    mat=dict(pbrMetallicRoughness=pbr,normalTexture=maps[1],emissiveTexture=maps[3],occlusionTexture=maps[4],emissiveFactor=[1,0,0.4])
    doc["materials"]=[mat]
    (folder/"pbr.gltf").write_text(json.dumps(doc))
    return doc, mat, pbr


def wave_three(folder, send):
    fabric_fixture(folder)
    doc, mat, pbr = pbr_fixture(folder)
    passes=["rgb","alpha","mask","normal","depth","pose2d"]
    job=dict(op="shot",model="pbr.gltf",clip="#0",frame=0,size=128,quality="high",floor=True,floor_y=0.5,
             background=dict(top=[45,70,95],bottom=[95,102,115]),camera=dict(pos=[0,2.2,3.2],target=[0,1.1,0]))
    def render(tag,**fields):
        name="wave3-"+tag+".png"
        send({**job,**fields,"output":name})
        data=(folder/name).read_bytes()
        blocks=[]; i=8
        while i<len(data):
            n=struct.unpack_from(">I",data,i)[0]
            if data[i+4:i+8]==b"IDAT":blocks.append(data[i+8:i+8+n])
            i+=12+n
        raw=zlib.decompress(b"".join(blocks))
        return b"".join(raw[i+1:i+385] for i in range(0,len(raw),385))
    render("full",passes=passes,bloom=dict(radius=4,threshold=.35),fog=dict(color=[90,100,120],start=2,end=6),dof=dict(aperture=3))
    assert png(folder/"wave3-full.png")== (128,128)
    for name in passes[1:]: assert png(folder/f"wave3-full_{name}.png")== (128,128)
    base=render("base",bloom=False)
    unshadowed=render("unshadowed",shadows=False,bloom=False)
    assert sum(b-a>18 for a,b in zip(base,unshadowed))>30
    mask=render("actor",passes=["mask"],floor=False)
    assert any(unshadowed[i]-base[i]>20 and mask[i:i+3]==bytes(3) for i in range(0,len(base),3))
    assert any(a<b for a,b in zip(base,render("no-ao",ssao=False,bloom=False)))
    # ssaa defaults to 1 (perf hotfix 4628644); the 2x supersample must still change the frame
    assert base!=render("aa",ssaa=2,bloom=False)
    assert render("focus",dof=dict(focus_distance=0.5,aperture=5),bloom=False)!=base
    assert render("fog",fog=dict(color=[200,175,150],start=0,end=0.5),bloom=False)!=base
    assert any(0<v<255 for v in render("coverage",passes=["alpha"],floor=False,ssaa=2))
    assert set(render("hard-coverage",passes=["alpha"],floor=False,ssaa=1))=={0,255}
    assert any(a<b for a,b in zip(base,render("glow",bloom=dict(threshold=.18,radius=5,intensity=1))))
    for name,container in [("baseColorTexture",pbr),("normalTexture",mat),("metallicRoughnessTexture",pbr),("emissiveTexture",mat),("occlusionTexture",mat)]:
        info=container.pop(name)
        variant=name+".gltf";(folder/variant).write_text(json.dumps(doc))
        other=render(name,model=variant,bloom=False)
        assert any(abs(a-b)>2 and any(mask[i//3*3:i//3*3+3]) for i,(a,b) in enumerate(zip(base,other))),name
        container[name]=info
    pixels=render("image",background=dict(image="fabric.png"),floor=False,bloom=False)
    assert pixels[:3]==bytes([255,0,0])
    send(dict(job,background="transparent",floor=False,output="rgba.png"))
    assert (folder/"rgba.png").read_bytes()[25]==6
    assert "budget" in send(dict(job,width=2560,height=1440,ssaa=2,output="oversize.png"),False)
    for op,fields in [("start",dict(cameras="wave3-cameras.json")),("sheet",dict(clip="#0")),("compare",dict(clips=["#0"],fps=4))]:
        ext="mp4" if op=="compare" else "png"
        send(dict(op=op,model="pbr.gltf",size=64,quality="high",appearance="material",output=f"wave3-{op}.{ext}",**fields))
    step=dict(job,id="portrait",width=1920,height=1080,passes=passes,
              fog=dict(start=2,end=6,color=[90,100,120]),dof=dict(aperture=2))
    batch=send(dict(op="batch",root_dir="wave3-budget",actions=[dict(name="still",version="v1",steps=[step])]))
    receipt=json.loads(Path(batch["actions"][0]["steps"][0]["receipt"]).read_text())
    metrics=receipt["resources"]
    peak=metrics["process_lifetime_peak_bytes"]+metrics["encoder_peak_bytes"]
    peak_limit = 300_000_000 if os.name == "nt" else 420_000_000
    assert peak<peak_limit and metrics["wall_s"]<15,metrics
    assert metrics["gpu_dedicated_sample_peak_bytes"] in (0,None),metrics
    print(f"1080p high six-pass fixture: {metrics['wall_s']:.3f} s, process plus decoder peak bound {peak} bytes")
    print("PASS Wave 3 skinned PBR maps, projected floor shadows, SSAO, supersampling, bloom, six passes, PNG backgrounds and review panels.")


def wave2(folder, send, rt):
    def edit(out, **changes):
        return send(dict(op="clip-edit", **{"model":"creature.gltf","source_clip":"#0","clip":"edit","output":out,**changes}))
    def sample(model, clip, bones, frames):
        return send(dict(op="sample", model=model, clip=clip, bones=bones, frames=frames))
    def animation(path):
        data=(folder/path).read_bytes()
        size=struct.unpack_from("<I",data,12)[0]
        return json.loads(data[20:20+size])["animations"][-1]

    delta=dict(bone="#1",from_frame=8,to_frame=22,rot_deg=[0,0,35],ease_in_f=3,ease_out_f=3)
    hand=[dict(side="L",preset="grip")]
    dense=edit("dense.glb",deltas=[delta],hand_poses=hand)
    assert dense["warnings"] and dense["frames"]==31
    reduced=edit("reduced.glb",deltas=[delta],compress_tol_deg=.2,compress_tol_m=.001)
    assert reduced["keyframes_after"]<reduced["keyframes_before"]==dense["keyframes_before"]
    frames=list(range(31)); bones=["#0","#1","#2"]
    base=sample("creature.gltf","#0",bones,frames)
    full=sample("dense.glb","edit",bones,frames)
    compact=sample("reduced.glb","edit",bones,frames)
    for i,(a,b,c) in enumerate(zip(base,full,compact)):
        assert math.dist(a["#1"],b["#1"])<1e-5
        if i<=8 or i>=22: assert math.dist(a["#2"],b["#2"])<1e-5
        if i==15: assert math.dist(a["#2"],b["#2"])>.4
        limb=lambda row:[x-y for x,y in zip(row["#2"],row["#1"])]
        assert math.dist(limb(b),limb(c))<math.radians(.2)*1.05+1e-6
        assert math.dist(b["#0"],c["#0"])<.00101
    edit("loop.glb",loop_blend_frames=4)
    ends=sample("loop.glb","edit",bones,[0,30])
    assert all(math.dist(ends[0][k],ends[1][k])<1e-5 for k in bones)
    layer=dict(model="dense.glb",clip="edit",bones=["#1"],include_children=False,weight=1)
    edit("layer.glb",layer=layer)
    assert math.dist(sample("layer.glb","edit",bones,[15])[0]["#2"],full[15]["#2"])<1e-5
    doc=json.loads((folder/"creature.gltf").read_text(encoding="utf8"))
    doc["nodes"].extend([dict(name="Index.L",translation=[1,0,0],children=[6]),dict(name="Index.R",translation=[-1,0,0],children=[7]),dict(translation=[0,1,0]),dict(translation=[0,1,0])])
    doc["scenes"][0]["nodes"].extend([4,5])
    doc["nodes"].extend([dict(name="bodyA",translation=[.12,0,0],children=[9]),dict(name="bodyB",translation=[0,1,0])])
    doc["scenes"][0]["nodes"].append(8)
    (folder/"sides.gltf").write_text(json.dumps(doc))
    edit("mirror.glb",model="sides.gltf",mirror=True,deltas=[dict(bone="Index.L",from_frame=0,to_frame=30,trans=[.3,0,0],rot_deg=[0,0,90])])
    side=sample("mirror.glb","edit",["#4","#5","#7"],[15])[0]
    assert math.dist(side["#4"],[1,0,0])<1e-5 and math.dist(side["#5"],[-1.3,0,0])<1e-5 and math.dist(side["#7"],[-.3,0,0])<1e-5
    edit("fist.glb",model="sides.gltf",hand_poses=[dict(side="L",preset="fist")])
    fingers=sample("fist.glb","edit",["#6","#7"],[0])[0]
    assert fingers["#6"][2]>.8 and math.dist(fingers["#7"],[-1,1,0])<1e-5
    # A closed static box around the weighted tip exercises the mesh BVH branch.
    corners=[(x,y,z) for x in [-.12,.36] for y in [.3,.9] for z in [-.25,.25]]
    triangles=[(0,1,3),(0,3,2),(4,6,7),(4,7,5),(0,4,5),(0,5,1),(2,3,7),(2,7,6),(0,2,6),(0,6,4),(1,5,7),(1,7,3)]
    vertices=b"".join(struct.pack("<3f",*corners[i]) for tri in triangles for i in tri)
    doc["buffers"].append(dict(byteLength=len(vertices),uri="data:application/octet-stream;base64,"+base64.b64encode(vertices).decode()))
    doc["bufferViews"].append(dict(buffer=1,byteLength=len(vertices)))
    doc["accessors"].append(dict(bufferView=len(doc["bufferViews"])-1,componentType=5126,count=len(vertices)//12,type="VEC3"))
    doc["meshes"].append(dict(primitives=[dict(attributes=dict(POSITION=len(doc["accessors"])-1))]))
    doc["scenes"][0]["nodes"].append(len(doc["nodes"]))
    doc["nodes"].append(dict(mesh=1,name="Body"))
    (folder/"surface.gltf").write_text(json.dumps(doc))
    def saved_score(result):
        return json.loads(Path(result["quality_file"]).read_bytes())
    (folder/"static-map.json").write_text(json.dumps(dict(bones=[])))
    static={**rt,"model":"sides.gltf","mapping":"static-map.json","interpolation":"linear"}
    cfg=dict(limits=[dict(bone="#1",min_deg=15,max_deg=25)],apparel=[dict(primitive=0,body_from="bodyA",body_to="bodyB",radius=.24)])
    raw=saved_score(send({**static,"output":"uncorrected.glb","config":cfg}))
    healed=saved_score(send({**static,"output":"healed.glb","config":cfg,"clamp_limits":True,"resolve_apparel":True}))
    limits="joint_limit_excess_deg"; fabric="apparel_penetration_cm"
    # Isolate apparel from the limit change on its ancestor.
    cloth=saved_score(send({**static,"output":"cloth.glb","config":cfg,"resolve_apparel":True}))
    assert raw["metrics"][limits]["value"]>14.9 and healed["metrics"][limits]["value"]<1e-4
    depths=[q["metrics"][fabric]["value"] for q in [raw,cloth]]
    assert depths[1]<depths[0]-.1,depths
    surface={**static,"model":"surface.gltf","config":dict(apparel=[dict(primitive=0,body_mesh="Body")],chains=[dict(bones=["#2"])])}
    mesh_depth=[saved_score(send({**surface,"resolve_apparel":flag,"output":f"cloth-mesh-{flag}.glb"}))["metrics"][fabric]["value"] for flag in [False,True]]
    assert mesh_depth[1]<mesh_depth[0]-.1,mesh_depth
    grip=dict(bones=["#0","#1","#2"],target_bone="bodyA",target_offset=[.2,.65,.12],from_frame=1,to_frame=5)
    locked=send({**rt,"model":"sides.gltf","output":"locked.glb","ik_targets":[grip],"hit_frame":3})
    anchors=sample("locked.glb","take",["#2","bodyA"],list(range(1,6)))
    err=max(math.dist(row["#2"],[x+y for x,y in zip(row["bodyA"],grip["target_offset"])]) for row in anchors)
    assert err<1e-5,err
    conflict=saved_score(send({**rt,"model":"sides.gltf","output":"bounded-ik.glb","ik_targets":[grip],"clamp_limits":True,"config":{"limits":[dict(bone="#1",max_deg=5)]}}))
    assert conflict["metrics"][limits]["value"]<1e-4
    events=animation("locked.glb")["extras"]["formframe_events"]
    assert events==locked["events"] and events["hit_frame"]==3 and events["hit_s"]==.1 and events["foot_contacts"]=={"#2":[[0,6]]}
    edit("events60.glb",model="locked.glb",source_clip="take",fps=60)
    timed={k:v for k,v in rt.items() if k!="retime"}
    timed.update(source_range=[0,8],event_joint="hinge",timing=dict(tell_s=.1,hit_s=.2,recovery_s=.3),output="timed.glb")
    timed_events=send(timed)["events"]
    assert timed_events==animation("timed.glb")["extras"]["formframe_events"]
    assert (timed_events["tell_end_frame"],timed_events["hit_frame"],timed_events["duration_s"])==(3,6,.5)
    at60=animation("events60.glb")["extras"]["formframe_events"]
    assert at60["fps"]==60 and at60["hit_frame"]==6 and at60["foot_contacts"]=={"#2":[[0,12]]}
    edit("children.glb",layer=dict(model="dense.glb",clip="edit",bones=["#0"],include_children=True,weight=.5))
    layered=sample("children.glb","edit",bones,[15])[0]
    assert .25<math.dist(layered["#2"],base[15]["#2"])<.35
    assert any(p["patch"]=={"clamp_limits":True} for p in raw["suggested_patches"])
    print(f"Wave 2: {reduced['keyframes_before']} -> {reduced['keyframes_after']} keys, { (folder/'dense.glb').stat().st_size} -> {(folder/'reduced.glb').stat().st_size} bytes, grip error {err:.8f}, capsule penetration {depths[0]:.3f} -> {depths[1]:.3f} cm, mesh {mesh_depth[0]:.3f} -> {mesh_depth[1]:.3f} cm, joint excess {raw['metrics'][limits]['value']:.4f} -> {healed['metrics'][limits]['value']:.4f} deg")
    manifest=dict(op="batch",root_dir="edits",actions=[dict(name="walk",version="v1",steps=[dict(op="clip-edit",id="finish",model="creature.gltf",clip="loop",source_clip="#0",loop_blend_frames=4)])])
    step=send(manifest)["actions"][0]["steps"][0]
    assert Path(step["product"])==folder/"edits/walk/v1/clip/finish.glb"
    resources=json.loads(Path(step["receipt"]).read_text(encoding="utf8"))["resources"]
    print(f"Wave 2 batch clip-edit: {resources['wall_s']:.6f} s, daemon peak {resources['process_lifetime_peak_bytes']} bytes")
    scored=edit("quality-edit.glb",config=dict(limits=cfg["limits"]))
    assert Path(scored["quality_file"]).is_file()


def wave_four(folder, send, rt):
    def glb(path):
        raw = (folder/path).read_bytes()
        size, = struct.unpack_from("<I", raw, 12)
        doc=json.loads(raw[20:20+size])
        assert all(doc[k] is not None for k in ("animations","images","skins") if k in doc),path
        assert all(p.get("targets",[]) is not None for m in doc["meshes"] for p in m["primitives"]),path
        return doc, raw[28+size:]
    def rows(asset, index):
        doc, binary = asset
        acc = doc["accessors"][index]
        view = doc["bufferViews"][acc["bufferView"]]
        fmt = "<"+{"VEC2":"2","VEC3":"3","VEC4":"4","SCALAR":""}[acc["type"]]+{5126:"f",5125:"I",5123:"H",5121:"B"}[acc["componentType"]]
        offset = view.get("byteOffset",0)+acc.get("byteOffset",0)
        return [struct.unpack_from(fmt,binary,offset+i*view.get("byteStride",struct.calcsize(fmt))) for i in range(acc["count"])]
    doc=json.loads((folder/"creature.gltf").read_text(encoding="utf8"))
    def accessor(fmt,kind,ct,data):
        raw=b"".join(struct.pack("<"+fmt,*row) for row in data)
        view=len(doc["bufferViews"])
        doc["bufferViews"].append(dict(buffer=len(doc["buffers"]),byteLength=len(raw)))
        doc["buffers"].append(dict(byteLength=len(raw),uri="data:application/octet-stream;base64,"+base64.b64encode(raw).decode()))
        doc["accessors"].append(dict(type=kind,count=len(data),componentType=ct,bufferView=view))
        return len(doc["accessors"])-1
    width=129
    points=[(2*x/(width-1)-1,y/(width-1)+0.6,0.025*math.sin(x/3)*math.sin(y/3)) for y in range(width) for x in range(width)]
    indices=[(i,) for y in range(width-1) for x in range(width-1) for i in (y*width+x,y*width+x+1,(y+1)*width+x+1,y*width+x,(y+1)*width+x+1,(y+1)*width+x)]
    center=lambda p: abs(p[0])<0.15
    attrs=dict(POSITION=accessor("3f","VEC3",5126,points),TEXCOORD_0=accessor("2f","VEC2",5126,[(x/(width-1),y/(width-1)) for y in range(width) for x in range(width)]),
               JOINTS_0=accessor("4B","VEC4",5121,[(0,1,0,0)]*len(points)),WEIGHTS_0=accessor("4f","VEC4",5126,[(.5,.5,0,0) if center(p) else (1,0,0,0) for p in points]))
    targets=[dict(POSITION=accessor("3f","VEC3",5126,[(0,.55 if y>1.5 else 0,0) for x,y,z in points])),
             dict(POSITION=accessor("3f","VEC3",5126,[(0,0,.1)]*len(points)))]
    prim=dict(attributes=attrs,indices=accessor("I","SCALAR",5125,indices),material=0,targets=targets)
    doc["meshes"]=[dict(primitives=[prim],weights=[0,0])]
    doc["nodes"][3].update(name="Face",weights=[0,.25])
    doc.update(images=[dict(uri="fabric.png")],textures=[dict(source=0)],materials=[dict(pbrMetallicRoughness=dict(baseColorTexture=dict(index=0),metallicFactor=0))])
    doc["images"].append(json.loads((folder/"pbr.gltf").read_text())["images"][1])
    doc["textures"].append(dict(source=1))
    doc["materials"][0]["normalTexture"]=dict(index=1)
    # glTF orders cubic weights as complete in/value/out target vectors per key.
    for mode,values in [("STEP",[0,.25,1,.25]),("CUBICSPLINE",[0,0,0,.25,2,0,0,0,1,.25,0,0])]:
        out=accessor("f","SCALAR",5126,[(v,) for v in values])
        doc["animations"].append(dict(name=mode,samplers=[dict(input=4,output=out,interpolation=mode)],channels=[dict(sampler=0,target=dict(node=3,path="weights"))]))
    (folder/"grid.gltf").write_text(json.dumps(doc))
    send(dict(op="clip-edit",model="grid.gltf",source_clip="#0",clip="baseline",output="grid.glb"))
    steps=[dict(id="low",op="retopo",model="grid.glb",ratio=.5,joint_protect=50),
           dict(id="baked",op="bake-maps",high="grid.glb",low="@low",export_pngs=True),
           dict(id="render",op="shot",model="@baked",quality="balanced",appearance="material",size=96,frame=0)]
    batch=dict(op="batch",root_dir="wave4",actions=[dict(name="actor",version="v1",steps=steps)])
    done=send(batch)["actions"][0]["steps"]
    receipts=[json.loads(Path(item["receipt"]).read_text()) for item in done]
    result=receipts[0]["result"]
    assert .47<=result["faces_after"]/result["faces_before"]<=.53 and result["skin_preserved"],result
    def weighted(path):
        asset=glb(path);d=asset[0];pr=d["meshes"][d["nodes"][3]["mesh"]]["primitives"][0]
        w=rows(asset,pr["attributes"]["WEIGHTS_0"])
        assert all(abs(sum(row)-1)<1e-5 for row in w) and d["nodes"][3]["skin"]==0 and d["animations"]
        return sum(row[1]>.05 for row in w)
    send(dict(op="retopo",model="grid.gltf",output="uniform.glb",joint_protect=1))
    bend_high,bend_uniform=weighted(done[0]["product"]),weighted("uniform.glb")
    assert bend_high>bend_uniform
    print(f"Wave 4 geometry: {result['faces_before']} -> {result['faces_after']} faces, {bend_high} protected blended vertices vs {bend_uniform} at joint_protect=1")
    baked=receipts[1]["result"]
    assert baked["coverage_pct"]>80 and baked["maps_baked"]==["base_color","normal","ao"],baked
    asset=glb(done[1]["product"]);d,raw=asset;mat=d["materials"][0]
    embedded=[]
    for name,info in zip(baked["png_outputs"],[mat["pbrMetallicRoughness"]["baseColorTexture"],mat["normalTexture"],mat["occlusionTexture"]]):
        view=d["bufferViews"][d["images"][d["textures"][info["index"]]["source"]]["bufferView"]]
        off=view.get("byteOffset",0);image=raw[off:off+view["byteLength"]]
        assert image==Path(name).read_bytes() and png(Path(name))==(512,512)
        payload=[];at=8
        while at<len(image):
            length,=struct.unpack_from(">I",image,at)
            if image[at+4:at+8]==b"IDAT":payload.append(image[at+8:at+8+length])
            at+=12+length
        raw_pixels=zlib.decompress(b"".join(payload))
        pixels=[raw_pixels[y*1537+1+x*3:y*1537+4+x*3] for y in range(0,512,4) for x in range(0,512,4)]
        if name.endswith("base_color.png"):assert pixels.count(bytes([255,0,0]))>len(pixels)*.8
        if name.endswith("normal.png"):assert len(set(pixels))>8 and sum(p[0]<95 for p in pixels)>len(pixels)*.75
        if name.endswith("ao.png"):assert all(p[0]==p[1]==p[2] for p in pixels)
        embedded.append(len(image))
    print(f"Wave 4 bake: {baked['size']} px, {baked['coverage_pct']:.2f}% coverage, {baked['bytes_embedded']} embedded bytes")
    assert sum(embedded)==baked["bytes_embedded"] and png(Path(done[2]["product"]))==(96,96)
    assert all(s["status"]=="cached" for s in send(batch)["actions"][0]["steps"])
    for item,receipt in zip(done,receipts):
        metrics=receipt["resources"]
        print(f"Wave 4 {item['id']}: {metrics['wall_s']:.4f} s, process peak {metrics['process_lifetime_peak_bytes']}, encoder peak {metrics['encoder_peak_bytes']}, GPU dedicated sample {metrics['gpu_dedicated_sample_peak_bytes']}")
    def silhouette(model,clip,frame,tag):
        path="w4-"+tag+".png"
        send(dict(op="shot",model=model,clip=clip,frame=frame,fps=30,size=128,passes=["alpha"],camera=dict(pos=[0,1.2,4],target=[0,1.2,0]),output=path))
        return (folder/path).read_bytes()
    low=done[0]["product"]
    assert silhouette(low,"STEP",0,"step0")==silhouette(low,"STEP",15,"step15")
    assert silhouette(low,"STEP",30,"step30")!=silhouette(low,"STEP",0,"step-start")
    cubic=silhouette(low,"CUBICSPLINE",15,"cubic15")
    send(dict(op="clip-edit",model=low,source_clip="@rest",clip="hold",output="three-quarter.glb",morph_keys=[dict(node="Face",target=0,keys=[[0,.75]])]))
    assert cubic==silhouette("three-quarter.glb","hold",0,"exact75")
    assert silhouette(low,"#0",0,"rig0")!=silhouette(low,"#0",15,"rig15")
    send(dict(op="clip-edit",model=low,source_clip="@rest",clip="blink",output="blink.glb",morph_keys=[dict(node="Face",target=0,keys=[[0,0],[10,1]],curve="ease_in_out")]))
    assert silhouette("blink.glb","blink",0,"m0")!=silhouette("blink.glb","blink",10,"m1")
    asset=glb("blink.glb");anim=asset[0]["animations"][-1]
    channel=next(c for c in anim["channels"] if c["target"]["path"]=="weights")
    values=[r[0] for r in rows(asset,anim["samplers"][channel["sampler"]]["output"])]
    assert values[1::2]==[.25]*11 and values[0]==0 and values[-2]==1
    send(dict(op="assemble",model="creature.gltf",hide_meshes=["#3"],output="morph-assembly.glb",attach=[dict(model="blink.glb",mode="weight_transfer",name="prop")]))
    assert silhouette("morph-assembly.glb","prop/blink",0,"a0")!=silhouette("morph-assembly.glb","prop/blink",10,"a1")
    # Two intersecting closed tetrahedra without UVs.
    tetra=[(-1,0,-1),(1,0,-1),(0,0,1),(0,1.5,0)]
    verts=tetra+[(x+.35,y,z) for x,y,z in tetra]
    faces=[(i+d,) for d in (0,4) for i in (0,1,2,0,3,1,1,3,2,2,3,0)]
    doc["nodes"][3].pop("weights")
    doc["animations"]=doc["animations"][:1]
    doc["meshes"]=[dict(primitives=[dict(indices=accessor("I","SCALAR",5125,faces),attributes=dict(POSITION=accessor("3f","VEC3",5126,verts),JOINTS_0=accessor("4B","VEC4",5121,[(0,1,0,0)]*8),WEIGHTS_0=accessor("4f","VEC4",5126,[(.75,.25,0,0)]*8)))])]
    (folder/"dirty.gltf").write_text(json.dumps(doc))
    assert "make-model" in send(dict(op="retopo",mode="voxel",model="dirty.gltf",output="voxel.glb"),False)
    assert "missing-tool.exe" in send(dict(op="retopo",model="dirty.gltf",output="optional.glb",mode="instant_meshes",tool_path="missing-tool.exe"),False)
    # Author a pure 90 degree roll, then compare an off-axis wrist marker.
    doc["nodes"][0]["children"].append(4)
    doc["nodes"].extend([dict(name="ArmTwist",translation=[0,1,0],children=[5]),dict(name="Knuckle",translation=[1,1,0])])
    (folder/"roll.gltf").write_text(json.dumps(doc))
    send(dict(op="clip-edit",model="roll.gltf",source_clip="#0",clip="roll",output="roll.glb",deltas=[dict(bone="#0",from_frame=0,to_frame=30,rot_deg=[0,90,0])]))
    cfg=dict(rt,model="roll.glb",mapping="static-map.json",idle_clip="roll",interpolation="linear")
    for tag,spec in [("off",False),("auto",True),("explicit",[dict(source="#0",twist="ArmTwist",ratio=.5)])]:
        out="twist-"+tag+".glb"
        send(dict(cfg,output=out,twist_bones=spec))
        marks=send(dict(op="sample",model=out,clip="take",bones=["Knuckle","#2"],frames=[0,3,6]))
        if tag=="off":
            ref=marks
        else:
            assert all(math.dist(a[k],b[k])<1e-5 for a,b in zip(marks,ref) for k in a)
            asset=glb(out);anim=asset[0]["animations"][-1]
            for node in [0,4]:
                ch=next(c for c in anim["channels"] if c["target"]==dict(node=node,path="rotation"))
                q=rows(asset,anim["samplers"][ch["sampler"]]["output"])[0]
                assert abs(abs(q[1])-math.sin(math.pi/8))<1e-5,q
    print("PASS Wave 4 protected collapse, removed voxel mode, embedded map baking, animated morph silhouette and twist orientation.")


def quadruped_suite(folder, submit, suite):
    resources=[]
    def send(job):
        result=submit(job)
        resources.append(submit.metrics)
        return result

    def save(name, data):
        (folder/name).write_text(json.dumps(data), encoding="utf8")
        return name

    panels = [dict(name=name, w=128, x0=0, P_pixel=[[40*cx,0,40*cz,48],[0,-40,0,112],[0,0,0,1]])
              for name,cx,cz in [("front",1,0),("side",0,1),("q45",.8,.6)]]
    cameras = save("w5-cameras.json", dict(H=128, panels=panels))
    def pixels(panel, point):
        uvw=[sum(a*b for a,b in zip(row,[*point,1])) for row in panel["P_pixel"]]
        return [uvw[0]/uvw[2],uvw[1]/uvw[2]]

    body={"Pelvis":(None,(0,1,0)), "Spine":("Pelvis",(0,1,.5)), "Chest":("Spine",(0,1,1)),
          "Head":("Chest",(0,1.1,1.4))}
    rest={"back_end":body["Pelvis"][1],"back_middle":body["Spine"][1],"neck_base":body["Chest"][1],
          "nose":(0,.01,1.5),"left_earbase":(.12,1.1,1.4),"right_earbase":(-.12,1.1,1.4)}
    for end,z,parent,roles in [("back",0,"Pelvis",("Thigh","Calf","Foot")),("front",1,"Chest",("UpperArm","Forearm","Hand"))]:
        for side,x in [("left",.2),("right",-.2)]:
            prev=parent
            for part,role,y,dz in zip(("thai","knee","paw"),roles,(1,.55,.08),(0,.18 if end=="back" else -.18,0)):
                key=f"{end}_{side}_{part}"
                name=side.capitalize()+role
                rest[key]=(x,y,z+dz)
                body[name]=(prev,rest[key])
                prev=name
    def rotate(p,a):
        x,y,z=p
        return [math.cos(a)*x+math.sin(a)*z,y,-math.sin(a)*x+math.cos(a)*z]
    count=12
    truth={k:[rotate(p,0 if f<4 else math.pi) for f in range(count)] for k,p in rest.items()}
    if suite == "wave5":
        views={}
        for panel in panels:
            joints={}
            for key,line in truth.items():
                opposite=key.replace("left","right") if "left" in key else key.replace("right","left")
                joints[key]=[pixels(panel,truth[opposite][f] if f==4 and key.endswith(("thai","knee","paw")) else p) for f,p in enumerate(line)]
            views[panel["name"]]=dict(joints=joints,fps=30)
        views["side"]["joints"]["nose"][3][0]+=50
        views["side"]["joints"]["nose"][3][1]+=65
        tri=send(dict(op="triangulate",views=views,cameras=cameras,smooth=False))
        err=max(math.dist(p,q) for k,line in truth.items() if "earbase" not in k for p,q in zip(line,tri["joints"][k]))
        assert tri["reliable_range"]==[0,count-1] and tri["outlier_views_dropped"]==1 and err<1e-7,(err,tri["flagged"])
        assert tri["chain_flips"]>0 and all(not panel["dropped_frames"] for panel in tri["panel_selection"].values())

        for key in ("back_right_knee","back_left_knee","back_right_paw","back_left_paw"):
            views["side"]["joints"][key][7][1]+=40
        hind=send(dict(op="triangulate",views=views,cameras=cameras,smooth=False))
        assert hind["panel_selection"]["side"]["dropped_frames"]==[7]
        for v in views.values():
            v["joints"]["front_left_paw"]=[[60,75]]*3+[[60,108]]*(count-3)
        sync=send(dict(op="sync-check",views=views,events=[dict(kind="contact",joint="front_left_paw")]))
        assert set(sync["events"][0]["frames"].values())=={4},sync

    model=json.loads((folder/"creature.gltf").read_text(encoding="utf8"))
    model.pop("animations")
    nodes=[]
    for name,(parent,pos) in body.items():
        origin=body[parent][1] if parent else (0,0,0)
        children=[i for i,key in enumerate(body) if body[key][0]==name]
        nodes.append(dict(name=name,translation=[x-y for x,y in zip(pos,origin)],children=children))
    mesh=len(nodes)
    model.update(nodes=nodes+[dict(mesh=0,skin=0)],skins=[dict(joints=list(range(mesh)))],scenes=[dict(nodes=[0,mesh])])
    quad=save("w5-quad.gltf",model)
    moving={k:[rotate(p, math.pi/2*min(1,max(0,(f-2)/6))) for f in range(count)] for k,p in rest.items()}
    for f in range(3):
        moving["front_right_knee"][f][1]+=2.5
    for f in range(count):
        moving["back_middle"][f][1]+=.15*min(1,f/8)
    contacts={k:[f>=9 for f in range(count)] for k in moving if k.endswith("_paw")}
    ref=save("w5-turn.json",dict(fps=30,space="gltf_y_up",joints=moving,contacts=contacts))
    retarget=dict(op="retarget",model=quad,tracks=ref,clip="turn",output="w5-turn.glb",calib_frames=[0,2],rotation_sigma=0)
    result=send(retarget)
    mapping=result["rig"]["mapping"]
    if suite == "wave5":
        spine=[b for b in mapping["bones"] if "back_middle" in (b["from"],b["to"])]
        assert len(spine)==2 and all(b["lateral"]==["back_left_thai","back_right_thai"] for b in spine)
        assert any(b.get("lateral")==["left_earbase","right_earbase"] for b in mapping["bones"])
        assert len(mapping["root"]["scale_pairs"])==9 and abs(result["root_scale"]-1)<1e-6
        assert all(f["pole_space"]=="local" for f in mapping["feet"])
        sample=send(dict(op="sample",model="w5-turn.glb",clip="turn",frames=[11],bones=["LeftThigh","LeftCalf","LeftFoot"]))[0]
        bend=sample["LeftCalf"][0]-(sample["LeftThigh"][0]+sample["LeftFoot"][0])/2
        assert bend>.10,(bend,sample)
        for space in ["world","local"]:
            output=f"w5-ik-{space}.glb"
            target=dict(bones=["LeftThigh","LeftCalf","LeftFoot"],target_pos=sample["LeftFoot"],pole=[0,0,1],pole_space=space,from_frame=11,to_frame=11)
            send(dict(retarget,output=output,ik_targets=[target]))
            pose=send(dict(op="sample",model=output,clip="turn",frames=[11],bones=target["bones"]))[0]
            axis=0 if space=="local" else 2
            assert pose["LeftCalf"][axis]-(pose["LeftFoot"][axis]+pose["LeftThigh"][axis])/2>.1,(space,pose)
        inferred=send(dict(op="score",model="w5-turn.glb",clip="turn",tracks=ref))
        assert inferred["detail"]["bone_dir_error_deg"]["samples"]>count


    # Analytic Hermite root motion in the fixture, sampled at twice the clip frame rate.
    refs={"top":[],"hinge":[],"pad":[]}
    for i in range(17):
        t=i/16
        for name,y,z in [("top",2,0),("hinge",1,.3),("pad",0,0)]:
            refs[name].append([2*t-t*t,y,z])
    path=save("w5-ref.json",dict(fps=16,space="gltf_y_up",joints=refs))
    panels[-1]["P_pixel"][2]=[0,0,.2,1]
    save(cameras,dict(H=128,panels=panels))
    observations={p["name"]:dict(joints={k:[pixels(p,v) for v in line] for k,line in refs.items()}) for p in panels}
    score=dict(op="score",clip="#0",fps=8,mapping="map.json",tracks=path,views2d=save("w5-views.json",observations),cameras=cameras,source_frames=list(range(0,17,2)))
    send(dict(op="clip-edit",source_clip="#0",model="creature.gltf",clip="wrong",fps=8,output="w5-wrong.glb",
              deltas=[dict(bone="#1",from_frame=4,to_frame=4,rot_deg=[0,0,45])]))
    if suite == "wave6":
        start=len(resources)
        wave_six(folder,send,score,panels,pixels,body,mapping,quad)
        trail_ram=max(r["process_lifetime_peak_bytes"]+r["encoder_peak_bytes"] for r in resources[start:])
        trail_gpu=[r["gpu_dedicated_sample_peak_bytes"] for r in resources[start:] if r["gpu_dedicated_sample_peak_bytes"] is not None]
        assert trail_ram<300_000_000 and not any(trail_gpu)
        print("Wave 6 requests",len(resources)-start,"process plus child peak bound",trail_ram,"dedicated GPU sample peak",max(trail_gpu,default=None))

        return

    clean=send(score)
    assert send({k:v for k,v in score.items() if k!="tracks"})["metrics"]["reproj_error_px"]["value"]<1e-4

    bad=send(dict(score,model="w5-wrong.glb",clip="wrong"))
    for suggestion in bad["suggested_patches"]:
        if suggestion.get("metric") in ("bone_dir_error_deg","reproj_error_px"):
            assert send(dict(op=suggestion["op"],model="w5-wrong.glb",**suggestion["patch"]))[0]
    for metric in ("bone_dir_error_deg","reproj_error_px"):
        assert clean["metrics"][metric]["value"]<1e-4,clean
        assert bad["metrics"][metric]["status"]=="fail" and bad["detail"][metric]["peak"]>bad["detail"][metric]["mean"]>0,bad
        assert any(r.get("metric")==metric for r in bad["suggested_patches"])
    worst=bad["detail"]["worst_frames"]
    assert len({r["frame"] for r in worst})==5 and worst[0]["frame"]==4 and worst[0]["joint"] in refs,worst

    background=b"".join(bytes([2*f])*128*128*3 for f in range(9))
    subprocess.run(["ffmpeg","-nostdin","-v","error","-f","rawvideo","-pix_fmt","rgb24","-s","128x128","-r","8","-i","pipe:0","-c:v","mpeg4","w5-source.mp4"],input=background,cwd=folder,check=True)
    overlay=dict(video="w5-source.mp4",panel="front",cameras=cameras,source_frames=list(range(9)))
    pair=send(dict({k:v for k,v in score.items() if k!="tracks"},op="trails",video="w5-source.mp4",panel="front",fps=8,source_frames=list(range(9)),views2d={"front":dict(joints={k:[pixels(panels[0],v) for v in line[::2]] for k,line in refs.items()})},markers=["#1"],size=96,output="w6-video.png"))
    assert pair["video_samples"]==9 and pair["overall_accuracy_pct"]>99.99 and png(folder/"w6-video.png")== (192,96)
    movie=send(dict(op="compare",clips=[dict(clip="#0",overlay=overlay),"#0"],fps=8,size=128,output="w5-overlay.mp4"))
    assert (movie["width"],movie["height"],movie["rendered_frames"])==(256,256,9)
    rgb=subprocess.check_output(["ffmpeg","-nostdin","-v","error","-i","w5-overlay.mp4","-frames:v","1","-pix_fmt","rgb24","-f","rawvideo","-"],cwd=folder)
    def rgb_at(x,y):
        i=3*(256*y+x)
        return tuple(rgb[i:i+3])
    assert max(rgb_at(16,90))<20
    # At y=55 the triangle covers x=48 +/- 7; x=44 is inside the clay, x=48 is the skeleton.
    assert 25<min(rgb_at(44,55))<160,rgb_at(44,55)
    r,g,b=rgb_at(48,68)
    assert min(g,b)>r+30,(r,g,b)
    ram=max(r["process_lifetime_peak_bytes"]+r["encoder_peak_bytes"] for r in resources)
    gpu=[r["gpu_dedicated_sample_peak_bytes"] for r in resources if r["gpu_dedicated_sample_peak_bytes"] is not None]
    assert ram<300_000_000 and not any(gpu),(ram,gpu)
    print("Wave 5 process plus child peak bound",ram,"GPU dedicated sample peak",max(gpu,default=None))
    print(f"Wave 5: {tri['outlier_views_dropped']} bad ray removed, max reconstruction error {err:.3g}, {tri['chain_flips']} chain repairs, scale {result['root_scale']:.6f}, turned knee offset {bend:.4f}")
    print("Wave 5 fidelity peaks (degrees, pixels):",*[tuple(round(x["metrics"][k]["value"],5) for k in ("bone_dir_error_deg","reproj_error_px")) for x in (clean,bad)],"overlay clay / skeleton RGB",rgb_at(44,55),rgb_at(48,68))


def wave_six(folder,send,score,panels,pixels,body,mapping,quad):
    def save(name,data):
        (folder/name).write_text(json.dumps(data),encoding="utf8")
        return name

    # Keep the four-leg hierarchy and drive its pelvis with the fixture's analytic cubic.
    model=json.loads((folder/quad).read_text())
    model["animations"]=json.loads((folder/"creature.gltf").read_text())["animations"]
    rig=save("w6-quad.gltf",model)
    joints={}
    names=list(body)
    for link in mapping["bones"]:
        for joint,bone in [("from","bone"),("to","tip")]:
            name=names[int(link[bone][1:])]
            x,y,z=body[name][1]
            joints[link[joint]]=[[x+2*f/16-(f/16)**2,y+1,z] for f in range(17)]
    observations={p["name"]:dict(fps=16,joints={k:[pixels(p,v) for v in line] for k,line in joints.items()}) for p in panels}
    opts=dict(op="trails",model=rig,clip="#0",fps=8,view="front",size=256,skeleton=True,markers=["LeftFoot"],
              tracks=save("w6-tracks.json",dict(fps=16,space="gltf_y_up",joints=joints)),views2d=save("w6-views.json",observations),
              cameras=score["cameras"],source_frames=list(range(0,17,2)),time_ticks=True,color_mode="error",hud=True,timeline=True,output="w6-base.png")
    clean=send(opts)
    assert clean["overall_accuracy_pct"]>99.99 and all(not p["worst_windows"] for p in clean["parts"].values()),clean
    assert {"back_left","back_right","front_left","front_right","head","torso"}<=clean["parts"].keys()
    edit=dict(op="clip-edit",model=rig,source_clip="#0",clip="late",fps=8,output="w6-late.glb")
    # Shift the left ankle for three frames. The middle frame has the largest residual.
    send(dict(edit,deltas=[dict(bone="LeftFoot",from_frame=3,to_frame=5,trans=[.35,0,0]),
                           dict(bone="LeftFoot",from_frame=4,to_frame=4,trans=[.5,0,0])]))
    bad=send(dict(opts,model=edit["output"],clip="late",output="w6-bad.png"))
    limb=bad["parts"]["back_left"]
    assert limb["accuracy_pct"]<95 and all(p["accuracy_pct"]>99.99 for k,p in bad["parts"].items() if k!="back_left"),bad
    assert (limb["max_error_frame"],limb["max_error_time_s"],limb["max_error_source_frame"])==(4,.5,8)
    assert (limb["max_dir_frame"],limb["max_reproj_frame"])==(4,4)
    win,=limb["worst_windows"]
    assert [win[k] for k in ["from_frame","to_frame","from_s","to_s","source_from","source_to"]]==[3,5,.375,.625,6,10],win
    assert limb["peak_speed_frame"]==4 and limb["source_peak_speed_frame"]==2 and limb["source_peak_speed_time_s"]==.125 and limb["timing_delta_ms"]==375,limb
    assert len(bad["timeline"])==9 and bad["timeline"][4]==dict(frame=4,time_s=.5,source_frame=8,worst_part="back_left",max_deg=win["peak_deg"],max_px=win["peak_px"])
    for key,pins in [("retime",[[0,0],[16,8]]),("keys",[dict(video_frame=0,clip_frame=0),dict(video_frame=16,clip_frame=8)])]:
        mapped=send(dict({k:v for k,v in opts.items() if k!="source_frames"},**{key:pins},hud=False,output=f"w6-{key}.png"))
        assert mapped["timeline"]==clean["timeline"]
    two_d=send(dict({k:v for k,v in opts.items() if k!="tracks"},model=edit["output"],clip="late",output="w6-2d.png",bone_groups={"ankle":["LeftFoot"]}))
    ankle=two_d["parts"]["ankle"]
    assert ankle["max_reproj_frame"]==4 and ankle["timing_delta_ms"]==375 and "mean_dir_error_deg" not in ankle
    angled=send(dict({k:v for k,v in opts.items() if k not in ("views2d","cameras")},output="w6-angles.png"))
    assert all(p["accuracy_pct"]>99.99 and "max_reproj_px" not in p for p in angled["parts"].values())

    def rgb(name):
        return subprocess.check_output(["ffmpeg","-nostdin","-v","error","-i",str(folder/name),"-f","rawvideo","-pix_fmt","rgb24","-"])
    def pixels_of(data):
        return set(zip(data[::3],data[1::3],data[2::3]))
    # Bitmap tick labels have a dark backing. HUD text uses the existing GDI glyph renderer.
    bad_rgb=rgb("w6-bad.png")
    assert (36,39,43) in pixels_of(bad_rgb[:-56*256*3])
    # Linux has no font backend (text.rs draws placeholder boxes at partial alpha), so the
    # full-white HUD glyph pixel only exists where a real font renders (Windows GDI, macOS).
    if not sys.platform.startswith("linux"):
        assert (250,250,250) in pixels_of(bad_rgb[-56*256*3:])
    assert (245,65,65) in pixels_of(bad_rgb) and (60,220,95) in pixels_of(bad_rgb)
    assert (245,65,65) not in pixels_of(rgb("w6-base.png"))
    # Use the known visible marker trajectory of the cubic fixture for a pixel-level heat check.
    paint=dict(score,op="trails",markers=["#2"],skeleton=True,size=256,view="front",hud=False,color_mode="error",output="w6-heat.png")
    def colors(job):
        send(job)
        return pixels_of(rgb(job["output"]))
    green=(60,220,95)
    red=(245,65,65)
    accurate=colors(paint)
    hot=colors(dict(paint,model="w5-wrong.glb",clip="wrong",output="w6-hot.png"))
    assert green in accurate and red not in accurate and {red,green}<=hot
    legacy=dict(op="trails",clip="#0",markers=["#1"],size=96,output="w6-legacy.png")
    alone=send(legacy)
    image=(folder/legacy["output"]).read_bytes()
    assert alone["overall_accuracy_pct"] is None and "timeline" not in alone
    assert alone["marker_kinematics"][0]["travel_m"]>0 and alone["parts"]["torso"]["active_window_s"]==[0,1]
    send(dict(legacy,color_mode="error",output="w6-fallback.png"))
    assert (folder/"w6-fallback.png").read_bytes()==image
    print(f"Wave 6 accuracy {clean['overall_accuracy_pct']:.3f}% -> edited limb {limb['accuracy_pct']:.3f}%, peak frame {limb['max_error_frame']}, timing {limb['timing_delta_ms']} ms, window {win['from_frame']}..{win['to_frame']}; heat colors {green}, {red}")


def motion_fixture(folder):
    conf=dict(joint_names=["top","hinge","pad","a","b"],bones=[dict(bone="#0",tip="#1",**{"from":"top","to":"hinge"}),dict(bone="#1",tip="#2",**{"from":"hinge","to":"pad"})],
              root=dict(bone="#0",joint="top"),feet=[dict(bones=["#0","#1","#2"],joint="pad",contact="plant")],swap_groups=[[["a","b"]]])
    (folder/"map.json").write_text(json.dumps(conf))
    frames=[[[.04*i,2,0],[.04*i,1,.3],[0,0,0],[-1,1,0],[1,1,0]] for i in range(9)]
    frames[3][3],frames[3][4]=frames[3][4],frames[3][3]
    frames[5][1][0]=4
    tracks={n:[r[k] for r in frames] for k,n in enumerate(conf["joint_names"])}
    tracks["a"][6]=None
    (folder/"tracks.json").write_text(json.dumps(dict(frames=9,fps=30,joints=tracks,contacts={"plant":[True]*9})))
    rt=dict(op="retarget",mapping="map.json",tracks="tracks.json",retime=[[0,0],[4,2],[8,6]],clip="take",interpolation="bezier",output="result.glb")
    return conf, frames, rt


def core_pipeline(folder, send, server, events, conf, frames, rt):
    duplicate=subprocess.run([EXE,"serve"],capture_output=True,timeout=5)
    assert duplicate.returncode!=0
    schema=json.loads(subprocess.check_output([EXE,"tool","describe","--json"]))
    assert "op_make-model" in schema["$defs"] and "op_forma" not in schema["$defs"]
    assert b"make-model eval" in subprocess.check_output([EXE,"--help"])
    assert subprocess.check_output([EXE,"make-model","spec"]).strip()
    pretty=folder/"prop with spaces.mm";pretty.write_text("prop = box(1, 1, 1)")
    preview=subprocess.run([EXE,"make-model","eval",pretty.name,"-o","prop.glb","--preview","prop preview.png"],cwd=folder,stdin=subprocess.DEVNULL,capture_output=True,timeout=30)
    assert preview.returncode==0 and (folder/"prop preview.png").read_bytes()[:8]==b"\x89PNG\r\n\x1a\n",(preview.stdout,preview.stderr)
    assert send(dict(op="inspect",model="prop.glb"))["primitives"]>=1
    invalid=subprocess.run([EXE,"make-model","eval","missing.mm","-o","missing.glb"],cwd=folder,stdin=subprocess.DEVNULL,capture_output=True,timeout=10)
    assert invalid.returncode!=0 and not (folder/"missing.glb").exists()
    assert len(send({"op":"inspect"})["nodes"])==4
    assert send({"op":"inspect"})["clips"][0]["id"]=="#0"
    s=send({"op":"sample","clip":"#0","fps":30,"frames":[15],"bones":["#0","#2"]})[0]
    assert math.dist(s["#0"],[.75,2,0])<1e-6 and math.dist(s["#2"],[.75,0,0])<1e-6
    assert "ambiguous" in send({"op":"sample","clip":"#0","frames":[0],"bones":["joint"]},False)
    pipeline=dict(op="batch",root_dir="wave",actions=[dict(name="motion",version="v1",steps=[
        dict(id="piece",op="make-model",script="p = box(0.1, 0.5, 0.1)"),
        dict(id="assembled",op="assemble",model="creature.gltf",attach=[dict(model="@piece",parent_bone="#2")]),
        dict({k:v for k,v in rt.items() if k!="output"},id="animated",model="@assembled"),
        dict(id="movie",op="compare",model="@animated",clips=["take"],size=64,lighting="dramatic",appearance="material",shading="toon",codec="h264"),
        dict(id="poster",op="shot",model="@animated",clip="take",size=64,frame=3)])])
    outputs=send(pipeline)["actions"][0]["steps"]
    assert all(Path(s["product"]).is_file() for s in outputs)
    animated=next(s["product"] for s in outputs if s["id"]=="animated")
    assert "take" in [c["name"] for c in send(dict(op="inspect",model=animated,compact=True))["clips"]]
    r=send(rt)
    assert r["frames"]==7 and r["swapped_groups"]>=1 and r["repaired_points"]>=2,r
    assert r["max_contact_error_model_units"]<1e-5,r
    rows=send(dict(op="sample",model="result.glb",clip="take",bones=["#0","#2"],frames=list(range(7))))
    assert max(math.dist(x["#2"],rows[0]["#2"]) for x in rows)<1e-5
    orig=(folder/"result.glb").read_bytes();assert send(rt,False) and (folder/"result.glb").read_bytes()==orig
    head=b"{'descr': '<f4', 'fortran_order': False, 'shape': (9, 5, 3), }"
    head+=b' '*((-(10+len(head)+1))%64)+b'\n'
    (folder/"tracks.npy").write_bytes(b'\x93NUMPY\x01\x00'+struct.pack('<H',len(head))+head+b''.join(struct.pack('<3f',*v) for fr in frames for v in fr))
    assert send({**rt,"tracks":"tracks.npy","output":"array.glb"})["frames"]==7
    start=dict(op="start",clip="#0",size=96,width=251,output="start.png",cameras="cams.json")
    send(start);assert png(folder/"start.png")==(251,96)
    cam=json.loads((folder/"cams.json").read_text());assert [p["x0"] for p in cam["panels"]]==[0,84,168]
    for panel in cam["panels"]:
        P,K,E=[panel[n] for n in ("P_pixel","K_ortho","world_to_camera")]
        for i in range(3):
            for k in range(4):
                assert abs(sum(K[i][j]*E[j][k] for j in range(4))-P[i][k])<1e-7
    jobs=[dict(op="sheet",clip="#0",size=64,columns=3,output="sheet.png"),dict(op="trails",clip="#0",size=96,markers=["#0",{"bone":"#2","offset":[0,.2,0]}],output="trails.png")]
    with concurrent.futures.ThreadPoolExecutor(2) as pool:
        results=list(pool.map(send,jobs))
    assert send(dict(op="sheet",clip="#0",size=64,phases=[{"from":2,"name":"타격"}],output="hit.png"))["poses"]==8
    assert results[0]["poses"]==7 and png(folder/"sheet.png")== (192,192) and png(folder/"trails.png")== (96,96)
    res=send(dict(op="compare",clips=["#0",dict(clip="take",model="result.glb")],size=64,fps=12,output="compare.mp4"))
    probe=subprocess.check_output(["ffprobe","-v","error","-select_streams","v:0","-show_entries","stream=width,height,nb_frames","-of","json",str(folder/"compare.mp4")])
    info=json.loads(probe)["streams"][0]
    assert [info["width"],info["height"],int(info["nb_frames"])]==[128,128,38] and res["frames"]==38
    # Exact 3-D recovery from independent orthographic projections.
    cams={"H":96,"panels":[{"name":"a","P_pixel":[[10,0,0,48],[0,-10,0,48],[0,0,0,1]]},{"name":"b","P_pixel":[[0,0,10,48],[0,-10,0,48],[0,0,0,1]]}]}
    poses=[(0,0,.2),(.1,1,.2),(.2,.1,.2),(.3,0,.2),(.3,0,.2)]
    views={k:{"joints":{"p":[[48+10*v[axis],48-10*v[1],1] for v in poses]}} for k,axis in [('a',0),('b',2)]}
    (folder/"cal.json").write_text(json.dumps(cams))
    tri=send(dict(op="triangulate",views=views,cameras="cal.json",output_json="tri.json"))
    assert max(math.dist(a,b) for a,b in zip(tri["joints"]["p"],poses))<1e-8
    assert not tri["flagged"] and tri["reprojection"]["p"]["max_px"]<1e-6
    evt=[dict(joint="p",kind="apex"),dict(joint="p",kind="contact",range=[3,4])]
    assert send(dict(op="sync-check",events=evt,views=views))["status"]=="pass"
    viewdir=folder/"perspectives";viewdir.mkdir()
    for name,points in views.items(): (viewdir/(name+".json")).write_text(json.dumps(points))
    (viewdir/"manifest.json").write_text(json.dumps({k:k+".json" for k in views}))
    saved_views=dict(op="batch",root_dir="view-runs",actions=[dict(name="sync",version="v1",steps=[dict(op="sync-check",id="times",views="perspectives/manifest.json",events=evt)])])
    assert send(saved_views)["actions"][0]["steps"][0]["status"]=="executed"
    assert send(saved_views)["actions"][0]["steps"][0]["status"]=="cached"
    with (viewdir/"a.json").open("a") as changed: changed.write(" ")
    assert "new version" in send(saved_views,False)
    delayed=json.loads(json.dumps(views));delayed["b"]["joints"]["p"][1],delayed["b"]["joints"]["p"][3]=delayed["b"]["joints"]["p"][3],delayed["b"]["joints"]["p"][1]
    assert send(dict(op="sync-check",events=evt[:1],views=delayed,tolerance_f=1))["status"]=="fail"
    moved=send(dict(op="mirror-fix",tracks="tracks.json",groups=conf["swap_groups"]))
    assert 3 in moved["corrected_frames"]
    contact=send(dict(op="contact-detect",tracks="tri.json",points={"foot":"p"},height=.02,speed=.01))
    assert contact["contacts"]["foot"]==[True,False,False,False,True]
    game=send(dict(op="game-timing",timing=dict(tell_s=.1,hit_s=.2,recovery_s=.3),source_tell=1,source_hit=4,source_end=8))
    assert game["retime"]==[[0,0],[1,3],[4,6],[8,15]]
    rm=send(dict(op="root-motion",bone="#0",source_clip="#0",mode="in_place",clip="stationary",output="stationary.glb"))
    assert math.dist(rm["world_displacement"][-1],[1,0,0])<1e-6
    flat=send(dict(op="sample",model="stationary.glb",clip="stationary",frames=[0,15,30],bones=["#0"]))
    assert all(math.dist(r["#0"],[0,2,0])<1e-6 for r in flat)
    quality=dict(feet=[{"bone":"#2","contacts":[True]*31}],floor_y=.05,limits=[{"bone":"#1","max_deg":100}],apparel=[dict(primitive=0,body_from="#0",body_to="#2",radius=.5)],event_marker="#0",hit_frame=15,game_duration_s=1.,hold_speed_m_s=.1)
    score=send(dict(op="score",clip="#0",config=quality))
    assert score["measured_metrics"]==9 and score["status"]=="fail"
    assert any(p["op"]=="contact-detect" and p["patch"]=={"mode":"plant_all"} for p in score["suggested_patches"])
    partial=dict(quality,feet=[{"bone":"#2","contacts":[True]*30+[False]}])
    moving=send(dict(op="score",clip="#0",config=partial))
    assert moving["metrics"]["foot_slide_cm"]["status"]=="fail"
    assert all(p["patch"]!={"mode":"plant_all"} for p in moving["suggested_patches"])
    passing=send(dict(op="score",clip="#0",config=quality,thresholds={k:dict(warn=1e9,fail=1e10) for k in score["metrics"]}))
    assert passing["status"]=="pass" and passing["suggested_patches"]==[]
    assert abs(score["metrics"]["foot_slide_cm"]["value"]-100)<1e-4
    diff=send(dict(op="diff",clips=["#0","#0"],markers=["#2"]))
    assert diff["markers"][0]["rms_cm"]==0 and diff["duration_delta_s"]==0
    reviewed=send(dict(op="reference",video="compare.mp4",frames=[0,6,12],output="ref.png",size=64))
    assert reviewed["source_frames"]==38 and abs(reviewed["selected"][1]["pts_s"]-.5)<1e-5
    aligned=send(dict(op="align",source_clip="#0",source_fps=30,video="compare.mp4",fps=12,keys=[dict(clip_frame=0,video_frame=0,curve="hold"),dict(clip_frame=15,video_frame=6,curve=[.2,.1,.8,.9]),dict(clip_frame=30,video_frame=12)],clip="aligned",output="aligned.glb"))
    assert aligned["frames"]==13 and aligned["anchors"][1]["output_frame"]==6
    held=send(dict(op="sample",model="aligned.glb",clip="aligned",fps=12,frames=[0,5,6,12],bones=["#0"]))
    assert [round(x["#0"][0],3) for x in held]==[0,0,.75,1]
    send(dict(op="overlay",video="compare.mp4",source_size=[128,128],views2d={"joints":{"p":[[25,25]]*38,"q":[[80,80]]*38}},edges=[["p","q"]],frames=[0,6,12],output="overlay.png",size=64))
    assert png(folder/"overlay.png")==png(folder/"ref.png") and (folder/"overlay.png").read_bytes()!=(folder/"ref.png").read_bytes()
    track={"joints":{"p":[[25,25]]*38,"q":[[80,80]]*38}}
    (folder/"views").mkdir(exist_ok=True)
    (folder/"views/track.json").write_text(json.dumps(track))
    (folder/"views/panels.json").write_text(json.dumps({"main":"track.json"}))
    overlay_job=dict(op="overlay",video="compare.mp4",source_size=[128,128],edges=[["p","q"]],frames=[0,6,12],size=64)
    for i,views in enumerate([{"main":track},{"main":"views/track.json"},"views/track.json","views/panels.json"]):
        dest=f"overlay-{i}.png"
        job=dict(overlay_job,views2d=views,output=dest)
        assert send(dict(job,dry_run=True))["preview"]["source_frames"]==38 and not (folder/dest).exists()
        send(job)
        assert (folder/dest).read_bytes()==(folder/"overlay.png").read_bytes()
    for dry in [True,False]:
        job=dict(overlay_job,output="ambiguous.png",dry_run=dry)
        assert "one panel" in send(dict(job,views2d={"a":track,"b":track}),False)
        assert "missing views2d joint q" in send(dict(job,views2d={"joints":{"p":[None]*38}}),False)
        assert not (folder/"ambiguous.png").exists()
    assert send(dict(op="trails",clip="#0",skeleton=True,hit_frame=15,size=64,output="bones.png"))["skeleton_edges"]==2
    manifest=dict(op="batch",root_dir="versioned",actions=[dict(name="alien",version="v1",steps=[dict(id="export",**{k:v for k,v in rt.items() if k!="output"},model="creature.gltf"),dict(id="poses",op="sheet",model="@export",clip="take",size=64,phases=[{"from":0,"name":"예고"}])])])
    plan=send({**manifest,"dry_run":True});assert not (folder/"versioned").exists()
    assert len(plan["actions"][0]["steps"])==3
    first=send(manifest);second=send(manifest);assert all(v["status"]=="cached" for v in second["actions"][0]["steps"])
    stdin_run=subprocess.run([EXE,"batch","--json","-"],input=json.dumps(manifest).encode(),cwd=folder,capture_output=True,timeout=50)
    assert stdin_run.returncode==0 and all(s["status"]=="cached" for s in json.loads(stdin_run.stdout)["result"]["actions"][0]["steps"]),(stdin_run.stdout,stdin_run.stderr)
    assert (folder/"versioned/alien/v1/metrics.json").is_file()
    (folder/"map.json").write_text(json.dumps({**conf,"fast_speed":.7}))
    assert "new version" in send(manifest,False)
    help_text=subprocess.check_output([EXE,"--help"],encoding="utf8")
    assert "triangulate" in help_text and "serve" in help_text
    assert "source_range" in json.loads(subprocess.check_output([EXE,"retarget","--schema"]))["properties"]
    edit={**rt,"tracks":"tracks.json","source_range":[1,5],"cut":[[2,2],[4,4]],"retime":[[1,0],[3,2],[5,4]],"calib_frames":[1,2],"rotation_sigma":1.2,"hit_frame":2,"idle_in_s":0.01,"idle_from_s":0.09,"output":"edited.glb"}
    e=send(edit)
    assert e["source_frames"]==[1,3,3,5,5] and e["source_contact_frames"]==[1,3,3,5,5]
    assert e["calib_frames"]==[1,2]
    q=send(dict(op="score",model="edited.glb",clip="take",fps=30,config={"feet":[{"bone":"#2","contacts":[True,False]}]}))
    assert q["warnings"] and q["metrics"]["foot_slide_cm"]["value"] is not None
    cfg=dict(op="game-timing",timing={"tell_s":0,"hit_s":0.1,"recovery_s":0.5},source_tell=60,source_hit=70,source_end=154,dry_run=True)
    assert send(cfg)["preview"]["retime"][0]==[60,0] and "collapse" in send({**cfg,"source_hit":60},False)
    assert len(send(dict(op="diff",clips=["#0","#0","#0"],markers=["#2"]))["comparisons"])==2
    cc=send(dict(op="contact-detect",tracks="tri.json",points={"foot":"p"},mode="plant_all",meters_per_unit=2))
    assert cc["contacts"]["foot"]==[True]*5 and cc["meters_per_unit"]==2
    video=dict(video="compare.mp4",crop=[0,64],label="REF",keys=[dict(video_frame=2,clip_frame=0),dict(video_frame=6,clip_frame=4)])
    mixed=send(dict(op="compare",clips=[video,"#0"],fps=12,size=64,output="mixed.mp4"))
    assert mixed["frames"]==38 and mixed["rendered_frames"]<mixed["frames"]
    ex=send(dict(op="trails",clip="#0",video="compare.mp4",source_frames=[2,3,6],views2d={"joints":{"p":[[5,5]]*38}},markers=["#2"],rotation_axes=True,size=64,output="ex.png"))
    assert ex["video_samples"]==38 and len(ex["rotations"])==1 and png(folder/"ex.png")== (128,64)
    fresh=cam
    panels={p["name"]:{"joints":{"p":[[sum(v*x for v,x in zip(row,[*pt,1])) for row in p["P_pixel"][:2]] for pt in poses]}} for p in fresh["panels"]}
    recovered=send(dict(op="triangulate",cameras=fresh,views=panels,smooth=False))
    assert max(math.dist(a,b) for a,b in zip(recovered["joints"]["p"],poses))<1e-8
    # Completely anonymous scaled skeletons use geometry, hierarchy and source anatomy alone.
    body={"pelvis":(None,[0,1,0]),"chest":("pelvis",[0,1.52,0]),"head":("chest",[0,1.96,0])}
    for side,sign in [("L",1),("R",-1)]:
        for chain,parent,coords in [(["hip","knee","ankle"],"pelvis",[(.15,1,0),(.17,.55,.05),(.17,.08,0)]),(["shoulder","elbow","wrist"],"chest",[(.24,1.54,0),(.54,1.38,0),(.79,1.18,0)])]:
            for k,xyz in zip(chain,coords):
                name=k+"."+side;body[name]=(parent,[sign*xyz[0],*xyz[1:]]);parent=name
    names=list(body)
    joints={k:[p[:] for _ in range(9)] for k,(_,p) in body.items()}
    for i in range(9):joints["wrist.L"][i][2]=.2*math.sin(i/3)
    track={"fps":30,"space":"gltf_y_up","joints":joints}
    (folder/"unknown.json").write_text(json.dumps(track))
    for scale in [.7,2.4]:
        model=json.loads((folder/"creature.gltf").read_text());model.pop("animations");nodes=[]
        for k,(parent,xyz) in body.items():
            origin=body[parent][1] if parent else [0,0,0]
            kids=[i for i,key in enumerate(names) if body[key][0]==k]
            node={"translation":[scale*(v-o) for v,o in zip(xyz,origin)]}
            if kids:node["children"]=kids
            nodes.append(node)
        n=len(nodes);nodes.append({"mesh":0,"skin":0});model.update(nodes=nodes,skins=[{"joints":list(range(n))}],scenes=[{"nodes":[0,n]}])
        path=f"unknown-{scale}.gltf";(folder/path).write_text(json.dumps(model))
        out=send(dict(op="retarget",model=path,tracks="unknown.json",source_space="gltf_y_up",clip="automatic",output=f"unknown-{scale}.glb"))
        assert out["rig"]["geometry_roles"]>=12 and out["frames"]==9
        for k in ["wrist.L","wrist.R","hip.L","ankle.R"]:assert out["rig"]["nodes"][k]=="#"+str(names.index(k)),out["rig"]
    # Cold simultaneous AI clients must receive EOF even while the singleton remains alive.
    env={**os.environ,"FORMFRAME_TEST_NAMESPACE":uuid.uuid4().hex}
    request=json.dumps(dict(op="game-timing",timing=cfg["timing"],source_tell=60,source_hit=70,source_end=154)).encode()
    caller_dir=folder/"cold-client";caller_dir.mkdir()
    def cold(i):
        flags = ["--auto-start"] if i % 2 else []
        if i: flags += ["--pipe", f"agent-{i}"]
        child=subprocess.run([EXE,"submit","--json",*flags,"-"],input=request,capture_output=True,env=env,cwd=caller_dir,timeout=12)
        assert child.returncode==0,(child.stdout,child.stderr)
        return json.loads(child.stdout)["metrics"]["server_pid"]
    with concurrent.futures.ThreadPoolExecutor(8) as pool: pids=list(pool.map(cold,range(8)))
    try:
        assert len(set(pids))==1 and pids[0]!=server.pid
        caller_dir.rmdir()
    finally:
        for pid in set(pids): os.kill(pid,15)
    assert server.poll() is None
    # Measure active encoders from process lifecycle events, with a blocking queue.
    while not events.empty(): events.get_nowait()
    sequence=[dict(op="compare",clips=["#0"],size=96,fps=12,output=f"concurrent{i}.mp4") for i in range(3)]
    with concurrent.futures.ThreadPoolExecutor(3) as pool: list(pool.map(send,sequence))
    active=set();max_active=0
    for _ in range(6):
        e=events.get(timeout=5)
        if e["event"]=="encoder_started": active.add(e["pid"]);max_active=max(len(active),max_active)
        else: active.remove(e["pid"])
    assert max_active==1 and not active
    assert (folder/"concurrent0.mp4").read_bytes()==(folder/"concurrent1.mp4").read_bytes()
    if os.name == "nt":
        stop_job=folder/"parent-death.json";stop_job.write_text(json.dumps(dict(op="compare",model="creature.gltf",clips=["#0"],size=768,fps=60,output="interrupted.mp4")))
        client=subprocess.Popen([EXE,"submit",str(stop_job)],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        try:
            e=events.get(timeout=10);assert e["event"]=="encoder_started"
            kernel=ctypes.WinDLL("kernel32",use_last_error=True)
            kernel.OpenProcess.restype=wintypes.HANDLE
            h=kernel.OpenProcess(0x100000,False,e["pid"]);assert h
            try:
                assert kernel.WaitForSingleObject(wintypes.HANDLE(h),0)==258
                server.kill();server.wait(timeout=5)
                assert kernel.WaitForSingleObject(wintypes.HANDLE(h),5000)==0
            finally: kernel.CloseHandle(wintypes.HANDLE(h))
            assert not (folder/"interrupted.mp4").exists()
        finally: client.wait(timeout=5)
    print("PASS anonymous clip, duplicate bone IDs, cubic interpolation, FK, JSON/NPY, spike and swap repair, planted IK, anchored retime, GLB round trip, atomic output, orthographic matrices, PNG, four-view/speed MP4, singleton and concurrent requests.")


def wave_seven(folder, send, events, rt):
    background = {"async": True}
    def wait(job):
        reply = send(dict(op="job-wait", job_id=job["job_id"], timeout_ms=45000))
        assert not reply["timed_out"], reply
        return reply["jobs"][0]

    shot = dict(op="shot", model="creature.gltf", clip="#0", size=384, end_frame=29,
                quality="balanced", floor=True, output="parallel.mp4")
    start = time.perf_counter()
    queued = send({**shot, **background})
    turnaround = time.perf_counter() - start
    assert queued["status"] == "queued" and Path(queued["planned_output"]) == folder/"parallel.mp4"
    completed = wait(queued)
    assert completed["status"] == "done" and completed["progress"] == {"done":30,"total":30}, completed
    metrics = completed["metrics"]
    assert metrics["wall_s"] > turnaround and metrics["gpu_dedicated_sample_peak_bytes"] == 0, (turnaround, metrics)
    assert metrics["process_lifetime_peak_bytes"] < 500_000_000
    probe = subprocess.check_output(["ffprobe","-v","error","-select_streams","v:0","-show_entries","stream=nb_frames","-of","csv=p=0",folder/"parallel.mp4"])
    assert int(probe) == 30
    assert send(dict(op="job-status",job_id=queued["job_id"]))["status"] == "done"
    assert "shot.model: file not found" in send(dict(shot,model="missing.gltf",**background),False)

    doc, _, _ = pbr_fixture(folder)
    attr = doc["meshes"][0]["primitives"][0]["attributes"]
    attr["TEXCOORD_0"] = attr["TEXCOORD_1"]
    (folder/"uv.gltf").write_text(json.dumps(doc))
    bake = dict(op="bake-maps",high="uv.gltf",low="uv.gltf",size=256,maps=["base_color","normal","ao"])
    baked = wait(send(dict(bake,output="parallel.glb",**background)))
    assert baked["status"] == "done" and baked["metrics"]["gpu_dedicated_sample_peak_bytes"] == 0, baked
    assert baked["metrics"]["process_lifetime_peak_bytes"] < 500_000_000
    namespace = os.environ["FORMFRAME_TEST_NAMESPACE"]
    os.environ["FORMFRAME_TEST_NAMESPACE"] = uuid.uuid4().hex
    serial = subprocess.Popen([EXE,"serve","--threads","1"],cwd=folder,stderr=subprocess.PIPE)
    try:
        assert b"ready" in serial.stderr.readline()
        serial_shot = wait(send(dict(shot,output="serial.mp4",**background)))
        assert serial_shot["status"] == "done"
        serial_time = serial_shot["metrics"]["wall_s"]
        serial_bake = wait(send(dict(bake,output="serial.glb",**background)))
        assert serial_bake["status"] == "done"
        for ext in ["mp4","glb"]:
            assert (folder/("serial."+ext)).read_bytes() == (folder/("parallel."+ext)).read_bytes()
    finally:
        serial.kill(); serial.wait(timeout=5)
        os.environ["FORMFRAME_TEST_NAMESPACE"] = namespace
    print(f"Wave 7 shot 384x384x30: queued {turnaround:.4f}s, one thread {serial_time:.4f}s, two threads {metrics['wall_s']:.4f}s, speedup {serial_time/metrics['wall_s']:.3f}x, peak {metrics['process_lifetime_peak_bytes']} bytes",flush=True)

    print(f"Wave 7 bake 256px: one thread {serial_bake['metrics']['wall_s']:.4f}s, two threads {baked['metrics']['wall_s']:.4f}s, speedup {serial_bake['metrics']['wall_s']/baked['metrics']['wall_s']:.3f}x, peak {baked['metrics']['process_lifetime_peak_bytes']} bytes",flush=True)
    config = dict(feet=[dict(bone="#2",contacts=[True]*31)],floor_y=.05,
                  limits=[dict(bone="#1",max_deg=100)],apparel=[dict(primitive=0,body_from="#0",body_to="#2",radius=.5)],
                  event_marker="#0",hit_frame=4,game_duration_s=1.,hold_speed_m_s=.1)
    keys = send(dict(op="score",clip="#0",config=config))["metrics"]
    for version in ["fail","pass"]:
        thresholds = {k:dict(warn=1e9,fail=1e10) for k in keys}
        if version == "fail":
            thresholds["jitter_m_s2"] = dict(warn=-2,fail=-1)
        steps = [dict({k:v for k,v in rt.items() if k!="output"},id="take",model="creature.gltf"),
                 dict(id="qa",op="score",model="@take",clip="take",config=config,thresholds=thresholds),
                 dict(id="sheet",op="sheet",model="@take",clip="take",size=64),
                 dict(id="trail",op="trails",model="@take",clip="take",size=64,markers=["#2"]),
                 dict(id="video",op="compare",model="@take",clips=["take"],size=64,only_if_pass="@qa",**background)]
        batch = dict(op="batch",root_dir="dag",actions=[dict(name="review",version=version,steps=steps)])
        rows = send(batch)["actions"][0]["steps"]
        assert [s["id"] for s in rows] == [s["id"] for s in steps]
        last = rows[-1]
        if version == "fail":
            assert last["status"] == "skipped" and last["reason"].endswith("was fail"),last
        else:
            assert last["status"] == "queued" and wait(last)["status"] == "done",last
            assert Path(last["receipt"]).is_file() and send(batch)["actions"][0]["steps"][-1]["status"] == "cached"

    chain = [dict(id="asset",op="make-model",script="mesh = box(1, 1, 1)",**background),
             dict(id="probe",op="inspect",model="@asset",compact=True,**background)]
    manifest = dict(op="batch",root_dir="dag",actions=[dict(name="chain",version="v1",steps=chain)],**background)
    invalid = dict(manifest,actions=[dict(name="bad",version="v1",steps=[chain[0],dict(chain[1],**{"async":False})])])
    assert "synchronous step cannot depend on async step @asset" in send(invalid,False)
    top = wait(send(manifest))
    assert top["status"] == "done",top
    children = top["result"]["actions"][0]["steps"]
    assert all(c["status"] == "queued" for c in children)
    child = wait(children[1])
    assert child["status"] == "done" and child["result"]["node_count"] > 0,child
    assert all(Path(c["receipt"]).is_file() for c in children)
    while not events.empty(): events.get_nowait()
    job = send(dict(op="compare",clips=["#0"],size=768,fps=60,output="cancel.mp4",**background))
    event = events.get(timeout=10)
    assert event["event"] == "encoder_started"
    if os.name == "nt":
        kernel=ctypes.WinDLL("kernel32",use_last_error=True)
        kernel.OpenProcess.restype=wintypes.HANDLE
        handle=kernel.OpenProcess(0x100000,False,event["pid"]); assert handle
        try:
            assert send(dict(op="job-wait",job_id=job["job_id"],timeout_ms=0))["timed_out"]
            send(dict(op="job-cancel",job_id=job["job_id"]))
            assert wait(job)["status"] == "canceled"
            assert kernel.WaitForSingleObject(wintypes.HANDLE(handle),0)==0
        finally:
            kernel.CloseHandle(wintypes.HANDLE(handle))
    else:
        assert send(dict(op="job-wait",job_id=job["job_id"],timeout_ms=0))["timed_out"]
        send(dict(op="job-cancel",job_id=job["job_id"]))
        assert wait(job)["status"] == "canceled"
    assert not list(folder.rglob("*.part")) and not (folder/"cancel.mp4").exists()
    listing = send(dict(op="job-list",status="canceled"))["jobs"]
    assert [s["job_id"] for s in listing] == [job["job_id"]]
    both = send(dict(op="job-wait",job_ids=[job["job_id"],queued["job_id"]]))
    assert [s["status"] for s in both["jobs"]] == ["canceled","done"]


def wave_eight(folder, send):
    import wave
    shot=dict(op="shot",model="creature.gltf",size=64,end_frame=4,fps=24,
              camera_keys=[dict(frame=f,pos=[0,1.3,z],target=[0,1.3,0],fov_deg=v) for f,z,v in [(0,3,38),(4,2,42)]],
              shake=dict(frame=2,duration_f=2,amplitude=.01),background=[0,0,0],
              light_keys=[dict(frame=f,key_dir=[0,0,1],key_intensity=i,key_color=[1,0,0],ambient=[0,0,0],fill_intensity=0,rim_intensity=0) for f,i in [(0,0),(4,3)]],
              track_space="unity",appearance="clay")
    result=send(dict(shot,format="png_seq",output="render",camera_out="cam.json",light_track_out="light.json"))
    load=lambda name: json.loads((folder/name).read_text())
    cams,lights=load("cam.json"),load("light.json")
    assert cams["space"]==lights["space"]=="unity" and cams["width"]==cams["height"]==64
    assert len(cams["frames"])==len(lights["frames"])==result["frames"]==5
    assert result["camera_summary"]==dict(start_pos=[0,1.3,-3],end_pos=[0,1.3,-2],fov_range=[38,42])
    for f,(c,l) in enumerate(zip(cams["frames"],lights["frames"])):
        assert c["frame"]==l["frame"]==f and c["time_s"]==l["time_s"]==f/24
        assert abs(l["key_intensity"]-.75*f)<1e-8 and l["key_dir"]==[0,0,-1]
        assert c["fov_deg"]==38+f and c["pos"][2]==-3+.25*f
        assert (math.dist(c["shake_offset"],[0,0,0])>0)==(f in [2,3])
    def pixels(f):
        p=folder/"render"/f"rgb_{f:04}.png"
        return subprocess.check_output(["ffmpeg","-nostdin","-v","error","-i",str(p),"-f","rawvideo","-pix_fmt","rgb24","pipe:1"])
    dark,bright=pixels(0),pixels(4)
    assert max(dark)==0 and sum(bright[0::3])>5000 and max(bright[1::3])==max(bright[2::3])==0
    media=lambda:set(folder.rglob("*.png"))|set(folder.rglob("*.mp4"))
    before=media()
    zero=dict(shot,passes=[],camera_out="pre-cam.json",light_track_out="pre-light.json",background=dict(image="unused-image.dat"))
    # A nonexistent backdrop exercises the track-only path in standalone and cached shots.
    r=send(zero)
    ms=send.metrics["wall_s"]*1000
    assert send.metrics["encoder_peak_bytes"]==0
    assert r["encoder"]=="none" and not r["outputs"] and media()==before
    assert cams==load("pre-cam.json") and lights==load("pre-light.json")
    for safe in [False, True]:
        path="safe.glb" if safe else "regular.glb"
        edit=dict(op="clip-edit",model="creature.gltf",source_clip="#0",clip="Export",output=path)
        if safe: edit["keep_static_bones"]=True
        send(edit)
        data=(folder/path).read_bytes()
        n=struct.unpack_from("<I",data,12)[0]
        doc=json.loads(data[20:20+n])
        anim=doc["animations"][-1]
        channels=[c for c in anim["channels"] if c["target"]==dict(node=1,path="rotation")]
        assert bool(channels)==safe
        if safe:
            sampler=anim["samplers"][channels[0]["sampler"]]
            for field,fmt,expected in [("input","2f",(0,1)),("output","8f",(0,0,0,1)*2)]:
                acc=doc["accessors"][sampler[field]]
                view=doc["bufferViews"][acc["bufferView"]]
                assert acc["count"]==2 and struct.unpack_from("<"+fmt,data,28+n+view["byteOffset"]+acc.get("byteOffset",0))==expected
    rate=22050
    pcm=bytearray(rate*8*2)
    for beat in range(16):
        for i in range(220):
            value=(28000 if beat%4==0 else 12000)*math.exp(-i/45)*math.cos(i*.25)
            struct.pack_into("<h",pcm,2*(beat*rate//2+i),round(value))
    with wave.open(str(folder/"click.wav"),"wb") as wav:
        wav.setparams((1,2,rate,0,"NONE",""))
        wav.writeframes(pcm)
    spec={"op":"beat-detect","audio":"click.wav"}
    analysis=send(spec)
    beat_ms=send.metrics["wall_s"]*1000
    gpu=send.metrics["gpu_dedicated_sample_peak_bytes"]
    assert gpu in (0,None)
    peak=send.metrics["process_lifetime_peak_bytes"]+send.metrics["encoder_peak_bytes"]
    assert peak<500_000_000
    assert 118<=analysis["bpm"]<=122 and analysis["confidence"]>0
    for name,count,step in [("beats",16,.5),("downbeats",4,2),("onsets",16,.5)]:
        times=analysis[name+"_s"]
        assert len(times)==count and all(abs(t-i*step)<.035 for i,t in enumerate(times)),times
        assert analysis[name+"_frames"]==[round(t*30) for t in times]
    assert analysis["energy_peaks_s"]
    queued=send({**spec,"async":True,"max_duration_s":4})
    job=send(dict(op="job-wait",job_id=queued["job_id"]))["jobs"][0]
    assert job["status"]=="done" and job["result"]["duration_s"]==4
    assert len(job["result"]["beats_s"])==8,job["result"]
    manifest=dict(op="batch",root_dir="batch",actions=[dict(name="pv",version="v1",steps=[
        dict(spec,id="beats"),dict(zero,id="shot",fps="@beats.result.bpm",camera_out="batch-camera.json",light_track_out="batch-light.json")])])
    for status in ["executed","cached"]:
        results=send(manifest)["actions"][0]["steps"]
        assert all(r["status"]==status for r in results)
        assert load("batch-camera.json")["fps"]==analysis["bpm"]
    dry=dict(manifest,dry_run=True,actions=[dict(name="paths",version="v1",steps=[
        dict(zero,id="paths",camera_out="planned-camera.json",light_track_out="planned-light.json"),
        dict(op="beat-detect",id="camera_path",audio="@paths.camera_track"),
        dict(op="beat-detect",id="light_path",audio="@paths.light_track")])])
    assert all(r["status"]=="planned" for r in send(dry)["actions"][0]["steps"])
    print(f"Wave 8: dedicated GPU sample {gpu} bytes, 5 track-only frames {ms:.2f} ms, 8 s audio {beat_ms:.2f} ms, {analysis['bpm']:.2f} BPM, process + encoder peak {peak} bytes")


def mesh_buffer():
    data = bytearray()
    views, accessors = [], []
    def accessor(fmt, kind, component, rows):
        while len(data) % 4:
            data.append(0)
        start = len(data)
        for row in rows:
            data.extend(struct.pack("<"+fmt, *row))
        views.append(dict(buffer=0, byteOffset=start, byteLength=len(data)-start))
        accessors.append(dict(bufferView=len(views)-1, componentType=component, type=kind, count=len(rows)))
        return len(accessors)-1
    return data,views,accessors,accessor


def wave_nine(folder, send):
    # Two rigidly weighted prisms, with an animated shoulder and a wrist marker.
    data,views,accessors,accessor=mesh_buffer()
    def prism(x, y, z):
        return [(a,b,c) for a in x for b in y for c in z]
    verts = prism((-.13,.13),(-.85,.18),(-.12,.12)) + prism((0,1.05),(-.09,.09),(-.09,.09))
    faces = []
    for offset in (0,8):
        for a,b,c,d in [(0,1,3,2),(4,5,7,6),(0,4,5,1),(2,3,7,6),(0,2,6,4),(1,3,7,5)]:
            faces.extend(tuple(offset+i for i in tri) for tri in [(a,b,c),(a,c,d)])
    angles = [-32,-22,-12,-2,8,18,28]
    fps, size = 10, 128
    attrs = dict(POSITION=accessor("3f","VEC3",5126,verts),
                 JOINTS_0=accessor("4B","VEC4",5121,[(i//8,0,0,0) for i in range(16)]),
                 WEIGHTS_0=accessor("4f","VEC4",5126,[(1,0,0,0)]*16))
    indices = accessor("H","SCALAR",5123,[(i,) for f in faces for i in f])
    times = accessor("f","SCALAR",5126,[(i/fps,) for i in range(len(angles))])
    rots = accessor("4f","VEC4",5126,[(0,0,math.sin(math.radians(a)/2),math.cos(math.radians(a)/2)) for a in angles])
    doc = dict(asset=dict(version="2.0"),scene=0,scenes=[dict(nodes=[0,3])],
               nodes=[dict(name="pelvis",children=[1]),dict(name="upper_arm",children=[2]),dict(name="wrist",translation=[1,0,0]),dict(mesh=0,skin=0)],
               meshes=[dict(primitives=[dict(attributes=attrs,indices=indices)])],skins=[dict(joints=[0,1,2])],
               animations=[dict(name="raise",samplers=[dict(input=times,output=rots)],channels=[dict(sampler=0,target=dict(node=1,path="rotation"))])],
               buffers=[dict(byteLength=len(data),uri="arm.bin")],bufferViews=views,accessors=accessors)
    (folder/"arm.bin").write_bytes(data)
    (folder/"arm.gltf").write_text(json.dumps(doc))
    send(dict(op="start",model="arm.gltf",clip="@rest",size=size,height_fraction=.60,output="triptych.png",cameras="cams.json"))
    cams=json.loads((folder/"cams.json").read_text())["panels"]
    # Independent scan conversion uses the published start calibration and known joint rotations.
    frames=[]
    for angle in angles:
        t=math.radians(angle)
        points=verts[:8]+[(x*math.cos(t)-y*math.sin(t),x*math.sin(t)+y*math.cos(t),z) for x,y,z in verts[8:]]
        frame=bytearray([32])*(3*size*size)
        for panel in cams:
            projected=[tuple(sum(a*b for a,b in zip(row,(*v,1))) for row in panel["P_pixel"][:2]) for v in points]
            for face in faces:
                triangle=[projected[i] for i in face]
                for y in range(size):
                    cuts=[x+(y+.5-v)*(u-x)/(w-v) for (x,v),(u,w) in zip(triangle,triangle[1:]+triangle[:1]) if (v>y+.5)!=(w>y+.5)]
                    if cuts:
                        a=max(0,math.ceil(min(cuts)-.5)); b=min(size,math.ceil(max(cuts)-.5))
                        if a<b:
                            start=y*3*size+panel["x0"]
                            frame[start+a:start+b]=bytes([222])*(b-a)
        frames.append(frame)
    def video(name,frames):
        subprocess.run(["ffmpeg","-nostdin","-v","error","-f","rawvideo","-pixel_format","gray","-video_size",f"{size*3}x{size}","-framerate",str(fps),"-i","pipe:0","-c:v","ffv1",str(folder/name)],input=b"".join(frames),check=True)
    video("source.mkv",frames)
    video("shifted.mkv",[bytearray([32])*len(frames[0])]*2+frames)
    send(dict(op="clip-edit",model="arm.gltf",source_clip="raise",clip="noisy",fps=fps,output="noisy.glb",
              deltas=[dict(bone="upper_arm",from_frame=0,to_frame=len(angles)-1,rot_deg=[0,0,20])]))
    common=dict(model="noisy.glb",fps=fps,video="source.mkv",cameras="cams.json")
    score=send(dict(common,op="score",clip="noisy"))
    metric=score["metrics"]["silhouette_iou_pct"]
    assert metric["status"] in ("warn","fail") and any(x["op"]=="silhouette-fit" for x in score["suggested_patches"]),score
    fit=dict(common,op="silhouette-fit",source_clip="noisy",bones=["upper_arm"],fit_root=False,iterations=3,keyframes=[0,3,6],clip="fitted",output="fitted.glb")
    result=send(fit)
    metrics=send.metrics.copy()
    before,after=(result[k] for k in ("mean_iou_before_pct","mean_iou_after_pct"))
    assert abs(metric["value"]-before)<.001 and after>before+10,result
    rescored=send(dict(common,op="score",model="fitted.glb",clip="fitted"))
    assert abs(after-rescored["detail"]["silhouette"]["mean_iou_pct"])<.2
    def wrists(model,clip):
        return [x["wrist"] for x in send(dict(op="sample",model=model,clip=clip,fps=fps,bones=["wrist"],frames=list(range(len(angles)))))]
    truth=wrists("arm.gltf","raise")
    error=lambda points:sum(math.dist(a,b) for a,b in zip(points,truth))
    assert error(wrists("fitted.glb","fitted"))<.4*error(wrists("noisy.glb","noisy"))
    video("mask.mkv",[bytearray(255 if p>128 else 0 for p in frame) for frame in frames])
    mask_score=send(dict(common,op="score",clip="noisy",mask_video="mask.mkv",source_frames=list(range(len(frames)))))
    assert abs(mask_score["metrics"]["silhouette_iou_pct"]["value"]-before)<1.0
    batch_step=dict(fit,id="fix",retime=[[0,0],[6,6]],iterations=1)
    del batch_step["output"]
    queued=send(dict(op="batch",root_dir="batch9",actions=[dict(name="pose",version="v1",steps=[batch_step])],**{"async":True}))
    completed=send(dict(op="job-wait",job_id=queued["job_id"],timeout_ms=30000))
    assert not completed["timed_out"] and completed["jobs"][0]["status"]=="done" and list((folder/"batch9").rglob("clip/fix.glb")),completed
    aligned=send(dict(fit,model="arm.gltf",source_clip="raise",video="shifted.mkv",auto_align_frames=True,output="aligned.glb"))
    assert aligned["matched_source_frames"]==list(range(2,2+len(angles))),aligned
    send(dict(op="compare",model="noisy.glb",fps=fps,size=size,clips=[dict(clip="noisy",overlay=dict(video="source.mkv",cameras="cams.json",panel="front",diff_silhouette=True))],output="diff.mp4"))
    raw=subprocess.check_output(["ffmpeg","-nostdin","-v","error","-i",str(folder/"diff.mp4"),"-f","rawvideo","-pix_fmt","rgb24","pipe:1"])
    assert len(raw)%(size*size*6)==0
    pixels=list(zip(*[iter(raw[:size*size*3])]*3))
    for color in [(60,215,95),(245,70,70),(75,145,250)]:
        assert sum(max(abs(a-b) for a,b in zip(p,color))<35 for p in pixels)>10,color
    assert metrics["process_lifetime_peak_bytes"]+metrics["encoder_peak_bytes"]<500_000_000 and metrics["gpu_dedicated_sample_peak_bytes"] in (None,0),metrics
    print(f"Wave 9 IoU {before:.3f}% -> {after:.3f}%, matches {aligned['matched_source_frames']}, metrics {metrics}",flush=True)


def visibility(folder, send):
    size = 96
    def pixels(path):
        data = path.read_bytes()
        i, blocks = 8, []
        while i < len(data):
            n, = struct.unpack_from(">I", data, i)
            if data[i+4:i+8] == b"IDAT":
                blocks.append(data[i+8:i+8+n])
            i += 12+n
        raw = zlib.decompress(b"".join(blocks))
        stride = 1+size*3
        return [raw[i:i+3] for y in range(size) for i in range(y*stride+1, (y+1)*stride, 3)]

    def render(tag, model, pos, target, **fields):
        path = folder/(tag+".png")
        send(dict(op="shot", actors=[dict(model=str(model), scale=fields.pop("scale", [1,1,1]))],
                  frame=0, size=size, output=str(path), passes=["rgb","mask"], floor=False,
                  camera=dict(pos=pos, target=target, fov_deg=60), **fields))
        return pixels(path), pixels(path.with_stem(tag+"_mask"))

    triangle = json.loads((folder/"creature.gltf").read_text())
    triangle["nodes"] = [dict(mesh=0)]
    triangle["scenes"] = [dict(nodes=[0])]
    for k in ("animations","skins"):
        del triangle[k]
    prim = triangle["meshes"][0]["primitives"][0]
    prim.update(material=0, attributes=dict(POSITION=0))
    for label, material in [("omitted", {}), ("single", dict(doubleSided=False)), ("double", dict(doubleSided=True))]:
        triangle["materials"] = [material]
        for mirrored in (False, True):
            name = f"{label}-{mirrored}"
            triangle["nodes"][0]["scale"] = [-1 if mirrored else 1,1,1]
            model = folder/(name+".gltf")
            model.write_text(json.dumps(triangle))
            for front in (False, True):
                for actor_sign in (1, -1):
                    _, mask = render(f"{name}-{front}-{actor_sign}", model, [0,1.3,2 if front else -2], [0,1.3,0], scale=[actor_sign,1,1])
                    covered = sum(p != bytes(3) for p in mask)
                    assert (covered > 100 if front or label == "double" else covered == 0), (name, front, actor_sign, covered)

    skin = json.loads((folder/"creature.gltf").read_text())
    for joint_sign, node_sign in [(-1, 1), (1, -1), (-1, -1)]:
        skin["nodes"][0]["scale"] = [joint_sign,1,1]
        skin["nodes"][3]["scale"] = [node_sign,1,1]
        name = f"skin-{joint_sign}-{node_sign}"
        model = folder/(name+".gltf")
        model.write_text(json.dumps(skin))
        for front in (False, True):
            _, mask = render(f"{name}-{front}", model, [0,1.3,2 if front else -2], [0,1.3,0])
            covered = sum(p != bytes(3) for p in mask)
            assert (covered > 100 if front else covered == 0), (name, front, covered)

    fixtures_env = os.environ.get("FORMFRAME_EXTERNAL_FIXTURES", "").strip()
    fixtures = json.loads(Path(fixtures_env).read_text(encoding="utf-8")) if fixtures_env and Path(fixtures_env).exists() else []
    for entry in fixtures:
        model, pos, target, names = Path(entry["model"]), entry["pos"], entry["target"], entry["names"]
        if not model.exists():
            print(f"External visibility fixture unavailable: {model}", flush=True)
            continue
        rgb, mask = render(model.stem, model, pos, target)
        data = model.read_bytes()
        length, = struct.unpack_from("<I", data, 12)
        nodes = json.loads(data[20:20+length])["nodes"]
        counts = {}
        for name in names:
            index = next(i for i, node in enumerate(nodes) if node.get("name") == name)
            color = struct.pack("<I", (index+1)*0x9e3779)[:3]
            counts[name] = mask.count(color)
            assert counts[name] > 2, (model, name, counts)
            if name == "Head":
                counts["visible_skin"] = sum(min(p) > 50 and p[1] > p[0]+3 for p, m in zip(rgb, mask) if m == color)
                assert counts["visible_skin"] > 50, counts
        print(f"Visible pixels at {size}x{size} in {model.name}: {counts}", flush=True)


def phase1_lighting(folder, send):
    track = dict(op="shot", actors=[dict(model="creature.gltf"), dict(model="creature.gltf", clip="#0", offset=[1,0,1], rot_deg=[0,90,0])],
                 fps=4, end_frame=4, track_space="unity", passes=[], light_track_out="attached.json",
                 camera=dict(pos=[0,1,3],target=[0,1,0]),
                 point_lights=[dict(id="led",attach_actor=1,attach_bone="#2",offset=[0,.1,.3])],
                 spot_lights=[dict(attach_actor=1,dir=[0,0,1])],
                 light_keys=[dict(frame=0,point_lights=[dict(id="led",intensity=0)]),dict(frame=4,point_lights=[dict(id="led",intensity=4)])])
    send(track)
    frames=json.loads((folder/"attached.json").read_text())["frames"]
    # The root's outgoing cubic tangent is +2 on X; its midpoint is X=0.75.
    for index,z in [(0,-1),(2,-.25),(4,0)]:
        row=frames[index]
        led=row["point_lights"][0]
        assert math.dist(led["pos"], [1.3,.1,z])<1e-6 and led["intensity"]==index, row
        assert math.dist(row["spot_lights"][0]["dir"], [1,0,0])<1e-6, row

    job=dict(op="shot",model="creature.gltf",clip="@rest",frame=0,size=64,quality="balanced",floor=False,
             shadows=False,background=[0,0,0],camera=dict(pos=[0,1.3,2],target=[0,1.3,0]),
             light_keys=[dict(frame=0,ambient=[0,0,0],key_intensity=0,fill_intensity=0,rim_intensity=0)])
    def render(name,**fields):
        path=folder/(name+".png")
        send(dict(job,output=str(path),**fields))
        return subprocess.check_output(["ffmpeg","-nostdin","-v","error","-i",str(path),"-f","rawvideo","-pix_fmt","rgb24","pipe:1"])
    assert max(render("unlit"))==0
    led=dict(pos=[0,1.3,.4],intensity=.3,range=1,color=[0,1,0])
    for tag,lights in [("point",dict(point_lights=[led])),("spot",dict(spot_lights=[dict(led,dir=[0,0,-1])]))]:
        rgb=render(tag,**lights)
        assert max(rgb[1::3])>100 and max(rgb[0::3])==max(rgb[2::3])==0,tag
    assert max(render("out-of-range",point_lights=[dict(led,range=.2)]))==0
    assert max(render("outside-cone",spot_lights=[dict(led,dir=[0,0,1])]))==0
    options=dict(material_overrides=[{"match":"*","emissive":[6,1,.2]}],tonemap_mode="agx",
                 vignette=.2,grain=dict(strength=.015,size=2),color_balance=dict(gain=[.9,1,1]))
    plain=render("emission",**options)
    glow=render("emission-bloom",bloom=dict(threshold=2,intensity=.7,radius=8),**options)
    assert sum(b>a+5 for a,b in zip(plain,glow))>30
    assert glow==render("emission-repeat",bloom=dict(threshold=2,intensity=.7,radius=8),**options)
    print("PASS Local illumination, animated bone and Unity light tracks, HDR emission bloom and repeatable grading.")


def part_fixture(folder, kind="wave10", *, cloak=False):
    data,views,accessors,accessor=mesh_buffer()
    nodes,positions,weights,indices=[],[],[],[]
    def bone(name,parent,offset,box=None):
        i=len(nodes)
        nodes.append(dict(name=name,translation=offset,children=[]))
        if parent is not None: nodes[parent]["children"].append(i)
        if box:
            base=len(positions)
            positions.extend((x,y,z) for x in box[0] for y in box[1] for z in box[2])
            weights.extend([(i,0,0,0)]*8)
            for a,b,c,d in [(0,1,3,2),(4,6,7,5),(0,4,5,1),(2,3,7,6),(0,2,6,4),(1,5,7,3)]:
                indices.extend((base+k,) for k in [a,b,c,a,c,d])
        return i
    if kind in ("human","capture"):
        root=bone("pelvis",None,[0,0,0],[(-.19,.19),(-.12,.12),(-.13,.13)])
        chest=bone("chest",root,[0,.12,0],[(-.22,.22),(0,.45),(-.13,.13)])
        bone("head",chest,[0,.57,0],[(-.13,.13),(-.10,.15),(-.14,.14)])
        bone("tail",root,[0,-.04,-.12],[(-.06,.06),(-.06,.03),(-.45,0)])
        for side,sign in [("left",1),("right",-1)]:
            arm=bone(side+"_upper_arm",chest,[sign*.2,.40,0],[sorted((0,sign*.32)),(-.055,.055),(-.05,.05)])
            fore=bone(side+"_forearm",arm,[sign*.32,0,0],[sorted((0,sign*.30)),(-.05,.05),(-.05,.05)])
            bone(side+"_hand",fore,[sign*.30,0,0],[(-.07,.07),(-.06,.06),(-.06,.06)])
            leg=bone(side+"_thigh",root,[sign*.13,-.10,0],[(-.07,.07),(-.33,0),(-.08,.08)])
            if kind=="capture":
                leg=bone(side+"_shin",leg,[0,-.33,0],[(-.06,.06),(-.33,0),(-.07,.07)])
            bone(side+"_foot",leg,[0,-.36,0],[(-.08,.08),(-.08,.05),(-.08,.14)])
    else:
        root=bone("pelvis",None,[0,.7,0],[(-.24,.24),(-.16,.16),(-.55,.55 if kind=="wave10" else .36)])
        spine=bone("spine",root,[0,0,.36],None if kind=="wave10" else [(-.23,.23),(-.14,.18),(0,.29)])
        bone("head",spine,[0,.1,.32],[(-.16,.16),(-.10,.15),(-.12,.25)])
        for end,z in [("front",.42),("back",-.42)]:
            for side,x in [("left",.19),("right",-.19)]:
                leg=bone(end+"_"+side+"_leg",root,[x,-.12,z],[(-.05,.05),(-.45,0),(-.065,.065)])
                if kind!="wave10":
                    leg=bone(end+"_"+side+"_shin",leg,[0,-.44,0],[(-.055,.055),(-.30,0),(-.08,.03)])
                bone(end+"_"+side+"_paw",leg,[0,-.45 if kind=="wave10" else -.30,0],[(-.06,.06),(-.05,.02),(-.06,.13)])
        parent=root
        for k in range(3):
            parent=bone("tail"+str(k),parent,[0,.06 if k==0 else 0,-.52 if k==0 else -.25],
                        [(-.04,.04),(-.045,.045),(-.25,0)])
        bone("tip",parent,[0,0,-.25])
    count=len(nodes)
    attrs=dict(POSITION=accessor("3f","VEC3",5126,positions),JOINTS_0=accessor("4B","VEC4",5121,weights),
               WEIGHTS_0=accessor("4f","VEC4",5126,[(1,0,0,0)]*len(positions)))
    faces=accessor("H","SCALAR",5123,indices)
    times=accessor("f","SCALAR",5126,[(0,),(.1 if kind=="wave10" else .4,)])
    rot=accessor("4f","VEC4",5126,[(math.sin(math.radians(8)),0,0,math.cos(math.radians(8)))]*2)
    anim=dict(name="idle",samplers=[dict(input=times,output=rot)],channels=[dict(sampler=0,target=dict(node=i,path="rotation")) for i,n in enumerate(nodes) if "tail" in n["name"]])
    rig=dict(asset=dict(version="2.0"),scene=0,scenes=[dict(nodes=[0,count])],nodes=nodes+[dict(mesh=0,skin=0)],
             skins=[dict(joints=list(range(count)))],meshes=[dict(primitives=[dict(attributes=attrs,indices=faces)])],
             animations=[anim],buffers=[dict(uri="quad.bin",byteLength=len(data))],bufferViews=views,accessors=accessors)
    if cloak:
        # One open panel, weighted to the pelvis. Body triangles remain available for contact.
        rig["materials"] = [dict(name="Body"),dict(name="Cloak",doubleSided=True,
                             pbrMetallicRoughness=dict(baseColorFactor=[0.1,0.2,0.9,1]))]
        primitives = rig["meshes"][0]["primitives"]
        primitives[0]["material"] = 0
        panel = [(x*.1,.5-y*.1,.20) for y in range(12) for x in range(-4,5)]
        triangles = [(i,) for y in range(11) for x in range(8) for a in [y*9+x]
                     for i in (a,a+9,a+1,a+1,a+9,a+10)]
        attrs = dict(POSITION=accessor("3f","VEC3",5126,panel),
                     JOINTS_0=accessor("4B","VEC4",5121,[(root,0,0,0)]*len(panel)),
                     WEIGHTS_0=accessor("4f","VEC4",5126,[(1,0,0,0)]*len(panel)))
        primitives.append(dict(attributes=attrs,indices=accessor("H","SCALAR",5123,triangles),material=1))
        rig["buffers"][0]["byteLength"] = len(data)
    (folder/"quad.bin").write_bytes(data)
    (folder/"quad.gltf").write_text(json.dumps(rig))


def wave_ten(folder,send):
    size,fps=192,10
    part_fixture(folder)
    send(dict(op="start",model="quad.gltf",clip="idle",size=size,height_fraction=.62,front=[0,0,1],appearance="clay",output="reference.png",cameras="cams.json"))
    subprocess.run(["ffmpeg","-nostdin","-v","error","-loop","1","-framerate",str(fps),"-i","reference.png","-frames:v","2","-c:v","ffv1","ref.mkv"],cwd=folder,check=True)
    original=json.loads((folder/"cams.json").read_text())
    bad=json.loads(json.dumps(original))
    for panel in bad["panels"]:
        matrix=panel["P_pixel"]
        for row in matrix[:2]:
            x,y,z,t=row
            a=math.radians(6)
            row[:]=[.86*(x*math.cos(a)+z*math.sin(a)),.86*y,.86*(z*math.cos(a)-x*math.sin(a)),size/2+.86*(t-size/2)]
        matrix[0][3]+=18
    (folder/"bad.json").write_text(json.dumps(bad))
    common=dict(model="quad.gltf",clip="idle",fps=fps,video="ref.mkv",cameras="bad.json")
    qa=send(dict(common,op="score"))
    assert qa["detail"]["silhouette"]["f0_shift_px"]>10 and qa["suggested_patches"][0]["op"]=="calibrate-camera",qa
    cal=send(dict(common,op="calibrate-camera",output="fixed.json"))
    assert cal["mean_iou_after_pct"]>cal["mean_iou_before_pct"],cal
    assert max(v["shift_after_px"] for v in cal["panels"].values())<3,cal
    for panel in json.loads((folder/"fixed.json").read_text())["panels"]:
        for i,row in enumerate(panel["P_pixel"]):
            for k,value in enumerate(row):
                assert abs(sum(panel["K_ortho"][i][j]*panel["world_to_camera"][j][k] for j in range(4))-value)<1e-7
    synthesized=dict(op="calibrate-camera",model="quad.gltf",video="ref.mkv",pyramid=[96],panels=["q45"],video_frame=1,front=[0,0,1])
    queued=send(dict(synthesized,output="inferred.json",**{"async":True}))
    completed=send(dict(op="job-wait",job_id=queued["job_id"],timeout_ms=30000))
    assert completed["jobs"][0]["status"]=="done" and len(json.loads((folder/"inferred.json").read_text())["panels"])==3,completed
    steps=[dict(synthesized,id="cam")]+[dict(common,op="score",id=name,cameras=alias,silhouette_panels=["q45"]) for name,alias in [("direct","@cam"),("alias","@cam.cameras")]]
    batch=send(dict(op="batch",root_dir="batch10",actions=[dict(name="quad",version="v1",steps=steps)]))
    assert list((folder/"batch10").rglob("assets/cam.json")),batch
    validated=send(dict(common,op="score",cameras="fixed.json",silhouette_size=256))
    detail=validated["detail"]["silhouette"]
    assert len(detail["per_frame"])==2 and len(detail["per_panel"])==3
    shifts=[]
    for i,row in enumerate(detail["per_frame"]):
        assert row["frame"]==row["source_frame"]==i
        for name,v in row["panels"].items():
            assert 0<=v["iou_pct"]<=100 and abs(math.hypot(*v["shift_xy_px"])-v["shift_px"])<2e-3  # reply numbers carry 6 significant digits
            if i==0: assert abs(v["shift_px"]-detail["per_panel"][name]["f0_shift_px"])<1e-7
            shifts.append(v["shift_px"])
    assert abs(max(shifts)-validated["metrics"]["silhouette_shift_px"]["value"])<1e-7
    def perturb(name,deltas):
        send(dict(op="clip-edit",model="quad.gltf",source_clip="idle",clip=name,output=name+".glb",fps=fps,
                  deltas=[dict(from_frame=0,to_frame=1,**d) for d in deltas]))
    perturb("noisy",[dict(bone="pelvis",rot_deg=[9,0,0],trans=[.09,-.05,.08]),dict(bone="front_left_leg",rot_deg=[12,0,0])]+[dict(bone="tail"+str(k),rot_deg=[-16,0,0]) for k in range(3)])
    names=["pelvis","spine","front_left_leg","front_left_paw","tail0","tip"]
    def sample(model,clip):return send(dict(op="sample",model=model,clip=clip,fps=fps,frames=[0],bones=names))[0]
    truth=sample("quad.gltf","idle")
    views={}
    for p in original["panels"]:
        def uv(v):return [sum(a*b for a,b in zip(row,[*v,1])) for row in p["P_pixel"][:2]]
        views[p["name"]]=dict(fps=fps,joints={k:[uv(v)]*2 for k,v in truth.items()})
    fit=dict(op="silhouette-fit",model="noisy.glb",source_clip="noisy",video="ref.mkv",cameras="cams.json",fps=fps,
             work_size=512,bones=["front_left_leg","spine"],views2d=views,keypoint_weight=.15,
             mapping=dict(bones=[dict(bone="front_left_leg",tip="front_left_paw",**{"from":"front_left_leg","to":"front_left_paw"})]),
             symmetry_weight=.2,regularize=.003,tail_smooth=.01,keyframes=[0],iterations=2)
    t=time.monotonic()
    fitted=send(dict(fit,clip="fit",output="fit.glb"))
    seconds=time.monotonic()-t
    ram=send.metrics["process_lifetime_peak_bytes"]+send.metrics["encoder_peak_bytes"]
    assert ram<250_000_000 and send.metrics["gpu_dedicated_sample_peak_bytes"] in (0,None),send.metrics
    gpu=send.metrics["gpu_dedicated_sample_peak_bytes"]
    assert len(fitted["per_frame_shift"])==2 and len(fitted["per_frame_shift"][0]["panels"])==3
    assert fitted["tail_bones_fitted"]==3 and fitted["symmetry_report"]["checked_pairs"]>=4 and not fitted["symmetry_report"]["crossovers"],fitted
    assert fitted["mean_shift_after_px"]<fitted["mean_shift_before_px"],fitted
    def tail_error(p):return math.dist([x-y for x,y in zip(p["tip"],p["tail0"])],[x-y for x,y in zip(truth["tip"],truth["tail0"])])
    old=sample("noisy.glb","noisy");new=sample("fit.glb","fit")
    assert tail_error(new)<tail_error(old) and math.dist(new["pelvis"],truth["pelvis"])<math.dist(old["pelvis"],truth["pelvis"]),(tail_error(old),tail_error(new),old["pelvis"],new["pelvis"],truth["pelvis"])
    roots=send(dict(fit,bones=["pelvis"],fit_tail=False,clip="rigid",output="rigid.glb"))
    rigid=sample("rigid.glb","rigid")
    assert roots["mean_shift_after_px"]<roots["mean_shift_before_px"] and math.dist(rigid["pelvis"],new["pelvis"])<1e-6,roots
    # A rigid sweep preserves every distance between markers, including ones across the spine.
    for a in names:
        for b in names:
            assert abs(math.dist(old[a],old[b])-math.dist(rigid[a],rigid[b]))<1e-5
    assert tail_error(new)<tail_error(rigid)
    perturb("crossed",[dict(bone="front_left_leg",trans=[-.6,0,0])])
    crossed=send(dict(fit,model="crossed.glb",source_clip="crossed",fit_tail=False,fit_root=False,bones=["head"],work_size=96,clip="cross",output="cross.glb"))
    assert any("front_left_paw" in x["pair"] for x in crossed["symmetry_report"]["crossovers"]),crossed
    print(f"Wave 10 calibration {cal}, 512px {ram} bytes {seconds:.3f}s, dedicated GPU sample {gpu} bytes, tail tip error {tail_error(old):.5f} -> {tail_error(new):.5f}, fitted drift {fitted['mean_shift_before_px']:.3f} -> {fitted['mean_shift_after_px']:.3f}",flush=True)


def wave_eleven(folder,send):
    size,fps=192,10
    for kind,part in [("human","head"),("quad","front_left")]:
        d=folder/kind
        d.mkdir()
        part_fixture(d,kind)
        model=str(d/"quad.gltf")
        cams=str(d/"cams.json")
        video=str(d/"source.mkv")
        send(dict(op="start",model=model,clip="idle",size=size,height_fraction=.65,front=[0,0,1],appearance="clay",output=str(d/"reference.png"),cameras=cams))
        def encode(output,filters=()):
            subprocess.run(["ffmpeg","-nostdin","-v","error","-loop","1","-framerate",str(fps),"-i",str(d/"reference.png"),*filters,"-frames:v","5","-c:v","ffv1",output],check=True)
        encode(video)
        def score(model,clip,**kw):
            return send(dict(op="score",model=model,clip=clip,video=video,cameras=cams,fps=fps,silhouette_size=size,**kw))["detail"]["silhouette"]
        clean=score(model,"idle")
        expected={"head","upper_torso","lower_torso","tail"} | ({"arm_left","arm_right","leg_left","leg_right"} if kind=="human" else {"front_left","front_right","back_left","back_right"})
        assert expected==set(clean["parts"]),clean["parts"]
        for row in clean["per_frame"]:
            for v in row["parts"].values():
                assert all(k in v for k in ("local_iou_pct","coverage_pct","shift_px","shift_xy_px","boundary_err_px"))
        noisy=str(d/"noisy.glb")
        changes=[dict(bone="head",trans=[.17,.02,0])] if kind=="human" else [dict(bone="front_left_leg",rot_deg=[30,0,0]),dict(bone="front_left_shin",rot_deg=[-50,0,0])]
        send(dict(op="clip-edit",model=model,source_clip="idle",clip="noisy",fps=fps,output=noisy,deltas=[dict(from_frame=0,to_frame=4,**x) for x in changes]))
        damaged=score(noisy,"noisy")
        patches=send(dict(op="score",model=noisy,clip="noisy",video=video,cameras=cams,fps=fps,silhouette_size=size))["suggested_patches"]
        assert any(part in p["patch"].get("part_weights",{}) for p in patches if p["op"]=="silhouette-fit"),patches
        base,bad=clean["parts"][part],damaged["parts"][part]
        assert bad["mean_local_iou_pct"]<base["mean_local_iou_pct"]-15 and bad["mean_coverage_pct"]<base["mean_coverage_pct"]-10 and bad["mean_shift_px"]>base["mean_shift_px"]+.5,(kind,base,bad)
        for torso in ("upper_torso","lower_torso"):
            assert damaged["parts"][torso]["mean_local_iou_pct"]>85,damaged["parts"][torso]
        print(f"Wave 11 {kind} isolated {part} IoU {base['mean_local_iou_pct']:.2f} -> {bad['mean_local_iou_pct']:.2f}, coverage {base['mean_coverage_pct']:.2f} -> {bad['mean_coverage_pct']:.2f}, shift {base['mean_shift_px']:.2f} -> {bad['mean_shift_px']:.2f}",flush=True)
        if kind=="human":
            rig=json.loads(Path(model).read_text())
            next(b for b in rig["nodes"] if b.get("name")=="head")["name"]="Joint_07"
            custom=d/"custom.gltf"
            custom.write_text(json.dumps(rig))
            assert score(str(custom),"idle",part_bones={"head":["Joint_07"]})["parts"]["head"]==clean["parts"]["head"]
            compact=score(model,"idle",silhouette_parts=False)
            assert "parts" not in compact["per_frame"][0] and compact["parts"]==clean["parts"]
            continue
        corrupt=str(d/"corrupt.mkv")
        encode(corrupt,["-filter_complex",f"[0:v]split[a][b];[a]crop={size}:ih:0:0,hflip,drawbox=x=10:y=20:w=45:h=140:color=white:t=fill[bad];[b]crop={size*2}:ih:{size}:0[good];[bad][good]hstack"])
        fit=dict(op="silhouette-fit",model=noisy,source_clip="noisy",video=corrupt,cameras=cams,clip="fit",fps=fps,work_size=96,fit_root=False,fit_tail=False,bones=["front_left_leg","front_left_shin"],regularize=.002,iterations=4,max_angle_deg=65,keyframes=[0,2,4],part_weights={part:2.})
        def run(label,**opts):
            path=str(d/(label+".glb"))
            result=send(dict(fit,output=path,**opts))
            return path,result
        path,result=run("robust")
        mem=send.metrics.copy()
        assert mem["process_lifetime_peak_bytes"]+mem["encoder_peak_bytes"]<500_000_000 and mem["gpu_dedicated_sample_peak_bytes"] in (0,None),mem
        assert result["panel_reliability"]["low_reliability_panels"]==["side"],result
        assert result["parts_after"][part]["mean_local_iou_pct"]>result["parts_before"][part]["mean_local_iou_pct"]+12 and result["mean_iou_after_pct"]>result["mean_iou_before_pct"]+1,result
        def clean_iou(path):
            return score(path,"fit",silhouette_panels=["q45","front"])["mean_iou_pct"]
        _,clean_result=run("clean",video=video)
        assert clean_result["parts_after"][part]["mean_local_iou_pct"]>clean_result["parts_before"][part]["mean_local_iou_pct"]+20
        _,single=run("angle-only",video=video,fit_ik=False)
        assert clean_result["parts_after"][part]["mean_local_iou_pct"]>single["parts_after"][part]["mean_local_iou_pct"]+4
        print("Clean limb IoU, IK on/off",clean_result["parts_after"][part]["mean_local_iou_pct"],single["parts_after"][part]["mean_local_iou_pct"],flush=True)
        no_weights,plain=run("plain",robust_panels=False)
        assert not plain["panel_reliability"]["low_reliability_panels"]
        robust,uniform=clean_iou(path),clean_iou(no_weights)
        assert robust>uniform and robust>93,(robust,uniform)
        obs=send(dict(op="score",model=path,clip="fit",video=corrupt,cameras=cams,fps=fps))["detail"]["silhouette"]
        assert obs["panel_reliability"]["low_reliability_panels"]==["side"]
        trajectory=send(dict(op="sample",model=path,clip="fit",fps=fps,bones=["front_left_paw"],frames=list(range(5))))
        jump=max(math.dist(a["front_left_paw"],b["front_left_paw"]) for a,b in zip(trajectory,trajectory[1:]))
        assert jump<.06,jump
        jitter=str(d/"jitter.glb")
        send(dict(op="clip-edit",model=noisy,source_clip="noisy",clip="jitter",output=jitter,fps=fps,deltas=[dict(bone="front_left_leg",from_frame=1,to_frame=3,rot_deg=[-18,0,0])]))
        smoothed,_=run("warm",model=jitter,source_clip="jitter",video=video,keyframes=list(range(5)))
        def max_jump(model,clip):
            rows=send(dict(op="sample",model=model,clip=clip,fps=fps,bones=["front_left_paw"],frames=list(range(5))))
            return max(math.dist(a["front_left_paw"],b["front_left_paw"]) for a,b in zip(rows,rows[1:]))
        raw_jump,warm_jump=max_jump(jitter,"jitter"),max_jump(smoothed,"fit")
        assert warm_jump<.5*raw_jump,(raw_jump,warm_jump)
        print(f"Wave 11 five-key paw jump {raw_jump:.5f} -> {warm_jump:.5f}",flush=True)
        print(f"Wave 11 limb IoU {result['parts_before'][part]['mean_local_iou_pct']:.2f} -> {result['parts_after'][part]['mean_local_iou_pct']:.2f}, global {result['mean_iou_before_pct']:.2f} -> {result['mean_iou_after_pct']:.2f}, clean-panel robust/uniform {robust:.2f}/{uniform:.2f}, reliability {result['panel_reliability']}, max consecutive paw displacement {jump:.5f}, resources {mem}",flush=True)


def wave_twelve(folder,send):
    size,fps=160,12
    part_fixture(folder,"capture")
    model="quad.gltf"
    rig=json.loads((folder/model).read_text())
    raw=(folder/"quad.bin").read_bytes()
    def rows(i,fmt):
        a=rig["accessors"][i];v=rig["bufferViews"][a["bufferView"]]
        return list(struct.iter_unpack("<"+fmt,raw[v["byteOffset"]:v["byteOffset"]+v["byteLength"]]))
    prim=rig["meshes"][0]["primitives"][0]
    verts=rows(prim["attributes"]["POSITION"],"3f")
    joints=rows(prim["attributes"]["JOINTS_0"],"4B")
    idx=[i for i, in rows(prim["indices"],"H")]
    nodes=rig["nodes"][:-1]
    parents={c:i for i,n in enumerate(nodes) for c in n.get("children",[])}
    send(dict(op="start",model=model,clip="idle",size=size,height_fraction=.52,front=[0,0,1],output="idle.png",cameras="cams.json"))
    cams=json.loads((folder/"cams.json").read_text())["panels"]
    angles=[98,112,98,70,42,15]
    frames=[];truth=[]
    for f,angle in enumerate(angles):
        # World-space ground truth from forward kinematics, independent of the fitter.
        lean=math.radians(1.2*f)
        root=(.13+.69*math.sin(lean),-.69*(1-math.cos(lean)),.04)
        origin=[]; rotations=[]
        for i,n in enumerate(nodes):
            parent=parents.get(i)
            x,y,z=n["translation"]
            a=rotations[parent] if parent is not None else 0
            pos=origin[parent] if parent is not None else root
            origin.append((pos[0]+x*math.cos(a)-y*math.sin(a),pos[1]+x*math.sin(a)+y*math.cos(a),pos[2]+z))
            local=math.radians(angle) if n["name"]=="left_upper_arm" else 0
            if n["name"].endswith("_thigh"):local=-lean
            if n["name"].endswith("_foot"):local=lean
            rotations.append(a+local)
        stationary=origin[next(i for i,n in enumerate(nodes) if n["name"]=="right_foot")]
        assert math.dist(stationary,[0,-.79,.04])<1e-9
        truth.append(origin[next(i for i,n in enumerate(nodes) if n["name"]=="left_hand")])
        points=[]
        for (x,y,z),(j,*_) in zip(verts,joints):
            if nodes[j]["name"]=="tail":
                t=math.radians(16);y,z=y*math.cos(t)-z*math.sin(t),y*math.sin(t)+z*math.cos(t)
            a=rotations[j];ox,oy,oz=origin[j]
            points.append((ox+x*math.cos(a)-y*math.sin(a),oy+x*math.sin(a)+y*math.cos(a),oz+z))
        frame=bytearray(size*size*3)
        for panel in cams:
            def project(pt):
                return tuple(sum(a*b for a,b in zip(row,(*pt,1))) for row in panel["P_pixel"][:2])
            sx,sy=project(origin[next(i for i,n in enumerate(nodes) if n["name"]=="left_foot")])
            for y in range(size):
                for x in range(size):
                    bg=174+int(24*x/size+15*y/size)
                    shadow=((x-sx-3)/24)**2+((y-sy-3)/4)**2<1
                    frame[(y*3*size)+panel["x0"]+x]=int(bg*.68) if shadow else bg
            uv=list(map(project,points))
            for i in range(0,len(idx),3):
                triangle=[uv[k] for k in idx[i:i+3]]
                for y in range(max(0,int(min(v[1] for v in triangle))),min(size,math.ceil(max(v[1] for v in triangle)))):
                    cuts=[x+(y+.5-v)*(u-x)/(w-v) for (x,v),(u,w) in zip(triangle,triangle[1:]+triangle[:1]) if (v>y+.5)!=(w>y+.5)]
                    if cuts:
                        l=max(0,math.ceil(min(cuts)-.5));r=min(size,math.ceil(max(cuts)-.5))
                        offset=y*size*3+panel["x0"]
                        if l<r:frame[offset+l:offset+r]=bytes([35])*(r-l)
        frames.append(frame)
    subprocess.run(["ffmpeg","-nostdin","-v","error","-f","rawvideo","-pixel_format","gray","-video_size",f"{size*3}x{size}","-framerate",str(fps),"-i","pipe:0","-c:v","ffv1",str(folder/"motion.mkv")],input=b"".join(frames),check=True)
    result=send(dict(op="silhouette-fit",model=model,video="motion.mkv",cameras="cams.json",clip="capture",output="motion.glb",from_video=True,bg_mode="bilinear",shadow_suppress=True,use_hull=True,auto_limits=True,auto_foot_lock=True,smooth_sigma=.6,pyramid=[80,160]))
    mem=send.metrics.copy()
    assert result["timing"]["basis"]=="fps"
    source=dict(op="silhouette-fit",model=model,video="motion.mkv",cameras="cams.json",clip="pts",output="pts.glb",from_video=True,video_range=[1,3],fps=fps*2,use_video_pts=True,iterations=1,pyramid=[80])
    timing=send(source)["timing"]
    assert timing["basis"]=="video_pts" and timing["max_abs_delta_s"]<1e-6,timing
    data=(folder/"pts.glb").read_bytes()
    n,=struct.unpack_from("<I",data,12)
    doc=json.loads(data[20:20+n])
    animation=next(a for a in doc["animations"] if a["name"]=="pts")
    for sampler in animation["samplers"]:
        accessor=doc["accessors"][sampler["input"]]
        view=doc["bufferViews"][accessor["bufferView"]]
        times=struct.unpack_from("<3f",data,28+n+view.get("byteOffset",0)+accessor.get("byteOffset",0))
        assert times[0]==0 and 0<times[1]<times[2] and abs(times[2]-2/fps)<0.0011,times
    poses=send(dict(op="sample",model="motion.glb",clip="capture",fps=fps,frames=list(range(len(frames))),bones=["left_hand","right_foot","pelvis"]))
    errors=[math.dist(p["left_hand"],v) for p,v in zip(poses,truth)]
    slide=max(math.dist(p["right_foot"],poses[0]["right_foot"]) for p in poses)
    ram=mem["process_lifetime_peak_bytes"]+mem["encoder_peak_bytes"]
    print(f"Wave 12 IoU {result['mean_iou_after_pct']:.2f}%, {mem['wall_s']:.3f}s, RAM {ram}, GPU {mem['gpu_dedicated_sample_peak_bytes']}, raised tip errors {errors[:2]}, foot slide {slide:.5f}, locks {result['auto_locked_foot_frames']}, seeds {result['hull_seeded_limbs']}",flush=True)
    assert result["frames"]==len(frames) and result["hull_seeded_limbs"]>=1
    assert result["mean_iou_after_pct"]>=88 and max(errors[:2])<.12
    assert result["auto_locked_foot_frames"]>0 and slide<.04
    assert math.dist(poses[0]["pelvis"],[.13,0,.04])<.05 and math.dist(poses[-1]["pelvis"],root)<.05
    assert ram<500_000_000 and mem["gpu_dedicated_sample_peak_bytes"]==0
    # A rig without animations falls back to its bind pose. Source indices stay absolute.
    rest_rig=rig.copy()
    del rest_rig["animations"]
    (folder/"rest.gltf").write_text(json.dumps(rest_rig))
    partial=send(dict(op="silhouette-fit",model="rest.gltf",video="motion.mkv",cameras="cams.json",clip="range",output="range.glb",video_range=[2,3],bones=["left_upper_arm","left_forearm"],pyramid=[80]))
    assert partial["frames"]==2 and partial["matched_source_frames"]==[2,3]


def wave_thirteen(folder, send):
    # Compare bounds exactly even when a decimal exponent is printed as a long integer.
    help_schema=json.loads(subprocess.check_output([EXE,"shot","--schema"]),parse_float=Decimal)
    defs=json.loads((Path(__file__).resolve().parents[1]/"job.schema.json").read_text(encoding="utf8"),parse_float=Decimal)["$defs"]
    expected=defs["op_shot"]
    reached={}
    def visit(node):
        if isinstance(node,dict):
            ref=node.get("$ref","")
            if ref.startswith("#/$defs/"):
                name=ref[len("#/$defs/"):]
                if name not in reached:
                    reached[name]=defs[name]
                    visit(defs[name])
            for child in node.values():
                visit(child)
        elif isinstance(node,list):
            for child in node:
                visit(child)
    visit(expected)
    assert reached and help_schema=={**expected,"$defs":reached}
    def frame(path):
        data = (folder/path).read_bytes()
        width, height = struct.unpack_from(">II", data, 16)
        blocks = bytearray()
        i = 8
        while i < len(data):
            n, = struct.unpack_from(">I", data, i)
            if data[i+4:i+8] == b"IDAT":
                blocks.extend(data[i+8:i+8+n])
            i += 12+n
        raw = zlib.decompress(blocks)
        stride = width*3+1
        assert len(raw) == stride*height and not any(raw[::stride])
        return [tuple(raw[y*stride+1+x*3:y*stride+4+x*3]) for y in range(height) for x in range(width)]

    test_nedo = os.environ.get("FORMFRAME_TEST_NEDO") == "1"
    part_fixture(folder,"human",cloak=test_nedo)
    rig = json.loads((folder/"quad.gltf").read_text())
    for name, angle in [("run",20),("turn",40),("stop",0),("attack",65)]:
        anim = json.loads(json.dumps(rig["animations"][0]))
        anim["name"] = name
        anim["channels"][0]["target"]["node"] = 4
        buf = folder/"quad.bin"
        data = bytearray(buf.read_bytes())
        view = len(rig["bufferViews"])
        rig["bufferViews"].append(dict(buffer=0,byteOffset=len(data),byteLength=32))
        a = math.radians(angle)/2
        data.extend(struct.pack("<8f",0,0,0,1,0,0,math.sin(a),math.cos(a)))
        anim["samplers"][0]["output"] = len(rig["accessors"])
        rig["accessors"].append(dict(bufferView=view,componentType=5126,type="VEC4",count=2))
        rig["buffers"][0]["byteLength"] = len(data)
        buf.write_bytes(data)
        rig["animations"].append(anim)
    (folder/"hero.gltf").write_text(json.dumps(rig))
    beats = [dict(t0=0,t1=.5,clip="run",to=[1,0,0,170],speed=2,**{"loop":True}),
             dict(t0=.4,t1=.7,clip="turn",to=[1,0,0,-170]),
             dict(t0=.7,t1=.85,clip="stop",crossfade_s=.1),
             dict(t0=.85,t1=1,clip="attack",crossfade_s=.1)]
    actor = dict(model="hero.gltf",beats=beats)
    cam = dict(projection="ortho",ortho_scale=2.4,yaw_deg=45,pitch_deg=30,distance=5,target=[0,0,0])
    base = dict(op="shot",width=160,height=128,fps=20,camera=cam,actors=[dict(model="hero.gltf",offset=[-3,0,0]),actor])
    follow = dict(actor=1,damping_s=.15,axes=[True,False,True])
    track = send(dict(base,passes=[],follow_actor=follow,camera_out="camera.json"))
    rows = json.loads((folder/"camera.json").read_text())["frames"]
    assert track["frames"] == len(rows) == 21
    assert all(r["projection"]=="ortho" and abs(r["ortho_scale"]-2.4)<1e-8 for r in rows)
    assert math.dist(rows[0]["pos"],[5*math.sqrt(.375),2.5,5*math.sqrt(.375)])<1e-7
    lag = .4-rows[4]["target"][0]
    assert .05<lag<.4
    send(dict(base,frame=4,passes=[],follow_actor=follow,camera_out="still.json"))
    assert json.loads((folder/"still.json").read_text())["frames"] == [rows[4]]
    # Sample the actor origin and a distal bone from the same camera convention.
    for name,actor_settings in [("yaw",actor),("straight",dict(actor,beats=[dict(b,**{"from":[0,0,0,0],"to":[0,0,0,0]}) for b in beats]))]:
        send(dict(base,actors=[actor_settings],frame=11,passes=[],follow_actor=dict(actor=0,bone="right_hand",damping_s=0),camera_out=name+".json"))
    hand=lambda name: json.loads((folder/(name+".json")).read_text())["frames"][0]["target"]
    yaw_hand,straight_hand=hand("yaw"),hand("straight")
    assert abs(yaw_hand[0]+straight_hand[0]-1)<.01 and abs(yaw_hand[2]+straight_hand[2])<.01,(yaw_hand,straight_hand)
    phys = dict(spring_chains=[dict(Bones=["left_forearm","left_hand"],Hz=2.5,SwayAmp=.08,Seed=23)],
                wind=[2,0,0])
    if test_nedo:
        phys["cloth_sway"] = dict(material="Cloak",hips="pelvis",BeltAboveHips=.5,gravity=9.81,SkirtWindDrag=.25)
    def still(name, fields):
        send(dict(base,actors=[dict(actor,**fields)],frame=12,passes=["rgb","pose2d"],output=name+".png"))
        return frame(name+".png"),frame(name+"_pose2d.png")
    off, bones_off = still("off",{})
    on, bones_on = still("on",phys)
    assert still("again",phys) == (on,bones_on)
    if test_nedo:
        cache = send.metrics["cache_events"]
        # A frame-12 still at 20 fps replays more than 32 solver ticks.
        assert cache.get("nedo_hit",0) > 32 and not cache.get("nedo_step"),cache
    bones = sum(x!=y for x,y in zip(bones_off,bones_on))
    assert bones>0 and on!=off,bones
    cloth = "NeDO skipped (set FORMFRAME_TEST_NEDO=1)"
    if test_nedo:
        bare, _ = still("spring",{k:v for k,v in phys.items() if k!="cloth_sway"})
        changes=[i for i,(x,y) in enumerate(zip(bare,on)) if x!=y]
        # Only the panel moves. Its projection lies below the camera centre at frame 12.
        assert changes and max(changes)//160 - min(changes)//160 > 5,len(changes)
        cloth=f"NeDO changed {len(changes)} pixels, {cache['nedo_hit']} cached steps on replay"

    send(dict(base,actors=[dict(actor,**phys)],start_frame=10,end_frame=13,format="png_seq",passes=["rgb","pose2d"],output="range"))
    for name,stem in [("rgb","on"),("pose2d","on_pose2d")]:
        assert (folder/"range"/f"{name}_0012.png").read_bytes()==(folder/(stem+".png")).read_bytes()
    movie = send(dict(base,actors=[dict(actor,**phys)],codec="h264",output="clip.mp4",follow_actor=dict(follow,actor=0)))
    gpu = send.metrics["gpu_dedicated_sample_peak_bytes"]
    if test_nedo:
        assert movie["cost"]["physics"]["cloth_backend"] == "nedo"
    else:
        assert gpu in (0,None)
    probe = json.loads(subprocess.check_output(["ffprobe","-v","error","-select_streams","v:0","-show_entries","stream=codec_name,nb_frames","-of","json",str(folder/"clip.mp4")]))["streams"][0]
    assert probe["codec_name"]==("mpeg4" if movie["encoder"]=="mpeg4" else "h264") and int(probe["nb_frames"])==21

    doc = json.loads((folder/"creature.gltf").read_text())
    def colored(name,colors):
        d = json.loads(json.dumps(doc))
        d["materials"]=[]
        for i,(color,z) in enumerate(colors):
            d["materials"].append(dict(alphaMode="BLEND" if color[3]<1 else "OPAQUE",pbrMetallicRoughness=dict(baseColorFactor=color)))
            if i:
                d["meshes"].append(json.loads(json.dumps(doc["meshes"][0])))
                d["nodes"].append(dict(mesh=i,translation=[0,0,z]))
                d["scenes"][0]["nodes"].append(len(d["nodes"])-1)
            else:
                d["nodes"][3]=dict(mesh=0,translation=[0,0,z])
            d["meshes"][i]["primitives"][0]["material"]=i
            d["meshes"][i]["primitives"][0]["attributes"]={"POSITION":0}
        path=name+".gltf"
        (folder/path).write_text(json.dumps(d))
        send(dict(op="shot",model=path,size=96,camera=dict(target=[0,1.4,0],pos=[0,1.4,4],projection="ortho",ortho_scale=1.8),frame=0,output=name+".png"))
        return frame(name+".png")[48*96+48]
    red=([1,0,0,1],0)
    blue=([0,0,1,1],.1)
    back=colored("red",[red])
    front=colored("blue",[blue])
    mix=colored("blend",[([0,0,1,.5],.1),red])
    assert back!=front and all(abs(a-(b+c)/2)<=1 for a,b,c in zip(mix,back,front)),(back,front,mix)
    for quality in ("fast","balanced"):
        def panel(model):
            name=f"{model}-{quality}"
            send(dict(op="start",model=model+".gltf",clip="@rest",front=[0,0,1],size=96,quality=quality,
                      cameras=name+".json",output=name+".png"))
            return frame(name+".png")[48*288+240]
        a,b,c=map(panel,["red","blue","blend"])
        if quality == "fast":
            assert a!=b and all(abs(z-(x+y)/2)<=1 for x,y,z in zip(a,b,c)),(quality,a,b,c)
        else:
            assert a!=b and b[0]<c[0]<a[0] and a[2]<c[2]<b[2] and c[1]==0,(quality,a,b,c)
    green=([0,1,0,1],.2)
    green_pixel=colored("green",[green])
    near=([0,1,0,.5],.2)
    far=([0,0,1,.5],.1)
    layers=colored("layers",[near,red,far])
    assert layers==colored("reordered",[far,red,near])
    assert all(abs(v-(x+y)/2)<=1 for v,x,y in zip(layers,mix,green_pixel))
    # Build an independent midpoint reference with the same morph and joint translation baked into rest.
    morph=json.loads(json.dumps(doc))
    raw=bytearray((folder/"part 1.bin").read_bytes())
    def append_accessor(kind,fmt,rows):
        offset=len(raw)
        for row in rows:
            raw.extend(struct.pack("<"+fmt,*row))
        morph["bufferViews"].append(dict(buffer=0,byteOffset=offset,byteLength=len(raw)-offset))
        morph["accessors"].append(dict(bufferView=len(morph["bufferViews"])-1,type=kind,componentType=5126,count=len(rows)))
        return len(morph["accessors"])-1
    mesh=morph["meshes"][0]
    mesh["primitives"][0]["targets"]=[dict(POSITION=append_accessor("VEC3","3f",[(0,.4,0)]*3))]
    mesh["weights"]=[0]
    weights=append_accessor("SCALAR","f",[(1,),(1,)])
    shift=append_accessor("VEC3","3f",[(.4,2,0),(.4,2,0)])
    morph["animations"]=[dict(name="raised",samplers=[dict(input=4,output=weights),dict(input=4,output=shift)],
                              channels=[dict(sampler=0,target=dict(node=3,path="weights")),dict(sampler=1,target=dict(node=0,path="translation"))])]
    morph["buffers"]=[dict(uri="morph.bin",byteLength=len(raw))]
    (folder/"morph.bin").write_bytes(raw)
    (folder/"morph.gltf").write_text(json.dumps(morph))
    mesh["weights"]=[.5]
    morph["nodes"][0]["translation"][0]=.2
    (folder/"mid.gltf").write_text(json.dumps(morph))
    closeup=dict(op="shot",lighting="legacy",size=96,fps=8,frame=6,camera=dict(target=[.2,1.4,0],pos=[.2,1.4,4],projection="ortho",ortho_scale=2.4))
    send(dict(closeup,model="mid.gltf",output="mid.png"))
    for end,fade,tag in [(1,0,"overlap"),(.5,.5,"sequential")]:
        # Both transitions are half mixed at 0.75 s.
        timeline=[dict(t0=0,t1=end,clip="@rest"),dict(t0=.5,t1=1.5,clip="raised",crossfade_s=fade)]
        send(dict(closeup,model="morph.gltf",beats=timeline,output=tag+".png"))
        assert frame(tag+".png")==frame("mid.png"),tag
    label=dict(t0=.1,t1=.3,text="제1장",subtitle="Chapter 1",size=16)
    seq=dict(op="shot",model="hero.gltf",fps=10,end_frame=4,size=96,format="png_seq")
    send(dict(seq,output="labels",chapters=[label]))
    images=[frame(f"labels/rgb_{i:04}.png") for i in range(5)]
    assert images[0]==images[1]==images[3]==images[4] and images[2]!=images[0]
    print(f"Wave 13: {len(rows)} frames, follow lag {lag:.6f} m, ortho height {rows[0]['ortho_scale']}, pose changed {bones} pixels, {cloth}, GPU {gpu}, {movie['encoder']} ffprobe {probe}, blend {back}+{front} at 0.5 = {mix}, caption changed {sum(a!=b for a,b in zip(images[2],images[0]))} pixels")


def wave14_parallel_concurrency(folder):
    token = uuid.uuid4().hex
    alpha, beta = ("alpha-" + token, "beta-" + token)
    env = dict(os.environ, FORMFRAME_PIPE=beta, FORMFRAME_THREADS="1", FORMFRAME_RENDERS="1",
               FORMFRAME_NO_PIN="1")
    env.update(FORMFRAME_TEST_NAMESPACE="pipes", FORMFRAME_RENDERER="cpu")
    inspect = dict(op="inspect", model="creature.gltf", compact=True)
    shot = dict(op="shot", model="creature.gltf", clip="#0", size=384)
    def submit(job, *flags):
        result = subprocess.run([EXE, "submit", *flags, "--json", "-"], cwd=folder, env=env,
                                input=json.dumps(job).encode(), capture_output=True, timeout=90)
        assert result.returncode == 0, (result.stdout, result.stderr)
        return json.loads(result.stdout)

    servers = []
    encoders = queue.Queue()
    warnings = queue.Queue()
    def listen(stream):
        for line in stream:
            if line.startswith(b"{"):
                item = json.loads(line)
                if item.get("event") in ("encoder_started", "encoder_finished"):
                    encoders.put((item["event"], item["pid"]))
                if item.get("warning") and item["op"] == "compare":
                    warnings.put(item)
    try:
        for name, slots in [(alpha, 2), (beta, 8)]:
            server_env = dict(env, FORMFRAME_SYNC_WARN_S="0.05" if name == beta else "0")
            server = subprocess.Popen([EXE, "serve", "--pipe", name, "--threads", str(slots), "--renders", str(slots)],
                                      cwd=folder, env=server_env, stderr=subprocess.PIPE)
            servers.append(server)
            ready = server.stderr.readline()
            assert name.encode() in ready and f"workers={slots} render_limit={slots}".encode() in ready, ready
            threading.Thread(target=listen, args=(server.stderr,), daemon=True).start()
        with concurrent.futures.ThreadPoolExecutor(max_workers=32) as pool:
            clients = [pool.submit(submit, inspect, "--pipe", alpha) if i % 2 == 0 else
                       pool.submit(submit, inspect) for i in range(32)]
            assert [c.result()["metrics"]["server_pid"] for c in clients] == [s.pid for s in servers]*16
            heavy = [pool.submit(submit, dict(op="compare", model="creature.gltf", clips=["#0"], size=512, fps=60, quality="balanced",
                                              output=f"heavy{i}.mp4"), "--pipe", alpha) for i in range(2)]
            starts = [encoders.get(timeout=30) for _ in heavy]
            assert all(event == "encoder_started" for event, _ in starts) and starts[0] != starts[1], starts
            start = time.perf_counter()
            controls = [pool.submit(submit, j, "--pipe", alpha) for j in
                        (inspect, dict(op="job-list"), {**inspect, "async":True})]
            results = [f.result(timeout=5)["result"] for f in controls]
            elapsed = time.perf_counter() - start
            assert elapsed < 5 and all(not f.done() for f in heavy), elapsed
            assert results[0]["node_count"] and "jobs" in results[1] and results[2]["status"] == "queued"
            assert not submit(dict(op="job-list"))["result"]["jobs"]
            metrics = [f.result()["metrics"] for f in heavy]
            assert all(m["gpu_dedicated_sample_peak_bytes"] == 0 for m in metrics), metrics
        assert {encoders.get(timeout=5) for _ in heavy} == {("encoder_finished", pid) for _, pid in starts}
        names = ["west", "east", "north", "south"]
        batch = dict(op="batch", root_dir="wave14", max_parallel=4,
                     actions=[dict(name=n, version="v1", steps=[dict(op="compare", id="review", model="creature.gltf", clips=["#0"], size=192, fps=16)]) for n in names])
        actions = submit(batch, "--pipe", alpha)["result"]["actions"]
        assert [a["name"] for a in actions] == names
        for a in actions:
            step, = a["steps"]
            receipt = json.loads(Path(step["receipt"]).read_text(encoding="utf8"))
            assert step["status"] == "executed" and Path(receipt["product"]).is_file()
        active, peak = set(), 0
        for _ in range(2 * len(actions)):
            event, pid = encoders.get(timeout=5)
            if event == "encoder_started":
                active.add(pid)
                peak = max(peak, len(active))
            else:
                active.remove(pid)
        assert not active and peak == 2, peak

        render = dict(op="compare", model="creature.gltf", clips=["#0"], size=512, fps=60, quality="balanced")
        with concurrent.futures.ThreadPoolExecutor(max_workers=3) as pool:
            calls = [pool.submit(submit, dict(render, output=f"sync-{i}.mp4"), "--pipe", beta) for i in range(3)]
            starts = [encoders.get(timeout=30) for _ in calls]
            assert len(set(starts)) == 3 and all(event == "encoder_started" for event, _ in starts), starts
            assert all(not f.done() for f in calls)
            sync_metrics = [f.result()["metrics"] for f in calls]
        assert {encoders.get(timeout=5) for _ in calls} == {("encoder_finished", pid) for _, pid in starts}
        logs = [warnings.get(timeout=5) for _ in calls]
        for m in sync_metrics:
            # the serve log names the wall time; the reply carries the number alone
            expected = f"synchronous request took {m['wall_s']:.2f}s"
            assert m["server_pid"] == servers[1].pid, m
            # the log line carries every digit, the reply 6 significant
            close = lambda a, b: (a.keys() == b.keys() and all(close(a[k], b[k]) for k in a)) if isinstance(a, dict) else (math.isclose(a, b, rel_tol=1e-5, abs_tol=1e-3) if isinstance(a, float) or isinstance(b, float) else a == b)
            assert any(close(row["metrics"], m) and row["warning"] == expected for row in logs), logs

        if sys.platform == "win32":
            # Keep the slow job running until the wait-any reply, independent of CPU or disk speed.
            from multiprocessing.connection import Listener
            with Listener(r"\\.\pipe\formframe-fixture-" + token, family="AF_PIPE") as script:
                slow = submit(dict(op="make-model", script_file=script.address, output="slow.glb", **{"async": True}))["result"]["job_id"]
                timeout = submit(dict(op="job-wait", job_id=slow, any=True, timeout_ms=0))["result"]
                assert timeout["timed_out"] and not timeout["all_done"] and not timeout["completed_ids"], timeout
                fast_job = dict(op="batch", root_dir="fast-metadata", actions=[
                    dict(name="metadata", version="v1", steps=[dict(inspect, id="info")])])
                fast = submit({**fast_job, "async": True})["result"]["job_id"]
                waiter = dict(op="job-wait", job_ids=[slow, fast], timeout_ms=5000)
                reply = submit(dict(waiter, any=True))
                first = reply["result"]
                assert first["completed_ids"] == [fast] and not first["all_done"] and not first["timed_out"], first
                assert [j["status"] for j in first["jobs"]] == ["running", "done"], first
                with script.accept() as writer:
                    writer.send_bytes(b"mesh = box(1, 1, 1)\n")
                last = submit(waiter)["result"]
                assert last["all_done"] and last["completed_ids"] == [slow, fast] and not last["timed_out"], last
                assert all(j["status"] == "done" for j in last["jobs"]), last

            # The CLI overrides the inherited percentage. Check the live daemon's actual Windows affinity.
            budget_env = dict(env, FORMFRAME_CPU_PCT="10")
            for key in ("FORMFRAME_THREADS", "FORMFRAME_RENDERS", "FORMFRAME_NO_PIN"):
                budget_env.pop(key)
            cpu_pipe = "budget-" + token
            budget = subprocess.Popen([EXE, "serve", "--pipe", cpu_pipe, "--pin", "--cpu-pct", "50"], cwd=folder,
                                      env=budget_env, stderr=subprocess.PIPE)
            servers.append(budget)
            ready = budget.stderr.readline()
            kernel = ctypes.WinDLL("kernel32", use_last_error=True)
            def affinity(handle):
                mask, system = ctypes.c_size_t(), ctypes.c_size_t()
                assert kernel.GetProcessAffinityMask(wintypes.HANDLE(handle), ctypes.byref(mask), ctypes.byref(system))
                return mask.value.bit_count()
            workers = max(1, min(128, affinity(-1) * 50 // 100))
            assert f"workers={workers} render_limit={workers}".encode() in ready, ready
            assert b"cpu_cap_pct=Some(50)" in ready and affinity(budget._handle) == workers
            print(f"Wave 14 follow-up: {len(starts)} overlapping sync renders on one pipe, "
                  f"{len(logs)} matching reply/log warnings, wait-any returned in {reply['metrics']['wall_s']:.3f}s "
                  f"with the slow job running, cpu-pct 50 pinned {workers} logical CPUs", flush=True)

        with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
            renders = [pool.submit(submit, dict(shot, renderer="cpu", frame=i, output=f"local{i}.png"), "--standalone",
                                   "--threads", "2", "--renders", "1", "--no-pin") for i in range(4)]
            local = [r.result()["metrics"] for r in renders]
        assert {m["server_pid"] for m in local} == {servers[1].pid}
        assert all(png(folder/f"local{i}.png") == (384,384) for i in range(4))
        assert all(m["gpu_dedicated_sample_peak_bytes"] == 0 for m in local)
    finally:
        for server in servers:
            server.kill()
            server.wait(timeout=5)

    print(f"Wave 14: {len(clients)} routed clients, {len(results)} controls in {elapsed:.3f}s during "
          f"two renders ({[round(m['wall_s'],3) for m in metrics]}s), {len(actions)} ordered receipts, "
          f"{peak} simultaneous batch encoders, {len(local)} standalone PNGs, sampled GPU 0 bytes", flush=True)


def wave15_perf_and_scale(folder):
    env = {k: v for k, v in os.environ.items() if not k.startswith("FORMFRAME_")}
    env.update(FORMFRAME_TEST_NAMESPACE="pipes", FORMFRAME_RENDERER="cpu")
    name = "scale-" + uuid.uuid4().hex
    server = subprocess.Popen([EXE, "serve", "--pipe", name, "--cpu-pct", "80", "--threads", "8", "--renders", "8"],
                              cwd=folder, env=env, stderr=subprocess.PIPE)
    def submit(job):
        run = subprocess.run([EXE, "submit", "--pipe", name, "-"], input=json.dumps(job).encode(),
                             capture_output=True, cwd=folder, env=env, timeout=180)
        assert run.returncode == 0, (run.stdout, run.stderr)
        return json.loads(run.stdout)
    try:
        ready = server.stderr.readline()
        # The CPU rate cap is a Windows job object or a Linux cgroup quota (where the cgroup tree is
        # writable). Elsewhere --cpu-pct is reported as not enforced.
        def cgroup_writable():
            v2 = "/sys/fs/cgroup/cgroup.controllers"
            root = "/sys/fs/cgroup" if os.path.exists(v2) else "/sys/fs/cgroup/cpu"
            return os.path.isdir(root) and os.access(root, os.W_OK)
        enforced = sys.platform == "win32" or (sys.platform.startswith("linux") and cgroup_writable())
        cap = b"Some(80)" if enforced else b"None"
        assert b"workers=8 render_limit=8 cpu_cap_pct=" + cap in ready, ready
        if sys.platform == "win32":
            kernel = ctypes.WinDLL("kernel32", use_last_error=True)
            def mask(handle):
                allowed, system = ctypes.c_size_t(), ctypes.c_size_t()
                assert kernel.GetProcessAffinityMask(wintypes.HANDLE(handle), ctypes.byref(allowed), ctypes.byref(system))
                return allowed.value
            assert mask(server._handle) == mask(-1), ready
        sample = dict(op="sample", model="creature.gltf", clip="#0", bones=["#0", "#1"], frames=list(range(1024)))
        def sample_client(mode):
            args = [EXE, mode, "--pipe", name, "--json"]
            if mode == "submit":
                args += ["--standalone", "-"]
            reply = subprocess.run(args, input=json.dumps(sample).encode(), capture_output=True,
                                   cwd=folder, env=env, timeout=60, check=True)
            data = json.loads(reply.stdout)
            row = data["rows"][0] if mode == "stream" else data
            assert row["metrics"]["server_pid"] == server.pid and len(row["result"]) == 1024
        with concurrent.futures.ThreadPoolExecutor(4) as pool:
            list(pool.map(sample_client, ["submit", "stream"] * 2))
        intervals = queue.Queue()
        def monitor():
            for line in server.stderr:
                if line.startswith(b"{"):
                    log = json.loads(line)
                    if log.get("step") == "seq":
                        end = time.perf_counter()
                        intervals.put((end-log["metrics"]["wall_s"], end))
        threading.Thread(target=monitor, daemon=True).start()
        with concurrent.futures.ThreadPoolExecutor(max_workers=32) as clients:
            replies = list(clients.map(submit, [dict(op="job-list")]*32))
            assert all(r["metrics"]["server_pid"] == server.pid for r in replies)
        part_fixture(folder, "human")
        actor = dict(model="quad.gltf", beats=[dict(t0=0, t1=1, clip="idle", to=[.3,0,.1,90])])
        batch = dict(op="batch", root_dir="wave15", max_parallel=3, actions=[])
        for view, yaw in [("side", 90), ("q45", 45), ("front", 0)]:
            shot = dict(op="shot", id="seq", actors=[actor], size=512, fps=70,
                        start_frame=0, end_frame=69, format="png_seq", quality="fast", passes=["rgb"],
                        background=[112, 120, 128], camera=dict(yaw_deg=yaw))
            batch["actions"].append(dict(name=view, version="v1", steps=[shot]))
        start = time.perf_counter()
        reply = submit(batch)
        wall = time.perf_counter()-start
        windows = [intervals.get(timeout=5) for _ in batch["actions"]]
        assert max(a for a,b in windows) < min(b for a,b in windows), windows
        metrics = reply["metrics"]
        assert metrics["gpu_dedicated_sample_peak_bytes"] == 0
        writes, hashes, publishes, count, total_bytes = [], [], [], 0, 0
        distinct = []
        for action in reply["result"]["actions"]:
            step, = action["steps"]
            assert step["status"] == "executed"
            receipt = json.loads(Path(step["receipt"]).read_text(encoding="utf8"))
            frames = receipt["files"].copy()
            sheet = Path(step["sheet"])
            assert sheet == Path(receipt["result"]["sheet"])
            sheet_digest = frames.pop(step["sheet"])
            assert hashlib.sha256(sheet.read_bytes()).hexdigest() == sheet_digest
            assert len(frames) == 70
            distinct.append(len(set(frames.values())))
            writes.append(receipt["resources"]["png_encode_write_worker_s"])
            hashes.append(receipt["resources"]["receipt_hash_s"])
            publishes.append(receipt["resources"]["png_publish_s"])
            for path, digest in frames.items():
                p = Path(path)
                assert png(p) == (512, 512) and hashlib.sha256(p.read_bytes()).hexdigest() == digest
                count += 1
                total_bytes += p.stat().st_size
        assert min(distinct) == 70, distinct
        cached = submit(batch)
        assert all(a["steps"][0]["status"] == "cached" for a in cached["result"]["actions"])
        print(f"Wave 15: frames={count} bytes={total_bytes} wall_s={wall:.6f} "
              f"png_encode_write_worker_s={sum(writes):.6f} receipt_hash_s={hashes} "
              f"publish_s={publishes} peak_ram_bytes={metrics['process_lifetime_peak_bytes']} "
              f"sampled_gpu_bytes={metrics['gpu_dedicated_sample_peak_bytes']} mixed_clients=4 "
              f"cpu_cap_pct=80 clients={len(replies)} distinct_frames={distinct}", flush=True)
    finally:
        server.kill()
        server.wait(timeout=5)


def wave16_vfx_and_cutscene_edit(folder, send):
    import wave

    shot = dict(op="shot", model="creature.gltf", clip="#0", fps=20, size=128,
                camera=dict(projection="ortho", ortho_scale=2.6, pos=[0,1.5,4], target=[0,1.5,0]),
                camera_keys=[dict(frame=0, pos=[0,1.5,4], curve="step"), dict(frame=6, pos=[1,1.5,4])],
                background=[0,0,0], floor=False, quality="balanced", shadows=False,
                tonemap_mode="agx", bloom=dict(threshold=1, intensity=.7, radius=4),
                hitstops=[dict(t=.1, duration_s=.15)], dof=dict(focus_actor=0, focus_bone="#0", aperture=.1))
    trail = dict(bone="#0", base_offset=[0,0,.2], tip_offset=[0,-.7,.2], intensity=8)
    ring = dict(kind="ring", pos=[-.5,1.3,.2], size=[.08,.65], color=[[0,1,1],[0,1,1]], life_s=.6)
    fx = dict(vfx_trails=[trail], vfx_particles=[ring, dict(kind="dust", pos=[-.4,1.5,.2]),
              dict(kind="sparks", attach=dict(bone="#0"), count=18, seed=17)])
    def render_series(name, **fields):
        send(dict(shot, format="png_seq", output=name, end_frame=9, passes=["rgb","pose2d"], **fields))
        assert send.metrics["gpu_dedicated_sample_peak_bytes"] == 0, send.metrics
    def pixels(path):
        data=path.read_bytes()
        i=8
        parts=[]
        while i<len(data):
            n=struct.unpack_from(">I",data,i)[0]
            if data[i+4:i+8]==b"IDAT":
                parts.append(data[i+8:i+8+n])
            i+=12+n
        rows=zlib.decompress(b"".join(parts))
        stride=1+3*128
        assert len(rows)==128*stride and all(x==0 for x in rows[::stride])
        return b"".join(rows[i+1:i+stride] for i in range(0,len(rows),stride))
    image=lambda name,f,p="rgb": pixels(folder/name/f"{p}_{f:04}.png")
    render_series("baseline")
    render_series("action", camera_out="cut-camera.json", **fx)
    poses=[image("action",f,"pose2d") for f in range(6)]
    assert poses[0]!=poses[2] and len(set(poses[2:6]))==1
    cams=json.loads((folder/"cut-camera.json").read_text())["frames"]
    assert all(row["pos"]==[0,1.5,4] for row in cams[:6]) and cams[6]["pos"]==[1,1.5,4]
    def bright_count(f):
        a,b=image("action",f),image("baseline",f)
        return sum(any(a[k+c]>b[k+c]+15 for c in range(3)) for k in range(0,len(a),3))
    bright=bright_count(3)
    assert bright>30
    render_series("ring-only", vfx_particles=[ring])
    def radius(f):
        a,b=image("ring-only",f),image("baseline",f)
        return max(math.hypot(x-39.4,y-73.8) for y in range(128) for x in range(128)
                   if a[(y*128+x)*3+1]>b[(y*128+x)*3+1]+80)
    radii=[radius(f) for f in (2,4)]
    assert radii[1]>radii[0]+2, radii
    send({**shot, **fx, "frame":3, "bloom":None, "output":"no-bloom.png"})
    unbloomed=pixels(folder/"no-bloom.png")
    assert any(x>y+6 for x,y in zip(image("action",3),unbloomed))
    def still(name, **overrides):
        send({**shot,"frame":0,"output":name+".png","quality":"fast","bloom":None,"dof":None,**overrides})
        return pixels(folder/(name+".png"))
    plain=still("plain")
    def disc(z):
        return dict(kind="embers",pos=[0,1.65,z],size=[.45,.45],color=[[1,0,0],[1,0,0]],count=1)
    back=still("back",vfx_particles=[disc(-1)])
    front=still("front",vfx_particles=[disc(1)])
    hidden=sum(plain[k:k+3]==back[k:k+3] and front[k:k+3]!=back[k:k+3] for k in range(0,len(plain),3))
    assert hidden>20 and back!=plain,hidden
    send(dict(shot, frame=2, output="ribbon.png", vfx_trails=[trail]))
    assert pixels(folder/"ribbon.png")!=image("baseline",2)

    # Fixed camera and mid-grey backdrop expose both additive light and alpha-blended contours.
    fixed=dict(camera_keys=None,background=[112]*3,clip="@rest",hitstops=[])
    def preview(name, **fields):
        data=still(name,**{**fixed,**fields})
        assert send.metrics["gpu_dedicated_sample_peak_bytes"]==0,send.metrics
        return data
    moving=dict(frame=7,beats=[dict(t0=0,t1=.5,clip="@rest",**{"from":[-.85,0,0,0],"to":[.85,0,0,0]})])
    stroke=dict(bone="#0",base_offset=[0,0,.5],tip_offset=[0,-1.4,.5],trail_s=.35,
                color=[.8,.8,1],intensity=3,opacity=1)
    substrate=preview("substrate",**moving)
    smooth=preview("smooth",vfx_trails=[stroke],**moving)
    rough=preview("rough",vfx_trails=[dict(stroke,noise=.9,edge_color=[.01,.01,.01])],**moving)
    on_stroke=[k for k in range(0,len(smooth),3) if smooth[k]>substrate[k]+50]
    dark=sum(rough[k]<substrate[k]-10 for k in on_stroke)
    light=sum(rough[k]>substrate[k]+50 for k in on_stroke)
    columns=[k//3%128 for k in on_stroke]
    column=(min(columns)+max(columns))//2
    striped=[rough[k]>substrate[k]+40 for k in on_stroke if k//3%128==column]
    switches=sum(a!=b for a,b in zip(striped,striped[1:]))
    assert dark>15 and light>15 and switches>=4,(dark,light,switches)

    def mask_png(path, rgba, pixel):
        def chunk(k,b):
            return struct.pack(">I",len(b))+k+b+struct.pack(">I",zlib.crc32(k+b))
        rows=b"".join(bytes([0])+b"".join(bytes(pixel(x,y)) for x in range(16)) for y in range(16))
        path.write_bytes(bytes.fromhex("89504e470d0a1a0a")+chunk(b"IHDR",struct.pack(">IIBBBBB",16,16,8,6 if rgba else 2,0,0,0))+chunk(b"IDAT",zlib.compress(rows))+chunk(b"IEND",b""))
    rgb_mask=folder/"trail-mask.png"
    mask_png(rgb_mask,False,lambda x,y:[255 if y<8 else 0]*3)
    mapped=preview("mapped",vfx_trails=[dict(stroke,texture=rgb_mask.name,blend="alpha")],**moving)
    upper=[k for k in on_stroke if k//384<62]
    lower=[k for k in on_stroke if k//384>84]
    # Upper image rows are the base of the ribbon; white texels are at its tip (v=1).
    assert upper and lower and all(mapped[k]==substrate[k] for k in upper) and all(mapped[k]>substrate[k]+20 for k in lower)

    beam=dict(kind="bolt",pos=[-.9,1.55,.7],target=[.9,1.55,.7],size=[.05,.05],life_s=10,
              jitter=0,branches=0,color=[[.2,.7,1]]*2,intensity=4,edge_color=[.01,.01,.01],seed=17)
    blank=preview("blank")
    straight=preview("laser",vfx_particles=[beam])
    def changed(a,b):
        return {i//3 for i in range(0,len(a),3) if a[i:i+3]!=b[i:i+3]}
    laser_pixels=changed(straight,blank)
    assert len({i%128 for i in laser_pixels})>80 and len({i//128 for i in laser_pixels})<=10
    arc=dict(beam,jitter=.4,branches=3,flicker_hz=24)
    def lightning(name,f,**opts):
        return preview(name,frame=f,fps=48,vfx_particles=[{**arc,**opts}])
    assert lightning("hold",1)==lightning("steady",1,flicker_hz=0)
    jumped=lightning("jump",2)
    assert jumped==lightning("repeat",2) and jumped!=lightning("still-steady",2,flicker_hz=0)
    unbranched=lightning("trunk",2,branches=0)
    extra=changed(jumped,blank)-changed(unbranched,blank)
    assert len(extra)>15 and len({i//128 for i in changed(unbranched,blank)})>10

    hdr=dict(quality="balanced",tonemap_mode="agx",vfx_particles=[arc])
    core=preview("arc-hdr",**hdr)
    halo=preview("arc-bloom",bloom=dict(threshold=1,intensity=1,radius=5),**hdr)
    assert any(a>b+8 for a,b in zip(halo,core))
    attached={k:v for k,v in beam.items() if k!="pos"}
    attached["attach"]=dict(bone="#0",offset=[0,-.3,.7])
    frame=6
    bone=send(dict(op="sample",model="creature.gltf",clip="#0",fps=20,frames=[frame],bones=["#0"]))[0]["#0"]
    anchored=preview("tracked-beam",clip="#0",frame=frame,vfx_particles=[attached])
    expected=dict(beam,pos=[bone[0],bone[1]-.3,bone[2]+.7])
    assert anchored==preview("world-beam",clip="#0",frame=frame,vfx_particles=[expected])

    sprite=folder/"decal.png"
    mask_png(sprite,True,lambda x,y: (0,200,50,255) if x<6 else (0,0,0,255) if x<10 else (255,0,0,0))
    stamp=dict(kind="decal",pos=[0,1.5,.7],normal=[0,0,1],size=[.6,.6],texture=sprite.name,noise=0,opacity=1)
    painted=preview("stamp",vfx_particles=[stamp])
    def pixel(data,x,y):return tuple(data[(y*128+x)*3:(y*128+x)*3+3])
    assert pixel(painted,46,64)[1]>pixel(painted,46,64)[0]+60
    assert pixel(painted,64,64)==(0,0,0) and pixel(painted,84,64)==pixel(blank,84,64)
    rotated=preview("rotated",vfx_particles=[dict(stamp,rotation_deg=90)])
    assert pixel(rotated,64,82)[1]>pixel(rotated,64,82)[0]+60
    spinning=preview("spinning",frame=5,vfx_particles=[dict(stamp,spin_deg_s=360,life_s=10)])
    assert pixel(spinning,64,82)[1]>pixel(spinning,64,82)[0]+60

    ground=dict(camera=dict(projection="ortho",ortho_scale=2.6,pos=[0,3.3,4],target=[0,1.2,0]),floor=True,floor_y=1.)
    stain=dict(kind="decal",pos=[0,1.,-.4],size=[.75,.75],color=[[.8,.1,.1]]*2,noise=0)
    foreground=preview("floor",**ground)
    stained=preview("floor-painted",vfx_particles=[stain],**ground)
    distant=dict(model=None,actors=[dict(model="creature.gltf",offset=[0,0,-3])])
    empty_floor=preview("empty-floor",**ground,**distant)
    full_stain=preview("unobstructed",vfx_particles=[stain],**ground,**distant)
    visible=changed(stained,foreground)
    footprint=changed(full_stain,empty_floor)
    blocked=len(footprint-visible)
    assert len(visible)>300 and blocked>25 and len({i%128 for i in footprint})>1.5*len({i//128 for i in footprint}),(len(visible),blocked)

    organic={k:v for k,v in stain.items() if k!="noise"}
    scattered=preview("scattered",vfx_particles=[organic],**ground)
    assert scattered==preview("default-noise",vfx_particles=[dict(organic,noise=.5)],**ground)
    assert len(changed(scattered,stained))>100
    assert smooth==preview("zero-noise",vfx_trails=[dict(stroke,noise=0)],**moving)

    step={**shot,**fixed,"id":"stamp","frame":0,"vfx_particles":[stamp]}
    batch=dict(op="batch",root_dir="decal-cache",actions=[dict(name="stamp",version="v1",steps=[step])])
    first=send(batch)["actions"][0]["steps"][0]
    assert send(batch)["actions"][0]["steps"][0]["status"]=="cached"
    mask_png(sprite,True,lambda x,y:(255,255,255,255))
    assert "input changed" in send(batch,False)
    batch["actions"][0]["version"]="v2"
    updated=send(batch)["actions"][0]["steps"][0]
    assert updated["status"]=="executed" and pixels(Path(first["product"]))!=pixels(Path(updated["product"]))
    missing=send(dict(shot,frame=0,output="absent.png",vfx_particles=[dict(stamp,texture="absent-mask.png")],dry_run=True),False)
    assert "absent-mask.png" in missing
    print(f"Universal VFX: {dark} dark rim pixels, {light} bright core pixels, {switches} streak transitions, {len(extra)} branch-only pixels, {blocked} occluded decal pixels, RGB/RGBA masks and cache mutation verified, sampled GPU 0 bytes",flush=True)

    for name,hz,seconds in [("bgm",220,.2),("hit",880,.1)]:
        with wave.open(str(folder/(name+".wav")),"wb") as wav:
            wav.setparams((1,2,48000,0,"NONE","not compressed"))
            wav.writeframes(b"".join(struct.pack("<h",round(9000*math.sin(2*math.pi*hz*i/48000))) for i in range(round(seconds*48000))))
    steps=[dict(shot,id="s1",end_frame=11,**fx),
           dict(shot,id="s2",fps=25,end_frame=9,size=96,background=[40,8,4]),
           dict(op="edit",id="movie",clips=[dict(video="@s1"),dict(video="@s2",transition=dict(type="fadeblack",duration_s=.2))],
                audio_tracks=[dict(audio="bgm.wav",loop=True,volume=.3),dict(audio="hit.wav",start_s=.4)])]
    job=dict(op="batch",root_dir="wave16",actions=[dict(name="cutscene",version="v1",steps=steps)])
    result=send(job)
    steps=result["actions"][0]["steps"]
    gpu=[json.loads(Path(s["receipt"]).read_text())["resources"]["gpu_dedicated_sample_peak_bytes"] for s in steps]
    assert all(g in (None,0) for g in gpu),gpu  # CPU steps use no GPU memory: not sampled (null) or sampled 0
    movie=steps[-1]["product"]
    probe=json.loads(subprocess.check_output(["ffprobe","-v","error","-show_streams","-show_format","-of","json",movie]))
    codecs=[s["codec_name"] for s in probe["streams"]]
    duration=float(probe["format"]["duration"])
    assert codecs==["h264","aac"] and abs(duration-(.6+.4-.2))<.055,(codecs,duration)
    samples=subprocess.check_output(["ffmpeg","-nostdin","-v","error","-i",movie,"-map","0:a","-ac","1","-ar","48000","-f","s16le","pipe:1"])
    pcm=struct.unpack("<"+"h"*(len(samples)//2),samples)
    rms=lambda t:math.sqrt(sum(x*x for x in pcm[int(t*48000):int((t+.05)*48000)])/2400)
    assert rms(.65)>300 and rms(.42)>2*rms(.2)
    cached=send(job)["actions"][0]["steps"]
    assert all(s["status"]=="cached" for s in cached),cached
    assert send.metrics["gpu_dedicated_sample_peak_bytes"]==0
    bad=dict(op="edit", clips=[dict(video=movie), dict(video=movie,trim=[0,.1],transition=dict(type="fade",duration_s=.2))],
             dry_run=True, output="bad.mp4")
    assert "shorter than both" in send(bad,False) and not (folder/"bad.mp4").exists()
    # A silent leading clip must occupy its own audio interval on the output timeline.
    embedded=dict(op="edit", clips=[dict(video=steps[0]["product"],trim=[0,.2]),dict(video=movie,trim=[.1,.3])],
                  output="embedded.mp4", output_json="embedded.json")
    queued=send({**embedded,"async":True})
    finished=send(dict(op="job-wait",job_id=queued["job_id"],timeout_ms=30000))["jobs"][0]
    assert finished["status"]=="done" and (folder/"embedded.json").is_file(),finished
    raw=subprocess.check_output(["ffmpeg","-nostdin","-v","error","-i",str(folder/"embedded.mp4"),"-map","0:a","-ac","1","-ar","48000","-f","s16le","pipe:1"])
    mono=struct.unpack("<"+"h"*(len(raw)//2),raw)
    assert max(abs(x) for x in mono[2400:4800])<20 and max(abs(x) for x in mono[14400:16800])>200
    print(f"Wave 16: {bright} brighter pixels, {hidden} occluded pixels, ring radii {radii}, poses frozen frames 2..5, hard cut frame 6, {codecs}, {duration:.3f}s, {len(cached)} cache hits, sampled GPU 0 bytes",flush=True)


def main(folder, suite):
    os.environ.update(FORMFRAME_TEST_NAMESPACE=uuid.uuid4().hex, TEMP=str(folder), TMP=str(folder), TMPDIR=str(folder))
    fixture(folder)
    if suite == "wave15_perf_and_scale":
        return wave15_perf_and_scale(folder)
    if suite == "wave14_parallel_concurrency":
        return wave14_parallel_concurrency(folder)
    server=subprocess.Popen([EXE,"serve","--threads","2","--renders","1"],cwd=folder,stderr=subprocess.PIPE,text=True,encoding="utf8",errors="replace")
    def send(job,success=True):
        with tempfile.NamedTemporaryFile(mode="w",suffix=".json",encoding="utf8",dir=folder,delete=False) as f:
            json.dump(({"model":"creature.gltf",**job} if job["op"] in ("inspect","sample","retarget","align","compare","sheet","trails","score","diff","root-motion","start") else job),f)
        timeout = 300 if suite == "wave13" and os.environ.get("FORMFRAME_TEST_NEDO") == "1" else 50
        r=subprocess.run([EXE,"submit",f.name],capture_output=True,timeout=timeout)
        assert (r.returncode==0)==success,(r.stdout,r.stderr)
        reply=json.loads(r.stdout)
        assert reply["metrics"]["process_lifetime_peak_bytes"]>0
        send.metrics=reply["metrics"]
        return reply["result"] if success else reply["error"]
    try:
        assert "ready" in server.stderr.readline()
        events=queue.Queue()
        def consume():
            for line in server.stderr:
                try: item=json.loads(line)
                except ValueError: continue
                if "event" in item: events.put(item)
        threading.Thread(target=consume,daemon=True).start()
        if suite == "wave16_vfx_and_cutscene_edit":
            return wave16_vfx_and_cutscene_edit(folder,send)
        if suite == "visibility":
            return visibility(folder,send)
        if suite == "phase1_lighting":
            return phase1_lighting(folder,send)
        if suite == "wave13":
            return wave_thirteen(folder,send)
        if suite == "wave12_skeleton_free_silhouette":
            return wave_twelve(folder,send)
        if suite == "wave11_part_silhouette_and_ik":
            return wave_eleven(folder,send)
        if suite == "wave10_calibrate_and_quad_silhouette":
            return wave_ten(folder,send)
        if suite == "wave9_silhouette_fit":
            return wave_nine(folder,send)
        if suite == "wave8_cues_camera_beats":
            return wave_eight(folder,send)
        if suite == "wave1":
            return wave_one(folder, send)
        if suite == "wave3":
            return wave_three(folder, send)
        conf, frames, rt = motion_fixture(folder)
        if suite == "wave7_async_parallel":
            return wave_seven(folder,send,events,rt)
        if suite == "wave2":
            return wave2(folder, send, rt)
        if suite == "wave4":
            fabric_fixture(folder)
            pbr_fixture(folder)
            (folder/"static-map.json").write_text(json.dumps(dict(bones=[])))
            return wave_four(folder, send, rt)
        if suite in ("wave5", "wave6"):
            return quadruped_suite(folder, send, suite)
        core_pipeline(folder, send, server, events, conf, frames, rt)
    finally:
        server.kill();server.wait(timeout=5)

if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("exe", type=Path)
    parser.add_argument("--suite", choices=("all", *SUITES), default="all")
    args = parser.parse_args()
    EXE = str(args.exe.resolve())
    for suite in SUITES if args.suite == "all" else [args.suite]:
        with tempfile.TemporaryDirectory(dir=Path(__file__).resolve().parent, ignore_cleanup_errors=True) as d:
            main(Path(d), suite)
