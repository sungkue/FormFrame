"""Clear daytime environment for outdoor shots with no HDR map."""
import numpy as np


def night_sky():
    """Moonless blue sky with a brighter horizon, linear BGR."""
    h = 512
    y = np.cos((np.arange(h // 2) + .5) * np.pi / h)
    env = np.empty((h, 2*h, 3), np.float32)
    env[:h // 2] = (.27 + 1.65 * np.exp(-5*y))[:, None, None] * [.11, .047, .015]
    env[h // 2:] = [.002, .001, .0004]
    return env


def daylight():
    """Return a linear BGR lat-long map, Y up, sun from upper left at 38 degrees."""
    h = 512
    step = np.pi / h
    theta = (np.arange(h // 2) + .5) * step
    phi = (np.arange(2 * h) + .5) * step - np.pi
    elevation, azimuth = np.radians([38, 135])
    y = np.cos(theta)[:, None]
    radius = 6371.0  # km

    # Single scattering in concentric shells. Integrate once per latitude,
    # approximating the sun path by a fixed zenith angle across the atmosphere.
    z = 80 * np.linspace(0, 1, 49)**2
    distance = np.sqrt((radius * y)**2 + z * (2 * radius + z)) - radius * y
    ds = np.diff(distance)[:, :, None]
    mid = .5 * (z[:-1] + z[1:])[:, None]
    beta_r, beta_m = np.array([.0331, .0136, .0058]), .012
    ray = np.exp(-mid / 8) * beta_r
    mie = np.exp(-mid / 1.2) * beta_m
    depth = ds * (ray + mie)
    solar = (8 * ray + 1.2 * mie) / np.sin(elevation)
    weight = ds * np.exp(.5 * depth - depth.cumsum(axis=1) - solar)
    mu = y * np.sin(elevation) + np.sin(theta)[:, None] * np.cos(elevation) * np.cos(phi - azimuth)
    g = .8
    phase_r = 3 / (16 * np.pi) * (1 + mu**2)
    phase_m = (1 - g*g) / (4 * np.pi) / (1 + g*g - 2*g*mu)**1.5
    env = np.empty((h, 2*h, 3), np.float32)
    sky = env[:h // 2]
    sky[:] = phase_r[..., None] * (weight * ray).sum(axis=1)[:, None, :]
    sky += phase_m[..., None] * (weight * mie * .9).sum(axis=1)[:, None, :]

    # Conserve direct sunlight over the sampled disc even at subpixel edges.
    solid = 2 * step * np.sin(.5 * step) * np.sin(theta)[:, None]
    disc = np.clip(.5 + (np.radians(.266) - np.arccos(mu)) / step, 0, 1)
    sun = np.exp(-(8 * beta_r + 1.2 * beta_m) / np.sin(elevation))
    sky += disc[..., None] * (sun / (disc * solid).sum())

    # A horizontal 18% diffuse card meters at 18% after the default +1.25 EV.
    white = np.einsum('ijk,ij->k', sky, solid * y) / np.pi
    env[h // 2:] = .18 * white
    env /= (white @ [.0722, .7152, .2126]) * 2**1.25
    return env


if __name__ == '__main__':
    n = night_sky()
    assert n.shape == (512, 1024, 3) and n.dtype == np.float32
    assert 0 < n[0, 0, 2] < n[0, 0, 0] < n[255, 0, 0] < 1
    a = daylight()
    assert a.shape == (512, 1024, 3) and a.dtype == np.float32
    assert np.isfinite(a).all() and a.min() > 0
    assert a[0, 0, 0] > a[0, 0, 2]
    row, col = np.unravel_index(a[..., 1].argmax(), a.shape[:2])
    assert abs(row + .5 - 52 * 512 / 180) < 1 and abs(col + .5 - 896) < 1
    assert np.isclose(a[-1, 0] @ [.0722, .7152, .2126] * 2**1.25, .18)
