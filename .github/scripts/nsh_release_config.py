"""Set the production updater metadata in the release runner's checkout."""

import json
import os
from pathlib import Path


release = json.loads(Path("release.json").read_text(encoding="utf-8"))
config_path = Path("nsh.json")
config = json.loads(config_path.read_text(encoding="utf-8"))
public_key = os.environ.get("NSH_UPDATE_PUBLIC_KEY", "").strip()
if not public_key:
    raise SystemExit("Configure the NSH_UPDATE_PUBLIC_KEY repository variable before packaging a release.")
version = os.environ["VERSION"]
if release["version"] != version or config["version"] != version:
    raise SystemExit("release.json and nsh.json must match the release tag.")
config["updater"] = {"url": release["updater"]["url"], "publicKey": public_key}
config_path.write_text(json.dumps(config, indent=2) + "\n", encoding="utf-8")
