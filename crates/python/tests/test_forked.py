"""On Linux, Python's `multiprocessing` and many background workers copy ("fork") a process that is already running."""

import os
import signal
import sys
import time
import warnings

import numpy as np
import pytest

import geotiffy

rasterio = pytest.importorskip("rasterio")
pytestmark = pytest.mark.skipif(not hasattr(os, "fork"), reason="this system cannot fork")


@pytest.fixture
def source(tmp_path):
    path = tmp_path / "source.tif"
    values = np.random.default_rng(1).random((1500, 1500), dtype="float32")
    profile = {"width": 1500, "height": 1500, "count": 1, "dtype": "float32", "crs": "EPSG:32631"}
    with rasterio.open(
        path, "w", driver="GTiff", transform=rasterio.transform.from_origin(500000, 4983000, 1, 1), **profile
    ) as file:
        file.write(values, 1)
    return path


def in_forks(work, count=4, seconds=30):
    """Runs work in forked processes, and returns what each ended with: 0 when it went well, `None` when it hung."""
    processes = []
    for number in range(count):
        with warnings.catch_warnings():
            # Python warns that threads are running, which is what this is about.
            warnings.simplefilter("ignore", DeprecationWarning)
            process = os.fork()
        if process == 0:
            try:
                work(number)
                os._exit(0)
            except BaseException as error:
                print(repr(error), file=sys.stderr, flush=True)
                os._exit(1)
        processes.append(process)
    codes = dict.fromkeys(processes)
    end = time.monotonic() + seconds
    while None in codes.values() and time.monotonic() < end:
        for process in [process for process, code in codes.items() if code is None]:
            ended, status = os.waitpid(process, os.WNOHANG)
            if ended:
                codes[process] = os.waitstatus_to_exitcode(status)
        time.sleep(0.02)
    for process in [process for process, code in codes.items() if code is None]:
        os.kill(process, signal.SIGKILL)
        os.waitpid(process, 0)
    return list(codes.values())


def test_a_fork_converts_after_its_parent_did(tmp_path, source):
    geotiffy.open(source).convert(tmp_path / "parent.tif", crs=4326)
    expected = geotiffy.open(tmp_path / "parent.tif").read()

    def work(number):
        result = tmp_path / f"{number}.tif"
        geotiffy.open(source).convert(result, crs=4326)
        assert np.array_equal(geotiffy.open(result).read(), expected, equal_nan=True)

    assert in_forks(work) == [0, 0, 0, 0]
    # The parent still has its own threads.
    geotiffy.open(source).convert(tmp_path / "after.tif", crs=4326)


def test_a_file_opened_before_a_fork_is_refused_in_it(source):
    raster = geotiffy.open(source)

    def work(_):
        with pytest.raises(geotiffy.Error, match="open it again"):
            raster.read()

    assert in_forks(work, count=1) == [0]
    assert raster.read().shape == (1500, 1500)
