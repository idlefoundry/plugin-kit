#!/usr/bin/env python3
"""Check the 808's Cargo package names and compile IF-20's real OTA declaration."""

import json
import os
import re
import subprocess
import tarfile
import tempfile
import tomllib
from io import BytesIO
from pathlib import Path

KIT = Path(__file__).resolve().parents[1]
MAIN = "bc57597bfd9239f1ed9d8b22435ece9c53556a77"
DRUM = "e4e7e48dee920f85c3eeee6f18aa1fe9744544c9"
IF20 = "035709653590ccabeccd6e5945c1c8dcb94a507e"
EDITOR_PACKAGES = (
    "plugin-kit-editor-state",
    "plugin-kit-library",
    "plugin-kit-settings",
    "plugin-kit-pixels",
)


def git(repo, *args):
    return subprocess.check_output(["git", "-C", repo, *args], text=True)


def run(*args):
    return subprocess.run(
        ["nice", *args], cwd=KIT, capture_output=True, text=True, timeout=30
    )


def check_808(scratch, repo):
    workspace = tomllib.loads(git(repo, "show", f"{DRUM}:Cargo.toml"))
    specs = workspace["workspace"]["dependencies"]
    (editor,) = {specs[name]["rev"] for name in EDITOR_PACKAGES}
    probe = scratch / "probe"
    probe.mkdir()
    manifest = probe / "Cargo.toml"
    (probe / "lib.rs").touch()

    for rev in (editor, MAIN):
        snapshot = scratch / rev
        snapshot.mkdir()
        archive = subprocess.check_output(["git", "-C", KIT, "archive", rev])
        with tarfile.open(fileobj=BytesIO(archive)) as tree:
            tree.extractall(snapshot, filter="data")
        wanted = "\n".join(
            f'{name} = {{ path = {json.dumps(str(snapshot / "crates" / name))} }}'
            for name in EDITOR_PACKAGES
        )
        manifest.write_text(
            '[package]\nname = "probe-808-pins"\nversion = "0.0.0"\nedition = "2024"\n'
            '[workspace]\n[lib]\npath = "lib.rs"\n[dependencies]\n' + wanted + "\n"
        )
        # Resolve the real package manifests from the pinned trees offline.
        result = run(
            "cargo", "metadata", "--offline", "--format-version", "1",
            "--manifest-path", manifest,
        )
        if rev == editor:
            if result.returncode:
                raise SystemExit(result.stderr)
            resolved = {p["name"] for p in json.loads(result.stdout)["packages"]}
            if not set(EDITOR_PACKAGES) <= resolved:
                raise SystemExit(f"Unexpected resolved packages: {resolved}")
            print(f"808 {rev}: resolved all four editor packages")
        else:
            missing = "failed to load manifest for dependency `plugin-kit-"
            if result.returncode == 0 or missing not in result.stderr:
                raise SystemExit(f"Expected Cargo's missing-package error:\n{result.stderr}")
            error = next(line for line in result.stderr.splitlines() if missing in line)
            if not any(name in error for name in EDITOR_PACKAGES):
                raise SystemExit(error)
            for name in EDITOR_PACKAGES:
                if git(KIT, "ls-tree", rev, f"crates/{name}"):
                    raise SystemExit(f"Unexpected crate on main: {name}")
            if "failed to read" not in result.stderr or "No such file" not in result.stderr:
                raise SystemExit(result.stderr)
            print(f"808 {rev}: {error}")
            print("808 main tree: all four editor packages absent")


def check_if20(scratch, repo):
    manifest = tomllib.loads(git(repo, "show", f"{IF20}:Cargo.toml"))
    pin = manifest["workspace"]["dependencies"]["plugin-kit-circuit"]["rev"]
    downstream = git(repo, "show", f"{IF20}:crates/ms20/src/adapt.rs")
    (card,) = re.findall(
        r"^pub const LM13600_OTA: kd::Ota = kd::Ota \{\n.*?^\};",
        downstream,
        flags=re.M | re.S,
    )
    probe = scratch / "if20.rs"
    probe.write_text('#[path = "devices.rs"]\nmod kd;\n' + card + "\n")
    for rev in (pin, MAIN):
        (scratch / "devices.rs").write_text(
            git(KIT, "show", f"{rev}:crates/plugin-kit-circuit/src/devices.rs")
        )
        result = run(
            "rustc", "--edition=2024", "--crate-type=lib", "--emit=metadata",
            "-A", "dead_code", "-o", scratch / "if20.rmeta", probe,
        )
        if rev == pin:
            if result.returncode:
                raise SystemExit(result.stderr)
            print(f"IF-20 {rev}: real LM13600_OTA declaration compiles")
        else:
            fields = re.findall(
                r"error\[E0560\]: struct `Ota` has no field named `(\w+)`",
                result.stderr,
            )
            if result.returncode == 0 or fields != ["gain", "i_knee", "beta_in"]:
                raise SystemExit(f"Expected three missing OTA fields:\n{result.stderr}")
            print(f"IF-20 {rev}: rustc E0560 for {', '.join(fields)}")


def main():
    repos = Path(os.environ.get("PLUGIN_REPOS", Path.home() / "Code"))
    with tempfile.TemporaryDirectory(prefix=".pin-proof-", dir=KIT) as temp:
        scratch = Path(temp)
        check_808(scratch, repos / "808-plugin")
        check_if20(scratch, repos / "if-20")


if __name__ == "__main__":
    main()
