package errcodes_test

import (
	"encoding/json"
	"io/fs"
	"path"
	"regexp"
	"sort"
	"strings"
	"testing"

	"github.com/Yangshifu1024/GitWave/assets"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
)

var placeholderPattern = regexp.MustCompile(`\{\{(\w+)\}\}`)

func flattenLeaves(t *testing.T, v any, prefix string, out map[string]string) {
	t.Helper()
	obj, ok := v.(map[string]any)
	if ok && len(obj) > 0 {
		for k, child := range obj {
			next := k
			if prefix != "" {
				next = prefix + "." + k
			}
			flattenLeaves(t, child, next, out)
		}
		return
	}
	s, ok := v.(string)
	if !ok || s == "" {
		t.Fatalf("leaf %q must be a non-empty string, got %T (%v)", prefix, v, v)
	}
	out[prefix] = s
}

func extractPlaceholders(s string) []string {
	matches := placeholderPattern.FindAllStringSubmatch(s, -1)
	seen := make(map[string]struct{}, len(matches))
	for _, m := range matches {
		seen[m[1]] = struct{}{}
	}
	res := make([]string, 0, len(seen))
	for k := range seen {
		res = append(res, k)
	}
	sort.Strings(res)
	return res
}

func loadCatalog(t *testing.T, locale string) map[string]map[string]string {
	t.Helper()
	dir := path.Join("locales", locale)
	entries, err := fs.ReadDir(assets.LocalesFS, dir)
	if err != nil {
		t.Fatalf("read locale dir %s: %v", dir, err)
	}
	catalog := make(map[string]map[string]string)
	for _, entry := range entries {
		if entry.IsDir() || !strings.HasSuffix(entry.Name(), ".json") {
			continue
		}
		raw, err := fs.ReadFile(assets.LocalesFS, path.Join(dir, entry.Name()))
		if err != nil {
			t.Fatalf("read %s/%s: %v", locale, entry.Name(), err)
		}
		var doc any
		if err := json.Unmarshal(raw, &doc); err != nil {
			t.Fatalf("unmarshal %s/%s: %v", locale, entry.Name(), err)
		}
		leaves := make(map[string]string)
		flattenLeaves(t, doc, "", leaves)
		catalog[entry.Name()] = leaves
	}
	return catalog
}

func TestLocaleParityAndErrorCodeAlignment(t *testing.T) {
	enCatalog := loadCatalog(t, "en")
	zhCatalog := loadCatalog(t, "zh-CN")

	if len(enCatalog) != 23 {
		t.Fatalf("expected 23 locale namespaces, got %d", len(enCatalog))
	}
	if len(enCatalog) != len(zhCatalog) {
		t.Fatalf("en (%d) and zh-CN (%d) file counts differ", len(enCatalog), len(zhCatalog))
	}

	for name, enLeaves := range enCatalog {
		zhLeaves, ok := zhCatalog[name]
		if !ok {
			t.Fatalf("zh-CN missing catalog file %s", name)
		}
		if len(enLeaves) != len(zhLeaves) {
			t.Fatalf("%s: leaf count mismatch en=%d zh-CN=%d", name, len(enLeaves), len(zhLeaves))
		}
		for key, enVal := range enLeaves {
			zhVal, ok := zhLeaves[key]
			if !ok {
				t.Fatalf("%s: zh-CN missing key %q", name, key)
			}
			enPH := extractPlaceholders(enVal)
			zhPH := extractPlaceholders(zhVal)
			if strings.Join(enPH, ",") != strings.Join(zhPH, ",") {
				t.Fatalf("%s/%s: mismatched placeholders en=%v zh-CN=%v", name, key, enPH, zhPH)
			}
		}
	}

	// Verify 1:1 alignment between Go error code constants and errors-*.json keys.
	translatedCodes := make(map[string]struct{})
	for name, leaves := range enCatalog {
		if !strings.HasPrefix(name, "errors") {
			continue
		}
		for fullKey := range leaves {
			if !strings.HasPrefix(fullKey, "errors.") {
				t.Fatalf("%s: unexpected non-errors key %q", name, fullKey)
			}
			code := strings.TrimPrefix(fullKey, "errors.")
			translatedCodes[code] = struct{}{}
		}
	}

	declared := errcodes.AllCodes()
	if len(declared) != 262 {
		t.Fatalf("expected 262 declared error codes (259 + 3 CLI), got %d", len(declared))
	}
	declaredSet := make(map[string]struct{}, len(declared))
	for _, code := range declared {
		if _, dup := declaredSet[code]; dup {
			t.Fatalf("duplicate declared error code %q", code)
		}
		declaredSet[code] = struct{}{}
		if _, ok := translatedCodes[code]; !ok {
			t.Fatalf("declared Go error code %q missing from errors-*.json", code)
		}
	}
	for code := range translatedCodes {
		if _, ok := declaredSet[code]; !ok {
			t.Fatalf("translation key %q missing from Go errcodes", code)
		}
	}
}
