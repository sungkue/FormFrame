"""Publish complete files from the render workspace without overwriting another job."""
import errno
import os
import shutil
import tempfile
from pathlib import Path


def _move(source, destination):
    if os.name == 'nt':
        source.rename(destination)  # Windows rename refuses an existing destination.
    else:
        os.link(source, destination)
        source.unlink()


def publish(source, destination):
    try:
        _move(source, destination)
    except OSError as error:
        if error.errno != errno.EXDEV and getattr(error, 'winerror', 0) != 17:
            raise
        # Stage on the output volume. Readers must never see a partial frame.
        with tempfile.TemporaryDirectory(dir=destination.parent) as folder:
            staged = Path(folder) / destination.name
            shutil.copyfile(source, staged)
            _move(staged, destination)
        source.unlink()
