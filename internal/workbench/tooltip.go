package workbench

import (
	"regexp"
	"strings"

	"github.com/clipperhouse/uax29/v2/graphemes"
	"github.com/nsgo-dev/nsgo/core"
	"github.com/nsgo-dev/nsgo/ui"
)

// The existing control owns hover and keyboard focus. Supply only the bubble,
// using NSGo's tooltip metrics and the workbench's selected color palette.
func (chrome palette) tooltip(text string) core.Node {
	return chrome.tooltipLines(text, 0)
}

func (chrome palette) tooltipLines(text string, maxLines int) core.Node {
	if text == "" {
		return nil
	}
	return core.Func(func(cx *core.Scope) core.Node {
		caption := ui.TypeCaption
		caption.Color = chrome.panel
		caption.FontSize = chrome.uiSize(caption.FontSize)
		caption.LineHeight = chrome.uiSize(caption.LineHeight)
		body := core.Text{Content: wrapTooltipText(text), MaxLines: maxLines, Style: caption}
		if body.Content != text {
			body.Label = text
		}
		return core.View{Style: core.Style{
			MaxWidth: core.Pt(280), Padding: core.Symmetric(4, 8), CornerRadius: ui.RadiusSmall,
			Background: chrome.text, Shadows: ui.FinOf(cx).Raised().Shadows,
		}, Children: []core.Node{body}}
	})
}

// Desktop text layout can overflow the bubble on an unbroken filename or SHA.
// Add invisible line-break opportunities without splitting a grapheme cluster.
// The accessibility label retains the original text.
var longTooltipWord = regexp.MustCompile(`[^\s\p{Z}]{16,}`)

func wrapTooltipText(text string) string {
	return longTooltipWord.ReplaceAllStringFunc(text, func(word string) string {
		var wrapped strings.Builder
		clusters := graphemes.FromString(word)
		for i := 0; clusters.Next(); i++ {
			if i > 0 && i%8 == 0 {
				wrapped.WriteRune('\u200b')
			}
			wrapped.WriteString(clusters.Value())
		}
		return wrapped.String()
	})
}
