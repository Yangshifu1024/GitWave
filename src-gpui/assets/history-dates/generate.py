"""Read numeric Gregorian date patterns from the reference WebKitGTK JavaScriptCore.

Pass the local path to cldr-core/availableLocales.json (CLDR 49.0.0).
JavaScriptCore is used only to regenerate the reference data, never by the app.
"""

import ctypes
import json
import sys
from pathlib import Path


def evaluate(script):
    js = ctypes.CDLL("libjavascriptcoregtk-4.1.so.0")
    js.jsc_context_new.restype = ctypes.c_void_p
    js.jsc_context_evaluate.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_ssize_t]
    js.jsc_context_evaluate.restype = ctypes.c_void_p
    js.jsc_value_to_string.argtypes = [ctypes.c_void_p]
    js.jsc_value_to_string.restype = ctypes.c_char_p
    context = js.jsc_context_new()
    value = js.jsc_context_evaluate(context, script.encode(), -1)
    return json.loads(js.jsc_value_to_string(value))


locales = json.loads(Path(sys.argv[1]).read_text())["availableLocales"]["full"]
script = """
const locales = new Set();
for (const tag of Intl.DateTimeFormat.supportedLocalesOf(INPUT)) {
    const locale = new Intl.Locale(tag);
    for (const name of [locale, locale.maximize(), locale.minimize()]) {
        locales.add(name.baseName);
        locales.add(name.language);
        if (name.region) locales.add(name.language + "-" + name.region);
        if (name.script) locales.add(name.language + "-" + name.script);
    }
}
const result = {};
const date = new Date(Date.UTC(2006, 0, 2));
for (const tag of locales) {
    const fmt = new Intl.DateTimeFormat(tag, {calendar: "gregory", numberingSystem: "latn", timeZone: "UTC"});
    const parts = fmt.formatToParts(date);
    const symbols = {year: {2006: "y"}, month: {"1":"M", "01":"MM"}, day: {"2":"d", "02":"dd"}};
    if (parts.every(p => p.type === "literal" || symbols[p.type]?.[p.value])) {
        const digits = new Intl.DateTimeFormat(tag, {calendar: "gregory"}).resolvedOptions().numberingSystem;
        const pattern = parts.map(p => p.type === "literal"
            ? "'" + p.value.replaceAll("'", "''") + "'" : symbols[p.type][p.value]).join("");
        result[tag] = [pattern, digits];
    }
}
JSON.stringify(result);
""".replace("INPUT", json.dumps(locales))

patterns = evaluate(script)


def parents(tag):
    parts = tag.split("-")
    if len(parts) > 2:
        if len(parts[1]) == 4 and len(parts[2]) in (2, 3):
            yield parts[0] + "-" + parts[2]
        yield "-".join(parts[:-1])
    if len(parts) > 1:
        yield parts[0]


# Store just the regional and script overrides that change the inherited pattern.
groups = {}
overrides = {}
for tag in sorted(patterns, key=lambda t: (t.count("-"), t)):
    pattern = tuple(patterns[tag])
    inherited = next((overrides[p] for p in parents(tag) if p in overrides), None)
    if inherited != pattern:
        overrides[tag] = pattern
        groups.setdefault(pattern, []).append(tag)
lines = ["\t".join((pattern, digits, " ".join(tags))) for (pattern, digits), tags in sorted(groups.items())]
Path(__file__).with_name("patterns.tsv").write_text("\n".join(lines) + "\n")
