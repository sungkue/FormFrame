from PIL import Image
import numpy as np,subprocess as sp,imageio_ffmpeg as ff,json
from pathlib import Path as P
keys='wet0 wet119 off60 wet60'.split()
for k in keys+['mirror0','mirror60','mirror119']:
 a=np.array(Image.open(k+'.png'))
 assert a.std()>15 and not json.loads(P(k+'--final.log').read_text().splitlines()[-1]).get('adjusted')
d=abs(np.array(Image.open('wet60.png'),float)-np.array(Image.open('off60.png'),float))
print('road and top difference',d[500:650,540:740].mean(),d[:300].mean())
assert d[500:650,540:740].mean()>5
sp.run([ff.get_ffmpeg_exe(),'-v','error','-y','-f','image2pipe','-c:v','png','-i','-','-vf','scale=560:315,tile=2x2','grid.jpg'],input=b''.join(P(k+'.png').read_bytes() for k in keys),check=True)
