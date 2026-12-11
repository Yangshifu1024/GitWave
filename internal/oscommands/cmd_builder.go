package oscommands

import (
	"net/url"
	"os"
	"runtime"
	"strings"
	"time"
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
	base      []string
	positions map[string]int
}

// NewGitCmdBuilder snapshots the inherited environment for this client. Proxy
// configuration and interactive credentials are still supplied per invocation.
func NewGitCmdBuilder(binary string, proxy func() ProxyConfig) GitCmdBuilder {
	env := os.Environ()
	positions := make(map[string]int, len(env))
	for i, v := range env {
		key, _, _ := strings.Cut(v, "=")
		positions[envKey(key)] = i
	}
	return GitCmdBuilder{GitBinary: binary, ProxyFunc: proxy, base: env, positions: positions}
}

func envKey(key string) string {
	if runtime.GOOS == "windows" {
		return strings.ToUpper(key)
	}
	return key
}

func (b GitCmdBuilder) environment(overrides []string) []string {
	if b.positions == nil {
		return MergeEnv(os.Environ(), overrides...)
	}
	env := make([]string, len(b.base), len(b.base)+len(overrides))
	copy(env, b.base)
	// Build emits each override key once, including on case-insensitive Windows.
	for _, v := range overrides {
		key, _, _ := strings.Cut(v, "=")
		if pos, ok := b.positions[envKey(key)]; ok {
			env[pos] = v
		} else {
			env = append(env, v)
		}
	}
	return env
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

	// Bound inexpensive metadata probes. Repository walks inherit the caller's
	// deadline; clone, sync and health scans supply their own operation budgets.
	var timeout time.Duration
	if len(args) > 0 {
		switch args[0] {
		case "--version", "rev-parse", "symbolic-ref":
			timeout = 30 * time.Second
		}
	}
	return CmdSpec{
		Timeout:       timeout,
		Dir:           dir,
		Program:       gitBin,
		Args:          fullArgs,
		Env:           b.environment(overrides),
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
	index := make(map[string]int, len(base)+len(overrides))
	out := make([]string, 0, len(base)+len(overrides))

	addEntry := func(entry string) {
		k, _, ok := strings.Cut(entry, "=")
		if !ok {
			return
		}
		nk := envKey(k)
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
