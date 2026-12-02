"""Read numeric date patterns from the reference WebKitGTK JavaScriptCore.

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
function numericPattern(tag, options, date, year) {
    const fmt = new Intl.DateTimeFormat(tag, {...options, timeZone: "UTC"});
    const digits = new Intl.NumberFormat(tag, {numberingSystem: fmt.resolvedOptions().numberingSystem});
    const ascii = new Map(Array.from({length: 10}, (_, i) => [digits.format(i), String(i)]));
    const parts = fmt.formatToParts(date).map(part => {
        const value = Array.from(part.value, c => ascii.get(c) ?? c).join("");
        // WebKitGTK labels the Burmese Persian year as "unknown".
        if (part.type === "unknown" && value === year) return {type: "year", value};
        return ["year", "month", "day"].includes(part.type) ? {...part, value} : part;
    });
    const symbols = {year: {[year]: "y"}, month: {"1":"M", "01":"MM"}, day: {"2":"d", "02":"dd"}};
    if (!parts.every(p => p.type === "literal" || p.type === "era" || symbols[p.type]?.[p.value])) return "-";
    let pattern = "", literal = "";
    function flush() {
        if (literal) pattern += "'" + literal.replaceAll("'", "''") + "'";
        literal = "";
    }
    for (const part of parts) {
        if (part.type === "era" || part.type === "literal") {
            literal += part.value;
        } else {
            flush();
            pattern += symbols[part.type][part.value];
        }
    }
    flush();
    return pattern;
}
for (const tag of locales) {
    const gregorian = numericPattern(tag, {calendar: "gregory", numberingSystem: "latn"}, Date.UTC(2006, 0, 2), "2006");
    if (gregorian === "-") continue;
    const {numberingSystem, calendar} = new Intl.DateTimeFormat(tag).resolvedOptions();
    // 22 March 2023 is 2 Farvardin 1402. Single-digit day and month reveal padding.
    const persian = calendar === "persian" ? numericPattern(tag, {}, Date.UTC(2023, 2, 22), "1402") : "-";
    const explicitTag = new Intl.Locale(tag, {calendar: "persian"}).toString();
    const explicitPersian = numericPattern(explicitTag, {}, Date.UTC(2023, 2, 22), "1402");
    result[tag] = [gregorian, numberingSystem, calendar, persian, explicitPersian];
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
lines = ["\t".join((*profile, " ".join(tags))) for profile, tags in sorted(groups.items())]
Path(__file__).with_name("patterns.tsv").write_text("\n".join(lines) + "\n")
supported = evaluate('JSON.stringify(["calendar", "numberingSystem"].map(k => Intl.supportedValuesOf(k)))')
Path(__file__).with_name("keywords.tsv").write_text("\n".join(" ".join(items) for items in supported) + "\n")
