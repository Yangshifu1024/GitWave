"""Verify NSGo release appcasts against their installers before uploading a draft."""

import base64
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
from xml.etree import ElementTree


SPARKLE = "{http://www.andymatuschak.org/xml-namespaces/sparkle}"


def verify_target(source, target, install_suffixes, public_key, scratch):
    tag = os.environ["GITHUB_REF_NAME"]
    version = tag.removeprefix("v")
    system = target.split("_")[0]
    prefix = f"gitwave-{version}-{target.replace('_', '-')}"
    expected = {f"{prefix}{suffix}" for suffix in install_suffixes}
    release_url = (
        f"https://github.com/{os.environ['GITHUB_REPOSITORY']}/releases/download/{tag}/"
    )
    appcast = source / f"appcast-{target}.xml"
    files = [appcast]
    for item in ElementTree.parse(appcast).findall("./channel/item"):
        enclosure, = item.findall("enclosure")
        url = enclosure.attrib["url"]
        name = url.removeprefix(release_url)
        if name == url or name not in expected:
            raise ValueError(f"{appcast.name}: unexpected or duplicate installer {url}")
        expected.remove(name)
        package = source / name
        for field in (SPARKLE + "version", SPARKLE + "shortVersionString"):
            if item.findtext(field) != version or enclosure.get(field) != version:
                raise ValueError(f"{name}: wrong appcast version")
        if enclosure.get(SPARKLE + "os") != system:
            raise ValueError(f"{name}: wrong appcast platform")
        if system == "windows" and enclosure.get(SPARKLE + "installerArguments") != "/S /RELAUNCH":
            raise ValueError(f"{name}: wrong Windows updater arguments")
        if int(enclosure.attrib["length"]) != package.stat().st_size:
            raise ValueError(f"{name}: wrong package length")
        with package.open("rb") as stream:
            sha256 = hashlib.file_digest(stream, "sha256").hexdigest()
        if enclosure.get(SPARKLE + "sha256") != sha256:
            raise ValueError(f"{name}: wrong SHA-256 in appcast")
        checksum = package.with_name(name + ".sha256")
        if checksum.read_text().split() != [sha256, name]:
            raise ValueError(f"{name}: wrong SHA-256 sidecar")
        signature = scratch / "signature"
        signature.write_bytes(base64.b64decode(enclosure.attrib[SPARKLE + "edSignature"], validate=True))
        subprocess.run(
            ["openssl", "pkeyutl", "-verify", "-pubin", "-keyform", "DER",
             "-inkey", public_key, "-rawin", "-in", package, "-sigfile", signature],
            check=True,
        )
        files.extend((package, checksum))
    if expected:
        raise ValueError(f"{appcast.name}: missing installers {', '.join(sorted(expected))}")
    return files


def main(source, output):
    targets = {
        "linux_x64": (".deb", ".AppImage", ".pkg.tar.gz"),
        "macos_arm64": (".dmg",),
        "windows_x64": ("-setup.exe",),
    }
    with TemporaryDirectory() as temporary:
        scratch = Path(temporary)
        public_key = scratch / "updates.der"
        key = base64.b64decode(os.environ["NSGO_UPDATES_PUBLIC_KEY"], validate=True)
        if len(key) != 32:
            raise ValueError("NSGO_UPDATES_PUBLIC_KEY must contain a 32-byte Ed25519 public key")
        # DER SubjectPublicKeyInfo header for a raw Ed25519 public key.
        public_key.write_bytes(bytes.fromhex("302a300506032b6570032100") + key)
        files = []
        for target, suffixes in targets.items():
            files.extend(verify_target(source / f"gitwave-{target}", target, suffixes, public_key, scratch))
        output.mkdir()
        for path in files:
            shutil.copy2(path, output / path.name)


if __name__ == "__main__":
    main(Path(sys.argv[1]), Path(sys.argv[2]))
