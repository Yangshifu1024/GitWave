//go:build !darwin && !windows

package proxy

import (
	"os"
	"strings"
)

func detectSystemProxy() ResolvedProxy {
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
