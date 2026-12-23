"""The KOREV Vox name lives in several files that must agree. The rename from
Freefall missed some of them: the release check refused the renamed installers,
and `freefall doctor` looked for the wrong app."""

from __future__ import annotations

import importlib.util
import plistlib
import re
from pathlib import Path

from freefall import app_status, cli

ROOT = Path(__file__).resolve().parents[1]
RELEASE = (ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8")
PLIST = plistlib.loads((ROOT / "app/Resources/Freefall-Info.plist").read_bytes())


def test_the_release_check_accepts_the_files_the_workflow_builds():
    spec = importlib.util.spec_from_file_location("release_files", ROOT / "scripts/ci/release_files.py")
    release_files = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(release_files)
    built = set(re.findall(r"^\s+path: out/(\S+)$", RELEASE, re.M))
    assert len(built) == 3
    assert built == set(release_files.INSTALLERS)


def test_the_brain_and_the_app_use_the_same_name_and_id():
    assert app_status.APP_NAME == PLIST["CFBundleName"] == PLIST["CFBundleExecutable"]
    assert cli.APP_ID == PLIST["CFBundleIdentifier"]
    keychain = (ROOT / "app/Sources/FreefallClient/KeychainWrite.swift").read_text(encoding="utf-8")
    assert f'["FREEFALL_KEYCHAIN_SERVICE"] ?? "{cli.APP_ID}"' in keychain
    bundle = (ROOT / "app/scripts/bundle.sh").read_text(encoding="utf-8")
    assert f'make_app "{app_status.APP_NAME}" FreefallApp' in bundle


def test_no_source_path_reaches_a_release_app():
    """#filePath puts the build machine's path in the binary; build_dmg.sh and
    check_dmg.sh refuse an app that carries it. Debug builds only."""
    for path in sorted((ROOT / "app/Sources").rglob("*.swift")):
        debug = False
        for i, line in enumerate(path.read_text(encoding="utf-8").splitlines(), start=1):
            code = line.strip()
            if code == "#if DEBUG":
                debug = True
            elif code.startswith(("#else", "#endif")):
                debug = False
            elif "#filePath" in code and not code.startswith("//"):
                assert debug, f"{path.relative_to(ROOT)}:{i}: #filePath outside #if DEBUG"
