"""Check translation parity and the native error-code catalog."""

import json
import re
import sys
from pathlib import Path


LOCALES = Path(__file__).resolve().parent
CRATES = LOCALES.parents[1] / "crates"
DOMAIN_ERRORS = CRATES / "gitwave-domain/src/error_codes"
NATIVE_SOURCES = (CRATES / "gitwave-desktop/src", CRATES / "gitwave-ui/src")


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
    missing = {
        (path.name, key)
        for source in NATIVE_SOURCES
        for path in source.rglob("*.rs")
        for key in re.findall(r'\bt!\(\s*"([^"]+)"', path.read_text(encoding="utf-8"))
        if key not in messages
    }
    if missing:
        raise ValueError(f"Missing native UI translations: {sorted(missing)}")


if __name__ == "__main__":
    try:
        check()
    except (ValueError, KeyError) as error:
        sys.exit(str(error))
