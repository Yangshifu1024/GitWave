//go:build darwin

package proxy

import (
	"fmt"
	"os"
	"os/exec"
	"strings"
)

func detectSystemProxy() ResolvedProxy {
	out, err := exec.Command("scutil", "--proxy").Output()
	if err == nil {
		res := parseScutilProxy(string(out))
		if res.HTTPProxy != "" || res.HTTPSProxy != "" {
			return res
		}
	}
	return detectEnvProxy()
}

func parseScutilProxy(output string) ResolvedProxy {
	vals := make(map[string]string)
	var exceptions []string
	inExceptions := false

	for _, rawLine := range strings.Split(strings.ReplaceAll(output, "\r\n", "\n"), "\n") {
		trimmed := strings.TrimSpace(rawLine)
		if trimmed == "" {
			continue
		}
		if strings.HasPrefix(trimmed, "ExceptionsList :") {
			inExceptions = true
			continue
		}
		if inExceptions {
			if trimmed == "}" {
				inExceptions = false
				continue
			}
			if _, v, ok := strings.Cut(trimmed, " : "); ok {
				exceptions = append(exceptions, strings.TrimSpace(v))
			}
			continue
		}
		if k, v, ok := strings.Cut(trimmed, " : "); ok {
			vals[strings.TrimSpace(k)] = strings.TrimSpace(v)
		}
	}

	var res ResolvedProxy
	if vals["HTTPEnable"] == "1" && vals["HTTPProxy"] != "" {
		res.HTTPProxy = formatHostPort("http", vals["HTTPProxy"], vals["HTTPPort"])
	}
	if vals["HTTPSEnable"] == "1" && vals["HTTPSProxy"] != "" {
		res.HTTPSProxy = formatHostPort("http", vals["HTTPSProxy"], vals["HTTPSPort"])
	}
	if res.HTTPProxy == "" && res.HTTPSProxy == "" && vals["SOCKSEnable"] == "1" && vals["SOCKSProxy"] != "" {
		socks := formatHostPort("socks5", vals["SOCKSProxy"], vals["SOCKSPort"])
		res.HTTPProxy = socks
		res.HTTPSProxy = socks
	}
	if len(exceptions) > 0 {
		res.NOProxy = strings.Join(exceptions, ",")
	}
	return res
}

func formatHostPort(scheme, host, port string) string {
	if port != "" && port != "0" {
		return fmt.Sprintf("%s://%s:%s", scheme, host, port)
	}
	return fmt.Sprintf("%s://%s", scheme, host)
}

func detectEnvProxy() ResolvedProxy {
	first := func(keys ...string) string {
		for _, k := range keys {
			if v := strings.TrimSpace(os.Getenv(k)); v != "" {
				return v
			}
		}
		return ""
	}
	return ResolvedProxy{
		HTTPProxy:  first("HTTP_PROXY", "http_proxy"),
		HTTPSProxy: first("HTTPS_PROXY", "https_proxy"),
		NOProxy:    first("NO_PROXY", "no_proxy"),
	}
}
