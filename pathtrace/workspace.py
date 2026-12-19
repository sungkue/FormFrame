"""Local scratch volume and content-addressed, immutable FormFrame Path exports."""
import ctypes
from contextlib import suppress
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess
import tempfile
import uuid


def _ssds():
    """Query fixed volumes directly without starting PowerShell or requiring admin."""
    k = ctypes.windll.kernel32
    k.CreateFileW.restype = ctypes.c_void_p
    for letter in 'ABCDEFGHIJKLMNOPQRSTUVWXYZ':
        root = Path(letter + ':\\')
        if k.GetDriveTypeW(str(root)) != 3:
            continue
        h = ctypes.c_void_p(k.CreateFileW('\\\\.\\' + root.drive, 0, 7, None, 3, 0, None))
        if h.value == ctypes.c_void_p(-1).value:
            continue
        try:
            # IOCTL_STORAGE_QUERY_PROPERTY, StorageDeviceSeekPenaltyProperty
            data, n = ctypes.create_string_buffer(12), ctypes.c_uint32()
            if k.DeviceIoControl(h, 0x2D1400, struct.pack('<III',7,0,0), 12, data, 12,
                                 ctypes.byref(n), None) and n.value >= 9 and data.raw[8] == 0:
                yield root
        finally:
            k.CloseHandle(h)


def _private_windows_dir(root, home):
    # A fixed volume's root often grants all users write access. Create a new
    # directory with an owner-only ACL and remember its file ID in the profile.
    pointer = home / ('volume-' + root.drive[0])
    try:
        name, dev, ino = json.loads(pointer.read_bytes())
        path = root / name
        st = path.lstat()
        if (st.st_dev, st.st_ino) == (dev, ino) and path.is_dir():
            return path
    except (OSError, ValueError, TypeError):
        pass
    class SecurityAttributes(ctypes.Structure):
        _fields_ = [('length',ctypes.c_ulong), ('descriptor',ctypes.c_void_p), ('inherit',ctypes.c_int)]
    k = ctypes.windll.kernel32
    sd = ctypes.c_void_p()
    if not ctypes.windll.advapi32.ConvertStringSecurityDescriptorToSecurityDescriptorW(
            'D:P(A;OICI;FA;;;OW)(A;OICI;FA;;;SY)', 1, ctypes.byref(sd), None):
        raise ctypes.WinError()
    try:
        path = root / ('FormFrame-' + uuid.uuid4().hex)
        attrs = SecurityAttributes(ctypes.sizeof(SecurityAttributes),sd,0)
        if not k.CreateDirectoryW(str(path), ctypes.byref(attrs)):
            raise ctypes.WinError()
    finally:
        k.LocalFree(sd)
    st = path.stat()
    with tempfile.TemporaryDirectory(dir=home) as tmp:
        marker = Path(tmp)/'volume'
        marker.write_text(json.dumps([path.name, st.st_dev, st.st_ino]))
        marker.replace(pointer)
    return path


def scratch_dir():
    custom = os.environ.get('FORMFRAME_PT_SCRATCH')
    if custom:
        path = Path(custom).expanduser().resolve()
        path.mkdir(mode=0o700, parents=True, exist_ok=True)
        return path
    home = Path(os.environ.get('LOCALAPPDATA') or Path.home()/'.cache')/'FormFrame'/'Path'
    try:
        home.mkdir(mode=0o700, parents=True, exist_ok=True)
        if os.name == 'nt':
            drives = []
            for root in _ssds():
                try:
                    drives.append((shutil.disk_usage(root).free,root))
                except OSError:
                    continue
            for free,root in sorted(drives,reverse=True):
                try:
                    path = home if root == Path(home.anchor) else _private_windows_dir(root,home)
                    with tempfile.TemporaryDirectory(dir=path):
                        return path
                except OSError:
                    continue
        return home
    except OSError:
        # Never put a shared cache directly in a world-writable temp directory.
        fallback = Path(tempfile.gettempdir()) / ('formframe-' + str(os.getuid() if hasattr(os,'getuid') else uuid.uuid4().hex))
        fallback.mkdir(mode=0o700, exist_ok=True)
        if hasattr(os,'getuid') and (fallback.is_symlink() or fallback.stat().st_uid != os.getuid() or fallback.stat().st_mode & 0o077):
            raise PermissionError('unsafe temp directory, set FORMFRAME_PT_SCRATCH')
        return fallback


def _digest(path):
    h = hashlib.sha256()
    with path.open('rb') as f:
        for chunk in iter(lambda: f.read(1024*1024), b''):
            h.update(chunk)
    return h.hexdigest()


def _embedded_lod(path):
    # External glTF resources have independent lifetimes. Let the exporter
    # resolve and validate them on every run.
    with path.open('rb') as f:
        magic,version,size,length,kind = struct.unpack('<4sIII4s',f.read(20))
        if (magic,version,kind) != (b'glTF',2,b'JSON') or length > size-20 or size != path.stat().st_size:
            return None
        doc = json.loads(f.read(length))
        if any('uri' in item for field in ('buffers','images') for item in doc.get(field,[])):
            return None
        return any(m.get('name','').startswith('leaf_broadleaf_') for m in doc.get('materials',[]))


def _stamp(path):
    st = path.stat()
    return st.st_dev,st.st_ino,st.st_size,st.st_mtime_ns,st.st_ctime_ns


def _key(exporter,source,job,env):
    geometry = {k:v for k,v in job.items() if k not in ('camera','camera_keys')}
    paths = {source.parent / a['model'] for a in [*([job] if 'model' in job else []),*job.get('actors',[]),*job.get('instances',[])]}
    before = {p:_stamp(p) for p in [exporter,*paths]}
    lod = {p:_embedded_lod(p) for p in paths}
    if None in lod.values():
        return None,None
    flags = [env.get(k) == '1' for k in ('FORMFRAME_PT_PHOTO','FORMFRAME_PT_NIGHT')]
    # An instanced canopy can be simplified based on the entire camera path.
    if flags[0] and any(lod[source.parent/g['model']] for g in job.get('instances',[])) and (job.get('camera') or job.get('camera_keys')):
        geometry = job
        flags.extend(env.get(k) for k in ('FORMFRAME_PT_WIDTH','FORMFRAME_PT_HEIGHT'))
    inputs = [geometry, flags, [_digest(p) for p in [exporter,*sorted(paths)]]]
    return hashlib.sha256(json.dumps(inputs,sort_keys=True).encode()).hexdigest(),before


def _trim(cache,budget):
    entries = []
    for p in cache.glob('*.fft'):
        if not re.fullmatch(r'[0-9a-f]{64}\.[0-9a-f]{64}\.fft',p.name):
            continue
        try:
            st = p.stat()
            entries.append((st.st_mtime_ns,p,st.st_size))
        except (FileNotFoundError, PermissionError):
            pass
    for _,path,size in sorted(entries,reverse=True):
        budget -= size
        if budget < 0:
            # Windows can report access denied while another process deletes
            # the same link. A busy entry gets reconsidered on the next trim.
            with suppress(PermissionError):
                path.unlink(missing_ok=True)


def export_scene(exporter,source,scene,job,env):
    """The worker reads scene without modifying it. Hard links survive eviction."""
    budget = int(env.get('FORMFRAME_PT_CACHE_MB','4096')) * 1024**2
    if budget < 0:
        raise ValueError('FORMFRAME_PT_CACHE_MB must be nonnegative')
    key = None
    status = 'disabled' if not budget else 'bypass'
    if budget:
        try:
            key,stamps = _key(exporter,source,job,env)
        except (OSError, ValueError, TypeError, KeyError, AttributeError, struct.error):
            pass
    cache = scene.parent.parent/'scenes'
    if key:
        try:
            cache.mkdir(mode=0o700,exist_ok=True)
            for p in cache.glob(key+'.*.fft'):
                if p.is_symlink() or not re.fullmatch(key+r'\.[a-f0-9]{64}\.fft',p.name):
                    continue
                os.link(p,scene)
                try:
                    valid = _digest(scene) == p.name.split('.')[1]
                except OSError:
                    valid = False
                if valid and all(_stamp(p)==s for p,s in stamps.items()):
                    with suppress(OSError):
                        os.utime(scene,None)
                        _trim(cache,budget)
                    return 'hit'
                scene.unlink()
                if valid:
                    key = None
                    break
                p.unlink(missing_ok=True)
        except OSError:
            if scene.exists():
                raise
    subprocess.run([exporter,source,scene],check=True,env=env)
    if not key:
        return status
    try:
        if scene.stat().st_size <= budget and all(_stamp(p)==s for p,s in stamps.items()):
            # Atomic publish after the exporter closes the complete scene.
            try:
                os.link(scene,cache/(key+'.'+_digest(scene)+'.fft'))
            except FileExistsError:
                pass
            _trim(cache,budget)
            return 'miss'
    except OSError:
        pass
    return 'uncached'
