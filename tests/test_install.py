from pathlib import Path
from unittest.mock import patch

from tools import install


def test_mingw_unicode_checkout_preserves_existing_install_on_copy_error(tmp_path):
    root = tmp_path / "Máy mới"
    target = "x86_64-pc-windows-gnu"
    binary = root / "target" / target / "release/cinecore.exe"
    binary.parent.mkdir(parents=True)
    binary.write_bytes(b"previous")

    def compile_stub(cwd, command, *, env):
        assert cwd == root and command[-2] == "--target-dir"
        exe = Path(command[-1]) / target / "release/cinecore.exe"
        exe.parent.mkdir(parents=True)
        exe.write_bytes(b"new")

    with patch.object(install, "run", compile_stub):
        args = root, ["cargo", "build", "--target", target], binary, None
        with patch.object(install.shutil, "copy2", side_effect=OSError("disk full")):
            try:
                install.build_release(*args)
            except OSError as exc:
                assert str(exc) == "disk full"
            else:
                raise AssertionError("Copy failure was hidden")
        assert binary.read_bytes() == b"previous"
        install.build_release(*args)
        assert binary.read_bytes() == b"new"
