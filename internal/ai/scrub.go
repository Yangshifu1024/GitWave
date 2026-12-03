package ai

import (
	"bytes"
	"regexp"
	"strings"
	"unicode"
)

var secretLineMarkers = []string{
	"api_key", "api-key", "apikey", "secret", "password", "passwd", "private_key", "private-key", "privatekey",
	"aws_", "bearer", "authorization", "auth_token", "access_token", "refresh_token", "client_secret",
	"credential", "_token", "token_", "sessiontoken", "accesskeyid", "-----begin",
}

var secretPrefixes = []string{
	"ghp_", "gho_", "ghu_", "ghs_", "ghr_", "github_pat_", "glpat-", "sk-",
	"xoxb-", "xoxp-", "xoxa-", "xoxr-", "xoxs-", "xoxo-", "xoxd-", "akia", "aiza", "npm_",
}

var tokenWhitespace = strings.NewReplacer(" ", "", "\t", "", "\"", "", "'", "")
var embeddedCredential = regexp.MustCompile(`://[^\s/?#@:]+:[^\s/?#@]+@`)

// ContainsPrivateKey also works on complete blobs, where a caller can
// recognize a private key before a diff omits its delimiters.
func ContainsPrivateKey(blob []byte) bool {
	const marker = "PRIVATE KEY-----"
	for len(blob) >= len(marker) {
		i := bytes.IndexAny(blob, "Pp")
		if i < 0 || len(blob)-i < len(marker) {
			break
		}
		if bytes.EqualFold(blob[i:i+len(marker)], []byte(marker)) {
			return true
		}
		blob = blob[i+1:]
	}
	return false
}

const redaction = "[REDACTED]"

// Scrub removes sensitive lines and encoded blocks from prompts. Pass Git
// blobs through ContainsPrivateKey before truncating a patch to a few lines.
func Scrub(text string) string {
	lines := strings.Split(text, "\n")
	redact := make([]bool, len(lines))
	insideKey, encodedRun := false, false
	runStart := 0
	for i := range lines {
		line := strings.TrimSuffix(lines[i], "\r")
		lines[i] = line
		if strings.HasPrefix(line, "diff --git ") {
			insideKey = false
		}
		payload := line
		if len(line) > 0 && strings.ContainsRune("+- ", rune(line[0])) && !strings.HasPrefix(line, "-----") {
			payload = line[1:]
		}
		payload = strings.TrimSpace(payload)
		upper := strings.ToUpper(payload)
		begin := strings.Contains(upper, "-----BEGIN ") && strings.Contains(upper, "PRIVATE KEY-----")
		end := strings.Contains(upper, "-----END ") && strings.Contains(upper, "PRIVATE KEY-----")
		redact[i] = insideKey || begin || end || secretLine(line)
		insideKey = (insideKey || begin) && !end
		switch {
		case resemblesBase64(payload):
			encodedRun = encodedRun || len(payload) >= 32
		case !strings.HasPrefix(line, "@@"):
			if encodedRun {
				fillRedaction(redact[runStart:i])
			}
			runStart, encodedRun = i+1, false
		}
	}
	if encodedRun {
		fillRedaction(redact[runStart:])
	}
	for i := range lines {
		if redact[i] && !(i == len(lines)-1 && lines[i] == "" && strings.HasSuffix(text, "\n")) {
			lines[i] = redaction
		}
	}
	return strings.Join(lines, "\n")
}

func fillRedaction(lines []bool) {
	for i := range lines {
		lines[i] = true
	}
}

func resemblesBase64(payload string) bool {
	for i := range len(payload) {
		b := payload[i]
		if (b < 'A' || b > 'Z') && (b < 'a' || b > 'z') && (b < '0' || b > '9') && b != '+' && b != '/' && b != '=' {
			return false
		}
	}
	return payload != ""
}

func secretLine(line string) bool {
	lower := strings.ToLower(line)
	for _, markers := range [][]string{secretLineMarkers, secretPrefixes} {
		for _, marker := range markers {
			if strings.Contains(lower, marker) {
				return true
			}
		}
	}
	spaceless := tokenWhitespace.Replace(lower)
	return strings.Contains(spaceless, "token=") || strings.Contains(spaceless, "token:") || embeddedCredential.MatchString(line)
}

// PromptPreview holds the exact messages shared by the primary and fallback providers.
type PromptPreview struct {
	System, User                string
	Credentials, Emails, Phones int
}

var emailAddress = regexp.MustCompile(`(?i)[a-z0-9_][a-z0-9._%+'-]*@[a-z0-9-]+(?:[.][a-z0-9-]+)*[.][a-z]{2,}`)

const internationalPhone = `\+[1-9](?:[ ().-]*[0-9]){6,14}`
const parenthesizedArea = `\([2-9][0-9]{2}\) ?`
const northAmericanLocal = `[0-9]{3}[ .-][0-9]{4}`

var phoneNumber = regexp.MustCompile(internationalPhone + `( +)` + parenthesizedArea + northAmericanLocal + `\b|` +
	internationalPhone + `|1[3-9][0-9][ -]?[0-9]{4}[ -]?[0-9]{4}|(?:` + parenthesizedArea +
	`|[2-9][0-9]{2}[ .-])` + northAmericanLocal)

func preparePreview(system, user string) PromptPreview {
	var preview PromptPreview
	scrub := func(text string) string {
		text = Scrub(text)
		for line := range strings.SplitSeq(text, "\n") {
			if strings.Contains(line, redaction) {
				preview.Credentials++
			}
		}
		text, preview.Emails = redactMatches(text, emailAddress, "[EMAIL]", preview.Emails, func(start, end int) bool {
			return !looksLikeGitRemote(text[start:end], text[end:])
		})
		text, preview.Phones = redactPhoneNumbers(text, preview.Phones)
		return text
	}
	preview.System, preview.User = scrub(system), scrub(user)
	return preview
}

func redactMatches(text string, pattern *regexp.Regexp, marker string, count int, allowed func(int, int) bool) (string, int) {
	var output strings.Builder
	past := 0
	for _, match := range pattern.FindAllStringIndex(text, -1) {
		if !allowed(match[0], match[1]) {
			continue
		}
		output.WriteString(text[past:match[0]])
		output.WriteString(marker)
		past = match[1]
		count++
	}
	if past == 0 {
		return text, count
	}
	output.WriteString(text[past:])
	return output.String(), count
}

func looksLikeGitRemote(address, suffix string) bool {
	path, ok := strings.CutPrefix(suffix, ":")
	if !ok {
		return false
	}
	if i := strings.IndexFunc(path, unicode.IsSpace); i >= 0 {
		path = path[:i]
	}
	path = strings.TrimRight(path, "\"')]>.,;")
	return path != "" && !strings.Contains(path, ":") &&
		(strings.HasSuffix(path, ".git") || strings.HasPrefix(address, "git@") && (strings.Contains(path, "/") || asciiLetter(path[0])))
}

func redactPhoneNumbers(text string, count int) (string, int) {
	var output strings.Builder
	cursor := 0
	for _, match := range phoneNumber.FindAllStringSubmatchIndex(text, -1) {
		start, end := match[0], match[1]
		insideIdentifier := start > 0 && identifierByte(text[start-1]) ||
			start > 1 && text[start-1] == '.' && digit(text[start-2])
		if match[2] >= 0 {
			output.WriteString(text[cursor:start])
			if insideIdentifier {
				output.WriteString(text[start:match[2]])
			} else {
				output.WriteString("[PHONE]")
				count++
			}
			output.WriteString(text[match[2]:match[3]])
		} else {
			if insideIdentifier || end < len(text) && identifierByte(text[end]) {
				continue
			}
			output.WriteString(text[cursor:start])
		}
		output.WriteString("[PHONE]")
		count++
		cursor = end
	}
	if cursor == 0 {
		return text, count
	}
	output.WriteString(text[cursor:])
	return output.String(), count
}

func asciiLetter(b byte) bool    { return b >= 'a' && b <= 'z' || b >= 'A' && b <= 'Z' }
func digit(b byte) bool          { return b >= '0' && b <= '9' }
func identifierByte(b byte) bool { return asciiLetter(b) || digit(b) || b == '_' }
