package i18n

import (
	"encoding/json"
	"errors"
	"fmt"
	"io/fs"
	"path"
	"sort"
	"strings"

	"github.com/egoist/mygo"
	_ "github.com/egoist/mygo/locales/zh-Hans"
	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/assets"
	"github.com/Yangshifu1024/GitWave/internal/domain"
)

const (
	LocaleEN   = "en"
	LocaleZhCN = "zh-CN"
)

// Namespaces lists all 23 embedded locale JSON namespaces.
var Namespaces = []string{
	"about",
	"ai",
	"app",
	"branches",
	"changes",
	"commits",
	"common",
	"conflicts",
	"diff",
	"errors-git",
	"errors-infra",
	"errors-usecases",
	"menu",
	"palette",
	"quitGuard",
	"remotes",
	"repo",
	"settings",
	"ssh",
	"status",
	"submodules",
	"updater",
	"workspace",
}

// Param represents a template interpolation key-value pair (`{{key}}`).
type Param struct {
	Key   string
	Value any
}

// P constructs a Param for Catalog.T / Catalog.TR.
func P(key string, value any) Param {
	return Param{Key: key, Value: value}
}

// Catalog manages bilingual translations loaded from assets/locales/{en,zh-CN}/*.json.
type Catalog struct {
	Locale   *ui.Signal[string]
	messages map[string]map[string]string
}

// NormalizeLocale maps arbitrary locale tags to "zh-CN" or "en".
func NormalizeLocale(tag string) string {
	trimmed := strings.TrimSpace(tag)
	lower := strings.ToLower(trimmed)
	switch {
	case lower == "zh-cn" || lower == "zh" || strings.HasPrefix(lower, "zh-hans") || strings.HasPrefix(lower, "zh_cn"):
		return LocaleZhCN
	default:
		return LocaleEN
	}
}

// MyGoLocaleTag converts a GitWave locale into the corresponding MyGo locale tag.
func MyGoLocaleTag(locale string) string {
	if NormalizeLocale(locale) == LocaleZhCN {
		return "zh-Hans"
	}
	return "en"
}

// NewCatalog loads all 23 namespaces from assets.LocalesFS for en and zh-CN.
func NewCatalog(initialLocale string) *Catalog {
	msgs := make(map[string]map[string]string, 2)
	for _, lang := range []string{LocaleEN, LocaleZhCN} {
		flat := make(map[string]string)
		for _, ns := range Namespaces {
			filePath := path.Join("locales", lang, ns+".json")
			raw, err := fs.ReadFile(assets.LocalesFS, filePath)
			if err != nil {
				continue
			}
			var decoded any
			if err := json.Unmarshal(raw, &decoded); err != nil {
				continue
			}
			flattenJSON("", decoded, flat)
		}
		msgs[lang] = flat
	}
	return &Catalog{
		Locale:   ui.NewSignal(NormalizeLocale(initialLocale)),
		messages: msgs,
	}
}

func flattenJSON(prefix string, val any, out map[string]string) {
	switch typed := val.(type) {
	case map[string]any:
		for k, v := range typed {
			next := k
			if prefix != "" {
				next = prefix + "." + k
			}
			flattenJSON(next, v, out)
		}
	case string:
		out[prefix] = typed
	}
}

// SetLocale updates the active locale signal ("en" or "zh-CN").
func (c *Catalog) SetLocale(locale string) {
	if c == nil || c.Locale == nil {
		return
	}
	c.Locale.Set(NormalizeLocale(locale))
}

// ApplyToApp synchronizes supported languages and active locale on mygo.App.
func (c *Catalog) ApplyToApp() {
	if c == nil || mygo.App == nil {
		return
	}
	mygo.App.SetLanguages("en", "zh-Hans")
	mygo.App.SetLocale(MyGoLocaleTag(c.Locale.Peek()))
}

// Lookup returns a translation string in the given locale, falling back to English, then key.
func (c *Catalog) Lookup(locale, key string) (string, bool) {
	if c == nil {
		return key, false
	}
	norm := NormalizeLocale(locale)
	if table, ok := c.messages[norm]; ok {
		if msg, exists := table[key]; exists {
			return msg, true
		}
	}
	if enTable, ok := c.messages[LocaleEN]; ok {
		if msg, exists := enTable[key]; exists {
			return msg, true
		}
	}
	return key, false
}

// T translates key using the active locale (peeking without tracking signals) and interpolates params.
func (c *Catalog) T(key string, params ...Param) string {
	locale := LocaleEN
	if c != nil && c.Locale != nil {
		locale = c.Locale.Peek()
	}
	return c.TIn(locale, key, params...)
}

// TR returns a reactive binding closure reading c.Locale.Get() so text auto-updates on locale switches.
func (c *Catalog) TR(key string, params ...Param) func() string {
	return func() string {
		return c.R(key, params...)
	}
}

// R translates key while tracking c.Locale.Get() so callers inside reactive closures re-evaluate on locale switches.
func (c *Catalog) R(key string, params ...Param) string {
	locale := LocaleEN
	if c != nil && c.Locale != nil {
		locale = c.Locale.Get()
	}
	return c.TIn(locale, key, params...)
}

// TIn translates key in an explicit locale with optional {{param}} substitutions.
func (c *Catalog) TIn(locale, key string, params ...Param) string {
	tmpl, _ := c.Lookup(locale, key)
	if len(params) == 0 {
		return tmpl
	}
	args := make([]string, 0, len(params)*2)
	for _, p := range params {
		args = append(args, "{{"+p.Key+"}}", fmt.Sprint(p.Value))
	}
	return strings.NewReplacer(args...).Replace(tmpl)
}

// TMap translates key in the active locale with a string map of substitutions.
func (c *Catalog) TMap(key string, params map[string]string) string {
	ps := make([]Param, 0, len(params))
	for k, v := range params {
		ps = append(ps, P(k, v))
	}
	return c.T(key, ps...)
}

// TranslateError localizes structured *domain.AppError using "errors.<code>",
// falling back to en, then AppError.Message.
func (c *Catalog) TranslateError(err error) string {
	if err == nil {
		return ""
	}
	var appErr *domain.AppError
	if !errors.As(err, &appErr) {
		return err.Error()
	}
	key := "errors." + appErr.Code
	locale := LocaleEN
	if c != nil && c.Locale != nil {
		locale = c.Locale.Peek()
	}
	if _, found := c.Lookup(locale, key); !found {
		return appErr.Message
	}
	params := make([]Param, 0, len(appErr.Params))
	for _, p := range appErr.Params {
		params = append(params, P(p.Key, p.Value))
	}
	return c.TIn(locale, key, params...)
}

// Keys returns all flattened message keys in the given locale sorted alphabetically.
func (c *Catalog) Keys(locale string) []string {
	if c == nil {
		return nil
	}
	table := c.messages[NormalizeLocale(locale)]
	out := make([]string, 0, len(table))
	for k := range table {
		out = append(out, k)
	}
	sort.Strings(out)
	return out
}
