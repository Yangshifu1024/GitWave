//go:build windows

package proxy

import (
	"os"
	"strings"

	"golang.org/x/sys/windows/registry"
)

func detectSystemProxy() ResolvedProxy {
	k, err := registry.OpenKey(
		registry.CURRENT_USER,
		`Software\Microsoft\Windows\CurrentVersion\Internet Settings`,
		registry.QUERY_VALUE,
	)
	if err == nil {
		defer func() { _ = k.Close() }()
		enabled, _, err1 := k.GetIntegerValue("ProxyEnable")
		server, _, err2 := k.GetStringValue("ProxyServer")
		if err1 == nil && enabled == 1 && err2 == nil && strings.TrimSpace(server) != "" {
			res := parseWindowsProxyServer(server)
			if override, _, err3 := k.GetStringValue("ProxyOverride"); err3 == nil {
				res.NOProxy = strings.ReplaceAll(override, ";", ",")
			}
			return res
		}
	}
	return detectEnvProxy()
}

func parseWindowsProxyServer(server string) ResolvedProxy {
	server = strings.TrimSpace(server)
	if !strings.Contains(server, "=") {
		if !strings.Contains(server, "://") {
			server = "http://" + server
		}
		return ResolvedProxy{HTTPProxy: server, HTTPSProxy: server}
	}
	var res ResolvedProxy
	for _, part := range strings.Split(server, ";") {
		proto, addr, ok := strings.Cut(strings.TrimSpace(part), "=")
		if !ok {
			continue
		}
		if !strings.Contains(addr, "://") {
			addr = "http://" + addr
		}
		switch strings.ToLower(strings.TrimSpace(proto)) {
		case "http":
			res.HTTPProxy = addr
		case "https":
			res.HTTPSProxy = addr
		}
	}
	return res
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
