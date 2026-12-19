"""Bundle the built mpx-gui so server subprocesses never need WindowServer."""

import argparse
import json
import os
import plistlib
import shutil
import struct
import subprocess
import tempfile
from pathlib import Path

DESKTOP = Path(__file__).resolve().parent


def icon(source, work):
    # ICNS stores a sequence of tagged PNGs. The normal and Retina slots
    # share some pixel sizes. sips only needs to resample each size once.
    def chunk(tag, payload):
        return struct.pack(">4sI", tag, 8 + len(payload)) + payload

    slots = [
        (16, b"icp4"), (32, b"icp5"), (128, b"ic07"), (256, b"ic08"), (512, b"ic09"),
        (32, b"ic11"), (64, b"ic12"), (256, b"ic13"), (512, b"ic14"), (1024, b"ic10"),
    ]
    images = {1024: source.read_bytes()}
    for size, _ in slots:
        if size not in images:
            target = work / f"{size}.png"
            subprocess.run(
                ["sips", "-Z", str(size), source, "--out", target],
                stdout=subprocess.DEVNULL, check=True,
            )
            images[size] = target.read_bytes()
        if struct.unpack(">II", images[size][16:24]) != (size, size):
            raise ValueError(f"Expected a {size} × {size} icon")
    return chunk(b"icns", b"".join(chunk(tag, images[size]) for size, tag in slots))


def package(binary, out):
    if not binary.is_file() or not os.access(binary, os.X_OK):
        raise ValueError(f"Expected an executable at {binary}")
    subprocess.run(["lipo", "-archs", binary], check=True)
    config = json.loads((DESKTOP / "nsh.json").read_text())
    name = config["name"]
    info = {
        "CFBundleDevelopmentRegion": "en",
        "CFBundleDisplayName": name,
        "CFBundleExecutable": name,
        "CFBundleIconFile": "AppIcon",
        "CFBundleIdentifier": config["id"],
        "CFBundleName": name,
        "CFBundlePackageType": "APPL",
        "CFBundleShortVersionString": config["version"],
        "CFBundleSupportedPlatforms": ["MacOSX"],
        "CFBundleVersion": str(config["build"]),
        "LSMinimumSystemVersion": "14.0",
        "NSHighResolutionCapable": True,
        "NSPrincipalClass": "NSApplication",
    }
    out.mkdir(parents=True, exist_ok=True)
    destination = out / f"{name}.app"
    with tempfile.TemporaryDirectory(dir=out) as staging:
        work = Path(staging)
        bundle = work / destination.name
        contents = bundle / "Contents"
        (contents / "MacOS").mkdir(parents=True)
        (contents / "Resources").mkdir()
        (contents / "Info.plist").write_bytes(plistlib.dumps(info))
        (contents / "Resources/AppIcon.icns").write_bytes(icon(DESKTOP / config["icon"], work))
        shutil.copyfile(DESKTOP / "src/theme/walh-LICENSE.txt", contents / "Resources/walh-LICENSE.txt")
        shutil.copy(binary, contents / "MacOS" / name)
        subprocess.run(["codesign", "--force", "--sign", "-", bundle], check=True)
        subprocess.run(["codesign", "--verify", "--strict", "--deep", bundle], check=True)
        # Only replace an earlier build of this bundle in the output directory.
        if destination.is_symlink():
            raise FileExistsError(destination)
        if destination.exists():
            old = plistlib.loads((destination / "Contents/Info.plist").read_bytes())
            if old.get("CFBundleIdentifier") != config["id"]:
                raise FileExistsError(destination)
            # Keep the backup outside staging so even a failed rollback
            # leaves the previous build available for recovery.
            backup = Path(tempfile.mkdtemp(dir=out, prefix=".mpx-backup-"))
            previous = backup / destination.name
            destination.rename(previous)
            try:
                bundle.rename(destination)
            except OSError:
                previous.rename(destination)
                backup.rmdir()
                raise
            shutil.rmtree(backup)
        else:
            bundle.rename(destination)
    print(destination)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path, help="path to the built mpx-gui executable")
    parser.add_argument("--out", type=Path, default=Path("target/desktop"))
    args = parser.parse_args()
    package(args.binary, args.out)
