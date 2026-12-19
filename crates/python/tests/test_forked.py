"""On Linux, Python's `multiprocessing` and many background workers copy ("fork") a process that is already running."""

import gc
import os
import signal
import sys
import time
import warnings
from functools import partial

import numpy as np
import pytest
from conftest import names

import geotiffy

pytestmark = pytest.mark.skipif(not hasattr(os, "fork"), reason="this system cannot fork")


@pytest.fixture
def source(tmp_path):
    path = tmp_path / "source.tif"
    values = np.random.default_rng(1).random((1500, 1500), dtype="float32")
    geotiffy.write(path, values, crs=32631, bounds=(500000, 4981500, 501500, 4983000))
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


def test_a_fork_calculates_after_its_parent_did(tmp_path, source):
    # Threads of its own read the coordinate system first in the fork, then the thread that forked reads it again.
    geotiffy.calculate("A * 2", [source], tmp_path / "parent.tif")

    def work(number):
        result = tmp_path / f"{number}.tif"
        geotiffy.calculate("A * 2", [source], result)
        assert geotiffy.open(result).stats().highest == pytest.approx(2 * geotiffy.open(source).stats().highest)

    assert in_forks(work) == [0, 0, 0, 0]


def test_a_file_opened_before_a_fork_is_refused_in_it(source):
    raster = geotiffy.open(source)

    def work(_):
        with pytest.raises(geotiffy.Error, match="open it again"):
            raster.read()

    assert in_forks(work, count=1) == [0]
    assert raster.read().shape == (1500, 1500)


def test_an_unfinished_file_is_left_to_the_process_that_began_it(tmp_path):
    path = tmp_path / "new.tif"
    ones = np.ones((600, 600), "uint8")
    held = [geotiffy.create(path, dtype="uint8", width=600, height=600)]
    held[0].write(ones)

    def work(_):
        with pytest.raises(geotiffy.Error, match="before this process was forked"):
            held[0].write(ones)
        held[0].give_up()
        # Nothing else holds it: the copy ends here.
        held.clear()

    assert in_forks(work, count=2) == [0, 0]
    held[0].finish()
    assert np.array_equal(geotiffy.open(path).read(), ones)
    assert names(tmp_path) == ["new.tif"]


def test_edits_are_left_to_the_process_that_made_them(tmp_path, source, monkeypatch):
    folder = tmp_path / "temporary"
    folder.mkdir()
    monkeypatch.setenv("TMPDIR", str(folder))
    raster = geotiffy.open(source)
    held = [raster.edit()]
    held[0].set(5, everywhere=True)
    held.append(held[0].view())
    temporary = names(folder)
    assert temporary

    def work(_):
        edit, view = held
        for use in [edit.undo, edit.save, view.read, partial(edit.set, 6, pixel=(0, 0))]:
            with pytest.raises(geotiffy.Error, match="before this process was forked"):
                use()
        edit.close()
        # Nothing else holds them: the copies end here.
        held.clear()
        del edit, view
        gc.collect()
        # It can make its own.
        with geotiffy.open(source).edit() as own:
            own.set(7, everywhere=True)
            assert own.view().stats().highest == 7
            own.undo()

    assert in_forks(work, count=2) == [0, 0]
    assert names(folder) == temporary
    edit, view = held
    assert view.stats().lowest == 5
    edit.save()
    assert raster.stats().lowest == 5
    edit.close()
    assert names(folder) == []


def test_a_fork_downloads_tiles_after_its_parent_did(tmp_path, tiles):
    basemap = geotiffy.Basemap("Mine", tiles.url)

    def draw(west):
        view = (west, 5000000, west + 100000, 5100000)
        return geotiffy.Project([geotiffy.Layer(basemap=basemap)], crs=3857, view=view).picture(200)

    def work(number):
        assert (draw(1000000 * number)[..., 3] == 255).all()

    work(5)
    assert in_forks(work) == [0, 0, 0, 0]
    work(6)
