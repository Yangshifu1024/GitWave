package app

import (
	"fmt"
	"time"
)

// FormatRelativeTime formats a Unix epoch timestamp into a localized relative string ("en" or "zh-CN").
func FormatRelativeTime(unixSec int64, now time.Time, locale string) string {
	if unixSec <= 0 {
		return ""
	}
	t := time.Unix(unixSec, 0)
	diff := now.Sub(t)
	if diff < 0 {
		diff = 0
	}
	zh := locale == "zh-CN" || locale == "zh"

	switch {
	case diff < time.Minute:
		if zh {
			return "刚刚"
		}
		return "just now"
	case diff < time.Hour:
		m := int(diff.Minutes())
		if zh {
			return fmt.Sprintf("%d 分钟前", m)
		}
		if m == 1 {
			return "1 minute ago"
		}
		return fmt.Sprintf("%d minutes ago", m)
	case diff < 24*time.Hour:
		h := int(diff.Hours())
		if zh {
			return fmt.Sprintf("%d 小时前", h)
		}
		if h == 1 {
			return "1 hour ago"
		}
		return fmt.Sprintf("%d hours ago", h)
	case diff < 30*24*time.Hour:
		d := int(diff.Hours() / 24)
		if zh {
			return fmt.Sprintf("%d 天前", d)
		}
		if d == 1 {
			return "1 day ago"
		}
		return fmt.Sprintf("%d days ago", d)
	case diff < 365*24*time.Hour:
		mo := int(diff.Hours() / (24 * 30))
		if mo < 1 {
			mo = 1
		}
		if zh {
			return fmt.Sprintf("%d 个月前", mo)
		}
		if mo == 1 {
			return "1 month ago"
		}
		return fmt.Sprintf("%d months ago", mo)
	default:
		y := int(diff.Hours() / (24 * 365))
		if y < 1 {
			y = 1
		}
		if zh {
			return fmt.Sprintf("%d 年前", y)
		}
		if y == 1 {
			return "1 year ago"
		}
		return fmt.Sprintf("%d years ago", y)
	}
}

// FormatAbsoluteTime formats a Unix epoch timestamp into `2006-01-02 15:04`.
func FormatAbsoluteTime(unixSec int64) string {
	if unixSec <= 0 {
		return ""
	}
	return time.Unix(unixSec, 0).Local().Format("2006-01-02 15:04")
}
