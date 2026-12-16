"""Run python pathtrace/test_exposure.py (no GPU required)."""
import json
from types import SimpleNamespace

import numpy as np

from movie import exposure_gain


def check():
    def shot(light='daylight', auto=True):
        return SimpleNamespace(photoreal=True, auto_exposure=auto, lighting=light,
                               night=light == 'night', ev=1.25)

    dark = np.full((100, 100, 3), .004, np.float32)
    bright = dark * 1000
    manual = shot(auto=False)
    assert exposure_gain(manual, dark) == np.float32(2**1.25)
    assert not hasattr(manual, 'exposure_meter')
    assert exposure_gain(shot(), dark * 0) == np.float32(2**1.25)
    night = shot('night')
    before = dark.copy()
    night_gain = exposure_gain(night, dark)
    assert np.array_equal(before, dark)
    assert night_gain == exposure_gain(night, bright)  # no video pumping
    assert 2**1.25 < night_gain < exposure_gain(shot(), dark)
    assert exposure_gain(shot('HDR'), bright) < 1
    dark[0, 0] = 50000
    assert exposure_gain(shot('night'), dark) == night_gain
    dark[:10] = 1
    assert exposure_gain(shot('night'), dark) < night_gain
    json.dumps(vars(night), allow_nan=False)


if __name__ == '__main__':
    check()
