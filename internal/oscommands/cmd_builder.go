package oscommands

import (
	"net/url"
	"os"
	"runtime"
	"strings"
)

// ProxyConfig describes proxy environment overrides injected into Git child processes.
type ProxyConfig struct {
	HTTPProxy  string
	HTTPSProxy string
	NOProxy    string
	Clear      bool
}

// GitCmdBuilder constructs safe, deterministic Git CmdSpecs with locale, prompt, and proxy controls.
type GitCmdBuilder struct {
	GitBinary string
	ProxyFunc func() ProxyConfig
}

// Build constructs a CmdSpec for running git in dir with safe defaults prepended.
func (b GitCmdBuilder) Build(dir string, readOnly bool, allowInteractive bool, args ...string) CmdSpec {
	gitBin := b.GitBinary
	if gitBin == "" {
		gitBin = "git"
	}

	fullArgs := make([]string, 0, 4+len(args))
	fullArgs = append(fullArgs, "-c", "core.quotepath=false", "-c", "color.ui=false")
	fullArgs = append(fullArgs, args...)

	overrides := []string{
		"LC_ALL=C",
		"GIT_TERMINAL_PROMPT=0",
	}
	if readOnly {
		overrides = append(overrides, "GIT_OPTIONAL_LOCKS=0")
	}
	if !allowInteractive {
		overrides = append(overrides, "GCM_INTERACTIVE=never")
	}

	var redactions []string
	if b.ProxyFunc != nil {
		proxy := b.ProxyFunc()
		if proxy.Clear {
			keys := []string{"HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "NO_PROXY"}
			if runtime.GOOS != "windows" {
				keys = append(keys, "http_proxy", "https_proxy", "all_proxy", "no_proxy")
			}
			for _, key := range keys {
				overrides = append(overrides, key+"=")
			}
		} else {
			addProxy := func(upperKey, lowerKey, val string) {
				if val == "" {
					return
				}
				overrides = append(overrides, upperKey+"="+val)
				if runtime.GOOS != "windows" {
					overrides = append(overrides, lowerKey+"="+val)
				}
			}
			if proxy.HTTPProxy != "" {
				addProxy("HTTP_PROXY", "http_proxy", proxy.HTTPProxy)
				redactions = appendProxySecret(redactions, proxy.HTTPProxy)
			}
			if proxy.HTTPSProxy != "" {
				addProxy("HTTPS_PROXY", "https_proxy", proxy.HTTPSProxy)
				redactions = appendProxySecret(redactions, proxy.HTTPSProxy)
			}
			if proxy.NOProxy != "" {
				addProxy("NO_PROXY", "no_proxy", proxy.NOProxy)
			}
		}
	}

	return CmdSpec{
		Dir:           dir,
		Program:       gitBin,
		Args:          fullArgs,
		Env:           mergeEnvLocked(os.Environ(), overrides),
		LogRedactions: redactions,
	}
}

func appendProxySecret(redactions []string, rawURL string) []string {
	parsed, err := url.Parse(rawURL)
	if err != nil || parsed.User == nil {
		return redactions
	}
	if pw, ok := parsed.User.Password(); ok && pw != "" {
		redactions = append(redactions, rawURL, pw)
	}
	return redactions
}

func mergeEnvLocked(base []string, overrides []string) []string {
	caseInsensitive := runtime.GOOS == "windows"
	normKey := func(k string) string {
		if caseInsensitive {
			return strings.ToUpper(k)
		}
		return k
	}

	index := make(map[string]int, len(base)+len(overrides))
	out := make([]string, 0, len(base)+len(overrides))

	addEntry := func(entry string) {
		k, _, ok := strings.Cut(entry, "=")
		if !ok {
			return
		}
		nk := normKey(k)
		if idx, exists := index[nk]; exists {
			out[idx] = entry
			return
		}
		index[nk] = len(out)
		out = append(out, entry)
	}

	for _, entry := range base {
		addEntry(entry)
	}
	for _, entry := range overrides {
		addEntry(entry)
	}
	return out
}
