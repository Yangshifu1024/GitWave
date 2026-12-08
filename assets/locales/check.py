"""Check translation parity and the native error-code catalog."""

import json
import re
import sys
from pathlib import Path


LOCALES = Path(__file__).resolve().parent
ROOT = LOCALES.parents[1]
CRATES = ROOT / "crates"
GO_ERRCODES = ROOT / "internal/domain/errcodes"
DOMAIN_ERRORS = CRATES / "gitwave-domain/src/error_codes"
GO_UI = ROOT / "internal/ui"


def leaves(value, prefix=""):
    if isinstance(value, dict) and value:
        for key, child in value.items():
            path = f"{prefix}.{key}" if prefix else key
            yield from leaves(child, path)
    else:
        yield prefix, value


def placeholders(text):
    return set(re.findall(r"\{\{(\w+)\}\}", text))


def check():
    catalogs = {
        locale: {path.name: json.loads(path.read_text(encoding="utf-8"))
                 for path in (LOCALES / locale).glob("*.json")}
        for locale in ("en", "zh-CN")
    }
    english, chinese = catalogs.values()
    if not english or english.keys() != chinese.keys():
        raise ValueError("English and Chinese must define the same catalog files")
    for name in english:
        en = dict(leaves(english[name]))
        zh = dict(leaves(chinese[name]))
        if en.keys() != zh.keys():
            raise ValueError(f"{name}: mismatched message keys: {en.keys() ^ zh.keys()}")
        for key in en:
            if not all(isinstance(text, str) and text for text in (en[key], zh[key])):
                raise ValueError(f"{name}/{key}: expected nonempty translations")
            if placeholders(en[key]) != placeholders(zh[key]):
                raise ValueError(f"{name}/{key}: mismatched interpolation placeholders")

    if GO_ERRCODES.is_dir():
        declared = {
            code
            for path in GO_ERRCODES.glob("*.go")
            if not path.name.endswith("_test.go") and path.name != "codes.go"
            for code in re.findall(r'^\s+[A-Za-z0-9_]+\s*=\s*"([^"]+)"',
                                   path.read_text(encoding="utf-8"),
                                   flags=re.MULTILINE)
        }
    else:
        declared = {
            code
            for path in DOMAIN_ERRORS.glob("*.rs")
            for code in re.findall(r'pub const [A-Z0-9_]+: &str = "([^"]+)";',
                                   path.read_text(encoding="utf-8"))
        }
    translated = {
        code
        for name, catalog in english.items()
        if name.startswith("errors")
        for code, _ in leaves(catalog["errors"])
    }
    if not declared or declared != translated:
        raise ValueError(f"Domain error catalog differs from translations: {declared ^ translated}")

    messages = {key for catalog in english.values() for key, _ in leaves(catalog)}
    missing = set()
    for source in (CRATES / "gitwave-desktop/src", CRATES / "gitwave-ui/src"):
        if source.is_dir():
            for path in source.rglob("*.rs"):
                for key in re.findall(r'\bt!\(\s*"([^"]+)"', path.read_text(encoding="utf-8")):
                    if key not in messages:
                        missing.add((path.name, key))
    if GO_UI.is_dir():
        for path in GO_UI.rglob("*.go"):
            if path.name.endswith("_test.go"):
                continue
            for key in re.findall(r'(?:[Ll]ocale)\.(?:T|TR|R|TMap|Lookup)\(\s*"([^"]+)"',
                                  path.read_text(encoding="utf-8")):
                if key not in messages:
                    missing.add((str(path.relative_to(ROOT)), key))
    if missing:
        raise ValueError(f"Missing UI translations: {sorted(missing)}")


if __name__ == "__main__":
    try:
        check()
    except (ValueError, KeyError) as error:
        sys.exit(str(error))
