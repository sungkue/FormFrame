"""Install optional movie libraries from local wheels or an unpacked bpy directory."""
from pathlib import Path
from importlib.util import find_spec
import argparse, shutil

def installed(package):
    spec = find_spec(package)
    if not spec or not spec.origin:
        raise SystemExit(f"Install {package} first or supply its directory")
    return Path(spec.origin).parent

if __name__ == '__main__':
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument('--bpy', type=Path)
    ap.add_argument('--ocio', type=Path)
    args = ap.parse_args()
    src = args.bpy or installed('bpy')
    ocio = args.ocio or installed('PyOpenColorIO')
    root = Path(__file__).resolve().parent/'runtime'
    dst = root/'bpy'
    files = ['OpenImageDenoise.dll','OpenImageDenoise_core.dll','OpenImageDenoise_device_cpu.dll',
             'OpenImageDenoise_device_cuda.dll','tbb12.dll','tbbmalloc.dll']
    color = Path('4.5/datafiles/colormanagement')
    for path in [src/f for f in files]+[src/color/'config.ocio',ocio/'__init__.py']:
        if not path.is_file():
            raise SystemExit(f'Missing {path}')
    dst.mkdir(exist_ok=True, parents=True)
    for f in files:
        shutil.copy2(src/f,dst/f)
    shutil.copytree(src/color,dst/color,dirs_exist_ok=True)
    shutil.copytree(ocio,root/'PyOpenColorIO',dirs_exist_ok=True,ignore=shutil.ignore_patterns('__pycache__'))
    print(root)
