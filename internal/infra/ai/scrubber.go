package ai

import (
	"bytes"
	"regexp"
	"strings"
	"unicode"
)

// RedactionCounts tracks how many secret lines, emails, and phones were redacted.
type RedactionCounts struct {
	SecretLines int `json:"secret_lines"`
	Emails      int `json:"emails"`
	Phones      int `json:"phones"`
}

// PreparedPrompt holds scrubbed system and user prompts ready for AI provider calls.
type PreparedPrompt struct {
	System string          `json:"system"`
	User   string          `json:"user"`
	Counts RedactionCounts `json:"counts"`
}

// NewPreparedPrompt scrubs secrets, emails, and phone numbers from system and user prompts.
func NewPreparedPrompt(system, user string) PreparedPrompt {
	var counts RedactionCounts
	return PreparedPrompt{
		System: scrub(system, &counts),
		User:   scrub(user, &counts),
		Counts: counts,
	}
}

var (
	emailRegex = regexp.MustCompile(`(?i)[a-z0-9_][a-z0-9._%+'-]*@[a-z0-9-]+(?:[.][a-z0-9-]+)*[.][a-z]{2,}`)
	phoneRegex = regexp.MustCompile(
		`\+[1-9](?:[ ().\-]*[0-9]){6,14}(?P<gap> +)\([2-9][0-9]{2}\)[ ]?[0-9]{3}[ .\-][0-9]{4}\b` +
			`|\+[1-9](?:[ ().\-]*[0-9]){6,14}` +
			`|1[3-9][0-9][ \-]?[0-9]{4}[ \-]?[0-9]{4}` +
			`|(?:\([2-9][0-9]{2}\)[ ]?|[2-9][0-9]{2}[ .\-])[0-9]{3}[ .\-][0-9]{4}`,
	)
	phoneGapIndex = phoneRegex.SubexpIndex("gap")
)

var lineKeywords = []string{
	"api_key",
	"apikey",
	"secret",
	"password",
	"passwd",
	"private_key",
	"privatekey",
	"aws_",
	"bearer",
	"auth_token",
	"access_token",
	"refresh_token",
	"client_secret",
	"credential",
	"token=",
	"token:",
	"_token",
	"token_",
	"sessiontoken",
	"accesskeyid",
	"-----begin",
}

var tokenPrefixes = []string{
	"ghp_",
	"gho_",
	"ghu_",
	"ghs_",
	"ghr_",
	"github_pat_",
	"glpat-",
	"sk-",
	"xoxb-",
	"xoxp-",
	"xoxa-",
	"xoxr-",
	"xoxs-",
	"xoxo-",
	"xoxd-",
	"akia",
	"aiza",
	"npm_",
}

// ContainsPrivateKey reports whether raw blob bytes contain a PEM private key marker.
func ContainsPrivateKey(input []byte) bool {
	const marker = "PRIVATE KEY-----"
	if len(input) < len(marker) {
		return false
	}
	upper := bytes.ToUpper(input)
	return bytes.Contains(upper, []byte(marker))
}

func scrubSecretsOnly(input string) string {
	var counts RedactionCounts
	return scrub(input, &counts)
}

func scrub(input string, counts *RedactionCounts) string {
	if input == "" {
		return ""
	}
	hasTrailingNewline := strings.HasSuffix(input, "\n")
	trimmedInput := strings.TrimSuffix(input, "\n")
	lines := strings.Split(trimmedInput, "\n")
	for i := range lines {
		lines[i] = strings.TrimSuffix(lines[i], "\r")
	}

	sensitive := make([]bool, len(lines))
	inKey := false
	runStart := 0
	encodedRun := false

	for i, line := range lines {
		payload := line
		if !strings.HasPrefix(line, "-----") {
			if len(line) > 0 && (line[0] == '+' || line[0] == '-' || line[0] == ' ') {
				payload = line[1:]
			}
		}
		payload = strings.TrimSpace(payload)

		if strings.HasPrefix(line, "diff --git ") {
			inKey = false
		}
		upper := strings.ToUpper(payload)
		begins := strings.Contains(upper, "-----BEGIN ") && strings.Contains(upper, "PRIVATE KEY-----")
		ends := strings.Contains(upper, "-----END ") && strings.Contains(upper, "PRIVATE KEY-----")
		sensitive[i] = inKey || begins || ends
		inKey = (inKey || begins) && !ends

		isBase64 := isBase64Payload(payload)
		if isBase64 {
			if len(payload) >= 32 {
				encodedRun = true
			}
		} else if !strings.HasPrefix(line, "@@") {
			if encodedRun {
				for j := runStart; j < i; j++ {
					sensitive[j] = true
				}
			}
			runStart = i + 1
			encodedRun = false
		}
	}
	if encodedRun {
		for j := runStart; j < len(lines); j++ {
			sensitive[j] = true
		}
	}

	var out strings.Builder
	out.Grow(len(input))
	for i, line := range lines {
		lower := strings.ToLower(line)
		nospace := removeSpacesAndTabs(lower)
		redacted := sensitive[i] ||
			containsAny(lower, lineKeywords) ||
			strings.Contains(nospace, "token=") ||
			strings.Contains(nospace, "token:") ||
			containsAny(lower, tokenPrefixes)
		if redacted {
			counts.SecretLines++
			out.WriteString("[REDACTED]")
		} else {
			out.WriteString(maskContacts(line, counts))
		}
		out.WriteByte('\n')
	}

	res := out.String()
	if !hasTrailingNewline && strings.HasSuffix(res, "\n") {
		res = res[:len(res)-1]
	}
	return res
}

func isBase64Payload(s string) bool {
	if s == "" {
		return false
	}
	for i := 0; i < len(s); i++ {
		b := s[i]
		isAlphaNum := (b >= 'a' && b <= 'z') || (b >= 'A' && b <= 'Z') || (b >= '0' && b <= '9')
		if !isAlphaNum && b != '+' && b != '/' && b != '=' {
			return false
		}
	}
	return true
}

func removeSpacesAndTabs(s string) string {
	var b strings.Builder
	b.Grow(len(s))
	for i := 0; i < len(s); i++ {
		if s[i] != ' ' && s[i] != '\t' {
			b.WriteByte(s[i])
		}
	}
	return b.String()
}

func containsAny(s string, patterns []string) bool {
	for _, p := range patterns {
		if strings.Contains(s, p) {
			return true
		}
	}
	return false
}

func maskContacts(line string, counts *RedactionCounts) string {
	emailLocs := emailRegex.FindAllStringIndex(line, -1)
	var emailMasked string
	if len(emailLocs) == 0 {
		emailMasked = line
	} else {
		var b strings.Builder
		last := 0
		for _, loc := range emailLocs {
			b.WriteString(line[last:loc[0]])
			matched := line[loc[0]:loc[1]]
			suffix := line[loc[1]:]
			if isGitSSHRemote(matched, suffix) {
				b.WriteString(matched)
			} else {
				counts.Emails++
				b.WriteString("[EMAIL]")
			}
			last = loc[1]
		}
		b.WriteString(line[last:])
		emailMasked = b.String()
	}

	phoneMatches := phoneRegex.FindAllStringSubmatchIndex(emailMasked, -1)
	if len(phoneMatches) == 0 {
		return emailMasked
	}

	var b strings.Builder
	last := 0
	for _, m := range phoneMatches {
		start, end := m[0], m[1]
		b.WriteString(emailMasked[last:start])
		matched := emailMasked[start:end]

		var prevChar rune
		hasPrev := false
		for _, r := range emailMasked[:start] {
			prevChar = r
			hasPrev = true
		}
		var nextChar rune
		hasNext := false
		for _, r := range emailMasked[end:] {
			nextChar = r
			hasNext = true
			break
		}

		inIdent := func(r rune) bool {
			return (r >= 'a' && r <= 'z') || (r >= 'A' && r <= 'Z') || (r >= '0' && r <= '9') || r == '_'
		}
		prefix := emailMasked[:start]
		versionComponent := false
		if strings.HasSuffix(prefix, ".") {
			withoutDot := strings.TrimSuffix(prefix, ".")
			if len(withoutDot) > 0 {
				lastB := withoutDot[len(withoutDot)-1]
				versionComponent = lastB >= '0' && lastB <= '9'
			}
		}
		startsInIdent := versionComponent || (hasPrev && inIdent(prevChar))

		gapStart, gapEnd := -1, -1
		if phoneGapIndex >= 0 && 2*phoneGapIndex+1 < len(m) {
			gapStart, gapEnd = m[2*phoneGapIndex], m[2*phoneGapIndex+1]
		}

		if gapStart >= 0 && gapEnd >= 0 {
			counts.Phones++
			if startsInIdent {
				b.WriteString(emailMasked[start:gapStart])
			} else {
				counts.Phones++
				b.WriteString("[PHONE]")
			}
			b.WriteString(emailMasked[gapStart:gapEnd])
			b.WriteString("[PHONE]")
		} else if startsInIdent || (hasNext && inIdent(nextChar)) {
			b.WriteString(matched)
		} else {
			counts.Phones++
			b.WriteString("[PHONE]")
		}
		last = end
	}
	b.WriteString(emailMasked[last:])
	return b.String()
}

func isGitSSHRemote(matched, suffix string) bool {
	if !strings.HasPrefix(suffix, ":") {
		return false
	}
	afterColon := suffix[1:]
	path := afterColon
	for i, r := range afterColon {
		if unicode.IsSpace(r) {
			path = afterColon[:i]
			break
		}
	}
	if path == "" {
		return false
	}
	path = strings.TrimRight(path, "\"')]}>.,;")
	if path == "" || strings.ContainsRune(path, ':') {
		return false
	}
	if strings.HasSuffix(path, ".git") {
		return true
	}
	if strings.HasPrefix(matched, "git@") {
		if strings.ContainsRune(path, '/') {
			return true
		}
		first := path[0]
		if (first >= 'a' && first <= 'z') || (first >= 'A' && first <= 'Z') {
			return true
		}
	}
	return false
}
