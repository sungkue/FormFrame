import {readFileSync,writeFileSync} from "node:fs";
import {HDRLoader} from "three/addons/loaders/HDRLoader.js";
import {FloatType,Vector3} from "three";
import bump from "three/src/renderers/shaders/ShaderChunk/bumpmap_pars_fragment.glsl.js";
// Three r180 MIT, see THREE-LICENSE.txt. Horizontal-plane adaptation of Reflector.js.
// FormFrame's upright camera uses a flipped texture Y instead of an inverted up vector.
const job=JSON.parse(readFileSync("walk.json","utf8"));
const normal=new Vector3(0,1,0),plane=new Vector3(0,.001,0);
function reflect(p){return new Vector3().fromArray(p).sub(plane).reflect(normal).add(plane).toArray()}
const keys=job.camera_keys.map(k=>({...k,pos:reflect(k.pos),target:reflect(k.target),roll_deg:-(k.roll_deg||0)}));
writeFileSync("virtual.json",JSON.stringify(keys));
const data=readFileSync("dusk.hdr");
const hdr=new HDRLoader().setDataType(FloatType).parse(data.buffer.slice(data.byteOffset,data.byteOffset+data.byteLength));
writeFileSync("linear.bin",new Uint8Array(hdr.data.buffer));
writeFileSync("size.json",JSON.stringify([hdr.height,hdr.width,4]));
const functions=bump.slice(bump.indexOf("// Bump Mapping"),bump.lastIndexOf("#endif")).replaceAll("texture2D(","texture(").replaceAll("bumpMap,","u_tex0,").replaceAll("bumpScale","0.004");
writeFileSync("surface.glsl","// three.js r180 MIT - THREE-LICENSE.txt\nvec2 vBumpMapUv;\n"+functions+readFileSync("wet.glsl","utf8"));
