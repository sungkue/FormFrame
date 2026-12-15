"""Install AgX display data or Windows movie libraries."""
from pathlib import Path
from importlib.util import find_spec
import argparse, shutil

def install_agx(dst):
    import hashlib
    import urllib.request
    base = 'https://raw.githubusercontent.com/blender/blender/v4.5.3/release/datafiles/colormanagement/'
    # Only files referenced by the scene_linear -> sRGB AgX display processor.
    for name, digest in {
        'config.ocio': 'aa4142b29b5a472aa5cb895020aa8cb673c95a31660eeee451f8a820694d3b16',
        'luts/AgX_Base_sRGB.cube': 'e707a36f3e90ee79bc342332febf91334c02ce3974cac700ece00ca9d4507491',
        'luts/xyz_E_to_D65.spimtx': '24c1d78b42022f9a996b0f568b3fd6ceadb70a41e58520bc720fd618559c5301',
    }.items():
        path = dst/name
        if path.is_file() and hashlib.sha256(path.read_bytes().replace(b'\r\n', b'\n')).hexdigest() == digest:
            continue
        with urllib.request.urlopen(base + name, timeout=60) as response:
            data = response.read(3_000_000)
        if hashlib.sha256(data).hexdigest() != digest:
            raise SystemExit(f'Unexpected AgX data: {name}')
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)

def installed(package):
    spec = find_spec(package)
    if not spec or not spec.origin:
        raise SystemExit(f"Install {package} first or supply its directory")
    return Path(spec.origin).parent

if __name__ == '__main__':
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument('--bpy', type=Path)
    ap.add_argument('--ocio', type=Path)
    ap.add_argument('--agx', action='store_true', help='Download just the Blender 4.5.3 AgX sRGB display data')
    args = ap.parse_args()
    root = Path(__file__).resolve().parent/'runtime'
    dst = root/'bpy'
    color = Path('4.5/datafiles/colormanagement')
    if args.agx:
        install_agx(dst/color)
        import PyOpenColorIO as ocio
        config = ocio.Config.CreateFromFile(str(dst/color/'config.ocio'))
        view = ocio.DisplayViewTransform(src='scene_linear', display='sRGB', view='AgX')
        config.getProcessor(view).getDefaultCPUProcessor()
        raise SystemExit(0)
    src = args.bpy or installed('bpy')
    ocio = args.ocio or installed('PyOpenColorIO')
    files = ['OpenImageDenoise.dll','OpenImageDenoise_core.dll','OpenImageDenoise_device_cpu.dll',
             'OpenImageDenoise_device_cuda.dll','tbb12.dll','tbbmalloc.dll']
    for path in [src/f for f in files]+[src/color/'config.ocio',ocio/'__init__.py']:
        if not path.is_file():
            raise SystemExit(f'Missing {path}')
    dst.mkdir(exist_ok=True, parents=True)
    for f in files:
        shutil.copy2(src/f,dst/f)
    shutil.copytree(src/color,dst/color,dirs_exist_ok=True)
    shutil.copytree(ocio,root/'PyOpenColorIO',dirs_exist_ok=True,ignore=shutil.ignore_patterns('__pycache__'))
    print(root)
